//! Codealong's hooks in a Codex account: `PermissionRequest`, which hands Codealong the account's
//! approval prompts as they come up (asks.rs), and `SessionStart`, which hands a thread as it starts
//! or resumes what `whoami --context` hands a Claude Code session (cli/whoami.rs
//! `session_start`): which session it is, its todos, and what Codealong's own messages are,
//! said once a session rather than in each message. Each is a group of its own in
//! `<CODEX_HOME>/hooks.json`, beside any of yours, known by its command (`Hook::mark`), and they
//! come and go with the skill Settings › Agents puts in the account (install.rs).
//!
//! Codex runs only the hooks you've trusted, asking about a new or changed one as its terminal
//! UI starts, and keeps what's trusted in config.toml (`[hooks.state."<key>"] trusted_hash`, a
//! hash of the hook as Codex normalizes it). So each hook is trusted as it's put in, as the
//! terminal UI's own review does it: Codex's app-server lists it with its key and hash
//! (`hooks/list`), and that hash is written under `hooks.state` (`config/batchWrite`;
//! 0.162.1's `tui/src/hooks_rpc.rs`), which `appserver::trust_hook` does. One that can't be
//! trusted is taken out again, alone: left in, every terminal UI would stop on the review as it
//! starts, a helper started out of sight with them. 0.162.1 and the app's 0.163.0-alpha hashed it
//! alike (2026-10-24), and a hook is read as a session starts, so one already running goes on
//! without.
//!
//! Codex runs a `SessionStart` hook once a thread's first turn after it's started or resumed,
//! never on later turns, with `{session_id, source, transcript_path, cwd, model,
//! permission_mode, hook_event_name}` on its stdin (`source` one of startup, resume, clear,
//! compact, fork; `session_id` the thread's id) and no variable naming the thread, and adds what
//! it prints (plain text, or `hookSpecificOutput.additionalContext`) to the model's context as a
//! developer message ahead of its request. Seen with a scratch `CODEX_HOME` on 0.172.0, whose
//! app-server recorded it (`hooks.additional_context`) before its unsigned request failed; 0.169.0
//! (what codex-acp runs) and the app's 0.152.1 have the event too (2026-12-05).

use std::path::Path;

use anyhow::{Context, Result};
use serde_json::{json, Value};

use crate::jsonedit::Node;

/// One of Codealong's hooks: the event it's for, what it runs after Codealong's command (by which
/// its group is known), and whether Codex is to read what it prints.
pub struct Hook {
    event: &'static str,
    pub mark: &'static str,
    prints: bool,
}

/// Codex's approval prompts, noted for the app; what it prints is thrown away, so Codex never takes
/// anything for a decision.
pub const PERMISSION_REQUEST: Hook = Hook { event: "PermissionRequest", mark: "session hook codex-permission-request", prints: false };

/// What a thread is told as it starts, which Codex adds to its context. The command names the
/// harness, by its name in config.toml, whose account it's for (cli.rs `session_hook`).
pub const SESSION_START: Hook = Hook { event: "SessionStart", mark: "session hook session-start:codex", prints: true };

const HOOKS: [&Hook; 2] = [&PERMISSION_REQUEST, &SESSION_START];

/// What the `PermissionRequest` hook runs, after Codealong's command (asks.rs, appserver.rs).
pub const MARK: &str = PERMISSION_REQUEST.mark;

/// A hook's command: `codealong` (the plugin's shim, which finds the app wherever it is), with its
/// errors thrown away, and its output too unless Codex is to read it.
pub fn command(codealong: &Path, hook: &Hook) -> String {
    let quiet = if hook.prints { "2>/dev/null" } else { ">/dev/null 2>&1" };
    format!("\"{}\" {} {quiet} || true", codealong.display(), hook.mark)
}

/// Puts the hooks in the account at `home`, or brings them up to date, and has Codex trust them.
/// Whether anything changed. An error once a hook Codex wouldn't trust is taken out again; the
/// hooks before it stay.
pub fn install(home: &Path, codealong: &Path) -> Result<bool> {
    let mut changed = false;
    for hook in HOOKS {
        changed |= install_one(home, codealong, hook)?;
    }
    Ok(changed)
}

fn install_one(home: &Path, codealong: &Path, hook: &Hook) -> Result<bool> {
    let file = home.join("hooks.json");
    let wanted = command(codealong, hook);
    let written = match with_hook(&read(&file)?, hook, &wanted)? {
        Some(text) => {
            crate::util::write_whole(&file, &text).with_context(|| format!("writing {}", file.display()))?;
            true
        }
        None => false,
    };
    match crate::codex::trust_hook(home, &file, &wanted) {
        Ok(trusted) => Ok(written || trusted),
        Err(e) => {
            remove_one(home, hook)?;
            Err(e.context(format!("Codex didn't trust Codealong's {} hook, so it was taken out again", hook.event)))
        }
    }
}

/// Takes the hook out of the account at `home`, leaving any others.
fn remove_one(home: &Path, hook: &Hook) -> Result<()> {
    let file = home.join("hooks.json");
    if let Some(text) = without_hook(&read(&file)?, hook)? {
        crate::util::write_whole(&file, &text)?;
    }
    Ok(())
}

