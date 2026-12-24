//! An already linked desktop can carry a newer board between two other linked desktops.
//! The carrier keeps a signature alongside its ordinary direct feed. Only after the source
//! goes away or the recipient reconnects do we offer the checkpoint. The recipient asks
//! only when behind. The result belongs exclusively to the offline window projection.
use super::*;
use codealong_peer::replication::{board_hash, Checkpoint, Exchange};

pub(super) fn on_links(st: &mut State, linked: Vec<Linked>) {
    // A change in audience must replace the previous grants even when no lane changed.
    if st.linked.iter().filter(|l| !l.watches()).map(|l| &l.key).ne(linked.iter().filter(|l| !l.watches()).map(|l| &l.key)) {
        for c in st.conns.values_mut().filter(|c| c.knows.iter().any(|k| k == peerproto::REPLICA)) {
            c.outbox.restart();
        }
        st.boards += 1;
    }
    st.linked = linked;
    personal::links(st);
    dashboards::invalidate(st);
}

fn capable(st: &State, key: &str) -> bool {
    desktop(st, key) && st.conns.get(key).is_some_and(|c| c.linked_there
        && c.knows.iter().any(|k| k == peerproto::REPLICA))
}

fn desktop(st: &State, key: &str) -> bool {
    st.cfg.enabled && st.linked.iter().any(|l| l.key == key && !l.watches())
}

// The same direct desktop connection can bootstrap a project replica. Never
// offer these across a carrier. Check the serial again on the worker thread.
pub(super) fn team_desktop(st: &State, key: &str, serial: Option<u64>) -> bool {
    capable(st, key) && st.conns.get(key).is_some_and(|c|
        serial.is_none_or(|s| s == c.serial) && c.knows.iter().any(|k| k == peerproto::TEAM_LINK))
}

impl Peers {
    pub(crate) fn desktops(&self) -> Option<Vec<(String, String, bool)>> {
        let st = self.0.lock();
        // A failed read trusts nobody, but isn't a request to withdraw team memberships.
        if crate::store::unread(&linked_path(&self.0.dir)) { return None; }
        Some(st.linked.iter().filter(|l| !l.watches()).map(|l| (l.key.clone(), l.name.clone(), team_desktop(&st, &l.key, None))).collect())
    }

    pub(crate) fn team_connection(&self, key: &str, serial: u64) -> bool {
        team_desktop(&self.0.lock(), key, Some(serial))
    }

    pub(crate) fn team_link(&self, key: &str, update: codealong_peer::sharing::ComputerLink) {
        let st = self.0.lock();
        if team_desktop(&st, key, None) {
            let _ = st.conns[key].tx.send(packet(Exchange::TeamLink(Box::new(update))));
        }
    }
}

fn packet(update: Exchange) -> Msg {
    Msg::Replica { update: Box::new(update) }
}

pub(super) fn readers(st: &State, due: &[(String, u64)]) -> Vec<String> {
    if st.linked.len() < 2 || !due.iter().any(|(k, _)| capable(st, k)) { return vec![]; }
    st.linked.iter().filter(|l| !l.watches()).map(|l| l.key.clone()).collect()
}

pub(super) fn seal(inner: &Inner, readers: Vec<String>, snap: &Snapshot) -> Option<Checkpoint> {
    if !(2..=64).contains(&readers.len()) || snap.device.loading || snap.device.prs_loading { return None; }
    let s = snap.veiled.as_deref().unwrap_or(snap);
    let hash = board_hash(&s.lanes, &s.prs, &s.usage);
    Some(Checkpoint::sign(&inner.me.get()?.secret, readers, s.generated_at, hash))
}

pub(super) fn same_readers(st: &State, p: &Checkpoint) -> bool {
    p.same_readers(st.linked.iter().filter(|l| !l.watches()).map(|l| l.key.as_str()))
}

pub(super) fn after_feed(conn: &Conn, proof: Option<&Checkpoint>, key: &str) {
    if let Some(p) = proof.filter(|p| p.includes(key)
        && conn.linked_there && conn.knows.iter().any(|k| k == peerproto::REPLICA)) {
        let _ = conn.tx.send(packet(Exchange::Seal(p.clone())));
    }
}

impl Cached {
    /// Rebuild the derived fields we don't write to device-feeds.json.
    pub(super) fn restore(&mut self) {
        self.replica.fill_needs();
        if self.dashboards.as_mut().is_some_and(|copy| copy.index().is_none()) { self.dashboards = None; }
    }

    pub(super) fn display(&self) -> &Replica {
        self.indirect.as_ref().unwrap_or(&self.replica)
    }

