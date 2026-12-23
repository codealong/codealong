//! Bootstrap over already linked desktops only. Once admitted, the extra
//! computer syncs independently through the ordinary project endpoint.
use super::*;
use super::super::computers::{claim, Parent};
use crate::peers::Peers;
use std::sync::mpsc::{sync_channel, SyncSender};
use std::time::Instant;

static LINKS: OnceLock<SyncSender<(String, u64, ComputerLink)>> = OnceLock::new();

pub(crate) fn computer_link(key: &str, serial: u64, update: ComputerLink) {
    if let Some(sender) = LINKS.get() {
        // The next periodic offer retries a dropped packet.
        let _ = sender.try_send((key.into(), serial, update));
    }
}

pub(super) fn start(engine: Handle, peers: Peers) {
    let (tx, rx) = sync_channel(32);
    if LINKS.set(tx).is_err() { return; }
    std::thread::spawn(move || {
        let mut next = Instant::now();
        loop {
            if Instant::now() >= next {
                next = Instant::now() + Duration::from_secs(8);
                if let Some(s) = SERVER.get() { s.offer_links(&peers); }
            }
            if let Ok((key, serial, update)) = rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
                if !peers.team_connection(&key, serial) { continue; }
                if let Err(e) = receive_link(&engine, &peers, &key, serial, update) {
                    eprintln!("Joining a team on linked computers: {e:#}");
                }
            }
        }
    });
}

fn receive_link(engine: &Handle, peers: &Peers, personal: &str, serial: u64, packet: ComputerLink) -> Result<()> {
    match packet {
        ComputerLink::Offer { project, host, room, owner, replicated, admitted } => {
            ensure!(token(&host) && token(&room) && token(&owner), "Invalid project link.");
            if !super::super::configured(config::current()?.as_ref(), &engine.board(), &project) { return Ok(()); }
            let Some(s) = service(engine, true)? else { return Ok(()) };
            if !peers.team_connection(personal, serial) { return Ok(()); }
            let mut st = s.lock();
            let mut next = st.local.clone();
            let (accept, changed) = next.accept_offer(&s.secret, personal, &project, &host, &room, &owner, replicated, admitted)?;
            if changed {
                next.save(&s.path)?;
                st.local = next;
                st.live.entry(room.clone()).or_default().expired = false;
                s.prompt();
            }
            drop(st);
            if let Some(link) = accept {
                let proof = claim(&s.secret, &host, &room, &owner);
                peers.team_link(personal, ComputerLink::Claim { project, room, proof, link });
            }
        }
        ComputerLink::Claim { project, room, proof, link } => {
            let Some(s) = SERVER.get() else { return Ok(()) };
            let mut st = s.lock();
            let mut next = st.local.clone();
            let Some(r) = next.rooms.get_mut(&project).filter(|r| r.id == room) else { return Ok(()) };
            if r.add_desktop(&s.secret, personal, proof, link)? {
                next.save(&s.path)?;
                st.local = next;
                st.live.entry(room).or_default().synced.clear();
                s.prompt();
            }
        }
    }
    Ok(())
}

