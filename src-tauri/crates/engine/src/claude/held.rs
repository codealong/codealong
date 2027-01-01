//! Messages Claude Code holds for you to allow (2.1.292's code, checked in tmux 2026-10-07). A
//! session that skips permission prompts holds another session's message that doesn't claim
//! that class too, and one that asks holds a message that claims it skips them (peer.rs). It
//! writes a line to the transcript, shows "Held message from another session" in its terminal,
//! and its registry says `waiting` / `permission prompt` until you answer, busy or not: a turn
//! that runs goes on underneath it.
//!
//! The dialog lists "Deny — drop it and tell the sender it was declined" (focused first) and
//! "Deliver this message to Claude", without numbers, and digits do nothing there. Its choices
//! wrap, so End then Return delivers it wherever the focus is, and Escape denies it. Several held
//! messages queue, oldest first. Delivering writes "Released 1 held cross-session message to
//! Claude's queue (you approved it)." and then the message as another session's (`origin.kind:
//! "peer"`); denying writes nothing, and nor does the hold expiring (after the account's
//! `dialogExpiry`, five minutes unless it says otherwise, and never in a background job nobody is
//! attached to). So which of several held messages its terminal shows can't be read from its
//! files, and Codealong answers a held message only while it's the only one.
//!
//! The held line has only the start of the message, and the dialog its first eight lines, each cut
//! at 72 characters (2.1.358). What Codealong sent itself, it keeps a day (`held.json`), so the
//! panel can show all of it before you deliver it: every message, not only one it knew would be
//! held, since the mode it goes by can be behind the session's. A session's transcript has the
//! mode of its last prompt, and one switched since with Shift+Tab holds a message that claims the
//! mode it left (2.1.358 in tmux, 2027-01-01).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::conversation::line_peer;
use super::transcript::{not_your_prompt, you_typed};
use crate::util::{parse_rfc3339_ms, scan_lines_back};

/// How a held message's line starts (2.1.292): `Held peer message — from <address>[ [verified
/// pid N]][ (peer claims name: <name>)][; preview: «<first line>»<how much more>] — not delivered
/// to Claude (<N> held). <why>`.
const HELD: &str = "Held peer message — from ";
const NOT_DELIVERED: &str = " — not delivered to Claude (";
const CLAIMS: &str = " (peer claims name: ";
const PREVIEW: &str = "; preview: «";
/// What Claude Code writes as it lets held messages through: `Released <N> held cross-session
/// message[s] to Claude's queue (<why>).`, one at a time for yours.
const RELEASED: &str = "Released ";
const APPROVED: &str = "(you approved it)";
/// What it writes when a message you delivered went nowhere after all ("That held message was NOT
/// delivered…", "That held message was already resolved…", "That held message wasn't delivered…").
const LOST: &str = "That held message was";
/// What it writes when a held message expires unanswered ("A held message was dropped because
/// nobody answered in time…", 2.1.345).
const DROPPED: &str = "A held message was dropped ";
/// Title of Claude Code's terminal dialog for a held cross-session message.
const SCREEN_TITLE: &str = "Held message from another session";
const SCREEN_FROM: &str = "Another Claude session sent a message: from ";
const SCREEN_BODY: &str = "Message body";
const SCREEN_DELIVER: &str = "Deliver this message to Claude";
const SCREEN_DENY: &str = "Deny";

/// A message a session holds for you to allow, from its transcript's line.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Held {
    /// The line's own uuid, which an answer names, so it's never taken for a later one.
    pub id: String,
    /// Who it's from, as a sentence says it: the name its sender gave, in quotes, else Claude
    /// Code's words for the sender ("an unidentified session").
    pub from: String,
    /// Its first line, as Claude Code shortens it.
    pub preview: String,
    /// How much there is of it when that's more than the preview: "3 lines, 1113 characters".
    pub more: Option<String>,
    /// How many messages it holds, this one and those before it still held.
    pub count: u32,
    pub at: i64,
}

/// What a transcript line says of held messages.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Hold {
    Held(Held),
    /// Messages let through or lost: `all` when every held one went (its permissions changed, or
    /// its settings now take such messages).
    Released { count: u32, all: bool },
    /// A prompt typed in its terminal, which no held message's dialog would have let through.
    Typed,
}

