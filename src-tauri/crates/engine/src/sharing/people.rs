//! Admission and identity have distinct lifetimes. The creator witnesses each
//! proof on the authenticated device connection. A signed directory can then
//! travel with offline history. Only the current admission counts for a member.
//! Never turn a historical binding into permission to read, publish or receive.
use std::collections::BTreeMap;
use anyhow::{ensure, Result};
use codealong_peer::replication::{digest, Stamp};
use codealong_peer::sharing::replica::{Binding, People, PersonClaim};
use iroh::SecretKey;
use crate::peerproto;
use super::{account::Keys, team::{Room, token}};

fn hash(data: &impl serde::Serialize) -> String {
    digest(&serde_json::to_vec(data).expect("person record"))
}

fn key(room: &str, device: &str, admission: &str) -> String {
    // Exactly the token written by the first release of team todos.
    digest(format!("{room}/{device}/{admission}").as_bytes())
}

impl Room {
    fn scope(&self, kind: &str) -> String { format!("project/{}/{}/people/1/{kind}", self.host, self.id) }

    pub(super) fn admission_key(&self, device: &str) -> Option<String> {
        Some(key(&self.id, device, self.identities.admissions.get(device)?))
    }

    pub(super) fn binding(&self, device: &str) -> Option<&Binding> {
        let people = self.people.as_ref()?;
        people.entries.get(&self.admission_key(device)?).filter(|b| b.device == device)
    }

    pub(super) fn alias(&self, device: &str) -> Option<&str> {
        Some(&self.binding(device)?.claim.authority.author)
    }

    pub(super) fn claim(&self, device: &str, keys: &Keys) -> Option<Box<PersonClaim>> {
        let admission = self.identities.admissions.get(device)?;
        if self.binding(device).is_some_and(|b| b.claim.authority.revision >= keys.generation()) { return None; }
        let root = keys.authority(&self.host, &self.id);
        let signer = keys.signer(&self.host, &self.id, device);
        let revision = keys.generation();
        let authority = Stamp::sign(&root, &self.scope("delegate"), revision, peerproto::key_hex(&signer.public()));
        let signer = Stamp::sign(&signer, &self.scope("bind"), revision, key(&self.id, device, admission));
        Some(Box::new(PersonClaim { authority, signer, admission: admission.clone() }))
    }

    fn verify_claim(&self, device: &str, claim: &PersonClaim) -> Result<()> {
        let PersonClaim { authority, signer, admission } = claim;
        ensure!(token(device) && token(admission) && authority.revision > 0 && authority.revision == signer.revision
            && authority.hash == signer.author && signer.hash == key(&self.id, device, admission), "Invalid person proof.");
        authority.verify(&self.scope("delegate"))?;
        signer.verify(&self.scope("bind"))
    }

    pub(super) fn witness(&mut self, host: &SecretKey, actor: &str, claim: PersonClaim) -> Result<bool> {
        let name = self.member(actor)?.name.clone();
        if self.identities.admissions.get(actor) != Some(&claim.admission) { return Ok(false); }
        if let Some(old) = self.binding(actor) {
            ensure!(old.claim.authority.author == claim.authority.author, "This computer already represents another person.");
            if old.claim.authority.revision >= claim.authority.revision { return Ok(false); }
        }
        self.verify_claim(actor, &claim)?;
        let mut entries = self.people.as_ref().map(|p| p.entries.clone()).unwrap_or_default();
        entries.insert(claim.signer.hash.clone(), Binding { device: actor.to_string(), name, claim });
        self.certify(host, entries)?;
        Ok(true)
    }

    // Only issue() on the creator can carry an uninterrupted membership over
    // a permission change. remove() deletes the admission before issuing policy.
    pub(super) fn retain_people(&mut self, host: &SecretKey, old: BTreeMap<String, String>) -> Result<()> {
        let Some(people) = &self.people else { return Ok(()) };
        let mut entries = people.entries.clone();
        for (device, admission) in old {
            let Some(next) = self.admission_key(&device) else { continue };
            let previous = key(&self.id, &device, &admission);
            if previous == next { continue; }
            if let Some(binding) = people.entries.get(&previous) { entries.insert(next, binding.clone()); }
        }
        if entries.len() != people.entries.len() { self.certify(host, entries)?; }
        Ok(())
    }

    fn certify(&mut self, host: &SecretKey, entries: BTreeMap<String, Binding>) -> Result<()> {
        ensure!(peerproto::key_hex(&host.public()) == self.host, "Only the creator can witness identities.");
        ensure!(serde_json::to_vec(&entries)?.len() <= 2 * 1024 * 1024, "The person directory is full.");
        let proof = Stamp::sign(host, &self.scope("directory"), self.people_version() + 1, hash(&entries));
        self.people = Some(Box::new(People { entries, proof }));
        Ok(())
    }

    pub(super) fn people_version(&self) -> i64 {
        self.people.as_ref().map_or(0, |p| p.proof.revision)
    }

    pub(super) fn people_after(&self, seen: Option<i64>) -> Option<Box<People>> {
        seen.filter(|n| *n < self.people_version()).and_then(|_| self.people.clone())
    }

    pub(super) fn accept_people(&mut self, people: Box<People>) -> Result<bool> {
        if people.proof.revision <= self.people_version() { return Ok(false); }
        ensure!(people.proof.author == self.host && people.proof.hash == hash(&people.entries), "Invalid person directory.");
        people.proof.verify(&self.scope("directory"))?;
        for (token, binding) in &people.entries {
            if let Some(old) = self.people.as_ref().and_then(|p| p.entries.get(token)) {
                if old == binding { continue; }
                ensure!(old.device == binding.device && old.claim.authority.author == binding.claim.authority.author &&
                    old.claim.authority.revision < binding.claim.authority.revision, "Conflicting person proof.");
            }
            self.verify_claim(&binding.device, &binding.claim)?;
        }
        ensure!(self.people.as_ref().is_none_or(|old| old.entries.keys().all(|k| people.entries.contains_key(k))), "Incomplete person directory.");
        self.people = Some(people);
        Ok(true)
    }

    pub(super) fn resolve_todos(&self, todos: &mut [super::tasks::TeamTodo]) {
        let Some(people) = &self.people else { return };
        for task in todos {
            if let Some(binding) = task.assignee.as_ref().and_then(|s| people.entries.get(s)) {
                task.assignee = Some(binding.claim.authority.author.clone());
            }
        }
    }

    pub(super) fn former_people(&self) -> BTreeMap<String, String> {
        let mut names = BTreeMap::new();
        if let Some(people) = &self.people {
            for binding in people.entries.values().filter(|b| self.member(&b.device).is_err()) {
                names.insert(binding.device.clone(), binding.name.clone());
            }
        }
        names
    }

    // Resolve a previously used computer for display, never for routing a
    // private message. Multiple simultaneous admissions pick roster order.
    pub(super) fn representative<'a>(&'a self, device: &'a str) -> &'a str {
        let Some(alias) = self.alias(device) else { return device };
        self.members.iter().find(|m| self.link_owner(&m.id) == m.id && self.alias(&m.id) == Some(alias)).map_or(device, |m| m.id.as_str())
    }
}
