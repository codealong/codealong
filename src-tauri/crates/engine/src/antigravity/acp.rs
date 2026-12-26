//! Antigravity's Agent Client Protocol (`agy acp`) launch and permission rules.
//!
//! Kept beside `antigravity.rs` so the main adapter stays within its file-length budget.

use std::path::Path;
use std::time::{Duration, SystemTime};

use serde_json::Value;

use crate::config::AccountCfg;
use super::Antigravity;
use crate::model::Session;

/// How long a worker's log stays after its last line. Each session's worker writes a log of its
/// own, `<log-file>.<pid>`, which nothing else removes: 196 of them in five days here
/// (2026-11-28).
const WORKER_LOGS_KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How big the front `agy-acp-<account>.log` grows before moving to `.1` on the next start.
const FRONT_LOG_MAX: u64 = 2 << 20;

/// `agy acp` is built in; `--process-per-session` gives each session its own worker process so
/// workspace roots, rules and `.agents/hooks.json` don't bleed across sessions, and its log goes
/// into Codealong's logs folder rather than `~/.gemini/antigravity-cli/log`. Its workers' logs
/// from more than a week ago go as it starts, and an oversized front log rotates to `.1`.
pub(super) fn command(account: &AccountCfg) -> std::result::Result<(String, Vec<(String, String)>), String> {
    let log = crate::config::logs_dir().join(format!("agy-acp-{}.log", account.name));
    // Tests run in your home: the command they build leaves your logs alone.
    if !crate::os::in_tests() {
        prepare_logs(&log, SystemTime::now(), FRONT_LOG_MAX);
    }
    Ok((format!("{} acp --process-per-session --log-file {}", super::cli_command(account), crate::util::sh_quote(&log.to_string_lossy())), Vec::new()))
}

fn prepare_logs(log: &Path, now: SystemTime, max_bytes: u64) {
    crate::store::rotate_log(log, max_bytes);
    prune_worker_logs(log, now);
}

/// Removes the workers' logs beside `log` (`<log>.<pid>`) that nothing has written to for
/// `WORKER_LOGS_KEPT`. The front's own log, and any other file, stay.
fn prune_worker_logs(log: &Path, now: SystemTime) {
    let (Some(dir), Some(name)) = (log.parent(), log.file_name().and_then(|n| n.to_str())) else { return };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let prefix = format!("{name}.");
    for entry in entries.flatten() {
        let file = entry.file_name();
        let Some(pid) = file.to_str().and_then(|f| f.strip_prefix(&prefix)) else { continue };
        if pid.is_empty() || !pid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let stale = entry.metadata().and_then(|m| m.modified()).is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age > WORKER_LOGS_KEPT));
        if stale {
            // One that can't be removed is tried again at the next start: it's only a log.
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The command line's `settings.json`, when there's one that reads.
fn settings(home: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(super::cli_settings(home)?).ok()?).ok()
}

fn skips_in_default_settings(v: &Value) -> bool {
    let perm = v.get("toolPermission").and_then(Value::as_str) == Some("always-proceed");
    let agent_mode = v.get("agentMode").and_then(Value::as_str).unwrap_or("");
    perm && (agent_mode.is_empty() || agent_mode == "default")
}

/// Whether the command line's `settings.json` puts its default mode in `always-proceed` with no
/// saved non-default `agentMode` overriding it.
fn skips_in_default_mode(home: &Path) -> bool {
    settings(home).is_some_and(|v| skips_in_default_settings(&v))
}

/// Effective permission verdict for an Antigravity session in ACP `default` mode, matching
/// `auto_allows`: returns `None` when `settings.json` exists and cannot be read/parsed, `Some(true)`
/// when `toolPermission: "always-proceed"` applies in default mode, and `Some(false)` otherwise.
pub(super) fn default_mode_skips(home: &Path) -> Option<bool> {
    if let Some(settings_path) = super::cli_settings(home) {
        if settings_path.is_file() {
            let text = std::fs::read_to_string(&settings_path).ok()?;
            if !text.trim().is_empty() && serde_json::from_str::<Value>(&text).is_err() {
                return None;
            }
        }
    }
    Some(skips_in_default_mode(home))
}

