//! Source-owned, read-only dashboard copies. The cache is separate from dashboards/:
//! a copy must never wake a keeper, be editable as a local dashboard or be republished
//! as ours. A signed inventory also expresses deletion of the last page.
use super::*;
use crate::dashboards::{self as dash, check, Content, Dashboard, Writer};
use codealong_peer::dashboards::{Inventory, Update};
use codealong_peer::replication::digest;

const MAX_BYTES: usize = 3 * 1024 * 1024;
type Pages = BTreeMap<String, String>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Copy {
    inventory: Inventory,
    data: Pages,
}

fn share_link(link: &str) -> bool {
    (link.starts_with("https://") || link.starts_with("http://") || link.starts_with("pr:")) && check::link(link).is_ok()
}

/// The user opts into sharing visible data. Keep previous versions, executable HTML,
/// local board selectors, keeper settings, links to local objects and extra fields here.
fn portable(mut d: Dashboard) -> Result<Dashboard> {
    check::id(&d.id)?;
    check::name(&d.name)?;
    anyhow::ensure!(d.sections.len() <= check::MOST_SECTIONS, "Too many dashboard sections.");
    d.keeper = None;
    d.extra.clear();
    for s in &mut d.sections {
        check::section_id(&s.id)?;
        s.history.clear();
        s.body.source = None;
        s.written.by = Writer::You;
        match &mut s.body.content {
            Content::Live { .. } | Content::Custom { .. } => {
                s.body.content = Content::Note { text: "Open this section on its original computer.".into() };
            }
            Content::Stats { stats } => for stat in stats {
                if stat.link.as_deref().is_some_and(|l| !share_link(l)) { stat.link = None; }
            },
            Content::Items { items, .. } => for item in items { item.links.retain(|l| share_link(l)); },
            Content::Feed { entries } => for entry in entries {
                entry.by = None;
                entry.links.retain(|l| share_link(l));
            },
            Content::Note { .. } => {}
        }
        check::body(&mut s.body, &s.id, s.written.at)?;
    }
    Ok(d)
}

impl Copy {
    fn publish(dir: &Path, me: &Me, readers: &[String], at: i64) -> Result<Self> {
        let scan = dash::scan_in(&dir.join("dashboards"));
        anyhow::ensure!(scan.unread.is_empty(), "A dashboard could not be read.");
        let mut data = Pages::new();
        let mut bytes = 0;
        for page in scan.dashboards {
            let page = portable(page)?;
            let text = serde_json::to_string(&page)?;
            bytes += text.len();
            anyhow::ensure!(bytes <= MAX_BYTES && data.len() < 256, "Dashboard sync supports up to 256 dashboards and 3 MB per computer.");
            data.insert(page.id, text);
        }
        let hashes = data.iter().map(|(id, s)| (id.clone(), digest(s.as_bytes()))).collect();
        Ok(Self { inventory: Inventory::sign(&me.secret, at, hashes, readers), data })
    }

    fn read(&self, id: &str) -> Option<Dashboard> {
        let page = portable(serde_json::from_str(self.data.get(id)?).ok()?).ok()?;
        (page.id == id).then_some(page)
    }
}

#[derive(Default)]
pub(super) struct Sync {
    subscribers: HashMap<String, u64>,
    own: Option<Copy>,
    busy: bool,
    next: Option<Instant>,
    revision: u64,
    generation: u64,
}

fn enabled(st: &State) -> bool {
    st.cfg.enabled && st.cfg.sync_dashboards
}

fn desktop(st: &State, key: &str) -> bool {
    st.linked.iter().any(|l| l.key == key && !l.watches())
}

fn connected(st: &State, key: &str) -> bool {
    desktop(st, key) && st.conns.get(key).is_some_and(|c| c.linked_there && c.knows.iter().any(|k| k == peerproto::DASHBOARDS))
}

fn subscribed(st: &State, key: &str) -> bool {
    enabled(st) && connected(st, key) && st.pages.subscribers.get(key) == Some(&st.conns[key].serial)
}

fn packet(update: Update) -> Msg {
    Msg::Dashboards { update: Box::new(update) }
}

pub(super) fn subscribe(st: &State, key: &str) {
    if connected(st, key) {
        let _ = st.conns[key].tx.send(packet(Update::Subscribe(enabled(st))));
    }
}

pub(super) fn invalidate(st: &mut State) {
    st.pages.generation = st.pages.generation.wrapping_add(1);
    st.pages.own = None;
    st.pages.next = None;
    if !enabled(st) {
        for cached in st.replicas.values_mut() {
            if cached.dashboards.take().is_some() { st.cache_dirty = true; }
        }
    }
    notify();
}

pub(super) fn settings(st: &mut State) {
    invalidate(st);
    for key in st.conns.keys() { subscribe(st, key); }
}

fn notify() {
    crate::views::emit("dashboards-changed", &serde_json::json!({ "project": "", "id": "", "from": null }));
}

