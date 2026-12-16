//! Project-scoped identity. Each device keeps its own signing key and permissions.
//! The additional computer chooses an existing name. Its owner proves possession of
//! the pairing code and signs the exact request on the original computer. A unilateral
//! statement, an alias in another team, or an earlier admission cannot link two keys.
use std::collections::BTreeMap;
use anyhow::{bail, ensure, Result};
use codealong_peer::replication::{digest, Stamp};
use codealong_peer::sharing::TeamTopic;
use codealong_peer::sharing::replica::{Directory, Identity, IdentityRequest, LinkDecision};
use iroh::SecretKey;
use serde::Serialize;
use super::team::{token, Live, Room, TeamChange};
use crate::peerproto;

#[derive(Clone, Default, Debug, Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "TeamIdentityView"))]
pub struct IdentityView {
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub former: BTreeMap<String, String>,
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub verified: BTreeMap<String, String>,
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub admissions: BTreeMap<String, String>,
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub previous: BTreeMap<String, String>,
    pub owners: BTreeMap<String, String>,
    pub requests: Vec<String>,
    pub requesting: Option<String>,
}

fn scope(room: &str) -> String { format!("project/{room}/identity/1") }

fn hash(data: &impl Serialize) -> String {
    digest(&serde_json::to_vec(data).expect("identity fields"))
}

fn commitment(who: &str, admission: &str, revision: i64, request: &Option<IdentityRequest>, decisions: &BTreeMap<String, LinkDecision>) -> String {
    hash(&(who, admission, revision, request, decisions))
}

impl Room {
    /// A hosted team predating links receives its admission ids on the first sync.
    pub(super) fn host_admissions(&mut self) -> bool {
        let old = self.identities.admissions.len();
        for m in &self.members {
            self.identities.admissions.entry(m.id.clone()).or_insert_with(peerproto::nonce);
        }
        old != self.identities.admissions.len()
    }

    pub(super) fn grant_admissions(&mut self) {
        let Some(p) = self.history.as_ref().and_then(|h| h.policy.as_ref()) else { return };
        self.identities.admissions = p.grants.iter().map(|g| (g.member.id.clone(), g.stream.clone())).collect();
        self.expire_links();
    }

    fn expire_links(&mut self) {
        let Directory { admissions, profiles } = &mut self.identities;
        profiles.retain(|id, p| admissions.get(id) == Some(&p.admission));
    }

    /// A reply may have crossed our own new declaration on its way back. Never
    /// replace a newer local decision with a stale copy, even from the host.
    pub(super) fn hosted_identities(&mut self, directory: Option<Directory>) -> Result<bool> {
        // Retire once all hosted peers return a directory on identity-capable syncs.
        let Some(d) = directory else {
            let had = !self.identities.admissions.is_empty();
            self.identities = Directory::default();
            return Ok(had);
        };
        ensure!(d.admissions.len() == self.members.len() && self.members.iter().all(|m|
            d.admissions.get(&m.id).is_some_and(|v| token(v))), "Invalid project admissions.");
        let mut changed = self.identities.admissions != d.admissions;
        self.identities.admissions = d.admissions;
        self.expire_links();
        for profile in d.profiles.into_values() { changed |= self.install_identity(profile)?; }
        Ok(changed)
    }

    pub(super) fn install_identity(&mut self, profile: Identity) -> Result<bool> {
        let Identity { admission, request, decisions, proof } = &profile;
        let id = &proof.author;
        if self.identities.admissions.get(id) != Some(admission) { return Ok(false); }
        if self.identities.profiles.get(id).is_some_and(|p| p.proof.revision >= proof.revision) { return Ok(false); }
        ensure!(proof.revision > 0 && decisions.len() <= super::team::LIMIT && decisions.iter().all(|(k, v)| token(k) && token(match v { LinkDecision::Link(h) | LinkDecision::Dismiss(h) => h })), "Invalid device approval.");
        if let Some(r) = request {
            ensure!(id != &self.host && &r.owner != id && decisions.is_empty() && token(&r.owner) &&
                token(&r.challenge) && token(&r.admission), "Invalid device request.");
        }
        ensure!(proof.hash == commitment(id, admission, proof.revision, request, decisions), "Changed device request.");
        proof.verify(&scope(&self.id))?;
        self.identities.profiles.insert(id.clone(), profile);
        Ok(true)
    }

    fn request_for(&self, device: &str) -> Option<&IdentityRequest> {
        let profile = self.identities.profiles.get(device)?;
        let request = profile.request.as_ref()?;
        if let Some(LinkDecision::Dismiss(h)) = self.identities.profiles.get(&request.owner).and_then(|p| p.decisions.get(device)) {
            if h == &profile.proof.hash { return None; }
        }
        (self.identities.admissions.get(&request.owner) == Some(&request.admission)).then_some(request)
    }

    pub(super) fn person_id<'a>(&'a self, device: &'a str) -> &'a str {
        self.representative(self.link_owner(device))
    }

    pub(super) fn link_owner<'a>(&'a self, device: &'a str) -> &'a str {
        let Some(request) = self.request_for(device) else { return device };
        let proof = &self.identities.profiles[device].proof;
        let approval = self.identities.profiles.get(&request.owner).and_then(|p| p.decisions.get(device));
        if matches!(approval, Some(LinkDecision::Link(h)) if h == &proof.hash) { &request.owner } else { device }
    }

