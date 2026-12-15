//! Different peers can be asleep independently. Each reachable pair exchanges the
//! latest advertised positions and only the records missing at the far end. No guest
//! depends on a successful round trip to the creator before talking to another guest.
use super::*;
use codealong_peer::sharing::replica::{Batch, Exchange, Heads};

impl State {
    fn packet(&self, room: &str, peer: &str, now: i64) -> Result<Exchange> {
        let r = self.local.rooms.values().find(|r| r.id == room).ok_or_else(|| anyhow!("Project closed."))?;
        r.member(&self.local.me)?;
        r.member(peer)?;
        let h = r.history.as_ref().ok_or_else(|| anyhow!("Not an offline team."))?;
        let l = self.live.get(room);
        let batch = match l.and_then(|l| l.heads.get(peer)) {
            Some(heads) => h.batch(heads)?,
            // A new guest may be the only online member with the updated roster.
            None => Batch { policy: h.policy.clone(), ..Default::default() },
        };
        Ok(Exchange { have: h.heads(), batch, presence: l.map(|l| l.presence(now)).unwrap_or_default() })
    }

    fn apply_exchange(&mut self, room: &str, peer: &str, update: Exchange, now: i64, path: &std::path::Path) -> Result<()> {
        let Exchange { have, batch, presence } = update;
        ensure!(!matches!(presence.looking, Some(TeamTopic::Direct { .. })), "Private conversation.");
        let r = self.local.rooms.values().find(|r| r.id == room).ok_or_else(|| anyhow!("Project closed."))?;
        r.member(&self.local.me)?;
        let new_peer = r.member(peer).is_err();
        let h = r.history.as_ref().ok_or_else(|| anyhow!("Not an offline team."))?;
        let version = h.policy.as_ref().ok_or_else(|| anyhow!("Waiting for approval."))?.proof.revision;
        if new_peer {
            ensure!(batch.policy.as_ref().is_some_and(|p| p.proof.revision > version), "Missing admission.");
        }
        // Do not let an old-policy batch race a revocation. First reconcile membership,
        // then ask for any applicable public history against the new policy.
        let payload = if have.policy == version { batch } else {
            Batch { policy: batch.policy, ..Default::default() }
        };
        if payload.policy.is_some() || !payload.posts.is_empty() || !payload.activity.is_empty() {
            let mut next = self.local.clone();
            let r = next.rooms.values_mut().find(|r| r.id == room).unwrap();
            if r.merge(&next.me, payload)? {
                if new_peer { r.member(peer)?; }
                next.save(path)?;
                self.local = next;
            }
        }
        let r = self.local.rooms.values().find(|r| r.id == room).unwrap();
        let l = self.live.entry(room.to_string()).or_default();
        l.present.retain(|id, _| r.member(id).is_ok());
        l.heads.retain(|id, _| r.member(id).is_ok());
        if r.member(peer).is_ok() {
            let activity = TeamActivity { member: peer.into(), presence, feed: ProjectFeed::default() };
            l.present.insert(peer.into(), (now, activity));
            // A peer can claim to be ahead, but can never advance our own cursors.
            let ours = r.history.as_ref().unwrap().heads();
            let logs = have.logs.into_iter().filter(|(s, _)| ours.logs.contains_key(s)).collect();
            let activity = have.activity.into_iter().filter(|(s, _)| ours.activity.contains_key(s)).collect();
            l.heads.insert(peer.into(), Heads { policy: have.policy, logs, activity });
        }
        Ok(())
    }
}

impl Service {
    pub(super) fn prompt(&self) {
        if let Some(worker) = self.worker.get() { worker.unpark(); }
    }

    pub(super) fn answer_exchange(&self, peer: &str, room: &str, incoming: Exchange) -> Result<ProjectReply> {
        let mut st = self.lock();
        let now = now_ms();
        // Only a denial from the authenticated creator ends membership. After closing
        // a room there is no remaining entry, so answer that case explicitly too.
        let Some(r) = st.local.rooms.values().find(|r| r.id == room) else { return Ok(ProjectReply::Denied) };
        if r.host == st.local.me && (r.history.is_none() || r.member(peer).is_err()) {
            return Ok(ProjectReply::Denied);
        }
        st.apply_exchange(room, peer, incoming, now, &self.path)?;
        Ok(ProjectReply::Exchange(Box::new(st.packet(room, peer, now)?)))
    }

