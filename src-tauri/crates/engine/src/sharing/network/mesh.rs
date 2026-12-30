//! Different peers can be asleep independently. Each reachable pair exchanges the
//! latest advertised positions and only the records missing at the far end. No guest
//! depends on a successful round trip to the creator before talking to another guest.
use super::*;
use codealong_peer::sharing::replica::{Batch, Exchange, Heads};

// Retire the missing-map fallback once all offline peers advertise identity heads.
// An older peer can be caught up on every stream it understands in one exchange.
fn caught_up(mut sent: Heads, received: &Heads) -> bool {
    if received.people.is_none() { sent.people = None; }
    if received.identities.is_none() { sent.identities = None; }
    sent == *received
}

impl State {
    fn packet(&self, room: &str, peer: &str, now: i64) -> Result<Exchange> {
        let r = self.local.rooms.values().find(|r| r.id == room).ok_or_else(|| anyhow!("Project closed."))?;
        r.member(&self.local.me)?;
        r.member(peer)?;
        let h = r.history.as_ref().ok_or_else(|| anyhow!("Not an offline team."))?;
        let l = self.live.get(room);
        let known = l.and_then(|l| l.heads.get(peer));
        let mut batch = match known {
            Some(heads) => h.batch(heads)?,
            // A new guest may be the only online member with the updated roster.
            None => Batch { policy: h.policy.clone(), ..Default::default() },
        };
        // Retire the capability check with the fallback in caught_up. Only send changed
        // declarations after both the capability and the membership version agree.
        let mut have = h.heads();
        have.identities = Some(r.identities.profiles.iter().map(|(k, p)| (k.clone(), p.proof.revision)).collect());
        if let Some(seen) = known.filter(|s| s.policy == have.policy).and_then(|s| s.identities.as_ref()) {
            batch.profiles = r.identities.profiles.iter().filter(|(id, p)| {
                seen.get(*id).copied().unwrap_or_default() < p.proof.revision
            }).map(|(_, p)| p.clone()).collect();
        }
        have.people = Some(r.people_version());
        let seen = known.filter(|s| s.policy == have.policy).and_then(|s| s.people);
        // A role change can rotate a grant while its owner is asleep.
        // Carry the creator's continuity proof with the new policy when the
        // peer advertises support, before checking its queued private mail.
        batch.people = r.people_after(known.filter(|s| s.policy <= have.policy).and_then(|s| s.people));
        let claim = l.filter(|_| peer == r.host && seen.is_some()).and_then(|l| l.claim.clone());
        Ok(Exchange { have, batch, claim, presence: l.map(|l| r.presence(l, now)).unwrap_or_default() })
    }

    fn apply_exchange(&mut self, room: &str, peer: &str, update: Exchange, now: i64, path: &std::path::Path) -> Result<()> {
        let Exchange { have, batch, mut presence, .. } = update;
        ensure!(!matches!(presence.looking, Some(TeamTopic::Direct { .. })), "Private conversation.");
        super::botasks::tidy(&mut presence);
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
            let people = batch.policy.as_ref().filter(|p| p.proof.revision > version).and(batch.people);
            Batch { policy: batch.policy, people, ..Default::default() }
        };
        if payload.people.is_some() || payload.policy.is_some() || !payload.posts.is_empty() || !payload.activity.is_empty() || !payload.profiles.is_empty() {
            let mut next = self.local.clone();
            let (project, r) = next.rooms.iter_mut().find(|(_, r)| r.id == room).unwrap();
            if r.merge(&next.me, payload)? {
                if new_peer { r.member(peer)?; }
                r.guard_recipients(&self.local.rooms[project], self.live.entry(room.into()).or_default(), now);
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
            let identities = have.identities.map(|heads| heads.into_iter().filter(|(id, _)| r.member(id).is_ok()).collect());
            l.heads.insert(peer.into(), Heads { people: have.people, policy: have.policy, logs, activity, identities });
        }
        Ok(())
    }
}

impl Local {
    /// Only hosted projects use the old single best-effort notification. In an offline
    /// project, deletion and the durable signed withdrawal are one atomic file write.
    pub(super) fn leave(&mut self, project: &str, key: &iroh::SecretKey) -> Result<Option<Room>> {
        let Some(mut r) = self.rooms.remove(project) else { return Ok(None) };
        if r.computers.parent.is_some() && !r.revoked { self.declined_links.insert(r.id.clone()); }
        if r.host == self.me || r.revoked { return Ok(None); }
        let Some(h) = &mut r.history else { return Ok(Some(r)) };
        if r.waiting.is_some() { return Ok(None); }
        let stream = h.grant(&self.me)?.stream.clone();
        h.publish(&r.id, key, ProjectFeed::default())?;
        let targets = r.members.iter().filter(|m| m.id != self.me).map(|m| m.id.clone()).collect();
        self.departures.insert(r.id, Departure {
            host: r.host, stream, targets, clear: h.feeds[&self.me].clone(),
        });
        Ok(None)
    }
}

impl State {
    pub(super) fn withdraw(&mut self, peer: &str, room: &str, stream: &str, clear: replica::Activity,
        key: &iroh::SecretKey, path: &std::path::Path) -> Result<ProjectReply> {
        let mut next = self.local.clone();
        let Some(r) = next.rooms.values_mut().find(|r| r.id == room) else { return Ok(ProjectReply::Delivered) };
        let Some(h) = &mut r.history else { return Ok(ProjectReply::Denied) };
        // A lost ack and a retry after being re-invited must both be harmless.
        if h.grant(peer).is_err() || h.grant(peer)?.stream != stream { return Ok(ProjectReply::Delivered); }
        ensure!(clear.proof.author == peer && clear.feed == ProjectFeed::default(), "Invalid withdrawal.");
        h.accept_activity(room, clear)?;
        let mut live = self.live.get(room).cloned().unwrap_or_default();
        live.present.remove(peer);
        if r.host == next.me {
            r.remove(&mut live, peer)?;
            r.issue(key)?;
        }
        next.save(path)?;
        live.synced.clear();
        self.local = next;
        self.live.insert(room.into(), live);
        Ok(ProjectReply::Delivered)
    }

