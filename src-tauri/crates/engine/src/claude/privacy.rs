//! Local privacy settings for a Claude Code account: `<home>/settings.json` (`env` and
//! `feedbackSurveyRate`), managed policy (`managed-settings.json`), and login shell environment.
//! Verified against Claude Code 2.1.358 and Claude.app (2026-12-28):
//!
//! - `DISABLE_ERROR_REPORTING=1`, `CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY=1` (or
//!   `feedbackSurveyRate: 0`), and `DISABLE_FEEDBACK_COMMAND=1` (alias `DISABLE_BUG_COMMAND`) have
//!   zero functional side effects on coding, Remote Control, or feature flags (`PrivacyLevel::Private`).
//! - `DISABLE_TELEMETRY=1` (or `DO_NOT_TRACK=1`) stops usage metrics AND disables live GrowthBook
//!   feature-flag evaluation, breaking Remote Control and flag-gated commands
//!   (`PrivacyLevel::NoTelemetry`).
//! - `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` (and `CLAUDE_CODE_DISABLE_FEATURE_FLAGS=1`)
//!   also disables auto-updates, Voice mode, remote plugin marketplace downloads, DesignSync, and
//!   built-in `gh api` PR status checks (`PrivacyLevel::Strict`).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::value::RawValue;
use serde_json::Value;

use crate::config::{AccountCfg, PrivacyLevel};
use crate::jsonedit::Node;
use crate::training::{PrivacyCheck, ShellEnv, State};
use crate::util::{tilde, write_whole};

const ENV_ERROR: &str = "DISABLE_ERROR_REPORTING";
const ENV_SURVEY: &str = "CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY";
const ENV_FEEDBACK: &str = "DISABLE_FEEDBACK_COMMAND";
const ENV_BUG_ALIAS: &str = "DISABLE_BUG_COMMAND";
const ENV_TELEMETRY: &str = "DISABLE_TELEMETRY";
const ENV_DNT: &str = "DO_NOT_TRACK";
const ENV_FEATURE_FLAGS: &str = "CLAUDE_CODE_DISABLE_FEATURE_FLAGS";
const ENV_NONESSENTIAL: &str = "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC";

const THIRD_PARTY_PROVIDERS: [&str; 4] = [
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_USE_MANTLE",
];

/// All Claude Code environment variables inspected by `read_local`, fetched once per refresh pass
/// by `training::read_local_all`.
pub const ENV_VARS: &[&str] = &[
    ENV_ERROR,
    ENV_SURVEY,
    ENV_FEEDBACK,
    ENV_BUG_ALIAS,
    ENV_TELEMETRY,
    ENV_DNT,
    ENV_FEATURE_FLAGS,
    ENV_NONESSENTIAL,
    THIRD_PARTY_PROVIDERS[0],
    THIRD_PARTY_PROVIDERS[1],
    THIRD_PARTY_PROVIDERS[2],
    THIRD_PARTY_PROVIDERS[3],
];

const TELEMETRY_SIDE_EFFECT: &str = "In Claude Code, turning off telemetry also disables live feature flags and Remote Control.";
const NONESSENTIAL_SIDE_EFFECT: &str = "Also disables auto-updates, Remote Control, feature flags, Voice mode, remote plugin downloads, and built-in GitHub checks.";

/// Local config files whose changes alter `read_local` for `account`.
pub fn paths(account: &AccountCfg) -> Vec<PathBuf> {
    let home = account.home_path();
    let [own, _, _, managed] = super::mode::settings_files(&home, &home);
    vec![own, managed]
}

/// Reads all local Claude Code privacy checks for `account` using pre-fetched login-shell `shell`.
pub fn read_local(account: &AccountCfg, shell: &ShellEnv) -> Vec<PrivacyCheck> {
    let home = account.home_path();
    let [own, _, _, managed] = super::mode::settings_files(&home, &home);
    read_local_in(&own, &managed, |name| shell.get(name).cloned())
}

/// Applies every fixable local privacy setting required up to `level` in `<home>/settings.json`.
/// Never removes or weakens stricter settings already present.
pub fn fix_local(account: &AccountCfg, level: PrivacyLevel) -> Result<()> {
    let own = account.home_path().join("settings.json");
    fix_local_in(&own, level)
}

