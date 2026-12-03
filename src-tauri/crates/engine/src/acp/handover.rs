//! Handing live ACP adapter processes and their sessions across a server `exec` (serve.rs
//! `hand_over` / `take_handover`), so an engine relaunch doesn't cut off running hosted agents.
//!
//! Each account runs one adapter process (`Agent`) over stdin/stdout pipes (`rpc::Client`). On
//! `hand_over`, we briefly wait for any short control RPCs (`session/new`, `session/load`,
//! `session/set_config_option`, `session/delete`, permission answers) to finish, then freeze each
//! clean adapter's pipes (`rpc::Client::hand_over`) and serialize its sessions (including in-flight
//! `session/prompt` request IDs, pending permission requests, queued prompts, and queued
//! model/effort switches). Any account that can't be handed over cleanly (still mid-control-RPC,
//! upgraded npm adapter packages on the receiving side, or an adapter told in `initialize` what
//! another build of Codealong takes, which it goes by for good) is skipped and falls back to the
//! existing `hosted.json` `cut_off` + `Carry on` path.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{client_capabilities, flush_queued, hear, note_queue, note_turn, notify, package_stamp, queue, resume_turn, state, stopped, sync_turn, Agent, Change, Claim, HeldPrompt, Hosted, Permission, ReconcileState, State, TurnMark, HANDING_OVER};
use crate::model::{Harness, QueuedMessage};
use crate::os::procs::Fd;
use crate::rpc;

/// How long `hand_over` waits for short control RPCs (`session/load`, `session/set_config_option`,
/// permission answers, etc.) to finish before freezing each adapter.
const CONTROL_WAIT: Duration = Duration::from_secs(2);

/// How long `hand_over` waits for a `run_turn` thread whose `session/prompt` answer arrived right
/// as the reader was stopping to finish recording its turn result in memory.
const TURN_SETTLE_WAIT: Duration = Duration::from_millis(500);

/// One session's in-memory state carried across a server `exec`.
#[derive(Serialize, Deserialize, Debug, Clone)]
struct HandedSession {
    key: String,
    id: String,
    cwd: String,
    loaded: bool,
    held: bool,
    running: bool,
    prompt_id: Option<u64>,
    #[serde(default)]
    prompt_sent_at: Option<i64>,
    #[serde(default)]
    reconciled: Option<(u64, i64)>,
    since: i64,
    #[serde(default)]
    last_update_at: i64,
    #[serde(default)]
    note_seq: i64,
    permissions: Vec<Permission>,
    /// Serialized as bare prompt texts so rolling back to a pre-#331 server build still
    /// deserializes cleanly, while deserializing both bare strings (pre-#331) and structured
    /// `{id, at, text}` objects (#331) on upgrade; new builds also carry structured entries with
    /// authorship in `queued_items`.
    #[serde(default, serialize_with = "serialize_queue_strings", deserialize_with = "deserialize_handed_queue")]
    queue: Vec<HeldPrompt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    queued_items: Vec<HeldPrompt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    starting_prompt: Option<HeldPrompt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    returned: Vec<QueuedMessage>,
    pending_model: Option<String>,
    pending_effort: Option<String>,
    text: String,
    tool: Option<String>,
    error: Option<String>,
    options: Value,
    /// None from a server before it was written down.
    #[serde(default)]
    no_model: Option<super::NoModel>,
    remembered: bool,
    #[cfg(test)]
    #[serde(skip)]
    remembered_file: Option<PathBuf>,
    cut_off: Option<i64>,
    #[serde(default)]
    not_cut_off: Option<i64>,
    #[serde(default)]
    cancelled: bool,
}

/// Serializes `HandedSession::queue` as bare strings for rollback compatibility with pre-#331 builds.
fn serialize_queue_strings<S: serde::Serializer>(queue: &[HeldPrompt], s: S) -> std::result::Result<S::Ok, S::Error> {
    use serde::ser::SerializeSeq;
    let mut seq = s.serialize_seq(Some(queue.len()))?;
    for m in queue {
        seq.serialize_element(&m.text)?;
    }
    seq.end()
}

/// Deserializes `HandedSession::queue` from either structured `{id, at, text}` entries (#331) or
/// legacy bare strings (pre-#331), preserving #331's message IDs and timestamps intact.
fn deserialize_handed_queue<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Vec<HeldPrompt>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Entry {
        Structured(HeldPrompt),
        Legacy(String),
    }
    Ok(Vec::<Entry>::deserialize(d)?
        .into_iter()
        .map(|e| match e {
            Entry::Structured(m) => m,
            Entry::Legacy(text) => queue::make(text),
        })
        .collect())
}

/// One account's running adapter process and its sessions as handed across a server `exec`.
/// `stdin_fd` and `stdout_fd` travel via `HandOverSocket` (`serve.rs`) rather than JSON.
#[derive(Serialize, Deserialize, Debug)]
pub struct Handed {
    pub account: String,
    who: Option<(Harness, PathBuf)>,
    packages: Option<String>,
    /// What Codealong told it it takes (`client_capabilities`), which it goes by while it runs
    /// (claude-agent-acp leaves `AskUserQuestion` out of every session for a client that takes
    /// no forms). None from a server before it was written down.
    #[serde(default)]
    told: Option<Value>,
    pub pid: u32,
    caps: Value,
    next_id: u64,
    pending_ids: Vec<u64>,
    unread: Vec<u8>,
    sessions: Vec<HandedSession>,
    #[serde(skip)]
    pub stdin_fd: Fd,
    #[serde(skip)]
    pub stdout_fd: Fd,
}

impl Handed {
    fn close_fds(&mut self) {
        for fd in [&mut self.stdin_fd, &mut self.stdout_fd] {
            if *fd >= 0 {
                // SAFETY: each non-negative descriptor is uniquely owned by this `Handed`.
                unsafe { crate::os::pty::close(*fd) };
                *fd = -1;
            }
        }
    }
}

/// Whether any ACP adapter process is currently running and alive, which a server replaced by a
/// new build hands over (`server.rs` `Request::HandOver`).
pub fn any_running() -> bool {
    state().agents.values().any(|a| !a.client.is_closed())
}

/// Whether `account` has any short control RPC or transition in flight that prevents a clean
/// hand-over right now. Long-running `session/prompt` RPCs with a recorded `prompt_id` are fine.
fn has_control_in_flight(st: &State, account: &str, ag: &Agent) -> bool {
    let mut prompt_ids: HashSet<u64> = HashSet::new();
    for h in st.sessions.values().filter(|h| h.account == account) {
        if h.deleting || h.replaying || h.loading > 0 || h.cancelling > 0 || h.permissions.iter().any(|p| p.answering) {
            return true;
        }
        if h.running {
            match h.prompt_id {
                Some(id) => {
                    prompt_ids.insert(id);
                }
                // `begin` ran, `session/load` or `session/prompt` write hasn't completed yet.
                None => return true,
            }
        }
    }
    ag.client.pending_ids().into_iter().any(|id| !prompt_ids.contains(&id))
}

