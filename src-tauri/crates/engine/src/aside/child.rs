//! Linking Aside sessions started by other coding agents (`aside exec`, `aside "<prompt>"`,
//! `aside session resume`, `aside mcp`) back to the calling session as its `Helper`.
//!
//! Two complementary signals link them:
//! 1. Live process ancestry (`Look::ps`): an `aside` CLI or `aside mcp` process runs as a child of
//!    the calling agent's shell (`board::run_started_by`), and matches the Aside session by
//!    explicit `<id>`, `(account, prompt_opening)`, or live MCP binding.
//! 2. Transcript backstop (`engine/records.rs`): calling agents' tool results record Aside session
//!    IDs (artifact paths like `.aside/u/0/sessions/2026-11-30_<id>/`, `aside exec --json`,
//!    `mcp__aside__exec` results, or `aside session resume <id>` commands).

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use crate::config::AccountCfg;
use crate::model::{Harness, Helper, OriginHow, Session, SessionOrigin, Status};
use crate::procs;
use crate::state::SeenState;

use super::db;

/// Substrings a transcript line contains when it may name an Aside session started by a tool call.
pub const NEEDLES: [&str; 6] = [
    ".aside/u/",
    "\"session\":{\"id\":\"",
    "\"session_id\":\"",
    "\"sessionId\":\"",
    "aside session ",
    "mcp__aside__",
];

/// A live `aside` CLI or `aside mcp` process parsed from the process table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliCall {
    pub pid: u32,
    /// Account id from `--account u<n>` (or `--account u<n>:<profile>`), when passed explicitly.
    pub account: Option<u64>,
    /// Exact Aside session id from `aside session resume|steer|queue <id>`.
    pub session_id: Option<String>,
    /// First-line prompt opening (`origins::opening`) from `aside exec` or `aside "<prompt>"`.
    pub prompt_opening: Option<String>,
    /// True for a persistent `aside mcp` server process.
    pub is_mcp: bool,
}

/// Whether `s` looks like Aside's 16-character base62 session ID (e.g., `APQy72rC5np0Dye5`).
/// Requiring both a letter and a digit avoids false positives on 16-char English words or UUIDs.
pub fn is_aside_id(s: &str) -> bool {
    s.len() == 16
        && s.bytes().all(|b| b.is_ascii_alphanumeric())
        && s.bytes().any(|b| b.is_ascii_alphabetic())
        && s.bytes().any(|b| b.is_ascii_digit())
}

/// Extracts Aside session IDs referenced by one transcript line (artifact paths, JSON tool
/// results, or `aside session <cmd> <id>` commands).
pub fn extract_ids(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |cand: &str| {
        if is_aside_id(cand) && !out.iter().any(|x| x == cand) {
            out.push(cand.to_string());
        }
    };

    // 1. Artifact / session directory paths: `.aside/u/<n>/sessions/YYYY-MM-DD_<id>/` or `sessions/<id>/`
    let mut rest = line;
    while let Some(i) = rest.find(".aside/u/") {
        rest = &rest[i + ".aside/u/".len()..];
        let Some(si) = rest.find("/sessions/") else { continue };
        let after = &rest[si + "/sessions/".len()..];
        let seg: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
        let id = seg.rsplit_once('_').map(|(_, id)| id).unwrap_or(&seg);
        push(id);
    }

    // 2. JSON fields: `{"session":{"id":"<id>"}}`, `"session_id":"<id>"`, `"sessionId":"<id>"`
    // (Also handles escaped quotes `\"` inside JSON-encoded tool_result strings.)
    for needle in [
        "\"session\":{\"id\":\"",
        "\\\"session\\\":{\\\"id\\\":\\\"",
        "\"session_id\":\"",
        "\\\"session_id\\\":\\\"",
        "\"sessionId\":\"",
        "\\\"sessionId\\\":\\\"",
    ] {
        let mut r = line;
        while let Some(i) = r.find(needle) {
            r = &r[i + needle.len()..];
            let cand: String = r.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            push(&cand);
        }
    }

    // 3. `aside session resume|steer|queue|inspect|stop [flags] <id>`
    let mut r = line;
    while let Some(i) = r.find("aside session ") {
        r = &r[i + "aside session ".len()..];
        let mut words = r.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '\\' | ';' | '&' | '|'));
        let Some(sub) = words.next() else { continue };
        if !matches!(sub, "resume" | "steer" | "queue" | "inspect" | "stop") {
            continue;
        }
        let mut skip_val = false;
        for w in words.take(12) {
            if w.is_empty() {
                continue;
            }
            if skip_val {
                skip_val = false;
                continue;
            }
            if matches!(w, "--account" | "--host" | "--timeout" | "--profile") {
                skip_val = true;
                continue;
            }
            if w.starts_with('-') {
                continue;
            }
            push(w);
            break;
        }
    }

    out
}

