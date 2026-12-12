//! What the windows are sent of each board the engine publishes (`Feed::push`): the first board
//! whole, then what changed since the one before, which `src/boardPush.ts` puts back together.
//! The board was some 2 MB, two thirds of it sessions and most of those archived, and a publish
//! usually changes one session; sent whole, every window that follows the board parsed all of it
//! for that, some nine thousand times in 17 hours (perf.log, 2026-10-28). A session is the
//! smallest part sent: a busy worktree holds two hundred, and the whole worktree for each change in
//! one of them would still be 300 KB.
//!
//! A push has the board's `rev`, and one with only what changed has the `base` it changes: a
//! window whose board isn't that one reads the board whole (`get_board`), which is this push's or
//! a later one. The board is written out once, as it was when it went whole, and its parts are cut
//! from that text (`RawValue`), hashed, and pasted into the push as they were written.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};

use serde_json::value::RawValue;

use crate::model::Board;

/// A list of the board's sent an item at a time, as the sessions are: its field's name as
/// written, the name its order goes by in a push, and its items' keys on the board, in order.
/// Any other field goes whole when it changes. The schedules (some 270 KB, one of them changed by
/// a check every few minutes), the todos (some 900 KB) and the bots (some 94 KB, changed as their
/// schedules and runs moved: 53% of all window push bytes in the week to 2026-12-12) did: the
/// schedules were 1.5 GB of the 2.1 GB the windows were sent in a week (perf.log, 2026-11-21 to
/// 11-28).
struct List {
    name: &'static str,
    order: &'static str,
    keys: for<'a> fn(&'a Board) -> Vec<&'a str>,
}

const LISTS: [List; 4] = [
    List { name: "prs", order: "prOrder", keys: |b| b.prs.iter().map(|p| p.key.as_str()).collect() },
    List { name: "schedules", order: "scheduleOrder", keys: |b| b.schedules.iter().map(|s| s.schedule.id.as_str()).collect() },
    List { name: "todos", order: "todoOrder", keys: |b| b.todos.iter().map(|t| t.id.as_str()).collect() },
    List { name: "bots", order: "botOrder", keys: |b| b.bots.iter().map(|i| i.bot.id.as_str()).collect() },
];

/// What the windows were last sent, part by part.
#[derive(Default)]
pub struct Feed {
    /// The rev of the board last sent; none before the first push.
    rev: Option<u64>,
    /// Each field of the board but its lanes and `LISTS`, by its name as written.
    fields: HashMap<String, u64>,
    lanes: Vec<String>,
    lane: HashMap<String, LaneSent>,
    /// Each of `LISTS`, in its order there.
    lists: Vec<ListSent>,
}

/// One of `LISTS` as last sent: its items' keys in order, and each item's hash by its key.
#[derive(Default)]
struct ListSent {
    keys: Vec<String>,
    items: HashMap<String, u64>,
}

/// A lane as last sent: the lane without its sessions, and its sessions by key, in order.
#[derive(Default, Clone, PartialEq)]
struct LaneSent {
    head: u64,
    keys: Vec<String>,
    sessions: HashMap<String, u64>,
}

/// A push, as the JSON it's sent as, and what it held, for the perf log.
pub struct Push {
    pub json: Box<RawValue>,
    /// It's the whole board, not what changed.
    pub whole: bool,
    pub lanes: usize,
    pub sessions: usize,
}

/// A board's text cut into its parts, each as it was written.
struct Cut<'a> {
    /// Every field but the lanes, `LISTS` and the rev, which each push carries apart.
    fields: Vec<(&'a str, &'a RawValue)>,
    lanes: Vec<LaneCut<'a>>,
    /// Each of `LISTS`' items by its key, in its order there.
    lists: Vec<Vec<(&'a str, &'a RawValue)>>,
}

struct LaneCut<'a> {
    id: &'a str,
    /// The lane without its sessions.
    head: String,
    sessions: Vec<(&'a str, &'a RawValue)>,
}

impl Feed {
    /// What to send the windows of `board`. A board that can't be written out is an error, and
    /// the feed starts over, so the next push is whole.
    pub fn push(&mut self, board: &Board) -> serde_json::Result<Push> {
        let text = serde_json::to_string(board)?;
        self.push_from(board, &text, true)
    }

    /// Like `push`, reusing the raw JSON `text` already received from the server when only `rev`
    /// changed so delta pushes skip a redundant ~2 MB re-serialization of `board`.
    pub fn push_raw(&mut self, board: &Board, text: &str) -> serde_json::Result<Push> {
        self.push_from(board, text, false)
    }

