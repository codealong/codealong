//! The permission mode a Claude Code session runs in, as its files have it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::Value;

use super::registry::RegistryEntry;
use crate::model::{ModeKind, SessionMode};
use crate::util::scan_lines_back;
use super::{live_mode, ClaudeCode};
use super::registry::session_entry;
use crate::config::AccountCfg;

/// How far back a transcript is read for the mode its latest prompt went in.
const MODE_SCAN: u64 = 8 * 1024 * 1024;

/// The permission mode a live session runs in, as its files have it: a Claude app session's is
/// in the app's record of it (`hostSessionId` names it), where the app keeps the mode you pick;
/// otherwise it's the mode its latest prompt went in, which its transcript writes on that line.
pub(super) fn permission_mode(registry: Option<&RegistryEntry>, transcripts: &[PathBuf]) -> Option<String> {
    let app = registry.and_then(|r| r.host_session.as_deref());
    if let Some(mode) = app.and_then(|id| super::app::permission_mode(&super::app::records_dir(), id)) {
        return Some(mode);
    }
    let path = transcripts.first()?;
    let end = std::fs::metadata(path).ok()?.len();
    let mut mode = None;
    scan_lines_back(path, end.saturating_sub(MODE_SCAN), end, |line| {
        mode = line_mode(line);
        mode.is_some()
    });
    mode
}

/// The mode a session starts in, for one whose files say none yet: Claude Code writes its
/// transcript only with the first prompt, a second or so after the session is in its registry,
/// and a message Codealong sends a session it has just started goes before that. Without it, a
/// meeting's brief claimed no mode and a session that skips prompts held it for you (2.1.323,
/// 2026-11-13: held 0.3 s before the transcript was made). As 2.1.323's code decides it: the
/// first of `--dangerously-skip-permissions`, `--permission-mode` and the settings' `defaultMode`
/// that isn't a Bypass settings turn off; none where nothing says. A default of Bypass or Auto
/// counts only where the account's or the managed settings say it themselves ("only
/// policy/user/flag settings may grant bypass mode (projectSettings and localSettings are
/// repo-controllable)"), else it starts in Manual. `args` are what it was started with
/// (`started_in`; a background job's process is a spare's, which names no mode), `home` the
/// account's folder and `cwd` the session's.
/// Whether starting a session under `home` in `cwd` with `args` starts skipping permission
/// prompts, or can't be determined because a settings file exists and fails to parse.
pub(super) fn starts_skipping_permissions(home: &Path, cwd: &Path, args: &[&str]) -> bool {
    let unreadable = settings_files(home, cwd).iter().any(|p| {
        p.is_file() && std::fs::read(p).ok().is_some_and(|b| !b.iter().all(u8::is_ascii_whitespace) && serde_json::from_slice::<Value>(&b).is_err())
    });
    unreadable || starting_mode(home, cwd, args).as_deref() == Some("bypassPermissions")
}

pub(super) fn starting_mode(home: &Path, cwd: &Path, args: &[&str]) -> Option<String> {
    starting_by(&offers(&settings_files(home, cwd), &super::trust::state_file(home)), args)
}

fn starting_by(offers: &Offers, args: &[&str]) -> Option<String> {
    let started = started_in(args);
    let default = offers.default_mode.clone().map(|m| match m.as_str() {
        "bypassPermissions" | "auto" if !offers.default_granted => "default".to_string(),
        _ => m,
    });
    let skips = started.skips.then(|| "bypassPermissions".to_string());
    skips.into_iter().chain(started.mode).chain(default).find(|m| m != "bypassPermissions" || !offers.no_bypass)
}

/// A mode as Claude Code writes it (`permissionMode`), named as its own terminal and the Claude
/// app name it (2.1.296's table of modes: `default` is Manual, and `manual` is taken for it),
/// Bypass Permissions shortened to Bypass for the line under the reply box. None for a mode it
/// didn't have then.
pub fn session_mode(raw: &str) -> Option<SessionMode> {
    let (kind, label, detail) = match raw {
        "default" | "manual" => (ModeKind::Asks, "Manual", "Asks before it edits files or runs commands that do more than look."),
        "plan" => (ModeKind::Plan, "Plan", "Plans without changing anything, until you take the plan."),
        "acceptEdits" => (ModeKind::Edits, "Accept edits", "Edits files without asking, and asks before other commands."),
        "auto" => (ModeKind::Auto, "Auto", "A classifier allows what looks safe and asks you about the rest."),
        "dontAsk" => (ModeKind::Other, "Don't Ask", "Does only what its settings allow, and refuses the rest without asking."),
        "bypassPermissions" => (ModeKind::Skips, "Bypass", "Bypasses permissions: does everything without asking."),
        _ => return None,
    };
    Some(SessionMode::new(kind, label, detail))
}