pub(super) fn hold_of(v: &Value) -> Option<Hold> {
    // A prompt Codealong resumed or delivered itself (another agent's message, a scheduled
    // wakeup, or Codealong's own notice) runs underneath an open held-message dialog without
    // dismissing it, even though Claude Code marks it `origin.kind = "human"`.
    if you_typed(v) && line_peer(v).is_none() && !not_your_prompt(v) {
        return Some(Hold::Typed);
    }
    if v.get("type").and_then(Value::as_str) != Some("system") {
        return None;
    }
    let text = v.get("content").and_then(Value::as_str)?;
    if let Some(rest) = text.strip_prefix(HELD) {
        let (who, after) = rest.rsplit_once(NOT_DELIVERED)?;
        let count = after.split_once(" held)")?.0.trim().parse().ok()?;
        let (who, preview) = who.split_once(PREVIEW).map(|(w, p)| (w, Some(p))).unwrap_or((who, None));
        let (preview, more) = match preview.and_then(|p| p.split_once('»')) {
            Some((said, more)) => (said.trim().to_string(), more_of(more)),
            None => (String::new(), None),
        };
        let from = from_who(who);
        let at = v.get("timestamp").and_then(Value::as_str).and_then(parse_rfc3339_ms).unwrap_or(0);
        let id = v.get("uuid").and_then(Value::as_str).unwrap_or_default().to_string();
        return Some(Hold::Held(Held { id, from, preview, more, count, at }));
    }
    if let Some(rest) = text.strip_prefix(RELEASED) {
        let count = rest.split(' ').next()?.parse().ok()?;
        return rest.contains(" held cross-session ").then(|| Hold::Released { count, all: !rest.contains(APPROVED) });
    }
    (text.starts_with(LOST) || text.starts_with(DROPPED)).then_some(Hold::Released { count: 1, all: false })
}

/// Who a held message is from, parsed from Claude Code's `<address> [verified pid N] (peer claims
/// name: <name>)` clause: the claimed name in quotes, else the address, else "another session".
fn from_who(who: &str) -> String {
    let claimed = who.split_once(CLAIMS).and_then(|(_, n)| n.strip_suffix(')')).map(str::trim).filter(|n| !n.is_empty());
    let address = who.split(" [verified pid").next().unwrap_or(who).split(CLAIMS).next().unwrap_or(who).trim();
    match claimed {
        Some(name) => crate::send::quoted(name),
        None if !address.is_empty() => address.to_string(),
        None => "another session".to_string(),
    }
}

/// "3 lines, 1113 characters" from ` …[3 lines, 1113 chars total — expand to review before
/// approving]`.
fn more_of(s: &str) -> Option<String> {
    let inside = s.split_once('[')?.1;
    let said = inside.split(" total").next()?.trim().replace(" chars", " characters");
    (!said.is_empty()).then_some(said)
}

/// The message held after `line`, given the one held before it.
pub(super) fn apply(held: &mut Option<Held>, hold: Hold) {
    match hold {
        Hold::Held(h) => *held = Some(h),
        Hold::Typed | Hold::Released { all: true, .. } => *held = None,
        Hold::Released { count, all: false } => {
            if let Some(h) = held {
                h.count = h.count.saturating_sub(count);
                if h.count == 0 {
                    *held = None;
                }
            }
        }
    }
}