fn truthy(raw: &str) -> bool {
    matches!(raw.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Managed,
    Settings,
    Shell,
}

impl Source {
    fn phrase(self, file_label: &str) -> String {
        match self {
            Source::Managed => "Off in managed settings.".to_string(),
            Source::Settings => format!("Off in {file_label}."),
            Source::Shell => format!("Off in your login shell (not in {file_label}; GUI or background sessions may not inherit it)."),
        }
    }
}

struct EnvLookup<'a> {
    own: Option<&'a Value>,
    managed: Option<&'a Value>,
    shell: &'a dyn Fn(&str) -> Option<String>,
}

impl<'a> EnvLookup<'a> {
    fn raw_in(file: Option<&'a Value>, name: &str) -> Option<&'a str> {
        file?.pointer(&format!("/env/{name}")).and_then(Value::as_str)
    }

    fn is_on(&self, name: &str) -> Option<Source> {
        if let Some(v) = Self::raw_in(self.managed, name) {
            return truthy(v).then_some(Source::Managed);
        }
        if let Some(v) = Self::raw_in(self.own, name) {
            return truthy(v).then_some(Source::Settings);
        }
        (self.shell)(name).as_deref().is_some_and(truthy).then_some(Source::Shell)
    }

    fn any_on(&self, names: &[&str]) -> Option<Source> {
        names.iter().find_map(|n| self.is_on(n))
    }

    fn survey_rate_zero(&self) -> Option<Source> {
        let is_zero = |v: &Value| v.get("feedbackSurveyRate").and_then(Value::as_f64).is_some_and(|r| r == 0.0);
        if self.managed.is_some_and(is_zero) {
            return Some(Source::Managed);
        }
        if self.own.is_some_and(is_zero) {
            return Some(Source::Settings);
        }
        None
    }
}

fn read_json_file(path: &Path) -> std::result::Result<Option<Value>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("couldn't read {}: {e}", tilde(path))),
    };
    if text.trim().is_empty() {
        return Ok(None);
    }
    serde_json::from_str::<Value>(&text).map(Some).map_err(|e| format!("{} doesn't parse as JSON: {e}", tilde(path)))
}

pub(crate) fn read_local_in(own_path: &Path, managed_path: &Path, shell: impl Fn(&str) -> Option<String>) -> Vec<PrivacyCheck> {
    let file_label = tilde(own_path);
    let own = match read_json_file(own_path) {
        Ok(v) => v,
        Err(why) => {
            return vec![PrivacyCheck::new("claude-settings", "Local settings", PrivacyLevel::Private, State::Unknown, format!("Couldn't check local privacy settings: {why}.")).local()];
        }
    };
    let managed = read_json_file(managed_path).ok().flatten();
    let env = EnvLookup { own: own.as_ref(), managed: managed.as_ref(), shell: &shell };
    let third_party = env.any_on(&THIRD_PARTY_PROVIDERS).is_some();

    let error_check = match env.any_on(&[ENV_ERROR, ENV_NONESSENTIAL]) {
        Some(src) => PrivacyCheck::new("error-reporting", "Error reporting", PrivacyLevel::Private, State::Off, src.phrase(&file_label)).local(),
        None if third_party => PrivacyCheck::new("error-reporting", "Error reporting", PrivacyLevel::Private, State::Off, "Off automatically for third-party cloud providers.").local(),
        None => PrivacyCheck::new(
            "error-reporting",
            "Error reporting",
            PrivacyLevel::Private,
            State::On,
            format!("Crash and error reporting is on. Sets {ENV_ERROR}=1 in {file_label}."),
        )
        .local()
        .fixable(),
    };

    let survey_src = env.any_on(&[ENV_SURVEY, ENV_TELEMETRY, ENV_DNT, ENV_NONESSENTIAL]).or_else(|| env.survey_rate_zero());
    let survey_check = match survey_src {
        Some(src) => PrivacyCheck::new("feedback-survey", "Feedback surveys", PrivacyLevel::Private, State::Off, src.phrase(&file_label)).local(),
        None => PrivacyCheck::new(
            "feedback-survey",
            "Feedback surveys",
            PrivacyLevel::Private,
            State::On,
            format!("Session quality surveys and transcript-share prompts are on. Sets {ENV_SURVEY}=1 in {file_label}."),
        )
        .local()
        .fixable(),
    };

    let feedback_check = match env.any_on(&[ENV_FEEDBACK, ENV_BUG_ALIAS, ENV_NONESSENTIAL]) {
        Some(src) => PrivacyCheck::new("feedback-command", "Feedback commands", PrivacyLevel::Private, State::Off, src.phrase(&file_label)).local(),
        None => PrivacyCheck::new(
            "feedback-command",
            "Feedback commands",
            PrivacyLevel::Private,
            State::On,
            format!("/feedback, /bug, and /share are enabled. Sets {ENV_FEEDBACK}=1 in {file_label}."),
        )
        .local()
        .fixable(),
    };

    let telemetry_check = match env.any_on(&[ENV_TELEMETRY, ENV_DNT, ENV_NONESSENTIAL]) {
        Some(src) => PrivacyCheck::new("telemetry", "Usage telemetry", PrivacyLevel::NoTelemetry, State::Off, src.phrase(&file_label)).local().side_effect(TELEMETRY_SIDE_EFFECT),
        None => PrivacyCheck::new(
            "telemetry",
            "Usage telemetry",
            PrivacyLevel::NoTelemetry,
            State::On,
            format!("Usage and latency metrics are sent to Anthropic. Sets {ENV_TELEMETRY}=1 in {file_label}."),
        )
        .local()
        .fixable()
        .side_effect(TELEMETRY_SIDE_EFFECT),
    };

    let nonessential_check = match env.is_on(ENV_NONESSENTIAL) {
        Some(src) => PrivacyCheck::new("nonessential-traffic", "Non-essential traffic & feature flags", PrivacyLevel::Strict, State::Off, src.phrase(&file_label))
            .local()
            .side_effect(NONESSENTIAL_SIDE_EFFECT),
        None => PrivacyCheck::new(
            "nonessential-traffic",
            "Non-essential traffic & feature flags",
            PrivacyLevel::Strict,
            State::On,
            format!("Background traffic (feature flags, auto-updates, release notes) is on. Sets {ENV_NONESSENTIAL}=1 and {ENV_FEATURE_FLAGS}=1 in {file_label}."),
        )
        .local()
        .fixable()
        .side_effect(NONESSENTIAL_SIDE_EFFECT),
    };

    vec![error_check, survey_check, feedback_check, telemetry_check, nonessential_check]
}