    pub(super) fn direct(&mut self, f: peerfeed::FeedMsg) {
        self.proof = None;
        self.indirect = None;
        self.replica.apply(f);
        self.replica_gen = self.replica_gen.wrapping_add(1);
        self.archived_cache = None;
        self.last_seen = now_ms();
        self.fed_at = self.last_seen;
    }
}

fn available<'a>(st: &'a State, source: &str, to: &str) -> Option<(&'a Checkpoint, &'a Replica)> {
    if source == to || !desktop(st, source) || !capable(st, to) { return None; }
    let c = st.replicas.get(source)?;
    let p = c.proof.as_ref()?;
    if p.stamp.author != source || p.stamp.revision != c.replica.generated_at
        || !p.includes(to) { return None; }
    Some((p, &c.replica))
}

// Re-evaluate every subscription when the other side reports its link
// state. A final packet on an old connection cannot subscribe its successor.
pub(super) fn standing(st: &mut State, key: &str, serial: u64, linked: bool) {
    let Some(c) = st.conns.get_mut(key).filter(|c| c.serial == serial) else { return };
    c.linked_there = linked;
    c.heard = true;
    personal::subscribe(st, key);
    dashboards::subscribe(st, key);
    if Inner::is_linked(st, key) {
        st.boards += 1;
        st.board_at = None;
    }
    st.view_dirty = true;
    if !capable(st, key) { return; }
    for origin in st.replicas.keys() {
        offer(st, origin, key);
    }
}

pub(super) fn disconnected(st: &mut State, origin: &str) {
    // A carrier can notice the source disappearing before we time out locally. Ask only
    // the carriers that offered it, so we never reveal another pairing to a stranger.
    let offers = st.replicas.get_mut(origin).map(|c| std::mem::take(&mut c.offered)).unwrap_or_default();
    for (from, at) in offers {
        if capable(st, &from) && missing(st, origin, at) {
            let _ = st.conns[&from].tx.send(packet(Exchange::Fetch { author: origin.into(), at }));
        }
    }
    for to in st.conns.keys() {
        offer(st, origin, to);
    }
}

fn offer(st: &State, origin: &str, to: &str) {
    if let Some((p, _)) = available(st, origin, to) {
        let _ = st.conns[to].tx.send(packet(Exchange::Offer { author: origin.into(), at: p.stamp.revision }));
    }
}

fn missing(st: &State, author: &str, at: i64) -> bool {
    !st.conns.contains_key(author) && desktop(st, author)
        && st.replicas.get(author).is_none_or(|c| at > c.display().generated_at)
}

pub(super) fn receive(inner: &Inner, from: &str, serial: u64, update: Exchange) {
    let Some(me) = inner.me.get() else { return };
    let mut st = inner.lock();
    if !capable(&st, from) || st.conns[from].serial != serial { return; }
    match update {
        Exchange::TeamLink(update) => {
            if team_desktop(&st, from, Some(serial)) {
                crate::sharing::network::computer_link(from, serial, *update);
            }
        }
        Exchange::Seal(p) => {
            if p.stamp.author != from || !p.permits(&me.hex, &me.hex) { return; }
            let Some(c) = st.replicas.get_mut(from) else { return };
            if c.replica.generated_at != p.stamp.revision || !c.replica.archived_on_demand { return; }
            c.proof = Some(p);
            st.cache_dirty = true;
        }
        Exchange::Offer { author, at } => {
            if missing(&st, &author, at) {
                let _ = st.conns[from].tx.send(packet(Exchange::Fetch { author, at }));
            } else if desktop(&st, &author) && st.conns.contains_key(&author) {
                let c = st.replicas.entry(author).or_default();
                if at > c.display().generated_at { c.offered.insert(from.into(), at); }
            }
        }
        Exchange::Fetch { author, at } => {
            let Some((p, r)) = available(&st, &author, from) else { return; };
            if p.stamp.revision < at || !p.permits(&me.hex, from) { return; }
            let tx = st.conns[from].tx.clone();
            let msg = packet(Exchange::board(p.clone(), r));
            drop(st);
            let _ = tx.answer(msg);
        }
        Exchange::Board { proof, lanes, prs, usage } => {
            let s = &proof.stamp;
            if !missing(&st, &s.author, s.revision) || !proof.permits(from, &me.hex) { return; }
            drop(st);
            if board_hash(&lanes, &prs, &usage) != s.hash {
                if crate::perf::enabled() { crate::perf::log("Rejected offline board: different contents or incompatible schema."); }
                return;
            }
            st = inner.lock();
            if !capable(&st, from) || st.conns[from].serial != serial || !missing(&st, &s.author, s.revision) { return; }
            let c = st.replicas.entry(s.author.clone()).or_default();
            c.indirect = Some(Replica { lanes, prs, usage, generated_at: s.revision, ..Default::default() });
            st.view_dirty = true;
            st.cache_dirty = true;
        }
    }
}