/// The latest message a transcript holds for you, read back from its end: none once a line after
/// it says it went, and its count less those let through since. A turn can write megabytes
/// after it while the dialog waits, so this looks further back than a tail.
pub fn held_in(path: &Path) -> Option<Held> {
    let len = std::fs::metadata(path).ok()?.len();
    let mut released = 0;
    let mut found = None;
    scan_lines_back(path, len.saturating_sub(16 << 20), len, |line| {
        // Tool results are most of a transcript, and never one of these.
        if line.contains("\"tool_use_id\"") || !(line.contains("\"type\":\"system\"") || line.contains("\"type\":\"user\"")) {
            return false;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { return false };
        match hold_of(&v) {
            Some(Hold::Held(h)) => {
                found = (h.count > released).then(|| Held { count: h.count - released, ..h });
                true
            }
            Some(Hold::Released { count, all: false }) => {
                released += count;
                false
            }
            Some(_) => true,
            None => false,
        }
    });
    found
}

/// What Codealong sent sessions on their sockets, for the panel to show whole should one be held.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Store {
    sent: Vec<Sent>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Sent {
    key: String,
    at: i64,
    text: String,
}

const WHAT: &str = "the messages Codealong sent that may wait to be allowed";
/// A held message waits for you hours at most: a day is plenty.
const KEEP_MS: i64 = crate::util::DAY_MS;
/// The most text kept, the latest first: the file is written again with each message sent.
const KEEP_BYTES: usize = 2 << 20;

pub fn path() -> PathBuf {
    if crate::os::in_tests() {
        return std::env::temp_dir().join(format!("codealong-held-{}", std::process::id())).join("held.json");
    }
    crate::config::support_dir().join("held.json")
}

/// Keeps what was sent to the session `key`, which may hold it.
pub fn note(key: &str, text: &str) {
    note_in(&path(), key, text, crate::util::now_ms());
}

fn note_in(path: &Path, key: &str, text: &str, now: i64) {
    let kept = crate::store::change(path, WHAT, |s: &mut Store| {
        s.sent.retain(|m| now - m.at < KEEP_MS);
        s.sent.push(Sent { key: key.to_string(), at: now, text: text.to_string() });
        // The one just sent stays, whatever its length.
        let mut room = KEEP_BYTES.saturating_sub(text.len());
        let older = s.sent.iter().rev().skip(1).take_while(|m| {
            let fits = m.text.len() <= room;
            room = room.saturating_sub(m.text.len());
            fits
        });
        let kept = older.count() + 1;
        s.sent.drain(..s.sent.len() - kept);
        true
    });
    // Only the panel's view of the message is lost: it then shows the first line Claude Code kept.
    if let Err(e) = kept {
        eprintln!("codealong: {e:#}");
    }
}

/// All of a held message, when Codealong sent it: the latest it sent the session `key` in the
/// minute before Claude Code held it, whose first line is the one Claude Code kept. An agent's
/// messages all start with the same byline, so of several, one as long as Claude Code says it is.
pub fn sent_text(key: &str, held: &Held) -> Option<String> {
    sent_text_in(&path(), key, held)
}

fn sent_text_in(path: &Path, key: &str, held: &Held) -> Option<String> {
    let store: Store = crate::store::read_or_default(path);
    let start = letters(held.preview.trim_end_matches('…'));
    let size = held.more.as_deref().and_then(size_said);
    store
        .sent
        .into_iter()
        .filter(|m| m.key == key && m.at <= held.at + 10_000 && held.at - m.at <= 60_000)
        .filter(|m| start.is_empty() || letters(m.text.lines().find(|l| !l.trim().is_empty()).unwrap_or("")).starts_with(&start))
        .max_by_key(|m| (size == Some(size_of(&m.text)), m.at))
        .map(|m| m.text)
}

/// A message's lines and characters as Claude Code counts them (2.1.358): its characters as
/// JavaScript does, an emoji being two.
fn size_of(text: &str) -> (usize, usize) {
    (text.split('\n').count(), text.encode_utf16().count())
}

/// The lines and characters Claude Code says a message has: `29 lines, 3242 characters`, or
/// `…[29 lines, 3242 chars total — full body will be delivered on approve]` under the dialog's.
fn size_said(s: &str) -> Option<(usize, usize)> {
    let mut numbers = s.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok());
    let size = (numbers.next()?, numbers.next()?);
    numbers.next().is_none().then_some(size)
}

