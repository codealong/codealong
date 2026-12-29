//! A project's signed policy, one append-only stream per grant, and each publisher's
//! latest filtered board. A receipt never authorizes a write. A replica may carry any
//! verified public change, but never a DM, transcript page, command or personal feed.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Result};
use codealong_peer::replication::{digest, Stamp};
use codealong_peer::sharing::{*, replica::*};
use iroh::SecretKey;
use serde::{Deserialize, Serialize};

use super::team::Room;
use crate::peerproto;

fn hash(v: &impl Serialize) -> String {
    digest(&serde_json::to_vec(v).expect("project record"))
}

// Old replicas discard unknown fields before checking the signature, so what a feed gained since is
// proven apart: `flat` is a feed as the first replicas read it, `helpers` with its parent links, as
// those from v0.53.0 do, `emblems` with its emblems too, and `prs` with the PRs its sessions worked
// on. Each is there only when the feed has what it adds, by the same author, admission and revision.
// Retire `flat` and the helpers stamp once the minimum replica protocol requires helper links and
// v0.53.0 activity has been migrated, the emblems stamp once it requires emblems, and the PRs' once
// it requires those (v0.66.0).
#[derive(PartialEq)]
struct Hashes { flat: String, helpers: Option<String>, emblems: Option<String>, prs: Option<String> }

fn activity_hashes(feed: &ProjectFeed) -> Hashes {
    let sessions = || feed.worktrees.iter().flat_map(|w| &w.sessions);
    let (parents, emblems) = (sessions().any(|s| s.parent.is_some()), sessions().any(|s| s.emblem.is_some()));
    let mut older = ProjectFeed { prs: None, ..feed.clone() };
    let pictured = hash(&older);
    let mut without = |drop: fn(&mut SharedSession)| {
        older.worktrees.iter_mut().flat_map(|w| &mut w.sessions).for_each(drop);
        hash(&older)
    };
    let linked = without(|s| s.emblem = None);
    let flat = without(|s| s.parent = None);
    Hashes { flat, helpers: parents.then_some(linked), emblems: emblems.then_some(pictured), prs: feed.prs.is_some().then(|| hash(feed)) }
}

/// How much of a revision a copy of it still has, once passed on by replicas that drop what they
/// can't read: what came last goes first, so one that has it has the rest.
fn kept(a: &Activity) -> (bool, bool, bool) {
    (a.prs.is_some(), a.emblems.is_some(), a.helpers.is_some())
}

// A writer can never choose another writer's post id, even when sending via a third member.
fn post_id(stream: &str, n: usize, m: &TeamMessage) -> String {
    hash(&(stream, n, &m.author, m.at, &m.post))
}

const PAGE: usize = 32;
type Closed = BTreeMap<String, Vec<(usize, String)>>;

fn policy_hash(grants: &[Grant], channels: &[String], closed: &Closed) -> String {
    hash(&(grants, channels, closed))
}

fn policy_scope(id: &str) -> String { format!("project/{id}/membership") }
fn stream_scope(id: &str, stream: &str) -> String { format!("project/{id}/post/{stream}") }
fn activity_scope(id: &str, stream: &str) -> String { format!("project/{id}/activity/{stream}") }

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub(super) struct History {
    pub policy: Option<Policy>,
    pub logs: BTreeMap<String, Vec<Record>>,
    pub feeds: BTreeMap<String, Activity>,
    /// A changed role can invalidate local work written during a partition. Retain it
    /// privately for recovery. Never automatically sign it under a different grant.
    pub withheld: Vec<TeamMessage>,
}

impl History {
    pub(super) fn grant(&self, member: &str) -> Result<&Grant> {
        self.policy.as_ref().and_then(|p| p.grants.iter().find(|g| g.member.id == member))
            .ok_or_else(|| anyhow::anyhow!("This member has no active grant."))
    }