fn offer(st: &State, to: &str, copy: &Copy) {
    let inv = &copy.inventory;
    if inv.proof.author != to && inv.allows(to) && subscribed(st, to) {
        let _ = st.conns[to].tx.send(packet(Update::Offer(inv.clone())));
    }
}

fn offer_cached(st: &State, to: &str) {
    for (key, c) in &st.replicas {
        if let Some(copy) = c.dashboards.as_ref().filter(|_| desktop(st, key)) {
            offer(st, to, copy);
        }
    }
}

fn refresh(inner: &Inner, readers: &[String]) -> Result<Copy> {
    let me = inner.me.get().ok_or_else(|| anyhow::anyhow!("Devices not ready."))?;
    Copy::publish(&inner.dir, me, readers, now_ms())
}

/// Writes in this engine invalidate immediately. A slow fallback scan also catches an
/// external CLI writing directly. Never touch the disk with the peer state locked.
pub(super) fn tick(inner: &Arc<Inner>, st: &mut State, now: Instant) {
    if !enabled(st) || st.pages.busy { return; }
    let rev = dash::REVISION.load(Ordering::Relaxed);
    if st.pages.revision == rev && st.pages.next.is_some_and(|t| t > now) { return; }
    if !st.pages.subscribers.keys().any(|k| subscribed(st, k)) { return; }
    let readers: Vec<_> = st.linked.iter().filter(|l| !l.watches()).map(|l| l.key.clone()).collect();
    let generation = st.pages.generation;
    st.pages.busy = true;
    st.pages.revision = rev;
    st.pages.next = Some(now + Duration::from_secs(60));
    let inner = inner.clone();
    std::thread::spawn(move || {
        let result = refresh(&inner, &readers);
        let mut st = inner.lock();
        st.pages.busy = false;
        if st.pages.generation != generation || !enabled(&st) { return; }
        let copy = match result {
            Ok(copy) => copy,
            Err(e) => {
                st.error = Some(format!("Dashboard sync: {e}"));
                st.view_dirty = true;
                return;
            }
        };
        if st.error.as_ref().is_some_and(|s| s.starts_with("Dashboard sync: ")) {
            st.error = None;
            st.view_dirty = true;
        }
        if st.pages.own.as_ref().is_some_and(|o| o.inventory.proof.hash == copy.inventory.proof.hash) { return; }
        for to in st.pages.subscribers.keys() { offer(&st, to, &copy); }
        st.pages.own = Some(copy);
    });
}

fn complete(inv: &Inventory, prior: Option<&Copy>, mut data: Pages) -> Option<Copy> {
    let mut size = 0;
    let mut pages = Pages::new();
    for (id, hash) in &inv.pages {
        let text = data.remove(id).or_else(|| prior?.data.get(id).cloned())?;
        size += text.len();
        if size > MAX_BYTES || digest(text.as_bytes()) != *hash { return None; }
        pages.insert(id.clone(), text);
    }
    let copy = Copy { inventory: inv.clone(), data: pages };
    for id in copy.data.keys() { copy.read(id)?; }
    Some(copy)
}

fn accept(st: &State, inv: &Inventory, from: &str, me: &str) -> bool {
    let source = &inv.proof.author;
    if !desktop(st, source) || !inv.allows(me) || !inv.valid() { return false; }
    if source != from && (st.conns.contains_key(source) || !inv.allows(from)) { return false; }
    let prior = st.replicas.get(source).and_then(|c| c.dashboards.as_ref());
    prior.is_none_or(|c| {
        let old = &c.inventory.proof;
        inv.proof.hash != old.hash && (source == from || inv.proof.revision > old.revision)
    })
}

fn fetch(st: &State, me: &str, from: &str, origin: &str, hash: &str, ids: Vec<String>) -> Option<Msg> {
    let copy = if me == origin {
        st.pages.own.as_ref()?
    } else {
        if !desktop(st, origin) { return None; }
        st.replicas.get(origin)?.dashboards.as_ref()?
    };
    let inv = &copy.inventory;
    if origin != inv.proof.author || ids.len() > 256 || inv.proof.hash != hash || !inv.allows(from) { return None; }
    let mut data = Pages::new();
    for id in ids {
        if !data.contains_key(&id) { data.insert(id.clone(), copy.data.get(&id)?.clone()); }
    }
    Some(packet(Update::Pages { inventory: inv.clone(), data }))
}