/// Hands every live ACP adapter process and its loaded/held sessions to the next server build
/// (`serve.rs::hand_over`). Sets `HANDING_OVER` so no new turns or control RPCs begin meanwhile.
pub fn hand_over() -> Vec<Handed> {
    HANDING_OVER.store(true, Ordering::SeqCst);
    hand_over_matching(|_| true)
}

fn hand_over_matching(pick: impl Fn(&str) -> bool) -> Vec<Handed> {
    let candidates: Vec<(String, Arc<Agent>)> = {
        let st = state();
        st.agents.iter().filter(|(name, ag)| pick(name) && !ag.client.is_closed()).map(|(name, ag)| (name.clone(), ag.clone())).collect()
    };
    if candidates.is_empty() {
        return Vec::new();
    }
    let until = Instant::now() + CONTROL_WAIT;
    while Instant::now() < until {
        let busy = {
            let st = state();
            candidates.iter().any(|(name, ag)| !ag.client.is_closed() && has_control_in_flight(&st, name, ag))
        };
        if !busy {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let mut out = Vec::new();
    for (account, ag) in candidates {
        let ready = {
            let st = state();
            !ag.client.is_closed() && !has_control_in_flight(&st, &account, &ag)
        };
        if !ready {
            eprintln!("ACP adapter for {account} had a control RPC in flight; skipping hand-over.");
            continue;
        }
        let Some(client) = ag.client.hand_over() else { continue };
        let pending_set: HashSet<u64> = client.pending_ids.iter().copied().collect();
        // If a `session/prompt` response arrived right as the stdout reader stopped, wait briefly
        // for `run_turn_loop` to record the turn end and clear `running`/`prompt_id`.
        let settle_until = Instant::now() + TURN_SETTLE_WAIT;
        let settled = loop {
            let settling = {
                let st = state();
                st.sessions.values().any(|h| h.account == account && h.running && h.prompt_id.is_none_or(|id| !pending_set.contains(&id)))
            };
            if !settling {
                break true;
            }
            if Instant::now() >= settle_until {
                break false;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let mut handed = Handed {
            account: account.clone(),
            who: ag.who.clone(),
            packages: ag.packages.clone(),
            // Every adapter this server runs was told what it says now: it started one, or took
            // one over only when it had been told the same (`take_over`).
            told: Some(client_capabilities()),
            pid: client.pid,
            caps: ag.caps.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            next_id: client.next_id,
            pending_ids: client.pending_ids,
            unread: client.unread,
            sessions: Vec::new(),
            stdin_fd: client.stdin_fd,
            stdout_fd: client.stdout_fd,
        };
        if !settled {
            eprintln!("ACP adapter for {account} didn't settle in time; skipping hand-over.");
            handed.close_fds();
            continue;
        }
        let (sessions, valid) = {
            let mut st = state();
            let mut prompt_ids: HashSet<u64> = HashSet::new();
            let mut ok = true;
            let mut list = Vec::new();
            for (key, h) in st.sessions.iter().filter(|(_, h)| h.account == account && (h.loaded || h.held)) {
                if h.deleting || h.replaying || h.loading > 0 || h.cancelling > 0 || h.permissions.iter().any(|p| p.answering) {
                    ok = false;
                    break;
                }
                if h.running {
                    match h.prompt_id {
                        Some(id) if pending_set.contains(&id) => {
                            prompt_ids.insert(id);
                        }
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                }
                list.push(HandedSession {
                    key: key.clone(),
                    id: h.id.clone(),
                    cwd: h.cwd.clone(),
                    loaded: h.loaded,
                    held: h.held,
                    running: h.running,
                    prompt_id: h.prompt_id,
                    prompt_sent_at: h.prompt_sent_at,
                    reconciled: h.reconciling.filter(|r| r.sent).map(|r| (r.prompt_id, r.ended_at)),
                    since: h.since,
                    last_update_at: h.last_update_at,
                    note_seq: h.note_seq,
                    permissions: h.permissions.clone(),
                    queue: h.queue.clone(),
                    queued_items: h.queue.clone(),
                    starting_prompt: h.starting_prompt.as_ref().map(|sp| sp.msg.clone()),
                    returned: {
                        let mut r = h.returned.clone();
                        if let Some(sp) = &h.starting_prompt {
                            r.extend(sp.deferred_returned.iter().cloned());
                        }
                        r
                    },
                    pending_model: h.pending_model.clone(),
                    pending_effort: h.pending_effort.clone(),
                    text: h.text.clone(),
                    tool: h.tool.clone(),
                    error: h.error.clone(),
                    options: h.options.clone(),
                    no_model: h.no_model.clone(),
                    remembered: h.remembered,
                    #[cfg(test)]
                    remembered_file: h.remembered_file.clone(),
                    cut_off: h.cut_off,
                    not_cut_off: h.not_cut_off,
                    cancelled: h.turn.as_ref().is_some_and(Claim::is_cancelled),
                });
            }
            if ok && handed.pending_ids.iter().any(|id| !prompt_ids.contains(id)) {
                ok = false;
            }
            if ok {
                st.agents.remove(&account);
            }
            (list, ok)
        };
        if !valid {
            eprintln!("ACP adapter for {account} changed state during hand-over; skipping.");
            handed.close_fds();
            continue;
        }
        handed.sessions = sessions;
        out.push(handed);
    }
    out
}

/// Takes over ACP adapter processes and their sessions handed across an `exec` (`serve.rs`).
/// Must run before the engine's first board scan so handed-over active turns clear the `cut_off`
/// mark `load_remembered` reads from `hosted.json`. Returns how many adapters were taken over.
pub fn take_over(handed: Vec<Handed>) -> usize {
    let expected_packages = package_stamp();
    let told = client_capabilities();
    let mut taken = 0;
    for mut h in handed {
        if h.stdin_fd < 0 || h.stdout_fd < 0 {
            h.close_fds();
            let pid = h.pid;
            std::thread::spawn(move || crate::os::pty::reap(pid));
            continue;
        }
        if h.told.as_ref() != Some(&told) {
            eprintln!("ACP adapter for {} was told another build of Codealong's capabilities; letting it restart.", h.account);
            h.close_fds();
            let pid = h.pid;
            std::thread::spawn(move || crate::os::pty::reap(pid));
            continue;
        }
        if h.packages.as_deref().is_some_and(|was| was != expected_packages) {
            eprintln!("ACP adapter for {} was built for different package versions; letting it restart.", h.account);
            h.close_fds();
            let pid = h.pid;
            std::thread::spawn(move || crate::os::pty::reap(pid));
            continue;
        }
        let of = h.account.clone();
        // Gate the reader thread's callbacks until `ag` and its sessions are installed in `state()`
        // so a buffered `$/cancel_request` or update isn't dropped by `current()`.
        let ready = Arc::new((Mutex::new(false), Condvar::new()));
        let gate = ready.clone();
        // SAFETY: `serve.rs::take_handover` received both fds from `HandOverSocket` and passed
        // exclusive ownership here.
        let restored = unsafe {
            rpc::Client::from_handed(h.pid, h.stdin_fd, h.stdout_fd, h.next_id, &h.pending_ids, h.unread, rpc::Wire::JsonRpc2, move |link, heard| {
                let (lock, cv) = &*gate;
                let mut open = lock.lock().unwrap_or_else(|e| e.into_inner());
                while !*open {
                    open = cv.wait(open).unwrap_or_else(|e| e.into_inner());
                }
                drop(open);
                match heard {
                    rpc::Heard::Line(msg) => hear(&of, link, msg),
                    rpc::Heard::Closed(_) => stopped(&of, link),
                }
            })
        };
        h.stdin_fd = -1;
        h.stdout_fd = -1;
        let (client, mut waiters) = match restored {
            Ok(pair) => pair,
            Err(e) => {
                eprintln!("Couldn't take ACP adapter for {} over: {e}", h.account);
                let pid = h.pid;
                std::thread::spawn(move || crate::os::pty::reap(pid));
                continue;
            }
        };
        let ag = Arc::new(Agent { account: h.account.clone(), who: h.who, packages: h.packages, client, caps: Mutex::new(h.caps) });
        let mut to_resume = Vec::new();
        let mut to_flush = Vec::new();
        let mut to_sync_turn = Vec::new();
        let mut to_pause_turn = Vec::new();
        let mut to_note_queue = Vec::new();
        {
            let mut st = state();
            st.agents.insert(h.account.clone(), ag.clone());
            for s in h.sessions {
                let mut handed_queue = if !s.queued_items.is_empty() { s.queued_items } else { s.queue };
                queue::normalize(&mut handed_queue);
                if s.running {
                    let waiting = !s.permissions.is_empty();
                    let suppressed = waiting || s.cancelled;
                    if let Some((req_id, rx)) = s.prompt_id.and_then(|id| waiters.remove(&id).map(|rx| (id, rx))) {
                        let turn = if s.cancelled { Claim::already_cancelled() } else { Claim::already_sent() };
                        let takeover_now = crate::util::now_ms();
                        let persist_queue = !handed_queue.is_empty() || !s.returned.is_empty() || s.starting_prompt.is_some();
                        st.sessions.insert(
                            s.key.clone(),
                            Hosted {
                                account: h.account.clone(),
                                id: s.id,
                                cwd: s.cwd,
                                loaded: s.loaded,
                                held: s.held,
                                deleting: false,
                                close_after_turn: false,
                                running: true,
                                turn: Some(turn.clone()),
                                prompt_id: Some(req_id),
                                // When a legacy handover omitted `prompt_sent_at`, require fresh
                                // idle evidence after takeover rather than trusting `s.since`
                                // (which predates session pickup and prompt writes).
                                prompt_sent_at: Some(s.prompt_sent_at.unwrap_or(takeover_now)),
                                since: s.since,
                                last_update_at: s.last_update_at.max(s.since),
                                reconciling: s.reconciled.filter(|(id, _)| *id == req_id).map(|(prompt_id, ended_at)| ReconcileState { prompt_id, ended_at, sent: true }),
                                note_seq: s.note_seq.max(s.since),
                                permissions: s.permissions,
                                queue: handed_queue,
                                starting_prompt: s.starting_prompt.map(|msg| queue::StartingPrompt { msg, claim: Some(turn.clone()), in_flight: false, deferred_returned: Vec::new() }),
                                returned: s.returned,
                                pending_model: s.pending_model,
                                pending_effort: s.pending_effort,
                                replaying: false,
                                text: s.text,
                                tool: s.tool,
                                error: s.error,
                                options: s.options,
                                no_model: s.no_model,
                                remembered: s.remembered,
                                #[cfg(test)]
                                remembered_file: s.remembered_file,
                                cut_off: None,
                                not_cut_off: s.not_cut_off,
                                ..Default::default()
                            },
                        );
                        if persist_queue {
                            to_note_queue.push(s.key.clone());
                        }
                        if suppressed {
                            to_sync_turn.push((s.key.clone(), s.since));
                        }
                        to_resume.push((s.key, turn, req_id, rx, s.since));
                    } else {
                        let now = crate::util::now_ms();
                        if suppressed {
                            to_pause_turn.push((s.key.clone(), s.since, now));
                        }
                        let mut all_queued = Vec::with_capacity(handed_queue.len() + usize::from(s.starting_prompt.is_some()));
                        if let Some(starting) = s.starting_prompt {
                            all_queued.push(starting);
                        }
                        all_queued.extend(handed_queue);
                        let (queue, returned) = if suppressed {
                            let mut returned = s.returned;
                            queue::return_from(&mut returned, all_queued);
                            (Vec::new(), returned)
                        } else {
                            (all_queued, s.returned)
                        };
                        if !queue.is_empty() || !returned.is_empty() {
                            to_note_queue.push(s.key.clone());
                        }
                        st.sessions.insert(
                            s.key,
                            Hosted {
                                account: h.account.clone(),
                                id: s.id,
                                cwd: s.cwd,
                                loaded: s.loaded,
                                held: s.held,
                                deleting: false,
                                close_after_turn: false,
                                running: false,
                                turn: None,
                                prompt_id: None,
                                since: s.since,
                                last_update_at: s.since,
                                note_seq: s.note_seq.max(s.since),
                                permissions: Vec::new(),
                                queue,
                                returned,
                                pending_model: None,
                                pending_effort: None,
                                replaying: false,
                                text: String::new(),
                                tool: None,
                                error: s.error,
                                options: s.options,
                                no_model: s.no_model,
                                remembered: s.remembered,
                                #[cfg(test)]
                                remembered_file: s.remembered_file,
                                cut_off: (!suppressed).then_some(s.since),
                                not_cut_off: suppressed.then(|| s.not_cut_off.map_or(now, |w| w.max(now))),
                                ..Default::default()
                            },
                        );
                    }
                } else {
                    let has_queued = s.pending_model.is_some() || s.pending_effort.is_some() || !handed_queue.is_empty();
                    let persist_queue = !handed_queue.is_empty() || !s.returned.is_empty();
                    let key = s.key.clone();
                    st.sessions.insert(
                        s.key,
                        Hosted {
                            account: h.account.clone(),
                            id: s.id,
                            cwd: s.cwd,
                            loaded: s.loaded,
                            held: s.held,
                            deleting: false,
                            close_after_turn: false,
                            running: false,
                            turn: None,
                            prompt_id: None,
                            since: s.since,
                            last_update_at: s.last_update_at.max(s.since),
                            note_seq: s.note_seq.max(s.since),
                            permissions: s.permissions,
                            queue: handed_queue,
                            returned: s.returned,
                            pending_model: s.pending_model,
                            pending_effort: s.pending_effort,
                            replaying: false,
                            text: s.text,
                            tool: s.tool,
                            error: s.error,
                            options: s.options,
                            no_model: s.no_model,
                            remembered: s.remembered,
                            #[cfg(test)]
                            remembered_file: s.remembered_file,
                            cut_off: s.cut_off,
                            not_cut_off: s.not_cut_off,
                            ..Default::default()
                        },
                    );
                    if persist_queue {
                        to_note_queue.push(key.clone());
                    }
                    if has_queued {
                        to_flush.push(key);
                    }
                }
            }
        }
        // Release the reader callback gate now that `ag` and all sessions are in `state()`.
        {
            let (lock, cv) = &*ready;
            *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
            cv.notify_all();
        }
        // Reconcile still-running sessions against live state under `TURN_SYNC` so an immediate
        // `$/cancel_request` -> `on_withdrawn` on `from_handed`'s reader isn't clobbered.
        for (key, began) in to_sync_turn {
            sync_turn(&key, began);
        }
        for (key, began, at) in to_pause_turn {
            note_turn(&key, began, TurnMark::Paused(at));
        }
        for key in to_note_queue {
            note_queue(&key);
        }
        for (key, turn, req_id, rx, began) in to_resume {
            resume_turn(ag.clone(), key, turn, req_id, rx, began);
        }
        for key in to_flush {
            flush_queued(ag.clone(), key);
        }
        taken += 1;
    }
    if taken > 0 {
        notify(Change::Board);
    }
    taken
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::process::Command;

    fn fake_adapter(account: &str, script: &str) -> Arc<Agent> {
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", script]);
        let log = std::fs::OpenOptions::new().write(true).open("/dev/null").unwrap();
        let ag = super::super::connect(account, cmd, log).unwrap();
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        state().agents.insert(account.to_string(), ag.clone());
        ag
    }

    fn wait_until(timeout: Duration, cond: impl Fn() -> bool) -> bool {
        let until = Instant::now() + timeout;
        while Instant::now() < until {
            if cond() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    /// Handing over an ACP adapter with an active turn, a pending permission request, and a queued
    /// follow-up prompt keeps the adapter alive, answers the permission request on the resumed
    /// agent, finishes the active turn without marking `cut_off`, and runs the queued follow-up.
    #[cfg(unix)]
    #[test]
    fn handing_over_an_active_acp_turn_preserves_permissions_streaming_and_queue() {
        let account = "test-acp-handover";
        let key = format!("antigravity:{account}:s-handover");
        // Fake ACP adapter:
        // 1. Reads first `session/prompt`, asks a permission request (`id: 99`).
        // 2. Waits for the permission response (which arrives AFTER hand-over!), then streams a
        //    chunk and finishes prompt 1.
        // 3. Reads the queued second `session/prompt`, streams "queued ok", and answers it.
        let script = r#"
read p1
id1=${p1#*\"id\":}; id1=${id1%%,*}
printf '{"jsonrpc":"2.0","id":99,"method":"session/request_permission","params":{"sessionId":"s-handover","toolCall":{"toolCallId":"call-1","title":"Run test"},"options":[{"optionId":"allow","kind":"allow_once","name":"Allow"}]}}\n'
read perm
printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-handover","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"after handover"}}}}\n'
printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$id1"
read p2
id2=${p2#*\"id\":}; id2=${id2%%,*}
printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-handover","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"queued ok"}}}}\n'
printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$id2"
cat >/dev/null
"#;
        let ag = fake_adapter(account, script);
        let pid = ag.client.pid();
        let turn = {
            let mut st = state();
            let mut h = Hosted { account: account.into(), id: "s-handover".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() };
            let turn = super::super::begin(&mut h);
            queue::enqueue(&mut h, "follow up".into(), None);
            st.sessions.insert(key.clone(), h);
            turn
        };
        super::super::run_turn(ag.clone(), key.clone(), "first prompt".into(), turn);

        // Wait until the prompt id is recorded and the permission request has arrived.
        assert!(
            wait_until(Duration::from_secs(5), || {
                let st = state();
                st.sessions.get(&key).is_some_and(|h| h.prompt_id.is_some() && !h.permissions.is_empty())
            }),
            "prompt and permission request did not arrive"
        );

        // Hand over this test account and round-trip its JSON manifest as `serve.rs` does.
        let handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        let (stdin_fd, stdout_fd) = (handed[0].stdin_fd, handed[0].stdout_fd);
        let json = serde_json::to_vec(&handed).unwrap();
        let mut restored: Vec<Handed> = serde_json::from_slice(&json).unwrap();
        restored[0].stdin_fd = stdin_fd;
        restored[0].stdout_fd = stdout_fd;
        // Clear in-memory session to simulate a fresh server process (with a stale `cut_off` from
        // hosted.json that `take_over` must clear).
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s-handover".into(), cwd: "/w".into(), remembered: true, cut_off: Some(1234), ..Default::default() });
        drop(ag);
        assert!(crate::procs::pid_alive(pid), "adapter must stay alive after hand_over");

        assert_eq!(take_over(restored), 1);
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.running, "turn must still be running after take_over");
            assert_eq!(h.cut_off, None, "take_over must clear hosted.json cut_off");
            assert_eq!(h.permissions.len(), 1, "pending permission must survive take_over");
            assert_eq!(h.queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["follow up"]);
        }

        // Answer the permission request on the resumed server; both turns should complete cleanly.
        super::super::answer(&key, "call-1", crate::harness::Answer::Allow).unwrap();
        assert!(
            wait_until(Duration::from_secs(5), || {
                let st = state();
                st.sessions.get(&key).is_some_and(|h| !h.running && h.queue.is_empty())
            }),
            "resumed turn and queued follow-up did not finish"
        );
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!(h.cut_off, None);
            assert_eq!(h.error, None);
        }

        // Clean up the test adapter and session.
        state().sessions.remove(&key);
        let ag = state().agents.remove(account);
        drop(ag);
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)), "adapter should exit when dropped");
    }

    /// An adapter handed over with a stale npm package stamp is rejected on `take_over` so the new
    /// server restarts it with the upgraded packages instead of keeping the old version.
    #[cfg(unix)]
    #[test]
    fn take_over_skips_adapter_when_package_stamp_changed() {
        let account = "test-acp-pkg-mismatch";
        let ag = fake_adapter(account, "cat >/dev/null");
        let pid = ag.client.pid();
        let mut handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        handed[0].packages = Some("old-package@0.0.1".into());
        drop(ag);

        assert_eq!(take_over(handed), 0);
        assert!(!state().agents.contains_key(account));
        // Closing its stdin causes `cat` to exit and `take_over`'s reaper reaps it.
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
    }

    /// An adapter told in `initialize` what another build of Codealong takes, or handed over by a
    /// server from before that was written down, goes by that while it runs (claude-agent-acp
    /// leaves `AskUserQuestion` out for a client that takes no forms), so it's let go and restarts.
    #[cfg(unix)]
    #[test]
    fn take_over_skips_adapter_told_other_capabilities() {
        let account = "test-acp-told-mismatch";
        let ag = fake_adapter(account, "cat >/dev/null");
        let pid = ag.client.pid();
        let mut handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        assert_eq!(handed[0].told, Some(client_capabilities()));
        handed[0].told = None;
        drop(ag);

        assert_eq!(take_over(handed), 0);
        assert!(!state().agents.contains_key(account));
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
    }

    /// An account with an in-flight non-prompt control RPC (such as `session/load` or
    /// `session/set_config_option`) is detected by `has_control_in_flight` and not handed over
    /// mid-handshake.
    #[cfg(unix)]
    #[test]
    fn control_rpc_in_flight_is_detected() {
        let account = "test-acp-control-inflight";
        let ag = fake_adapter(account, "cat >/dev/null");
        let pid = ag.client.pid();
        {
            let st = state();
            assert!(!has_control_in_flight(&st, account, &ag));
        }
        let (_id, _rx) = ag.client.start_request_if("session/set_config_option", json!({}), None, || true).unwrap().unwrap();
        {
            let st = state();
            assert!(has_control_in_flight(&st, account, &ag));
        }
        let removed = state().agents.remove(account);
        drop((ag, removed));
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
    }

    /// A sent turn that was intentionally cancelled before server handover keeps its cancelled
    /// state across `hand_over` -> `take_over`, so if the adapter then exits without returning a
    /// `session/prompt` result, the new server does not mark it `cut_off`.
    #[test]
    fn handing_over_a_cancelled_turn_preserves_cancellation_on_adapter_exit() {
        if crate::os::is_windows() {
            return;
        }
        let account = "test-acp-handover-cancel";
        let key = format!("claude:{account}:s-cancel");
        let ag = fake_adapter(account, "while IFS= read -r _; do :; done");
        let pid = ag.client.pid();
        let (req_id, _rx) = ag.client.start_request_if("session/prompt", json!({ "sessionId": "s-cancel", "prompt": [] }), None, || true).unwrap().unwrap();
        let claim = Claim::already_sent();
        claim.mark_cancelled();
        let began = 1_796_150_000_000_i64;
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s-cancel".into(), cwd: "/w".into(), loaded: true, held: true, running: true, turn: Some(claim), prompt_id: Some(req_id), since: began, remembered: false, ..Default::default() },
        );

        let handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        assert!(handed[0].sessions[0].cancelled);
        state().sessions.remove(&key);
        drop(ag);

        assert_eq!(take_over(handed), 1);
        // Kill the adapter without returning a prompt result: must NOT mark `cut_off`.
        crate::os::procs::signal(pid, crate::os::procs::Signal::Kill).unwrap();
        assert!(wait_until(Duration::from_secs(5), || !state().sessions.get(&key).is_some_and(|h| h.running)));
        {
            let st = state();
            let h = st.sessions.get(&key).unwrap();
            assert_eq!(h.cut_off, None, "cancelled turn must not become cut_off after handover");
            assert!(h.not_cut_off.is_some());
        }
        state().sessions.remove(&key);
        state().agents.remove(account);
    }

    /// A `$/cancel_request` already buffered at takeover waits on the callback gate until
    /// `take_over` has installed the agent and sessions, so `on_withdrawn` removes the permission,
    /// responds to the adapter, and `hosted.json` converges to active instead of paused.
    #[test]
    fn take_over_handles_buffered_withdrawal_without_dropping_it() {
        if crate::os::is_windows() {
            return;
        }
        let dir = crate::store::test_dir("acp-handover-withdraw");
        let hosted_path = dir.join("hosted.json");
        let heard_path = dir.join("heard");
        let account = "test-acp-handover-withdraw";
        let key = format!("claude:{account}:s-withdraw");
        super::super::remember_in(&hosted_path, super::super::Remembered::new(Harness::Claude, account.into(), "s-withdraw".into(), "/w".into())).unwrap();
        let script = format!("while IFS= read -r line; do printf '%s\\n' \"$line\" >> '{}'; done", heard_path.display());
        let ag = fake_adapter(account, &script);
        let pid = ag.client.pid();
        let (req_id, _rx) = ag.client.start_request_if("session/prompt", json!({ "sessionId": "s-withdraw", "prompt": [] }), None, || true).unwrap().unwrap();
        let began = 1_796_150_000_000_i64;
        let perm = Permission { rpc: json!(77), tool_call: "call-77".into(), label: "Run".into(), input: None, options: Vec::new(), plan: false, answering: false, asked_at: began + 1, form: None };
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s-withdraw".into(), cwd: "/w".into(), loaded: true, held: true, running: true, turn: Some(Claim::already_sent()), prompt_id: Some(req_id), since: began, permissions: vec![perm], remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );

        let mut handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        // Simulate a `$/cancel_request` already sitting in the pipe at takeover.
        handed[0].unread = b"{\"jsonrpc\":\"2.0\",\"method\":\"$/cancel_request\",\"params\":{\"requestId\":77}}\n".to_vec();
        state().sessions.remove(&key);
        drop(ag);

        assert_eq!(take_over(handed), 1);
        assert!(wait_until(Duration::from_secs(5), || state().sessions.get(&key).is_some_and(|h| h.permissions.is_empty())));
        assert!(
            wait_until(Duration::from_secs(5), || std::fs::read_to_string(&heard_path).unwrap_or_default().contains(r#""id":77"#)),
            "withdrawn permission must receive its cancelled JSON-RPC response"
        );
        // `take_over` and `on_withdrawn` both synced against `hosted_path`; disk must converge to active.
        assert!(
            wait_until(Duration::from_secs(5), || {
                let disk: Vec<super::super::Remembered> = crate::store::read_or_default(&hosted_path);
                disk.iter().find(|r| r.account == account && r.id == "s-withdraw").is_some_and(|r| r.turn == Some(began) && r.paused_turn.is_none())
            }),
            "withdrawn permission must leave hosted.json active, not paused"
        );

        // End the fake adapter so `resume_turn` drops its `Arc<Agent>` and reaps the child.
        crate::os::procs::signal(pid, crate::os::procs::Signal::Kill).unwrap();
        assert!(wait_until(Duration::from_secs(5), || !state().sessions.get(&key).is_some_and(|h| h.running)));
        state().sessions.remove(&key);
        let ag = state().agents.remove(account);
        drop(ag);
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `hand_over` treats in-flight `cancel()` writes (`Hosted::cancelling > 0`) as a control
    /// operation so it waits rather than freezing stdin between draining `permissions` and writing
    /// the cancellation replies / `session/cancel`.
    #[test]
    fn hand_over_waits_for_in_flight_cancel_writes() {
        if crate::os::is_windows() {
            return;
        }
        let account = "test-acp-handover-cancelling";
        let key = format!("claude:{account}:s-cancelling");
        let ag = fake_adapter(account, "cat >/dev/null");
        let pid = ag.client.pid();
        let (req_id, _rx) = ag.client.start_request_if("session/prompt", json!({ "sessionId": "s-cancelling", "prompt": [] }), None, || true).unwrap().unwrap();
        let claim = Claim::already_sent();
        claim.mark_cancelled();
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s-cancelling".into(), cwd: "/w".into(), loaded: true, held: true, running: true, cancelling: 1, turn: Some(claim), prompt_id: Some(req_id), since: 1_000, ..Default::default() },
        );
        assert!(has_control_in_flight(&state(), account, &ag));

        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done_bg = done.clone();
        let bg = std::thread::spawn(move || {
            let handed = hand_over_matching(|a| a == account);
            done_bg.store(true, Ordering::SeqCst);
            handed
        });
        std::thread::sleep(Duration::from_millis(120));
        assert!(!done.load(Ordering::SeqCst), "hand_over must wait while cancel writes are in flight");
        // Finish the cancel writes -> hand_over can now freeze and succeed.
        state().sessions.get_mut(&key).unwrap().cancelling = 0;
        let mut handed = bg.join().unwrap();
        assert_eq!(handed.len(), 1);
        for h in &mut handed {
            h.close_fds();
        }
        state().sessions.remove(&key);
        drop(ag);
        crate::os::procs::signal(pid, crate::os::procs::Signal::Kill).unwrap();
        crate::os::pty::reap(pid);
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
    }

    /// An orphaned `session/prompt` carried across a server hand-over (including from an older
    /// server build that omitted `last_update_at` and `prompt_sent_at`) closes once the new server
    /// observes the adapter-owned Claude process reporting `idle` past the grace window, clearing
    /// `hosted.json`'s open turn.
    #[test]
    fn orphaned_prompt_closes_after_handover_once_harness_is_idle() {
        if crate::os::is_windows() {
            return;
        }
        super::super::init(|_| {});
        let dir = crate::store::test_dir("acp-handover-reconcile");
        let home_dir = dir.join("claude-home");
        let hosted_path = dir.join("hosted.json");
        let account = "test-acp-handover-reconcile";
        let key = format!("claude:{account}:s-stuck");
        super::super::remember_in(&hosted_path, super::super::Remembered::new(Harness::Claude, account.into(), "s-stuck".into(), "/w".into())).unwrap();
        let script = r#"
stuck_id=""
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"session/prompt"'*) stuck_id="$id" ;;
    *'"method":"session/cancel"'*)
      if [ -n "$stuck_id" ]; then
        printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"cancelled"}}\n' "$stuck_id"
        stuck_id=""
      fi
      ;;
  esac
