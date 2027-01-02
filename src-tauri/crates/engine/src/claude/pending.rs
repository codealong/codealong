//! Pending approvals, held inter-session messages, and background-job questions for Claude
//! Code sessions, plus key-press delivery into running sessions.

use super::*;
use std::path::Path;
use super::{asks, clears_context_first, dialog, exiting, held, live, pkill, questions, ClaudeCode};
use super::conversation::questions_of;
use super::registry::INPUT_NEEDED;
use super::transcript::{tool_request, PLAN};
use serde_json::Value;

/// Presses `keys` in a background job's terminal, by its registry entry, through its account's
/// service in one attach, a moment apart (`daemon_type`).
pub(super) fn press_in_job_of(home: &Path, registry: &RegistryEntry, keys: &[crate::launch::Key]) -> anyhow::Result<()> {
    let job = registry.job_id.as_deref().ok_or_else(|| anyhow::anyhow!("Claude Code didn't record which job it is."))?;
    let socket = daemon_socket(home).ok_or_else(|| anyhow::anyhow!("Its account's background service isn't running."))?;
    daemon_type(&socket, &home.join("daemon/control.key"), job, &keys.iter().map(|k| k.typed().as_bytes()).collect::<Vec<_>>())
}

/// Presses `key` in a running session, by its registry entry: a background job has no terminal
/// of its own, so the key is typed into the one its account's background service keeps for it, as
/// `claude attach` would; any other's goes to the tab it runs in. `instead` says what to do where
/// that tab is in a terminal Codealong can't press keys in.
pub(super) fn press_in(home: &Path, s: &Session, registry: &RegistryEntry, key: crate::launch::Key, instead: &str) -> anyhow::Result<()> {
    if registry.kind.as_deref() == Some("bg") {
        return press_in_job_of(home, registry, &[key]);
    }
    let Some(host) = crate::launch::terminal_host(registry.pid, Path::new(&s.cwd))? else {
        anyhow::bail!("It isn't in a terminal Codealong can press keys in ({}). {instead}", crate::launch::presses_keys_in());
    };
    crate::launch::press_key(&host, key)
}

/// The tool call a session's permission prompt is about, with its process: only while Claude
/// Code's own record of the session says it's waiting on a permission prompt, and the call is
/// the last one in its transcript with no result yet.
pub(super) fn waiting_call(a: &ClaudeCode, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> Option<(Item, RegistryEntry)> {
    waiting_on(a, ctx, s, PERMISSION_PROMPT)
}

/// The call a live session's prompt is up for, when its registry says it waits `for` that
/// (a "permission prompt", or "input needed" for questions), and its registry entry, which says
/// where it runs.
///
/// The call is the last in the session's transcript with no result yet; with none there, it's a
/// background helper's (a subagent run in the background, whose prompt shows in its session once
/// the plugin's hook has let it go), when one helper's is plainly the one (`helper_waiting`).
pub(super) fn waiting_on(a: &ClaudeCode, ctx: &crate::harness::Ctx, s: &crate::model::Session, what: &str) -> Option<(Item, RegistryEntry)> {
    let home = ctx.account.home_path();
    let reg = registry_of(&home, s.pid?).filter(|r| r.session_id == s.id && r.waits_on(what))?;
    let page = crate::transcript::file_page(&record(a, ctx, s).ok()?, conversation_items, None, 40).ok()?;
    if let Some(call) = crate::transcript::open_tools(&page.items).last() {
        return Some(((*call).clone(), reg));
    }
    let call = helper_waiting(&helper_logs(&home, &s.id), reg.status_updated_at?)?;
    Some((call, reg))
}

/// A session's helpers' logs (`<session>/subagents/agent-*.jsonl`), in whichever of its
/// account's projects Claude Code wrote them: a helper's goes under the folder the session was
/// working in as it started the helper, which needn't be where its own transcript is (a session
/// that went on into a worktree).
pub(super) fn helper_logs(home: &Path, session_id: &str) -> Vec<PathBuf> {
    let Ok(projects) = std::fs::read_dir(home.join("projects")) else { return Vec::new() };
    projects
        .flatten()
        .filter_map(|p| std::fs::read_dir(p.path().join(session_id).join("subagents")).ok())
        .flat_map(|logs| logs.flatten().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("jsonl"))
        .collect()
}

/// How long before its session said it waits a helper's call can have been made and still be
/// the one the prompt is for: the prompt waits a few seconds for the plugin's hook first. A call
/// made longer before is a command still running.
pub(super) const HELPER_PROMPT_MS: i64 = 60_000;

/// The call a helper's permission prompt is up for, its line saying whose: only when it's
/// plainly the one, since a key pressed for it answers whatever prompt is up. That's when one
/// helper's log, and only one, ends with a call that has no result, made within
/// `HELPER_PROMPT_MS` before the session said it waits (`waiting_since`); another helper's call
/// open then could as well be a command it's running.
pub(super) fn helper_waiting(logs: &[PathBuf], waiting_since: i64) -> Option<Item> {
    let mut open = Vec::new();
    for log in logs {
        // A log not written to since well before can't hold the call.
        let fresh = std::fs::metadata(log).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).is_some_and(|t| t.as_millis() as i64 >= waiting_since - HELPER_PROMPT_MS);
        if !fresh {
            continue;
        }
        let Ok(page) = crate::transcript::file_page(log, helper_items, None, 20) else { continue };
        let Some(last) = page.items.last().filter(|i| i.kind == "tool") else { continue };
        if !crate::transcript::open_tools(&page.items).iter().any(|c| c.id == last.id) {
            continue;
        }
        if last.at < waiting_since - HELPER_PROMPT_MS || last.at > waiting_since {
            continue;
        }
        let whose = helper_name(log).map(|n| format!(" · its helper “{n}”")).unwrap_or_else(|| " · one of its helpers".into());
        open.push(Item { text: format!("{}{whose}", last.text), ..last.clone() });
    }
    (open.len() == 1).then(|| open.remove(0))
}