/// The modes Shift+Tab steps a terminal session through, in Claude Code's order, each with its
/// id (2.1.308's `y8t`, checked in a terminal on 2026-10-22: Auto, Manual, Accept edits, Plan
/// and Auto again): Manual, Accept edits and Plan, then Bypass where the session offers it, then
/// Auto where it does, and round to Manual. Don't Ask steps to Manual. Claude Code writes the
/// mode it's switched to only with the next prompt, so what a press leads to is worked out from
/// this (cycle.rs). `recorded` is the mode its record says it's in, `args` what it was started
/// with (`started_in`), `home` the account's folder and `cwd` the session's.
pub fn cycled_modes(home: &Path, cwd: &Path, recorded: Option<&str>, args: &[&str]) -> Vec<SessionMode> {
    cycled_by(&offers(&settings_files(home, cwd), &super::trust::state_file(home)), recorded, args)
}

/// `cycled_modes` by what its settings say (`offers`).
fn cycled_by(offers: &Offers, recorded: Option<&str>, args: &[&str]) -> Vec<SessionMode> {
    let started = started_in(args);
    let starts = started.mode.as_deref().or(offers.default_mode.as_deref());
    // Offered to a session that started bypassing, or was let to (`isBypassPermissionsModeAvailable`).
    let bypass = !offers.no_bypass && (started.skips || starts == Some("bypassPermissions") || started.may_bypass || recorded == Some("bypassPermissions"));
    // Offered unless settings or Anthropic's flag turn it off (`q_`, whose default is on), or
    // the flag leaves it to an opt-in this session shows it took. Whether the model takes it
    // isn't known here.
    let auto = !offers.no_auto && match offers.auto_flag.as_deref() {
        Some("disabled") => false,
        Some("opt-in") => starts == Some("auto") || recorded == Some("auto"),
        _ => true,
    };
    let ids = ["default", "acceptEdits", "plan"].into_iter().chain(bypass.then_some("bypassPermissions")).chain(auto.then_some("auto"));
    ids.filter_map(|id| session_mode(id).map(|m| m.with_id(id))).collect()
}

/// The modes one of `account`'s sessions can go on in by `--permission-mode`, in a terminal or as a
/// background job, in claude-agent-acp's order. Without it, one that was in Plan goes on in Plan,
/// and any other in the mode the account's sessions start in, whatever it ran in: one that ran in
/// Bypass, Accept edits or Auto came back in `defaultMode`, one in Plan in Plan (2.1.358 in tmux
/// and as a job, 2027-01-01). A repo's own `defaultMode` isn't looked at: an account's list is the
/// same for all its sessions. An account whose command names a mode has them all go on in that one,
/// Plan or not, and there are none for one whose command skips permissions, which wins over the
/// flag wherever it comes.
pub(super) fn resume_modes(account: &AccountCfg) -> Option<codealong_peer::api::ResumeModes> {
    resume_by(&account_offers(account), &words(account.command()))
}

/// The modes claude-agent-acp lists for `account`'s sessions, as its settings have them: it's run
/// without the account's command.
pub(super) fn agent_modes(account: &AccountCfg) -> Vec<SessionMode> {
    resume_by(&account_offers(account), &[]).map(|m| m.offered).unwrap_or_default()
}

fn account_offers(account: &AccountCfg) -> Offers {
    let home = account.home_path();
    offers(&settings_files(&home, &home), &super::trust::state_file(&home))
}