    pub fn heads(&self) -> Heads {
        Heads {
            identities: None, people: None,
            policy: self.policy.as_ref().map_or(0, |p| p.proof.revision),
            logs: self.logs.iter().filter_map(|(s, l)| Some((s.clone(), (l.len(), l.last()?.proof.hash.clone())))).collect(),
            activity: self.feeds.iter().map(|(k, v)| (k.clone(), v.proof.revision)).collect(),
        }
    }

    /// A policy transition is always processed before data. A later exchange pulls
    /// any missing prefixes. Cap traffic so one very busy project cannot fill a wire.
    pub fn batch(&self, have: &Heads) -> Result<Batch> {
        let mut out = Batch::default();
        let Some(policy) = &self.policy else { return Ok(out) };
        if policy.proof.revision != have.policy {
            if policy.proof.revision > have.policy { out.policy = Some(policy.clone()); }
            return Ok(out);
        }
        for (stream, list) in &self.logs {
            let count = have.logs.get(stream).map_or(0, |(n, _)| *n);
            if count > 0 && count <= list.len() {
                // Two writers using the same restored key can fork a stream. Never
                // overwrite either prefix or stall unrelated authors and withdrawals.
                if list[count - 1].proof.hash != have.logs[stream].1 { continue; }
            }
            let space = PAGE - out.posts.len();
            if policy.closed.contains_key(stream) && (count % PAGE != 0 || list.len().saturating_sub(count).min(PAGE) > space) {
                continue;
            }
            out.posts.extend(list.iter().skip(count).take(space).cloned());
            if out.posts.len() == PAGE { break; }
        }
        for (key, feed) in &self.feeds {
            if have.activity.get(key).copied().unwrap_or(0) < feed.proof.revision {
                out.activity.push(feed.clone());
                if out.activity.len() == 4 { break; }
            }
        }
        Ok(out)
    }

    pub fn publish(&mut self, id: &str, key: &SecretKey, feed: ProjectFeed) -> Result<bool> {
        let who = peerproto::key_hex(&key.public());
        let scope = activity_scope(id, &self.grant(&who)?.stream);
        let old = self.feeds.get(&who);
        if old.is_some_and(|a| a.feed == feed) { return Ok(false); }
        let revision = old.map_or(1, |a| a.proof.revision.saturating_add(1));
        let hashes = activity_hashes(&feed);
        let proof = Stamp::sign(key, &scope, revision, hashes.flat);
        let also = |what: &str, h: Option<String>| h.map(|h| Stamp::sign(key, &format!("{scope}/{what}"), revision, h));
        let (helpers, emblems, prs) = (also("helpers", hashes.helpers), also("emblems", hashes.emblems), also("prs", hashes.prs));
        self.feeds.insert(who, Activity { feed, proof, helpers, emblems, prs });
        Ok(true)
    }

    pub fn post(&mut self, id: &str, key: &SecretKey, mut message: TeamMessage) -> Result<()> {
        let stream = self.grant(&message.author)?.stream.clone();
        let log = self.logs.entry(stream.clone()).or_default();
        message.id = post_id(&stream, log.len(), &message);
        let previous = log.last().map(|p| p.proof.hash.clone()).unwrap_or_default();
        let proof = Stamp::sign(key, &stream_scope(id, &stream), log.len() as i64 + 1, hash(&(&previous, &message)));
        ensure!(message.author == proof.author, "Wrong project author.");
        log.push(Record { message, stream, previous, proof });
        Ok(())
    }