/// `agy`'s terminal UI auto-approves waiting tool confirmations (including a `PreToolUse` hook's
/// `force_ask`) when `settings.json` has `toolPermission: "always-proceed"` and the session is in
/// its default mode (`tool_confirmation_manager.go`). `agy acp` forwards them as
/// `session/request_permission` even with `--dangerously-skip-permissions`, so Codealong matches
/// the terminal UI here. Plans (`is_plan`) are filtered before this, and `ask_question` is never
/// auto-approved.
pub(super) fn auto_allows(home: &Path, mode: Option<&str>, call: &Value) -> bool {
    mode == Some("default") && call.get("name").and_then(Value::as_str) != Some("ask_question") && skips_in_default_mode(home)
}

/// Names `agy acp`'s `default` and `auto` modes using the command line's `settings.json` so
/// `default` reflects `toolPermission` (`Always proceed` when `auto_allows` applies, else
/// `Strict`, `Proceed in sandbox`, or `Request review`) and `auto` notes when `toolPermission`
/// (`always-proceed` or `strict`) causes `agy acp` to ignore Auto mode (`autoModeInEffect`).
pub(super) fn acp_mode(home: &Path, id: &str) -> Option<crate::model::SessionMode> {
    if !matches!(id, "default" | "auto") {
        return None;
    }
    let v = settings(home)?;
    let perm = v.get("toolPermission").and_then(Value::as_str);
    match id {
        "default" => match perm {
            Some("always-proceed") => skips_in_default_settings(&v).then(|| super::permission_mode("always-proceed")).flatten(),
            Some(other) => super::permission_mode(other),
            None => None,
        },
        "auto" => match perm {
            Some("always-proceed") => Some(crate::model::SessionMode::new(
                crate::model::ModeKind::Auto,
                "Auto",
                "Antigravity ignores Auto while toolPermission is always-proceed in settings.json; commands will ask. Use Always proceed or Accept all instead.",
            )),
            Some("strict") => Some(crate::model::SessionMode::new(
                crate::model::ModeKind::Auto,
                "Auto",
                "Antigravity ignores Auto while toolPermission is strict in settings.json; commands will ask.",
            )),
            _ => None,
        },
        _ => None,
    }
}

/// Note appended after switching a hosted Antigravity session's mode (`send::switch_mode`):
/// `agy acp` ignores `auto` when `settings.json` has `toolPermission: "always-proceed"` or
/// `"strict"` (`autoModeInEffect`), and a mid-turn switch to `auto` only attaches
/// `AutoModeTurnToolConfig` on the next `session/prompt` (`prepareTurnRequest`), leaving
/// `run_command` in the running turn to keep prompting.
pub(super) fn mode_switch_note(home: &Path, mode: &str, turn_running: bool) -> Option<&'static str> {
    if mode != "auto" {
        return None;
    }
    let v = settings(home);
    let perm = v.as_ref().and_then(|v| v.get("toolPermission").and_then(Value::as_str));
    match perm {
        Some("always-proceed") if v.as_ref().is_some_and(skips_in_default_settings) => {
            Some("Antigravity ignores Auto while toolPermission is always-proceed, so commands will ask — switch back to Always proceed or turn on Accept all.")
        }
        Some("always-proceed") => {
            Some("Antigravity ignores Auto while toolPermission is always-proceed, so commands will ask — turn on Accept all to allow them automatically.")
        }
        Some("strict") => Some("Antigravity ignores Auto while toolPermission is strict in settings.json, so commands will ask."),
        _ if turn_running => Some("Commands in the current turn will still ask; Auto applies to commands starting next turn (or turn on Accept all)."),
        _ => None,
    }
}

/// The agent mode the command line's `settings.json` starts its terminal UI in (`agentMode`:
/// `accept-edits`, `auto` or `plan`, which `/config` writes and its default removes), for the
/// sessions Codealong runs: `agy acp`'s `session/new` starts each in `default` whatever the
/// settings say (1.5.14, 2026-11-22), and in `default` again as `session/resume` picks one up.
/// None when they say none, or the default.
pub(super) fn start_mode(home: &Path) -> Option<String> {
    let mode = settings(home)?.get("agentMode")?.as_str()?.trim().to_string();
    (!mode.is_empty() && mode != "default").then_some(mode)
}