// None declines an offer. Some(None) asks the primary for admission. After
// receiving our own grant we can sign the existing two-party name link.
type Acceptance = Option<Option<(replica::Identity, String)>>;
impl Local {
    pub(super) fn accept_offer(&mut self, key: &iroh::SecretKey, personal: &str, project: &str, host: &str, room: &str,
        owner: &str, replicated: bool, admitted: Option<(String, String)>) -> Result<(Acceptance, bool)> {
        if self.declined_links.contains(room) || self.departures.contains_key(room) { return Ok((None, false)); }
        if self.me == host || self.me == owner || self.rooms.iter().any(|(p, r)| p != project && r.id == room) {
            return Ok((None, false));
        }
        if let Some(r) = self.rooms.get_mut(project) {
            if r.id != room || r.host != host || r.history.is_some() != replicated ||
                !r.computers.parent.as_ref().is_some_and(|p| p.personal == personal && p.owner == owner) {
                return Ok((None, false));
            }
            if !r.revoked {
                if r.person_id(&self.me) == owner && r.computers.parent.as_ref().unwrap().code.is_none() { return Ok((None, false)); }
                let (link, changed) = r.request_link(key)?;
                return Ok((Some(link), changed));
            }
            if admitted.as_ref().is_some_and(|(_, admission)| r.identities.admissions.get(&self.me) == Some(admission)) {
                return Ok((None, false));
            }
        }
        if !admitted.is_some_and(|(id, admission)| id == self.me && token(&admission)) {
            return Ok((Some(None), false));
        }
        // The host has granted this exact key membership already. The ordinary
        // join request authenticates that key, without a reusable invitation.
        if let Some(r) = self.rooms.get_mut(project) {
            // A fresh grant after turning the option back on. Keep the user's
            // history and require a fresh publication preview on re-admission,
            // and each dashboard to be shared again.
            r.revoked = false;
            r.waiting = Some(("Computer".into(), String::new()));
            r.publication = super::super::Publication::new(project);
            r.dashboards.clear();
            r.computers.parent.as_mut().unwrap().code = None;
            return Ok((None, true));
        }
        let mut r = Room::connecting(project, &self.me, "Computer", host, room, replicated, "")?;
        r.computers.parent = Some(Parent { personal: personal.into(), owner: owner.into(), code: None });
        self.rooms.insert(project.into(), r);
        Ok((None, true))
    }
}

impl Service {
    fn offer_links(&self, peers: &Peers) {
        let desktops = peers.desktops();
        let projects: Vec<_> = self.lock().local.rooms.keys().cloned().collect();
        for project in projects {
            if let Err(e) = self.offer_project(peers, desktops.as_deref(), &project) {
                let mut st = self.lock();
                if let Some(r) = st.local.rooms.get(&project) {
                    let id = r.id.clone();
                    st.live.entry(id).or_default().computer_error = Some(format!("Couldn’t include linked computers. {e}"));
                }
            }
        }
    }

    pub(super) fn offer_project(&self, peers: &Peers, desktops: Option<&[(String, String, bool)]>, project: &str) -> Result<()> {
        let mut st = self.lock();
        let Some(r) = st.local.rooms.get(project) else { return Ok(()) };
        let me = st.local.me.clone();
        if r.computers.parent.is_some() || r.member(&me).is_err() || r.person_id(&me) != me { return Ok(()); }
        if !r.computers.include && r.computers.revision == r.computers.applied { return Ok(()); }
        let mut c = r.computers.clone();
        if c.retain(desktops) {
            let mut next = st.local.clone();
            next.rooms.get_mut(project).unwrap().computers = c;
            next.save(&self.path)?;
            st.local = next;
        }
        let r = &st.local.rooms[project];
        let (host, room) = (r.host.clone(), r.id.clone());
        let list = r.pending_computers(&me);
        let mut offers = vec![];
        let mut names = BTreeMap::new();
        for (personal, name, online) in desktops.unwrap_or_default() {
            if let Some(p) = r.computers.desktops.get(personal) { names.insert(p.author.clone(), name.clone()); }
            if !online || !r.computers.include { continue; }
            let known = r.computers.desktops.get(personal);
            if known.is_some_and(|proof| r.person_id(&proof.author) == me) { continue; }
            let admitted = known.and_then(|proof|
                r.identities.admissions.get(&proof.author).map(|a| (proof.author.clone(), a.clone())));
            offers.push((personal, ComputerLink::Offer {
                project: project.into(), host: host.clone(), room: room.clone(), owner: me.clone(),
                replicated: r.history.is_some(), admitted,
            }));
        }
        st.live.entry(room.clone()).or_default().desktop_names = names;
        drop(st);
        for (personal, offer) in offers { peers.team_link(personal, offer); }
        let Some(list) = list else { return Ok(()) };
        let revision = list.revision;
        let answer = if me == host {
            self.set_computers(&room, &me, list)?
        } else {
            let reply = self.ask(&host, ProjectRequest::Join {
                room: room.clone(), name: String::new(), secret: String::new(), computers: Some(list),
            })?;
            let ProjectReply::Computers(answer) = reply else {
                bail!("The host needs to approve linked computers with a current version.");
            };
            answer
        };
        let mut st = self.lock();
        let mut next = st.local.clone();
        let Some(r) = next.rooms.get_mut(project).filter(|r| r.id == room) else { return Ok(()) };
        r.computers.acknowledge(revision, answer)?;
        next.save(&self.path)?;
        st.local = next;
        let live = st.live.entry(room).or_default();
        live.computer_error = None;
        live.removed_computer = answer == ComputerResult::Removed;
        Ok(())
    }