    pub(super) fn accept_activity(&mut self, id: &str, a: Activity) -> Result<bool> {
        let author = &a.proof.author;
        let stream = &self.grant(author)?.stream;
        let scope = activity_scope(id, stream);
        a.proof.verify(&scope)?;
        ensure!(a.proof.revision > 0 && serde_json::to_vec(&a.feed)?.len() <= 384 * 1024, "Invalid activity.");
        let hashes = activity_hashes(&a.feed);
        let said = |p: &Option<Stamp>| p.as_ref().map(|p| p.hash.clone());
        ensure!(hashes == Hashes { flat: a.proof.hash.clone(), helpers: said(&a.helpers), emblems: said(&a.emblems), prs: said(&a.prs) }, "Invalid activity.");
        for (what, proof) in [("helpers", &a.helpers), ("emblems", &a.emblems), ("prs", &a.prs)] {
            let Some(proof) = proof else { continue };
            proof.verify(&format!("{scope}/{what}"))?;
            ensure!(&proof.author == author && proof.revision == a.proof.revision, "Invalid activity.");
        }
        if let Some(old) = self.feeds.get(author) {
            ensure!(old.proof.revision != a.proof.revision || old.proof.hash == a.proof.hash, "Conflicting activity.");
            if old.proof.revision > a.proof.revision ||
                old.proof.revision == a.proof.revision && kept(old) >= kept(&a) { return Ok(false); }
        }
        self.feeds.insert(author.clone(), a);
        Ok(true)
    }

    fn install(&mut self, policy: Policy, me: &str) {
        let valid: BTreeSet<_> = policy.grants.iter().map(|g| &g.stream).collect();
        self.feeds.retain(|k, _| policy.grants.iter().any(|g| &g.member.id == k && self.policy.as_ref().is_some_and(|old| old.grants.contains(g))));
        for (stream, rows) in &mut self.logs {
            if valid.contains(stream) { continue; }
            // Every hash commits to the preceding chain. If we only had a partial
            // page, let a peer send it again with its closing proof.
            let keep = policy.closed.get(stream).and_then(|ends| ends.iter().rev().find(|(n, hash)| {
                *n > 0 && rows.get(n - 1).is_some_and(|r| r.proof.hash == *hash)
            })).map_or(0, |(n, _)| *n);
            self.withheld.extend(rows.drain(keep..).filter(|r| r.message.author == me).map(|r| r.message));
        }
        self.policy = Some(policy);
    }
}

impl Room {
    pub fn issue(&mut self, key: &SecretKey) -> Result<()> {
        if self.history.is_none() { self.host_admissions(); return Ok(()); }
        let h = self.history.as_mut().unwrap();
        ensure!(peerproto::key_hex(&key.public()) == self.host, "Only the creator can grant access.");
        let old = h.policy.as_ref();
        let grants: Vec<_> = self.members.iter().map(|m| {
            old.and_then(|p| p.grants.iter().find(|g| g.member == *m)).cloned()
                .unwrap_or_else(|| Grant { member: m.clone(), stream: peerproto::nonce() })
        }).collect();
        let channels = self.channels.clone();
        let mut closed = old.map(|p| p.closed.clone()).unwrap_or_default();
        if let Some(p) = old {
            if p.grants == grants && p.channels == channels { return Ok(()); }
            for grant in p.grants.iter().filter(|g| !grants.contains(g)) {
                let log = h.logs.get(&grant.stream).map(Vec::as_slice).unwrap_or_default();
                let ends = log.chunks(PAGE).enumerate().map(|(i, chunk)| {
                    (i * PAGE + chunk.len(), chunk.last().unwrap().proof.hash.clone())
                }).collect();
                closed.insert(grant.stream.clone(), ends);
            }
        }
        let revision = old.map_or(1, |p| p.proof.revision + 1);
        let proof = Stamp::sign(key, &policy_scope(&self.id), revision, policy_hash(&grants, &channels, &closed));
        let policy = Policy { grants, channels, closed, proof };
        ensure!(serde_json::to_vec(&policy)?.len() <= 2 * 1024 * 1024, "The project membership history is too large.");
        h.install(policy, &self.host);
        let old = self.identities.admissions.clone();
        self.grant_admissions();
        self.retain_people(key, old)?;
        Ok(())
    }