/// Parses an `--account` flag value (`u0`, `u1:prof-id`, or bare `0`) into its numeric account id.
fn parse_account_flag(v: &str) -> Option<u64> {
    let head = v.split(':').next()?;
    head.strip_prefix('u').unwrap_or(head).parse().ok()
}

/// Strips matching outer single or double quotes when a single shell-quoted argument was split
/// on whitespace (real macOS `ps` joins argv without quotes; Windows / shell strings may include them).
fn strip_outer_quotes(s: &str) -> &str {
    let s = s.trim();
    for q in ['"', '\''] {
        if let Some(inner) = s.strip_prefix(q).and_then(|r| r.strip_suffix(q)) {
            if !inner.contains(q) {
                return inner;
            }
        }
    }
    s
}

/// Parses a process table command line if it is an `aside` CLI invocation that starts, resumes,
/// or serves Aside sessions (`exec`, `session resume|steer|queue`, `mcp`, or bare prompt).
pub fn parse_cli_call(pid: u32, command: &str) -> Option<CliCall> {
    let trimmed = command.trim();
    if trimmed.is_empty() || trimmed.contains("Aside Daemon") || trimmed.contains("Aside.app/Contents/MacOS/Aside") {
        return None;
    }
    let (prog, rest) = crate::util::program_and_rest(trimmed)?;
    let base = crate::util::program_name(prog);
    if base != "aside" {
        return None;
    }
    let tokens = crate::util::args(rest);
    let mut account: Option<u64> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    let mut end_opts = false;
    while i < tokens.len() {
        let t = &tokens[i];
        if !end_opts && t == "--" {
            end_opts = true;
            i += 1;
            continue;
        }
        if !end_opts && t.starts_with('-') {
            if let Some(v) = t.strip_prefix("--account=") {
                account = parse_account_flag(v);
                i += 1;
                continue;
            }
            if t == "--account" {
                account = tokens.get(i + 1).and_then(|v| parse_account_flag(v));
                i += 2;
                continue;
            }
            let takes_val = matches!(
                t.as_str(),
                "--effort" | "--host" | "-m" | "--model" | "-p" | "--provider" | "--permission" | "--profile" | "-s" | "--speed" | "--timeout" | "--app" | "--file"
            );
            i += if takes_val { 2 } else { 1 };
            continue;
        }
        positional.push(t.clone());
        i += 1;
    }

    let first = positional.first().map(String::as_str)?;
    match first {
        "mcp" => Some(CliCall { pid, account, session_id: None, prompt_opening: None, is_mcp: true }),
        "exec" => {
            let prompt = positional[1..].join(" ");
            let prompt_opening = crate::origins::opening(strip_outer_quotes(&prompt));
            if prompt_opening.as_deref().is_some_and(|p| p.starts_with("http://") || p.starts_with("https://")) {
                return None;
            }
            Some(CliCall { pid, account, session_id: None, prompt_opening, is_mcp: false })
        }
        "session" => {
            let sub = positional.get(1).map(String::as_str)?;
            if !matches!(sub, "resume" | "steer" | "queue") {
                return None;
            }
            let sid = positional.get(2).filter(|id| is_aside_id(id)).cloned()?;
            Some(CliCall { pid, account, session_id: Some(sid), prompt_opening: None, is_mcp: false })
        }
        // Non-session CLI subcommands never spawn an agent session.
        "repl" | "host" | "account" | "login" | "logout" | "memory" | "skills" | "guide" | "settings" | "update" => None,
        // Top-level shorthand: `aside "Check Stripe"` (skip bare URL opens).
        other => {
            let unquoted = strip_outer_quotes(other);
            if unquoted.starts_with("http://") || unquoted.starts_with("https://") {
                return None;
            }
            let prompt = positional.join(" ");
            let prompt_opening = crate::origins::opening(strip_outer_quotes(&prompt))?;
            Some(CliCall { pid, account, session_id: None, prompt_opening: Some(prompt_opening), is_mcp: false })
        }
    }
}