pub(super) fn receive(inner: &Inner, from: &str, serial: u64, update: Update) {
    let Some(me) = inner.me.get() else { return };
    let mut st = inner.lock();
    if !connected(&st, from) || st.conns[from].serial != serial { return; }
    if let Update::Subscribe(on) = update {
        if on {
            st.pages.subscribers.insert(from.into(), serial);
            if let Some(copy) = &st.pages.own { offer(&st, from, copy); }
            offer_cached(&st, from);
        } else {
            st.pages.subscribers.remove(from);
            if st.replicas.get_mut(from).and_then(|c| c.dashboards.take()).is_some() {
                st.cache_dirty = true;
                drop(st);
                notify();
            }
        }
        return;
    }
    if !subscribed(&st, from) { return; }
    let tx = st.conns[from].tx.clone();
    let (inv, data) = match update {
        Update::Subscribe(_) => return,
        Update::Fetch { origin, hash, ids } => {
            let reply = fetch(&st, &me.hex, from, &origin, &hash, ids);
            drop(st);
            if let Some(m) = reply { let _ = tx.answer(m); }
            return;
        }
        Update::Offer(inv) => (inv, None),
        Update::Pages { inventory, data } => (inventory, Some(data)),
    };
    if !accept(&st, &inv, from, &me.hex) { return; }
    let origin = &inv.proof.author;
    let prior = st.replicas.get(origin).and_then(|c| c.dashboards.clone());
    drop(st);
    let before = prior.as_ref().map(|c| &c.inventory.pages);
    let ids: Vec<_> = inv.pages.iter().filter(|(id, hash)| before.and_then(|b| b.get(*id)) != Some(*hash)).map(|(id, _)| id.clone()).collect();
    if data.is_none() && !ids.is_empty() {
        let _ = tx.send(packet(Update::Fetch { origin: origin.clone(), hash: inv.proof.hash, ids }));
        return;
    }
    let Some(copy) = complete(&inv, prior.as_ref(), data.unwrap_or_default()) else { return; };
    st = inner.lock();
    if !subscribed(&st, from) || st.conns[from].serial != serial || !accept(&st, &inv, from, &me.hex) { return; }
    if from == origin {
        for to in st.pages.subscribers.keys() { offer(&st, to, &copy); }
    }
    st.replicas.entry(origin.clone()).or_default().dashboards = Some(copy);
    st.cache_dirty = true;
    drop(st);
    notify();
}

impl Peers {
    /// Namespaced ids cannot name a local file or a keeper. Resolve only a linked desktop
    /// and never insert remote content in the local dashboard store.
    pub fn remote_dashboards(&self, project: Option<&str>, id: Option<&str>) -> Vec<Dashboard> {
        let st = self.0.lock();
        if !enabled(&st) { return vec![]; }
        let mut copies = vec![];
        for l in st.linked.iter().filter(|l| !l.watches()) {
            let Some(c) = st.replicas.get(&l.key).and_then(|c| c.dashboards.as_ref()) else { continue };
            let name = self.0.name_of(&st, &l.key);
            copies.push((l.key.clone(), name, c.clone()));
        }
        drop(st);
        let mut out = vec![];
        for (key, name, copy) in copies {
            for local in copy.data.keys() {
                let remote = format!("@{key}:{local}");
                if id.is_some_and(|want| want != remote) { continue; }
                let Some(mut d) = copy.read(local) else { continue; };
                if project.is_some_and(|p| p != crate::route::ALL_PROJECTS && p != d.project) { continue; }
                d.id = remote;
                d.name = format!("{} · {name}", d.name);
                out.push(d);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_portable_page_cannot_run_a_keeper_leak_history_or_load_html() {
        let mut page: Dashboard = serde_json::from_value(serde_json::json!({
            "id":"d-1", "name":"Status", "project":"Example", "keeper":{"kind":"bot","id":"private"},
            "private":"unknown", "sections":[{
                "id":"part", "title":"Section", "source":"private",
                "content":{"kind":"custom", "html":"private", "data":"private"},
                "written":{"by":{"kind":"session","title":"private","key":"private"}, "at":2, "rev":2}
            }]
        })).unwrap();
        let s = &mut page.sections[0];
        s.history.push(dash::Version { body: s.body.clone(), written: s.written.clone() });
        let out = portable(page).unwrap();
        assert!(matches!(out.sections[0].body.content, Content::Note{ .. }));
        assert!(!serde_json::to_string(&out).unwrap().contains("private"));
    }

    #[test]
    fn inventories_reuse_only_authenticated_unchanged_pages() {
        let key = SecretKey::generate();
        let text = r#"{"id":"d","name":"Jobs","project":"Example"}"#;
        let data = Pages::from([("d".into(),text.into())]);
        let inv = Inventory::sign(&key, 1, Pages::from([("d".into(),digest(text.as_bytes()))]), &["b".into()]);
        assert!(inv.valid() && inv.allows("b") && !inv.allows("c"));
        let c = complete(&inv, None, data).unwrap();
        assert!(complete(&inv, Some(&c), Pages::new()).is_some());
        assert!(complete(&inv, None, Pages::from([("d".into(),text.replace("Jobs","Bad"))])).is_none());
        let mut forged = inv;
        forged.pages.clear();
        assert!(!forged.valid());
    }
}