    fn acknowledge(&mut self, id: &str, stream: &str, peer: &str, path: &std::path::Path) -> Result<()> {
        let mut next = self.local.clone();
        let Some(left) = next.departures.get_mut(id).filter(|d| d.stream == stream) else { return Ok(()) };
        if left.host == peer {
            // The authoritative removal will now also reach the other members via sync.
            next.departures.remove(id);
        } else {
            left.targets.remove(peer);
        }
        next.save(path)?;
        self.local = next;
        Ok(())
    }

    fn denied(&mut self, id: &str, peer: &str, path: &std::path::Path) -> Result<()> {
        let mut next = self.local.clone();
        if let Some(r) = next.rooms.values_mut().find(|r| r.id == id && r.host == peer) {
            r.revoked = true;
            next.save(path)?;
            self.local = next;
            self.live.remove(id);
        }
        Ok(())
    }

    pub(super) fn answer_exchange(&mut self, peer: &str, room: &str, incoming: Exchange, path: &std::path::Path) -> Result<ProjectReply> {
        let now = now_ms();
        // Only a denial from the authenticated creator ends membership. After closing
        // a room there is no remaining entry, so answer that case explicitly too.
        let Some(r) = self.local.rooms.values().find(|r| r.id == room) else { return Ok(ProjectReply::Denied) };
        if r.host == self.local.me && (r.history.is_none() || r.member(peer).is_err()) {
            return Ok(ProjectReply::Denied);
        }
        self.apply_exchange(room, peer, incoming, now, path)?;
        Ok(ProjectReply::Exchange(Box::new(self.packet(room, peer, now)?)))
    }
}

impl Service {
    pub(super) fn prompt(&self) {
        if let Some(worker) = self.worker.get() { worker.unpark(); }
    }