    pub(super) fn set_computers(&self, room: &str, actor: &str, list: Computers) -> Result<ComputerResult> {
        let mut st = self.lock();
        let mut next = st.local.clone();
        let (project, r) = next.rooms.iter_mut().find(|(_, r)| r.id == room).ok_or_else(|| anyhow!("No such team."))?;
        let mut live = st.live.get(room).cloned().unwrap_or_default();
        let (changed, answer) = r.grant_computers(&self.secret, &mut live, actor, list)?;
        if changed {
            r.guard_recipients(&st.local.rooms[project], &mut live, now_ms());
            next.save(&self.path)?;
            st.local = next;
            st.live.insert(room.into(), live);
            self.prompt();
        }
        Ok(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::SecretKey;

    #[test]
    fn offers_cannot_replace_a_different_team_or_a_deliberate_departure() {
        let key = SecretKey::generate();
        let me = peerproto::key_hex(&key.public());
        let owner = peerproto::key_hex(&SecretKey::generate().public());
        let id = peerproto::nonce();
        let admission = peerproto::nonce();
        let mut local = Local { me: me.clone(), ..Default::default() };
        let ask = |l: &mut Local, party: &str, room: &str| {
            l.accept_offer(&key, party, "App", &owner, room, &owner, false, Some((me.clone(), admission.clone()))).unwrap()
        };
        let (request, changed) = local.accept_offer(&key, "home", "App", &owner, &id, &owner, false, None).unwrap();
        assert!(request.is_some() && !changed && local.rooms.is_empty(), "wait for admission before joining");
        assert!(ask(&mut local, "home", &id).1);
        assert!(ask(&mut local, "other", &id).0.is_none());
        assert!(ask(&mut local, "home", &peerproto::nonce()).0.is_none());
        let room = &local.rooms["App"];
        assert_eq!(room.id, id);
        assert_eq!(room.publication.options, PublishOptions::default());
        assert!(room.computers.parent.is_some());
        // Admitted again after being removed, it publishes nothing it did before.
        let mut again = local.clone();
        let r = again.rooms.get_mut("App").unwrap();
        r.revoked = true;
        r.publication.options.activity = true;
        r.dashboards.insert("d-1".into());
        let anew = Some((me.clone(), peerproto::nonce()));
        assert!(again.accept_offer(&key, "home", "App", &owner, &id, &owner, false, anew).unwrap().1);
        let r = &again.rooms["App"];
        assert!(!r.revoked && !r.publication.options.activity && r.dashboards.is_empty());
        let mut revoked = local.clone();
        revoked.rooms.get_mut("App").unwrap().revoked = true;
        revoked.leave("App", &key).unwrap();
        let fresh = Some((me.clone(), peerproto::nonce()));
        assert!(revoked.accept_offer(&key, "home", "App", &owner, &id, &owner, false, fresh).unwrap().1,
            "leaving after revocation allows a fresh admission");
        local.leave("App", &key).unwrap();
        let mut restored: Local = serde_json::from_slice(&serde_json::to_vec(&local).unwrap()).unwrap();
        assert!(!ask(&mut restored, "home", &id).1);
        assert!(restored.rooms.is_empty());
    }
}