fn required_env_vars(level: PrivacyLevel) -> &'static [&'static str] {
    match level {
        PrivacyLevel::Off | PrivacyLevel::NoTraining => &[],
        PrivacyLevel::Private => &[ENV_ERROR, ENV_SURVEY, ENV_FEEDBACK],
        PrivacyLevel::NoTelemetry => &[ENV_ERROR, ENV_SURVEY, ENV_FEEDBACK, ENV_TELEMETRY],
        PrivacyLevel::Strict => &[ENV_ERROR, ENV_SURVEY, ENV_FEEDBACK, ENV_TELEMETRY, ENV_NONESSENTIAL, ENV_FEATURE_FLAGS],
    }
}

pub(crate) fn fix_local_in(own_path: &Path, level: PrivacyLevel) -> Result<()> {
    let vars = required_env_vars(level);
    if vars.is_empty() {
        return Ok(());
    }
    if let Some(parent) = own_path.parent() {
        crate::os::files::dir_mode(std::fs::DirBuilder::new().recursive(true), 0o700).create(parent).with_context(|| format!("making {}", tilde(parent)))?;
    }
    // Share Claude Code's per-file lock with `claude/held.rs` (`accept_inbound_in`) and Claude Code
    // itself so concurrent settings edits never clobber each other.
    let _lock = super::trust::StateLock::take(own_path).with_context(|| format!("locking {}", tilde(own_path)))?;
    let text = match std::fs::read_to_string(own_path) {
        Ok(t) if !t.trim().is_empty() => t,
        Ok(_) => "{}\n".to_string(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "{}\n".to_string(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", tilde(own_path))),
    };
    let Some(next) = with_privacy_env(&text, vars).with_context(|| format!("updating {}", tilde(own_path)))? else {
        return Ok(());
    };
    write_whole(own_path, &next).with_context(|| format!("writing {}", tilde(own_path)))
}

fn with_privacy_env(text: &str, vars: &[&str]) -> Result<Option<String>> {
    let mut top = Node::entries(text)?;
    let env = Node::object_in(&mut top, "env")?;
    let mut changed = false;
    for &name in vars {
        let already = env.iter().rev().find(|(k, _)| k == name).is_some_and(|(_, v)| {
            matches!(v, Node::Raw(r) if serde_json::from_str::<Value>(r.get()).ok().and_then(|v| v.as_str().map(truthy)).unwrap_or(false))
        });
        if already {
            continue;
        }
        let one = RawValue::from_string("\"1\"".to_string())?;
        match env.iter_mut().rev().find(|(k, _)| k == name) {
            Some((_, v)) => *v = Node::Raw(one),
            None => env.push((name.to_string(), Node::Raw(one))),
        }
        changed = true;
    }
    if !changed {
        return Ok(None);
    }
    let mut out = serde_json::to_string_pretty(&Node::Object(top))?;
    if text.ends_with('\n') {
        out.push('\n');
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_of<'a>(checks: &'a [PrivacyCheck], id: &str) -> State {
        checks.iter().find(|c| c.id == id).unwrap().state
    }

    #[test]
    fn reads_private_no_telemetry_and_strict_checks_and_honors_equivalents() {
        let dir = crate::fixtures::scratch("claude-privacy-read");
        let own = dir.join("settings.json");
        let managed = dir.join("managed.json");

        // Fresh account with no settings file: all 5 local checks read as On.
        let fresh = read_local_in(&own, &managed, |_| None);
        for id in ["error-reporting", "feedback-survey", "feedback-command", "telemetry", "nonessential-traffic"] {
            assert_eq!(state_of(&fresh, id), State::On, "{id}");
        }
        // Private requires the first three, leaving telemetry and nonessential optional.
        let failing_private: Vec<&str> = fresh.iter().filter(|c| c.fails_at(PrivacyLevel::Private)).map(|c| c.id.as_str()).collect();
        assert_eq!(failing_private, ["error-reporting", "feedback-survey", "feedback-command"]);

        // feedbackSurveyRate: 0 and DISABLE_BUG_COMMAND satisfy survey and feedback checks.
        std::fs::write(&own, r#"{"feedbackSurveyRate": 0, "env": {"DISABLE_BUG_COMMAND": "true", "DISABLE_ERROR_REPORTING": "1"}}"#).unwrap();
        let equiv = read_local_in(&own, &managed, |_| None);
        assert_eq!(state_of(&equiv, "error-reporting"), State::Off);
        assert_eq!(state_of(&equiv, "feedback-survey"), State::Off);
        assert_eq!(state_of(&equiv, "feedback-command"), State::Off);
        assert_eq!(state_of(&equiv, "telemetry"), State::On);

        // DO_NOT_TRACK in shell turns off telemetry and surveys without touching error reporting.
        std::fs::write(&own, "{}\n").unwrap();
        let dnt = read_local_in(&own, &managed, |k| (k == "DO_NOT_TRACK").then(|| "1".into()));
        assert_eq!(state_of(&dnt, "telemetry"), State::Off);
        assert_eq!(state_of(&dnt, "feedback-survey"), State::Off);
        assert_eq!(state_of(&dnt, "error-reporting"), State::On);

        // CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC in managed settings satisfies all 5.
        std::fs::write(&managed, r#"{"env": {"CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1"}}"#).unwrap();
        let all_off = read_local_in(&own, &managed, |_| None);
        for c in &all_off {
            assert_eq!(c.state, State::Off, "{}", c.id);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fix_writes_only_required_vars_preserves_other_keys_and_never_weakens_stricter_settings() {
        let dir = crate::fixtures::scratch("claude-privacy-fix");
        let own = dir.join("settings.json");
        let managed = dir.join("managed.json");
        std::fs::write(&own, "{\n  \"model\": \"opus\",\n  \"env\": {\n    \"DISABLE_TELEMETRY\": \"1\",\n    \"MY_VAR\": \"keep\"\n  }\n}\n").unwrap();

        // Fixing at Private keeps existing DISABLE_TELEMETRY and MY_VAR untouched.
        fix_local_in(&own, PrivacyLevel::Private).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&own).unwrap()).unwrap();
        assert_eq!(v["model"], "opus");
        assert_eq!(v["env"]["MY_VAR"], "keep");
        assert_eq!(v["env"]["DISABLE_TELEMETRY"], "1", "stricter setting must never be weakened");
        assert_eq!(v["env"]["DISABLE_ERROR_REPORTING"], "1");
        assert_eq!(v["env"]["CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY"], "1");
        assert_eq!(v["env"]["DISABLE_FEEDBACK_COMMAND"], "1");
        assert!(v["env"].get("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC").is_none());

        let after = read_local_in(&own, &managed, |_| None);
        assert!(after.iter().all(|c| !c.fails_at(PrivacyLevel::Private)));
        assert!(after.iter().all(|c| !c.fails_at(PrivacyLevel::NoTelemetry)));

        // Corrupt JSON fails without overwriting.
        std::fs::write(&own, "{ broken").unwrap();
        assert!(fix_local_in(&own, PrivacyLevel::Private).is_err());
        assert_eq!(std::fs::read_to_string(&own).unwrap(), "{ broken");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