    pub fn accept_policy(&mut self, me: &str, policy: Policy) -> Result<bool> {
        let h = self.history.as_mut().ok_or_else(|| anyhow::anyhow!("Not a replicated project."))?;
        ensure!(policy.proof.author == self.host && policy.proof.revision > 0, "Unknown administrator.");
        policy.proof.verify(&policy_scope(&self.id))?;
        ensure!(policy.proof.hash == policy_hash(&policy.grants, &policy.channels, &policy.closed), "Invalid project membership.");
        if let Some(old) = &h.policy {
            ensure!(old.proof.revision != policy.proof.revision || old.proof.hash == policy.proof.hash, "Conflicting membership.");
            if old.proof.revision >= policy.proof.revision { return Ok(false); }
        }
        self.members = policy.grants.iter().map(|g| g.member.clone()).collect();
        self.channels = policy.channels.clone();
        self.revoked = !self.members.iter().any(|m| m.id == me);
        self.waiting = None;
        self.outbox.retain(|m| !self.revoked && matches!(&m.post.topic, TeamTopic::Direct{to} if self.members.iter().any(|a| a.id == *to)));
        h.install(policy, me);
        self.grant_admissions();
        Ok(true)
    }

    fn accept_post(&mut self, r: Record) -> Result<bool> {
        let h = self.history.as_ref().unwrap();
        let p = h.policy.as_ref().ok_or_else(|| anyhow::anyhow!("Membership required."))?;
        let author = &r.message.author;
        let n = usize::try_from(r.proof.revision)?.checked_sub(1).ok_or_else(|| anyhow::anyhow!("Missing sequence."))?;
        let log = h.logs.get(&r.stream).map(Vec::as_slice).unwrap_or_default();
        ensure!(n <= log.len() && *author == r.proof.author && r.message.id == post_id(&r.stream, n, &r.message), "Missing or invalid project post.");
        ensure!(r.previous == n.checked_sub(1).map(|i| log[i].proof.hash.as_str()).unwrap_or(""), "Wrong previous post.");
        r.proof.verify(&stream_scope(&self.id, &r.stream))?;
        ensure!(r.proof.hash == hash(&(&r.previous, &r.message)) && !matches!(r.message.post.topic, TeamTopic::Direct {..}), "Invalid public post.");
        if let Some(closed) = p.closed.get(&r.stream) {
            // The final link of every touched stream is checked before committing.
            ensure!(closed.last().is_some_and(|(len, _)| n < *len), "Expired grant.");
        } else {
            ensure!(h.grant(author)?.stream == r.stream, "Unknown grant.");
            self.validate_public(author, &r.message)?;
        }
        if n < log.len() {
            ensure!(log[n] == r, "Conflicting project post.");
            return Ok(false);
        }
        self.history.as_mut().unwrap().logs.entry(r.stream.clone()).or_default().push(r);
        Ok(true)
    }

    pub fn merge(&mut self, me: &str, batch: Batch) -> Result<bool> {
        ensure!(self.history.is_some() && batch.posts.len() <= PAGE && batch.activity.len() <= 4, "Invalid project exchange.");
        let mut changed = false;
        if let Some(policy) = batch.policy { changed |= self.accept_policy(me, policy)?; }
        if self.revoked { return Ok(changed); }
        if let Some(people) = batch.people { changed |= self.accept_people(people)?; }
        ensure!(batch.profiles.len() <= self.members.len(), "Too many linked computers.");
        for profile in batch.profiles { changed |= self.install_identity(profile)?; }
        let mut streams = BTreeSet::new();
        for r in batch.posts {
            streams.insert(r.stream.clone());
            changed |= self.accept_post(r)?;
        }
        let h = self.history.as_ref().unwrap();
        for stream in streams {
            if let Some(ends) = h.policy.as_ref().and_then(|p| p.closed.get(&stream)) {
                let rows = &h.logs[&stream];
                let last = rows.last().unwrap();
                ensure!(ends.iter().any(|(n, hash)| *n == rows.len() && *hash == last.proof.hash), "Incomplete or unapproved history.");
            }
        }
        for a in batch.activity { changed |= self.history.as_mut().unwrap().accept_activity(&self.id, a)?; }
        Ok(changed)
    }
}