fn resume_by(offers: &Offers, args: &[&str]) -> Option<codealong_peer::api::ResumeModes> {
    let started = started_in(args);
    if started.skips {
        return None;
    }
    let auto = !offers.no_auto && offers.auto_flag.as_deref() != Some("disabled");
    let ids = ["default", "acceptEdits", "plan"].into_iter().chain(auto.then_some("auto")).chain((!offers.no_bypass).then_some("bypassPermissions"));
    let starts = starting_by(offers, args).unwrap_or_else(|| "default".into());
    Some(codealong_peer::api::ResumeModes {
        offered: ids.filter_map(|id| session_mode(id).map(|m| m.with_id(id))).collect(),
        kept: if started.mode.is_some() { Vec::new() } else { vec!["plan".into()] },
        otherwise: Some(mode_id(&starts).to_string()),
    })
}

/// The id `cycled_modes` gives a mode as Claude Code writes it: Manual is written `manual` too.
pub fn mode_id(raw: &str) -> &str {
    if raw == "manual" {
        "default"
    } else {
        raw
    }
}

/// What a session was started with says of its modes: `--permission-mode`, and whether
/// `--dangerously-skip-permissions` started it bypassing (`skips`, which wins over the mode
/// wherever it comes) or `--allow-dangerously-skip-permissions` let it. `args` are a background
/// job's arguments as its service keeps them, each whole (registry.rs `launched_with`), or a
/// process's command line split at its spaces (`words`). Nothing after `--` is read; before it,
/// a prompt given without one is an argument, which only one of these flags alone matches, but
/// in `ps`'s line its words can't be told from arguments, so one of them there counts too.
#[derive(Debug, Default, PartialEq)]
struct Started {
    mode: Option<String>,
    skips: bool,
    may_bypass: bool,
}

fn started_in(args: &[&str]) -> Started {
    let mut out = Started::default();
    let mut words = args.iter().copied();
    while let Some(w) = words.next() {
        match w.split_once('=') {
            Some(("--permission-mode", mode)) => out.mode = Some(mode.to_string()),
            _ if w == "--permission-mode" => out.mode = words.next().map(str::to_string),
            _ if w == "--dangerously-skip-permissions" => out.skips = true,
            _ if w == "--allow-dangerously-skip-permissions" => out.may_bypass = true,
            // The rest is the prompt, as a background start's always is.
            _ if w == "--" => break,
            _ => {}
        }
    }
    out
}

/// A process's command line as `started_in` reads it, split at its spaces.
pub(super) fn words(command: &str) -> Vec<&str> {
    command.split_whitespace().collect()
}

/// What Claude Code's settings and the flags it keeps in its state file say of the modes it
/// offers (2.1.308's code): one file's (`file_offers`), or all of a session's (`offers`).
#[derive(Debug, Clone, Default, PartialEq)]
struct Offers {
    /// `permissions.defaultMode`: the mode a session starts in without `--permission-mode`.
    default_mode: Option<String>,
    /// Whether the account's or the managed settings say that default themselves, which a
    /// default of Bypass or Auto needs (`starting_by`).
    default_granted: bool,
    /// `permissions.disableBypassPermissionsMode: "disable"`.
    no_bypass: bool,
    /// `disableAutoMode: "disable"`, at the top or under `permissions`.
    no_auto: bool,
    /// `cachedGrowthBookFeatures.tengu_auto_mode_config.enabled`, in the state file: `enabled`,
    /// `disabled` or `opt-in`, `enabled` where it's missing, as Claude Code takes it.
    auto_flag: Option<String>,
}

/// What a session is offered by its settings files (`settings_files`), lowest first, any of
/// which can turn a mode off and the highest of which says the mode it starts in, and by its
/// account's state file.
fn offers(settings: &[PathBuf], state: &Path) -> Offers {
    let files: Vec<Offers> = settings.iter().map(|f| file_offers(f)).collect();
    let default_mode = files.iter().rev().find_map(|f| f.default_mode.clone());
    // The account's are the first of `settings_files`, the managed ones the last.
    let default_granted = default_mode.is_some() && [files.first(), files.last()].into_iter().flatten().any(|f| f.default_mode == default_mode);
    Offers {
        default_mode,
        default_granted,
        no_bypass: files.iter().any(|f| f.no_bypass),
        no_auto: files.iter().any(|f| f.no_auto),
        auto_flag: file_offers(state).auto_flag,
    }
}