/// A `hooks.json`'s text, or an empty object where there's none.
fn read(file: &Path) -> Result<String> {
    match std::fs::read_to_string(file) {
        Ok(t) if t.trim().is_empty() => Ok("{}\n".to_string()),
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok("{}\n".to_string()),
        Err(e) => Err(e).with_context(|| format!("reading {}", file.display())),
    }
}

/// Codealong's group: the one hook, run for every tool or every start, with a timeout to match
/// what it does (`whoami --context` asks the server for the board).
fn ours(hook: &Hook, command: &str) -> Value {
    json!({ "hooks": [{ "type": "command", "command": command, "timeout": if hook.prints { 15 } else { 10 } }] })
}

/// Whether a group's entry is Codealong's, by its command.
fn is_ours(hook: &Hook, entry: &Value) -> bool {
    entry.get("command").and_then(Value::as_str).is_some_and(|c| c.contains(hook.mark))
}

/// `text` with Codealong's entry in the hook's event's list, as the one with `command`, or None
/// where it's there already: in the group it's in, beside any of yours someone put there, or a
/// group of its own. Everything else keeps its text and its place.
fn with_hook(text: &str, hook: &Hook, command: &str) -> Result<Option<String>> {
    edit(text, hook.event, |groups| {
        let want = ours(hook, command);
        let at = groups.iter().enumerate().find_map(|(g, group)| Some((g, group.get("hooks")?.as_array()?.iter().position(|e| is_ours(hook, e))?)));
        match at {
            Some((g, i)) if groups[g]["hooks"][i] == want["hooks"][0] => false,
            Some((g, i)) => {
                groups[g]["hooks"][i] = want["hooks"][0].clone();
                true
            }
            None => {
                groups.push(want);
                true
            }
        }
    })
}

/// `text` without Codealong's entry for the hook, or None where it has none: a group left with
/// none goes, and one with yours in it stays with them (review of #605).
fn without_hook(text: &str, hook: &Hook) -> Result<Option<String>> {
    edit(text, hook.event, |groups| {
        let mut changed = false;
        groups.retain_mut(|group| {
            let Some(entries) = group.get_mut("hooks").and_then(Value::as_array_mut) else { return true };
            let before = entries.len();
            entries.retain(|e| !is_ours(hook, e));
            changed |= entries.len() != before;
            entries.len() == before || !entries.is_empty()
        });
        changed
    })
}