/// Letters and digits alone, lowercased: Claude Code's preview drops quotes, brackets and the
/// like and shortens the line, so only these compare.
fn letters(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// All of a held message read off the terminal screen, when Codealong sent it: matches saved
/// entries for `key` within the retention window against EVERY visible preview line (byline AND
/// body lines, in order), and of several that match, the one as long as the screen says, so two
/// messages from the same agent with identical bylines never collide. Returns `None` when
/// ambiguous (two distinct saved bodies both match), falling back safely to the screen preview.
pub fn sent_text_by_preview(key: &str, preview_lines: &[String]) -> Option<String> {
    sent_text_by_preview_in(&path(), key, preview_lines, crate::util::now_ms())
}

fn is_truncation_note(line: &str) -> bool {
    let t = line.trim();
    (t.starts_with("...[") || t.starts_with("…[")) && t.contains("total")
}

fn preview_matches_text(preview_norm: &[String], text: &str) -> bool {
    let text_lines: Vec<String> = text.lines().map(letters).filter(|l| !l.is_empty()).collect();
    let mut pos = 0;
    for want in preview_norm {
        let Some(offset) = text_lines[pos..].iter().position(|have| have.starts_with(want.as_str()) || want.starts_with(have.as_str())) else {
            return false;
        };
        pos += offset + 1;
    }
    true
}

fn sent_text_by_preview_in(path: &Path, key: &str, preview_lines: &[String], now: i64) -> Option<String> {
    let norm: Vec<String> = preview_lines
        .iter()
        .filter(|l| !is_truncation_note(l))
        .map(|l| letters(l.trim_end_matches(['…', '.'])))
        .filter(|l| l.len() >= 8)
        .collect();
    if norm.is_empty() {
        return None;
    }
    let store: Store = crate::store::read_or_default(path);
    let mut matched: Vec<String> = store
        .sent
        .into_iter()
        .filter(|m| m.key == key && now.saturating_sub(m.at) <= KEEP_MS && preview_matches_text(&norm, &m.text))
        .map(|m| m.text)
        .collect();
    matched.sort();
    matched.dedup();
    if let Some(size) = preview_lines.iter().filter(|l| is_truncation_note(l)).find_map(|l| size_said(l)) {
        if matched.len() > 1 {
            matched.retain(|m| size_of(m) == size);
        }
    }
    (matched.len() == 1).then(|| matched.remove(0))
}

/// A held cross-session message read directly off a terminal screen ("Held message from another
/// session"), used when the transcript didn't surface it or when multiple messages are queued and
/// the terminal shows which one is up first.
#[derive(Debug, Clone, PartialEq)]
pub struct ScreenHeld {
    /// Who sent it, formatted like `Held::from`.
    pub from: String,
    /// Non-empty visible lines inside the "Message body" box, for matching `held.json`.
    pub preview_lines: Vec<String>,
    /// Visible message preview lines from the screen, used when `held.json` has no full copy.
    pub preview: String,
}

fn is_rule(line: &str) -> bool {
    let t = line.trim();
    t.chars().count() >= 8 && t.chars().all(|c| matches!(c, '─' | '━' | '▔' | '╌'))
}

fn strip_box(line: &str) -> &str {
    let t = line.trim_end_matches(|c: char| c.is_whitespace() || c == '│');
    let s = t.trim_start();
    s.strip_prefix('│').map_or(s, str::trim_start)
}

/// Parses an active "Held message from another session" dialog at the foot of a terminal screen,
/// reusing `dialog::under` so wrapped choice descriptions on narrow terminals parse reliably and
/// both Deny and Deliver choices are verified present. Returns `None` if no such dialog is
/// currently active (e.g. an older one scrolled up above normal output).
pub fn from_screen(screen: &str) -> Option<ScreenHeld> {
    let lines: Vec<&str> = screen.lines().collect();
    let title_idx = lines.iter().rposition(|l| l.trim() == SCREEN_TITLE)?;
    let tail = &lines[title_idx + 1..];
    // The choices sit below the message body's closing rule (or "Deliver by default:" line).
    let choice_region_start = tail
        .iter()
        .position(|l| l.trim_start().starts_with("Deliver by default:"))
        .map(|i| i + 1)
        .or_else(|| tail.iter().rposition(|l| is_rule(l)).map(|i| i + 1))
        .unwrap_or(0);
    let choice_lines: Vec<String> = tail[choice_region_start..].iter().map(|l| (*l).to_string()).collect();
    let dialog = super::dialog::under(SCREEN_TITLE, &choice_lines)?;
    let has_deny = dialog.choices.iter().any(|c| c.label.starts_with(SCREEN_DENY));
    let has_deliver = dialog.choices.iter().any(|c| c.label == SCREEN_DELIVER);
    if dialog.choices.len() != 2 || !has_deny || !has_deliver {
        return None;
    }
    let body_area = &tail[..choice_region_start];
    let from = parse_screen_from(body_area);
    let (preview_lines, preview) = parse_screen_preview(body_area);
    Some(ScreenHeld { from, preview_lines, preview })
}

fn parse_screen_from(lines: &[&str]) -> String {
    const LEAD: &str = "Another Claude session sent a message:";
    let Some(start) = lines.iter().position(|l| l.trim_start().starts_with(LEAD)) else {
        return "another session".to_string();
    };
    let mut joined = String::new();
    for line in &lines[start..] {
        let t = line.trim();
        if t.is_empty() || is_rule(t) || t.starts_with(SCREEN_BODY) {
            break;
        }
        if !joined.is_empty() {
            joined.push(' ');
        }
        joined.push_str(t);
    }
    joined.strip_prefix(SCREEN_FROM).map(from_who).unwrap_or_else(|| "another session".to_string())
}

fn parse_screen_preview(lines: &[&str]) -> (Vec<String>, String) {
    let Some(start) = lines.iter().position(|l| l.trim_start().starts_with(SCREEN_BODY)) else {
        return (Vec::new(), String::new());
    };
    let mut out = Vec::new();
    for line in &lines[start + 1..] {
        let t = line.trim();
        if t.starts_with("Deliver by default:") {
            break;
        }
        if is_rule(t) {
            continue;
        }
        let cleaned = strip_box(line);
        if cleaned.is_empty() && out.is_empty() {
            continue;
        }
        out.push(cleaned);
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    let preview_lines = out.iter().filter(|l| !l.is_empty()).map(|l| (*l).to_string()).collect();
    (preview_lines, out.join("\n"))
}

/// Whether a higher-precedence settings file (repo `.claude/settings.json`,
/// `.claude/settings.local.json`, or managed settings) holds or refuses `crossSessionInbound`,
/// which an account's own `"accept"` in `<home>/settings.json` cannot override.
pub(super) fn inbound_locked_by(home: &Path, cwd: &Path) -> Option<&'static str> {
    let files = super::mode::settings_files(home, cwd);
    inbound_locked_in(&files[1..])
}

fn inbound_locked_in(higher_files: &[PathBuf]) -> Option<&'static str> {
    for (i, path) in higher_files.iter().enumerate() {
        let Ok(bytes) = std::fs::read(path) else { continue };
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else { continue };
        if matches!(v.get("crossSessionInbound").and_then(Value::as_str), Some("hold" | "refuse")) {
            return Some(if i + 1 == higher_files.len() { "managed settings" } else { "this repository’s settings" });
        }
    }
    None
}