/// The files Claude Code takes settings from that Codealong reads, lowest first as it ranks
/// them: the account's, the repo's, the repo's local ones, and the managed ones over all
/// (2.1.308's code). Not read: what an organization hands down from Anthropic's servers or as a
/// macOS profile, the managed drop-in folder, and `--settings`.
pub(super) fn settings_files(home: &Path, cwd: &Path) -> [PathBuf; 4] {
    let managed = match crate::os::current() {
        crate::os::Os::MacOs => "/Library/Application Support/ClaudeCode",
        crate::os::Os::Linux => "/etc/claude-code",
        // As Claude Code 2.1.323 names it on Windows.
        crate::os::Os::Windows => r"C:\Program Files\ClaudeCode",
    };
    [home.join("settings.json"), cwd.join(".claude/settings.json"), cwd.join(".claude/settings.local.json"), Path::new(managed).join("managed-settings.json")]
}

/// The channel an account's own copy of Claude Code updates from (`autoUpdatesChannel`): `stable`,
/// about a week behind, where its settings or the managed ones over them say so, else `latest`.
pub(super) fn update_channel(home: &Path) -> &'static str {
    let [own, _, _, managed] = settings_files(home, home);
    channel_in(&own, &managed)
}

/// `update_channel`, from the account's settings file and the managed one.
fn channel_in(own: &Path, managed: &Path) -> &'static str {
    let said = |file: &Path| serde_json::from_slice::<Value>(&std::fs::read(file).ok()?).ok()?.get("autoUpdatesChannel")?.as_str().map(str::to_string);
    if said(managed).or_else(|| said(own)).as_deref() == Some("stable") { "stable" } else { "latest" }
}

/// What says the newest version on `channel`: for its own installer's copy, the page the installer
/// and `claude update` read (2.1.358). npm has a tag a channel, and Homebrew a cask.
pub(super) fn newest_on(channel: &str, install: &crate::cliversion::Install) -> crate::cliversion::Newest {
    install.listed(channel).unwrap_or_else(|| crate::cliversion::Newest::Text(format!("https://downloads.claude.ai/claude-code-releases/{channel}")))
}

/// A file's `Offers`, read again only when it changed: the state file is tens of kilobytes, and
/// this is asked of each running session whenever the board is put together.
fn file_offers(path: &Path) -> Offers {
    type Stamp = Option<(std::time::SystemTime, u64)>;
    static KEPT: Mutex<Option<HashMap<PathBuf, (Stamp, Offers)>>> = Mutex::new(None);
    let stamp: Stamp = std::fs::metadata(path).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let kept = kept.get_or_insert_with(HashMap::new);
    if let Some((at, offers)) = kept.get(path) {
        if *at == stamp {
            return offers.clone();
        }
    }
    let read = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or(Value::Null);
    let offers = offers_in(&read);
    kept.insert(path.to_path_buf(), (stamp, offers.clone()));
    offers
}

fn offers_in(file: &Value) -> Offers {
    let said = |path: &str| file.pointer(path).and_then(Value::as_str).map(str::to_string);
    Offers {
        default_mode: said("/permissions/defaultMode"),
        no_bypass: said("/permissions/disableBypassPermissionsMode").as_deref() == Some("disable"),
        no_auto: ["/disableAutoMode", "/permissions/disableAutoMode"].iter().any(|p| said(p).as_deref() == Some("disable")),
        auto_flag: said("/cachedGrowthBookFeatures/tengu_auto_mode_config/enabled"),
        // Which file says it is for `offers`.
        default_granted: false,
    }
}

/// A transcript line's own `permissionMode`. A quote inside a string is escaped, so the key
/// unescaped is never something a tool read or printed.
fn line_mode(line: &str) -> Option<String> {
    if !line.contains("\"permissionMode\":\"") {
        return None;
    }
    serde_json::from_str::<Value>(line).ok()?.get("permissionMode")?.as_str().map(str::to_string)
}

