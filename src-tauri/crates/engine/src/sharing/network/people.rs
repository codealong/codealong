//! A proof goes only to an authenticated creator that understands people.
//! Relay peers only ever distribute the resulting signed public directory.
use super::*;

impl Service {
    pub(super) fn prepare_person(&self, project: &str, room: &str) -> Result<()> {
        if crate::os::in_tests() { return Ok(()); }
        {
            let state = self.lock();
            let Some(r) = state.local.rooms.get(project).filter(|r| r.id == room) else { return Ok(()) };
            // Automatic children take the identity of their sponsor through
            // the existing two-sided computer link. They need no recovery seed.
            if r.computers.parent.is_some() || r.waiting.is_some() || r.member(&state.local.me).is_err() { return Ok(()); }
        }
        self.apply_person(project, room, &super::super::account::keys(true)?)
    }

    pub(super) fn apply_person(&self, project: &str, room: &str, keys: &super::super::account::Keys) -> Result<()> {
        let mut state = self.lock();
        let Some(r) = state.local.rooms.get(project).filter(|r| r.id == room) else { return Ok(()) };
        let me = &state.local.me;
        if r.computers.parent.is_some() || r.waiting.is_some() || r.member(me).is_err() { return Ok(()); }
        if let Some(alias) = r.alias(me) {
            ensure!(peerproto::key_hex(&keys.authority(&r.host, room).public()) == alias,
                "This membership uses another identity. Restore it in Settings › Devices.");
        }
        let claim = r.claim(me, keys);
        if me != &r.host {
            state.live.entry(room.into()).or_default().claim = claim;
        } else if claim.is_some() || r.identities.admissions.get(me).is_none() {
            let mut next = state.local.clone();
            let r = next.rooms.get_mut(project).unwrap();
            if r.history.is_none() { r.host_admissions(); }
            if let Some(claim) = r.claim(me, keys) { r.witness(&self.secret, me, *claim)?; }
            next.save(&self.path)?;
            state.local = next;
        }
        Ok(())
    }

    pub(super) fn witness_claim(&self, actor: &str, request: &ProjectRequest) -> Result<()> {
        let (room, proof) = match request {
            ProjectRequest::Sync { room, claim: Some(proof), .. } => (room, proof),
            ProjectRequest::Exchange { room, update } => {
                let Some(proof) = &update.claim else { return Ok(()) };
                (room, proof)
            }
            _ => return Ok(()),
        };
        let mut state = self.lock();
        let Some((project, r)) = state.local.rooms.iter().find(|(_, r)| r.id == *room) else { return Ok(()) };
        if r.host != state.local.me || r.member(actor).is_err() || actor == r.host || r.computers.children.contains_key(actor) {
            return Ok(());
        }
        let project = project.clone();
        let State { local, live, .. } = &mut *state;
        let mut next = local.clone();
        let r = next.rooms.get_mut(&project).unwrap();
        if r.witness(&self.secret, actor, *proof.clone())? {
            r.guard_recipients(&local.rooms[&project], live.entry(room.clone()).or_default(), now_ms());
            next.save(&self.path)?;
            state.local = next;
        }
        Ok(())
    }
}