    pub(super) fn leave_replicated(&self, peer: &str, room: &str) -> Result<ProjectReply> {
        let mut st = self.lock();
        let mut local = st.local.clone();
        let r = local.rooms.values_mut().find(|r| r.id == room && r.host == local.me).ok_or_else(|| anyhow!("Unknown project."))?;
        let mut l = st.live.get(room).cloned().unwrap_or_default();
        r.remove(&mut l, peer)?;
        r.issue(&self.secret)?;
        local.save(&self.path)?;
        l.synced.clear();
        st.local = local;
        st.live.insert(room.to_string(), l);
        self.prompt();
        Ok(ProjectReply::Delivered)
    }

    pub(super) fn sync_replicated(self: &Arc<Self>, project: &str, room: &str, publication: &super::super::Publication, feed: ProjectFeed, oversized: bool) -> Result<()> {
        let mut st = self.lock();
        let now = now_ms();
        let r = st.local.rooms.get(project).filter(|r| r.id == room).ok_or_else(|| anyhow!("Project closed."))?;
        r.member(&st.local.me)?;
        if publication.scope() != r.publication.scope() || publication.options != r.publication.options { return Ok(()); }
        let targets: Vec<_> = r.members.iter().filter(|m| m.id != st.local.me).map(|m| m.id.clone()).collect();
        let changed = r.history.as_ref().and_then(|h| h.feeds.get(&st.local.me)).is_none_or(|a| a.feed != feed);
        if changed {
            let mut next = st.local.clone();
            let r = next.rooms.get_mut(project).unwrap();
            r.history.as_mut().unwrap().publish(room, &self.secret, feed)?;
            next.save(&self.path)?;
            st.local = next;
        }
        let l = st.live.entry(room.into()).or_default();
        l.error = oversized.then(|| "Activity is too large to share. Try hiding titles or todos.".into());
        for target in targets {
            if !changed && l.synced.get(&target).is_some_and(|at| (0..6_000).contains(&(now - at))) { continue; }
            if !l.syncing.insert(target.clone()) { continue; }
            l.synced.insert(target.clone(), now);
            let service = self.clone();
            let id = room.to_string();
            std::thread::spawn(move || {
                let result = service.exchange(&id, &target);
                let mut st = service.lock();
                if let Some(l) = st.live.get_mut(&id) {
                    l.syncing.remove(&target);
                    if result.is_err() { l.heads.remove(&target); }
                }
            });
        }
        drop(st);
        self.deliver(project, room)
    }