impl crate::harness::Permissions for ClaudeCode {
    fn skips_permission_prompts(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> bool {
        if s.accept_all {
            return true;
        }
        // Switched with Shift+Tab, what it's in is only what the keys should have led to until its
        // next prompt says: no ground to claim Bypass on.
        if s.mode.as_ref().is_some_and(|m| m.expected) {
            return false;
        }
        let registry = session_entry(&ctx.account.home_path(), s);
        registry.is_some() && live_mode(ctx.account, s, registry.as_ref()).as_deref() == Some("bypassPermissions")
    }

    fn starts_skipping_permissions(&self, account: &AccountCfg, cwd: &Path, _place: crate::start::Place) -> bool {
        crate::claude::mode::starts_skipping_permissions(&account.home_path(), cwd, &words(account.command.as_deref().unwrap_or("")))
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_mode_the_latest_prompt_went_in() {
        let dir = crate::fixtures::scratch("mode");
        let t = dir.join("s.jsonl");
        let lines = [
            r#"{"type":"user","permissionMode":"default","message":{"role":"user","content":"one"}}"#,
            r#"{"type":"user","permissionMode":"bypassPermissions","message":{"role":"user","content":"two"}}"#,
            // A tool's output that has the key in it is a string, its quotes escaped.
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"\"permissionMode\":\"default\""}]}}"#,
        ];
        std::fs::write(&t, lines.join("\n") + "\n").unwrap();
        assert_eq!(permission_mode(None, std::slice::from_ref(&t)).as_deref(), Some("bypassPermissions"));
        assert_eq!(line_mode(lines[2]), None);
        assert_eq!(permission_mode(None, &[]), None);
    }

    /// What a resumed session is put in, and goes on in unasked: the account's default, except that
    /// one in Plan stays in Plan.
    #[test]
    fn a_resumed_session_takes_a_mode_and_has_one_without() {
        let auto = Offers { default_mode: Some("auto".into()), default_granted: true, ..Default::default() };
        let m = resume_by(&auto, &words("claude")).unwrap();
        assert_eq!(m.offered.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["default", "acceptEdits", "plan", "auto", "bypassPermissions"]);
        let goes_on = |m: &codealong_peer::api::ResumeModes, ran: &str| m.goes_on_in(session_mode(ran).as_ref()).map(|m| m.id.clone());
        assert_eq!(["bypassPermissions", "acceptEdits", "plan"].map(|ran| goes_on(&m, ran).unwrap()), ["auto", "auto", "plan"]);
        let none = resume_by(&Offers::default(), &[]).unwrap();
        assert_eq!(goes_on(&none, "bypassPermissions").as_deref(), Some("default"));
        // Turned off by its settings, or said by the account's own command.
        let off = resume_by(&Offers { no_auto: true, no_bypass: true, ..auto.clone() }, &[]).unwrap();
        assert_eq!(off.offered.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["default", "acceptEdits", "plan"]);
        let named = resume_by(&auto, &words("claude --permission-mode acceptEdits")).unwrap();
        assert_eq!(["default", "plan"].map(|ran| goes_on(&named, ran).unwrap()), ["acceptEdits", "acceptEdits"], "it wins over Plan too");
        assert!(resume_by(&auto, &words("claude --dangerously-skip-permissions")).is_none(), "it wins over a mode asked for");
    }

    #[test]
    fn steps_through_the_modes_its_session_offers_in_claude_codes_order() {
        let dir = crate::fixtures::scratch("cycled");
        // The account's, the repo's, its local ones and the managed ones, and the state file:
        // scratch files all, not this Mac's.
        let files: Vec<PathBuf> = ["account.json", "repo.json", "local.json", "managed.json"].iter().map(|f| dir.join(f)).collect();
        let state = dir.join("state.json");
        let set = |i: usize, text: &str| std::fs::write(&files[i], text).unwrap();
        let ids = |recorded: Option<&str>, command: Option<&str>| cycled_by(&offers(&files, &state), recorded, &words(command.unwrap_or_default())).into_iter().map(|m| m.id).collect::<Vec<_>>();
        // Nothing set: Auto is on by Anthropic's default, and nothing started it bypassing.
        assert_eq!(ids(Some("default"), Some("claude --session-id 1 hi")), ["default", "acceptEdits", "plan", "auto"]);
        // Started bypassing, or let to: Bypass before Auto.
        assert_eq!(ids(Some("acceptEdits"), Some("claude --dangerously-skip-permissions")), ["default", "acceptEdits", "plan", "bypassPermissions", "auto"]);
        assert_eq!(ids(None, Some("claude --allow-dangerously-skip-permissions --resume x")), ["default", "acceptEdits", "plan", "bypassPermissions", "auto"]);
        assert_eq!(ids(None, Some("claude --permission-mode=bypassPermissions")).len(), 5);
        assert_eq!(ids(Some("bypassPermissions"), None).len(), 5, "it's in it, so it was offered");
        // Settings that turn them off, and a default mode that starts it bypassing.
        set(0, r#"{"permissions":{"defaultMode":"bypassPermissions","disableAutoMode":"disable"}}"#);
        assert_eq!(ids(Some("default"), None), ["default", "acceptEdits", "plan", "bypassPermissions"]);
        assert_eq!(ids(None, Some("claude --permission-mode plan")), ["default", "acceptEdits", "plan"], "the flag wins over the default");
        set(0, r#"{"permissions":{"disableBypassPermissionsMode":"disable"}}"#);
        assert_eq!(ids(None, Some("claude --dangerously-skip-permissions")), ["default", "acceptEdits", "plan", "auto"]);
        // Anthropic's flag, as the state file keeps it.
        set(0, "{}");
        std::fs::write(&state, r#"{"cachedGrowthBookFeatures":{"tengu_auto_mode_config":{"enabled":"opt-in"}}}"#).unwrap();
        assert_eq!(ids(Some("plan"), None), ["default", "acceptEdits", "plan"]);
        assert_eq!(ids(Some("auto"), None), ["default", "acceptEdits", "plan", "auto"], "one in Auto took the opt-in");
        std::fs::write(&state, r#"{"cachedGrowthBookFeatures":{"tengu_auto_mode_config":{"enabled":"disabled"}}}"#).unwrap();
        assert_eq!(ids(Some("auto"), None).len(), 3);
        std::fs::write(&state, "{}").unwrap();
        // The repo's own settings, the local ones over the shared, and the managed ones over all;
        // any file turns a mode off.
        set(1, r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#);
        assert_eq!(ids(Some("default"), None).len(), 5);
        set(2, r#"{"permissions":{"defaultMode":"acceptEdits"}}"#);
        assert_eq!(ids(Some("default"), None).len(), 4, "the local default doesn't bypass");
        set(3, r#"{"disableAutoMode":"disable","permissions":{"defaultMode":"bypassPermissions"}}"#);
        assert_eq!(ids(Some("default"), None), ["default", "acceptEdits", "plan", "bypassPermissions"]);
        set(3, r#"{"permissions":{"disableBypassPermissionsMode":"disable","defaultMode":"bypassPermissions"}}"#);
        assert_eq!(ids(Some("bypassPermissions"), None), ["default", "acceptEdits", "plan", "auto"]);
        assert_eq!(cycled_by(&offers(&files, &state), Some("auto"), &[])[3].label, "Auto");
        // The mode one starts in, before its transcript says: the flags over the settings, the
        // skip over the mode, and no Bypass where it's turned off.
        let starts = |command: &str| starting_by(&offers(&files, &state), &words(command));
        assert_eq!(starts("claude bg-spare --bg-spare /tmp/s.sock"), None, "the managed default is turned off");
        assert_eq!(starts("claude --permission-mode plan").as_deref(), Some("plan"));
        assert_eq!(starts("claude --dangerously-skip-permissions --permission-mode plan").as_deref(), Some("plan"), "the skip turned off");
        set(3, "{}");
        assert_eq!(starts("claude bg-spare --bg-spare /tmp/s.sock").as_deref(), Some("acceptEdits"), "the local default");
        assert_eq!(starts("claude --permission-mode default --dangerously-skip-permissions").as_deref(), Some("bypassPermissions"), "the skip wins wherever it comes");
        set(2, "{}");
        assert_eq!(starts("claude --session-id 1 hi").as_deref(), Some("default"), "a repo's own Bypass is ignored");
        set(0, r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#);
        assert_eq!(starts("claude --session-id 1 hi").as_deref(), Some("bypassPermissions"), "the account's grants it");
        assert_eq!(starts("claude --permission-mode=default").as_deref(), Some("default"));
        assert_eq!(starts("claude --permission-mode plan -- Explain --permission-mode default").as_deref(), Some("plan"), "the prompt's words aren't flags");
        set(1, r#"{"permissions":{"defaultMode":"auto"}}"#);
        assert_eq!(starts("claude --session-id 1 hi").as_deref(), Some("default"), "nor a repo's own Auto");
        set(3, r#"{"permissions":{"defaultMode":"auto"}}"#);
        assert_eq!(starts("claude --session-id 1 hi").as_deref(), Some("auto"), "the managed ones grant it");
        for i in 0..4 {
            set(i, "{}");
        }
        assert_eq!(starts("claude --session-id 1 hi"), None, "nothing says");
        assert_eq!(starts("claude --dangerously-skip-permissions").as_deref(), Some("bypassPermissions"));
        // Where Claude Code looks for them.
        let (home, repo) = (Path::new("/h/.claude2"), Path::new("/r/app"));
        assert_eq!(settings_files(home, repo)[..3], [home.join("settings.json"), repo.join(".claude/settings.json"), repo.join(".claude/settings.local.json")]);
        crate::os::as_if(crate::os::Os::MacOs, || assert_eq!(settings_files(home, repo)[3], Path::new("/Library/Application Support/ClaudeCode/managed-settings.json")));
        crate::os::as_if(crate::os::Os::Linux, || assert_eq!(settings_files(home, repo)[3], Path::new("/etc/claude-code/managed-settings.json")));
        assert_eq!(mode_id("manual"), "default");
        assert_eq!(started_in(&words("claude --permission-mode")), Started::default());
        // A job's arguments as its service keeps them, a prompt given without `--` whole among
        // them: its words aren't flags.
        let job = ["--session-id", "1", "--permission-mode", "plan", "Explain --allow-dangerously-skip-permissions"];
        assert_eq!(started_in(&job), Started { mode: Some("plan".into()), ..Started::default() });
    }

    #[test]
    fn updates_from_the_channel_its_settings_say_the_managed_ones_first() {
        use crate::cliversion::{Install, Newest};
        let dir = crate::store::test_dir("claude-channel");
        let (own, managed) = (dir.join("settings.json"), dir.join("managed-settings.json"));
        let channel = |said: &str, over: Option<&str>| {
            std::fs::write(&own, said).unwrap();
            match over {
                Some(text) => std::fs::write(&managed, text).unwrap(),
                None => drop(std::fs::remove_file(&managed)),
            }
            channel_in(&own, &managed)
        };
        let (stable, latest) = (r#"{"autoUpdatesChannel":"stable"}"#, r#"{"autoUpdatesChannel":"latest"}"#);
        assert_eq!((channel("{}", None), channel(stable, None), channel(r#"{"autoUpdatesChannel":"rc"}"#, None)), ("latest", "stable", "latest"));
        assert_eq!((channel("{}", Some(stable)), channel(stable, Some(latest)), channel(stable, Some("{}"))), ("stable", "latest", "stable"));
        assert_eq!(newest_on("stable", &Install::Own), Newest::Text("https://downloads.claude.ai/claude-code-releases/stable".into()));
        assert_eq!(newest_on("stable", &Install::Npm("@anthropic-ai/claude-code".into())), Newest::Json("https://registry.npmjs.org/@anthropic-ai/claude-code/stable".into(), "/version"));
        assert_eq!(newest_on("latest", &Install::Cask("claude-code".into())), Newest::Json("https://formulae.brew.sh/api/cask/claude-code.json".into(), "/version"), "its cask says the channel");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_each_mode_as_claude_code_does() {
        let mode = |raw: &str| session_mode(raw).map(|m| (m.kind, m.label));
        assert_eq!(mode("default"), Some((ModeKind::Asks, "Manual".to_string())));
        assert_eq!(mode("manual"), mode("default"));
        assert_eq!(mode("bypassPermissions"), Some((ModeKind::Skips, "Bypass".to_string())));
        assert_eq!(mode("acceptEdits").map(|m| m.0), Some(ModeKind::Edits));
        assert_eq!(mode("plan").map(|m| m.0), Some(ModeKind::Plan));
        assert_eq!(mode("auto").map(|m| m.0), Some(ModeKind::Auto));
        assert_eq!(mode("someday"), None);
    }
}