/// A helper's log line as conversation items. Every line of a helper's own log says it's a
/// sidechain, which a session's transcript reading leaves out (`conversation_items`).
pub(super) fn helper_items(v: &Value, at: i64) -> Vec<Item> {
    if v.get("isSidechain").and_then(Value::as_bool) != Some(true) {
        return conversation_items(v, at);
    }
    let mut main = v.clone();
    if let Some(line) = main.as_object_mut() {
        line.remove("isSidechain");
    }
    conversation_items(&main, at)
}

/// What a helper was started to do, from the `.meta.json` beside its log.
pub(super) fn helper_name(log: &Path) -> Option<String> {
    let meta = log.with_extension("meta.json");
    let v: Value = serde_json::from_slice(&std::fs::read(meta).ok()?).ok()?;
    v.get("description").and_then(Value::as_str).filter(|d| !d.is_empty()).map(String::from)
}

/// How the id of a held message's request starts: the held line's uuid follows.
pub(super) const HELD_ID: &str = "held:";

/// How the id of an approval the Claude app asks for itself starts: the app's id for it follows.
pub(super) const APP_ASK_ID: &str = "app:";

/// Why Codealong can't answer an approval the Claude app asks for itself.
pub(super) const APP_ASKS: &str = "The Claude app asks this itself, not Claude Code, so only the app can answer it.";

/// An approval the Claude app asks for itself for one of its sessions (applog.rs), which only the
/// app can answer: the session waits on it while its registry says busy.
pub(super) fn app_pending(ctx: &crate::harness::Ctx, s: &crate::model::Session) -> Option<crate::harness::Pending> {
    let reg = registry_of(&ctx.account.home_path(), s.pid?).filter(|r| r.session_id == s.id)?;
    let ask = applog::up_for(&reg)?;
    Some(crate::harness::Pending {
        id: format!("{APP_ASK_ID}{}", ask.id),
        label: ask.label(),
        input: None,
        cannot: Some(APP_ASKS.into()),
        always: false,
        no_once: false,
        plan: false,
        message: false,
        from_key: None,
        always_rule: None,
        questions: Vec::new(),
        terminal: None,
        schedule: None,
        exiting: false,
        dialog: false,
        move_to: None,
        wake: None,
        read: None,
        leaves: None,
        link: None,
        instance: None,
        no_message_answer: false,
        held: Vec::new(),
    })
}

/// A held cross-session message waiting for the user: either parsed from the transcript (`Held`),
/// or read directly off the terminal screen (`ScreenHeld`) when the transcript missed it or when
/// multiple messages are queued and the terminal shows which one comes first.
pub(super) enum WaitingHold {
    Transcript(Held),
    Screen { id: String, screen: held::ScreenHeld, count: u32 },
}

impl WaitingHold {
    fn id(&self) -> &str {
        match self {
            Self::Transcript(h) => &h.id,
            Self::Screen { id, .. } => id,
        }
    }

    fn from(&self) -> &str {
        match self {
            Self::Transcript(h) => &h.from,
            Self::Screen { screen, .. } => &screen.from,
        }
    }

    /// Whether pressing Deliver/Deny keys targets an unambiguous message: true when only one
    /// message is held, or when the terminal screen showed which message is up first.
    fn single_target(&self) -> bool {
        match self {
            Self::Transcript(h) => h.count <= 1,
            Self::Screen { .. } => true,
        }
    }
}