/// `text` with its `hooks.<event>` list changed by `change`, which says whether it did. Codex
/// writes nothing to this file, so it's kept as you wrote it, a list emptied going with its key.
fn edit(text: &str, event: &str, change: impl FnOnce(&mut Vec<Value>) -> bool) -> Result<Option<String>> {
    let mut top = Node::entries(text).context("hooks.json isn't a JSON object")?;
    let hooks = Node::object_in(&mut top, "hooks")?;
    let at = hooks.iter().rposition(|(k, _)| k == event);
    let mut groups: Vec<Value> = match at.map(|i| &hooks[i].1) {
        Some(Node::Raw(raw)) if raw.get() != "null" => serde_json::from_str(raw.get()).with_context(|| format!("hooks.json's {event} isn't a list"))?,
        _ => Vec::new(),
    };
    if !change(&mut groups) {
        return Ok(None);
    }
    match (at, groups.is_empty()) {
        (Some(i), true) => {
            hooks.remove(i);
        }
        (None, true) => {}
        (at, false) => {
            // Indented as a value two levels in.
            let list = Node::Raw(serde_json::value::RawValue::from_string(serde_json::to_string_pretty(&groups)?.replace('\n', "\n    "))?);
            match at {
                Some(i) => hooks[i].1 = list,
                None => hooks.push((event.to_string(), list)),
            }
        }
    }
    let mut out = serde_json::to_string_pretty(&Node::Object(top))?;
    out.push('\n');
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHIM: &str = "/Users/me/Library/Application Support/Codealong/plugin-marketplace/plugin/bin/codealong";

    #[test]
    fn the_hook_goes_in_beside_yours_and_comes_out_alone() {
        let p = &PERMISSION_REQUEST;
        // As it's been since 2026-10-24, so Codex's trust in it holds.
        let wanted = command(Path::new(SHIM), p);
        assert_eq!(wanted, format!("\"{SHIM}\" session hook codex-permission-request >/dev/null 2>&1 || true"));
        // None there yet: a file of its own.
        let made = with_hook("{}\n", p, &wanted).unwrap().unwrap();
        let v: Value = serde_json::from_str(&made).unwrap();
        assert_eq!(v["hooks"]["PermissionRequest"][0]["hooks"][0]["command"], wanted.as_str());
        assert_eq!(with_hook(&made, p, &wanted).unwrap(), None, "there already");

        // Yours stay as they were, theirs first.
        let yours = r#"{
  "description": "my hooks",
  "hooks": {
    "PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "./check.sh"}]}],
    "PermissionRequest": [{"hooks": [{"type": "command", "command": "./mine.sh"}]}]
  }
}
"#;
        let both = with_hook(yours, p, &wanted).unwrap().unwrap();
        let v: Value = serde_json::from_str(&both).unwrap();
        assert_eq!(v["description"], "my hooks");
        assert_eq!(v["hooks"]["PreToolUse"][0]["matcher"], "Bash");
        assert_eq!(v["hooks"]["PermissionRequest"][0]["hooks"][0]["command"], "./mine.sh");
        assert_eq!(v["hooks"]["PermissionRequest"][1]["hooks"][0]["command"], wanted.as_str());
        assert!(both.contains(r#""PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "./check.sh"}]}]"#), "the rest keeps its text");

        // The app moved: the same group, its new command.
        let moved = with_hook(&both, p, &command(Path::new("/Applications/Codealong.app/x/codealong"), p)).unwrap().unwrap();
        let v: Value = serde_json::from_str(&moved).unwrap();
        assert_eq!(v["hooks"]["PermissionRequest"].as_array().unwrap().len(), 2);

        // Out again: yours stay; a list left empty goes.
        let out: Value = serde_json::from_str(&without_hook(&moved, p).unwrap().unwrap()).unwrap();
        assert_eq!(out["hooks"]["PermissionRequest"].as_array().unwrap().len(), 1);
        let alone: Value = serde_json::from_str(&without_hook(&made, p).unwrap().unwrap()).unwrap();
        assert_eq!(alone, json!({ "hooks": {} }));
        assert_eq!(without_hook(yours, p).unwrap(), None);
        assert!(with_hook("[1]", p, &wanted).is_err(), "not an object");
    }

    /// The `SessionStart` hook goes in its own event's list beside the other, keeps what it
    /// prints for Codex to read, and each comes out without the other (2026-12-05).
    #[test]
    fn the_start_hook_goes_in_beside_the_prompt_hook_and_prints() {
        let (p, s) = (&PERMISSION_REQUEST, &SESSION_START);
        let started = command(Path::new(SHIM), s);
        assert_eq!(started, format!("\"{SHIM}\" session hook session-start:codex 2>/dev/null || true"));
        let one = with_hook("{}\n", p, &command(Path::new(SHIM), p)).unwrap().unwrap();
        let both = with_hook(&one, s, &started).unwrap().unwrap();
        let v: Value = serde_json::from_str(&both).unwrap();
        assert_eq!(v["hooks"]["SessionStart"][0]["hooks"][0]["command"], started.as_str());
        assert_eq!(v["hooks"]["SessionStart"][0]["hooks"][0]["timeout"], 15);
        assert_eq!(v["hooks"]["PermissionRequest"].as_array().unwrap().len(), 1);
        // Each is known by its own command: neither takes the other's place.
        assert_eq!(with_hook(&both, s, &started).unwrap(), None);
        let left: Value = serde_json::from_str(&without_hook(&both, s).unwrap().unwrap()).unwrap();
        assert!(left["hooks"].get("SessionStart").is_none() && left["hooks"]["PermissionRequest"].as_array().unwrap().len() == 1, "{left}");
        // A command of yours put in Codealong's group stays through an update and a removal
        // (review of #605).
        let mut v: Value = serde_json::from_str(&both).unwrap();
        v["hooks"]["SessionStart"][0]["hooks"].as_array_mut().unwrap().push(json!({ "type": "command", "command": "./mine.sh" }));
        let shared = serde_json::to_string_pretty(&v).unwrap();
        let moved: Value = serde_json::from_str(&with_hook(&shared, s, &command(Path::new("/Applications/Codealong.app/x/codealong"), s)).unwrap().unwrap()).unwrap();
        let entries = moved["hooks"]["SessionStart"][0]["hooks"].as_array().unwrap();
        assert!(entries.len() == 2 && entries[1]["command"] == "./mine.sh" && entries[0]["command"].as_str().unwrap().starts_with("\"/Applications/"), "{moved}");
        let out: Value = serde_json::from_str(&without_hook(&shared, s).unwrap().unwrap()).unwrap();
        assert_eq!(out["hooks"]["SessionStart"][0]["hooks"], json!([{ "type": "command", "command": "./mine.sh" }]));
    }

    /// The real Codex trusts the hook as it goes into a scratch account, and needn't again.
    /// `cargo test a_real_codex_trusts_the_hook -- --ignored`: it runs Codex's app-server.
    #[test]
    #[ignore]
    fn a_real_codex_trusts_the_hook() {
        let home = crate::fixtures::scratch("codex-hook-home");
        assert!(install(&home, Path::new(SHIM)).unwrap(), "put in and trusted");
        assert!(!install(&home, Path::new(SHIM)).unwrap(), "trusted already");
        let config = std::fs::read_to_string(home.join("config.toml")).unwrap();
        assert_eq!(config.matches("trusted_hash = \"sha256:").count(), 2, "both hooks: {config}");
        HOOKS.iter().for_each(|hook| remove_one(&home, hook).unwrap());
        let left: Value = serde_json::from_str(&std::fs::read_to_string(home.join("hooks.json")).unwrap()).unwrap();
        assert_eq!(left, json!({ "hooks": {} }));
    }
}
