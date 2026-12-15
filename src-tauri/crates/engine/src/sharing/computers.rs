//! One project membership can cover multiple desktops. The host gives each desktop
//! its own grant. Only the original member can nominate computers, and only after
//! approval by the host. Nothing here grants the host's administrative powers.
use std::collections::{BTreeMap, BTreeSet};
use anyhow::{anyhow, ensure, Result};
use codealong_peer::replication::{digest, Stamp};
use codealong_peer::sharing::{ComputerResult, Computers, ProjectMember, replica::Identity};
use iroh::SecretKey;
use serde::{Deserialize, Serialize};
use crate::peerproto;
use super::team::{Live, Room, TeamChange, LIMIT};

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub(super) struct Links {
    pub include: bool,
    // On the original computer. Persist the selection across disconnects and
    // lost acknowledgements. A sleeping computer is still linked.
    pub desktops: BTreeMap<String, Stamp>,
    pub revision: u64,
    pub applied: u64,
    // On the extra computer. Never offer a received membership to a third one.
    pub parent: Option<Parent>,
    // On the host only. Membership and the existing signed identity directory
    // still travel over the project connection, without personal device keys.
    // The desired set distinguishes a retry from a newly joined computer
    // starting its revision counter over at the same number.
    pub sponsors: BTreeMap<String, (u64, BTreeSet<String>)>,
    pub children: BTreeMap<String, String>,
    pub blocked: BTreeSet<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Parent {
    pub personal: String,
    pub owner: String,
    pub code: Option<String>,
}

impl Links {
    pub fn children_of(&self, owner: &str) -> Vec<String> {
        self.children.iter().filter(|(_, p)| *p == owner).map(|(id, _)| id.clone()).collect()
    }

    pub fn automatic(&self, me: &str) -> BTreeMap<String, String> {
        let mut map = self.children.clone();
        if let Some(p) = &self.parent { map.insert(me.into(), p.owner.clone()); }
        for proof in self.desktops.values() { map.insert(proof.author.clone(), me.into()); }
        map
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if !enabled && self.include {
            self.desktops.clear();
            self.revision += 1;
        }
        self.include = enabled;
    }

    pub fn acknowledge(&mut self, sent: u64, answer: ComputerResult) -> Result<()> {
        match answer {
            ComputerResult::Stale(latest) => {
                // A hosted team can still remember a membership after a lost Leave.
                // Retry the current selection, even if it changed while we waited.
                self.revision = self.revision.max(latest.checked_add(1).ok_or_else(|| anyhow!("Invalid membership revision."))?);
            }
            ComputerResult::Full => anyhow::bail!("The team is full or a computer already belongs to it. Retrying when space is available."),
            ComputerResult::Applied | ComputerResult::Removed => self.applied = sent,
        }
        Ok(())
    }

    pub fn retain(&mut self, linked: Option<&[(String, String, bool)]>) -> bool {
        let Some(linked) = linked else { return false };
        let count = self.desktops.len();
        self.desktops.retain(|key, _| linked.iter().any(|(k, _, _)| k == key));
        if self.desktops.len() == count { return false; }
        self.revision += 1;
        true
    }
}

// Prove possession of the separate project key to the primary and host.
// No team code or personal credential changes hands.
fn scope(host: &str, room: &str, owner: &str) -> String {
    format!("project/{host}/{room}/computer/{owner}/1")
}

pub(super) fn claim(key: &SecretKey, host: &str, room: &str, owner: &str) -> Stamp {
    Stamp::sign(key, &scope(host, room, owner), 1, digest(b"join"))
}

fn check(proof: &Stamp, host: &str, room: &str, owner: &str) -> Result<()> {
    proof.verify(&scope(host, room, owner))?;
    ensure!(proof.hash == digest(b"join") && proof.author != host && proof.author != owner, "Invalid project computer.");
    Ok(())
}

impl Room {
    pub fn pending_computers(&self, me: &str) -> Option<Computers> {
        let c = &self.computers;
        if c.parent.is_some() || c.revision == c.applied || self.member(me).is_err() { return None; }
        Some(Computers {
            admission: self.identities.admissions.get(me)?.clone(),
            revision: c.revision,
            devices: c.desktops.values().cloned().collect(),
        })
    }

    pub fn add_desktop(&mut self, key: &SecretKey, personal: &str, proof: Stamp, link: Option<(Identity, String)>) -> Result<bool> {
        let me = peerproto::key_hex(&key.public());
        self.member(&me)?;
        ensure!(self.computers.include && self.computers.parent.is_none() && self.person_id(&me) == me, "Computer sharing is off.");
        check(&proof, &self.host, &self.id, &me)?;
        let id = &proof.author;
        if let Some(before) = self.computers.desktops.get(personal) {
            ensure!(before == &proof, "The computer's project identity changed. Reconnect your computers.");
        } else {
            ensure!(self.computers.desktops.len() < LIMIT && self.member(id).is_err() &&
                self.computers.desktops.values().all(|p| p.author != *id), "Computer already enrolled.");
            self.computers.desktops.insert(personal.into(), proof);
            self.computers.revision += 1;
            return Ok(true);
        }
        // Use the same two signed declarations as manual linking. The code
        // traveled over a mutual desktop link, bound to this exact computer.
        let Some((profile, code)) = link else { return Ok(false) };
        if self.person_id(id) == me || self.member(id).is_err() { return Ok(false); }
        ensure!(profile.proof.author == *id, "Wrong project computer.");
        self.install_identity(profile)?;
        self.link_identity(key, TeamChange::ConfirmIdentity { device: id.clone(), code })?;
        Ok(true)
    }

    pub fn request_link(&mut self, key: &SecretKey) -> Result<(Option<(Identity, String)>, bool)> {
        let me = peerproto::key_hex(&key.public());
        let owner = self.computers.parent.as_ref().ok_or_else(|| anyhow!("Not a linked computer."))?.owner.clone();
        let Some(view) = self.identity_view(&me) else { return Ok((None, false)) };
        if self.person_id(&me) == owner {
            return Ok((None, self.computers.parent.as_mut().unwrap().code.take().is_some()));
        }
        let mut changed = false;
        if view.requesting.as_deref() != Some(&owner) || self.computers.parent.as_ref().unwrap().code.is_none() {
            let code = self.link_identity(key, TeamChange::RequestIdentity { owner })?;
            self.computers.parent.as_mut().unwrap().code = code;
            changed = true;
        }
        let code = self.computers.parent.as_ref().unwrap().code.clone().unwrap();
        Ok((Some((self.identities.profiles[&me].clone(), code)), changed))
    }

    /// A full desired list makes a lost reply safe. Commit withdrawals even
    /// when we have to wait for a free place to admit another computer.
    pub fn grant_computers(&mut self, key: &SecretKey, live: &mut Live, owner: &str, list: Computers) -> Result<(bool, ComputerResult)> {
        ensure!(peerproto::key_hex(&key.public()) == self.host && self.identities.admissions.get(owner) == Some(&list.admission),
            "Membership changed.");
        let parent = self.member(owner)?.clone();
        if owner != self.host && !self.computers.sponsors.contains_key(owner) {
            ensure!(list.devices.is_empty(), "This invitation was for one computer.");
            return Ok((false, ComputerResult::Applied));
        }
        ensure!(list.devices.len() <= LIMIT, "Too many computers.");
        for proof in &list.devices { check(proof, &self.host, &self.id, owner)?; }
        let requested: BTreeSet<_> = list.devices.into_iter().map(|p| p.author).collect();
        let mut changed = true;
        if let Some((revision, previous)) = self.computers.sponsors.get(owner) {
            if list.revision < *revision || (list.revision == *revision && previous != &requested) {
                return Ok((false, ComputerResult::Stale(*revision)));
            }
            changed = list.revision != *revision;
        }
        let old = self.computers.children_of(owner);
        for device in &old {
            if !requested.contains(device) {
                self.computers.children.remove(device);
                self.remove(live, device)?;
                changed = true;
            }
        }
        let mut answer = ComputerResult::Applied;
        for id in &requested {
            if old.contains(id) { continue; }
            if self.computers.blocked.contains(id) {
                if answer == ComputerResult::Applied { answer = ComputerResult::Removed; }
                continue;
            }
            if self.members.len() >= LIMIT || self.member(id).is_ok() {
                answer = ComputerResult::Full;
                continue;
            }
            let name = format!("Computer {}", &id[..8]);
            self.members.push(ProjectMember { id: id.clone(), name, comment: parent.comment });
            self.computers.children.insert(id.clone(), owner.into());
            changed = true;
        }
        if changed {
            self.computers.sponsors.insert(owner.into(), (list.revision, requested));
            self.issue(key)?;
            live.synced.clear();
        }
        Ok((changed, answer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hosted() -> (Room, SecretKey, String, Computers) {
        let key = SecretKey::generate();
        let me = peerproto::key_hex(&key.public());
        let mut room = Room::create("Work", &me, "Host").unwrap();
        room.issue(&key).unwrap();
        let proof = claim(&SecretKey::generate(), &me, &room.id, &me);
        let list = Computers { admission: room.identities.admissions[&me].clone(), revision: 5, devices: vec![proof] };
        (room, key, me, list)
    }

    #[test]
    fn a_fresh_counter_catches_up_without_acknowledging_the_wrong_selection() {
        let (mut room, key, me, mut list) = hosted();
        let mut live = Live::default();
        room.grant_computers(&key, &mut live, &me, list.clone()).unwrap();
        let old = list.devices.pop().unwrap();
        let mut links = Links { revision: 1, ..Default::default() };
        for revision in [1, 5] {
            list.revision = revision;
            let (changed, answer) = room.grant_computers(&key, &mut live, &me, list.clone()).unwrap();
            assert!(!changed && room.member(&old.author).is_ok());
            links.acknowledge(revision, answer).unwrap();
            assert_eq!((links.revision, links.applied), (6, 0));
        }
        list.revision = links.revision;
        let (_, answer) = room.grant_computers(&key, &mut live, &me, list).unwrap();
        links.acknowledge(6, answer).unwrap();
        assert_eq!(links.applied, 6);
        assert!(room.member(&old.author).is_err());
    }

    #[test]
    fn a_full_team_still_forgets_a_computer_and_keeps_the_rest_pending() {
        let (mut room, key, me, mut list) = hosted();
        let mut live = Live::default();
        for n in 2..LIMIT {
            let id = peerproto::key_hex(&SecretKey::generate().public());
            room.members.push(ProjectMember { id, name: n.to_string(), comment: false });
        }
        room.grant_computers(&key, &mut live, &me, list.clone()).unwrap();
        let forgotten = list.devices.pop().unwrap();
        list.revision += 1;
        list.devices = (0..2).map(|_| claim(&SecretKey::generate(), &me, &room.id, &me)).collect();
        let (changed, answer) = room.grant_computers(&key, &mut live, &me, list.clone()).unwrap();
        assert!(changed && room.member(&forgotten.author).is_err());
        assert_eq!(answer, ComputerResult::Full);
        assert!(room.computers.acknowledge(list.revision, answer).is_err());
        assert_eq!(room.grant_computers(&key, &mut live, &me, list.clone()).unwrap(), (false, ComputerResult::Full));
        let other = room.members[1].id.clone();
        room.remove(&mut live, &other).unwrap();
        assert_eq!(room.grant_computers(&key, &mut live, &me, list.clone()).unwrap(), (true, ComputerResult::Applied));
        assert!(list.devices.iter().all(|p| room.member(&p.author).is_ok()));
    }

    #[test]
    fn removing_one_computer_excludes_it_even_from_a_fresh_list() {
        let (mut room, key, me, mut list) = hosted();
        let mut live = Live::default();
        room.grant_computers(&key, &mut live, &me, list.clone()).unwrap();
        let id = list.devices[0].author.clone();
        room.computers.desktops.insert("personal".into(), list.devices[0].clone());
        room.remove(&mut live, &id).unwrap();
        list.revision += 1;
        let (_, answer) = room.grant_computers(&key, &mut live, &me, list).unwrap();
        assert_eq!(answer, ComputerResult::Removed);
        assert!(room.member(&id).is_err());
        live.removed_computer = true;
        assert!(room.view(&me, &live, 0).error.unwrap().contains("invitation"));
        live.error = Some("Activity is too large to share.".into());
        assert_eq!(room.view(&me, &live, 0).error, live.error);
        live.error = None;
        room.members.push(ProjectMember { id, name: "Back".into(), comment: false });
        assert_eq!(room.view(&me, &live, 0).error, None, "a fresh invitation retires the reminder");
    }
}