    pub(super) fn identity_view(&self, me: &str) -> Option<IdentityView> {
        if self.member(me).is_err() || !self.identities.admissions.contains_key(me) { return None; }
        let mut view = IdentityView { former: self.former_people(), ..Default::default() };
        for id in self.members.iter().map(|m| &m.id) {
            if let Some(key) = self.admission_key(id) { view.admissions.insert(id.clone(), key); }
            if let Some(alias) = self.alias(id) { view.verified.insert(id.clone(), alias.into()); }
            let owner = self.person_id(id);
            if owner != id {
                view.owners.insert(id.clone(), owner.into());
            } else if let Some(request) = self.request_for(id) {
                if request.owner == me && self.request_for(me).is_none() { view.requests.push(id.clone()); }
                if id == me { view.requesting = Some(request.owner.clone()); }
            }
        }
        if let Some(p) = &self.people {
            let mut previous = BTreeMap::new();
            for binding in p.entries.values().filter(|b| view.former.contains_key(&b.device)) {
                let alias = Some(&binding.claim.authority.author);
                let known = previous.entry(&binding.device).or_insert(alias);
                if *known != alias { *known = None; }
            }
            for (device, alias) in previous {
                let Some(alias) = alias else { continue };
                if let Some((id, _)) = view.verified.iter().find(|(_, a)| *a == alias) {
                    view.previous.insert(device.clone(), self.person_id(id).into());
                }
            }
        }
        Some(view)
    }

    /// A DM was composed for a particular person on a particular computer.
    /// Cancel it if a later directory update changes either before delivery.
    pub(super) fn guard_recipients(&mut self, old: &Room, live: &mut Live, now: i64) {
        if self.identities == old.identities && self.people == old.people { return; }
        let pending = std::mem::take(&mut self.outbox);
        for m in pending {
            if let TeamTopic::Direct { to } = &m.post.topic {
                // Changing comment permissions rotates an offline grant, even for
                // an unlinked computer. Membership removal already clears its queue.
                // Removing a different computer can change which name heads
                // the group. The exact recipient and its link did not change.
                let linked = self.link_owner(to);
                let changed_person = matches!((old.alias(linked), self.alias(linked)), (Some(a), Some(b)) if a != b);
                if linked != old.link_owner(to) || changed_person {
                    live.refused_until = now + 60_000;
                    continue;
                }
            }
            self.outbox.push(m);
        }
    }

    fn challenge(&self, device: &str, owner: &str, code: &str) -> String {
        let admissions = &self.identities.admissions;
        hash(&(&self.id, device, admissions.get(device), owner, admissions.get(owner), code))
    }

    pub(super) fn link_identity(&mut self, key: &SecretKey, change: TeamChange) -> Result<Option<String>> {
        let me = peerproto::key_hex(&key.public());
        let view = self.identity_view(&me).ok_or_else(|| anyhow::anyhow!("Wait for this computer to sync with the team."))?;
        let prior = self.identities.profiles.get(&me);
        let mut decisions = prior.map(|p| p.decisions.clone()).unwrap_or_default();
        decisions.retain(|id, decision| match decision {
            LinkDecision::Link(_) => view.owners.get(id) == Some(&me),
            LinkDecision::Dismiss(h) => self.identities.profiles.get(id).is_some_and(|p| p.proof.hash == *h),
        });
        let revision = prior.map_or(1, |p| p.proof.revision.saturating_add(1));
        let mut request = None;
        let mut code = None;
        match change {
            TeamChange::RequestIdentity { owner } => {
                self.member(&owner)?;
                ensure!(self.host != me && me != owner && !view.owners.values().any(|v| v == &me) && !view.owners.contains_key(&me)
                    && self.request_for(&owner).is_none(), "Choose an unlinked computer and a primary name.");
                decisions.clear();
                let raw = peerproto::nonce()[..16].to_owned();
                let challenge = self.challenge(&me, &owner, &raw);
                let admission = self.identities.admissions[&owner].clone();
                request = Some(IdentityRequest { owner, admission, challenge });
                code = Some(format!("{}-{}-{}-{}", &raw[..4], &raw[4..8], &raw[8..12], &raw[12..]));
            }
            TeamChange::ConfirmIdentity { device, code } => {
                ensure!(self.request_for(&me).is_none() && view.requests.contains(&device), "No matching computer request.");
                let raw = code.trim().replace('-', "").to_ascii_lowercase();
                let r = self.request_for(&device).unwrap();
                ensure!(raw.len() == 16 && self.challenge(&device, &me, &raw) == r.challenge, "Check the code on your other computer.");
                decisions.insert(device.clone(), LinkDecision::Link(self.identities.profiles[&device].proof.hash.clone()));
            }
            TeamChange::UnlinkIdentity { device } => {
                if device == me {
                    ensure!(self.request_for(&me).is_some(), "This computer is no longer linked.");
                } else {
                    ensure!(self.link_owner(&device) == me || view.requests.contains(&device), "No matching computer request.");
                    decisions.insert(device.clone(), LinkDecision::Dismiss(self.identities.profiles[&device].proof.hash.clone()));
                }
            }
            _ => bail!("Not an identity change."),
        }
        let admission = self.identities.admissions[&me].clone();
        let proof = Stamp::sign(key, &scope(&self.id), revision, commitment(&me, &admission, revision, &request, &decisions));
        ensure!(self.install_identity(Identity { admission, request, decisions, proof })?, "Could not update this computer.");
        Ok(code)
    }
}