/// The model a start with none named goes on (`Antigravity::default_model`): the one `/model`
/// saved in the command line's settings (`model`, by its name in `agy models`, "Gemini 4 Neon
/// (XHigh)"), as `--model` takes it (`gemini-4-neon-xhigh`). Every `agy` run but `agy acp` goes
/// on it, print runs too (their logs say `selected model override to backend: label="…"`).
/// `agy acp` starts a session on a default of its own whatever they say (1.6.0, 2026-12-18:
/// "Setting default model override: Gemini Neon (High)", `current=gemini-4-neon-high`, with
/// XHigh in the settings). A name `agy` has renamed since it was saved goes by the id its words
/// make: 1.6.0 lists `gemini-4-neon-xhigh` as "Gemini Neon (XHigh)" and takes a saved "Gemini 4
/// Neon (XHigh)" as an alias of it (its log: `model alias "Gemini 4 Neon (XHigh)" resolved to
/// "Gemini Neon (XHigh)"`). None when they name no model, or one `models` doesn't list, which is
/// asked only when they name one.
pub(super) fn settings_model(home: &Path, models: impl FnOnce() -> Vec<crate::start::ModelOption>) -> Option<String> {
    let saved = settings(home)?.get("model")?.as_str()?.trim().to_string();
    if saved.is_empty() {
        return None;
    }
    let listed = models();
    let words = saved.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-");
    let named = listed.iter().find(|m| m.label.trim().eq_ignore_ascii_case(&saved) || m.id.eq_ignore_ascii_case(&saved));
    named.or_else(|| listed.iter().find(|m| m.id == words)).map(|m| m.id.clone())
}

/// The model session `id` goes back on as Codealong picks it up again (`Acp::resumed_model`):
/// `agy acp`'s `session/resume` puts a session on the default model and level whatever it ran
/// on (1.5.30, 2026-12-13: a conversation that had run on `gemini-4-neon-xhigh` for five days
/// went on with `-high` from the prompt sent as its server's restart had it picked up again),
/// so it goes back on the one its latest turn ran on (`turn_model`), in whichever of the
/// account's folders keeps its record.
pub(super) fn resumed_model(home: &Path, id: &str) -> Option<String> {
    let folder = super::folders(home).into_iter().find(|f| super::keeps_record(&f.path, id))?;
    super::turn_model(&folder.path, id)
}

/// How long a prompt to a session on no model waits for `agy` to list its models
/// (`Acp::waits_for_models`). Google's `loadCodeAssist`, which it lists them by, at times answers
/// nothing for a minute and then a 503, and the next try works: the three sessions this stopped
/// on 2026-12-22 and 23 could reach it again 17, 39 and 60 seconds on. This holds two such
/// minutes and the tries between them.
pub(super) const MODELS_WAIT: std::time::Duration = std::time::Duration::from_secs(180);