done
"#;
        let ag = fake_adapter(account, script);
        let pid = ag.client.pid();
        let turn = {
            let mut st = state();
            let mut h = Hosted { account: account.into(), id: "s-stuck".into(), cwd: "/w".into(), loaded: true, held: true, remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() };
            let turn = super::super::begin(&mut h);
            h.since -= 30_000;
            h.last_update_at = h.since;
            st.sessions.insert(key.clone(), h);
            turn
        };
        super::super::run_turn(ag.clone(), key.clone(), "nudge during autonomous turn".into(), turn);
        assert!(wait_until(Duration::from_secs(5), || state().sessions.get(&key).is_some_and(|h| h.running && h.prompt_id.is_some())));
        let began = state().sessions[&key].since;

        let mut handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        // First verify the old wire shape without `_codealongFoldedPromptRecovery` in `caps`:
        // recovery stays disabled until the adapter restarts because `agentInfo` was not verified.
        handed[0].who = Some((Harness::Claude, home_dir.clone()));
        handed[0].packages = Some(package_stamp());
        handed[0].sessions[0].last_update_at = 0;
        handed[0].sessions[0].prompt_sent_at = None;
        let (stdin_fd, stdout_fd) = (handed[0].stdin_fd, handed[0].stdout_fd);
        let json = serde_json::to_vec(&handed).unwrap();
        let mut restored: Vec<Handed> = serde_json::from_slice(&json).unwrap();
        restored[0].stdin_fd = stdin_fd;
        restored[0].stdout_fd = stdout_fd;
        restored[0].sessions[0].remembered_file = Some(hosted_path.clone());
        state().sessions.remove(&key);
        drop(ag);

        let before_takeover = crate::util::now_ms();
        assert_eq!(take_over(restored), 1);
        assert!(!state().agents[account].needs_folded_prompt_recovery(), "inherited adapter without verified agentInfo cap must keep recovery disabled");
        let restored_sent_at = state().sessions[&key].prompt_sent_at.unwrap();
        assert!(restored_sent_at >= before_takeover, "legacy handover without prompt_sent_at must require fresh idle after takeover");

        // Even with fresh idle evidence, unverified legacy caps must not trigger recovery.
        let sessions_dir = home_dir.join("sessions");
        std::fs::create_dir_all(&sessions_dir).unwrap();
        let ended_at = restored_sent_at + 10_000;
        std::fs::write(
            sessions_dir.join(format!("{pid}.json")),
            format!(r#"{{"pid":{pid},"sessionId":"s-stuck","cwd":"/w","status":"idle","entrypoint":"sdk-ts","statusUpdatedAt":{ended_at}}}"#),
        )
        .unwrap();
        let now = ended_at + super::super::HARNESS_IDLE_GRACE_MS + 1_000;
        let mut unverified = crate::model::Session {
            harness: Harness::Claude,
            account: account.into(),
            id: "s-stuck".into(),
            live: true,
            status: crate::model::Status::Unread,
            turn_open: false,
            status_since: Some(ended_at),
            last_activity: ended_at,
            ..crate::fixtures::session(&key)
        };
        super::super::overlay_with(&mut unverified, 0, now, super::super::HARNESS_IDLE_GRACE_MS);
        assert!(state().sessions[&key].running && state().sessions[&key].reconciling.is_none());

        // Now verify the timestamp fallback with verified 0.81.2 caps: an idle between `begin()`
        // and takeover is rejected, while fresh idle strictly after takeover closes the turn.
        *state().agents[account].caps.lock().unwrap() = super::super::init_caps(
            &serde_json::json!({ "agentInfo": { "name": "@agentclientprotocol/claude-agent-acp", "version": "0.81.2" } }),
            true,
        );
        let stale_idle = began + 10_000;
        std::fs::write(
            sessions_dir.join(format!("{pid}.json")),
            format!(r#"{{"pid":{pid},"sessionId":"s-stuck","cwd":"/w","status":"idle","entrypoint":"sdk-ts","statusUpdatedAt":{stale_idle}}}"#),
        )
        .unwrap();
        let mut stale_sess = crate::model::Session {
            harness: Harness::Claude,
            account: account.into(),
            id: "s-stuck".into(),
            live: true,
            status: crate::model::Status::Unread,
            turn_open: false,
            status_since: Some(stale_idle),
            last_activity: stale_idle,
            ..crate::fixtures::session(&key)
        };
        super::super::overlay_with(&mut stale_sess, 0, restored_sent_at + super::super::HARNESS_IDLE_GRACE_MS + 1_000, super::super::HARNESS_IDLE_GRACE_MS);
        assert!(state().sessions[&key].running && state().sessions[&key].reconciling.is_none());

        // Fresh idle strictly after takeover closes the orphaned prompt and clears `hosted.json`.
        std::fs::write(
            sessions_dir.join(format!("{pid}.json")),
            format!(r#"{{"pid":{pid},"sessionId":"s-stuck","cwd":"/w","status":"idle","entrypoint":"sdk-ts","statusUpdatedAt":{ended_at}}}"#),
        )
        .unwrap();
        let mut idle = crate::model::Session {
            harness: Harness::Claude,
            account: account.into(),
            id: "s-stuck".into(),
            live: true,
            status: crate::model::Status::Unread,
            turn_open: false,
            status_since: Some(ended_at),
            last_activity: ended_at,
            ..crate::fixtures::session(&key)
        };
        super::super::overlay_with(&mut idle, 0, now, super::super::HARNESS_IDLE_GRACE_MS);
        assert!(wait_until(Duration::from_secs(5), || state().sessions.get(&key).is_some_and(|h| !h.running)), "handed-over orphaned prompt did not close");
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!((h.since, h.error.as_deref(), h.cut_off), (ended_at, None, None));
        }
        assert!(
            wait_until(Duration::from_secs(5), || {
                crate::store::read_or_default::<Vec<super::super::Remembered>>(&hosted_path).first().is_some_and(|r| r.turn.is_none())
            }),
            "hosted.json open turn must be cleared after handover reconciliation"
        );

        state().sessions.remove(&key);
        let ag = state().agents.remove(account);
        drop(ag);
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A handover between `session/cancel` being written and the adapter settling the orphaned
    /// prompt must preserve the sent-cancel claim so the new server does not send a second
    /// `session/cancel` that could discard a queued follow-up prompt.
    #[test]
    fn handover_after_reconcile_cancel_sends_only_one_cancel_and_completes_followup() {
        if crate::os::is_windows() {
            return;
        }
        super::super::init(|_| {});
        let dir = crate::store::test_dir("acp-handover-reconcile-once");
        let home_dir = dir.join("claude-home");
        let hosted_path = dir.join("hosted.json");
        let cancel_seen = dir.join("cancel-seen");
        let release_cancel = dir.join("release-cancel");
        let heard_path = dir.join("heard");
        let results_path = dir.join("results");
        struct TouchOnDrop(PathBuf);
        impl Drop for TouchOnDrop { fn drop(&mut self) { let _ = std::fs::write(&self.0, b"unwind"); } }
        let _release_on_unwind = TouchOnDrop(release_cancel.clone());
        let account = "test-acp-handover-reconcile-once";
        let key = format!("claude:{account}:s-once");
        super::super::remember_in(&hosted_path, super::super::Remembered::new(Harness::Claude, account.into(), "s-once".into(), "/w".into())).unwrap();
        let script = format!(
            r#"
cancel_seen="{cancel_seen}"
release_cancel="{release_cancel}"
heard="{heard}"
results="{results}"
stuck_id=""
first=1
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$heard"
  id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"session/prompt"'*)
      if [ "$first" = "1" ]; then
        first=0
        stuck_id="$id"
      else
        printf '%s:end_turn\n' "$id" >> "$results"
        printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"end_turn"}}}}\n' "$id"
      fi
      ;;
    *'"method":"session/cancel"'*)
      : > "$cancel_seen"
      if [ -n "$stuck_id" ]; then
        sid="$stuck_id"
        stuck_id=""
        (
          while [ ! -f "$release_cancel" ]; do sleep 0.02; done
          printf '%s:cancelled\n' "$sid" >> "$results"
          printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"cancelled"}}}}\n' "$sid"
        ) &
      fi
      ;;
  esac
