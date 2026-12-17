//! Private list exchange is independent of team membership and of remote
//! control. Only a mutually linked desktop on this connection can opt in.
//! A machine merges the list into its own, so it can carry edits across
//! disjoint online intervals without relaying commands or session links.
use super::*;
use crate::todos::sync::{exchange, LIMIT};
use peerproto::PersonalTodos as Update;

#[derive(Default)]
pub(super) struct Sync {
    pub(super) readers: HashMap<String, u64>,
    pending: HashMap<String, (u64, String)>,
    sent: HashMap<String, (u64, String)>,
    observed: Option<(std::time::SystemTime, u64)>,
    next: Option<Instant>,
    busy: bool,
    pub(super) error: Option<String>,
}

fn connected(st: &State, key: &str) -> bool {
    st.cfg.enabled && st.linked.iter().any(|l| l.key == key && !l.watches()) &&
        st.conns.get(key).is_some_and(|c| c.linked_there && c.knows.iter().any(|k| k == peerproto::PERSONAL_TODOS))
}

fn active(st: &State, key: &str, serial: u64) -> bool {
    st.cfg.sync_todos && connected(st, key) && st.conns[key].serial == serial &&
        st.personal.readers.get(key) == Some(&serial)
}

pub(super) fn subscribe(st: &mut State, key: &str) {
    if connected(st, key) {
        let _ = st.conns[key].tx.send(Msg::PersonalTodos { update: Update::Subscribe(st.cfg.sync_todos) });
    } else {
        st.personal.readers.remove(key);
        st.personal.sent.remove(key);
        st.personal.pending.remove(key);
    }
}

pub(super) fn links(st: &mut State) {
    for key in st.conns.keys().cloned().collect::<Vec<_>>() { subscribe(st, &key); }
    st.personal.next = None;
}

pub(super) fn settings(st: &mut State) {
    st.personal.observed = None;
    st.personal.pending.clear();
    st.personal.sent.clear();
    st.personal.error = None;
    links(st);
}

pub(super) fn receive(inner: &Inner, key: &str, serial: u64, update: Update) {
    let mut st = inner.lock();
    if !connected(&st, key) || st.conns[key].serial != serial { return; }
    match update {
        Update::Subscribe(on) => {
            if on { st.personal.readers.insert(key.into(), serial); }
            else {
                st.personal.readers.remove(key);
                st.personal.pending.remove(key);
            }
            st.personal.sent.remove(key);
        }
        Update::Snapshot(text) if active(&st, key, serial) && text.len() <= LIMIT => {
            // A complete newer snapshot from this writer subsumes its previous one.
            st.personal.pending.insert(key.into(), (serial, text));
        }
        _ => return,
    }
    st.personal.next = None;
    inner.wake.notify_all();
}

pub(super) fn tick<'a>(inner: &'a Arc<Inner>, mut st: MutexGuard<'a, State>, now: Instant) -> MutexGuard<'a, State> {
    if !st.cfg.sync_todos || st.personal.busy || st.personal.next.is_some_and(|t| t > now) { return st; }
    let Some(me) = inner.me.get() else { return st };
    if !st.personal.readers.iter().any(|(k, n)| active(&st, k, *n)) { return st; }
    let author = me.hex[..32].to_owned();
    // A new connection always gets the list. While idle only stat the
    // file, avoiding the list lock and a full re-serialization every tick.
    let current = st.personal.readers.iter().all(|(k, n)| !active(&st, k, *n) ||
        st.personal.sent.get(k).is_some_and(|(serial, _)| serial == n));
    let prior = if current { st.personal.observed } else { None };
    let pending = std::mem::take(&mut st.personal.pending);
    st.personal.busy = true;
    st.personal.next = Some(now + Duration::from_secs(3));
    drop(st);
    let (work, done) = (inner.clone(), inner.clone());
    let incoming = pending.clone();
    crate::throttle::background("codealong-personal-todos", move || {
        let st = work.lock();
        let updates = incoming.into_iter().filter_map(|(k, (n, text))| active(&st, &k, n).then_some(text)).collect::<Vec<_>>();
        drop(st);
        let observed = std::fs::metadata(work.dir.join("todos.json")).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
        if updates.is_empty() && observed.is_some() && prior == observed { return Ok(None); }
        let text = exchange(&work.dir, &author, &updates)?;
        let digest = codealong_peer::replication::digest(text.as_bytes());
        Ok::<_, anyhow::Error>(Some((text, digest, observed)))
    }, move |result| {
        let mut st = done.lock();
        st.personal.busy = false;
        if !st.cfg.enabled || !st.cfg.sync_todos { return; }
        let (text, digest, observed) = match result.unwrap_or_else(|| Err(anyhow::anyhow!("Could not sync personal todos."))) {
            Ok(None) => return,
            Ok(Some(snapshot)) => snapshot,
            Err(e) => {
                for (k, (n, text)) in pending {
                    if active(&st, &k, n) { st.personal.pending.entry(k).or_insert((n, text)); }
                }
                st.personal.observed = None;
                st.personal.error = Some(format!("Personal todo sync: {e}"));
                st.view_dirty = true;
                return;
            }
        };
        st.personal.observed = observed;
        if st.personal.error.take().is_some() { st.view_dirty = true; }
        for (key, serial) in st.personal.readers.clone() {
            if !active(&st, &key, serial) || st.personal.sent.get(&key).is_some_and(|(n, d)| *n == serial && d == &digest) { continue; }
            let update = Update::Snapshot(text.clone());
            if st.conns[&key].tx.send(Msg::PersonalTodos { update }).is_ok() {
                st.personal.sent.insert(key, (serial, digest.clone()));
            }
        }
    });
    inner.lock()
}