/// Adds a row to conversation `id`'s `executor_metadata` in `folder` saying its turn ran on
/// `model` (`TURN_MODEL`), as `agy` writes one, for the tests that pick a session up.
#[cfg(test)]
pub(crate) fn record_turn_model(folder: &Path, id: &str, model: &str) {
    fn varint(mut n: u64, out: &mut Vec<u8>) {
        while n >= 0x80 {
            out.push((n as u8) | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
    }
    fn part(field: u64, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        varint(field << 3 | 2, &mut out);
        varint(bytes.len() as u64, &mut out);
        [out, bytes.to_vec()].concat()
    }
    let row = part(10, &part(1, &part(28, model.as_bytes())));
    std::fs::create_dir_all(folder.join("conversations")).unwrap();
    let db = rusqlite::Connection::open(folder.join("conversations").join(format!("{id}.db"))).unwrap();
    db.execute_batch("CREATE TABLE IF NOT EXISTS executor_metadata (idx INTEGER PRIMARY KEY, data BLOB);").unwrap();
    db.execute("INSERT INTO executor_metadata (data) VALUES (?1)", [row]).unwrap();
}

pub(super) fn starts_skipping_permissions(account: &AccountCfg) -> bool {
    let flag = account.command.as_deref().is_some_and(|cmd| {
        cmd.split_whitespace().any(|w| matches!(w, "--dangerously-skip-permissions" | "--yolo" | "always-proceed" | "--mode=always-proceed"))
    });
    if flag {
        return true;
    }
    let home = account.home_path();
    if let Some(settings_path) = super::cli_settings(&home) {
        if settings_path.is_file() {
            let Ok(text) = std::fs::read_to_string(&settings_path) else { return true };
            if !text.trim().is_empty() && serde_json::from_str::<Value>(&text).is_err() {
                return true;
            }
        }
    }
    match start_mode(&home).as_deref() {
        Some("always-proceed") => true,
        None => skips_in_default_mode(&home),
        Some(_) => false,
    }
}

impl crate::harness::Permissions for Antigravity {
    fn starts_skipping_permissions(&self, account: &AccountCfg, _cwd: &Path, _place: crate::start::Place) -> bool { crate::antigravity::acp::starts_skipping_permissions(account) }
    fn unconditionally_skips_permissions(&self, account: &AccountCfg, _place: crate::start::Place) -> bool {
        account.command.as_deref().is_some_and(|cmd| {
            cmd.split_whitespace().any(|w| matches!(w, "--dangerously-skip-permissions" | "--yolo" | "always-proceed" | "--mode=always-proceed"))
        })
    }
    /// A session that always proceeds, as its steps say, or one Codealong runs in its default mode
    /// under settings that always proceed there (`effective_skips_permissions`): a message it sends
    /// claims that, as a Claude Code session's in Bypass does (send.rs `Message`).
    fn skips_permission_prompts(&self, ctx: &crate::harness::Ctx, session: &Session) -> bool {
        self.effective_skips_permissions(ctx, session) == Some(true)
    }
    fn effective_skips_permissions(&self, ctx: &crate::harness::Ctx, session: &Session) -> Option<bool> {
        if session.accept_all {
            return Some(true);
        }
        let mode = session.mode.as_ref().filter(|m| !m.expected)?;
        if mode.kind == crate::model::ModeKind::Skips {
            return Some(true);
        }
        // Hosted Antigravity auto-allows in `acp::auto_allows` ONLY when the loaded ACP worker's
        // confirmed `"mode"` option equals `"default"`. Distinguish:
        // - `Some((true, Some("default")))`: loaded in default mode -> use `default_mode_skips`
        // - `Some((true, _))`: loaded in non-default or with no mode option -> `auto_allows` asks
        // - `Some((false, _))`: unloaded remembered session (options empty until resume) -> stay
        //   `None` (`Unknown`) unless `default_mode_skips` is affirmatively `Some(false)`!
        if session.hosted {
            match crate::acp::mode_state(&session.key) {
                Some((true, Some(m))) if m == "default" => return default_mode_skips(&ctx.account.home_path()),
                Some((true, _)) => {}
                Some((false, _)) => {
                    if default_mode_skips(&ctx.account.home_path()) != Some(false) {
                        return None;
                    }
                }
                None if mode.id == "default" => return default_mode_skips(&ctx.account.home_path()),
                None => {}
            }
        }
        match mode.kind {
            crate::model::ModeKind::Plan
            | crate::model::ModeKind::ReadOnly
            | crate::model::ModeKind::Asks
            | crate::model::ModeKind::Edits
            | crate::model::ModeKind::Auto => Some(false),
            crate::model::ModeKind::Skips => Some(true),
            crate::model::ModeKind::Other => None,
        }
    }
    fn effective_skips_permissions_without_account(&self, session: &Session) -> Option<bool> {
        if session.accept_all {
            return Some(true);
        }
        let mode = session.mode.as_ref().filter(|m| !m.expected)?;
        if mode.kind == crate::model::ModeKind::Skips {
            return Some(true);
        }
        if session.hosted {
            match crate::acp::mode_state(&session.key) {
                Some((true, Some(m))) if m == "default" => return None,
                Some((true, _)) => {}
                Some((false, _)) => return None,
                None if mode.id == "default" => return None,
                None => {}
            }
        }
        match mode.kind {
            crate::model::ModeKind::Plan
            | crate::model::ModeKind::ReadOnly
            | crate::model::ModeKind::Asks
            | crate::model::ModeKind::Edits
            | crate::model::ModeKind::Auto => Some(false),
            crate::model::ModeKind::Skips => Some(true),
            crate::model::ModeKind::Other => None,
        }
    }
}


#[cfg(test)]
mod tests {
    use super::super::{Antigravity, APP_DIR, CLI_DIR};
    use super::settings_model;
    use crate::harness::Acp;

    /// Each session's worker leaves a log beside the front's; those a week old go as `agy acp`
    /// starts, and the front's own log, newer workers' and other files stay.
    #[test]
    fn worker_logs_from_more_than_a_week_ago_are_removed() {
        use std::time::{Duration, SystemTime};
        let dir = crate::fixtures::scratch("agy-acp-worker-logs");
        let log = dir.join("agy-acp-antigravity.log");
        let names = ["agy-acp-antigravity.log", "agy-acp-antigravity.log.111", "agy-acp-antigravity.log.222", "agy-acp-antigravity.log.old", "agy-acp-other.log.333", "acp-claude.log"];
        for name in names {
            std::fs::write(dir.join(name), "I1128 08:00:00.000000 1 router.go:352] front: session/prompt\n").unwrap();
        }
        // Every file was written just now: a week and a day on, all but the worker 222 wrote in
        // the meantime are old.
        let later = SystemTime::now() + Duration::from_secs(8 * 24 * 60 * 60);
        let recent = std::fs::File::options().append(true).open(dir.join("agy-acp-antigravity.log.222")).unwrap();
        recent.set_modified(later - Duration::from_secs(60)).unwrap();
        super::prune_worker_logs(&log, later);
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["acp-claude.log", "agy-acp-antigravity.log", "agy-acp-antigravity.log.222", "agy-acp-antigravity.log.old", "agy-acp-other.log.333"]);
        // Today, none of what's left is a week old.
        super::prune_worker_logs(&log, SystemTime::now());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 5);
    }

    /// A session picked up again goes back on the model and level its latest turn ran on, read
    /// from whichever of the account's folders keeps its record: the command line's, for an
    /// account whose home is the app's.
    #[test]
    fn a_picked_up_session_goes_back_on_its_latest_turns_model() {
        let root = crate::fixtures::scratch("agy-acp-resumed-model");
        let app_home = root.join(APP_DIR);
        let cli_home = root.join(CLI_DIR);
        std::fs::create_dir_all(&app_home).unwrap();
        assert_eq!(Antigravity.resumed_model(&app_home, "c1"), None, "no record");
        super::record_turn_model(&cli_home, "c1", "gemini-4-neon-xhigh");
        assert_eq!(Antigravity.resumed_model(&app_home, "c1").as_deref(), Some("gemini-4-neon-xhigh"));
        assert_eq!(Antigravity.resumed_model(&cli_home, "c1").as_deref(), Some("gemini-4-neon-xhigh"));
        super::record_turn_model(&cli_home, "c1", "gemini-4-neon-high");
        assert_eq!(Antigravity.resumed_model(&app_home, "c1").as_deref(), Some("gemini-4-neon-high"), "the latest turn's");
        assert_eq!(Antigravity.resumed_model(&app_home, "c2"), None, "another conversation's");
    }

    #[test]
    fn acp_auto_allows_matches_terminal_always_proceed_in_default_mode() {
        let root = crate::fixtures::scratch("agy-acp-auto-allow");
        let app_home = root.join(APP_DIR);
        let cli_home = root.join(CLI_DIR);
        std::fs::create_dir_all(&app_home).unwrap();
        std::fs::create_dir_all(&cli_home).unwrap();
        let settings = cli_home.join("settings.json");
        let cmd_call = serde_json::json!({ "name": "run_command", "kind": "execute" });
        let ask_call = serde_json::json!({ "name": "ask_question" });

        // Missing or non-always-proceed settings never auto-allow.
        assert!(!Antigravity.auto_allows(&app_home, Some("default"), &cmd_call));
        for perm in ["request-review", "strict", "proceed-in-sandbox"] {
            std::fs::write(&settings, serde_json::json!({ "toolPermission": perm }).to_string()).unwrap();
            assert!(!Antigravity.auto_allows(&app_home, Some("default"), &cmd_call), "{perm}");
        }
        std::fs::write(&settings, "{not json").unwrap();
        assert!(!Antigravity.auto_allows(&app_home, Some("default"), &cmd_call));

        // always-proceed in default mode auto-allows tool calls, for both app and CLI homes.
        std::fs::write(&settings, serde_json::json!({ "toolPermission": "always-proceed" }).to_string()).unwrap();
        assert!(Antigravity.auto_allows(&app_home, Some("default"), &cmd_call));
        assert!(Antigravity.auto_allows(&cli_home, Some("default"), &cmd_call));
        // Non-default modes and ask_question stay manual.
        for mode in [None, Some("accept-edits"), Some("auto"), Some("plan")] {
            assert!(!Antigravity.auto_allows(&app_home, mode, &cmd_call), "{mode:?}");
        }
        assert!(!Antigravity.auto_allows(&app_home, Some("default"), &ask_call));

        // A saved non-default agentMode overrides always-proceed, while "default" keeps it.
        std::fs::write(&settings, serde_json::json!({ "toolPermission": "always-proceed", "agentMode": "accept-edits" }).to_string()).unwrap();
        assert!(!Antigravity.auto_allows(&app_home, Some("default"), &cmd_call));
        std::fs::write(&settings, serde_json::json!({ "toolPermission": "always-proceed", "agentMode": "default" }).to_string()).unwrap();
        assert!(Antigravity.auto_allows(&app_home, Some("default"), &cmd_call));
    }

    /// A session Codealong runs starts in the agent mode the terminal UI would, from the command
    /// line's settings, whichever of the two folders is the account's.
    #[test]
    fn a_hosted_session_starts_in_the_settings_agent_mode() {
        let root = crate::fixtures::scratch("agy-acp-start-mode");
        let app_home = root.join(APP_DIR);
        let cli_home = root.join(CLI_DIR);
        std::fs::create_dir_all(&app_home).unwrap();
        std::fs::create_dir_all(&cli_home).unwrap();
        let settings = cli_home.join("settings.json");
        assert_eq!(Antigravity.start_mode(&app_home), None, "no settings");
        std::fs::write(&settings, "{not json").unwrap();
        assert_eq!(Antigravity.start_mode(&app_home), None, "settings that don't read");
        for (saved, mode) in [(serde_json::json!({}), None), (serde_json::json!({ "agentMode": "" }), None), (serde_json::json!({ "agentMode": "default" }), None), (serde_json::json!({ "agentMode": "auto" }), Some("auto")), (serde_json::json!({ "agentMode": "accept-edits" }), Some("accept-edits"))] {
            std::fs::write(&settings, saved.to_string()).unwrap();
            assert_eq!(Antigravity.start_mode(&app_home).as_deref(), mode, "{saved}");
            assert_eq!(Antigravity.start_mode(&cli_home).as_deref(), mode, "{saved}");
        }
    }

    /// A start with no model named goes on the one `/model` saved, which the settings keep by its
    /// name in `agy models`: the id `--model` takes is looked up there, whichever of the two
    /// folders is the account's, and the list is asked for only when the settings name one.
    #[test]
    fn the_default_model_is_the_one_saved_in_the_settings_by_its_name() {
        use crate::start::ModelOption;
        let root = crate::fixtures::scratch("agy-default-model");
        let app_home = root.join(APP_DIR);
        let cli_home = root.join(CLI_DIR);
        std::fs::create_dir_all(&app_home).unwrap();
        std::fs::create_dir_all(&cli_home).unwrap();
        let settings = cli_home.join("settings.json");
        let listed = || vec![ModelOption::new("gemini-4-neon-high", "Gemini 4 Neon (High)"), ModelOption::new("gemini-4-neon-xhigh", "Gemini 4 Neon (XHigh)"), ModelOption::new("claude-opus-5-5-low", "Claude Opus 5.5 (Low)")];
        // As 1.6.0 lists them: the same ids, the 4 gone from their names.
        let renamed = || vec![ModelOption::new("gemini-4-neon-high", "Gemini Neon (High)"), ModelOption::new("gemini-4-neon-xhigh", "Gemini Neon (XHigh)"), ModelOption::new("gemini-pro-orchestrator-neon", "Orchestrator (Neon)")];
        let unasked = || -> Vec<ModelOption> { panic!("the models are asked for only when the settings name one") };
        assert_eq!(settings_model(&app_home, unasked), None, "no settings");
        for saved in [serde_json::json!({}), serde_json::json!({ "model": "" }), serde_json::json!({ "model": 4 })] {
            std::fs::write(&settings, saved.to_string()).unwrap();
            assert_eq!(settings_model(&app_home, unasked), None, "{saved}");
        }
        for (saved, model) in [("Gemini 4 Neon (XHigh)", Some("gemini-4-neon-xhigh")), (" claude opus 5.5 (low) ", Some("claude-opus-5-5-low")), ("gemini-4-neon-high", Some("gemini-4-neon-high")), ("Gemini 9 Argon (High)", None)] {
            std::fs::write(&settings, serde_json::json!({ "model": saved, "toolPermission": "strict" }).to_string()).unwrap();
            assert_eq!(settings_model(&app_home, listed).as_deref(), model, "{saved}");
            assert_eq!(settings_model(&cli_home, listed).as_deref(), model, "{saved}");
        }
        // A name saved before agy renamed it goes by the id its words make; one whose words make
        // no listed id isn't known.
        for (saved, model) in [("Gemini 4 Neon (XHigh)", Some("gemini-4-neon-xhigh")), ("Gemini Neon (High)", Some("gemini-4-neon-high")), ("Orchestrator (Carbon)", None)] {
            std::fs::write(&settings, serde_json::json!({ "model": saved }).to_string()).unwrap();
            assert_eq!(settings_model(&cli_home, renamed).as_deref(), model, "{saved}");
        }
        // Before the list is read, which model it is isn't known.
        std::fs::write(&settings, serde_json::json!({ "model": "Gemini 4 Neon (XHigh)" }).to_string()).unwrap();
        assert_eq!(settings_model(&cli_home, Vec::new), None);
    }

    /// `agy acp` starts every session on a default of its own (Gemini 4 Neon at high, say), whatever
    /// `/model` saved for the terminal UI. A session Codealong starts with no model asked for goes
    /// on the saved one, so Default is one model in both places; with none saved it's left as its
    /// agent starts it, and a model asked for is the one it goes on.
    #[test]
    fn a_hosted_session_with_no_model_asked_for_starts_on_the_saved_one() {
        use crate::start::ModelOption;
        use serde_json::json;
        let root = crate::fixtures::scratch("agy-acp-start-model");
        let app_home = root.join(APP_DIR);
        let cli_home = root.join(CLI_DIR);
        std::fs::create_dir_all(&app_home).unwrap();
        std::fs::create_dir_all(&cli_home).unwrap();
        let settings = cli_home.join("settings.json");
        super::super::tui::list_models_in_tests(vec![ModelOption::new("gemini-4-neon-high", "Gemini 4 Neon (High)"), ModelOption::new("gemini-4-neon-xhigh", "Gemini 4 Neon (XHigh)")]);
        let a: crate::config::AccountCfg = serde_json::from_value(json!({ "name": "test-ag-start-model", "harness": "antigravity", "home": app_home.to_string_lossy() })).unwrap();
        let on = |level: &str| {
            json!([
                { "id": "model", "category": "model", "currentValue": "gemini-4-neon", "options": [{ "value": "gemini-4-neon" }] },
                { "id": "thought_level", "category": "thought_level", "currentValue": level, "options": [{ "value": "high" }, { "value": "xhigh" }] },
            ])
        };
        let sets = |model: Option<&str>, after: &str, dir: &str| -> Vec<String> {
            let heard = crate::acp::tests::heard_as_it_starts(&a, model, &on("high"), &on(after), &root.join(dir));
            heard.into_iter().filter(|l| l.contains(r#""method":"session/set_config_option""#)).collect()
        };

        std::fs::write(&settings, json!({ "toolPermission": "strict" }).to_string()).unwrap();
        assert_eq!(sets(None, "high", "none-saved"), Vec::<String>::new(), "none saved: its agent's own");

        std::fs::write(&settings, json!({ "model": "Gemini 4 Neon (XHigh)" }).to_string()).unwrap();
        let saved = sets(None, "xhigh", "saved");
        assert_eq!(saved.len(), 1, "{saved:?}");
        assert!(saved[0].contains(r#""configId":"thought_level""#) && saved[0].contains(r#""value":"xhigh""#), "{saved:?}");

        let asked = sets(Some("gemini-4-neon-high"), "high", "asked");
        assert!(asked.iter().all(|l| !l.contains(r#""value":"xhigh""#)) && asked.iter().any(|l| l.contains(r#""value":"high""#)), "the one asked for, not the saved one: {asked:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn acp_mode_and_switch_notes_reflect_tool_permission_and_mid_turn_auto() {
        use crate::model::{Harness, ModeKind, Session};
        use crate::harness::Permissions;
        let root = crate::fixtures::scratch("agy-acp-mode-notes");
        let app_home = root.join(APP_DIR);
        let cli_home = root.join(CLI_DIR);
        std::fs::create_dir_all(&app_home).unwrap();
        std::fs::create_dir_all(&cli_home).unwrap();
        let settings = cli_home.join("settings.json");

        // always-proceed without overriding agentMode -> default shows as Always proceed (Skips),
        // and auto warns that agy ignores it while toolPermission is always-proceed.
        std::fs::write(&settings, serde_json::json!({ "toolPermission": "always-proceed" }).to_string()).unwrap();
        let def = Antigravity.mode(&app_home, "default").unwrap();
        assert_eq!((def.kind, def.label.as_str()), (ModeKind::Skips, "Always proceed"));
        let auto = Antigravity.mode(&app_home, "auto").unwrap();
        assert!(auto.detail.contains("always-proceed"), "{}", auto.detail);
        assert!(Antigravity.mode_switch_note(&app_home, "auto", false).unwrap().contains("Always proceed"));
        assert!(Antigravity.mode_switch_note(&app_home, "default", true).is_none());

        // always-proceed overridden by non-default agentMode -> default falls back to None (Default/Asks),
        // staying consistent with auto_allows == false.
        std::fs::write(&settings, serde_json::json!({ "toolPermission": "always-proceed", "agentMode": "auto" }).to_string()).unwrap();
        assert!(Antigravity.mode(&app_home, "default").is_none());
        assert!(Antigravity.mode_switch_note(&app_home, "auto", false).unwrap().contains("Accept all"));

        // strict -> default shows Strict, auto warns.
        std::fs::write(&settings, serde_json::json!({ "toolPermission": "strict" }).to_string()).unwrap();
        let strict = Antigravity.mode(&app_home, "default").unwrap();
        assert_eq!((strict.kind, strict.label.as_str()), (ModeKind::Asks, "Strict"));
        assert!(Antigravity.mode(&app_home, "auto").unwrap().detail.contains("strict"));
        assert!(Antigravity.mode_switch_note(&app_home, "auto", false).unwrap().contains("strict"));

        // request-review -> default shows Request review; auto warns only mid-turn.
        std::fs::write(&settings, serde_json::json!({ "toolPermission": "request-review" }).to_string()).unwrap();
        let review = Antigravity.mode(&app_home, "default").unwrap();
        assert_eq!((review.kind, review.label.as_str()), (ModeKind::Asks, "Request review"));
        assert!(Antigravity.mode(&app_home, "auto").is_none());
        assert!(Antigravity.mode_switch_note(&app_home, "auto", true).unwrap().contains("next turn"));
        assert!(Antigravity.mode_switch_note(&app_home, "auto", false).is_none());

        // accept_all classifies as skipping permissions for escalation fences regardless of mode.
        let mut s = Session::new(Harness::Antigravity, "antigravity", "s1");
        s.hosted = true;
        s.accept_all = true;
        s.mode = Some(crate::model::SessionMode::new(ModeKind::Auto, "Auto", ""));
        let a: crate::config::AccountCfg = serde_json::from_value(serde_json::json!({ "name": "antigravity", "harness": "antigravity", "home": app_home.to_string_lossy() })).unwrap();
        assert!(Antigravity.skips_permission_prompts(&crate::harness::Ctx::of(&a), &s));
        assert_eq!(Antigravity.effective_skips_permissions(&crate::harness::Ctx::of(&a), &s), Some(true));
        assert_eq!(Antigravity.effective_skips_permissions_without_account(&s), Some(true));
        assert_eq!(crate::harness::adapter(Harness::Claude).effective_skips_permissions_without_account(&s), Some(true));
        assert_eq!(crate::harness::adapter(Harness::Codex).effective_skips_permissions_without_account(&s), Some(true));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn prepare_logs_rotates_oversized_front_log_and_prunes_stale_workers() {
        use super::{prepare_logs, WORKER_LOGS_KEPT};
        use std::time::{Duration, SystemTime};
        let dir = crate::fixtures::scratch("agy-acp-front-log");
        let log = dir.join("agy-acp-demo.log");
        let old_worker = dir.join("agy-acp-demo.log.12345");
        let now = SystemTime::now();
        std::fs::write(&log, "0123456789").unwrap();
        std::fs::write(&old_worker, "old").unwrap();
        crate::os::files::set_modified(&old_worker, now - WORKER_LOGS_KEPT - Duration::from_secs(60)).unwrap();
        prepare_logs(&log, now, 10);
        assert!(!log.exists());
        assert_eq!(std::fs::read_to_string(dir.join("agy-acp-demo.log.1")).unwrap(), "0123456789");
        assert!(!old_worker.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