    pub(super) fn retry_departures(self: &Arc<Self>, next: &mut BTreeMap<String, crate::automate::RetryBackoff>) {
        let now = now_ms();
        let departures = {
            let st = self.lock();
            next.retain(|id, _| st.local.departures.contains_key(id));
            st.local.departures.iter().filter(|(id, _)| !next.get(*id).is_some_and(|retry| retry.is_waiting(now)))
                .map(|(id, d)| (id.clone(), d.clone())).collect::<Vec<_>>()
        };
        for (room, left) in departures {
            // An absent creator may be asleep for days. Back off without silently
            // losing a withdrawal. A restart tries again immediately.
            next.entry(room.clone()).or_default().fail(now, 60_000, Some(3_600_000), u32::MAX);
            for peer in left.targets {
                let service = self.clone();
                let (id, stream) = (room.clone(), left.stream.clone());
                let request = ProjectRequest::Depart { room: id.clone(), stream: stream.clone(), clear: Box::new(left.clear.clone()) };
                crate::throttle::background("codealong-team-leave", move || {
                    if let Ok(ProjectReply::Delivered) = service.ask(&peer, request) {
                        // A failed local save leaves the durable retry in place.
                        if let Err(e) = service.lock().acknowledge(&id, &stream, &peer, &service.path) {
                            eprintln!("Could not record project departure: {e}");
                        }
                    }
                }, |_| {});
            }
        }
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
        let mut due = vec![];
        for target in targets {
            if !changed && l.synced.get(&target).is_some_and(|at| (0..6_000).contains(&(now - at))) { continue; }
            if !l.syncing.insert(target.clone()) { continue; }
            l.synced.insert(target.clone(), now);
            due.push(target);
        }
        drop(st);
        for target in due {
            let (work, done) = (self.clone(), self.clone());
            let (id, to) = (room.to_string(), target.clone());
            let finished = id.clone();
            crate::throttle::background("codealong-project-peer", move || work.exchange(&id, &to), move |result| {
                if let Some(l) = done.lock().live.get_mut(&finished) {
                    l.syncing.remove(&target);
                    if !matches!(result, Some(Ok(()))) { l.heads.remove(&target); }
                }
            });
        }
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
                    let caught_up = caught_up(have, &packet.have);
                    st.apply_exchange(id, peer, *packet, now_ms(), &self.path)?;
                    if caught_up { break; }
                }
                ProjectReply::Denied => {
                    st.denied(id, peer, &self.path)?;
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
        fn link(&mut self, change: TeamChange) -> Result<Option<String>> {
            let key = self.key.clone();
            self.edit().link_identity(&key, change)
        }
        fn grant(&mut self) { let key = self.key.clone(); self.edit().issue(&key).unwrap(); }
        fn post(&mut self, topic: TeamTopic, text: &str) -> Result<()> {
            let (me, key) = (self.id(), self.key.clone());
            let p = TeamPost { topic, body: text.into(), anchor: None, reply: None, mention: vec![], link: None, action: PostAction::Discuss, carries: None };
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
    fn witnessed_people_follow_assignments_through_partitions_roles_and_new_computers() {
        use crate::sharing::{account::Keys, tasks::TeamTodoEdit::*};
        let (mut host, mut guest, mut viewer) = team();
        let (admin, author, old, other) = (host.key.clone(), host.id(), guest.id(), viewer.id());
        let keys = Keys::new([31;32]);
        let legacy = host.view().todo_people[&old].clone();
        let id = host.edit().change_todo(&author, &admin, None, Create { title: "Plan".into(), assignee: None }, 1).unwrap();
        let assign = |token| Assign { after: id.clone(), assignee: Some(token) };
        host.edit().change_todo(&author, &admin, Some(id.clone()), assign(legacy.clone()), 2).unwrap();
        let claim = guest.room().claim(&old, &keys).unwrap();
        assert!(!host.edit().witness(&admin, &other, *claim.clone()).unwrap());
        let mut forged = claim.clone();
        forged.authority.hash = other.clone();
        assert!(host.edit().witness(&admin, &old, *forged).is_err());
        assert!(host.edit().witness(&admin, &old, *claim.clone()).unwrap());
        assert!(!host.edit().witness(&admin, &old, *claim.clone()).unwrap());
        let alias = host.view().todo_people[&old].clone();
        assert_ne!(alias, legacy);
        let mut tampered = host.room().people.clone().unwrap();
        tampered.entries.values_mut().next().unwrap().name = "Wrong".into();
        assert!(viewer.edit().accept_people(tampered).is_err());
        host.talk(&mut guest);
        guest.talk(&mut viewer);
        assert_eq!(viewer.view().todos[0].assignee.as_ref(), Some(&alias));
        assert_eq!(viewer.view().todo_people[&old], alias);
        assert!(viewer.room().history.as_ref().unwrap().logs.values().flatten().any(|r|
            r.message.post.anchor.as_ref().is_some_and(|s| s.contains(&legacy))), "signed event intact");
        let mut live = Live::default();
        host.talk(&mut viewer);
        viewer.post(TeamTopic::Direct { to: old.clone() }, "wait for B").unwrap();
        host.edit().manage(&mut live, TeamChange::Role { id: old.clone(), comment: false }, 4).unwrap();
        host.grant();
        host.talk(&mut viewer);
        assert_eq!(viewer.view().todo_people[&old], alias, "no need to wake the member");
        assert_eq!(viewer.room().outbox.len(), 1, "same recipient through the role change");
        assert!(!viewer.room().member(&old).unwrap().comment);
        host.edit().remove(&mut live, &old).unwrap();
        host.grant();
        host.talk(&mut viewer);
        assert!(!viewer.view().todo_people.values().any(|s| s == &alias));
        assert!(viewer.room().outbox.is_empty(), "actual removal cancels private mail");
        assert_eq!(viewer.view().identity.unwrap().former[&old], "B");
        assert!(host.edit().witness(&admin, &old, *claim.clone()).is_err());
        let replacement = Computer::new("new").id();
        host.edit().members.push(ProjectMember { id: replacement.clone(), name: "B".into(), comment: false });
        host.grant();
        assert_ne!(host.view().todo_people[&replacement], alias);
        assert!(!host.edit().witness(&admin, &replacement, *claim).unwrap());
        let fresh = host.room().claim(&replacement, &keys).unwrap();
        host.edit().witness(&admin, &replacement, *fresh).unwrap();
        host.talk(&mut viewer);
        assert_eq!(viewer.view().todo_people[&replacement], alias);
        assert_eq!(viewer.view().identity.unwrap().previous[&old], replacement);
        assert!(!viewer.room().member(&replacement).unwrap().comment);
        assert!(viewer.room().member(&old).is_err());
        let old_post = super::super::tests::post(&old, TeamTopic::Channel { name: "general".into() });
        viewer.edit().log.push(old_post.clone());
        assert!(!viewer.room().view(&replacement, &Live::default(), 0).unread.contains(&old_post.id));
        assert_eq!(viewer.room().badge(&replacement, None, 0), 0);
        assert!(viewer.view().unread.contains(&old_post.id));
        assert_eq!(viewer.view().todos[0].assignee.as_ref(), Some(&alias));
    }

    #[test]
    fn hosted_teams_upgrade_incrementally_and_invites_require_a_known_person() {
        use crate::sharing::account::Keys;
        let (mut a, mut b, c) = team();
        let (host, guest, room, admin) = (a.id(), b.id(), a.room().id.clone(), a.key.clone());
        for node in [&mut a, &mut b] { node.edit().history = None; }
        let keys = Keys::new([41;32]);
        let proof = b.room().claim(&guest, &keys).unwrap();
        a.edit().witness(&admin, &guest, *proof.clone()).unwrap();
        let request = |people| ProjectRequest::Sync { room: room.clone(), presence: Default::default(),
            feed: None, known: String::new(), posts: vec![], after: 0, identity: None, accepts_identities: true, people, claim: None };
        assert!(matches!(a.state.handle(&guest, request(None), 1, &a.file).unwrap(), ProjectReply::Synced { people: None, .. }));
        let mut missing = b.room().clone();
        missing.people = None;
        let wrong = missing.claim(&guest, &Keys::new([10;32])).unwrap();
        assert!(a.edit().witness(&admin, &guest, *wrong.clone()).is_err());
        let live = b.state.live.entry(room.clone()).or_default();
        live.claim = Some(wrong);
        live.person_result(Err(anyhow!("Identity unavailable")));
        let answer = a.state.handle(&guest, request(Some(0)), 2, &a.file).unwrap();
        b.state.update("work", &room, answer, &[], String::new(), &b.file).unwrap();
        assert!(b.state.live[&room].claim.is_none());
        assert!(b.view().error.unwrap().contains("Identity unavailable"));
        assert_eq!(b.view().todo_people[&guest], proof.authority.author);
        assert!(matches!(a.state.handle(&guest, request(Some(1)), 3, &a.file).unwrap(), ProjectReply::Synced { people: None, .. }));
        let mut target = Room::create("another", &host, "Host").unwrap();
        let contact = a.state.local.contacts(&target).pop().unwrap();
        let mut live = Live::default();
        let code = a.state.local.invite_contact(&mut target, &mut live, 1, contact.source, contact.alias, false).unwrap();
        let nonce = code.split('.').nth(3).unwrap();
        assert!(live.knock(&guest, nonce, "B", 2).is_err(), "stripping the restriction cannot work");
        assert!(b.state.local.join_team("other", "B", &code, Some(&Keys::new([2;32]))).is_err());
        let joined = b.state.local.join_team("other", "B", &code, Some(&keys)).unwrap();
        let signed = joined.waiting.unwrap().1;
        assert!(live.knock(&c.id(), &signed, "B", 3).is_err());
        live.knock(&guest, &signed, "B", 3).unwrap();
        assert!(target.member(&guest).is_err(), "requires separate host approval");
        target.manage(&mut live, TeamChange::Admit { id: guest.clone(), allow: true, computers: None }, 4).unwrap();
        assert!(!target.member(&guest).unwrap().comment);
        target.issue(&admin).unwrap();
        assert!(!target.witness(&admin, &guest, *proof).unwrap());
        let new_claim = target.claim(&guest, &keys).unwrap();
        assert_ne!(new_claim.authority.author, b.view().todo_people[&guest]);
    }

    #[test]
    fn one_direct_message_has_a_pinned_private_audience_and_independent_receipts() {
        use crate::sharing::account::Keys;
        let (mut a, mut b, mut c) = team();
        let (admin, sender, first, second) = (a.key.clone(), a.id(), b.id(), c.id());
        for id in [&first, &second] {
            let claim = a.room().claim(id, &Keys::new([29;32])).unwrap();
            a.edit().witness(&admin, id, *claim).unwrap();
        }
        // A stale manual unlink must not index a nonexistent link profile
        // for computers already grouped by a restored person key.
        a.talk(&mut b);
        assert!(b.link(TeamChange::UnlinkIdentity { device: second.clone() }).is_err());
        let group = a.room().destinations(&first);
        assert_eq!(group.len(), 2);
        let post = super::super::tests::post(&sender, TeamTopic::Direct { to: first.clone() }).post;
        a.edit().direct_all(&sender, &first, &group, post.clone(), 7).unwrap();
        assert_eq!(a.view().messages.len(), 1);
        assert_eq!(a.room().outbox.len(), 2);
        for node in [&mut b, &mut c] {
            let id = node.id();
            let m = a.room().outbox.iter().find(|m| matches!(&m.post.topic, TeamTopic::Direct { to } if *to == id)).unwrap().clone();
            assert!(node.edit().receive(&sender, m.clone(), Some(&id), 8).unwrap());
            assert!(!node.edit().receive(&sender, m, Some(&id), 9).unwrap());
            assert_eq!(node.view().messages.len(), 1);
        }
        assert!(a.room().history.as_ref().unwrap().logs.is_empty());
        let before = a.room().clone();
        let mut remaining = before.clone();
        let mut live = Live::default();
        remaining.remove(&mut live, &first).unwrap();
        remaining.issue(&admin).unwrap();
        remaining.guard_recipients(&before, &mut live, 12);
        assert_eq!(remaining.outbox.len(), 1, "losing the first device must not discard the other delivery");
        assert!(matches!(&remaining.outbox[0].post.topic, TeamTopic::Direct { to } if to == &second));
        let delivered = a.edit().outbox.remove(0);
        a.edit().direct.push(delivered);
        assert_eq!(a.view().messages.len(), 1);
        a.edit().remove(&mut Live::default(), &second).unwrap();
        assert!(a.edit().direct_all(&sender, &first, &group, post, 9).is_err());
    }

    #[test]
    fn team_todos_merge_across_guests_even_with_the_creator_asleep() {
        use crate::sharing::tasks::{TeamTodoEdit::*, TeamTodoStatus::*};
        let (mut a, mut b, mut c) = team();
        let (bk, ck, b_id, c_id) = (b.key.clone(), c.key.clone(), b.id(), c.id());
        let id = c.edit().change_todo(&c_id, &ck, None, Create { title: "Ship".into(), assignee: None }, 42).unwrap();
        c.talk(&mut b);
        let owner = b.view().todo_people[&c_id].clone();
        let assign = || Assign { after: id.clone(), assignee: Some(owner.clone()) };
        b.edit().change_todo(&b_id, &bk, Some(id.clone()), assign(), 1).unwrap();
        c.edit().change_todo(&c_id, &ck, Some(id.clone()), Status { after: id.clone(), status: Done }, 4).unwrap();
        for (mac, key, author, title) in [(&mut b, &bk, &b_id, "One"), (&mut c, &ck, &c_id, "Two")] {
            mac.edit().change_todo(author, key, Some(id.clone()), Rename { after: id.clone(), title: title.into() }, 44).unwrap();
        }
        b.talk(&mut c);
        assert_eq!(b.view().todos, c.view().todos);
        let todo = &b.view().todos[0];
        assert_eq!(todo.status, Done);
        assert_eq!(todo.assignee.as_ref(), Some(&owner));
        assert!(b.edit().change_todo(&b_id, &bk, Some(id.clone()), assign(), 45).is_err());
        b.edit().change_todo(&b_id, &bk, Some(id.clone()), Rename {
            after: todo.versions["title"].clone(), title: "Final".into(),
        }, 0).unwrap();
        b.talk(&mut a);
        assert_eq!(a.view().todos[0].title, "Final");
        assert!(a.view().messages.is_empty() && a.view().unread.is_empty());
        assert_eq!(a.room().badge(&a.id(), None, 99), 0);
        assert_eq!(a.view().todos, b.view().todos);
        a.edit().manage(&mut Live::default(), TeamChange::Role { id: c_id.clone(), comment: true }, 100).unwrap();
        a.grant();
        a.talk(&mut b);
        assert_ne!(b.view().todo_people[&c_id], owner);
        assert!(b.edit().change_todo(&b_id, &bk, Some(id.clone()), Assign {
            after: todo.versions["assignee"].clone(), assignee: Some(owner.clone())
        }, 101).is_err());
        assert_eq!(b.view().todos[0].title, "Final");
    }

    #[test]
    fn shared_bots_reach_everyone_through_another_guest_with_the_creator_asleep() {
        use crate::sharing::teambots::{Definition, Edit};
        let (mut a, mut b, mut c) = team();
        let write = |mac: &mut Computer, edit| { let (me, key) = (mac.id(), mac.key.clone()); mac.edit().write_bot(&me, &key, edit, 10).unwrap() };
        let what = Definition { name: "Deploys".into(), emoji: "🚀".into(), prompt: "Look after deploys.".into() };
        let id = write(&mut b, Edit::Share(what.clone()));
        write(&mut b, Edit::Copy { bot: id.clone(), on: id.clone() });
        b.talk(&mut c);
        let better = write(&mut c, Edit::Change { bot: id.clone(), after: id.clone(), to: Definition { prompt: "Look after staging.".into(), ..what } });
        write(&mut c, Edit::Copy { bot: id.clone(), on: better.clone() });
        write(&mut c, Edit::Know { bot: id.clone(), text: "Run migrate first.".into(), from: "#general".into(), by_hand: false, thread: String::new() });
        c.talk(&mut a);
        c.talk(&mut b);
        for mac in [&a, &b, &c] {
            let shared = mac.room().shared_bots();
            assert_eq!((shared.len(), shared[0].now.prompt.as_str(), shared[0].copies.len(), shared[0].memory.len()), (1, "Look after staging.", 2, 1));
            assert_eq!((&shared[0].copies[&b.id()].on, &shared[0].copies[&c.id()].on), (&id, &better));
            assert!(mac.view().messages.is_empty() && mac.view().unread.is_empty());
        }
    }

    #[test]
    fn all_projects_counts_match_the_room_without_marking_anything_read() {
        let (mut host, mut guest, _) = team();
        guest.say("Incoming");
        host.say("Mine");
        guest.talk(&mut host);
        let me = host.id();
        let mut live = Live::default();
        let pending = ProjectMember { id: guest.id(), name: "Pending".into(), comment: false };
        live.pending.push((pending, 30));
        let before = host.room().view(&me, &live, 10);
        assert_eq!(before.unread.len(), 1);
        assert_eq!(host.room().badge(&me, Some(&live), 10), before.unread.len() + before.pending.len());
        assert_eq!(host.room().badge(&me, Some(&live), 31), 1);
        assert_eq!(host.room().badge(&me, None, 31), 1);
        host.edit().mark_seen(before.unread);
        assert_eq!(host.room().badge(&me, None, 31), 0);
    }

    #[test]
    fn another_desktop_can_join_once_and_carry_work_while_the_original_is_asleep() {
        use crate::sharing::computers::claim;
        let (mut host, mut owner, mut viewer) = team();
        let mut mini = Computer::new("mini");
        let (h, a, b, id) = (host.id(), owner.id(), mini.id(), owner.room().id.clone());
        let primary = owner.key.clone();
        let admin = host.key.clone();
        let grant = |host: &mut Computer, list| host.edit().grant_computers(&admin, &mut Live::default(), &a, list);
        let proof = claim(&mini.key, &h, &id, &a);
        assert!(owner.edit().add_desktop(&primary, "personal", proof.clone(), None).is_err());
        owner.edit().computers.set_enabled(true);
        assert!(owner.edit().add_desktop(&primary, "personal", claim(&mini.key, &h, "other", &a), None).is_err());
        assert!(owner.edit().add_desktop(&primary, "personal", proof.clone(), None).unwrap());
        let list = owner.room().pending_computers(&a).unwrap();
        assert!(grant(&mut host, list.clone()).is_err(), "old invitations cover one computer");
        host.edit().computers.sponsors.entry(a.clone()).or_default();
        assert!(grant(&mut host, list.clone()).unwrap().0);
        assert!(!grant(&mut host, list.clone()).unwrap().0, "lost ack is safe");
        assert!(host.room().member(&b).unwrap().comment);
        owner.talk(&mut host);
        let grant_id = owner.room().identities.admissions[&b].clone();
        let enrolled = Some((b.clone(), grant_id));
        assert!(mini.state.local.accept_offer(&mini.key, "primary", "work", &h, &id, &a, true, enrolled).unwrap().1);
        let p = host.room().history.as_ref().unwrap().policy.clone().unwrap();
        mini.edit().accept_policy(&b, p).unwrap();
        assert!(!mini.room().publication.options.activity);
        let key = mini.key.clone();
        let (request, _) = mini.edit().request_link(&key).unwrap();
        assert!(owner.edit().add_desktop(&primary, "personal", proof.clone(), request).unwrap());
        owner.talk(&mut mini);
        assert_eq!(mini.room().person_id(&b), a);
        assert!(!mini.room().computers.include);
        owner.say("Before closing the lid");
        owner.talk(&mut mini);
        mini.say("The second computer is online");
        mini.talk(&mut viewer);
        assert_eq!(viewer.view().messages.len(), 2);
        assert_eq!(viewer.room().person_id(&b), a);
        let revision = owner.room().computers.revision;
        assert!(!owner.edit().computers.retain(None), "a damaged device list isn't an unlink");
        assert_eq!(owner.room().computers.revision, revision);
        assert_eq!(owner.room().computers.desktops.len(), 1);
        assert!(!owner.edit().computers.retain(Some(&[("personal".into(), "Desk".into(), false)])), "sleep keeps membership");
        assert!(owner.edit().computers.retain(Some(&[])), "unlink withdraws membership");
        assert!(grant(&mut host, owner.room().pending_computers(&a).unwrap()).unwrap().0);
        assert_eq!(grant(&mut host, list).unwrap(), (false, ComputerResult::Stale(revision + 1)));
        assert!(host.room().member(&b).is_err());
        assert!(host.room().member(&a).is_ok());
    }

    #[test]
    fn delegated_computers_follow_the_persons_role_and_removal() {
        use crate::sharing::computers::claim;
        let (mut host, _, mut viewer) = team();
        let (admin, owner, extra) = (host.key.clone(), viewer.id(), Computer::new("other"));
        let (h, b, id) = (host.id(), extra.id(), viewer.room().id.clone());
        let mut live = Live::default();
        let key = viewer.key.clone();
        viewer.edit().computers.set_enabled(true);
        viewer.edit().add_desktop(&key, "other", claim(&extra.key, &h, &id, &owner), None).unwrap();
        let list = viewer.room().pending_computers(&owner).unwrap();
        host.edit().computers.sponsors.entry(owner.clone()).or_default();
        host.edit().grant_computers(&admin, &mut live, &owner, list.clone()).unwrap();
        assert!(!host.room().member(&b).unwrap().comment);
        assert!(host.edit().manage(&mut live, TeamChange::Role { id: b.clone(), comment: true }, 0).is_err());
        host.edit().manage(&mut live, TeamChange::Role { id: owner.clone(), comment: true }, 0).unwrap();
        host.grant();
        assert!(host.room().member(&b).unwrap().comment);
        assert!(host.edit().grant_computers(&admin, &mut live, &owner, list.clone()).is_err(), "stale admission");
        host.edit().remove(&mut live, &owner).unwrap();
        host.grant();
        assert!(host.room().member(&b).is_err());
        assert!(host.edit().grant_computers(&admin, &mut live, &owner, list).is_err());
    }

    #[test]
    fn project_identity_needs_both_keys_and_can_travel_through_another_member() {
        let (mut a, mut b, mut c) = team();
        let (host, owner, device) = (a.id(), b.id(), c.id());
        assert!(a.link(TeamChange::RequestIdentity { owner: owner.clone() }).is_err());
        let code = c.link(TeamChange::RequestIdentity { owner: owner.clone() }).unwrap().unwrap();
        let request = c.room().identities.profiles[&device].clone();
        assert!(!serde_json::to_string(&request).unwrap().contains(&code.replace('-', "")));
        let mut altered = request.clone();
        altered.request.as_mut().unwrap().owner = host.clone();
        assert!(a.edit().install_identity(altered).is_err());
        let mut other = a.room().clone();
        other.id = peerproto::nonce();
        assert!(other.install_identity(request.clone()).is_err());
        let room = c.room().id.clone();
        assert!(c.state.packet(&room, &owner, 1).unwrap().batch.profiles.is_empty());
        c.talk(&mut a);
        a.talk(&mut b);
        assert!(a.view().identity.unwrap().requests.is_empty());
        assert_eq!(b.view().identity.unwrap().requests, vec![device.clone()]);
        assert_eq!(b.room().person_id(&device), device);
        let confirm = |code| TeamChange::ConfirmIdentity { device: device.clone(), code };
        assert!(a.link(confirm(code.clone())).is_err());
        assert!(b.link(confirm("wrong".into())).is_err());
        b.link(confirm(code)).unwrap();
        b.talk(&mut a);
        a.talk(&mut c);
        for computer in [&a, &b, &c] {
            assert_eq!(computer.view().identity.unwrap().owners[&device], owner);
            assert!(!computer.view().todo_people.contains_key(&device));
            assert_eq!(computer.view().todo_people[&owner], b.view().todo_people[&owner]);
            assert!(!computer.room().member(&device).unwrap().comment);
        }
        assert!(c.post(TeamTopic::Session { owner: host.clone(), id: "a".repeat(32) }, "no").is_err());
        c.say("mine");
        c.talk(&mut b);
        assert!(b.view().unread.is_empty());
        let disk = store::read::<Local>(&c.file, "team").unwrap().unwrap();
        assert_eq!(disk.rooms["work"].person_id(&device), owner);
        let dm = super::super::tests::post(&host, TeamTopic::Direct { to: device.clone() }).post;
        assert!(a.edit().direct_to(&host, &device, dm.clone(), 2).is_err());
        a.edit().direct_to(&host, &owner, dm, 2).unwrap();
        c.link(TeamChange::UnlinkIdentity { device: device.clone() }).unwrap();
        c.talk(&mut a);
        assert!(a.room().outbox.is_empty());
        assert!(a.view().error.is_some());
        assert!(!a.edit().install_identity(request).unwrap());
        assert!(a.view().identity.unwrap().owners.is_empty());
    }

    #[test]
    fn older_peers_can_finish_a_sync_without_identity_heads() {
        let (host, mut guest, viewer) = team();
        guest.link(TeamChange::RequestIdentity { owner: host.id() }).unwrap();
        let id = guest.room().id.clone();
        let mut old = viewer.state.packet(&id, &guest.id(), 1).unwrap();
        let have = guest.state.packet(&id, &viewer.id(), 1).unwrap().have;
        assert!(!caught_up(have.clone(), &old.have));
        old.have.identities = None;
        assert!(caught_up(have.clone(), &old.have));
        guest.state.apply_exchange(&id, &viewer.id(), old.clone(), 1, &guest.file).unwrap();
        assert!(guest.state.packet(&id, &viewer.id(), 1).unwrap().batch.profiles.is_empty());
        old.have.policy += 1;
        assert!(!caught_up(have, &old.have));
    }

    #[test]
    fn a_role_change_preserves_private_mail_waiting_on_the_host_and_another_guest() {
        let (mut host, mut guest, recipient) = team();
        let to = recipient.id();
        for sender in [&mut host, &mut guest] {
            sender.post(TeamTopic::Direct { to: to.clone() }, "waiting").unwrap();
        }
        let before = host.room().clone();
        let queued = guest.room().outbox.clone();
        let mut live = Live::default();
        host.edit().manage(&mut live, TeamChange::Role { id: to.clone(), comment: true }, 1).unwrap();
        host.grant();
        host.edit().guard_recipients(&before, &mut live, 1);
        host.talk(&mut guest);
        assert!(guest.room().member(&to).unwrap().comment);
        assert_eq!(guest.room().outbox, queued);
        assert_eq!(host.room().outbox, before.outbox);
    }

    #[test]
    fn project_identity_dismissal_and_new_grants_retire_old_codes() {
        let (mut a, mut b, mut c) = team();
        let (owner, device) = (b.id(), c.id());
        let request = || TeamChange::RequestIdentity { owner: owner.clone() };
        let confirm = |code| TeamChange::ConfirmIdentity { device: device.clone(), code };
        let old = c.link(request()).unwrap().unwrap();
        c.talk(&mut b);
        b.link(TeamChange::UnlinkIdentity { device: device.clone() }).unwrap();
        assert!(b.view().identity.unwrap().requests.is_empty());
        b.talk(&mut c);
        assert!(c.view().identity.unwrap().requesting.is_none());
        let code = c.link(request()).unwrap().unwrap();
        c.talk(&mut b);
        assert!(b.link(confirm(old)).is_err());
        b.link(confirm(code)).unwrap();
        b.talk(&mut a);
        let approved = b.room().identities.profiles[&owner].clone();
        b.link(TeamChange::UnlinkIdentity { device: device.clone() }).unwrap();
        b.talk(&mut c);
        assert!(!c.edit().install_identity(approved).unwrap());
        assert!(c.view().identity.unwrap().owners.is_empty());
        assert!(c.view().identity.unwrap().requesting.is_none());
        assert_eq!(a.room().person_id(&device), owner);
        let before = a.room().identities.profiles[&device].clone();
        a.edit().members.iter_mut().find(|m| m.id == device).unwrap().comment = true;
        a.grant();
        assert!(!a.edit().install_identity(before).unwrap());
        assert_eq!(a.room().person_id(&device), device);
    }

    #[test]
    fn hosted_project_identity_sync_handles_older_members_and_crossing_replies() {
        let (mut a, mut b, _) = team();
        let (host, device, room) = (a.id(), b.id(), a.room().id.clone());
        for computer in [&mut a, &mut b] {
            computer.edit().history = None;
            computer.edit().identities = Default::default();
        }
        let sync = |a: &mut Computer, b: &Computer, accepts_identities| {
            let identity = b.room().identities.profiles.get(&device).cloned();
            a.state.handle(&device, ProjectRequest::Sync { room: room.clone(), people: None, claim: None, presence: Default::default(),
                feed: None, known: String::new(), posts: vec![], after: 0, identity, accepts_identities }, 1, &a.file).unwrap()
        };
        let apply = |b: &mut Computer, reply| b.state.update("work", &room, reply, &[], String::new(), &b.file).unwrap();
        assert!(matches!(sync(&mut a, &b, false), ProjectReply::Synced { identities: None, .. }));
        let reply = sync(&mut a, &b, true);
        apply(&mut b, reply);
        let code = b.link(TeamChange::RequestIdentity { owner: host.clone() }).unwrap().unwrap();
        sync(&mut a, &b, true);
        a.link(TeamChange::ConfirmIdentity { device: device.clone(), code }).unwrap();
        let reply = sync(&mut a, &b, true);
        apply(&mut b, reply);
        assert_eq!(b.room().person_id(&device), host);
        let stale = sync(&mut a, &b, true);
        b.link(TeamChange::UnlinkIdentity { device: device.clone() }).unwrap();
        apply(&mut b, stale);
        assert_eq!(b.room().person_id(&device), device);
        sync(&mut a, &b, true);
        assert_eq!(a.room().person_id(&device), device);
    }

    /// Opt in to the real iroh transport. Two temporary keys and synthetic posts only.
    /// The creator never starts a listener, and no personal endpoint is involved.
    #[test]
    #[ignore]
    fn project_guests_without_creator() {
        fn online(c: Computer) -> Arc<Service> {
            let s = Arc::new(Service {
                engine: Handle::over(crate::model::Board::default()), path: c.file,
                net: Iroh::for_projects(c.key.clone()).unwrap(), secret: c.key,
                worker: OnceLock::new(), state: Mutex::new(c.state),
            });
            assert!(s.net.online(Duration::from_secs(30)));
            let listener = s.clone();
            std::thread::spawn(move || listener.listen());
            s
        }
        let (a, mut b, mut c) = team();
        b.say("from b");
        c.say("from c");
        b.post(TeamTopic::Direct { to: c.id() }, "private").unwrap();
        let (id, peer) = (a.room().id.clone(), c.id());
        let (sender, recipient) = (online(b), online(c));
        sender.exchange(&id, &peer).unwrap();
        sender.deliver("work", &id).unwrap();
        let primary = sender.lock().local.me.clone();
        let code = recipient.lock().local.rooms.get_mut("work").unwrap()
            .link_identity(&recipient.secret, TeamChange::RequestIdentity { owner: primary.clone() }).unwrap().unwrap();
        recipient.exchange(&id, &primary).unwrap();
        sender.lock().local.rooms.get_mut("work").unwrap()
            .link_identity(&sender.secret, TeamChange::ConfirmIdentity { device: peer.clone(), code }).unwrap();
        sender.exchange(&id, &peer).unwrap();
        for computer in [sender, recipient] {
            let st = computer.lock();
            let room = &st.local.rooms["work"];
            assert_eq!(room.history.as_ref().unwrap().logs.values().map(Vec::len).sum::<usize>(), 2);
            assert_eq!(room.person_id(&peer), primary);
            assert_eq!(room.direct.len(), 1);
            assert!(room.outbox.is_empty());
            drop(st);
            computer.net.close();
        }
        assert!(a.view().messages.is_empty());
    }

    #[test]
    fn enrolment_is_versioned_and_approval_and_revocation_require_the_creator() {
        let (mut host, mut guest) = (Computer::new("admin"), Computer::new("guest"));
        let (admin, member) = (host.id(), guest.id());
        let mut r = Room::create("work", &admin, "A").unwrap();
        let id = r.id.clone();
        let mut live = Live::default();
        r.history = Some(Default::default());
        r.issue(&host.key).unwrap();
        let code = r.manage(&mut live, TeamChange::Invite { comment: false }, 10).unwrap().unwrap();
        assert!(code.starts_with("cap2."));
        host.state.local.add("work", r).unwrap();
        host.state.live.insert(id.clone(), live);
        let r = Room::join("work", &member, "B", &code).unwrap();
        let (name, secret) = r.waiting.clone().unwrap();
        guest.state.local.add("work", r).unwrap();
        let old = ProjectRequest::Join { computers: None, room: id.clone(), secret: secret.clone(), name: name.clone() };
        assert!(host.state.handle(&member, old, 11, &host.file).is_err());
        let enroll = || ProjectRequest::Enroll { room: id.clone(), secret: secret.clone(), name: name.clone() };
        let reply = host.state.handle(&member, enroll(), 12, &host.file).unwrap();
        assert!(matches!(reply, ProjectReply::Waiting));
        guest.state.update("work", &id, reply, &[], String::new(), &guest.file).unwrap();
        assert!(guest.room().waiting.is_some());
        let mut live = host.state.live.remove(&id).unwrap();
        host.edit().manage(&mut live, TeamChange::Admit { id: member.clone(), allow: true, computers: None }, 13).unwrap();
        host.grant();
        let reply = host.state.handle(&member, enroll(), 14, &host.file).unwrap();
        assert!(matches!(reply, ProjectReply::Approved(_)));
        guest.state.update("work", &id, reply, &[], String::new(), &guest.file).unwrap();
        assert!(!guest.room().member(&member).unwrap().comment);
        assert!(guest.room().waiting.is_none());
        let legacy = ProjectRequest::Leave { room: id.clone() };
        assert!(host.state.handle(&member, legacy, 15, &host.file).is_err());
        let packet = guest.state.packet(&id, &admin, 16).unwrap();
        assert!(matches!(host.state.answer_exchange(&member, &id, packet.clone(), &host.file).unwrap(), ProjectReply::Exchange(_)));
        host.edit().remove(&mut live, &member).unwrap();
        host.grant();
        assert!(matches!(host.state.answer_exchange(&member, &id, packet.clone(), &host.file).unwrap(), ProjectReply::Denied));
        guest.state.denied(&id, "another member", &guest.file).unwrap();
        assert!(!guest.room().revoked);
        guest.state.denied(&id, &admin, &guest.file).unwrap();
        assert!(guest.room().revoked);
        host.state.local.rooms.clear();
        assert!(matches!(host.state.answer_exchange(&member, &id, packet, &host.file).unwrap(), ProjectReply::Denied));
    }

    #[test]
    fn leaving_with_the_creator_asleep_withdraws_activity_and_retries_across_restart() {
        let (mut a, mut b, mut c) = team();
        let (room, who, key) = (b.room().id.clone(), b.id(), b.key.clone());
        let feed = ProjectFeed { worktrees: vec![], todos: vec![SharedTask { id: "t".into(), title: "Details".into(), done: false }], prs: None };
        b.edit().history.as_mut().unwrap().publish(&room, &key, feed).unwrap();
        b.say("public");
        b.talk(&mut c);
        assert_eq!(c.view().cached.len(), 1);
        assert!(b.state.local.leave("work", &key).unwrap().is_none());
        b.state.local.save(&b.file).unwrap();
        b.state.local = store::read::<Local>(&b.file, "team").unwrap().unwrap();
        assert!(b.state.local.rooms.is_empty());
        let d = b.state.local.departures[&room].clone();
        assert_eq!(d.targets.len(), 2);
        assert!(!serde_json::to_string(&d).unwrap().contains("Details"));
        let withdraw = |receiver: &mut Computer| receiver.state.withdraw(&who, &room, &d.stream, d.clear.clone(), &receiver.key, &receiver.file);
        let mut bad = d.clear.clone();
        bad.proof.revision += 3;
        assert!(c.state.withdraw(&who, &room, &d.stream, bad, &c.key, &c.file).is_err());
        assert!(matches!(withdraw(&mut c).unwrap(), ProjectReply::Delivered));
        assert!(c.view().cached.is_empty());
        assert_eq!(c.view().messages.len(), 1);
        b.state.acknowledge(&room, &d.stream, &c.id(), &b.file).unwrap();
        assert_eq!(b.state.local.departures[&room].targets, BTreeSet::from([a.id()]));
        assert!(matches!(withdraw(&mut a).unwrap(), ProjectReply::Delivered));
        assert!(a.room().member(&who).is_err());
        assert!(matches!(withdraw(&mut a).unwrap(), ProjectReply::Delivered));
        b.state.acknowledge(&room, &d.stream, &a.id(), &b.file).unwrap();
        assert!(b.state.local.departures.is_empty());
        a.edit().members.push(ProjectMember { id: who.clone(), name: "B".into(), comment: true });
        a.grant();
        withdraw(&mut a).unwrap();
        assert!(a.room().member(&who).is_ok());
    }

    #[test]
    fn a_computer_says_what_it_shares_and_a_teammate_has_that_as_last_said_while_its_away() {
        let (_, mut b, mut c) = team();
        let (room, key) = (b.room().id.clone(), b.key.clone());
        b.edit().publication.options = super::super::super::PublishOptions { activity: true, titles: true, helpers: true, agent_asks: true, ..Default::default() };
        let feed = ProjectFeed { worktrees: vec![], todos: vec![SharedTask { id: "t".into(), title: "A task".into(), done: false }], prs: None };
        b.edit().history.as_mut().unwrap().publish(&room, &key, feed).unwrap();
        b.talk(&mut c);
        let chose = Some(ShareChoices { activity: true, titles: true, helpers: true, ..Default::default() });
        let online = c.room().view(&c.id(), &c.state.live[&room], 2);
        assert_eq!(online.active.iter().find(|a| a.member == b.id()).map(|a| a.presence.shares), Some(chose));
        assert_eq!((c.view().cached[0].member.clone(), c.view().cached[0].presence.shares), (b.id(), chose));
        // One that shares nothing says so, which its work alone doesn't.
        let nothing = b.room().view(&b.id(), &b.state.live[&room], 2);
        assert_eq!(nothing.active.iter().find(|a| a.member == c.id()).map(|a| a.presence.shares), Some(Some(ShareChoices::default())));
        // Away, that's still what's known of it, though the work it last published is none.
        let key = c.key.clone();
        c.edit().history.as_mut().unwrap().publish(&room, &key, ProjectFeed::default()).unwrap();
        c.state.live.entry(room.clone()).or_default().dashboards = Some(vec![SharedDashboard { id: "d".repeat(32), hash: "a".repeat(64) }]);
        c.talk(&mut b);
        let away = b.view().cached.into_iter().find(|a| a.member == c.id()).unwrap();
        assert_eq!((away.presence.shares, away.presence.dashboards.map(|d| d.len())), (Some(ShareChoices::default()), Some(1)));
        // One not heard from since Codealong started, whose last published work is none, isn't listed.
        b.state.live.clear();
        assert!(b.view().cached.iter().all(|a| a.member != c.id()));
    }

    #[test]
    fn a_closed_chain_replicates_in_complete_proven_pages() {
        let (mut a, mut b, mut c) = team();
        for i in 0..39 { b.say(&i.to_string()); }
        b.talk(&mut a);
        a.edit().remove(&mut Live::default(), &b.id()).unwrap();
        a.grant();
        let h = a.room().history.as_ref().unwrap();
        let p = h.policy.clone().unwrap();
        let ends = p.closed.values().next().unwrap();
        assert_eq!(ends.iter().map(|(n, _)| *n).collect::<Vec<_>>(), [32, 39]);
        let me = c.id();
        c.edit().accept_policy(&me, p).unwrap();
        let id = a.room().id.clone();
        let mut packet = a.state.packet(&id, &me, 1).unwrap();
        packet.batch = h.batch(&c.room().history.as_ref().unwrap().heads()).unwrap();
        packet.batch.posts.pop();
        assert!(c.state.apply_exchange(&id, &a.id(), packet, 1, &c.file).is_err());
        assert!(c.view().messages.is_empty());
        a.talk(&mut c);
        assert_eq!(a.view().messages, c.view().messages);
    }

    #[test]
    fn a_future_dated_message_cannot_advance_another_writers_clock() {
        let (mut a, mut b, _) = team();
        let (id, key) = (a.id(), a.key.clone());
        let post = TeamPost { topic: TeamTopic::Channel { name: "general".into() }, body: "fast clock".into(),
            anchor: None, reply: None, mention: vec![], link: None, action: PostAction::Discuss, carries: None };
        a.edit().write(&id, &key, post, 1_000_000_000).unwrap();
        a.talk(&mut b);
        b.say("now");
        b.say("next");
        let at: Vec<_> = b.view().messages.iter().filter(|m| m.author == b.id()).map(|m| m.at).collect();
        assert_eq!(at, [1234, 1235]);
    }

    #[test]
    fn a_forked_stream_cannot_block_an_unrelated_members_updates() {
        let (mut a, mut b, mut c) = team();
        let before = b.state.local.clone();
        b.say("one");
        b.talk(&mut a);
        b.state.local = before;
        b.say("other history");
        b.talk(&mut c);
        c.say("independent");
        a.talk(&mut c);
        assert!(a.view().messages.iter().any(|m| m.post.body == "independent"));
        assert!(!a.view().messages.iter().any(|m| m.post.body == "other history"));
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
        let feed = ProjectFeed { worktrees: vec![], todos: vec![SharedTask { id: "t".into(), title: "A task".into(), done: false }], prs: None };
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
        let live = Live { error: Some("Could not sync".into()), ..Default::default() };
        assert_eq!(b.room().view(&b.id(), &live, 9).error.as_deref(), Some("Could not sync"));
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
        let feed = ProjectFeed { worktrees: vec![], todos: vec![SharedTask { id: "t".into(), title: "Task".into(), done: false }], prs: None };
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