/// Stable id for a held message read off the terminal screen: ties the registry's wait timestamp
/// to the sender and preview shown on screen so an answer never hits a different message.
fn screen_hold_id(reg: &RegistryEntry, sh: &held::ScreenHeld) -> String {
    use sha2::{Digest, Sha256};
    let hash: String = Sha256::digest(format!("{}\n{}", sh.from, sh.preview).as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("screen:{}:{hash}", reg.status_updated_at.unwrap_or(0))
}

/// Reads an active "Held message from another session" dialog off the terminal screen for non-bg
/// sessions whose terminal supports screen reads (Rex, tmux, Codealong terminals).
fn screen_hold(reg: &RegistryEntry, s: &crate::model::Session) -> Option<held::ScreenHeld> {
    if reg.kind.as_deref() == Some("bg") {
        return None;
    }
    let screen = crate::launch::screen_of(reg.pid, Path::new(&s.cwd)).ok().flatten()?;
    held::from_screen(&screen)
}

/// The message a live session holds for you, while Claude Code's own record of it says it waits
/// on a prompt, with that record. A call made since, in a session that asks about calls, may be
/// what the prompt is for, so then the transcript entry is ignored. Falls back to reading the
/// terminal screen when the transcript has no held entry or when multiple messages are queued so
/// Codealong knows which message is up first.
pub(super) fn waiting_hold(a: &ClaudeCode, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> Option<(WaitingHold, RegistryEntry)> {
    let reg = registry_of(&ctx.account.home_path(), s.pid?).filter(|r| r.session_id == s.id && r.waits_on(PERMISSION_PROMPT))?;
    let transcript_held = record(a, ctx, s).ok().and_then(|path| {
        let held = held_in(&path)?;
        let page = crate::transcript::file_page(&path, conversation_items, None, 40).ok()?;
        let call_since = crate::transcript::open_tools(&page.items).last().is_some_and(|c| c.at > held.at);
        if call_since && permission_mode(Some(&reg), std::slice::from_ref(&path)).as_deref() != Some("bypassPermissions") {
            return None;
        }
        Some(held)
    });
    if transcript_held.as_ref().is_none_or(|h| h.count > 1) {
        if let Some(sh) = screen_hold(&reg, s) {
            let id = screen_hold_id(&reg, &sh);
            let count = transcript_held.map_or(1, |h| h.count);
            return Some((WaitingHold::Screen { id, screen: sh, count }, reg));
        }
    }
    transcript_held.map(|h| (WaitingHold::Transcript(h), reg))
}

/// A held message Codealong sent, as the session's conversation will show it once it's delivered
/// (transcript.rs `shown_in`): without what its byline says to the agent, and with the key of the
/// session it's from, which the panel names as a link (send.rs).
pub(super) fn held_as_shown(sent: String) -> (String, Option<String>) {
    let from_key = crate::send::sender_key_of(&sent).map(String::from);
    (crate::send::from_an_agent(&sent).map_or_else(|| sent.clone(), String::from), from_key)
}

/// A held message as the panel shows it: all of it when Codealong sent it, else the preview from
/// the transcript or terminal screen.
pub(super) fn held_pending(ctx: &crate::harness::Ctx, s: &crate::model::Session, hold: &WaitingHold, reg: &RegistryEntry) -> crate::harness::Pending {
    let locked = held::inbound_locked_by(&ctx.account.home_path(), Path::new(&s.cwd)).is_some();
    held_pending_with(ctx, s, hold, cannot_press(ctx, reg), locked)
}

fn held_pending_with(ctx: &crate::harness::Ctx, s: &crate::model::Session, hold: &WaitingHold, press_err: Option<String>, inbound_locked: bool) -> crate::harness::Pending {
    let (label, input, from_key, cannot) = match hold {
        WaitingHold::Transcript(held) => {
            let kept = || match &held.more {
                Some(more) => format!("{}…\n\n({more} in all; its first line is all that's on record here.)", held.preview),
                None => held.preview.clone(),
            };
            let (input, from_key) = match held::sent_text(&s.key, held).map(held_as_shown) {
                Some((text, from_key)) => (Some(text), from_key),
                None => ((!held.preview.is_empty()).then(kept), None),
            };
            let cannot = if held.count > 1 { Some(format!("It holds {} messages, and only where it runs shows which comes first.", held.count)) } else { press_err };
            // Several: the line names the latest, and the terminal shows the oldest first.
            let label = if held.count > 1 { format!("{} messages, the latest from {}", held.count, held.from) } else { format!("From {}", held.from) };
            (label, input, from_key, cannot)
        }
        WaitingHold::Screen { screen, count, .. } => {
            let (input, from_key) = match held::sent_text_by_preview(&s.key, &screen.preview_lines).map(held_as_shown) {
                Some((text, from_key)) => (Some(text), from_key),
                None => ((!screen.preview.is_empty()).then(|| screen.preview.clone()), None),
            };
            let label = if *count > 1 { format!("From {} ({count} held)", screen.from) } else { format!("From {}", screen.from) };
            (label, input, from_key, press_err)
        }
    };
    let always = cannot.is_none() && !inbound_locked;
    let always_rule = always.then(|| format!("Always deliver messages from other sessions on {} (sets crossSessionInbound to \"accept\" in its settings.json).", ctx.account.name));
    crate::harness::Pending {
        id: format!("{HELD_ID}{}", hold.id()),
        label,
        input,
        cannot,
        always,
        no_once: false,
        plan: false,
        message: true,
        from_key,
        always_rule,
        questions: Vec::new(),
        terminal: None,
        schedule: None,
        exiting: false,
        dialog: false,
        move_to: None,
        wake: None,
        read: None,
        leaves: None,
        link: None,
        instance: None,
        no_message_answer: false,
        held: Vec::new(),
    }
}

/// Why Codealong can't press keys where a session runs, when it can't: its terminal, or a
/// background job through its account's service.
pub(super) fn cannot_press(ctx: &crate::harness::Ctx, reg: &RegistryEntry) -> Option<String> {
    if reg.kind.as_deref() == Some("bg") {
        return daemon_socket(&ctx.account.home_path()).is_none().then(|| "Its account's background service isn't running.".to_string());
    }
    match crate::launch::terminal_kind(reg.pid) {
        Some(k) if k.presses_keys() => None,
        Some(k) => Some(format!("{} can't press a single key for Codealong. Open it to answer.", k.name())),
        None => Some(format!("It isn't in a terminal Codealong can press keys in ({}).", crate::launch::presses_keys_in())),
    }
}

/// Sends `keys` to a session's held-message dialog (background daemon or terminal tab).
fn press_held_keys(home: &Path, s: &crate::model::Session, reg: &RegistryEntry, keys: &[crate::launch::Key]) -> anyhow::Result<()> {
    if reg.kind.as_deref() == Some("bg") {
        let job = reg.job_id.as_deref().ok_or_else(|| anyhow::anyhow!("Claude Code didn't record which job it is."))?;
        let socket = daemon_socket(home).ok_or_else(|| anyhow::anyhow!("Its account's background service isn't running."))?;
        let writes: Vec<&[u8]> = keys.iter().map(|k| k.typed().as_bytes()).collect();
        return daemon_type(&socket, &home.join("daemon/control.key"), job, &writes);
    }
    let Some(host) = crate::launch::terminal_host(reg.pid, Path::new(&s.cwd))? else {
        anyhow::bail!("It isn't in a terminal Codealong can press keys in ({}). Open it to answer.", crate::launch::presses_keys_in());
    };
    for key in keys {
        crate::launch::press_key(&host, *key)?;
    }
    Ok(())
}

/// Whether `Answer::Always` should press Deliver keys after writing `settings.json`: only when
/// the exact original held message is STILL the active hold (never when Claude Code's settings
/// watcher already released it, nor when a different prompt took its place).
fn should_fallback_deliver(original_id: &str, after: Option<&WaitingHold>) -> bool {
    after.is_some_and(|h| h.id() == original_id && h.single_target())
}

/// Waits past Claude Code's chokidar settings-watcher delay (`awaitWriteFinish: 1000ms` + 500ms
/// poll, see `claude/switch.rs`) for the original hold `id` to release automatically after writing
/// `crossSessionInbound: "accept"`. Returns the latest `waiting_hold` once released or timed out.
fn wait_for_always_release(a: &ClaudeCode, ctx: &crate::harness::Ctx, s: &crate::model::Session, original_id: &str) -> Option<(WaitingHold, RegistryEntry)> {
    for _ in 0..25 {
        let cur = waiting_hold(a, ctx, s);
        if !should_fallback_deliver(original_id, cur.as_ref().map(|(h, _)| h)) {
            return cur;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    waiting_hold(a, ctx, s)
}

/// Waits briefly after answering a screen-backed held message until the terminal dialog moves past
/// `original_id` (either closing or advancing to the next queued held message), so an immediate
/// pending refresh in the UI sees the updated state.
fn wait_for_screen_advance(reg: &RegistryEntry, s: &crate::model::Session, original_id: &str) {
    for _ in 0..15 {
        let still_same = screen_hold(reg, s).is_some_and(|sh| screen_hold_id(reg, &sh) == original_id);
        if !still_same {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Delivers, always-delivers, or denies the message a session holds: End then Return picks
/// Deliver wherever the focus is (its choices wrap), Escape denies, and Always sets
/// `crossSessionInbound` to `"accept"` in the account's `settings.json` (falling back to pressing
/// Deliver only if the exact original hold is still up after Claude Code's settings-watcher window).
pub(super) fn answer_held(a: &ClaudeCode, ctx: &crate::harness::Ctx, s: &crate::model::Session, id: &str, answer: crate::harness::Answer) -> anyhow::Result<String> {
    use crate::launch::Key;
    let Some((hold, reg)) = waiting_hold(a, ctx, s) else {
        anyhow::bail!("It isn't holding a message for you any more.");
    };
    if hold.id() != id {
        anyhow::bail!("It holds another message now, from {}. Look again before answering.", hold.from());
    }
    // A call the plugin's hook handed over has its prompt up in front of this one.
    if asks::of_session(&s.id).is_some() {
        anyhow::bail!("It's asking you about something else first. Answer that, then this.");
    }
    let home = ctx.account.home_path();
    if answer == crate::harness::Answer::Always {
        if let Some(who) = held::inbound_locked_by(&home, Path::new(&s.cwd)) {
            anyhow::bail!("Can't turn on Always deliver here: {who} holds cross-session messages.");
        }
        let changed = held::accept_inbound(&home)?;
        let after = if changed { wait_for_always_release(a, ctx, s, id) } else { Some((hold, reg)) };
        if let Some((still, still_reg)) = after {
            if should_fallback_deliver(id, Some(&still)) {
                press_held_keys(&home, s, &still_reg, &[Key::End, Key::Return])?;
            }
        }
        return Ok(format!("Always deliver is on for {} (crossSessionInbound: \"accept\").", ctx.account.name));
    }
    if !hold.single_target() {
        let count = match &hold {
            WaitingHold::Transcript(h) => h.count,
            WaitingHold::Screen { count, .. } => *count,
        };
        anyhow::bail!("It holds {count} messages, and only where it runs shows which comes first. Answer them there.");
    }
    let is_screen = matches!(&hold, WaitingHold::Screen { .. });
    let keys: &[Key] = match answer {
        crate::harness::Answer::Allow => &[Key::End, Key::Return],
        crate::harness::Answer::Deny => &[Key::Escape],
        crate::harness::Answer::Always => unreachable!(),
    };
    press_held_keys(&home, s, &reg, keys)?;
    if is_screen {
        wait_for_screen_advance(&reg, s, id);
    }
    Ok(match answer {
        crate::harness::Answer::Deny => format!("Denied the message from {}; Claude Code tells its sender it was declined.", hold.from()),
        _ => format!("Delivered the message from {}.", hold.from()),
    })
}

/// How the id of a background job's questions starts (`job_pending`): a hash of when it began
/// waiting and of what its record says it waits on follows, so an answer meant for questions it
/// asked before never goes to new ones, however alike.
pub(super) const JOB_ASKS_ID: &str = "job-asks:";

/// The questions a live background job waits on you to answer, with the id an answer names them
/// by and its registry entry.
pub(super) struct JobAsks {
    id: String,
    questions: Vec<crate::harness::Question>,
    /// The transcript's call for them, once it's written.
    call: Option<Item>,
    reg: RegistryEntry,
}

/// What a live background job waits on you to answer, from its record
/// (`registry::job_questions`): the transcript's call's questions when it has the same ones, since
/// the call says each one's header and whether it takes several. Without it a question that takes
/// several is offered as one that takes one, the record not saying.
pub(super) fn job_asks(ctx: &crate::harness::Ctx, s: &crate::model::Session, written: Option<&Item>) -> Option<JobAsks> {
    use sha2::{Digest, Sha256};
    let home = ctx.account.home_path();
    let reg = session_entry(&home, s).filter(|r| r.kind.as_deref() == Some("bg") && r.waits_on(INPUT_NEEDED))?;
    let block = registry::job_questions(&home, reg.job_id.as_deref()?)?;
    let asked = questions_of(&block);
    let call = written.filter(|call| call.questions.iter().map(|q| &q.question).eq(asked.iter().map(|q| &q.question))).cloned();
    let questions = call.as_ref().map_or(asked, |c| c.questions.clone());
    let hash: String = Sha256::digest(format!("{}\n{block}", reg.status_updated_at.unwrap_or(0)).as_bytes()).iter().take(6).map(|b| format!("{b:02x}")).collect();
    (!questions.is_empty()).then(|| JobAsks { id: format!("{JOB_ASKS_ID}{hash}"), questions, call, reg })
}

/// Why a background job's questions can't be answered from Codealong, or None when they can.
/// Claude Code's service takes a reply to a job waiting on questions as the first one's answer, so
/// one question goes that way whether its transcript has the call or not. Several go as the
/// dialog's keys typed into the job's terminal (`answer_job_questions`), as a terminal session's
/// are pressed in its tab (questions.rs), which needs the call: it says whether a question takes
/// several, and which of Claude Code's dialogs shows them (`undialed`).
pub(super) fn job_unkeyed(a: &ClaudeCode, ctx: &crate::harness::Ctx, s: &crate::model::Session, asks: &JobAsks) -> Option<String> {
    if asks.questions.len() < 2 {
        return None;
    }
    let Some(call) = &asks.call else {
        return Some(format!("{QUESTIONS_NOT_HANDED} Its background service takes only the first of {} answers, and Codealong presses the dialog's keys for them only once the job has written the call.", asks.questions.len()));
    };
    undialed(a, ctx, s, call)
}

/// A background job's questions as the panel shows them, answered through its account's service
/// (`job_unkeyed`).
pub(super) fn job_pending(a: &ClaudeCode, ctx: &crate::harness::Ctx, s: &crate::model::Session, written: Option<&Item>) -> Option<crate::harness::Pending> {
    let asks = job_asks(ctx, s, written)?;
    let cannot = job_unkeyed(a, ctx, s, &asks).or_else(|| daemon_socket(&ctx.account.home_path()).is_none().then(|| "Its account's background service isn't running.".to_string()));
    let JobAsks { id, questions, .. } = asks;
    Some(crate::harness::Pending {
        id,
        label: crate::board::asks_you(&questions[0].question),
        input: None,
        cannot,
        always: false,
        no_once: false,
        plan: false,
        message: false,
        from_key: None,
        always_rule: None,
        questions,
        terminal: None,
        schedule: None,
        exiting: false,
        dialog: false,
        move_to: None,
        wake: None,
        read: None,
        leaves: None,
        link: None,
        instance: None,
        no_message_answer: false,
        held: Vec::new(),
    })
}

/// A background job's questions and the way to it, while it still waits on the ones `id` names:
/// a reply to a job that has gone on is a prompt, not an answer.
pub(super) fn job_asked(a: &ClaudeCode, ctx: &crate::harness::Ctx, s: &crate::model::Session, id: &str) -> anyhow::Result<(JobAsks, daemon::Background)> {
    let written = waiting_on(a, ctx, s, INPUT_NEEDED).map(|(c, _)| c);
    let gone = || anyhow::anyhow!("It isn't waiting on that any more.");
    let asks = job_asks(ctx, s, written.as_ref()).filter(|a| a.id == id).ok_or_else(gone)?;
    let home = ctx.account.home_path();
    let socket = daemon_socket(&home).ok_or_else(|| anyhow::anyhow!("Its account's background service isn't running."))?;
    let job = asks.reg.job_id.clone().ok_or_else(gone)?;
    Ok((asks, daemon::Background { socket, key_file: home.join("daemon/control.key"), job }))
}

/// Answers a background job's questions through its account's service. One goes as Claude Code's
/// own list of agents answers it: a `reply` to a job waiting on questions answers the first,
/// matched to a choice's label whatever its case, else taken as your own words, so several picks
/// go as "A, B" (2.1.303's code; Haiku jobs answered "Apple" and "red, Blue" so, 2026-10-19).
/// Several go as the dialog's keys typed into the job's terminal, as `claude attach` would.
pub(super) fn answer_job_questions(a: &ClaudeCode, ctx: &crate::harness::Ctx, s: &crate::model::Session, id: &str, answers: &Value) -> anyhow::Result<String> {
    let (asks, job) = job_asked(a, ctx, s, id)?;
    if let Some(why) = job_unkeyed(a, ctx, s, &asks) {
        anyhow::bail!("{why}");
    }
    let questions = asks.questions;
    if questions.len() > 1 {
        let answers = asks::picked(&questions, answers)?;
        let keys = questions::keys(&questions, &answers)?;
        daemon::daemon_press(&job.socket, &job.key_file, &job.job, &keys)?;
        return Ok(format!("Answered: {}.", said_of(&answers)));
    }
    let question = &questions[0].question;
    let text = match asks::picked(&questions, answers)?.remove(question) {
        Some(Value::Array(picks)) => picks.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
        Some(Value::String(t)) => t,
        _ => anyhow::bail!("Pick an answer first."),
    };
    // A reply led by these is a command, or runs in its shell, whatever the job waits on.
    if let Some(lead) = text.chars().next().filter(|c| matches!(c, '/' | '!')) {
        anyhow::bail!("Claude Code takes words that start with {lead} as a command, not an answer: reword it, or answer it where it runs.");
    }
    daemon::daemon_say(&job.socket, &job.key_file, &job.job, &text)?;
    Ok(format!("Answered: {} → {text}.", one_line(question, 80)))
}

/// Declines a background job's questions with Escape in its terminal, as its prompt's own does:
/// the call is refused and the turn stops (a Haiku job, 2026-10-19).
pub(super) fn decline_job_questions(a: &ClaudeCode, ctx: &crate::harness::Ctx, s: &crate::model::Session, id: &str, answer: crate::harness::Answer) -> anyhow::Result<String> {
    if answer != crate::harness::Answer::Deny {
        anyhow::bail!("It asks you questions: pick your answers.");
    }
    let (_, job) = job_asked(a, ctx, s, id)?;
    daemon_press_escape(&job.socket, &job.key_file, &job.job)?;
    Ok("Declined its questions; it stops and waits for you.".into())
}

/// Why questions the plugin's hook didn't hand over aren't answered from Codealong, ahead of what
/// keeps Codealong from pressing their keys where the session runs.
pub(super) const QUESTIONS_NOT_HANDED: &str = "Codealong didn't get these as they were asked, so they're answered where the session runs.";

/// The questions a session in a terminal waits on you to answer that the plugin's hook didn't
/// hand over, with its registry entry, while they're still the ones `id` names: answered with
/// keys pressed there (questions.rs). A background job's go through its account's service
/// (`job_unkeyed`).
pub(super) fn keyed_questions(a: &ClaudeCode, ctx: &crate::harness::Ctx, s: &crate::model::Session, id: &str) -> anyhow::Result<(Item, RegistryEntry)> {
    let Some((call, reg)) = waiting_on(a, ctx, s, INPUT_NEEDED).filter(|(c, _)| !c.questions.is_empty()) else {
        anyhow::bail!("It isn't waiting on that any more.");
    };
    if call.id.as_deref() != Some(id) {
        anyhow::bail!("It's asking you something else now. Look again before answering.");
    }
    if let Some(why) = unkeyed(a, ctx, s, &call, &reg) {
        anyhow::bail!("{why}");
    }
    Ok((call, reg))
}

/// Why questions the hook didn't hand over can't be answered with keys where the session runs,
/// or None when they can: a background job's go through its account's service (`job_unkeyed`),
/// the call's dialog may not be the one whose keys Codealong presses (`undialed`), and some
/// terminals can't press a single key (`cannot_press`).
pub(super) fn unkeyed(a: &ClaudeCode, ctx: &crate::harness::Ctx, s: &crate::model::Session, call: &Item, reg: &RegistryEntry) -> Option<String> {
    if reg.kind.as_deref() == Some("bg") {
        return Some(QUESTIONS_NOT_HANDED.to_string());
    }
    undialed(a, ctx, s, call).or_else(|| cannot_press(ctx, reg).map(|why| format!("{QUESTIONS_NOT_HANDED} {why}")))
}

/// Why a call's questions aren't answered with the keys `questions::keys` presses, or None when
/// they are: choices with previews are shown in a dialog whose keys Codealong doesn't press
/// (`questions::previewed`), so a call whose own input can't be read to tell (a helper's, in its
/// own log, or a line longer than the tail read) isn't pressed either.
pub(super) fn undialed(a: &ClaudeCode, ctx: &crate::harness::Ctx, s: &crate::model::Session, call: &Item) -> Option<String> {
    match record(a, ctx, s).ok().zip(call.id.as_deref()).and_then(|(path, id)| call_input(&path, id)) {
        None => Some(format!("{QUESTIONS_NOT_HANDED} Codealong couldn't read the call itself to tell which of Claude Code's dialogs shows them.")),
        Some(input) if questions::previewed(&input) => Some(format!("{QUESTIONS_NOT_HANDED} Their choices have previews, shown in a dialog Codealong doesn't press keys in.")),
        Some(_) => None,
    }
}

/// How much of a transcript's end `call_input` reads: the call a dialog is up for is the last
/// thing its session wrote.
pub(super) const CALL_TAIL: u64 = 512 * 1024;

/// The input of the call `id`, the latest written with it in the end of the session's
/// transcript, as Claude Code wrote it; None when its line isn't whole there.
pub(super) fn call_input(record: &Path, id: &str) -> Option<Value> {
    let tail = crate::util::read_last(record, CALL_TAIL).ok()?;
    tail.bytes.split(|&b| b == b'\n').rev().filter(|line| std::str::from_utf8(line).is_ok_and(|l| l.contains(id))).find_map(|line| {
        let v: Value = serde_json::from_slice(line).ok()?;
        let parts = v.pointer("/message/content")?.as_array()?;
        parts.iter().find(|p| p.get("type").and_then(Value::as_str) == Some("tool_use") && p.get("id").and_then(Value::as_str) == Some(id)).and_then(|p| p.get("input").cloned())
    })
}

/// Answers as a sentence says them: each question, shortened, and what was picked for it.
pub(super) fn said_of(answers: &serde_json::Map<String, Value>) -> String {
    let picked = |a: &Value| a.as_str().map(String::from).unwrap_or_else(|| a.as_array().map(|l| l.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default());
    answers.iter().map(|(q, a)| format!("{} → {}", one_line(q, 80), picked(a))).collect::<Vec<_>>().join("; ")
}

impl crate::harness::Approvals for ClaudeCode {
    fn approval_phrase(&self) -> &'static str {
        "is waiting for approval"
    }

    fn pending(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> Option<crate::harness::Pending> {
        // A request the plugin's hook handed the app is answered through the hook, wherever the
        // session runs (asks.rs).
        if let Some(a) = asks::of_session(&s.id) {
            return Some(asks::asked_pending(&a));
        }
        // Questions the hook didn't hand over (the plugin isn't in the account, the app started
        // after they were asked, or the hook went before it was answered) still show here: a
        // background job's are answered through its account's service, whether its transcript
        // has the call yet or not, and a terminal's with keys pressed there (questions.rs).
        let written = waiting_on(self, ctx, s, INPUT_NEEDED).filter(|(c, _)| !c.questions.is_empty());
        if let Some(p) = job_pending(self, ctx, s, written.as_ref().map(|(c, _)| c)) {
            return Some(p);
        }
        if let Some((call, reg)) = written {
            let cannot = unkeyed(self, ctx, s, &call, &reg);
            return Some(crate::harness::Pending {
                id: call.id.clone().unwrap_or_default(),
                label: crate::board::asks_you(&call.questions[0].question),
                input: None,
                cannot,
                always: false,
                no_once: false,
                plan: false,
                message: false,
                from_key: None,
                always_rule: None,
                questions: call.questions,
                terminal: None,
                schedule: None,
                exiting: false,
                dialog: false,
                move_to: None,
                wake: None,
                read: None,
                leaves: None,
                link: None,
                instance: None,
                no_message_answer: false,
                held: Vec::new(),
            });
        }
        // Another session's message it holds for you: its dialog comes before any call made
        // before it, and a turn goes on underneath it.
        if let Some((held, reg)) = waiting_hold(self, ctx, s) {
            return Some(held_pending(ctx, s, &held, &reg));
        }
        if let Some(p) = app_pending(ctx, s) {
            return Some(p);
        }
        // A dialog of Claude Code's own: what `/exit` asks before it exits, whether to keep the
        // worktree the session made, or any other its terminal shows.
        if let Some(p) = dialog::pending(ctx, s) {
            return Some(p);
        }
        let (call, reg) = waiting_call(self, ctx, s)?;
        // A background job's prompt is answered through its account's background service, as a
        // held message is; a terminal's, by a key pressed there.
        let cannot = cannot_press(ctx, &reg);
        // Not every prompt has "Yes, and always allow" as its second choice, and a 2 pressed at
        // one without it is something else, so Always isn't offered in a terminal.
        let plan = call.text == PLAN;
        Some(crate::harness::Pending { id: call.id.clone().unwrap_or_default(), label: call.text, input: call.input, cannot, plan, ..Default::default() })
    }

    /// A held message denied is dropped while the turn goes on (held.rs), an exit's question
    /// declined calls the exit off (exiting.rs), and another dialog declined is closed with
    /// Escape (dialog.rs): none stops a turn.
    fn deny_stops(&self, id: &str) -> bool {
        !id.starts_with(HELD_ID) && !id.starts_with(exiting::EXIT_ID) && !id.starts_with(dialog::DIALOG_ID)
    }

    fn answer(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, id: &str, answer: crate::harness::Answer) -> anyhow::Result<String> {
        if let Some(held) = id.strip_prefix(HELD_ID) {
            return answer_held(self, ctx, s, held, answer);
        }
        if id.starts_with(JOB_ASKS_ID) {
            return decline_job_questions(self, ctx, s, id, answer);
        }
        if id.starts_with(exiting::EXIT_ID) {
            if answer != crate::harness::Answer::Deny {
                anyhow::bail!("It asks whether to keep its worktree: pick a choice.");
            }
            return exiting::decline(ctx, s, id);
        }
        if id.starts_with(dialog::DIALOG_ID) {
            if answer != crate::harness::Answer::Deny {
                anyhow::bail!("It's a dialog: pick one of its choices.");
            }
            return dialog::decline(ctx, s, id);
        }
        if id.starts_with(APP_ASK_ID) {
            anyhow::bail!("{APP_ASKS} Answer it there.");
        }
        let decision = match answer {
            crate::harness::Answer::Allow => asks::Decision::Allow,
            crate::harness::Answer::Always => asks::Decision::Always,
            crate::harness::Answer::Deny => asks::Decision::Deny,
        };
        if let Some(r) = asks::answer(id, decision) {
            let a = r?;
            let call = tool_request(&a.tool, &a.input);
            return Ok(match answer {
                crate::harness::Answer::Allow => format!("Allowed {call}."),
                crate::harness::Answer::Always => format!("Allowed {call}, and from now on."),
                crate::harness::Answer::Deny => format!("Denied {call}; it stops and waits for you."),
            });
        }
        if asks::is_ask_id(id) {
            anyhow::bail!("It isn't waiting on that any more.");
        }
        // Questions the hook didn't hand over are declined as their dialog's Escape does.
        if let Ok((_, reg)) = keyed_questions(self, ctx, s, id) {
            if answer != crate::harness::Answer::Deny {
                anyhow::bail!("It asks you questions: pick your answers.");
            }
            crate::launch::press_all(reg.pid, Path::new(&s.cwd), &[crate::launch::Press::Key(crate::launch::Key::Escape)])?;
            return Ok("Declined its questions; it stops and waits for you.".into());
        }
        let Some((call, reg)) = waiting_call(self, ctx, s) else {
            anyhow::bail!("It isn't waiting on a permission prompt any more.");
        };
        if call.id.as_deref() != Some(id) {
            anyhow::bail!("It's waiting on a different call now: {}. Look again before answering.", call.text);
        }
        // 1 is "Yes" in every prompt; Escape cancels it, which denies the call and ends the turn.
        // But with `showClearContextOnPlanAccept` on, a plan's 1 is "Yes, clear context…", which
        // would wipe the conversation: that one is answered in its terminal, never here.
        if call.text == PLAN && answer == crate::harness::Answer::Allow && clears_context_first(&ctx.account.home_path(), Path::new(&s.cwd)) {
            anyhow::bail!("Its plan prompt puts \"clear context\" first (showClearContextOnPlanAccept is on in its settings), so Codealong doesn't press a key for it. Answer it in its terminal.");
        }
        let key = match answer {
            crate::harness::Answer::Allow => crate::launch::Key::Digit(1),
            crate::harness::Answer::Deny => crate::launch::Key::Escape,
            crate::harness::Answer::Always => anyhow::bail!("Claude Code's prompt in a terminal is answered here with Allow or Deny only."),
        };
        press_in(&ctx.account.home_path(), s, &reg, key, "Open it to answer.")?;
        Ok(match answer {
            crate::harness::Answer::Allow | crate::harness::Answer::Always => format!("Allowed {}.", call.text),
            crate::harness::Answer::Deny => format!("Denied {}; it stops and waits for you.", call.text),
        })
    }

    /// Through the hook, which refuses the call with your words as its result and lets the turn
    /// go on. A prompt answered by a keypress can't take them: Escape ends the turn, and
    /// actions.rs types them once it no longer waits.
    fn deny_saying(&self, _ctx: &crate::harness::Ctx, _s: &crate::model::Session, id: &str, words: &str) -> anyhow::Result<Option<String>> {
        let Some(r) = asks::answer(id, asks::Decision::DenySaying(words.to_string())) else { return Ok(None) };
        let a = r?;
        Ok(Some(format!("Denied {}, and told it what to do instead.", tool_request(&a.tool, &a.input))))
    }

    fn answer_questions(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, id: &str, answers: &Value) -> anyhow::Result<String> {
        if id.starts_with(JOB_ASKS_ID) {
            return answer_job_questions(self, ctx, s, id, answers);
        }
        if id.starts_with(exiting::EXIT_ID) {
            return exiting::answer(ctx, s, id, answers);
        }
        if id.starts_with(dialog::DIALOG_ID) {
            return dialog::answer(ctx, s, id, answers);
        }
        if let Some(asked) = asks::of_session(&s.id).filter(|a| a.id == id) {
            let answers = asks::picked(&questions_of(&asked.input), answers)?;
            let said = said_of(&answers);
            return match asks::answer(id, asks::Decision::Answers(Value::Object(answers))) {
                Some(r) => r.map(|_| format!("Answered: {said}.")),
                None => anyhow::bail!("It isn't waiting on that any more."),
            };
        }
        if asks::is_ask_id(id) {
            anyhow::bail!("It isn't waiting on that any more.");
        }
        let (call, reg) = keyed_questions(self, ctx, s, id)?;
        let answers = asks::picked(&call.questions, answers)?;
        let keys = questions::keys(&call.questions, &answers)?;
        crate::launch::press_all(reg.pid, Path::new(&s.cwd), &keys)?;
        Ok(format!("Answered: {}.", said_of(&answers)))
    }

    /// The plugin's `PermissionRequest` and `MessageDisplay` hooks and its `PreToolUse` one on the
    /// shell tool (plugin/hooks/hooks.json, install.rs `LIVE_HOOK`).
    fn hook_runner(&self, event: &str) -> Option<fn(&Value, &Path)> {
        match event {
            "permission-request" => Some(asks::run_hook),
            "message-display" => Some(live::hand_over),
            "pkill-options" => Some(pkill::run_hook),
            _ => None,
        }
    }

    fn hold_ask(&self, changed: &dyn Fn(), hook: &Value, pid: Option<u32>, home: Option<&str>, at: Option<i64>, from: Option<u64>, out: &mut crate::os::sock::UnixStream) -> bool {
        asks::hold_request(changed, hook, pid, home, at, from, out);
        true
    }

    fn overlay_held(&self, s: &mut crate::model::Session) {
        asks::overlay(s);
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AccountCfg;

    fn test_account(dir: &Path) -> AccountCfg {
        AccountCfg { name: "claude-work2".into(), harness: "claude".into(), home: dir.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    #[test]
    fn held_pending_offers_always_deliver_unless_policy_locks_inbound() {
        let dir = crate::store::test_dir("pending-held-always");
        let home = dir.join("home");
        let cwd = dir.join("repo");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&cwd).unwrap();
        let acct = test_account(&home);
        let ctx = crate::harness::Ctx::of(&acct);
        let mut s = Session::new(Harness::Claude, "claude-work2", "s1");
        s.cwd = cwd.to_string_lossy().into_owned();
        let hold = WaitingHold::Transcript(Held { id: "u1".into(), from: "“Windows”".into(), preview: "Findings".into(), more: None, count: 1, at: 1 });

        // Machine-independent: pass policy state directly instead of reading host managed settings.
        let p = held_pending_with(&ctx, &s, &hold, None, false);
        assert!(p.message && p.always && p.cannot.is_none());
        assert!(p.always_rule.as_deref().is_some_and(|r| r.contains("crossSessionInbound")));

        // Repo/managed tightening disables Always deliver.
        let locked = held_pending_with(&ctx, &s, &hold, None, true);
        assert!(locked.message && !locked.always && locked.always_rule.is_none());
    }

    #[test]
    fn screen_held_pending_disambiguates_multiple_held_messages() {
        let dir = crate::store::test_dir("pending-held-screen");
        let home = dir.join("home");
        let cwd = dir.join("repo");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&cwd).unwrap();
        let acct = test_account(&home);
        let ctx = crate::harness::Ctx::of(&acct);
        let mut s = Session::new(Harness::Claude, "claude-work2", "s1");
        s.cwd = cwd.to_string_lossy().into_owned();
        let hold = WaitingHold::Screen {
            id: "screen:10:abcdef0123456789".into(),
            screen: held::ScreenHeld { from: "“Windows”".into(), preview_lines: vec!["Findings body".into()], preview: "Findings body".into() },
            count: 2,
        };
        let p = held_pending_with(&ctx, &s, &hold, None, false);
        assert_eq!(p.id, "held:screen:10:abcdef0123456789");
        assert_eq!(p.label, "From “Windows” (2 held)");
        assert_eq!(p.input.as_deref(), Some("Findings body"));
        assert!(p.cannot.is_none() && p.always);

        // Without screen disambiguation, a multi-held transcript entry still reports cannot.
        let multi = WaitingHold::Transcript(Held { id: "u2".into(), from: "“Windows”".into(), preview: "Findings".into(), more: None, count: 2, at: 1 });
        let fallback = held_pending_with(&ctx, &s, &multi, None, false);
        assert!(fallback.cannot.is_some() && !fallback.always);
    }

    #[test]
    fn always_fallback_delivers_only_when_exact_original_hold_persists() {
        let same = WaitingHold::Transcript(Held { id: "u1".into(), from: "“A”".into(), preview: "hi".into(), more: None, count: 1, at: 1 });
        let replacement = WaitingHold::Transcript(Held { id: "u2".into(), from: "“B”".into(), preview: "other".into(), more: None, count: 1, at: 2 });
        let multi = WaitingHold::Transcript(Held { id: "u1".into(), from: "“A”".into(), preview: "hi".into(), more: None, count: 2, at: 1 });
        // Automatic release (None): never send fallback keys.
        assert!(!should_fallback_deliver("u1", None));
        // Replacement hold/prompt: never send fallback keys to a different message.
        assert!(!should_fallback_deliver("u1", Some(&replacement)));
        // Ambiguous multi-held transcript entry: never send fallback keys.
        assert!(!should_fallback_deliver("u1", Some(&multi)));
        // Same single hold still active after settings-watcher window: safe to press Deliver.
        assert!(should_fallback_deliver("u1", Some(&same)));
    }
}