fn prompt_matches(call_opening: &str, session_prompt: &str) -> bool {
    let a = call_opening.trim();
    let b = session_prompt.trim();
    if a.is_empty() || b.is_empty() {
        return false;
    }
    a == b || b.starts_with(a) || a.starts_with(b)
}

/// Pure matcher that maps unlinked Aside session keys to the calling session key that started
/// them, combining cached links, live `aside` CLI/MCP processes, and transcript ID references.
/// `from_cli` has the keys of the live ones Aside's command line started.
pub fn match_parents(
    sessions: &[Session],
    account_ids: &HashMap<String, u64>,
    default_account: Option<u64>,
    live_calls: &[(CliCall, String)],
    transcript_links: &HashMap<String, Vec<String>>,
    cached: &HashMap<String, String>,
    from_cli: &HashSet<String>,
) -> HashMap<String, String> {
    let on_board: HashSet<&str> = sessions.iter().map(|s| s.key.as_str()).collect();
    let mut by_aside_id: HashMap<&str, &str> = HashMap::new();
    for (caller, ids) in transcript_links {
        if on_board.contains(caller.as_str()) {
            for id in ids {
                by_aside_id.entry(id.as_str()).or_insert(caller.as_str());
            }
        }
    }

    let mut out = HashMap::new();
    for s in sessions.iter().filter(|s| s.harness == Harness::Aside && s.origin.is_none() && s.helper.is_none()) {
        // 1. Keep any previously resolved link while its parent is still on the board.
        if let Some(parent) = cached.get(&s.key).filter(|p| p.as_str() != s.key && on_board.contains(p.as_str())) {
            out.insert(s.key.clone(), parent.clone());
            continue;
        }
        // 2. Exact session ID from a live `aside session resume|steer|queue <id>`.
        if let Some((_, parent)) = live_calls
            .iter()
            .find(|(c, p)| c.session_id.as_deref() == Some(s.id.as_str()) && p != &s.key && on_board.contains(p.as_str()))
        {
            out.insert(s.key.clone(), parent.clone());
            continue;
        }
        // 3. Exact session ID found in another session's transcript.
        if let Some(&caller) = by_aside_id.get(s.id.as_str()).filter(|&&c| c != s.key) {
            out.insert(s.key.clone(), caller.to_string());
            continue;
        }
        // 4. Live `aside exec` / `aside "<prompt>"` matched by account + prompt opening.
        let s_acct = account_ids.get(&s.account).copied();
        let acct_matches = |call: &CliCall| match (call.account.or(default_account), s_acct) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        };
        let prompt_match = live_calls.iter().find(|(c, p)| {
            p != &s.key
                && on_board.contains(p.as_str())
                && !c.is_mcp
                && acct_matches(c)
                && c.prompt_opening.as_deref().is_some_and(|op| {
                    s.first_prompt.as_deref().is_some_and(|fp| prompt_matches(op, fp))
                        || s.last_prompt.as_deref().is_some_and(|lp| prompt_matches(op, lp))
                })
        });
        if let Some((_, parent)) = prompt_match {
            out.insert(s.key.clone(), parent.clone());
            continue;
        }
        // 5. Live CLI/MCP session on that account with a single unambiguous active caller process.
        if s.live || s.status == Status::Working {
            let candidates: HashSet<&str> = live_calls
                .iter()
                .filter(|(c, p)| p != &s.key && on_board.contains(p.as_str()) && acct_matches(c) && (c.is_mcp || from_cli.contains(&s.key)))
                .map(|(_, p)| p.as_str())
                .collect();
            if candidates.len() == 1 {
                if let Some(&parent) = candidates.iter().next() {
                    out.insert(s.key.clone(), parent.to_string());
                }
            }
        }
    }
    out
}

