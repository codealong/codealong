//! One project membership can cover multiple desktops. The host gives each desktop
//! its own grant. Only the original member can nominate computers, and only after
//! approval by the host. Nothing here grants the host's administrative powers.
use std::collections::{BTreeMap, BTreeSet};
use anyhow::{anyhow, ensure, Result};
use codealong_peer::replication::{digest, Stamp};
use codealong_peer::sharing::{Computers, ProjectMember, replica::Identity};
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
    pub sponsors: BTreeMap<String, u64>,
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
        self.include = enabled;
        if !enabled && !self.desktops.is_empty() {
            self.desktops.clear();
            self.revision += 1;
        }
    }

    pub fn retain(&mut self, linked: &[(String, String, bool)]) -> bool {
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

    /// Run on a disposable copy under the host's lock. A full desired list
    /// handles revocation, and its revision makes retries and reordering safe.
    pub fn grant_computers(&mut self, key: &SecretKey, live: &mut Live, owner: &str, list: Computers) -> Result<bool> {
        ensure!(peerproto::key_hex(&key.public()) == self.host && self.identities.admissions.get(owner) == Some(&list.admission),
            "Membership changed.");
        let parent = self.member(owner)?.clone();
        if owner != self.host && !self.computers.sponsors.contains_key(owner) {
            ensure!(list.devices.is_empty(), "This invitation was for one computer.");
            return Ok(false);
        }
        if list.revision <= self.computers.sponsors.get(owner).copied().unwrap_or_default() { return Ok(false); }
        ensure!(list.devices.len() < LIMIT, "Too many computers.");
        for proof in &list.devices { check(proof, &self.host, &self.id, owner)?; }
        let old = self.computers.children_of(owner);
        for device in &old {
            if !list.devices.iter().any(|p| &p.author == device) {
                self.computers.children.remove(device);
                self.remove(live, device)?;
            }
        }
        for proof in list.devices {
            let id = proof.author;
            if old.contains(&id) || self.computers.blocked.contains(&id) { continue; }
            ensure!(self.members.len() < LIMIT && self.member(&id).is_err(), "Computer already enrolled or the team is full.");
            let name = format!("Computer {}", &id[..8]);
            self.members.push(ProjectMember { id: id.clone(), name, comment: parent.comment });
            self.computers.children.insert(id, owner.into());
        }
        self.computers.sponsors.insert(owner.into(), list.revision);
        self.issue(key)?;
        live.synced.clear();
        Ok(true)
    }
}