/// Sets `"crossSessionInbound": "accept"` in the account's `settings.json`, preserving every
/// other key and its formatting. Returns `false` when already set to `"accept"`.
pub(super) fn accept_inbound(home: &Path) -> anyhow::Result<bool> {
    accept_inbound_in(&home.join("settings.json"))
}

fn accept_inbound_in(file: &Path) -> anyhow::Result<bool> {
    if std::fs::read_to_string(file).is_ok_and(|t| matches!(with_accept_inbound(&t), Ok(None))) {
        return Ok(false);
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let _lock = super::trust::StateLock::take(file)?;
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "{}".to_string(),
        Err(e) => return Err(e.into()),
    };
    let Some(next) = with_accept_inbound(&text)? else { return Ok(false) };
    crate::util::write_whole(file, &next)?;
    Ok(true)
}

fn with_accept_inbound(text: &str) -> anyhow::Result<Option<String>> {
    use crate::jsonedit::Node;
    use serde_json::value::RawValue;
    let mut top = Node::entries(text)?;
    let already = top.iter().rev().find(|(k, _)| k == "crossSessionInbound").is_some_and(|(_, v)| {
        matches!(v, Node::Raw(r) if serde_json::from_str::<Value>(r.get()).ok().and_then(|v| v.as_str().map(String::from)).as_deref() == Some("accept"))
    });
    if already {
        return Ok(None);
    }
    let val = RawValue::from_string(serde_json::to_string("accept")?)?;
    match top.iter_mut().rev().find(|(k, _)| k == "crossSessionInbound") {
        Some((_, v)) => *v = Node::Raw(val),
        None => top.push(("crossSessionInbound".to_string(), Node::Raw(val))),
    }
    let mut out = serde_json::to_string_pretty(&Node::Object(top))?;
    if text.ends_with('\n') || text == "{}" {
        out.push('\n');
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines as Claude Code 2.1.292 wrote them, from a scratch session in tmux.
    fn held_line(uuid: &str, ts: &str, name: &str, count: u32) -> String {
        serde_json::json!({
            "type": "system", "subtype": "informational", "level": "warning", "uuid": uuid, "timestamp": ts,
            "content": format!("Held peer message — from an unidentified session [verified pid 16413] (peer claims name: {name}); preview: «This message is from another agent, {name}:» …[4 lines, 110 chars total — expand to review before approving] — not delivered to Claude ({count} held). The sender did not attest its permission mode and this session bypasses prompts. Review it below, or set \"crossSessionInbound\" to \"accept\"."),
        })
        .to_string()
    }

    fn system(text: &str) -> String {
        serde_json::json!({ "type": "system", "subtype": "informational", "timestamp": "2026-10-07T16:34:00.518Z", "content": text }).to_string()
    }

    fn typed(text: &str) -> String {
        serde_json::json!({ "type": "user", "timestamp": "2026-10-07T16:40:00.000Z", "origin": { "kind": "human" }, "message": { "role": "user", "content": text } }).to_string()
    }

    fn file(name: &str, lines: &[String]) -> PathBuf {
        let dir = crate::store::test_dir(name);
        let path = dir.join("t.jsonl");
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        path
    }

    #[test]
    fn reads_a_held_line() {
        let line = held_line("4aa38131", "2026-10-07T16:27:04.328Z", "Scratch sender one", 1);
        let Some(Hold::Held(h)) = hold_of(&serde_json::from_str(&line).unwrap()) else { panic!("not read") };
        assert_eq!(h.id, "4aa38131");
        assert_eq!(h.from, crate::send::quoted("Scratch sender one"));
        assert_eq!(h.preview, "This message is from another agent, Scratch sender one:");
        assert_eq!(h.more.as_deref(), Some("4 lines, 110 characters"));
        assert_eq!((h.count, h.at), (1, parse_rfc3339_ms("2026-10-07T16:27:04.328Z").unwrap()));
        // The conversation shows where it was held.
        let said = crate::claude::conversation_items(&serde_json::from_str(&line).unwrap(), 0);
        assert_eq!(said.iter().map(|i| (&*i.kind, &*i.text)).collect::<Vec<(&str, &str)>>(), [("note", "Held message from “Scratch sender one”")]);
        // A sender that gave no name is said as Claude Code says it.
        let bare = serde_json::json!({ "type": "system", "content": "Held peer message — from an unidentified session — not delivered to Claude (1 held). It is being reviewed before delivery." });
        let Some(Hold::Held(h)) = hold_of(&bare) else { panic!("not read") };
        assert_eq!((h.from.as_str(), h.preview.as_str(), h.more), ("an unidentified session", "", None));
    }

    #[test]
    fn a_held_message_stays_until_a_line_says_it_went() {
        let a = held_line("a", "2026-10-07T16:33:47.543Z", "Sender A", 1);
        let approved = system("Released 1 held cross-session message to Claude's queue (you approved it).");
        assert_eq!(held_in(&file("held-one", &[a.clone()])).map(|h| (h.id, h.count)), Some(("a".into(), 1)));
        assert_eq!(held_in(&file("held-approved", &[a.clone(), approved.clone()])), None);
        // A prompt typed in its terminal means no dialog was up, nor is one now.
        assert_eq!(held_in(&file("held-typed", &[a.clone(), typed("go on")])), None);
        // Its permissions changing lets every held one through.
        assert_eq!(held_in(&file("held-mode", &[a.clone(), system("Released 2 held cross-session messages to Claude's queue (permissions are prompting again).")])), None);
        // Two held: one delivered leaves one, the latest line's.
        let b = held_line("b", "2026-10-07T16:33:48.000Z", "Sender B", 2);
        assert_eq!(held_in(&file("held-two", &[a.clone(), b.clone()])).map(|h| (h.id, h.count)), Some(("b".into(), 2)));
        assert_eq!(held_in(&file("held-two-one", &[a.clone(), b.clone(), approved.clone()])).map(|h| (h.id, h.count)), Some(("b".into(), 1)));
        // Reading forward comes to the same.
        let mut held = None;
        for line in [&a, &b, &approved] {
            if let Some(h) = hold_of(&serde_json::from_str(line).unwrap()) {
                apply(&mut held, h);
            }
        }
        assert_eq!(held.map(|h| (h.id, h.count)), Some(("b".into(), 1)));
        // Another session's message delivered on its own is no answer to the dialog.
        let peer = serde_json::json!({ "type": "user", "isMeta": true, "origin": { "kind": "peer", "name": "Other", "body": "hi" }, "message": { "role": "user", "content": "<cross-session-message from-name=\"Other\">\nhi\n</cross-session-message>" } }).to_string();
        assert!(held_in(&file("held-peer", &[a.clone(), peer])).is_some());
        // A Codealong-resumed agent message (marked `origin.kind = "human"` by Claude Code) runs
        // underneath the open dialog and must NOT clear the held message.
        let resumed = typed(&format!("{}\n\n[Codealong · message from “Kestrel Project” (Claude Code), not your user]\n\nGo ahead.", crate::send::RESUMED_FOR_A_MESSAGE));
        assert_eq!(held_in(&file("held-resumed", &[a.clone(), resumed])).map(|h| h.id), Some("a".into()));
        // A Codealong own message or scheduled wakeup doesn't clear a held message either.
        let codealong = typed(&crate::send::by_codealong("PR #7 checks passed."));
        assert_eq!(held_in(&file("held-codealong", &[a.clone(), codealong])).map(|h| h.id), Some("a".into()));
        let sched = serde_json::json!({ "type": "user", "timestamp": "2026-10-07T16:40:00.000Z", "origin": { "kind": "human" }, "turnOrigin": "scheduled", "message": { "role": "user", "content": "Check CI" } }).to_string();
        assert_eq!(held_in(&file("held-sched", &[a.clone(), sched])).map(|h| h.id), Some("a".into()));
        // An expired held message or delivery failure clears the hold.
        let dropped = system("A held message was dropped because nobody answered in time. To wait longer, change \"Dialog expiry\" in /config.");
        assert_eq!(held_in(&file("held-dropped", &[a.clone(), dropped])), None);
        let refused = system("That held message wasn't delivered: cross-session messaging was turned off.");
        assert_eq!(held_in(&file("held-refused", &[a, refused])), None);
    }

    #[test]
    fn parses_held_dialog_from_terminal_screen_and_matches_sent_text() {
        let screen = "\
  apps/app/src/console/conversations/ConversationInput.tsx

──────────────────────────────────────────────────────────────────────────────
Held message from another session

Another Claude session sent a message: from an unidentified session [verified pid 27178] (peer claims name: Explore how to build and test Northwinds local code sandbox on W...)

The sender did not attest its permission mode, and this session bypasses permission prompts.

Message body (this is what will be delivered):
──────────────────────────────────────────────────────────────────────────────
│ Codealong · FYI from Explore how to build and test Northwinds local code s
│
│ Windows findings for #1741 / Desktop #1: Microsoft explicitly advises ag
│ ...[3 lines, 972 chars total – full body will be delivered on approve]
──────────────────────────────────────────────────────────────────────────────
Deliver by default: /config → Messaging → Messages from your other sessions
❯ Deny – drop it and tell the sender it was declined
  Deliver this message to Claude

ctrl+x a to always deliver › · esc to cancel
";
        let sh = from_screen(screen).expect("should parse active held dialog");
        assert_eq!(sh.from, crate::send::quoted("Explore how to build and test Northwinds local code sandbox on W..."));
        assert_eq!(sh.preview_lines[0], "Codealong · FYI from Explore how to build and test Northwinds local code s");
        assert!(sh.preview.contains("Windows findings for #1741"));

        // Two messages from the same sender share the exact same byline: matching all visible
        // preview lines selects the oldest/first message shown on screen, NOT the newer second one.
        let dir = crate::store::test_dir("held-screen-match");
        let path = dir.join("held.json");
        let now = 1_797_101_700_000;
        let byline = "[Codealong · FYI from “Explore how to build and test Northwind's local code sandbox on Windows” (Codex on codex-work), not your user · no reply unless blocked: `codealong session send codex:codex-work:abc \"<answer>\"`]";
        let first_msg = format!("{byline}\n\nWindows findings for #1741 / Desktop #1: Microsoft explicitly advises against treating a WSL distro as a sandbox.");
        let second_msg = format!("{byline}\n\nFollow-up note: CI on the spike branch is green now.");
        note_in(&path, "claude:claude-work2:s1", &first_msg, now - 10_000);
        note_in(&path, "claude:claude-work2:s1", &second_msg, now - 2_000);
        assert_eq!(sent_text_by_preview_in(&path, "claude:claude-work2:s1", &sh.preview_lines, now).as_deref(), Some(first_msg.as_str()));

        // When two distinct saved messages both match the visible preview (e.g. only byline shown),
        // return None so the UI falls back to the screen preview rather than showing the wrong one.
        let byline_only = vec![sh.preview_lines[0].clone()];
        assert_eq!(sent_text_by_preview_in(&path, "claude:claude-work2:s1", &byline_only, now), None);

        // Narrow terminal where the focused Deny description wraps onto a second indented line.
        let narrow = "\
──────────────────────────────────────────
Held message from another session

Another Claude session sent a message:
from an unidentified session [verified pid 99]
(peer claims name: Narrow Helper)

Message body (this is what will be delivered):
──────────────────────────────────────────
│ Codealong · FYI from Narrow Helper
│ Body line one
──────────────────────────────────────────
Deliver by default: /config
❯ Deny – drop it and tell the sender
    it was declined
  Deliver this message to Claude

ctrl+x a to always deliver › · esc to cancel
";
        let narrow_sh = from_screen(narrow).expect("should parse narrow wrapped choices");
        assert_eq!(narrow_sh.from, crate::send::quoted("Narrow Helper"));

        // A lone focused Deliver row without Deny must not parse as a held-message dialog.
        let lone_deliver = "\
──────────────────────────────────────────
Held message from another session

Message body:
──────────────────────────────────────────
│ Hello
──────────────────────────────────────────
❯ Deliver this message to Claude

esc to cancel
";
        assert_eq!(from_screen(lone_deliver), None);

        // 2.1.358 rules the body off with dashes, which are no part of the message, and says how
        // long the whole is, which tells two that start alike apart.
        let long = |last: &str| format!("{byline}\n\n{}\n{last}", (0..9).map(|n| format!("Finding {n} of the sandbox review")).collect::<Vec<_>>().join("\n"));
        let (kept, other) = (long("The last of it."), long("Another ending altogether."));
        let (lines, chars) = size_of(&kept);
        let dashed = format!(
            "{rule}\n Held message from another session\n\n Another Claude session sent a message: from an unidentified session [verified pid 7] (peer claims name: Explore)\n\n Message body (this is what will be delivered):\n{dashes}\n │ Codealong · FYI from Explore how to build and test Northwinds local code s\n │\n │ Finding 0 of the sandbox review\n │ …[{lines} lines, {chars} chars total — full body will be delivered on approve]\n{dashes}\n Deliver by default: /config → Messaging\n ❯ Deny — drop it and tell the sender it was declined\n   Deliver this message to Claude\n\n ctrl+x a to always deliver › · esc to cancel\n",
            rule = "─".repeat(50),
            dashes = "╌".repeat(50),
        );
        let sh = from_screen(&dashed).expect("should parse a dialog ruled with dashes");
        assert!(sh.preview.starts_with("Codealong · FYI") && !sh.preview.contains('╌'), "{}", sh.preview);
        note_in(&path, "claude:claude-work2:s2", &kept, now - 9_000);
        note_in(&path, "claude:claude-work2:s2", &other, now - 1_000);
        assert_eq!(sent_text_by_preview_in(&path, "claude:claude-work2:s2", &sh.preview_lines, now).as_deref(), Some(kept.as_str()));

        // An old held dialog scrolled up above normal prompt output must NOT match.
        let stale = format!("{screen}\n❯ Fix the build\n✻ Working...\n");
        assert_eq!(from_screen(&stale), None);
    }

    #[test]
    fn accept_inbound_updates_settings_json_and_respects_repo_locks() {
        let dir = crate::store::test_dir("held-accept-inbound");
        let settings = dir.join("settings.json");
        // Creates settings.json when absent.
        assert!(accept_inbound_in(&settings).unwrap());
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(v["crossSessionInbound"], "accept");
        // No-op when already set to "accept".
        assert!(!accept_inbound_in(&settings).unwrap());

        // Preserves existing keys when updating from "hold".
        std::fs::write(&settings, "{\n  \"model\": \"opus\",\n  \"crossSessionInbound\": \"hold\"\n}\n").unwrap();
        assert!(accept_inbound_in(&settings).unwrap());
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(v["model"], "opus");
        assert_eq!(v["crossSessionInbound"], "accept");

        // Higher-precedence repo or managed settings lock out Always deliver.
        let repo = dir.join("repo.json");
        let managed = dir.join("managed.json");
        assert_eq!(inbound_locked_in(&[repo.clone(), managed.clone()]), None);
        std::fs::write(&repo, r#"{"crossSessionInbound":"hold"}"#).unwrap();
        assert_eq!(inbound_locked_in(&[repo.clone(), managed.clone()]), Some("this repository’s settings"));
        std::fs::remove_file(&repo).unwrap();
        std::fs::write(&managed, r#"{"crossSessionInbound":"refuse"}"#).unwrap();
        assert_eq!(inbound_locked_in(&[repo, managed]), Some("managed settings"));
    }

    #[test]
    fn keeps_what_it_sent_and_finds_it_by_the_first_line() {
        let dir = crate::store::test_dir("held-sent");
        let path = dir.join("held.json");
        let at = parse_rfc3339_ms("2026-10-07T16:27:04.328Z").unwrap();
        let text = "This message is from another agent, “Review 1021” (Codex):\n\nThe review is done.";
        note_in(&path, "claude:claude2:abc", "This message is from another agent, “Other”:\n\nhi", at - 2_000);
        note_in(&path, "claude:claude2:abc", text, at - 1_000);
        note_in(&path, "claude:claude2:xyz", text, at - 500);
        let held = Held { preview: "This message is from another agent, Review 1021 Codex:".into(), at, count: 1, ..Default::default() };
        assert_eq!(sent_text_in(&path, "claude:claude2:abc", &held).as_deref(), Some(text));
        // Not one sent long before, nor one whose first line isn't the one held.
        assert_eq!(sent_text_in(&path, "claude:claude2:abc", &Held { at: at + 120_000, ..held.clone() }), None);
        assert_eq!(sent_text_in(&path, "claude:claude2:abc", &Held { preview: "Something else".into(), ..held.clone() }), None);
        // Of two an agent sent within the minute, whose bylines are the same, the one as long as
        // Claude Code says, in JavaScript's characters: an emoji is two.
        let byline = "[Codealong · message from “Review 1021” (Codex), not your user]";
        let (long, short) = (format!("{byline}\n\nThe review is done 🙂.\n- One finding"), format!("{byline}\n\nStill at it."));
        note_in(&path, "claude:claude2:two", &long, at - 1_000);
        note_in(&path, "claude:claude2:two", &short, at - 500);
        let by = |more: Option<&str>| sent_text_in(&path, "claude:claude2:two", &Held { preview: "Codealong · message from Review 1021 Codex, not your user".into(), more: more.map(String::from), at, count: 1, ..Default::default() });
        assert_eq!(size_of(&long), (4, 101));
        assert_eq!(by(Some("4 lines, 101 characters")).as_deref(), Some(long.as_str()));
        // Where neither is, or it doesn't say, the latest.
        assert_eq!(by(Some("9 lines, 900 characters")).as_deref(), Some(short.as_str()));
        assert_eq!(by(None).as_deref(), Some(short.as_str()));
        // What's a day old goes as the next is kept.
        note_in(&path, "claude:claude2:new", "later", at + KEEP_MS + 1);
        let store: Store = crate::store::read_or_default(&path);
        assert_eq!(store.sent.iter().map(|m| m.key.as_str()).collect::<Vec<_>>(), vec!["claude:claude2:new"]);
    }

    /// Every message sent is kept, so the oldest go once they come to more than the file holds.
    #[test]
    fn keeps_only_so_much_of_what_it_sent() {
        let path = crate::store::test_dir("held-room").join("held.json");
        let keys = || crate::store::read_or_default::<Store>(&path).sent.into_iter().map(|m| m.key).collect::<Vec<_>>();
        let third = "a".repeat(KEEP_BYTES / 3);
        for (n, key) in ["one", "two", "three"].iter().enumerate() {
            note_in(&path, key, &third, 1_000 + n as i64);
        }
        assert_eq!(keys(), ["one", "two", "three"]);
        note_in(&path, "four", &third, 2_000);
        assert_eq!(keys(), ["two", "three", "four"]);
        // One longer than all of it is kept by itself.
        note_in(&path, "five", &"a".repeat(KEEP_BYTES + 1), 3_000);
        assert_eq!(keys(), ["five"]);
    }
}