fn default_account_id() -> Option<u64> {
    let text = std::fs::read_to_string(crate::util::home().join(".aside/accounts.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v.get("currentAccountId").and_then(serde_json::Value::as_u64)
}

/// The unlinked Aside sessions at work now that its command line started, by key.
fn live_from_cli(sessions: &[Session], accounts: &[AccountCfg], known: &HashMap<String, String>) -> HashSet<String> {
    let mut out = HashSet::new();
    for a in accounts.iter().filter(|a| a.harness == "aside") {
        let ids: Vec<&str> = sessions
            .iter()
            .filter(|s| s.harness == Harness::Aside && s.account == a.name && (s.live || s.status == Status::Working))
            .filter(|s| s.origin.is_none() && s.helper.is_none() && !known.contains_key(&s.key))
            .map(|s| s.id.as_str())
            .collect();
        if !ids.is_empty() {
            out.extend(db::started_by_cli(&a.home_path(), &ids).iter().map(|id| Session::key_for(Harness::Aside, &a.name, id)));
        }
    }
    out
}

/// Links Aside sessions started by other coding agents as their `Helper`s, updating `cache` so
/// resolved links survive after the short-lived `aside` CLI process exits.
pub fn link(
    sessions: &mut [Session],
    accounts: &[AccountCfg],
    ps: &[procs::PsLine],
    transcript_links: &HashMap<String, Vec<String>>,
    seen: &SeenState,
    cache: &Mutex<HashMap<String, String>>,
) {
    let mut known = cache.lock().unwrap_or_else(|e| e.into_inner());
    if !sessions.iter().any(|s| s.harness == Harness::Aside) {
        known.clear();
        return;
    }

    let has_unlinked = sessions
        .iter()
        .any(|s| s.harness == Harness::Aside && s.origin.is_none() && s.helper.is_none() && !known.contains_key(&s.key));

    let live_calls: Vec<(CliCall, String)> = if has_unlinked {
        let by_pid: HashMap<u32, &str> = sessions.iter().filter(|s| s.live && !s.headless).filter_map(|s| Some((s.pid?, s.key.as_str()))).collect();
        let by_id: HashMap<(Harness, &str), &str> = sessions.iter().filter(|s| !s.headless).map(|s| ((s.harness, s.id.as_str()), s.key.as_str())).collect();
        let under = |pid: u32| procs::environment(pid).map(|env| crate::harness::started_under(&env)).unwrap_or_default();
        ps.iter()
            .filter_map(|p| parse_cli_call(p.pid, &p.command))
            .filter_map(|call| {
                let parent = crate::board::run_started_by(call.pid, procs::parent_pid, under, &by_pid, &by_id)?;
                Some((call, parent.to_string()))
            })
            .collect()
    } else {
        Vec::new()
    };

    let account_ids: HashMap<String, u64> = accounts
        .iter()
        .filter(|a| a.harness == "aside")
        .filter_map(|a| Some((a.name.clone(), db::account_id(&a.home_path())?)))
        .collect();
    let default_acct = if has_unlinked { default_account_id().or(Some(0)) } else { None };

    // Asked of Aside's database only while a command of its runs that may have started one.
    let from_cli: HashSet<String> = if live_calls.iter().any(|(c, _)| !c.is_mcp) { live_from_cli(sessions, accounts, &known) } else { HashSet::new() };
    let matched = match_parents(sessions, &account_ids, default_acct, &live_calls, transcript_links, &known, &from_cli);
    let on_board: HashSet<String> = sessions.iter().filter(|s| s.harness == Harness::Aside).map(|s| s.key.clone()).collect();
    known.retain(|k, _| on_board.contains(k));
    known.extend(matched.iter().map(|(k, v)| (k.clone(), v.clone())));

    for s in sessions.iter_mut() {
        let Some(parent) = matched.get(&s.key) else { continue };
        s.origin = Some(SessionOrigin { key: parent.clone(), how: OriginHow::Started });
        if !seen.is_own(&s.key) {
            s.helper = Some(Helper { parent: Some(parent.clone()), pr: None, report: false, yours: false });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_aside_cli_invocations() {
        let c = parse_cli_call(10, r#"/Users/me/.local/bin/aside exec --account u1 --timeout 4m "Check Stripe charges""#).unwrap();
        assert_eq!((c.account, c.prompt_opening.as_deref(), c.is_mcp), (Some(1), Some("Check Stripe charges"), false));

        // Real macOS `ps` joins argv with spaces without quotes.
        let unquoted = parse_cli_call(10, "/Users/me/.local/bin/aside exec --account u1 Check Stripe charges").unwrap();
        assert_eq!((unquoted.account, unquoted.prompt_opening.as_deref(), unquoted.is_mcp), (Some(1), Some("Check Stripe charges"), false));

        let r = parse_cli_call(11, "aside session resume --account u0:prof-1 APQy72rC5np0Dye5 Continue").unwrap();
        assert_eq!((r.account, r.session_id.as_deref()), (Some(0), Some("APQy72rC5np0Dye5")));

        let m = parse_cli_call(12, "aside mcp --account u1").unwrap();
        assert_eq!((m.account, m.is_mcp), (Some(1), true));

        let short = parse_cli_call(13, r#"aside "Find unread Slack messages""#).unwrap();
        assert_eq!(short.prompt_opening.as_deref(), Some("Find unread Slack messages"));

        // Non-session commands, URL opens, and the browser daemon are ignored.
        assert!(parse_cli_call(14, "aside https://example.com").is_none());
        assert!(parse_cli_call(15, "aside repl \"openTab('https://example.com')\"").is_none());
        assert!(parse_cli_call(16, "Aside Daemon").is_none());
    }

    #[test]
    fn extracts_aside_ids_from_transcript_lines() {
        let img = r#"![shot](/Users/me/.aside/u/0/sessions/2026-11-30_APQy72rC5np0Dye5/tmp/page.png)"#;
        assert_eq!(extract_ids(img), vec!["APQy72rC5np0Dye5"]);

        let json_out = r#"{"content":"{\"session\":{\"id\":\"rtDeLRrat9OAW0sr\"},\"outcome\":\"completed\"}"}"#;
        assert_eq!(extract_ids(json_out), vec!["rtDeLRrat9OAW0sr"]);

        let mcp = r#"{"type":"tool_result","content":"{\"session_id\":\"pKZ9d3Lj3owpOA0c\",\"status\":\"idle\"}"}"#;
        assert_eq!(extract_ids(mcp), vec!["pKZ9d3Lj3owpOA0c"]);

        let cmd = r#"{"command":"aside session resume --account u1 nlRm6QMIM3PVoiqM \"continue\""}"#;
        assert_eq!(extract_ids(cmd), vec!["nlRm6QMIM3PVoiqM"]);

        // Claude UUIDs are never confused with Aside 16-char IDs.
        let claude = r#"{"sessionId":"e5a7c2b0-a0df-4f18-87fd-06bf1fe87ea6"}"#;
        assert!(extract_ids(claude).is_empty());
    }

    #[test]
    fn matches_aside_helpers_by_cli_prompt_id_and_transcript() {
        let boss = Session { status: Status::Working, live: true, ..Session::new(Harness::Claude, "claude", "boss1") };
        let a_exec = Session {
            status: Status::Working,
            live: true,
            first_prompt: Some("Read-only check, change nothing.".into()),
            ..Session::new(Harness::Aside, "aside", "APQy72rC5np0Dye5")
        };
        let a_tx = Session {
            status: Status::Idle,
            ..Session::new(Harness::Aside, "aside-personal", "rtDeLRrat9OAW0sr")
        };
        let a_side = Session {
            status: Status::Idle,
            first_prompt: Some("Unrelated browser chat".into()),
            ..Session::new(Harness::Aside, "aside", "B8pSr9eKgXpPL3Z4")
        };
        let sessions = vec![boss.clone(), a_exec.clone(), a_tx.clone(), a_side.clone()];
        let account_ids = HashMap::from([("aside".into(), 0), ("aside-personal".into(), 1)]);
        let live_calls = vec![(
            CliCall { pid: 50, account: None, session_id: None, prompt_opening: Some("Read-only check, change nothing.".into()), is_mcp: false },
            boss.key.clone(),
        )];
        let transcript_links = HashMap::from([(boss.key.clone(), vec!["rtDeLRrat9OAW0sr".into()])]);

        let matched = match_parents(&sessions, &account_ids, Some(0), &live_calls, &transcript_links, &HashMap::new(), &HashSet::new());
        assert_eq!(matched.get(&a_exec.key), Some(&boss.key));
        assert_eq!(matched.get(&a_tx.key), Some(&boss.key));
        assert_eq!(matched.get(&a_side.key), None);

        // One at work whose prompt matches no call is the one caller's when Aside's command line
        // started it, and nobody's when you opened it in the browser meanwhile.
        let other = Session { status: Status::Working, live: true, first_prompt: Some("Reworded since".into()), ..Session::new(Harness::Aside, "aside", "Cli4e9kQm2TzW7bX") };
        let sessions = [boss.clone(), other.clone()];
        let matched = |from_cli: &HashSet<String>| match_parents(&sessions, &account_ids, Some(0), &live_calls, &HashMap::new(), &HashMap::new(), from_cli);
        assert_eq!(matched(&HashSet::from([other.key.clone()])).get(&other.key), Some(&boss.key));
        assert_eq!(matched(&HashSet::new()).get(&other.key), None);
    }
}