    fn exchange(&self, id: &str, peer: &str) -> Result<()> {
        // The first exchange learns the remote heads. Drain short backlogs now instead
        // of making each page or policy transition wait for the next heartbeat.
        for _ in 0..4 {
            let packet = self.lock().packet(id, peer, now_ms())?;
            let have = packet.have.clone();
            let request = ProjectRequest::Exchange { room: id.into(), update: Box::new(packet) };
            let reply = self.ask(peer, request)?;
            let mut st = self.lock();
            match reply {
                ProjectReply::Exchange(packet) => {
                    let caught_up = have == packet.have;
                    st.apply_exchange(id, peer, *packet, now_ms(), &self.path)?;
                    if caught_up { break; }
                }
                ProjectReply::Denied => {
                    let mut next = st.local.clone();
                    if let Some(r) = next.rooms.values_mut().find(|r| r.id == id && r.host == peer) {
                        r.revoked = true;
                        next.save(&self.path)?;
                        st.local = next;
                        st.live.remove(id);
                    }
                    break;
                }
                _ => break,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::scratch;
    use iroh::SecretKey;

    struct Computer {
        key: SecretKey,
        state: State,
        file: PathBuf,
    }

    impl Computer {
        fn new(name: &str) -> Self {
            let key = SecretKey::generate();
            let mut state = State::default();
            state.local.me = peerproto::key_hex(&key.public());
            Self { key, state, file: scratch(name).join("shared.json") }
        }

        fn id(&self) -> String { self.state.local.me.clone() }
        fn room(&self) -> &Room { &self.state.local.rooms["work"] }
        fn edit(&mut self) -> &mut Room { self.state.local.rooms.get_mut("work").unwrap() }
        fn grant(&mut self) { let key = self.key.clone(); self.edit().issue(&key).unwrap(); }
        fn post(&mut self, topic: TeamTopic, text: &str) -> Result<()> {
            let (me, key) = (self.id(), self.key.clone());
            let p = TeamPost { topic, body: text.into(), anchor: None, reply: None, mention: vec![], link: None, action: PostAction::Discuss };
            self.edit().write(&me, &key, p, 1234)
        }
        fn say(&mut self, text: &str) { self.post(TeamTopic::Channel { name: "general".into() }, text).unwrap(); }
        fn view(&self) -> TeamView {
            self.room().view(&self.id(), &self.state.live.get(&self.room().id).cloned().unwrap_or_default(), 22_000)
        }

        fn talk(&mut self, other: &mut Self) {
            let id = self.room().id.clone();
            for _ in 0..4 {
                let request = self.state.packet(&id, &other.id(), 1).unwrap();
                other.state.apply_exchange(&id, &self.id(), request, 1, &other.file).unwrap();
                let reply = other.state.packet(&id, &self.id(), 1).unwrap();
                self.state.apply_exchange(&id, &other.id(), reply, 1, &self.file).unwrap();
            }
        }
    }

    fn team() -> (Computer, Computer, Computer) {
        let (mut a, mut b, mut c) = (Computer::new("founder"), Computer::new("publisher"), Computer::new("viewer"));
        let mut r = Room::create("work", &a.id(), "A").unwrap();
        r.history = Some(Default::default());
        for (member, name, comment) in [(&b, "B", true), (&c, "C", false)] {
            r.members.push(ProjectMember { id: member.id(), name: name.into(), comment });
        }
        r.issue(&a.key).unwrap();
        let p = r.history.as_ref().unwrap().policy.clone().unwrap();
        for guest in [&mut b, &mut c] {
            let mut copy = Room::join("work", &guest.id(), "Guest", &format!("cap2.{}.{}.{}", a.id(), r.id, peerproto::nonce())).unwrap();
            copy.accept_policy(&guest.id(), p.clone()).unwrap();
            guest.state.local.add("work", copy).unwrap();
        }
        a.state.local.add("work", r).unwrap();
        (a,b,c)
    }

    #[test]
    fn two_guests_converge_without_creator_and_carry_public_posts_only() {
        let (mut a, mut b, mut c) = team();
        let topic = TeamTopic::Session { owner: a.id(), id: "a".repeat(32) };
        assert!(c.post(topic.clone(), "no permission").is_err());
        b.post(topic, "Please review").unwrap();
        c.say("Looks good");
        c.post(TeamTopic::Direct { to: b.id() }, "private").unwrap();
        let (id, key) = (b.room().id.clone(), b.key.clone());
        let feed = ProjectFeed { worktrees: vec![], todos: vec![SharedTask { id: "t".into(), title: "A task".into(), done: false }] };
        b.edit().history.as_mut().unwrap().publish(&id, &key, feed).unwrap();
        b.talk(&mut c);
        assert_eq!(b.view().messages.len(), 2);
        assert_eq!(c.view().messages.len(), 3);
        assert!(!c.view().online);
        assert_eq!(c.view().cached[0].feed.todos.len(), 1);
        let disk = store::read::<Local>(&c.file, "team").unwrap().unwrap();
        c.state.local = disk;
        c.talk(&mut a);
        c.talk(&mut a);
        assert_eq!(a.view().messages, b.view().messages);
        assert!(!serde_json::to_string(&a.state.local).unwrap().contains("private"));
        assert_eq!(a.view().cached[0].feed.todos.len(), 1);
        let next = a.state.packet(&id, &c.id(), 3).unwrap().batch;
        assert!(next.posts.is_empty() && next.activity.is_empty() && next.policy.is_none());
    }

    #[test]
    fn a_removed_stream_keeps_only_the_approved_prefix_even_after_rejoining() {
        let (mut a, mut b, mut c) = team();
        b.say("before");
        a.talk(&mut b);
        b.say("during the split");
        b.talk(&mut c);
        assert_eq!(c.view().messages.len(), 2);
        let former = b.id();
        a.edit().remove(&mut Live::default(), &former).unwrap();
        a.grant();
        a.talk(&mut c);
        assert_eq!(c.view().messages.len(), 1);
        assert!(c.state.packet(&c.room().id, &former, 10).is_err());
        a.edit().members.push(ProjectMember { id: former, name: "B".into(), comment: false });
        a.grant();
        b.talk(&mut a);
        assert_eq!(b.view().messages.len(), 1);
        assert_eq!(b.room().history.as_ref().unwrap().withheld.len(), 1);
        b.say("after");
        b.talk(&mut a);
        a.talk(&mut c);
        assert_eq!(c.view().messages.len(), 2);
        assert_eq!(c.view().messages, a.view().messages);
    }

    #[test]
    fn a_just_admitted_guest_can_introduce_itself_with_the_creators_signature() {
        let (mut host, mut old, mut new) = team();
        let member = host.edit().members.pop().unwrap();
        host.grant();
        host.talk(&mut old);
        assert!(old.room().member(&new.id()).is_err());
        let room = old.room().id.clone();
        let stale = new.state.packet(&room, &old.id(), 1).unwrap();
        assert!(old.state.apply_exchange(&room, &new.id(), stale, 1, &old.file).is_err());
        host.edit().members.push(member);
        host.grant();
        host.talk(&mut new);
        new.say("hello");
        let mut fake = new.state.packet(&room, &old.id(), 1).unwrap();
        fake.batch.policy.as_mut().unwrap().grants[2].member.comment = true;
        assert!(old.state.apply_exchange(&room, &new.id(), fake, 1, &old.file).is_err());
        assert!(old.room().member(&new.id()).is_err());
        new.talk(&mut old);
        assert_eq!(old.view().messages[0].post.body, "hello");
        assert!(!old.room().member(&new.id()).unwrap().comment);
    }

    #[test]
    fn an_old_selection_does_not_reappear_after_a_clear_and_posts_keep_author_order() {
        let (mut a, mut b, mut c) = team();
        let (id, key) = (b.room().id.clone(), b.key.clone());
        let feed = ProjectFeed { worktrees: vec![], todos: vec![SharedTask { id: "t".into(), title: "Task".into(), done: false }] };
        b.edit().history.as_mut().unwrap().publish(&id, &key, feed).unwrap();
        b.talk(&mut c);
        b.edit().history.as_mut().unwrap().publish(&id, &key, ProjectFeed::default()).unwrap();
        for i in 0..40 { b.say(&i.to_string()); }
        b.talk(&mut a);
        c.talk(&mut a);
        assert_eq!(a.view().messages, c.view().messages);
        assert_eq!(c.view().messages[39].post.body, "39");
        assert!(c.view().cached.iter().all(|a| a.feed.todos.is_empty()));
        assert_eq!(a.room().history.as_ref().unwrap().batch(&b.room().history.as_ref().unwrap().heads()).unwrap().posts.len(), 0);
    }

    #[test]
    fn a_forged_or_out_of_order_batch_never_advances_disk_or_the_cursor() {
        let (mut a, mut b, c) = team();
        b.say("one");
        b.say("two");
        let id = a.room().id.clone();
        let sender = b.room().history.as_ref().unwrap();
        let batch = sender.batch(&a.room().history.as_ref().unwrap().heads()).unwrap();
        let push = |a: &mut Computer, batch| a.state.apply_exchange(&id, &c.id(),
            Exchange { batch, have: sender.heads(), ..Default::default() }, 3, &a.file);
        let mut wrong = batch.clone();
        wrong.posts[1].message.post.body = "changed".into();
        assert!(push(&mut a, wrong).is_err());
        let mut reversed = batch.clone();
        reversed.posts.reverse();
        assert!(push(&mut a, reversed).is_err());
        assert!(!a.file.exists() && a.view().messages.is_empty());
        push(&mut a, batch.clone()).unwrap();
        push(&mut a, batch).unwrap();
        assert_eq!(a.view().messages.len(), 2);
        let mut policy = sender.policy.clone().unwrap();
        policy.grants[2].member.comment = true;
        let me = a.id();
        assert!(a.edit().accept_policy(&me, policy).is_err());
    }
}