done
"#,
            cancel_seen = cancel_seen.display(),
            release_cancel = release_cancel.display(),
            heard = heard_path.display(),
            results = results_path.display()
        );
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", &script]);
        let log = std::fs::OpenOptions::new().write(true).open("/dev/null").unwrap();
        let ag = super::super::connect_as(account, Some((Harness::Claude, home_dir.clone())), Some(package_stamp()), cmd, log).unwrap();
        let pid = ag.client.pid();
        *ag.caps.lock().unwrap() = super::super::init_caps(&json!({ "agentInfo": { "name": "@agentclientprotocol/claude-agent-acp", "version": "0.81.2" } }), true);
        state().agents.insert(account.to_string(), ag.clone());
        let turn = {
            let mut st = state();
            let mut h = Hosted { account: account.into(), id: "s-once".into(), cwd: "/w".into(), loaded: true, held: true, remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() };
            let turn = super::super::begin(&mut h);
            h.queue.push(HeldPrompt { id: "q1".into(), text: "Follow-up after cancel".into(), at: 1, author: None });
            st.sessions.insert(key.clone(), h);
            turn
        };
        super::super::run_turn(ag.clone(), key.clone(), "Stuck prompt".into(), turn);
        assert!(wait_until(Duration::from_secs(5), || state().sessions.get(&key).is_some_and(|h| h.running && h.prompt_id.is_some() && h.prompt_sent_at.is_some())));
        let sent_at = state().sessions[&key].prompt_sent_at.unwrap();
        let ended_at = sent_at + 10_000;
        let sessions_dir = home_dir.join("sessions");
        std::fs::create_dir_all(&sessions_dir).unwrap();
        std::fs::write(
            sessions_dir.join(format!("{pid}.json")),
            format!(r#"{{"pid":{pid},"sessionId":"s-once","cwd":"/w","status":"idle","entrypoint":"sdk-ts","statusUpdatedAt":{ended_at}}}"#),
        )
        .unwrap();
        let idle_sess = || crate::model::Session {
            harness: Harness::Claude,
            account: account.into(),
            id: "s-once".into(),
            live: true,
            status: crate::model::Status::Unread,
            turn_open: false,
            status_since: Some(ended_at),
            last_activity: ended_at,
            ..crate::fixtures::session(&key)
        };
        let now = ended_at + super::super::HARNESS_IDLE_GRACE_MS + 1_000;
        // First server sends `session/cancel`, then hands over before the adapter settles prompt #1.
        let mut s1 = idle_sess();
        super::super::overlay_with(&mut s1, 0, now, super::super::HARNESS_IDLE_GRACE_MS);
        assert!(wait_until(Duration::from_secs(5), || cancel_seen.exists()), "first server did not send cancel");
        assert!(wait_until(Duration::from_secs(5), || state().sessions.get(&key).is_some_and(|h| h.cancelling == 0 && h.reconciling.is_some_and(|r| r.sent))));

        let handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        assert!(handed[0].sessions[0].reconciled.is_some(), "handover must serialize sent reconcile claim");
        let (stdin_fd, stdout_fd) = (handed[0].stdin_fd, handed[0].stdout_fd);
        let json_bytes = serde_json::to_vec(&handed).unwrap();
        let mut restored: Vec<Handed> = serde_json::from_slice(&json_bytes).unwrap();
        restored[0].stdin_fd = stdin_fd;
        restored[0].stdout_fd = stdout_fd;
        restored[0].sessions[0].remembered_file = Some(hosted_path.clone());
        state().sessions.remove(&key);
        drop(ag);

        assert_eq!(take_over(restored), 1);
        assert!(state().sessions[&key].reconciling.is_some_and(|r| r.sent), "take_over must restore sent reconcile claim");

        // Another scan past the grace window on the new server must NOT send a second `session/cancel`.
        let mut s2 = idle_sess();
        super::super::overlay_with(&mut s2, 0, now + 60_000, super::super::HARNESS_IDLE_GRACE_MS);
        assert_eq!(state().sessions[&key].cancelling, 0);

        // Release prompt #1's cancel response -> queued follow-up runs and finishes with `end_turn`.
        std::fs::write(&release_cancel, b"go").unwrap();
        assert!(wait_until(Duration::from_secs(5), || state().sessions.get(&key).is_some_and(|h| !h.running && h.queue.is_empty())));
        assert_eq!(state().sessions[&key].error, None);
        let heard_lines: Vec<String> = std::fs::read_to_string(&heard_path).unwrap_or_default().lines().map(String::from).collect();
        let cancels: Vec<_> = heard_lines.iter().filter(|l| l.contains(r#""method":"session/cancel""#)).collect();
        assert_eq!(cancels.len(), 1, "must send exactly one session/cancel across handover: {cancels:?}");
        let results: Vec<String> = std::fs::read_to_string(&results_path).unwrap_or_default().lines().map(String::from).collect();
        assert_eq!(results.len(), 2, "expected cancelled + end_turn results: {results:?}");
        assert!(results[0].ends_with(":cancelled"), "{results:?}");
        assert!(results[1].ends_with(":end_turn"), "{results:?}");

        state().sessions.remove(&key);
        let ag = state().agents.remove(account);
        drop(ag);
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Handover serializes `queue` as bare strings for rollback to pre-#331 builds while accepting
    /// both pre-#331 string arrays and #331 structured `{id, at, text}` arrays on upgrade.
    #[test]
    fn handover_queue_serde_supports_rollback_legacy_and_pr331_formats() {
        let q = HeldPrompt { id: "acp-q-331-7".into(), at: 1_700_000_000_000, text: "keep my id".into(), author: None };
        let sample = HandedSession {
            key: "antigravity:a:s1".into(),
            id: "s1".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: true,
            prompt_id: Some(1),
            prompt_sent_at: Some(1000),
            reconciled: None,
            since: 1000,
            last_update_at: 1000,
            note_seq: 1000,
            permissions: Vec::new(),
            queue: vec![q.clone()],
            queued_items: vec![q.clone()],
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
            text: String::new(),
            tool: None,
            error: None,
            options: serde_json::Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: None,
            cut_off: None,
            not_cut_off: None,
            cancelled: false,
        };
        let bytes = serde_json::to_vec(&sample).unwrap();

        // Rollback to pre-#331: `queue` serializes as `Vec<String>`.
        #[derive(Deserialize)]
        struct Pre331Session {
            queue: Vec<String>,
        }
        let pre331: Pre331Session = serde_json::from_slice(&bytes).expect("pre-#331 build must deserialize queue as Vec<String>");
        assert_eq!(pre331.queue, vec!["keep my id"]);

        // Upgrade from pre-#331: bare strings without `queued_items`.
        let mut legacy_val: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        legacy_val.as_object_mut().unwrap().remove("queued_items");
        let legacy: HandedSession = serde_json::from_value(legacy_val).unwrap();
        assert_eq!(legacy.queue.len(), 1);
        assert_eq!(legacy.queue[0].text, "keep my id");
        assert_ne!(legacy.queue[0].id, q.id);

        // Upgrade from #331: `queue` holds `{id, at, text}` objects and `queued_items` is absent.
        let mut pr331_val: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        pr331_val.as_object_mut().unwrap().remove("queued_items");
        pr331_val["queue"] = serde_json::to_value(vec![q.clone()]).unwrap();
        let pr331: HandedSession = serde_json::from_value(pr331_val).expect("#331 manifest with structured queue must deserialize");
        assert_eq!(pr331.queue, vec![q]);
    }

    /// Handover takeover persists legacy string queues imported during ordinary takeover into
    /// `hosted.json` so a subsequent cold restart doesn't lose them.
    #[test]
    fn handover_queue_is_rollback_compatible_and_persists_legacy_queues_to_hosted_json() {
        if crate::os::is_windows() {
            return;
        }
        let dir = crate::store::test_dir("acp-handover-legacy-queue");
        let hosted_path = dir.join("hosted.json");
        let account = "test-handover-legacy-queue";
        let key = super::super::key_of(Harness::Antigravity, account, "s-q");
        super::super::remember_in(&hosted_path, super::super::Remembered::new(Harness::Antigravity, account.into(), "s-q".into(), "/w".into())).unwrap();

        let script = r#"
read -r line
while IFS= read -r line; do
  case "$line" in *'"method":"test/exit"'*) exit 0 ;; esac
done
"#;
        let ag = fake_adapter(account, script);
        let pid = ag.client.pid();
        let (req_id, _rx) = ag.client.start_request_if("session/prompt", serde_json::json!({ "sessionId": "s-q", "prompt": [] }), None, || true).unwrap().unwrap();
        let mut h = Hosted {
            account: account.into(),
            id: "s-q".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: true,
            turn: Some(Claim::already_sent()),
            prompt_id: Some(req_id),
            since: 1000,
            remembered: true,
            remembered_file: Some(hosted_path.clone()),
            ..Default::default()
        };
        let q = queue::enqueue(&mut h, "keep after takeover".into(), Some(queue::QueueAuthor::User));
        state().sessions.insert(key.clone(), h);

        let handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        let (stdin_fd, stdout_fd) = (handed[0].stdin_fd, handed[0].stdout_fd);
        let bytes = serde_json::to_vec(&handed).unwrap();

        // Direction 1: rollback to an older build whose `HandedSession.queue` is `Vec<String>`.
        #[derive(Deserialize)]
        struct OldHanded {
            sessions: Vec<OldSession>,
        }
        #[derive(Deserialize)]
        struct OldSession {
            queue: Vec<String>,
        }
        let old: Vec<OldHanded> = serde_json::from_slice(&bytes).expect("older build must deserialize queue as Vec<String>");
        assert_eq!(old[0].sessions[0].queue, vec!["keep after takeover"]);

        // Direction 2: upgrade from an older build (strip `queued_items`, leaving only `queue: Vec<String>`).
        let mut raw: Vec<serde_json::Value> = serde_json::from_slice(&bytes).unwrap();
        raw[0]["sessions"][0].as_object_mut().unwrap().remove("queued_items");
        let mut legacy: Vec<Handed> = serde_json::from_value(serde_json::Value::Array(raw)).unwrap();
        legacy[0].stdin_fd = stdin_fd;
        legacy[0].stdout_fd = stdout_fd;
        legacy[0].sessions[0].remembered_file = Some(hosted_path.clone());
        state().sessions.remove(&key);
        drop(ag);

        assert_eq!(take_over(legacy), 1);
        // Takeover must immediately persist the imported legacy queue to hosted.json.
        let disk: Vec<super::super::Remembered> = crate::store::read_or_default(&hosted_path);
        assert_eq!(disk[0].queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["keep after takeover"]);
        assert_ne!(disk[0].queue[0].id, q.id, "legacy string queue gets fresh id on upgrade");

        // Simulating a cold restart from hosted.json with an active turn preserves the imported queue.
        let mut r = disk[0].clone();
        r.turn = Some(1000);
        let reloaded = r.into_hosted(2000);
        assert_eq!(reloaded.queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["keep after takeover"]);

        state().sessions.remove(&key);
        if let Some(ag) = state().agents.remove(account) {
            let _ = ag.client.notify("test/exit", serde_json::json!({}));
            drop(ag);
        }
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