    fn push_from(&mut self, board: &Board, text: &str, text_has_rev: bool) -> serde_json::Result<Push> {
        let cut = match cut(text, board) {
            Ok(cut) => cut,
            Err(e) => {
                *self = Feed::default();
                return Err(e);
            }
        };
        let next = sent(&cut, board.rev);
        // Two lanes with one id, or two sessions in a lane or two items of a list with one key,
        // can't be told apart in what changed.
        let told_apart = next.lane.len() == cut.lanes.len() && next.lists.iter().zip(&cut.lists).all(|(sent, items)| sent.items.len() == items.len()) && cut.lanes.iter().all(|l| next.lane[l.id].sessions.len() == l.sessions.len());
        let delta = match self.rev {
            Some(base) if told_apart => Some(self.delta(&cut, &next, base, board.rev)),
            _ => None,
        };
        // Whole when most of it changed anyway, as at launch or once the repos are read again.
        let push = match delta.filter(|(json, _, _)| json.len() < text.len() / 2) {
            Some((json, lanes, sessions)) => Push { json: RawValue::from_string(json)?, whole: false, lanes, sessions },
            None => {
                let full_owned;
                let full = if text_has_rev {
                    text
                } else {
                    full_owned = serde_json::to_string(board)?;
                    &full_owned
                };
                Push { json: RawValue::from_string(format!(r#"{{"rev":{},"full":{full}}}"#, board.rev))?, whole: true, lanes: cut.lanes.len(), sessions: cut.lanes.iter().map(|l| l.sessions.len()).sum() }
            }
        };
        *self = if told_apart { next } else { Feed::default() };
        Ok(push)
    }

    /// What changed from what was last sent to `next`, as the push's JSON, with how many lanes and
    /// sessions it carries.
    fn delta(&self, cut: &Cut, next: &Feed, base: u64, rev: u64) -> (String, usize, usize) {
        let mut out = format!(r#"{{"rev":{rev},"base":{base}"#);
        let changed: Vec<String> = cut.fields.iter().filter(|(k, _)| self.fields.get(*k) != next.fields.get(*k)).map(|(k, v)| format!("{}:{}", quoted(k), v.get())).collect();
        if !changed.is_empty() {
            let _ = write!(out, r#","fields":{{{}}}"#, changed.join(","));
        }
        let mut gone: Vec<&String> = self.fields.keys().filter(|k| !next.fields.contains_key(*k)).collect();
        gone.sort();
        if !gone.is_empty() {
            let _ = write!(out, r#","gone":{}"#, list(gone.iter().map(|k| k.as_str())));
        }
        if next.lanes != self.lanes {
            let _ = write!(out, r#","laneOrder":{}"#, list(next.lanes.iter().map(String::as_str)));
        }
        let (mut heads, mut orders, mut groups, mut lanes, mut sessions) = (Vec::new(), Vec::new(), Vec::new(), 0, 0);
        for l in &cut.lanes {
            let was = self.lane.get(l.id);
            let now = &next.lane[l.id];
            if was.map(|w| w.head) != Some(now.head) {
                heads.push(l.head.as_str());
            }
            if was.map(|w| &w.keys) != Some(&now.keys) {
                orders.push(format!("{}:{}", quoted(l.id), list(now.keys.iter().map(String::as_str))));
            }
            let changed: Vec<&str> = l.sessions.iter().filter(|(k, _)| was.and_then(|w| w.sessions.get(*k)) != now.sessions.get(*k)).map(|(_, v)| v.get()).collect();
            if !changed.is_empty() {
                sessions += changed.len();
                groups.push(format!("{}:[{}]", quoted(l.id), changed.join(",")));
            }
            if was != Some(now) {
                lanes += 1;
            }
        }
        if !heads.is_empty() {
            let _ = write!(out, r#","lanes":[{}]"#, heads.join(","));
        }
        if !orders.is_empty() {
            let _ = write!(out, r#","sessionsOf":{{{}}}"#, orders.join(","));
        }
        if !groups.is_empty() {
            let _ = write!(out, r#","sessions":{{{}}}"#, groups.join(","));
        }
        let none = ListSent::default();
        for (i, kind) in LISTS.iter().enumerate() {
            let (was, now) = (self.lists.get(i).unwrap_or(&none), &next.lists[i]);
            if now.keys != was.keys {
                let _ = write!(out, r#","{}":{}"#, kind.order, list(now.keys.iter().map(String::as_str)));
            }
            let changed: Vec<&str> = cut.lists[i].iter().filter(|(k, _)| was.items.get(*k) != now.items.get(*k)).map(|(_, v)| v.get()).collect();
            if !changed.is_empty() {
                let _ = write!(out, r#","{}":[{}]"#, kind.name, changed.join(","));
            }
        }
        out.push('}');
        (out, lanes, sessions)
    }
}

/// `text`, the board written out, cut into its parts; the lanes' ids and the keys of sessions and
/// of `LISTS`' items are the board's own, in the order they were written.
fn cut<'a>(text: &'a str, board: &'a Board) -> serde_json::Result<Cut<'a>> {
    let top: BTreeMap<&str, &RawValue> = serde_json::from_str(text)?;
    let parts = |name: &str| top.get(name).map(|raw| raw.get()).unwrap_or("[]");
    let lanes: Vec<BTreeMap<&str, &RawValue>> = serde_json::from_str(parts("lanes"))?;
    let mismatch = || serde::de::Error::custom("the board's text doesn't match the board");
    if lanes.len() != board.lanes.len() {
        return Err(mismatch());
    }
    let mut lists = Vec::with_capacity(LISTS.len());
    for kind in &LISTS {
        let items: Vec<&RawValue> = serde_json::from_str(parts(kind.name))?;
        let keys = (kind.keys)(board);
        if items.len() != keys.len() {
            return Err(mismatch());
        }
        lists.push(keys.into_iter().zip(items).collect());
    }
    let mut cut_lanes = Vec::with_capacity(lanes.len());
    for (raw, lane) in lanes.iter().zip(&board.lanes) {
        let sessions: Vec<&RawValue> = serde_json::from_str(raw.get("sessions").map(|s| s.get()).unwrap_or("[]"))?;
        if sessions.len() != lane.sessions.len() {
            return Err(mismatch());
        }
        let head: Vec<String> = raw.iter().filter(|(k, _)| **k != "sessions").map(|(k, v)| format!("{}:{}", quoted(k), v.get())).collect();
        cut_lanes.push(LaneCut { id: &lane.id, head: format!("{{{}}}", head.join(",")), sessions: lane.sessions.iter().map(|s| s.key.as_str()).zip(sessions).collect() });
    }
    Ok(Cut {
        fields: top.into_iter().filter(|(k, _)| !matches!(*k, "lanes" | "rev") && !LISTS.iter().any(|l| l.name == *k)).collect(),
        lanes: cut_lanes,
        lists,
    })
}

/// What the windows have once `cut` is sent.
fn sent(cut: &Cut, rev: u64) -> Feed {
    let lane = cut
        .lanes
        .iter()
        .map(|l| (l.id.to_string(), LaneSent { head: hash(&l.head), keys: l.sessions.iter().map(|(k, _)| k.to_string()).collect(), sessions: l.sessions.iter().map(|(k, v)| (k.to_string(), hash(v.get()))).collect() }))
        .collect();
    Feed {
        rev: Some(rev),
        fields: cut.fields.iter().map(|(k, v)| (k.to_string(), hash(v.get()))).collect(),
        lanes: cut.lanes.iter().map(|l| l.id.to_string()).collect::<Vec<_>>(),
        lane,
        lists: cut.lists.iter().map(|items| ListSent { keys: items.iter().map(|(k, _)| k.to_string()).collect(), items: items.iter().map(|(k, v)| (k.to_string(), hash(v.get()))).collect() }).collect(),
    }
}

fn hash(text: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

fn quoted(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// Reads only the top-level `rev` and optional `base` from a `BoardPush` JSON payload so a
/// subscriber can discard stale queued frames or detect a straddling delta after an out-of-band
/// resync without reconstructing or rolling back.
pub fn push_meta(push_json: &str) -> serde_json::Result<(u64, Option<u64>)> {
    #[derive(serde::Deserialize)]
    struct HeaderOnly {
        rev: u64,
        base: Option<u64>,
    }
    let h: HeaderOnly = serde_json::from_str(push_json)?;
    Ok((h.rev, h.base))
}

/// Reads only the top-level `rev` from a `BoardPush` JSON payload.
pub fn push_rev(push_json: &str) -> serde_json::Result<u64> {
    push_meta(push_json).map(|(rev, _)| rev)
}

/// Encodes `board` as a full `BoardPush` frame carrying `rev`.
pub fn full_push(board: &Board, rev: u64) -> serde_json::Result<Push> {
    let full = serde_json::to_string(board)?;
    let sessions = board.lanes.iter().map(|l| l.sessions.len()).sum();
    Ok(Push {
        json: RawValue::from_string(format!(r#"{{"rev":{rev},"full":{full}}}"#))?,
        whole: true,
        lanes: board.lanes.len(),
        sessions,
    })
}

/// Encodes a notices-only delta (`base` -> `rev`) so local app notice changes on `"ping"` update
/// windows without re-serializing or re-hashing the whole board.
pub fn notices_push(base: u64, rev: u64, notices: &[crate::model::Notice]) -> serde_json::Result<Push> {
    let encoded = serde_json::to_string(notices)?;
    let json = RawValue::from_string(format!(r#"{{"rev":{rev},"base":{base},"fields":{{"notices":{encoded}}}}}"#))?;
    Ok(Push { json, whole: false, lanes: 0, sessions: 0 })
}

/// Translates a server `BoardPush` JSON payload for window fan-out, rewriting `rev` and `base` to
/// the app's own revision sequence and patching `fields.notices` only when local app notices
/// changed or overlapped with a server notice update. Unchanged `lanes`/`sessions`/`prs`/
/// `schedules`/`todos`/`bots` payloads pass through verbatim without re-serialization or re-hashing.
pub fn translate_push(
    push_json: &str,
    board: &Board,
    app_base: u64,
    app_rev: u64,
    prev_notices: &[crate::model::Notice],
    has_local_notices: bool,
) -> serde_json::Result<Push> {
    let top: BTreeMap<&str, &RawValue> = serde_json::from_str(push_json)?;
    if top.contains_key("full") || app_base == 0 {
        return full_push(board, app_rev);
    }
    let mut fields: BTreeMap<&str, &RawValue> = match top.get("fields") {
        Some(raw) => serde_json::from_str(raw.get())?,
        None => BTreeMap::new(),
    };
    let mut gone: Vec<String> = match top.get("gone") {
        Some(raw) => serde_json::from_str(raw.get())?,
        None => Vec::new(),
    };
    let server_touched_notices = fields.contains_key("notices") || gone.iter().any(|k| k == "notices");
    let patch_notices = board.notices != prev_notices || (server_touched_notices && has_local_notices);

    let mut out = format!(r#"{{"rev":{app_rev},"base":{app_base}"#);
    if patch_notices {
        gone.retain(|k| k != "notices");
        fields.remove("notices");
        let notices_json = serde_json::to_string(&board.notices)?;
        let mut entries: Vec<String> = fields.iter().map(|(k, v)| format!("{}:{}", quoted(k), v.get())).collect();
        entries.push(format!(r#""notices":{notices_json}"#));
        let _ = write!(out, r#","fields":{{{}}}"#, entries.join(","));
        if !gone.is_empty() {
            let _ = write!(out, r#","gone":{}"#, list(gone.iter().map(String::as_str)));
        }
    } else {
        if let Some(raw) = top.get("fields") {
            let _ = write!(out, r#","fields":{}"#, raw.get());
        }
        if let Some(raw) = top.get("gone") {
            let _ = write!(out, r#","gone":{}"#, raw.get());
        }
    }
    for (k, v) in &top {
        if matches!(*k, "rev" | "base" | "fields" | "gone") {
            continue;
        }
        let _ = write!(out, r#",{}:"#, quoted(k));
        out.push_str(v.get());
    }
    out.push('}');

    #[derive(serde::Deserialize)]
    struct IdOnly {
        id: String,
    }
    let mut changed_lanes: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Some(raw) = top.get("lanes") {
        if let Ok(heads) = serde_json::from_str::<Vec<IdOnly>>(raw.get()) {
            changed_lanes.extend(heads.into_iter().map(|h| h.id));
        }
    }
    if let Some(raw) = top.get("sessionsOf") {
        if let Ok(orders) = serde_json::from_str::<HashMap<String, &RawValue>>(raw.get()) {
            changed_lanes.extend(orders.into_keys());
        }
    }
    let mut sessions = 0usize;
    if let Some(raw) = top.get("sessions") {
        if let Ok(groups) = serde_json::from_str::<HashMap<String, Vec<&RawValue>>>(raw.get()) {
            for (id, list) in groups {
                changed_lanes.insert(id);
                sessions += list.len();
            }
        }
    }
    Ok(Push { json: RawValue::from_string(out)?, whole: false, lanes: changed_lanes.len(), sessions })
}

/// Applies a `BoardPush` JSON payload (`Feed::push`) onto `prev` (whose server revision is
/// `prev_rev`), returning the next `Board` or `Ok(None)` when the delta's `base` or referenced
/// keys don't match `prev`. Mirrors `src/boardPush.ts` `applyPush` without re-serializing or
/// redundantly cloning the unchanged `lanes`, `prs`, `schedules`, `todos`, or `bots` arrays.
pub fn apply_push_from(prev: Option<(&Board, u64)>, push_json: &str) -> serde_json::Result<Option<Board>> {
    apply_push_with_notices(prev, None, push_json)
}

/// Like `apply_push_from`, letting the caller supply the baseline's server-only `notices`
/// (`server_notices`) without cloning the mirror `Board` beforehand to strip local app notices.
pub fn apply_push_with_notices(
    prev: Option<(&Board, u64)>,
    server_notices: Option<&[crate::model::Notice]>,
    push_json: &str,
) -> serde_json::Result<Option<Board>> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct WirePush<'a> {
        rev: u64,
        base: Option<u64>,
        #[serde(borrow)]
        full: Option<&'a RawValue>,
        #[serde(borrow)]
        fields: Option<&'a RawValue>,
        gone: Option<Vec<String>>,
        lane_order: Option<Vec<String>>,
        #[serde(borrow)]
        lanes: Option<Vec<&'a RawValue>>,
        sessions_of: Option<HashMap<String, Vec<String>>>,
        sessions: Option<HashMap<String, Vec<crate::model::Session>>>,
        pr_order: Option<Vec<String>>,
        prs: Option<Vec<crate::model::PrItem>>,
        schedule_order: Option<Vec<String>>,
        schedules: Option<Vec<crate::schedules::Item>>,
        todo_order: Option<Vec<String>>,
        todos: Option<Vec<crate::todos::Todo>>,
        bot_order: Option<Vec<String>>,
        bots: Option<Vec<crate::bots::Item>>,
    }

    let push: WirePush<'_> = serde_json::from_str(push_json)?;
    if let Some(full) = push.full {
        return serde_json::from_str::<Board>(full.get()).map(Some);
    }
    let Some((prev, prev_rev)) = prev else { return Ok(None) };
    if push.base != Some(prev_rev) {
        return Ok(None);
    }

    let Some(lanes) = apply_lanes(&prev.lanes, push.lane_order.as_deref(), push.lanes.as_deref(), push.sessions_of.as_ref(), push.sessions)? else {
        return Ok(None);
    };
    let Some(prs) = apply_list(&prev.prs, push.pr_order.as_deref(), push.prs, |p| p.key.as_str()) else {
        return Ok(None);
    };
    let Some(schedules) = apply_list(&prev.schedules, push.schedule_order.as_deref(), push.schedules, |s| s.schedule.id.as_str()) else {
        return Ok(None);
    };
    let Some(todos) = apply_list(&prev.todos, push.todo_order.as_deref(), push.todos, |t| t.id.as_str()) else {
        return Ok(None);
    };
    let Some(bots) = apply_list(&prev.bots, push.bot_order.as_deref(), push.bots, |b| b.bot.id.as_str()) else {
        return Ok(None);
    };

    // Clone only the lightweight board header (never `lanes`/`prs`/`schedules`/`todos`/`bots`), restoring
    // server-only notices when requested so local app notices never leak into `taken.notices`.
    let mut head = prev.clone_header();
    if let Some(notices) = server_notices {
        head.notices = notices.to_vec();
    }
    let mut next = if push.fields.is_some() || push.gone.as_ref().is_some_and(|g| !g.is_empty()) {
        let mut map = match serde_json::to_value(&head)? {
            serde_json::Value::Object(m) => m,
            _ => return Ok(None),
        };
        if let Some(raw_fields) = push.fields {
            if let serde_json::Value::Object(fields) = serde_json::from_str::<serde_json::Value>(raw_fields.get())? {
                for (k, v) in fields {
                    map.insert(k, v);
                }
            }
        }
        if let Some(gone) = push.gone {
            for k in gone {
                map.remove(&k);
            }
        }
        serde_json::from_value(serde_json::Value::Object(map))?
    } else {
        head
    };
    next.rev = push.rev;
    next.lanes = lanes;
    next.prs = prs;
    next.schedules = schedules;
    next.todos = todos;
    next.bots = bots;
    Ok(Some(next))
}

/// Convenience wrapper for `apply_push_from` using `prev.rev`.
pub fn apply_push(prev: Option<&Board>, push_json: &str) -> serde_json::Result<Option<Board>> {
    apply_push_from(prev.map(|b| (b, b.rev)), push_json)
}

fn apply_lanes(
    prev: &[crate::model::Lane],
    lane_order: Option<&[String]>,
    lane_heads: Option<&[&RawValue]>,
    sessions_of: Option<&HashMap<String, Vec<String>>>,
    mut sessions: Option<HashMap<String, Vec<crate::model::Session>>>,
) -> serde_json::Result<Option<Vec<crate::model::Lane>>> {
    if lane_order.is_none() && lane_heads.is_none() && sessions_of.is_none() && sessions.is_none() {
        return Ok(Some(prev.to_vec()));
    }
    let prev_by_id: HashMap<&str, &crate::model::Lane> = prev.iter().map(|l| (l.id.as_str(), l)).collect();
    let mut head_by_id: HashMap<String, crate::model::Lane> = HashMap::new();
    if let Some(heads) = lane_heads {
        for raw in heads {
            // A lane head omits `sessions`, which `Lane` requires during deserialization.
            let text = raw.get().trim();
            let inner = text.strip_prefix('{').and_then(|s| s.strip_suffix('}')).unwrap_or("").trim();
            let full = if inner.is_empty() { "{\"sessions\":[]}".to_string() } else { format!("{{{inner},\"sessions\":[]}}") };
            let lane: crate::model::Lane = serde_json::from_str(&full)?;
            head_by_id.insert(lane.id.clone(), lane);
        }
    }
    let order: Vec<&str> = match lane_order {
        Some(ids) => ids.iter().map(String::as_str).collect(),
        None => prev.iter().map(|l| l.id.as_str()).collect(),
    };
    let mut out = Vec::with_capacity(order.len());
    for id in order {
        let old = prev_by_id.get(id).copied();
        let head = head_by_id.remove(id);
        let keys = sessions_of.and_then(|m| m.get(id));
        let changed = sessions.as_mut().and_then(|m| m.remove(id));
        if head.is_none() && keys.is_none() && changed.is_none() {
            let Some(old) = old else { return Ok(None) };
            out.push(old.clone());
            continue;
        }
        let Some(next_sessions) = apply_sessions(old.map(|l| l.sessions.as_slice()).unwrap_or(&[]), keys.map(Vec::as_slice), changed) else {
            return Ok(None);
        };
        let mut lane = match (head, old) {
            (Some(h), _) => h,
            (None, Some(o)) => crate::model::clone_lane_header(o),
            (None, None) => return Ok(None),
        };
        lane.sessions = next_sessions;
        out.push(lane);
    }
    Ok(Some(out))
}

fn apply_sessions(
    prev: &[crate::model::Session],
    keys: Option<&[String]>,
    changed: Option<Vec<crate::model::Session>>,
) -> Option<Vec<crate::model::Session>> {
    let mut fresh: HashMap<String, crate::model::Session> = changed.unwrap_or_default().into_iter().map(|s| (s.key.clone(), s)).collect();
    match keys {
        None => Some(prev.iter().map(|s| fresh.remove(&s.key).unwrap_or_else(|| s.clone())).collect()),
        Some(order) => {
            let had: HashMap<&str, &crate::model::Session> = prev.iter().map(|s| (s.key.as_str(), s)).collect();
            let mut out = Vec::with_capacity(order.len());
            for k in order {
                if let Some(s) = fresh.remove(k) {
                    out.push(s);
                } else if let Some(&s) = had.get(k.as_str()) {
                    out.push(s.clone());
                } else {
                    return None;
                }
            }
            Some(out)
        }
    }
}

fn apply_list<T: Clone>(
    prev: &[T],
    order: Option<&[String]>,
    changed: Option<Vec<T>>,
    key_of: impl Fn(&T) -> &str,
) -> Option<Vec<T>> {
    if order.is_none() && changed.is_none() {
        return Some(prev.to_vec());
    }
    let mut fresh: HashMap<String, T> = changed.unwrap_or_default().into_iter().map(|x| (key_of(&x).to_string(), x)).collect();
    match order {
        None => {
            let had: HashMap<&str, usize> = prev.iter().enumerate().map(|(i, x)| (key_of(x), i)).collect();
            if fresh.keys().any(|k| !had.contains_key(k.as_str())) {
                return None;
            }
            Some(prev.iter().map(|x| fresh.remove(key_of(x)).unwrap_or_else(|| x.clone())).collect())
        }
        Some(keys) => {
            let had: HashMap<&str, &T> = prev.iter().map(|x| (key_of(x), x)).collect();
            let mut out = Vec::with_capacity(keys.len());
            for k in keys {
                if let Some(x) = fresh.remove(k) {
                    out.push(x);
                } else if let Some(&x) = had.get(k.as_str()) {
                    out.push(x.clone());
                } else {
                    return None;
                }
            }
            Some(out)
        }
    }
}

fn list<'a>(items: impl Iterator<Item = &'a str>) -> String {
    format!("[{}]", items.map(quoted).collect::<Vec<_>>().join(","))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{lane, session};
    use crate::model::{PrItem, Status};
    use serde_json::{json, Value};

    fn pr(n: u64, title: &str) -> PrItem {
        serde_json::from_value(json!({
            "key": format!("o/r#{n}"), "repoSlug": "o/r", "repo": "r", "project": "P", "number": n, "title": title,
            "url": format!("https://github.com/o/r/pull/{n}"), "state": "open", "author": "ana", "mine": false,
            "reviewRequested": false, "head": "b", "checks": crate::model::Checks::default(), "merge": crate::model::Merge::default(), "additions": 1, "deletions": 0,
            "changedFiles": 1, "createdAt": 1, "updatedAt": 2, "lanes": [], "sessions": [], "labels": []
        }))
        .expect("a PR")
    }

    fn with(key: &str, status: Status) -> crate::model::Session {
        crate::model::Session { status, ..session(key) }
    }

    fn schedule(id: &str, next_at: i64) -> crate::schedules::Item {
        let schedule = crate::schedules::Schedule { id: id.into(), name: format!("Schedule {id}"), ..Default::default() };
        crate::schedules::Item { schedule, next_at: Some(next_at), ..Default::default() }
    }

    fn todo(id: &str, title: &str) -> crate::todos::Todo {
        serde_json::from_value(json!({ "id": id, "title": title })).expect("a todo")
    }

    fn bot(id: &str, next_at: i64) -> crate::bots::Item {
        let bot = crate::bots::Bot { id: id.into(), slug: id.into(), name: format!("Bot {id}"), ..Default::default() };
        crate::bots::Item { bot, next_at: Some(next_at), ..Default::default() }
    }

    /// The boards a run of pushes goes through, each changing the one before as publishes do.
    fn boards() -> Vec<Board> {
        let first = Board {
            generated_at: 1_000,
            rev: 1,
            lanes: vec![lane("/work/app", vec![session("claude:a:1"), session("claude:a:2"), session("claude:a:3")]), lane("/work/api", vec![session("codex:c:4")])],
            prs: vec![pr(1, "Add teams"), pr(2, "Fix login")],
            github_current: [("o/r".to_string(), Some(900))].into(),
            schedules: vec![schedule("s-1", 5_000), schedule("s-2", 9_000)],
            todos: vec![todo("t-1", "Write the guide"), todo("t-2", "Fix the bar")],
            bots: vec![bot("b-1", 5_000), bot("b-2", 9_000)],
            ..Board::default()
        };
        let mut boards = vec![first];
        let mut next = |change: &dyn Fn(&mut Board)| {
            let mut b = boards.last().unwrap().clone();
            b.rev += 1;
            b.generated_at += 1_000;
            change(&mut b);
            boards.push(b);
        };
        // A session's status, the most common change.
        next(&|b| b.lanes[0].sessions[1] = with("claude:a:2", Status::Working));
        // Sessions reordered in a lane, and a lane's own field.
        next(&|b| {
            b.lanes[0].sessions.swap(0, 1);
            b.lanes[1].headline = "Fixing the login".into();
        });
        // A lane comes, one goes, and a session moves to the new one.
        next(&|b| {
            let moved = b.lanes[0].sessions.remove(2);
            b.lanes.remove(1);
            b.lanes.insert(0, lane("/work/app-fix", vec![moved, session("claude:a:5")]));
        });
        // A PR changes, one comes, one goes; a field changes and one goes from the board.
        next(&|b| {
            b.prs[0].title = "Add teams and roles".into();
            b.prs.remove(1);
            b.prs.push(pr(3, "Bump deps"));
            b.loading = true;
            b.github_current.clear();
        });
        // A schedule's check moves its next run; a todo changes, and one comes ahead of the rest;
        // one bot's next run moves while the other stays as it was.
        next(&|b| {
            b.schedules[1].next_at = Some(12_000);
            b.todos[0].title = "Write the guide's first part".into();
            b.todos.insert(0, todo("t-3", "Bump deps"));
            b.bots[1].next_at = Some(12_000);
        });
        // Only the time.
        next(&|_| {});
        boards
    }

    fn pushes(boards: &[Board]) -> Vec<Push> {
        let mut feed = Feed::default();
        boards.iter().map(|b| feed.push(b).expect("pushed")).collect()
    }

    fn value(push: &Push) -> Value {
        serde_json::from_str(push.json.get()).expect("JSON")
    }

    #[test]
    fn the_first_push_is_whole_and_the_rest_only_what_changed() {
        let boards = boards();
        let pushes = pushes(&boards);
        assert!(pushes[0].whole);
        assert_eq!(value(&pushes[0])["full"], serde_json::to_value(&boards[0]).unwrap());
        assert!(pushes[1..].iter().all(|p| !p.whole));

        // One session, and the time.
        let one = value(&pushes[1]);
        assert_eq!((one["rev"].as_u64(), one["base"].as_u64()), (Some(2), Some(1)));
        assert_eq!(one["sessions"]["/work/app"].as_array().map(|s| s.len()), Some(1));
        assert_eq!(one["sessions"]["/work/app"][0]["key"], "claude:a:2");
        assert_eq!(one["fields"].as_object().map(|f| f.keys().cloned().collect::<Vec<_>>()), Some(vec!["generatedAt".to_string()]));
        for absent in ["lanes", "laneOrder", "sessionsOf", "prs", "prOrder", "schedules", "scheduleOrder", "todos", "todoOrder", "bots", "botOrder", "gone"] {
            assert!(one.get(absent).is_none(), "{absent}");
        }

        // A new order says the keys, and a lane's field sends the lane without its sessions.
        let order = value(&pushes[2]);
        assert_eq!(order["sessionsOf"]["/work/app"], json!(["claude:a:2", "claude:a:1", "claude:a:3"]));
        assert!(order.get("sessions").is_none(), "no session changed");
        assert_eq!(order["lanes"][0]["headline"], "Fixing the login");
        assert!(order["lanes"][0].get("sessions").is_none());

        // A moved session is sent with its new lane, whole; the lane that went is only missing.
        let moved = value(&pushes[3]);
        assert_eq!(moved["laneOrder"], json!(["/work/app-fix", "/work/app"]));
        assert_eq!(moved["sessions"]["/work/app-fix"].as_array().map(|s| s.len()), Some(2));
        assert_eq!(moved["sessionsOf"]["/work/app"], json!(["claude:a:2", "claude:a:1"]));

        // PRs by key; a field the board no longer writes is gone.
        let prs = value(&pushes[4]);
        assert_eq!(prs["prOrder"], json!(["o/r#1", "o/r#3"]));
        assert_eq!(prs["prs"].as_array().map(|p| p.iter().map(|p| p["key"].clone()).collect::<Vec<_>>()), Some(vec![json!("o/r#1"), json!("o/r#3")]));
        assert_eq!(prs["gone"], json!(["githubCurrent"]));
        assert_eq!(prs["fields"]["loading"], true);

        // Schedules, todos and bots by id, as PRs go: only the ones that changed, and the order
        // when it did, never the whole list as a field.
        let lists = value(&pushes[5]);
        let ids = |v: &Value| v.as_array().map(|items| items.iter().map(|i| i["id"].clone()).collect::<Vec<_>>());
        assert_eq!(ids(&lists["schedules"]), Some(vec![json!("s-2")]));
        assert!(lists.get("scheduleOrder").is_none(), "the schedules' order didn't change");
        assert_eq!(ids(&lists["todos"]), Some(vec![json!("t-3"), json!("t-1")]));
        assert_eq!(lists["todoOrder"], json!(["t-3", "t-1", "t-2"]));
        assert_eq!(ids(&lists["bots"]), Some(vec![json!("b-2")]));
        assert!(lists.get("botOrder").is_none(), "the bots' order didn't change");
        assert_eq!(lists["fields"].as_object().map(|f| f.keys().cloned().collect::<Vec<_>>()), Some(vec!["generatedAt".to_string()]));

        // Nothing but the time: a few bytes.
        assert!(pushes[6].json.get().len() < 80, "{}", pushes[6].json.get());
    }

    #[test]
    fn sessions_that_cant_be_told_apart_go_whole() {
        let boards = boards();
        let mut feed = Feed::default();
        feed.push(&boards[0]).unwrap();
        let mut twice = boards[1].clone();
        twice.lanes[0].sessions.push(session("claude:a:1"));
        assert!(feed.push(&twice).unwrap().whole);
        assert!(feed.push(&boards[2]).unwrap().whole, "and the next, since what was sent couldn't be kept");
        assert!(!feed.push(&boards[3]).unwrap().whole);
        // So do two schedules or two bots with one id.
        let mut again = boards[4].clone();
        again.schedules.push(schedule("s-1", 7_000));
        assert!(feed.push(&again).unwrap().whole);
        assert!(feed.push(&boards[4]).unwrap().whole);
        let mut dup_bot = boards[5].clone();
        dup_bot.bots.push(bot("b-1", 7_000));
        assert!(feed.push(&dup_bot).unwrap().whole);
    }

    /// The pushes `boards` go through, with each board as a window should have it once the push
    /// is applied: src/boardPush.test.ts applies them, so the two sides can't drift apart. Written
    /// with `CODEALONG_WRITE_FIXTURES=1 cargo test pushes_fixture`.
    #[test]
    fn pushes_fixture_is_current() {
        let boards = boards();
        let made = Value::Array(pushes(&boards).iter().zip(&boards).map(|(p, b)| json!({ "push": value(p), "board": serde_json::to_value(b).unwrap() })).collect());
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../src/testing/boardPushes.json");
        if std::env::var_os("CODEALONG_WRITE_FIXTURES").is_some() {
            std::fs::write(&path, serde_json::to_string_pretty(&made).unwrap() + "\n").unwrap();
        }
        let kept: Value = serde_json::from_str(&std::fs::read_to_string(&path).expect("the fixture")).expect("JSON");
        assert!(kept == made, "src/testing/boardPushes.json is stale: write it again with `CODEALONG_WRITE_FIXTURES=1 cargo test pushes_fixture`");
    }

    #[test]
    fn push_raw_matches_push_even_when_server_rev_differs() {
        let boards = boards();
        let (mut expected, mut raw_feed) = (Feed::default(), Feed::default());
        for (i, b) in boards.iter().enumerate() {
            let mut from_server = b.clone();
            from_server.rev = 900 + i as u64;
            let server_json = serde_json::to_string(&from_server).unwrap();
            let a = expected.push(b).unwrap();
            let c = raw_feed.push_raw(b, &server_json).unwrap();
            assert_eq!(a.whole, c.whole, "step {i}");
            assert_eq!(value(&a), value(&c), "step {i}");
        }
    }

    #[test]
    fn apply_push_reconstructs_every_step_of_board_pushes_fixture() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../src/testing/boardPushes.json");
        let steps: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(&path).expect("boardPushes.json")).expect("JSON");
        let mut current: Option<Board> = None;
        for (i, step) in steps.iter().enumerate() {
            let push_json = serde_json::to_string(&step["push"]).unwrap();
            let next = apply_push(current.as_ref(), &push_json).expect("apply_push ok").expect("matched base");
            assert_eq!(serde_json::to_value(&next).unwrap(), step["board"], "step {i}");
            current = Some(next);
        }
        // Base mismatch returns Ok(None) so the caller can fall back to a full read.
        let wrong_base = serde_json::to_string(&steps[1]["push"]).unwrap();
        assert!(apply_push(current.as_ref(), &wrong_base).unwrap().is_none());
    }

    #[test]
    fn translate_push_and_notices_push_chain_with_local_notices_without_refeeding() {
        let mut s_boards = boards();
        // Start from server rev 0 (cold start) and increment through the fixture boards.
        for (i, b) in s_boards.iter_mut().enumerate() {
            b.rev = i as u64;
        }
        let mut server_feed = Feed::default();
        let server_pushes: Vec<Push> = s_boards.iter().map(|b| server_feed.push(b).unwrap()).collect();

        let local_notice = crate::model::Notice { key: "desktop.json".into(), title: "desktop.json has a problem".into(), text: "disk full".into(), ..Default::default() };

        let mut window_board: Option<Board> = None;
        let mut app_rev = 0u64;
        let mut mirror_notices: Vec<crate::model::Notice> = Vec::new();
        let mut mirror_board: Option<Board> = None;
        let mut server_notices: Vec<crate::model::Notice> = Vec::new();
        let mut server_rev: Option<u64> = None;
        let mut has_local = false;

        for (i, sp) in server_pushes.iter().enumerate() {
            let push_str = sp.json.get();
            assert_eq!(push_rev(push_str).unwrap(), i as u64);

            // Inject a ping local-notice addition between server push 1 and 2, and clear it between 3 and 4.
            if i == 2 || i == 4 {
                has_local = i == 2;
                let prev_rev = app_rev;
                app_rev += 1;
                let mut next_notices = server_notices.clone();
                if has_local {
                    next_notices.push(local_notice.clone());
                }
                let np = notices_push(prev_rev, app_rev, &next_notices).unwrap();
                assert!(!np.whole);
                let next_win = apply_push(window_board.as_ref(), np.json.get()).unwrap().expect("ping notices delta chains");
                assert_eq!(next_win.rev, app_rev);
                assert_eq!(next_win.notices, next_notices);
                mirror_notices = next_notices;
                if let Some(mb) = mirror_board.as_mut() {
                    mb.rev = app_rev;
                    mb.notices = mirror_notices.clone();
                }
                window_board = Some(next_win);
            }

            let mut applied = apply_push_with_notices(
                server_rev.and_then(|sr| mirror_board.as_ref().map(|b| (b, sr))),
                Some(&server_notices),
                push_str,
            )
            .unwrap()
            .expect("server push applies");
            server_rev = Some(applied.rev);
            server_notices = applied.notices.clone();

            let prev_app_rev = app_rev;
            app_rev += 1;
            applied.rev = app_rev;
            applied.notices = server_notices.clone();
            if has_local && !applied.notices.iter().any(|n| n.key == local_notice.key) {
                applied.notices.push(local_notice.clone());
            }

            let translated = translate_push(push_str, &applied, prev_app_rev, app_rev, &mirror_notices, has_local).unwrap();
            assert_eq!(translated.whole, sp.whole, "step {i} stays delta iff server sent delta");
            let next_win = apply_push(window_board.as_ref(), translated.json.get()).unwrap().expect("translated push chains");
            assert_eq!(serde_json::to_value(&next_win).unwrap(), serde_json::to_value(&applied).unwrap(), "step {i}");
            mirror_notices = applied.notices.clone();
            mirror_board = Some(applied);
            window_board = Some(next_win);
        }
    }

    #[test]
    fn translate_push_counts_union_of_changed_lanes_including_disjoint_and_reorder_only() {
        let lane_a = lane("/work/a", vec![with("claude:a:1", Status::Idle), with("claude:a:2", Status::Idle)]);
        let lane_b = lane(r"C:\work\b", vec![with("claude:b:1", Status::Idle)]);
        let b0 = Board { rev: 1, lanes: vec![lane_a.clone(), lane_b.clone()], ..Default::default() };

        let mut feed = Feed::default();
        let _ = feed.push(&b0).unwrap();

        // 1. Disjoint lanes: head change in lane A + session change in lane B (with Windows backslashes).
        let mut b1 = b0.clone();
        b1.rev = 2;
        b1.lanes[0].headline = "Updated headline".into();
        b1.lanes[1].sessions[0].title = "Updated session".into();
        let p1 = feed.push(&b1).unwrap();
        let t1 = translate_push(p1.json.get(), &b1, 1, 2, &[], false).unwrap();
        assert_eq!((p1.lanes, p1.sessions), (2, 1));
        assert_eq!((t1.lanes, t1.sessions), (2, 1));

        // 2. Reorder-only in lane A: only `sessionsOf` is emitted (no `lanes` and no `sessions`).
        let mut b2 = b1.clone();
        b2.rev = 3;
        b2.lanes[0].sessions.swap(0, 1);
        let p2 = feed.push(&b2).unwrap();
        let t2 = translate_push(p2.json.get(), &b2, 2, 3, &[], false).unwrap();
        assert!(p2.json.get().contains("\"sessionsOf\"") && !p2.json.get().contains("\"lanes\"") && !p2.json.get().contains("\"sessions\":"), "{}", p2.json.get());
        assert_eq!((p2.lanes, p2.sessions), (1, 0));
        assert_eq!((t2.lanes, t2.sessions), (1, 0));

        // 3. Same lane changing head, session, and session order counts once (union, not sum).
        let mut b3 = b2.clone();
        b3.rev = 4;
        b3.lanes[0].headline = "Another headline".into();
        b3.lanes[0].sessions[0].title = "Renamed".into();
        b3.lanes[0].sessions.swap(0, 1);
        let p3 = feed.push(&b3).unwrap();
        let t3 = translate_push(p3.json.get(), &b3, 3, 4, &[], false).unwrap();
        assert_eq!((p3.lanes, p3.sessions), (1, 1));
        assert_eq!((t3.lanes, t3.sessions), (1, 1));
    }
}
