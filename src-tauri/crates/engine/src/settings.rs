//! What the settings need of the rest of the engine. The Settings window works from config.toml
//! as written and as parsed with what its pickers offer on this Mac (`view`: `get_config`,
//! `codealong config`, `--snapshot --config`). And a save must pass checks that ask the harnesses
//! and the Mac (`check_with`), besides config/check.rs's on the settings alone: the saves that
//! validate (`config::parse_with`, `save_with`…) are handed them, most through
//! `check_config`. The settings themselves, and reading and writing them, are config.rs's.

use serde::Serialize;

use crate::config::{
    check_boundaries, check_browser, check_effort_level, check_harnesses_with, check_keep_conversations, check_projects, check_queue, check_routing_with, check_transcript_archive, config_path, editor_profiles, from_text,
    terminal_profiles, valid_model, valid_reviewer, AccountCfg, AsideProfile, Config, Profile, ShortcutsCfg, SoundsCfg,
    DEFAULT_DEVICES_PORT, HARNESSES, MAX_SEARCH_DAYS, MEETING_COUNTDOWN_MAX, MEETING_LEAD_MAX, TELL_EVERY_MIN,
};
use crate::harness::efforts_of;
use crate::util::expand;

/// What Settings works from: the settings as parsed, the file as written, and why it couldn't
/// be parsed, if it couldn't (then `config` is the defaults and the form stays read-only), and
/// the profiles the pickers offer.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ConfigView {
    pub config: Config,
    pub text: String,
    pub path: String,
    pub error: Option<String>,
    pub terminals: Vec<Profile>,
    pub editors: Vec<Profile>,
    /// Installed browser choices for `[apps] browser` (`""` system default, `"aside"`, `"chrome"`).
    pub browsers: Vec<Profile>,
    /// Chrome and Aside profiles, ordered with `[apps] browser` first, for project/account/preview pickers.
    pub chrome_profiles: Vec<crate::chrome::Profile>,
    /// What a reviewer is told to do while `[reviews] prompt` is empty, for Settings to show and
    /// edit (autoreview.rs `INSTRUCTIONS`).
    pub review_prompt: String,
    /// The sounds `[sounds]` can name (sounds.rs `names`).
    pub sounds: Vec<String>,
    /// The shortcuts a new config.toml has on this OS, which Settings offers to put back.
    pub default_shortcuts: ShortcutsCfg,
    /// Whether tmux is where Codealong looks for it, for `[apps] tmux`.
    pub tmux_installed: bool,
    /// The terminal profiles that keep sessions out of sight and start them while the screen is
    /// locked by themselves (`Terminal::holds_sessions`), for which `[apps] tmux` matters only
    /// when it says always.
    pub holds_sessions: Vec<String>,
    /// Whether Aside Browser (`Aside.app`, `aside` CLI, or `~/.aside/accounts.json`) is on this machine.
    pub aside_installed: bool,
    /// Active Aside accounts from `~/.aside/accounts.json`, for Settings › General's profile switches.
    pub aside_profiles: Vec<AsideProfile>,
}

pub fn view() -> ConfigView {
    let path = config_path();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    view_of(&text, &crate::util::tilde(&path))
}

fn view_of(text: &str, path: &str) -> ConfigView {
    let (mut config, error) = match from_text(text) {
        Ok(c) => (c, None),
        Err(e) => (Config::default(), Some(e.to_string().trim().to_string())),
    };
    for a in &mut config.accounts {
        a.start = a.canonical_start();
    }
    let preferred = crate::chrome::Browser::from_id(&config.apps.browser);
    ConfigView { config, text: text.to_string(), path: path.to_string(), error, terminals: terminal_profiles(), editors: editor_profiles(), browsers: crate::chrome::browser_profiles(), chrome_profiles: crate::chrome::all_profiles(preferred), review_prompt: crate::autoreview::INSTRUCTIONS.to_string(), sounds: crate::sounds::names(), default_shortcuts: ShortcutsCfg::default(), tmux_installed: crate::launch::tmux_installed(), holds_sessions: crate::launch::profiles().filter(|(_, t)| t.holds_sessions()).map(|(id, _)| id.to_string()).collect(), aside_installed: crate::aside::is_installed(), aside_profiles: crate::aside::profiles() }
}

/// Why a list of accounts can't be saved, in words. Callers that validate per-account effort
/// against each harness's own levels pass `efforts_of` via `check_accounts_with`.
pub fn check_accounts(accounts: &[AccountCfg]) -> std::result::Result<(), String> {
    check_accounts_with(accounts, |_| &[])
        .or_else(|_| check_accounts_basic(accounts))
}

fn check_accounts_basic(accounts: &[AccountCfg]) -> std::result::Result<(), String> {
    let all = crate::start::effort_levels();
    for a in accounts {
        if let Some(raw) = a.effort.as_deref() {
            let e = raw.trim();
            if e.is_empty() {
                return Err(format!("{}'s effort is empty; take the line out to inherit the harness default.", a.name));
            }
            if !all.contains(&e) {
                return Err(format!("{}'s effort is {e:?}; use one of {}.", a.name, all.join(", ")));
            }
        }
    }
    let stripped: Vec<AccountCfg> = accounts.iter().map(|a| AccountCfg { effort: None, ..a.clone() }).collect();
    check_accounts_with(&stripped, |_| &[])
}

/// Why a list of accounts can't be saved, in words, using `efforts_of` for each account's allowed
/// effort levels.
pub fn check_accounts_with(accounts: &[AccountCfg], efforts_of: impl Fn(&AccountCfg) -> &'static [(&'static str, &'static str)]) -> std::result::Result<(), String> {
    let mut names = std::collections::HashSet::new();
    let mut homes = std::collections::HashSet::new();
    for a in accounts {
        if a.name.is_empty() || !a.name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
            return Err(format!("\"{}\" can't be an account name. Use letters, numbers, dots, dashes or underscores.", a.name));
        }
        if !HARNESSES.contains(&a.harness.as_str()) {
            return Err(format!("{} needs a harness: claude, codex, opencode, antigravity, cursor or aside.", a.name));
        }
        if a.home.trim().is_empty() {
            return Err(format!("{} needs a config folder.", a.name));
        }
        if !names.insert(a.name.as_str()) {
            return Err(format!("Two accounts are named {}.", a.name));
        }
        if !homes.insert(expand(a.home.trim())) {
            return Err(format!("{} uses a config folder another account already uses.", a.name));
        }
        if let Some(place) = a.start.as_deref() {
            crate::start::check_start(a, place, &crate::util::home())?;
        }
        if let Some(cap) = a.usage_cap {
            if !(1..=100).contains(&cap) {
                return Err(format!("{}'s usage_cap is {cap}; it goes from 1 to 100 (percent).", a.name));
            }
        }
        if a.chrome_profile.as_deref().is_some_and(|c| c.trim().is_empty()) {
            return Err(format!("{}'s chrome_profile is empty; take the line out to open its pages in the default browser.", a.name));
        }
        if let Some(raw) = a.effort.as_deref() {
            let e = raw.trim();
            if e.is_empty() {
                return Err(format!("{}'s effort is empty; take the line out to inherit the harness default.", a.name));
            }
            check_effort_level(&format!("{}'s", a.name), &a.name, e, efforts_of(a))?;
        }
    }
    Ok(())
}

/// Why the `[repos]` tables can't be saved, in words: an account that isn't one of yours, a model
/// that can't be started on, or a key that isn't a repo's.
pub fn check_repos(cfg: &Config) -> std::result::Result<(), String> {
    for (key, r) in &cfg.repos {
        let Some(slug) = key.strip_prefix("github.com/").filter(|s| s.split('/').count() == 2 && !s.split('/').any(str::is_empty)) else {
            return Err(format!("[repos.\"{key}\"] isn't a repo; name it as github.com/owner/name."));
        };
        let accounts = [("[reviews]", &r.reviews.account, &r.reviews.model, &r.reviews.effort), ("[reviews.own]", &r.reviews.own.account, &r.reviews.own.model, &r.reviews.own.effort)];
        for (table, account, model, effort) in accounts {
            if let Some(a) = account.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
                if !valid_reviewer(cfg, a) {
                    return Err(format!("{slug}'s {table} account is {a:?}, which isn't one of the [[accounts]] or [[routing.groups]]; use one of them, or \"\" for Auto."));
                }
            }
            if let Some(m) = model.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
                if !valid_model(m) {
                    return Err(format!("{slug}'s {table} model is {m:?}, which isn't a model name Codealong can start a session on."));
                }
            }
            if let Some(e) = effort.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
                if !crate::start::effort_levels().contains(&e) {
                    return Err(format!("{slug}'s {table} effort is {e:?}; use one of {}, or \"\" for the account's own.", crate::start::effort_levels().join(", ")));
                }
            }
        }
    }
    Ok(())
}

/// Why the whole config can't be saved, in words. Callers pass `efforts_of` so `config` has no
/// direct `crate::harness` dependency; most callers use `check_config`.
pub fn check_with(cfg: &Config, efforts_of: impl Fn(&AccountCfg) -> &'static [(&'static str, &'static str)]) -> std::result::Result<(), String> {
    check_accounts_with(&cfg.accounts, &efforts_of)?;
    check_harnesses_with(&cfg.harnesses, &efforts_of)?;
    check_boundaries(cfg)?;
    check_browser(cfg)?;
    check_routing_with(cfg, &efforts_of)?;
    check_projects(&cfg.projects)?;
    check_transcript_archive(cfg)?;
    crate::session_env::check(cfg)?;
    check_repos(cfg)?;
    if cfg.scan.iter().any(|s| s.trim().is_empty()) {
        return Err("A scan folder is empty.".into());
    }
    if let Some(target) = &cfg.apps.session_target {
        target.check(&cfg.accounts)?;
    }
    let browser = cfg.apps.browser.trim();
    if !browser.is_empty() && crate::chrome::Browser::from_id(browser).is_none() {
        return Err(format!("[apps] browser is {browser:?}; use \"aside\", \"chrome\", or \"\" for the system default."));
    }
    check_keep_conversations(cfg)?;
    if cfg.search.days > MAX_SEARCH_DAYS {
        return Err(format!("[search] days is {}; the board goes back {MAX_SEARCH_DAYS} days, so that's the most.", cfg.search.days));
    }
    crate::decisions::check_config(cfg)?;
    let reviewer = cfg.reviews.account.trim();
    if !reviewer.is_empty() && !valid_reviewer(cfg, reviewer) {
        return Err(format!("[reviews] account is {reviewer:?}, which isn't one of the [[accounts]] or [[routing.groups]]; use one of them, or \"\" for Auto."));
    }
    let model = cfg.reviews.model.trim();
    if !model.is_empty() && !valid_model(model) {
        return Err(format!("[reviews] model is {model:?}, which isn't a model name Codealong can start a session on."));
    }
    let effort = cfg.reviews.effort.trim();
    if !effort.is_empty() && !crate::start::effort_levels().contains(&effort) {
        return Err(format!("[reviews] effort is {effort:?}; use one of {}, or \"\" for the account's own.", crate::start::effort_levels().join(", ")));
    }
    let reviewer = cfg.reviews.own.account.trim();
    if !reviewer.is_empty() && !valid_reviewer(cfg, reviewer) {
        return Err(format!("[reviews.own] account is {reviewer:?}, which isn't one of the [[accounts]] or [[routing.groups]]; use one of them, or \"\" for Auto."));
    }
    let model = cfg.reviews.own.model.trim();
    if !model.is_empty() && !valid_model(model) {
        return Err(format!("[reviews.own] model is {model:?}, which isn't a model name Codealong can start a session on."));
    }
    let effort = cfg.reviews.own.effort.trim();
    if !effort.is_empty() && !crate::start::effort_levels().contains(&effort) {
        return Err(format!("[reviews.own] effort is {effort:?}; use one of {}, or \"\" for the account's own.", crate::start::effort_levels().join(", ")));
    }
    if cfg.devices.port < 1024 {
        return Err(format!("[devices] port is {}; use one from 1024 up ({DEFAULT_DEVICES_PORT} is the default).", cfg.devices.port));
    }
    if cfg.devices.name.chars().count() > 64 || cfg.devices.name.chars().any(char::is_control) {
        return Err("[devices] name is too long or has control characters.".into());
    }
    if !(crate::zoom_scale::MIN..=crate::zoom_scale::MAX).contains(&cfg.appearance.zoom) {
        return Err(format!("[appearance] zoom is {}; it goes from {} to {} (percent).", cfg.appearance.zoom, crate::zoom_scale::MIN, crate::zoom_scale::MAX));
    }
    if cfg.apps.terminal.trim().is_empty() || cfg.apps.editor.trim().is_empty() {
        return Err("The terminal and editor need a profile name.".into());
    }
    if crate::launch::terminal_app(&cfg.apps.terminal).is_none() {
        return Err(format!("[apps] terminal is {:?}; use {}.", cfg.apps.terminal, crate::launch::profile_names()));
    }
    // The ones in use: an experiment's that's off take no keys, so they clash with nothing.
    let shortcuts = &cfg.shortcuts_in_use();
    let mut taken: Vec<(&str, crate::shortcut::Shortcut)> = Vec::new();
    for (key, text) in [("quick_panel", &shortcuts.quick_panel), ("chat", &shortcuts.chat), ("waiting", &shortcuts.waiting), ("improve", &shortcuts.improve), ("main_window", &shortcuts.main_window), ("talk", &shortcuts.talk), ("talk_orchestrator", &shortcuts.talk_orchestrator), ("listen", &shortcuts.listen)] {
        let Some(shortcut) = crate::shortcut::parse(text).map_err(|e| format!("[shortcuts] {key}: {e}"))? else { continue };
        if let Some((other, _)) = taken.iter().find(|(_, s)| *s == shortcut) {
            return Err(format!("[shortcuts] {key} is the same keys as {other}; one press can only do one of them."));
        }
        taken.push((key, shortcut));
    }
    if cfg.voice.tell_every < TELL_EVERY_MIN {
        return Err(format!("[voice] tell_every is {}; it's in seconds, {TELL_EVERY_MIN} at the least.", cfg.voice.tell_every));
    }
    if cfg.voice.meeting_lead > MEETING_LEAD_MAX {
        return Err(format!("[voice] meeting_lead is {}; it's in minutes, {MEETING_LEAD_MAX} at the most.", cfg.voice.meeting_lead));
    }
    if cfg.voice.meeting_countdown > MEETING_COUNTDOWN_MAX {
        return Err(format!("[voice] meeting_countdown is {}; it's in minutes, {MEETING_COUNTDOWN_MAX} at the most.", cfg.voice.meeting_countdown));
    }
    let on = cfg.voice.meeting_account.trim();
    if !on.is_empty() && on != "auto" && !cfg.accounts.iter().any(|a| a.name == on) && !cfg.routing.groups.iter().any(|g| g.name == on) {
        return Err(format!("[voice] meeting_account is {on}, which is no account or routing group here."));
    }
    check_sounds(&cfg.sounds)?;
    check_queue(&cfg.queue)?;
    crate::experiments::check_presets(cfg)
}

/// Why `[sounds]` can't be played as it is: a sound this Mac doesn't have, or a volume past the
/// Mac's own. The engine says so when config.toml is edited by hand, since it reads the file
/// without these checks.
pub fn check_sounds(sounds: &SoundsCfg) -> std::result::Result<(), String> {
    for (key, name) in [("needs_you", &sounds.needs_you), ("your_turn", &sounds.your_turn), ("review_requested", &sounds.review_requested), ("meeting", &sounds.meeting)] {
        crate::sounds::check(key, name)?;
    }
    if sounds.volume > 100 {
        return Err(format!("[sounds] volume is {}; it goes from 0 to 100 (percent).", sounds.volume));
    }
    Ok(())
}

/// Validates the whole config using each account's harness adapter for routing effort levels.
pub fn check_config(cfg: &Config) -> std::result::Result<(), String> {
    check_with(cfg, efforts_of)
}

/// Parses and validates `config.toml` text using the harness adapters for routing effort levels.
pub fn parse_config(text: &str) -> anyhow::Result<Config> {
    crate::config::parse_with(text, check_config)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use anyhow::Result;

    use super::*;
    use crate::config::*;

    #[test]
    fn a_new_file_reads_into_settings_and_a_broken_one_keeps_its_text() {
        let text = render(&Config::default());
        assert_eq!(view_of(&text, "").error, None);
        let broken = view_of("scan = [", "~/x/config.toml");
        assert!(broken.error.is_some() && broken.config == Config::default() && broken.text == "scan = [");
    }

    #[test]
    fn view_of_normalizes_account_start_places_at_wire_boundary() {
        let text = "\
[[accounts]]
name = \"claude\"
harness = \"claude\"
home = \"~/.claude\"
start = \" terminal \"

[[accounts]]
name = \"codex\"
harness = \"codex\"
home = \"~/.codex\"
start = \"not-a-place\"
";
        let mut view = view_of(text, "~/.config/codealong/config.toml");
        assert!(view.error.is_none());
        assert_eq!(view.config.accounts[0].start.as_deref(), Some("terminal"));
        assert_eq!(view.config.accounts[1].start.as_deref(), Some("not-a-place"));
        // Changing an unrelated setting and round-tripping through `with_config` / validation must
        // preserve the unrecognized `start` value and reject saving instead of silently erasing it.
        view.config.appearance.zoom = 110;
        let rewritten = with_config(text, &view.config).unwrap();
        assert!(rewritten.contains("start = \"terminal\""), "{rewritten}");
        assert!(rewritten.contains("start = \"not-a-place\""), "{rewritten}");
        assert!(parse_with(&rewritten, |c| check_with(c, |_| &[])).is_err());
        // Validation still accepts whitespace-padded valid places and rejects unknown ones.
        let valid_only = "\
[[accounts]]
name = \"claude\"
harness = \"claude\"
home = \"~/.claude\"
start = \" terminal \"
";
        assert!(parse_with(valid_only, |c| check_with(c, |_| &[])).is_ok());
        assert!(parse_with(text, |c| check_with(c, |_| &[])).is_err());
    }

    fn check(cfg: &Config) -> std::result::Result<(), String> {
        super::check_config(cfg)
    }

    fn parse(text: &str) -> Result<Config> {
        super::parse_config(text)
    }

    /// The text of `render(&full())` with `table` put in right after `[shortcuts]`, where an old
    /// file has `[jev]`.
    fn after_shortcuts(table: &str) -> String {
        let text = render(&full());
        let at = text.find("[shortcuts]").unwrap();
        let end = at + text[at..].find("\n\n").unwrap() + 1;
        format!("{}{table}{}", &text[..end], &text[end..])
    }

    #[test]
    fn provider_flag_protection_defaults_on_and_round_trips() {
        assert!(Config::default().sessions.block_flagged_sessions);
        for text in ["", "[sessions]\ncontinue_after_restart = false\n"] {
            assert!(parse(text).unwrap().sessions.block_flagged_sessions);
        }
        let mut cfg = Config::default();
        cfg.sessions.block_flagged_sessions = false;
        for text in [render(&cfg), with_config("# Keep this comment\n[sessions]\nlive_replies = false\n", &cfg).unwrap()] {
            assert!(!parse(&text).unwrap().sessions.block_flagged_sessions);
            assert!(text.contains("block_flagged_sessions = false"));
        }
    }

    #[test]
    fn rejects_bad_accounts() {
        let a = |name: &str, home: &str| AccountCfg { name: name.into(), harness: "claude".into(), home: home.into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        assert!(check_accounts(&[a("claude", "~/.claude"), a("claude", "~/.claude2")]).is_err());
        assert!(check_accounts(&[a("claude", "~/.claude"), a("claude2", "~/.claude")]).is_err());
        assert!(check_accounts(&[a("my claude", "~/.claude")]).is_err());
        assert!(check_accounts(&[a("claude", "~/.claude"), a("claude2", "~/.claude2")]).is_ok());
        let start = |place: &str| AccountCfg { start: Some(place.into()), ..a("claude2", "~/.claude2") };
        assert!(check_accounts(&[start("background")]).is_ok());
        assert!(check_accounts(&[start("claude-app")]).is_err(), "the Claude app runs ~/.claude only");
        assert!(check_accounts(&[start("the moon")]).is_err());
        assert!(check_accounts(&[AccountCfg { usage_cap: Some(0), ..a("claude", "~/.claude") }]).is_err());
        assert!(check_accounts(&[AccountCfg { usage_cap: Some(101), ..a("claude", "~/.claude") }]).is_err());
        assert!(check_accounts(&[AccountCfg { usage_cap: Some(85), ..a("claude", "~/.claude") }]).is_ok());
        assert!(check_accounts(&[AccountCfg { chrome_profile: Some(" ".into()), ..a("claude", "~/.claude") }]).unwrap_err().contains("chrome_profile is empty"));
        assert!(check_accounts(&[AccountCfg { effort: Some(" ".into()), ..a("claude", "~/.claude") }]).unwrap_err().contains("effort is empty"));
        assert!(check_accounts(&[AccountCfg { effort: Some("turbo".into()), ..a("claude", "~/.claude") }]).is_err());
        assert!(check_accounts(&[AccountCfg { effort: Some("xhigh".into()), ..a("claude", "~/.claude") }]).is_ok());
    }

    #[test]
    fn zooming_steps_the_file_in_place_and_only_a_zoomed_one_says_it() {
        use crate::zoom_scale::Step;
        let text = render(&Config::default());
        assert!(!text.contains("zoom ="), "actual size isn't written");
        let (bigger, zoom) = with_zoom_step(&text, Step::In).unwrap();
        assert_eq!(zoom, 110);
        assert!(bigger.contains("[appearance]\ntheme = \"system\"\nzoom = 110\n"), "{bigger}");
        assert_eq!(parse(&bigger).unwrap().appearance.zoom, 110);
        // Back to actual size, a file that says its zoom keeps saying it.
        let (back, zoom) = with_zoom_step(&bigger, Step::Actual).unwrap();
        assert_eq!((zoom, back.contains("zoom = 100\n")), (100, true));
        assert_eq!(with_zoom_step(&text, Step::Actual).unwrap(), (text.clone(), 100));
        // A zoom written by hand steps to the next one, with its comment kept; a file without
        // [appearance] gets the table.
        let (out, zoom) = with_zoom_step("[appearance]\nzoom = 115 # big screen\n", Step::Out).unwrap();
        assert_eq!((out.as_str(), zoom), ("[appearance]\nzoom = 110 # big screen\n", 110));
        let (out, _) = with_zoom_step("scan = []\n\n[apps]\nterminal = \"ghostty\"\n", Step::Out).unwrap();
        assert!(out.contains(&format!("{APPEARANCE_COMMENT}[appearance]\nzoom = 90\n")), "{out}");
        assert!(with_zoom_step("scan = [", Step::In).is_err());
        assert!(parse("[appearance]\nzoom = 400\n").unwrap_err().to_string().contains("zoom is 400"));
    }

    #[test]
    fn devices_are_opt_in_and_saved_in_place() {
        // A file from before [devices] doesn't get the table until something in it changes.
        let text = render(&full());
        assert!(!text.contains("[devices]"));
        assert!(!with_config(&text, &full()).unwrap().contains("[devices]"));

        let on = Config { devices: DevicesCfg { enabled: true, remote_control: true, ..DevicesCfg::default() }, ..full() };
        let out = with_config(&text, &on).unwrap();
        assert!(out.contains(DEVICES_COMMENT), "{out}");
        assert!(out.contains("[devices]\nenabled = true\ntailscale = true\niroh = true\nremote_control = true\n"), "{out}");
        assert!(out.find("[devices]").unwrap() > out.find("[search]").unwrap_or(0));
        assert!(!out.contains("port ="), "the default port isn't written");
        assert_eq!(parse(&out).unwrap().devices, on.devices);

        // Turning it back off keeps the table, with the value changed in place.
        let off = with_config(&out, &full()).unwrap();
        assert!(off.contains("[devices]\nenabled = false"));
        assert!(parse(&"[devices]\nport = 80\n".to_string()).is_err(), "ports under 1024 are refused");

        // A first choice for shared automations isn't written; a backup or never is, and reads back.
        assert!(!out.contains("automations ="), "{out}");
        let backup = Config { devices: DevicesCfg { automations: AutomationsRank::Backup, ..on.devices.clone() }, ..full() };
        let out = with_config(&out, &backup).unwrap();
        assert!(out.contains("remote_control = true\nautomations = \"backup\"\n"), "{out}");
        assert_eq!(parse(&out).unwrap().devices.automations, AutomationsRank::Backup);
        let never = Config { devices: DevicesCfg { automations: AutomationsRank::Never, ..on.devices.clone() }, ..full() };
        let never_out = with_config(&out, &never).unwrap();
        assert!(never_out.contains("remote_control = true\nautomations = \"never\"\n"), "{never_out}");
        assert_eq!(parse(&never_out).unwrap().devices.automations, AutomationsRank::Never);
        assert!(parse("[devices]\nautomations = \"sometimes\"\n").is_err());

        // Other devices' sessions in the bar are on unless turned off, which is written and reads
        // back; turned on again, the line stays, changed in place.
        assert!(!out.contains("in_bar ="), "{out}");
        assert!(parse("[devices]\nenabled = true\n").unwrap().devices.in_bar);
        let apart = Config { devices: DevicesCfg { in_bar: false, ..backup.devices.clone() }, ..full() };
        let out = with_config(&out, &apart).unwrap();
        assert!(out.contains("in_bar = false\n"), "{out}");
        assert!(!parse(&out).unwrap().devices.in_bar);
        let together = with_config(&out, &backup).unwrap();
        assert!(together.contains("in_bar = true\n"), "{together}");
        assert!(render(&apart).contains("remote_control = true\nin_bar = false\n"));
    }

    #[test]
    fn a_limit_is_suggested_unless_the_file_says_to_move() {
        assert_eq!(toml::from_str::<Config>("").unwrap().limits.when_hit, WhenLimited::Suggest);
        let old = render(&full());
        assert!(!old.contains("[limits]"), "{old}");
        assert!(!with_config(&old, &full()).unwrap().contains("[limits]"));
        let moving = Config { limits: LimitsCfg { when_hit: WhenLimited::Move, ..LimitsCfg::default() }, ..full() };
        let out = with_config(&old, &moving).unwrap();
        assert!(out.contains("[limits]\nwhen_hit = \"move\"\ncontinue_when_lifted = true\n"), "{out}");
        assert_eq!(parse(&out).unwrap().limits.when_hit, WhenLimited::Move);
        // Back to suggesting keeps the table, the value changed in place.
        assert!(with_config(&out, &full()).unwrap().contains("[limits]\nwhen_hit = \"suggest\""));
        assert!(parse(&"[limits]\nwhen_hit = \"wait\"\n".to_string()).is_err());
    }

    #[test]
    fn paging_is_opt_in_and_settings_keep_the_grants_and_privacy_choices() {
        let old = render(&full());
        assert!(!old.contains("[paging]"));
        let off = parse("[paging]\nallow = [\"bot:nightly\", \"project:North Wind\"]\n").unwrap().paging.unwrap();
        assert!(!off.enabled && !off.include_note && !off.session_link);
        assert_eq!(off.provider, PagingProvider::Pushover);
        assert!(parse("[paging]\nprovider = \"unknown\"").is_err());
        assert!(parse("[paging]\nprovider = \"bark\"\ndevice_key = \"keep out\"").is_err());
        let on = PagingCfg { enabled: true, provider: PagingProvider::Bark, include_note: true, ..off };
        let cfg = Config { paging: Some(on.clone()), ..full() };
        let text = with_config(&old, &cfg).unwrap();
        assert_eq!(parse(&text).unwrap().paging, Some(on));
        let off = Config { paging: Some(PagingCfg::default()), ..cfg };
        assert_eq!(parse(&with_config(&text, &off).unwrap()).unwrap().paging, off.paging);
        assert!(parse("[paging]\ntoken = \"keep this out of settings\"").is_err());
        // Notifications are off, and not written, until they're turned on.
        assert!(!old.contains("[notifications]") && !parse(&old).unwrap().notifications.asks_you);
        let text = with_config("[notifications]\nasks_you = true\n", &Config { notifications: Default::default(), ..full() }).unwrap();
        assert!(text.contains("asks_you = false") && !parse(&text).unwrap().notifications.asks_you);
    }

    #[test]
    fn agent_move_asks_by_default_and_round_trips() {
        assert_eq!(toml::from_str::<Config>("").unwrap().sessions.agent_move, AgentMove::Ask);
        let old = render(&full());
        assert!(!old.contains("agent_move"), "{old}");
        let moving = Config { sessions: SessionsCfg { agent_move: AgentMove::Move, ..SessionsCfg::default() }, ..full() };
        let out = with_config(&old, &moving).unwrap();
        assert!(out.contains("agent_move = \"move\"\n"), "{out}");
        assert_eq!(parse(&out).unwrap().sessions.agent_move, AgentMove::Move);
        // Switching back to ask keeps the key written in place.
        let back = with_config(&out, &full()).unwrap();
        assert!(back.contains("agent_move = \"ask\"\n"), "{back}");
        assert_eq!(parse(&back).unwrap().sessions.agent_move, AgentMove::Ask);
        assert!(parse(&"[sessions]\nagent_move = \"never\"\n".to_string()).is_err());
    }

    #[test]
    fn a_session_carries_on_when_its_limit_lifts_unless_the_file_says_not_to() {
        assert!(toml::from_str::<Config>("").unwrap().limits.continue_when_lifted);
        // A file from before the setting reads as on, and keeps the table it had.
        let older = parse(&"[limits]\nwhen_hit = \"move\"\n".to_string()).unwrap();
        assert!(older.limits.continue_when_lifted);
        let off = Config { limits: LimitsCfg { continue_when_lifted: false, ..LimitsCfg::default() }, ..full() };
        let out = with_config(&render(&full()), &off).unwrap();
        assert!(out.contains("[limits]\nwhen_hit = \"suggest\"\ncontinue_when_lifted = false\n"), "{out}");
        assert!(!parse(&out).unwrap().limits.continue_when_lifted);
    }

    #[test]
    fn a_reset_about_to_expire_is_used_unless_the_file_says_not_to() {
        assert!(toml::from_str::<Config>("").unwrap().limits.use_expiring_resets);
        // A file from before the setting reads as on, and keeps the table it had.
        let before = "[limits]\nwhen_hit = \"move\"\ncontinue_when_lifted = true\n".to_string();
        let older = parse(&before).unwrap();
        assert!(older.limits.use_expiring_resets);
        assert!(!with_config(&before, &older).unwrap().contains("use_expiring_resets"));
        let off = Config { limits: LimitsCfg { use_expiring_resets: false, ..LimitsCfg::default() }, ..full() };
        let out = with_config(&render(&full()), &off).unwrap();
        assert!(out.contains("continue_when_lifted = true\nuse_expiring_resets = false\n"), "{out}");
        assert!(!parse(&out).unwrap().limits.use_expiring_resets);
        assert!(!parse(&render(&off)).unwrap().limits.use_expiring_resets, "written afresh too");
        // Back on, the key stays where it was written.
        let on = with_config(&out, &full()).unwrap();
        assert!(on.contains("use_expiring_resets = true\n"), "{on}");
    }

    #[test]
    fn how_long_conversations_are_kept_is_written_only_once_its_set_and_checked() {
        let off = Config { sessions: SessionsCfg::default(), ..full() };
        assert!(!render(&off).contains("\nkeep_conversations"), "off isn't written");
        let mut on = off.clone();
        on.sessions.keep_conversations = 30;
        on.sessions.keep_conversations_for = [("claude-work".to_string(), 14)].into();
        for out in [render(&on), with_config(&render(&off), &on).unwrap()] {
            assert!(out.contains("\nkeep_conversations = 30\n") && out.contains("\nkeep_conversations_for = { claude-work = 14 }\n"), "{out}");
            assert_eq!(parse(&out).unwrap().sessions, on.sessions);
        }
        // Turned off again, the accounts' own go and the key says so.
        let back = with_config(&render(&on), &off).unwrap();
        assert!(back.contains("\nkeep_conversations = 0\n") && !back.contains("\nkeep_conversations_for ="), "{back}");
        // Fewer days than the board goes back would delete what it lists.
        for (days, own) in [(13, 0), (30, 7), (30, 4000)] {
            let mut bad = on.clone();
            bad.sessions.keep_conversations = days;
            bad.sessions.keep_conversations_for = [("codex".to_string(), own)].into();
            assert!(check(&bad).unwrap_err().contains("keep_conversations"), "{days} {own}");
        }
    }

    #[test]
    fn a_file_from_when_nudging_was_a_setting_still_reads_and_loses_it_when_saved() {
        let old = format!("{}\n[pull_requests]\nwhen_approved = \"nudge\"\n", render(&full()));
        assert_eq!(parse(&old).unwrap(), full());
        let out = with_config(&old, &full()).unwrap();
        assert!(!out.contains("pull_requests]") && !out.contains("when_approved"), "{out}");
        // A table someone keeps other things in stays, without the key.
        let kept = with_config(&format!("{old}theirs = 1\n"), &full()).unwrap();
        assert!(kept.contains("[pull_requests]\ntheirs = 1") && !kept.contains("when_approved"), "{kept}");
        // Nudging by default takes its place.
        let on = Config { pull_requests: PullRequestsCfg { nudge_by_default: true, ..Default::default() }, ..full() };
        let out = with_config(&old, &on).unwrap();
        assert!(out.contains("[pull_requests]\nnudge_by_default = true\n") && !out.contains("when_approved"), "{out}");
    }

    #[test]
    fn the_queue_goes_by_the_default_order_until_the_file_changes_it() {
        let d = toml::from_str::<Config>("").unwrap().queue;
        assert_eq!((d.kinds(), d.due_within, d.newest_first), (QUEUE_KINDS.map(String::from).to_vec(), 0, false));
        // Turned on alone, the rest stays the default, and the windows are told.
        let stack = toml::from_str::<Config>("[queue]\nnewest_first = true\n").unwrap().queue;
        assert_eq!(stack.settled(), QueueCfg { newest_first: true, ..d });
        let old = render(&full());
        assert!(!old.contains("[queue]"), "{old}");
        assert!(!with_config(&old, &full()).unwrap().contains("[queue]"));
        let mine = Config { queue: QueueCfg { order: vec!["due".into(), "needs".into(), "unread".into()], due_within: 1, newest_first: true }, ..full() };
        let out = with_config(&old, &mine).unwrap();
        assert!(out.contains(&format!("{QUEUE_COMMENT}[queue]\norder = [\"due\", \"needs\", \"unread\"]\ndue_within = 1\nnewest_first = true\n")), "{out}");
        assert!(out.find("[queue]").unwrap() < out.find("[sounds]").unwrap(), "{out}");
        assert_eq!(parse(&out).unwrap(), mine);
        assert_eq!(parse(&render(&mine)).unwrap(), mine);
        // Back to the default, the table stays, saying so.
        let back = with_config(&out, &full()).unwrap();
        assert!(back.contains("[queue]\norder = [\"needs\", \"reviews\", \"merges\", \"due\", \"unread\", \"ready\"]\ndue_within = 0\nnewest_first = false\n"), "{back}");
    }

    #[test]
    fn migrating_an_old_queue_adds_merges_after_reviews_once() {
        // Any earlier stock [queue] comment is refreshed, while keeping the rest of the order,
        // user comments and due_within.
        let earlier = "# What waits on you, in the order the notch, the waiting window and a session's panel go through it:\n# \"needs\", sessions that need you; \"reviews\", PRs waiting on your review; \"due\", todos due; \"unread\", sessions\n# whose turn ended; \"ready\", todos ready to start, which come last. One left out doesn't wait on you, but\n# sessions always do.\n# due_within: how many days before its due date a todo comes due: 0 on the day.\n";
        let old = format!("# Keep my note.\n{earlier}[queue]\norder = [\"needs\", \"reviews\", \"due\", \"unread\"] # mine\ndue_within = 1\n");
        let migrated = with_queue_merges(&old).unwrap().expect("migrates old queue");
        assert!(migrated.contains(&format!("# Keep my note.\n{QUEUE_COMMENT}[queue]\norder = [\"needs\", \"reviews\", \"merges\", \"due\", \"unread\"] # mine\ndue_within = 1\n")), "{migrated}");
        assert_eq!(parse(&migrated).unwrap().queue, QueueCfg { order: vec!["needs".into(), "reviews".into(), "merges".into(), "due".into(), "unread".into()], due_within: 1, newest_first: false });
        // Already migrated (or already naming merges): untouched.
        assert_eq!(with_queue_merges(&migrated).unwrap(), None);
        assert_eq!(with_queue_merges("[queue]\norder = [\"merges\", \"needs\", \"reviews\", \"unread\"]\n").unwrap(), None);
        // Reviews put first: merges still goes right after reviews.
        let first = with_queue_merges("[queue]\norder = [\"reviews\", \"needs\", \"unread\"]\n").unwrap().unwrap();
        assert_eq!(parse(&first).unwrap().queue.kinds(), vec!["reviews", "merges", "needs", "unread"]);
        // Reviews already turned off, no [queue] table, or no order key: untouched.
        assert_eq!(with_queue_merges("[queue]\norder = [\"needs\", \"due\", \"unread\"]\n").unwrap(), None);
        assert_eq!(with_queue_merges("scan = [\"~/projects\"]\n").unwrap(), None);
        assert_eq!(with_queue_merges("[queue]\ndue_within = 2\n").unwrap(), None);
        // Broken TOML errors rather than silently passing.
        assert!(with_queue_merges("[queue\norder = [").is_err());

        // End-to-end once-only behavior on disk: a missing or broken file doesn't flip `done`;
        // once migrated, turning merges off later isn't undone on the next launch.
        let dir = crate::fixtures::scratch("queue-merges-migrate");
        let path = dir.join("config.toml");
        let mut done = false;
        assert!(!migrate_queue_merges_at(&path, &mut done).unwrap() && !done);
        std::fs::write(&path, "[queue\norder = [").unwrap();
        assert!(migrate_queue_merges_at(&path, &mut done).is_err() && !done);
        std::fs::write(&path, &old).unwrap();
        assert!(migrate_queue_merges_at(&path, &mut done).unwrap() && done);
        assert_eq!(parse(&std::fs::read_to_string(&path).unwrap()).unwrap().queue.kinds(), vec!["needs", "reviews", "merges", "due", "unread"]);
        // User turns merges back off in Settings: the next startup leaves it off.
        let off = "[queue]\norder = [\"needs\", \"reviews\", \"due\", \"unread\"]\ndue_within = 1\n";
        std::fs::write(&path, off).unwrap();
        assert!(!migrate_queue_merges_at(&path, &mut done).unwrap() && done);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), off);
        // A file with no [queue] (or reviews already off) marks `done` without rewriting it.
        let mut fresh = false;
        std::fs::write(&path, "scan = [\"~/projects\"]\n").unwrap();
        assert!(!migrate_queue_merges_at(&path, &mut fresh).unwrap() && fresh);
    }

    #[test]
    fn what_the_queue_leaves_out_doesnt_wait_but_sessions_always_do() {
        let queue = |order: &[&str], due_within: u32| QueueCfg { order: order.iter().map(|k| k.to_string()).collect(), due_within, newest_first: false };
        // Reviews, merges and ready todos out: they don't wait; the rest in your order.
        let q = queue(&["due", "unread", "needs"], 0);
        assert_eq!(q.kinds(), vec!["due", "unread", "needs"]);
        assert!(!q.waits("reviews") && !q.waits("merges") && !q.waits("ready") && q.waits("due"));
        assert_eq!(check_queue(&q), Ok(()));
        // Reviews and merges move and turn off apart from each other.
        let q = queue(&["merges", "needs", "unread"], 0);
        assert_eq!(q.kinds(), vec!["merges", "needs", "unread"]);
        assert!(!q.waits("reviews") && q.waits("merges"));
        assert_eq!(check_queue(&q), Ok(()));
        // A session's kind left out goes where the default has it among the rest, and is said.
        let q = queue(&["reviews", "ready"], 0);
        assert_eq!(q.kinds(), vec!["needs", "reviews", "unread", "ready"]);
        assert_eq!(check_queue(&q).unwrap_err(), "[queue] order leaves out \"needs\": sessions always wait on you, so it goes where the default order has it.");
        // Ready ones go last wherever they're put, and that's said too.
        let q = queue(&["ready", "due", "needs", "unread"], 0);
        assert_eq!(q.kinds(), vec!["due", "needs", "unread", "ready"]);
        assert_eq!(check_queue(&q).unwrap_err(), "[queue] order has \"ready\" before another: todos ready to start come once nothing else waits on you, so it goes last.");
        assert_eq!(queue(&["ready", "due"], 0).kinds(), vec!["needs", "due", "unread", "ready"]);
        // A name that isn't a kind is passed over, and one named twice goes where it's first.
        let q = queue(&["needs", "Reviews", "unread", "needs"], 0);
        assert_eq!(q.kinds(), vec!["needs", "unread"]);
        assert!(check_queue(&q).unwrap_err().starts_with("[queue] order has \"Reviews\", which is none of \"needs\", "));
        assert_eq!(check_queue(&queue(&["needs", "unread", "needs"], 0)).unwrap_err(), "[queue] order has \"needs\" twice.");
        // Days ahead, up to a month.
        assert_eq!(check_queue(&queue(&["needs", "unread"], 31)).unwrap_err(), "[queue] due_within is 31; it's in days, 30 at the most.");
        assert_eq!(queue(&["needs", "unread"], 45).settled(), queue(&["needs", "unread"], 30));
        let mut cfg = full();
        // macOS's sounds aren't on every computer the test runs on.
        cfg.sounds.needs_you = String::new();
        cfg.sounds.your_turn = String::new();
        cfg.sounds.meeting = String::new();
        cfg.queue = queue(&["needs"], 0);
        assert!(check(&cfg).unwrap_err().starts_with("[queue] order leaves out \"unread\""));
    }

    #[test]
    fn experiments_are_off_until_the_file_turns_one_on() {
        assert!(!toml::from_str::<Config>("").unwrap().experimental.boards);
        let old = render(&full());
        // The table itself: the shortcuts' comment names it.
        assert!(!old.contains("\n[experimental]\n"), "{old}");
        assert!(!with_config(&old, &full()).unwrap().contains("\n[experimental]\n"));
        let on = Config { experimental: ExperimentalCfg { boards: true, ..Default::default() }, ..full() };
        let out = with_config(&old, &on).unwrap();
        assert!(out.contains(&format!("{EXPERIMENTAL_COMMENT}[experimental]\nboards = true\n")), "{out}");
        assert!(out.find("[sounds]").unwrap() < out.find("\n[experimental]\n").unwrap(), "{out}");
        assert!(out.find("\n[experimental]\n").unwrap() < out.find("[[accounts]]").unwrap(), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);
        // Turned off again, the table stays, saying so.
        let off = with_config(&out, &full()).unwrap();
        assert!(off.contains("[experimental]\nboards = false"), "{off}");
        assert_eq!(parse(&off).unwrap(), full());
    }

    #[test]
    fn the_old_heartbeat_switch_has_no_effect_and_leaves_on_save() {
        let cfg = Config { experimental: ExperimentalCfg { boards: true, ..Default::default() }, ..full() };
        let current = render(&cfg);
        assert!(!current.contains("heartbeat"));
        for value in [false, true] {
            let old = current.replace("boards = true", &format!("boards = true\nheartbeat = {value}"));
            assert_eq!(parse(&old).unwrap(), cfg);
            let saved = with_config(&old, &cfg).unwrap();
            assert!(!saved.contains("heartbeat"), "{saved}");
            assert_eq!(parse(&saved).unwrap(), cfg);
        }
    }

    #[test]
    fn voice_is_off_until_the_file_turns_it_on_and_brings_its_settings_and_keys() {
        let none = toml::from_str::<Config>("").unwrap();
        assert!(!none.experimental.voice);
        assert_eq!(none.voice, VoiceCfg { locale: String::new(), send_on_release: false, tell_every: 20, meetings: false, meetings_folder: String::new(), meeting_account: String::new(), meeting_model: String::new(), meeting_lead: 1, meeting_countdown: 5, meeting_calendars_off: Vec::new() });
        let old = render(&full());
        assert!(!old.contains("\n[voice]\n") && !old.contains("\ntalk = ") && !old.contains("voice = "), "{old}");
        // Turned on in a file from before it: the flag, and the keys held to talk, which the
        // file didn't have.
        let on = Config { experimental: ExperimentalCfg { voice: true, ..Default::default() }, ..full() };
        let out = with_config(&old, &on).unwrap();
        assert!(out.contains("[experimental]\nboards = false\nvoice = true\n"), "{out}");
        let talk = default_shortcuts().talk;
        assert!(out.contains(&format!("talk = \"{talk}\"\ntalk_orchestrator = ")), "{out}");
        assert!(!out.contains("\n[voice]\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);
        // Its settings get their table once one isn't the default, after the experiments.
        let set = Config { voice: VoiceCfg { locale: "en-GB".into(), send_on_release: true, tell_every: 45, meetings: true, meetings_folder: "~/Meetings".into(), meeting_model: "haiku".into(), meeting_lead: 5, meeting_countdown: 15, meeting_calendars_off: vec!["C1".into()], ..VoiceCfg::default() }, ..on.clone() };
        let out = with_config(&out, &set).unwrap();
        assert!(
            out.contains(&format!("{VOICE_COMMENT}[voice]\nlocale = \"en-GB\"\nsend_on_release = true\ntell_every = 45\nmeetings = true\nmeetings_folder = \"~/Meetings\"\nmeeting_account = \"\"\nmeeting_model = \"haiku\"\nmeeting_lead = 5\nmeeting_countdown = 15\nmeeting_calendars_off = [\"C1\"]\n")),
            "{out}"
        );
        assert!(out.find("\n[experimental]\n").unwrap() < out.find("\n[voice]\n").unwrap(), "{out}");
        assert!(out.find("\n[voice]\n").unwrap() < out.find("[[accounts]]").unwrap(), "{out}");
        assert_eq!(parse(&out).unwrap(), set);
        assert_eq!(parse(&render(&set)).unwrap(), set);
        // `on_speakers` is gone: a file that has it still reads, and loses it once written.
        let had = out.replace("meeting_calendars_off = [\"C1\"]\n", "meeting_calendars_off = [\"C1\"]\non_speakers = true\n");
        assert_eq!(parse(&had).unwrap(), set);
        let written = with_config(&had, &set).unwrap();
        assert!(!written.contains("on_speakers") && written.contains("meeting_calendars_off = [\"C1\"]\n"), "{written}");
        // The keys held to talk take nothing while voice is off: another shortcut can have them.
        let talk = default_shortcuts().talk;
        let taken = |voice: bool| Config { shortcuts: ShortcutsCfg { quick_panel: talk.into(), ..ShortcutsCfg::default() }, experimental: ExperimentalCfg { voice, ..Default::default() }, ..full() };
        assert_eq!(check(&taken(false)), Ok(()));
        assert_eq!(check(&taken(true)).unwrap_err(), "[shortcuts] talk is the same keys as quick_panel; one press can only do one of them.");
        // A session told more often than its turns take only queues what it's told.
        let err = check(&Config { voice: VoiceCfg { tell_every: 1, ..VoiceCfg::default() }, ..full() }).unwrap_err();
        assert_eq!(err, "[voice] tell_every is 1; it's in seconds, 5 at the least.");
        let err = check(&Config { voice: VoiceCfg { meeting_lead: 45, ..VoiceCfg::default() }, ..full() }).unwrap_err();
        assert_eq!(err, "[voice] meeting_lead is 45; it's in minutes, 30 at the most.");
        let err = check(&Config { voice: VoiceCfg { meeting_countdown: 90, ..VoiceCfg::default() }, ..full() }).unwrap_err();
        assert_eq!(err, "[voice] meeting_countdown is 90; it's in minutes, 60 at the most.");
        // A meeting's session starts on an account or a routing group there is, or on Auto.
        let err = check(&Config { voice: VoiceCfg { meeting_account: "nobody".into(), ..VoiceCfg::default() }, ..full() }).unwrap_err();
        assert_eq!(err, "[voice] meeting_account is nobody, which is no account or routing group here.");
        for on in ["", "auto", full().accounts[0].name.as_str()] {
            assert!(check(&Config { voice: VoiceCfg { meeting_account: on.into(), ..VoiceCfg::default() }, ..full() }).is_ok(), "{on}");
        }
    }

    #[test]
    fn nudging_by_default_is_off_until_the_file_turns_it_on() {
        assert!(!toml::from_str::<Config>("").unwrap().pull_requests.nudge_by_default);
        let old = render(&full());
        assert!(!old.contains("[pull_requests]"), "{old}");
        assert!(!with_config(&old, &full()).unwrap().contains("[pull_requests]"));
        let on = Config { pull_requests: PullRequestsCfg { nudge_by_default: true, ..Default::default() }, reviews: ReviewsCfg { auto: true, ..ReviewsCfg::default() }, ..full() };
        let out = with_config(&old, &on).unwrap();
        assert!(out.contains(&format!("{PULL_REQUESTS_COMMENT}[pull_requests]\nnudge_by_default = true\n")), "{out}");
        assert!(out.find("[reviews]").unwrap() < out.find("[pull_requests]").unwrap(), "{out}");
        assert!(out.find("[pull_requests]").unwrap() < out.find("[[accounts]]").unwrap(), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);
        // Turned off again, the table stays, saying so.
        let off = with_config(&out, &Config { reviews: on.reviews.clone(), ..full() }).unwrap();
        assert!(off.contains("[pull_requests]\nnudge_by_default = false"), "{off}");
        // What a nudge tells of is everything until the file says otherwise, with or without
        // nudging by default.
        assert_eq!(toml::from_str::<Config>("").unwrap().pull_requests.nudge_about, NudgeAbout::Everything);
        let feedback = Config { pull_requests: PullRequestsCfg { nudge_by_default: false, nudge_about: NudgeAbout::Feedback, ..Default::default() }, ..full() };
        let out = with_config(&old, &feedback).unwrap();
        assert!(out.contains("[pull_requests]\nnudge_by_default = false\nnudge_about = \"feedback\"\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), feedback);
        assert_eq!(parse(&render(&feedback)).unwrap(), feedback);
    }

    #[test]
    fn sounds_are_on_for_what_waits_on_you_and_name_sounds_the_mac_has() {
        let d = toml::from_str::<Config>("").unwrap().sounds;
        let (pop, tink) = crate::os::sound::defaults();
        let glass = crate::os::sound::meeting_default();
        assert_eq!((d.needs_you.as_str(), d.your_turn.as_str(), d.review_requested.as_str(), d.meeting.as_str(), d.volume), (pop, tink, "", glass, 60));
        // A new file says so, before the accounts.
        let new = render(&full());
        assert!(new.contains(&format!("{}[sounds]\nneeds_you = \"{pop}\"\nyour_turn = \"{tink}\"\nreview_requested = \"\"\nmeeting = \"{glass}\"\nvolume = 60\n", sounds_comment())), "{new}");
        assert!(new.find("[sounds]").unwrap() < new.find("[[accounts]]").unwrap(), "{new}");
        // An older file gets the table only once a sound changes.
        let start = new.find(&sounds_comment()).unwrap();
        let old = format!("{}{}", &new[..start - 1], &new[new.find("\n# Harness accounts.").unwrap()..]);
        assert!(!with_config(&old, &full()).unwrap().contains("[sounds]"));
        let mut quieter = full();
        quieter.sounds.your_turn = String::new();
        quieter.sounds.volume = 30;
        let out = with_config(&old, &quieter).unwrap();
        assert!(out.contains(&format!("{}[sounds]\nneeds_you = \"{pop}\"\nyour_turn = \"\"\nreview_requested = \"\"\nmeeting = \"{glass}\"\nvolume = 30\n", sounds_comment())), "{out}");
        assert!(out.find("[sounds]").unwrap() < out.find("[[accounts]]").unwrap(), "{out}");
        assert_eq!(parse(&out).unwrap(), quieter);
        // A sound the Mac doesn't have, and a volume over the Mac's own, are refused.
        let mut kazoo = full();
        kazoo.sounds.review_requested = "Kazoo".into();
        assert!(check(&kazoo).unwrap_err().starts_with("[sounds] review_requested is \"Kazoo\""));
        let mut loud = full();
        loud.sounds.volume = 101;
        assert_eq!(check(&loud).unwrap_err(), "[sounds] volume is 101; it goes from 0 to 100 (percent).");
    }

    #[test]
    fn continuing_after_a_network_error_is_on_unless_the_file_turns_it_off() {
        assert!(toml::from_str::<Config>("").unwrap().sessions.continue_after_network_error);
        let old = render(&full());
        assert!(!old.contains("[sessions]"), "{old}");
        assert!(!with_config(&old, &full()).unwrap().contains("[sessions]"));
        let mut off = full();
        off.sessions.continue_after_network_error = false;
        let out = with_config(&old, &off).unwrap();
        assert!(out.contains(&format!("{SESSIONS_COMMENT}[sessions]\nblock_flagged_sessions = true\ncontinue_after_network_error = false\ncontinue_after_restart = true\nresume_for_sessions_it_started = true")), "{out}");
        assert!(out.find("[sessions]").unwrap() < out.find("[[accounts]]").unwrap(), "{out}");
        assert_eq!(parse(&out).unwrap(), off);
        assert_eq!(parse(&render(&off)).unwrap(), off);
        // Turned back on, the table stays, saying so.
        let on = with_config(&out, &full()).unwrap();
        assert!(on.contains("[sessions]\nblock_flagged_sessions = true\ncontinue_after_network_error = true"), "{on}");
    }

    #[test]
    fn continuing_after_a_sign_in_is_on_unless_the_file_turns_it_off() {
        assert!(toml::from_str::<Config>("").unwrap().sessions.continue_after_sign_in);
        let older: Config = toml::from_str("[sessions]\ncontinue_after_network_error = false\n").unwrap();
        assert!(older.sessions.continue_after_sign_in, "a file from before it has it on");
        let old = render(&full());
        let mut off = full();
        off.sessions.continue_after_sign_in = false;
        let out = with_config(&old, &off).unwrap();
        assert!(out.contains("live_replies = false\ncontinue_after_sign_in = false\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), off);
        assert_eq!(parse(&render(&off)).unwrap(), off);
        // Turned back on, the key stays, saying so; a table written for another setting gets none.
        assert!(with_config(&out, &full()).unwrap().contains("continue_after_sign_in = true"));
        let mut restart = full();
        restart.sessions.continue_after_restart = false;
        assert!(!with_config(&old, &restart).unwrap().contains("continue_after_sign_in ="));
    }

    #[test]
    fn a_bot_leaves_a_signed_out_account_by_itself_unless_the_file_says_to_ask() {
        assert_eq!(toml::from_str::<Config>("").unwrap().sessions.when_bot_signed_out, WhenBotSignedOut::Move);
        // A file from before the setting reads so too, and gets no line for it.
        let old = render(&full());
        assert!(!old.contains("when_bot_signed_out ="), "{old}");
        let asking = Config { sessions: SessionsCfg { when_bot_signed_out: WhenBotSignedOut::Ask, ..SessionsCfg::default() }, ..full() };
        let out = with_config(&old, &asking).unwrap();
        assert!(out.contains("when_bot_signed_out = \"ask\"\n"), "{out}");
        assert_eq!(parse(&out).unwrap().sessions.when_bot_signed_out, WhenBotSignedOut::Ask);
        assert_eq!(parse(&render(&asking)).unwrap(), asking);
        // Put back, the key stays, saying so.
        assert!(with_config(&out, &full()).unwrap().contains("when_bot_signed_out = \"move\"\n"));
        assert!(parse(&"[sessions]\nwhen_bot_signed_out = \"never\"\n".to_string()).is_err());
    }

    #[test]
    fn continuing_after_a_restart_is_on_unless_the_file_turns_it_off() {
        assert!(toml::from_str::<Config>("").unwrap().sessions.continue_after_restart);
        // A file written before the setting has it on, and keeps the others as they were.
        let older: Config = toml::from_str("[sessions]\ncontinue_after_network_error = false\n").unwrap();
        assert!(older.sessions.continue_after_restart && !older.sessions.continue_after_network_error);
        let old = render(&full());
        let mut off = full();
        off.sessions.continue_after_restart = false;
        let out = with_config(&old, &off).unwrap();
        assert!(out.contains("[sessions]\nblock_flagged_sessions = true\ncontinue_after_network_error = true\ncontinue_after_restart = false\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), off);
        assert_eq!(parse(&render(&off)).unwrap(), off);
    }

    #[test]
    fn a_command_tab_closes_after_ten_minutes_unless_the_file_says_otherwise() {
        assert_eq!(toml::from_str::<Config>("").unwrap().apps.close_command_tabs_after, CLOSE_COMMAND_TABS_AFTER);
        let old = render(&full());
        assert!(!old.contains("close_command_tabs_after ="), "the default isn't written: {old}");
        assert!(!with_config(&old, &full()).unwrap().contains("close_command_tabs_after ="));
        let mut never = full();
        never.apps.close_command_tabs_after = 0;
        let out = with_config(&old, &never).unwrap();
        assert!(out.contains("close_command_tabs_after = 0"), "{out}");
        assert_eq!(parse(&out).unwrap(), never);
        assert_eq!(parse(&render(&never)).unwrap(), never);
        // Set back to the default, the line stays, saying so.
        assert!(with_config(&out, &full()).unwrap().contains(&format!("close_command_tabs_after = {CLOSE_COMMAND_TABS_AFTER}")));
    }

    #[test]
    fn sessions_run_in_tmux_only_while_locked_unless_the_file_says_otherwise() {
        assert_eq!(toml::from_str::<Config>("").unwrap().apps.tmux, TmuxUse::WhenLocked);
        let old = render(&full());
        assert!(!old.contains("tmux ="), "the default isn't written: {old}");
        assert!(!with_config(&old, &full()).unwrap().contains("tmux ="));
        for tmux in [TmuxUse::Always, TmuxUse::Never] {
            let mut cfg = full();
            cfg.apps.tmux = tmux;
            let out = with_config(&old, &cfg).unwrap();
            assert!(out.contains(&format!("tmux = \"{}\"", tmux.as_str())), "{out}");
            assert_eq!(parse(&out).unwrap(), cfg);
            assert_eq!(parse(&render(&cfg)).unwrap(), cfg);
        }
        // Set back to the default, the line stays, saying so.
        let mut always = full();
        always.apps.tmux = TmuxUse::Always;
        let out = with_config(&old, &always).unwrap();
        assert!(with_config(&out, &full()).unwrap().contains("tmux = \"when-locked\""));
    }

    #[test]
    fn commands_run_in_codealongs_own_terminals_unless_the_file_says_your_terminal() {
        assert_eq!(toml::from_str::<Config>("").unwrap().apps.run_in, RunIn::Codealong);
        let old = render(&full());
        assert!(!old.contains("run_in ="), "the default isn't written: {old}");
        let mut cfg = full();
        cfg.apps.run_in = RunIn::Terminal;
        let out = with_config(&old, &cfg).unwrap();
        assert!(out.contains("run_in = \"terminal\""), "{out}");
        assert_eq!(parse(&out).unwrap(), cfg);
        assert_eq!(parse(&render(&cfg)).unwrap(), cfg);
    }

    #[test]
    fn resuming_a_session_for_one_it_started_is_on_unless_the_file_turns_it_off() {
        assert!(toml::from_str::<Config>("").unwrap().sessions.resume_for_sessions_it_started);
        // A file written before the setting keeps continuing after a network error as it was.
        let older: Config = toml::from_str("[sessions]\ncontinue_after_network_error = false\n").unwrap();
        assert!(older.sessions.resume_for_sessions_it_started && !older.sessions.continue_after_network_error);
        let old = render(&full());
        let mut off = full();
        off.sessions.resume_for_sessions_it_started = false;
        let out = with_config(&old, &off).unwrap();
        assert!(out.contains("[sessions]\nblock_flagged_sessions = true\ncontinue_after_network_error = true\ncontinue_after_restart = true\nresume_for_sessions_it_started = false"), "{out}");
        assert_eq!(parse(&out).unwrap(), off);
        assert_eq!(parse(&render(&off)).unwrap(), off);
    }

    #[test]
    fn a_done_sessions_worktree_stays_three_days_until_the_file_says_otherwise() {
        assert_eq!(toml::from_str::<Config>("").unwrap().sessions.keep_done_worktrees, 3);
        assert_eq!(toml::from_str::<Config>("[sessions]\nkeep_done_worktrees = 0\n").unwrap().sessions.keep_done_worktrees, 0);
        // The default isn't written.
        let mut three = Config::default();
        three.sessions.hibernate_after = 60;
        assert!(!with_config("", &three).unwrap().contains("keep_done_worktrees ="));
        assert!(!render(&three).contains("keep_done_worktrees ="));
        let mut once = three.clone();
        once.sessions.keep_done_worktrees = 0;
        let out = with_config("", &once).unwrap();
        assert!(out.contains("\nkeep_done_worktrees = 0\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), once);
        assert_eq!(parse(&render(&once)).unwrap(), once);
        // Set back to three days, the line stays, saying so.
        assert!(with_config(&out, &three).unwrap().contains("\nkeep_done_worktrees = 3\n"));
    }

    #[test]
    fn hibernation_is_off_until_the_file_sets_a_wait() {
        assert_eq!(toml::from_str::<Config>("").unwrap().sessions.hibernate_after, 0);
        let old = render(&full());
        assert!(!old.contains("hibernate_after ="), "off isn't written: {old}");
        assert!(!with_config(&old, &full()).unwrap().contains("hibernate_after ="));
        let mut on = full();
        on.sessions.hibernate_after = 120;
        let out = with_config(&old, &on).unwrap();
        assert!(out.contains("\nhibernate_after = 120\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);
        // Turned off again, the line stays, saying so.
        assert!(with_config(&out, &full()).unwrap().contains("\nhibernate_after = 0\n"));
        // A file that turns only this on gets a [sessions] table with it.
        let mut only = Config::default();
        only.sessions.hibernate_after = 60;
        assert_eq!(parse(&with_config("", &only).unwrap()).unwrap().sessions.hibernate_after, 60);
    }

    #[test]
    fn live_replies_are_off_until_the_file_turns_them_on() {
        assert!(!toml::from_str::<Config>("").unwrap().sessions.live_replies);
        let older: Config = toml::from_str("[sessions]\ncontinue_after_restart = false\n").unwrap();
        assert!(!older.sessions.live_replies);
        let mut on = full();
        on.sessions.live_replies = true;
        let out = with_config(&render(&full()), &on).unwrap();
        assert!(out.contains("\nlive_replies = true\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);
    }

    #[test]
    fn chrome_devtools_for_agents_is_off_until_the_file_turns_it_on() {
        assert!(!toml::from_str::<Config>("").unwrap().browser.devtools_mcp);
        let old = render(&full());
        assert!(!old.contains("[browser]"), "{old}");
        assert!(!with_config(&old, &full()).unwrap().contains("[browser]"));
        let mut on = full();
        on.browser.devtools_mcp = true;
        let out = with_config(&old, &on).unwrap();
        assert!(out.contains("[browser]\ndevtools_mcp = true\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);
        // Off again keeps the table, the value changed in place.
        assert!(with_config(&out, &full()).unwrap().contains("[browser]\ndevtools_mcp = false\n"));
        assert!(parse("[browser]\ndevtools_mcp = \"yes\"\n").is_err(), "`codealong config check` says it's wrong");
    }

    #[test]
    fn allowing_chromes_prompt_is_off_until_the_file_turns_it_on() {
        assert!(!toml::from_str::<Config>("").unwrap().browser.allow_own_connections);
        assert!(!parse("[browser]\ndevtools_mcp = true\n").unwrap().browser.allow_own_connections);
        let mut on = full();
        on.browser.allow_own_connections = true;
        let out = with_config(&render(&full()), &on).unwrap();
        assert!(out.contains("[browser]\ndevtools_mcp = false\nallow_own_connections = true\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);
        // Off again keeps it, the value changed in place; a file without it doesn't get it.
        assert!(with_config(&out, &full()).unwrap().contains("allow_own_connections = false\n"));
        let mut mcp = full();
        mcp.browser.devtools_mcp = true;
        assert!(!with_config(&render(&full()), &mcp).unwrap().contains("allow_own_connections ="));
    }

    #[test]
    fn resuming_a_session_for_any_session_is_on_unless_the_file_turns_it_off() {
        assert!(toml::from_str::<Config>("").unwrap().sessions.resume_for_any_session);
        // A file written before the setting has it on, and keeps the others as they were.
        let older: Config = toml::from_str("[sessions]\nresume_for_sessions_it_started = false\n").unwrap();
        assert!(older.sessions.resume_for_any_session && !older.sessions.resume_for_sessions_it_started);
        let old = render(&full());
        let mut off = full();
        off.sessions.resume_for_any_session = false;
        let out = with_config(&old, &off).unwrap();
        assert!(out.contains("\nresume_for_sessions_it_started = true\nresume_for_any_session = false\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), off);
        assert_eq!(parse(&render(&off)).unwrap(), off);
    }

    #[test]
    fn resuming_a_prs_session_for_its_news_is_on_unless_the_file_turns_it_off() {
        assert!(toml::from_str::<Config>("").unwrap().sessions.resume_for_pr_news);
        let older: Config = toml::from_str("[sessions]\nresume_for_any_session = false\n").unwrap();
        assert!(older.sessions.resume_for_pr_news && !older.sessions.resume_for_any_session);
        let mut off = full();
        off.sessions.resume_for_pr_news = false;
        let out = with_config(&render(&full()), &off).unwrap();
        assert!(out.contains("\nresume_for_any_session = true\nresume_for_pr_news = false\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), off);
        assert_eq!(parse(&render(&off)).unwrap(), off);
    }

    #[test]
    fn reviews_are_off_until_the_file_turns_them_on_and_name_an_account_it_has() {
        let none = toml::from_str::<Config>("").unwrap().reviews;
        assert_eq!(none, ReviewsCfg::default());
        assert_eq!((none.auto, none.account.as_str(), none.model.as_str(), none.prompt.as_str(), none.post), (false, "", "", "", ReviewPost::Draft));
        // Someone else's draft that asks for your review is reviewed unless the file says not to.
        assert!(none.drafts);
        let old = render(&full());
        assert!(!old.contains("[reviews]"), "{old}");
        assert!(!with_config(&old, &full()).unwrap().contains("[reviews]"));
        let mut on = full();
        on.reviews = ReviewsCfg { auto: true, account: "claude".into(), model: "opus".into(), effort: String::new(), other_harness: true, drafts: true, prompt: "Start two subagents, on Opus and Sonnet.\nCombine what they find.".into(), start: ReviewStart::Terminal, post: ReviewPost::Comment, submit: ReviewSubmit::ApproveOrComment, auto_approve: false, reviewers: Vec::new(), verify: true, verify_account: String::new(), verify_model: String::new(), own: OwnReviewsCfg::default(), team_instructions: String::new(), never_submit: Vec::new() };
        let out = with_config(&old, &on).unwrap();
        assert!(out.contains(&format!("{REVIEWS_COMMENT}[reviews]\nauto = true\naccount = \"claude\"\nmodel = \"opus\"\nprompt = ")), "{out}");
        assert!(out.find("[reviews]").unwrap() < out.find("[[accounts]]").unwrap(), "{out}");
        assert!(out.contains("\nstart = \"terminal\"\npost = \"comment\""), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);
        // An effort is written once one is picked (after the model in a new file, last in its
        // table in one that has it), and stays as it's cleared.
        let mut hard = on.clone();
        hard.reviews.effort = "xhigh".into();
        hard.reviews.own.effort = "high".into();
        let with_effort = with_config(&out, &hard).unwrap();
        assert!(with_effort.contains("\neffort = \"xhigh\"\n") && with_effort.contains("\neffort = \"high\"\n"), "{with_effort}");
        assert_eq!(parse(&with_effort).unwrap(), hard);
        assert!(render(&hard).contains("model = \"opus\"\neffort = \"xhigh\"\n"));
        assert_eq!(parse(&render(&hard)).unwrap(), hard);
        assert!(with_config(&with_effort, &on).unwrap().contains("\neffort = \"\"\n"));
        let mut bad = hard.clone();
        bad.reviews.effort = "hard".into();
        assert!(check(&bad).unwrap_err().contains("[reviews] effort is \"hard\""));
        // Drafts are written only once they're turned off, and stay written as they're turned on again.
        assert!(!out.contains("drafts ="), "{out}");
        let mut no_drafts = on.clone();
        no_drafts.reviews.drafts = false;
        let without = with_config(&out, &no_drafts).unwrap();
        assert!(without.contains("\ndrafts = false\n"), "{without}");
        assert_eq!(parse(&without).unwrap(), no_drafts);
        assert!(render(&no_drafts).contains("\ndrafts = false\n"));
        assert_eq!(parse(&render(&no_drafts)).unwrap(), no_drafts);
        assert!(with_config(&without, &on).unwrap().contains("\ndrafts = true\n"));
        // Turned off again, the table stays, saying so.
        let off = with_config(&out, &full()).unwrap();
        assert!(off.contains("[reviews]\nauto = false\naccount = \"\"\nmodel = \"\"\nprompt = \"\"\nstart = \"no-terminal\"\npost = \"draft\""), "{off}");
        // A file from before `start` reviews where no terminal opens.
        assert_eq!(parse(&format!("{old}\n[reviews]\nauto = true\n")).unwrap().reviews.start, ReviewStart::NoTerminal);
        // A file from the day several reviewers could be named: the first is the reviewer, and
        // what's gone is dropped as it's saved.
        let then = format!("{old}\n[reviews]\nauto = true\nreviewers = [{{ account = \"codex\", model = \"gpt-5.5\" }}, {{ account = \"claude\" }}]\ncombine = true\ncomment = false\n");
        let read = parse(&then).unwrap().reviews;
        assert_eq!((read.account.as_str(), read.model.as_str(), read.reviewers.len()), ("codex", "gpt-5.5", 0));
        let saved = with_config(&then, &parse(&then).unwrap()).unwrap();
        assert!(!saved.contains("reviewers =") && !saved.contains("combine =") && !saved.contains("comment =") && saved.contains("account = \"codex\""), "{saved}");
        // A file from before `submit`: auto-approving is `submit = "approve"`, written so as it's
        // saved, unless the file says `submit` itself.
        let then = format!("{old}\n[reviews]\nauto = true\nauto_approve = true\n");
        assert_eq!(parse(&then).unwrap().reviews.submit, ReviewSubmit::Approve);
        let saved = with_config(&then, &parse(&then).unwrap()).unwrap();
        assert!(!saved.contains("auto_approve") && saved.contains("submit = \"approve\""), "{saved}");
        assert_eq!(parse(&format!("{old}\n[reviews]\nauto_approve = false\n")).unwrap().reviews.submit, ReviewSubmit::Never);
        assert_eq!(parse(&format!("{old}\n[reviews]\nauto_approve = true\nsubmit = \"never\"\n")).unwrap().reviews.submit, ReviewSubmit::Never);
        assert_eq!(parse(&format!("{old}\n[reviews]\nsubmit = \"approve-or-request-changes\"\n")).unwrap().reviews.submit, ReviewSubmit::ApproveOrRequestChanges);
        // Each reads back as it's written.
        for s in [ReviewSubmit::Never, ReviewSubmit::Approve, ReviewSubmit::ApproveOrRequestChanges, ReviewSubmit::ApproveOrComment, ReviewSubmit::RequestChanges, ReviewSubmit::Comment] {
            assert_eq!(parse(&format!("{old}\n[reviews]\nsubmit = \"{}\"\n", s.as_str())).unwrap().reviews.submit, s);
        }
        // An account that isn't listed can't review, nor a model name that can't be typed.
        assert_eq!(check(&on), Ok(()));
        let mut bad = on.clone();
        bad.reviews.account = "claude9".into();
        assert!(check(&bad).unwrap_err().contains("claude9"));
        let mut bad = on.clone();
        bad.reviews.model = "opus; rm".into();
        assert!(check(&bad).unwrap_err().contains("isn't a model name"));
    }

    #[test]
    fn a_repos_table_is_saved_value_by_value_and_goes_once_empty() {
        let old = render(&full());
        let mut on = full();
        let key = repo_key("sprucehq/web");
        on.repos.insert(key.clone(), RepoCfg { reviews: ReviewsPatch { post: Some(ReviewPost::None), own: OwnReviewsPatch { auto: Some(true), ..OwnReviewsPatch::default() }, ..ReviewsPatch::default() }, ..RepoCfg::default() });
        let out = with_config(&old, &on).unwrap();
        assert!(out.contains(&format!("\n{REPOS_COMMENT}[repos.\"github.com/sprucehq/web\".reviews]\npost = \"none\"\n")), "{out}");
        assert!(out.contains("[repos.\"github.com/sprucehq/web\".reviews.own]\nauto = true\n"), "{out}");
        assert!(!out.contains("[repos]") && !out.contains("[repos.\"github.com/sprucehq/web\"]\n"), "only the tables with values get a header: {out}");
        assert!(out.find("[[projects]]").unwrap() < out.find("[repos.").unwrap() && out.find("[repos.").unwrap() < out.find("[debug]").unwrap(), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);

        // A comment beside a value stays as the value changes; a value no longer set goes.
        let commented = out.replace("post = \"none\"\n", "post = \"none\" # quiet here\n");
        let mut next = on.clone();
        let repo = next.repos.get_mut(&key).unwrap();
        repo.reviews.post = Some(ReviewPost::Draft);
        repo.reviews.own.auto = None;
        repo.pull_requests.nudge_about = Some(NudgeAbout::Feedback);
        let again = with_config(&commented, &next).unwrap();
        assert!(again.contains("post = \"draft\" # quiet here\n"), "{again}");
        assert!(!again.contains("reviews.own]"), "{again}");
        assert!(again.contains("[repos.\"github.com/sprucehq/web\".pull_requests]\nnudge_about = \"feedback\"\n"), "{again}");
        assert_eq!(parse(&again).unwrap(), next);

        // Nothing set for it: the table goes, and [repos] with it.
        next.repos.insert(key, RepoCfg::default());
        let gone = with_config(&again, &next).unwrap();
        assert!(!gone.contains("[repos."), "{gone}");
        assert_eq!(parse(&gone).unwrap().repos, BTreeMap::new());
    }

    /// A table with only `[reviews.own]` values, as turning on reviews of your own PRs for one repo
    /// makes, is written whole, under a header of its own.
    #[test]
    fn a_repos_table_with_only_reviews_of_your_own_prs_is_saved() {
        let mut on = full();
        let key = repo_key("sprucehq/web");
        on.repos.insert(key.clone(), RepoCfg { reviews: ReviewsPatch { own: OwnReviewsPatch { auto: Some(true), drafts: Some(true), ..OwnReviewsPatch::default() }, ..ReviewsPatch::default() }, ..RepoCfg::default() });
        let out = with_config(&render(&full()), &on).unwrap();
        assert!(out.contains(&format!("\n{REPOS_COMMENT}[repos.\"github.com/sprucehq/web\".reviews.own]\nauto = true\ndrafts = true\n")), "{out}");
        assert!(!out.contains("[repos.\"github.com/sprucehq/web\".reviews]\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        let taken = with_suggestions(&render(&full()), "sprucehq/web", &on.repos[&key]).unwrap();
        assert_eq!(parse(&taken).unwrap().repos, on.repos);
        // A value of its own later gives [reviews] its header.
        let mut more = on.clone();
        more.repos.get_mut(&key).unwrap().reviews.post = Some(ReviewPost::None);
        let again = with_config(&out, &more).unwrap();
        assert!(again.contains("[repos.\"github.com/sprucehq/web\".reviews]\npost = \"none\"\n"), "{again}");
        assert_eq!(parse(&again).unwrap(), more);
        // And losing it takes the header away again.
        let back = with_config(&again, &on).unwrap();
        assert!(!back.contains("[repos.\"github.com/sprucehq/web\".reviews]\n"), "{back}");
        assert_eq!(parse(&back).unwrap(), on);
    }

    #[test]
    fn taking_the_teams_suggestions_writes_them_into_your_table_for_the_repo() {
        let text = render(&full());
        let first = RepoCfg { reviews: ReviewsPatch { auto: Some(true), ..ReviewsPatch::default() }, ..RepoCfg::default() };
        let out = with_suggestions(&text, "sprucehq/web", &first).unwrap();
        assert_eq!(parse(&out).unwrap().repos[&repo_key("sprucehq/web")], first);
        // Another later keeps what's there and adds to it.
        let more = RepoCfg { pull_requests: PullRequestsPatch { nudge_by_default: Some(true), nudge_about: None, ..Default::default() }, ..RepoCfg::default() };
        let out = with_suggestions(&out, "sprucehq/web", &more).unwrap();
        assert_eq!(parse(&out).unwrap().repos[&repo_key("sprucehq/web")], first.with(&more));
        assert!(out.starts_with(&text[..text.find(&debug_comment()).unwrap()]), "the rest stays as written");
    }

    #[test]
    fn a_repos_table_names_a_repo_and_accounts_and_models_you_have() {
        let mut cfg = full();
        cfg.repos.insert("github.com/sprucehq/web".into(), RepoCfg { reviews: ReviewsPatch { account: Some("codex".into()), model: Some("opus".into()), ..ReviewsPatch::default() }, ..RepoCfg::default() });
        assert_eq!(check(&cfg), Ok(()));
        cfg.repos.insert("github.com/sprucehq/web".into(), RepoCfg { reviews: ReviewsPatch { own: OwnReviewsPatch { account: Some("codex9".into()), ..OwnReviewsPatch::default() }, ..ReviewsPatch::default() }, ..RepoCfg::default() });
        assert!(check(&cfg).unwrap_err().contains("sprucehq/web's [reviews.own] account is \"codex9\""));
        cfg.repos.clear();
        cfg.repos.insert("sprucehq/web".into(), RepoCfg::default());
        assert!(check(&cfg).unwrap_err().contains("name it as github.com/owner/name"));
    }

    #[test]
    fn reviews_of_your_own_prs_are_a_table_of_their_own_under_reviews() {
        let none = toml::from_str::<Config>("").unwrap().reviews.own;
        assert_eq!(none, OwnReviewsCfg::default());
        // Three automatic rounds a PR, and three handbacks in a row to one session.
        assert_eq!(none.max_rounds, 3);
        // Each review goes back to the PR's session unless that's turned off, and drafts wait.
        assert!(none.send && !none.auto && !none.drafts && none.other_harness);
        let old = render(&full());
        let mut on = full();
        on.reviews.own = OwnReviewsCfg { auto: true, account: "codex".into(), model: "gpt-5.5".into(), effort: String::new(), other_harness: true, prompt: "Look hard at the tests.".into(), send: true, send_comments: false, max_rounds: default_own_max_rounds(), drafts: false, team_instructions: String::new() };
        let out = with_config(&old, &on).unwrap();
        assert!(out.contains(&format!("{OWN_REVIEWS_COMMENT}[reviews.own]\nauto = true\naccount = \"codex\"\nmodel = \"gpt-5.5\"\nprompt = \"Look hard at the tests.\"\nsend = true\ndrafts = false")), "{out}");
        // Right after [reviews], whose own lines stay as they were.
        assert!(out.find("[reviews]\nauto = false").unwrap() < out.find("[reviews.own]").unwrap() && out.find("[reviews.own]").unwrap() < out.find("[[accounts]]").unwrap(), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);
        // Kept as it's changed, sending turned off and drafts on.
        let mut quiet = on.clone();
        quiet.reviews.own.send = false;
        quiet.reviews.own.drafts = true;
        let again = with_config(&out, &quiet).unwrap();
        assert_eq!(again.matches("\n[reviews.own]\n").count(), 1, "{again}");
        assert!(again.contains("send = false\ndrafts = true"), "{again}");
        assert_eq!(parse(&again).unwrap(), quiet);
        let mut bad = on.clone();
        bad.reviews.own.account = "codex9".into();
        assert!(check(&bad).unwrap_err().contains("[reviews.own] account"));
    }

    #[test]
    fn routing_groups_and_other_harness_are_checked_and_saved() {
        let mut cfg = full();
        cfg.routing = RoutingCfg {
            auto: "reviewers".into(),
            prompt: "Prefer fast models for small edits.".into(),
            buffer: Some(10),
            groups: vec![
                RoutingGroupCfg {
                    name: "reviewers".into(),
                    strategy: RoutingStrategy::AlternateHarness,
                    members: vec![GroupMemberCfg { account: "claude".into(), model: "opus".into(), effort: String::new() }, GroupMemberCfg { account: "codex".into(), model: String::new(), effort: String::new() }],
                    ..RoutingGroupCfg::default()
                },
                // A fallback group's members keep their order, and their effort.
                RoutingGroupCfg {
                    name: "overflow".into(),
                    strategy: RoutingStrategy::Fallback,
                    members: vec![GroupMemberCfg { account: "codex".into(), model: String::new(), effort: "xhigh".into() }, GroupMemberCfg { account: "claude".into(), model: "sonnet".into(), effort: "high".into() }],
                    ..RoutingGroupCfg::default()
                },
                RoutingGroupCfg {
                    name: "balanced".into(),
                    strategy: RoutingStrategy::Pace,
                    members: vec![GroupMemberCfg { account: "claude".into(), model: String::new(), effort: String::new() }, GroupMemberCfg { account: "codex".into(), model: String::new(), effort: String::new() }],
                    ..RoutingGroupCfg::default()
                },
            ],
        };
        cfg.reviews.account = "reviewers".into();
        cfg.reviews.other_harness = false;
        cfg.reviews.own.account = "reviewers".into();
        cfg.reviews.own.other_harness = false;
        assert_eq!(check(&cfg), Ok(()));
        let out = with_config(&render(&full()), &cfg).unwrap();
        assert_eq!(parse(&out).unwrap(), cfg);
        assert_eq!(parse(&render(&cfg)).unwrap(), cfg);

        let mut collision = cfg.clone();
        collision.routing.groups[0].name = "claude".into();
        assert!(check(&collision).unwrap_err().contains("same name as an account"));
        let mut bad_auto = cfg.clone();
        bad_auto.routing.auto = "missing".into();
        assert!(check(&bad_auto).unwrap_err().contains("[routing] auto"));
        let mut no_level = cfg.clone();
        no_level.routing.groups[1].members[1].effort = "ultra".into();
        assert!(check(&no_level).unwrap_err().contains("claude takes low, medium, high, xhigh, max"), "{:?}", check(&no_level));
        let mut wide = cfg.clone();
        wide.routing.buffer = Some(60);
        assert!(check(&wide).unwrap_err().contains("[routing] buffer"));
        // Back to the default, the line goes.
        let mut unset = cfg.clone();
        unset.routing.buffer = None;
        let out = with_config(&render(&cfg), &unset).unwrap();
        assert!(!out.contains("buffer ="), "{out}");
        assert_eq!(parse(&out).unwrap(), unset);
    }

    /// Boundaries are disjoint sets of accounts; any routing group whose members sit inside a
    /// boundary saves cleanly, overlapping boundaries are refused, and a routing group that shares
    /// a boundary's name must keep all its members inside that boundary.
    #[test]
    fn boundaries_are_disjoint_and_round_trip() {
        let mut cfg = full();
        for name in ["atlas-team", "kestrel-team", "orbit-team"] {
            cfg.accounts.push(AccountCfg { name: name.into(), home: format!("~/.{name}"), ..cfg.accounts[0].clone() });
        }
        let boundary = |name: &str, accounts: &[&str]| BoundaryCfg {
            name: name.into(),
            accounts: accounts.iter().map(|a| (*a).into()).collect(),
            ..BoundaryCfg::default()
        };
        let member = |a: &str| GroupMemberCfg { account: a.into(), ..GroupMemberCfg::default() };
        cfg.boundaries = vec![boundary("northwind", &["atlas-team", "kestrel-team", "codex"])];
        cfg.routing.groups = vec![
            RoutingGroupCfg { name: "northwind".into(), members: vec![member("atlas-team"), member("kestrel-team"), member("codex")], ..RoutingGroupCfg::default() },
            RoutingGroupCfg { name: "northwind-claude".into(), members: vec![member("atlas-team"), member("kestrel-team")], ..RoutingGroupCfg::default() },
        ];
        assert_eq!(check(&cfg), Ok(()));
        let out = with_config(&render(&full()), &cfg).unwrap();
        assert_eq!(parse(&out).unwrap(), cfg);

        // Two boundaries sharing an account are refused.
        cfg.boundaries.push(boundary("orbit", &["kestrel-team", "orbit-team"]));
        assert_eq!(
            check(&cfg).unwrap_err(),
            "kestrel-team is in two boundaries, northwind and orbit: each account can belong to at most one boundary."
        );
        cfg.boundaries.pop();

        // A routing group sharing a boundary's name cannot include an outside account.
        cfg.routing.groups[0].members.push(member("orbit-team"));
        assert!(check(&cfg).unwrap_err().contains("shares the name of boundary northwind"));
        cfg.routing.groups[0].members.pop();

        // Emblems override accepts "emoji", "none", or one of its own accounts.
        cfg.boundaries[0].emblems = Some("codex".into());
        assert_eq!(check(&cfg), Ok(()));
        cfg.boundaries[0].emblems = Some("emoji".into());
        assert_eq!(check(&cfg), Ok(()));
        cfg.boundaries[0].emblems = Some("none".into());
        assert_eq!(check(&cfg), Ok(()));
        // What's in config.toml alone stays through a save.
        cfg.boundaries[0].session_link = true;
        cfg.boundaries[0].send_to_machines = true;
        cfg.boundaries[0].share_teams = vec![cfg.projects[0].name.clone()];
        assert_eq!(check(&cfg), Ok(()));
        let out = with_config(&out, &cfg).unwrap();
        assert!(out.contains("session_link = true") && out.contains("send_to_machines = true"), "{out}");
        assert!(out.contains("share_teams = [\""), "{out}");
        assert_eq!(parse(&out).unwrap(), cfg);
        cfg.boundaries[0].share_teams = vec!["Unknown".into()];
        assert!(check(&cfg).unwrap_err().contains("isn't one of the [[projects]]"));
        cfg.boundaries[0].share_teams = vec![cfg.projects[0].name.clone(), cfg.projects[0].name.clone()];
        assert!(check(&cfg).unwrap_err().contains("twice"));
        cfg.boundaries[0].share_teams.clear();
        cfg.boundaries[0].emblems = Some("orbit-team".into());
        assert!(check(&cfg).unwrap_err().contains("use \"emoji\", \"none\", or one of its own accounts"));
    }

    /// A project's `default` is the group Auto starts from there, over `[routing] auto`; it's
    /// saved with the project and has to name a group.
    #[test]
    fn a_projects_default_group_is_autos_there() {
        let mut cfg = full();
        cfg.routing.auto = "everyone".into();
        cfg.routing.groups = vec![
            RoutingGroupCfg { name: "everyone".into(), ..RoutingGroupCfg::default() },
            RoutingGroupCfg { name: "work".into(), members: vec![GroupMemberCfg { account: "codex".into(), model: String::new(), effort: String::new() }], ..RoutingGroupCfg::default() },
        ];
        cfg.projects[0].default = Some("work".into());
        let (with, without) = (cfg.projects[0].name.clone(), cfg.projects[1].name.clone());
        assert_eq!(auto_group(&cfg, Some(&with)), "work");
        assert_eq!(auto_group(&cfg, Some(&without)), "everyone", "a project without one goes by [routing] auto");
        assert_eq!(auto_group(&cfg, None), "everyone");
        assert_eq!(auto_group(&cfg, Some("Elsewhere")), "everyone");
        assert_eq!(check(&cfg), Ok(()));
        let out = with_config(&render(&full()), &cfg).unwrap();
        assert!(out.contains("default = \"work\""), "{out}");
        assert_eq!(parse(&out).unwrap(), cfg);

        let mut missing = cfg.clone();
        missing.projects[0].default = Some("gone".into());
        assert!(check(&missing).unwrap_err().contains("'s default is \"gone\""), "{:?}", check(&missing));
        let mut cleared = cfg.clone();
        cleared.projects[0].default = None;
        assert!(!with_config(&out, &cleared).unwrap().contains("default = "));
    }

    #[test]
    fn search_days_are_added_when_changed_and_capped() {
        let old = render(&full()).replace(&format!("\n{SEARCH_COMMENT}[search]\ndays = 14\n"), "");
        assert!(!old.contains("[search]"), "{old}");
        assert!(!with_config(&old, &full()).unwrap().contains("[search]"));
        let mut week = full();
        week.search.days = 7;
        let out = with_config(&old, &week).unwrap();
        assert!(out.contains("[search]\ndays = 7"), "{out}");
        assert!(out.find("[search]").unwrap() > out.find("[shortcuts]").unwrap() && out.find("[search]").unwrap() < out.find("[[accounts]]").unwrap(), "{out}");
        assert_eq!(toml::from_str::<Config>(&out).unwrap().search.days, 7);
        assert_eq!(toml::from_str::<Config>("").unwrap().search.days, 14);
        week.search.days = 30;
        assert!(check(&week).unwrap_err().contains("[search] days"));
    }

    #[test]
    fn decisions_are_added_after_the_shortcuts_only_once_something_is_on() {
        let text = render(&full());
        assert!(!text.contains("[decisions]"), "{text}");
        assert!(!with_config(&text, &full()).unwrap().contains("[decisions]"));
        let mut on = full();
        on.decisions.sessions = true;
        let out = with_config(&text, &on).unwrap();
        let shortcuts = out.find("[shortcuts]").unwrap();
        let table = out.find(&format!("{DECISIONS_COMMENT}[decisions]\nquick_panel = false\nsessions = true\ntodos = false\npull_requests = false\n")).unwrap_or_else(|| panic!("{out}"));
        assert!(table > shortcuts && table < out.find("[[accounts]]").unwrap(), "{out}");
        // Turned off again, the table stays and says so.
        assert!(with_config(&out, &full()).unwrap().contains("sessions = false\n"));
        assert_eq!(parse(&out).unwrap().decisions, on.decisions);
        // Its models after it, a project's model in its table, and back.
        on.decisions.default = "none".into();
        on.decisions.models = vec![DecisionModelCfg { name: "luna".into(), provider: "openai".into(), model: "gpt-6-luna".into(), fallback: Some("jev".into()) }];
        on.projects[0].decisions = Some("luna".into());
        let out = with_config(&out, &on).unwrap();
        // A line the table didn't have goes at its end, as every table's does.
        assert!(out.contains("pull_requests = false\ndefault = \"none\"\n"), "{out}");
        assert!(out.contains("[[decisions.models]]\nname = \"luna\"\nprovider = \"openai\"\nmodel = \"gpt-6-luna\"\nfallback = \"jev\"\n"), "{out}");
        assert!(out.contains("decisions = \"luna\"\n"), "{out}");
        let back = parse(&out).unwrap();
        assert_eq!((&back.decisions, &back.projects), (&on.decisions, &on.projects));
        assert_eq!(parse(&render(&on)).unwrap().decisions, on.decisions);
        // Taken out again, the models go.
        on.decisions.models.clear();
        on.projects[0].decisions = None;
        on.decisions.default = "jev".into();
        assert!(!with_config(&out, &on).unwrap().contains("decisions.models"));
    }

    #[test]
    fn an_old_jev_table_is_read_as_decisions_and_gives_way_to_them_in_its_place() {
        // As a file from before has it, Jev on its own default model.
        let old = after_shortcuts("\n# What Codealong asks TypeSafe's Jev.\n[jev]\nmodel = \"jev-preview\"\nquick_panel = true\nsessions = true\ntodos = true\npull_requests = true\nprompts = true\n");
        let cfg = parse(&old).unwrap();
        let d = &cfg.decisions;
        assert!(d.quick_panel && d.sessions && d.todos && d.pull_requests && d.prompts);
        assert_eq!((d.default.as_str(), d.models.len(), cfg.jev.as_ref()), ("jev", 0, None));
        assert_eq!(crate::decisions::model_named(&cfg, "jev").map(|m| m.model), Some("jev-preview".to_string()));
        let out = with_config(&old, &cfg).unwrap();
        assert!(!out.contains("[jev]") && !out.contains("TypeSafe's Jev.\n"), "{out}");
        let table = out.find("[decisions]\nquick_panel = true\nsessions = true\ntodos = true\npull_requests = true\nprompts = true\n").unwrap_or_else(|| panic!("{out}"));
        assert!(table > out.find("[shortcuts]").unwrap() && table < out.find("[[accounts]]").unwrap(), "{out}");
        assert_eq!(parse(&out).unwrap().decisions, cfg.decisions);
        // Another model of Jev's is Jev's entry.
        let pinned = parse(&old.replace("model = \"jev-preview\"", "model = \"jev-1.13.0\"")).unwrap();
        assert_eq!(pinned.decisions.models, [DecisionModelCfg { name: "jev".into(), provider: "typesafe".into(), model: "jev-1.13.0".into(), fallback: None }]);
        let out = with_config(&old, &pinned).unwrap();
        assert!(out.contains("[[decisions.models]]\nname = \"jev\"\nprovider = \"typesafe\"\nmodel = \"jev-1.13.0\"\n"), "{out}");
        // With [decisions] in the file too, it has the say.
        let both = format!("{old}\n[decisions]\nsessions = false\n");
        let cfg = parse(&both).unwrap();
        assert!(!cfg.decisions.sessions && !cfg.decisions.quick_panel);
    }

    #[test]
    fn decision_models_are_checked_with_what_names_them() {
        let model = |name: &str, provider: &str, fallback: Option<&str>| DecisionModelCfg { name: name.into(), provider: provider.into(), model: "m".into(), fallback: fallback.map(String::from) };
        let with = |models: Vec<DecisionModelCfg>| {
            let mut cfg = full();
            cfg.decisions.models = models;
            cfg
        };
        assert_eq!(check(&with(vec![model("luna", "openai", Some("jev")), model("sol", "gemini", Some("luna"))])), Ok(()));
        let refused = |cfg: &Config, says: &str| {
            let e = check(cfg).unwrap_err();
            assert!(e.contains(says), "{e}");
        };
        refused(&with(vec![model("luna", "anthropic", None)]), "provider is \"anthropic\"");
        refused(&with(vec![model("jev", "openai", None)]), "jev is TypeSafe's");
        refused(&with(vec![model("none", "openai", None)]), "can't be named \"none\"");
        refused(&with(vec![model("luna", "openai", None), model("luna", "gemini", None)]), "Two decision models are named luna");
        refused(&with(vec![model("luna", "openai", Some("sol"))]), "fallback is \"sol\"");
        refused(&with(vec![model("luna", "openai", Some("luna"))]), "fallback is \"luna\"");
        refused(&with(vec![model("luna", "openai", Some("sol")), model("sol", "gemini", Some("luna"))]), "come back to luna");
        refused(&with(vec![DecisionModelCfg { model: " ".into(), ..model("luna", "openai", None) }]), "names no model");
        let mut cfg = with(vec![model("luna", "openai", None)]);
        cfg.decisions.default = "sol".into();
        refused(&cfg, "[decisions] default is \"sol\"");
        cfg.decisions.default = "none".into();
        cfg.projects[0].decisions = Some("sol".into());
        refused(&cfg, "decisions is \"sol\"");
        cfg.projects[0].decisions = Some("luna".into());
        assert_eq!(check(&cfg), Ok(()));
        cfg.boundaries.push(BoundaryCfg { name: "work".into(), accounts: vec!["claude".into()], decisions: Some("sol".into()), ..Default::default() });
        refused(&cfg, "Boundary work's decisions is \"sol\"");
        cfg.boundaries[0].decisions = Some("luna".into());
        assert_eq!(check(&cfg), Ok(()));
    }

    #[test]
    fn emblems_have_a_table_of_their_own_that_an_old_jev_switch_folds_into() {
        let text = render(&full());
        assert!(!text.contains("[emblems]"), "{text}");
        let mut on = full();
        on.emblems.kind = EmblemKind::Emoji;
        let out = with_config(&text, &on).unwrap();
        assert!(out.contains(&format!("{EMBLEMS_COMMENT}[emblems]\nkind = \"emoji\"\n")), "{out}");
        assert_eq!(parse(&out).unwrap().emblems, on.emblems);
        on.emblems = EmblemsCfg { kind: EmblemKind::Drawn, account: "codex".into(), prompt: "Pixel art, 16 by 16.".into() };
        let out = with_config(&out, &on).unwrap();
        assert!(out.contains("[emblems]\nkind = \"drawn\"\naccount = \"codex\"\nprompt = \"Pixel art, 16 by 16.\"\n"), "{out}");
        assert_eq!(parse(&out).unwrap().emblems, on.emblems);
        assert_eq!(render(&on).matches("[emblems]").count(), 1);
        // `[jev] emblems = true` from before is emoji, and is written as the table.
        let old = format!("{text}\n[jev]\nmodel = \"jev-preview\"\nemblems = true\n");
        let cfg = parse(&old).unwrap();
        assert_eq!((cfg.emblems.kind, cfg.jev.is_none()), (EmblemKind::Emoji, true));
        let out = with_config(&old, &cfg).unwrap();
        assert!(!out.contains("emblems = true") && out.contains("[emblems]\nkind = \"emoji\"\n"), "{out}");
        // A table of its own wins over the old switch.
        assert_eq!(parse(&format!("{old}\n[emblems]\nkind = \"off\"\n")).unwrap().emblems.kind, EmblemKind::Off);
    }

    /// Drawn emblems go to the account named while it can draw, else the first that can; none
    /// that can refuses no save, so an account can be turned off or removed whatever emblems are.
    #[test]
    fn drawn_emblems_go_to_the_account_named_or_the_first_that_draws() {
        let mut cfg = full();
        cfg.emblems.kind = EmblemKind::Drawn;
        let drawer = |cfg: &Config| crate::harness::drawing_account(cfg).map(|a| a.name.clone());
        assert_eq!(drawer(&cfg).as_deref(), Some("codex"));
        cfg.accounts.push(AccountCfg { name: "codex2".into(), home: "~/.codex2".into(), ..cfg.accounts[1].clone() });
        cfg.emblems.account = "codex2".into();
        assert_eq!(drawer(&cfg).as_deref(), Some("codex2"));
        cfg.accounts[2].disabled = true;
        assert_eq!(drawer(&cfg).as_deref(), Some("codex"), "turned off, the first that can");
        cfg.emblems.account = "claude".into();
        assert_eq!(drawer(&cfg).as_deref(), Some("codex"), "one that can't draw, the first that can");
        cfg.accounts.retain(|a| a.harness != "codex");
        assert_eq!(drawer(&cfg), None);
        assert!(check(&cfg).is_ok());
    }

    #[test]
    fn an_old_router_table_turns_the_quick_panel_on_and_gives_way_to_decisions() {
        let old = format!("{}\n[router]\nenabled = true\nmodel = \"jev-1.13.0\"\n", render(&full()));
        let cfg = parse(&old).unwrap();
        assert!(cfg.decisions.quick_panel && !cfg.decisions.sessions);
        assert_eq!(crate::decisions::model_named(&cfg, "jev").map(|m| m.model), Some("jev-1.13.0".to_string()));
        let out = with_config(&old, &cfg).unwrap();
        assert!(!out.contains("[router]") && out.contains("[decisions]\nquick_panel = true\n"), "{out}");
        assert!(out.contains("[[decisions.models]]\nname = \"jev\"\nprovider = \"typesafe\"\nmodel = \"jev-1.13.0\"\n"), "{out}");
    }

    #[test]
    fn checks_what_the_form_and_the_text_can_save() {
        assert!(check(&full()).is_ok());
        let mut bad = full();
        bad.projects[1].name = "Spruce".into();
        assert!(check(&bad).unwrap_err().contains("Two projects"));
        let mut bad = full();
        bad.projects[0].repos.push(" ".into());
        assert!(check(&bad).unwrap_err().contains("empty"));
        let mut bad = full();
        bad.projects[0].chrome_profile = Some(" ".into());
        assert!(check(&bad).unwrap_err().contains("chrome_profile is empty"));
        let mut bad = full();
        bad.scan.push(String::new());
        assert!(check(&bad).is_err());
        assert!(parse("scan = [").unwrap_err().to_string().contains("expected"));
        assert!(parse("[[accounts]]\nname = \"a b\"\nharness = \"claude\"\nhome = \"~/.claude\"\n").is_err());
        assert_eq!(parse(&render(&full())).unwrap(), full());
    }

    #[test]
    fn checks_the_shortcut() {
        // Linux's defaults are keys of their own too.
        assert!(crate::os::as_if(crate::os::Os::Linux, || check(&full())).is_ok());
        let _mac = crate::os::AsIf::new(crate::os::Os::MacOs);
        let mut cfg = full();
        // macOS's sounds aren't on every computer the test runs on.
        cfg.sounds.needs_you = String::new();
        cfg.sounds.your_turn = String::new();
        cfg.sounds.meeting = String::new();
        for ok in ["Option+Cmd+/", "Option+Shift+Space", "Cmd+Ctrl+K", "ctrl+alt+space", "F18", ""] {
            cfg.shortcuts.quick_panel = ok.into();
            assert!(check(&cfg).is_ok(), "{ok:?}: {:?}", check(&cfg));
        }
        for bad in ["Space", "Shift+K", "Cmd+Shift", "Option+Shift+Spacebar", "Cmd+Tab"] {
            cfg.shortcuts.quick_panel = bad.into();
            let err = check(&cfg).unwrap_err();
            assert!(err.starts_with("[shortcuts] quick_panel: "), "{bad:?}: {err}");
        }
        cfg.shortcuts.quick_panel = default_shortcuts().quick_panel.into();
        cfg.shortcuts.waiting = "Cmd+K".into();
        assert!(check(&cfg).unwrap_err().starts_with("[shortcuts] waiting: "));
        // One press can't do both, however it's written; both off is fine.
        cfg.shortcuts.waiting = "cmd+option+/".into();
        assert_eq!(check(&cfg).unwrap_err(), "[shortcuts] waiting is the same keys as quick_panel; one press can only do one of them.");
        cfg.shortcuts.waiting = default_shortcuts().waiting.into();
        cfg.shortcuts.improve = "Option+Cmd+.".into();
        assert!(check(&cfg).unwrap_err().starts_with("[shortcuts] improve is the same keys as waiting"));
        cfg.shortcuts.improve = "Cmd+I".into();
        assert!(check(&cfg).unwrap_err().starts_with("[shortcuts] improve: "));
        cfg.shortcuts.improve = default_shortcuts().improve.into();
        cfg.shortcuts.main_window = "Option+Cmd+,".into();
        assert!(check(&cfg).unwrap_err().starts_with("[shortcuts] main_window is the same keys as improve"));
        cfg.shortcuts.main_window = "M".into();
        assert!(check(&cfg).unwrap_err().starts_with("[shortcuts] main_window: "));
        cfg.shortcuts.main_window = default_shortcuts().main_window.into();
        cfg.shortcuts.chat = "Option+Cmd+;".into();
        assert!(check(&cfg).unwrap_err().starts_with("[shortcuts] main_window is the same keys as chat"));
        cfg.shortcuts = ShortcutsCfg { quick_panel: String::new(), chat: String::new(), waiting: String::new(), improve: String::new(), main_window: String::new(), talk: String::new(), talk_orchestrator: String::new(), listen: String::new() };
        assert!(check(&cfg).is_ok());
    }

    #[test]
    fn a_folder_goes_into_a_project_of_its_own_or_the_one_asked() {
        let text = "scan = [\"~/projects\"]\n\n# Mine.\n[[projects]]\nname = \"Atlas\"\nrepos = [\"github.com/atlas/*\"]\nfolders = []\nchrome_profile = \"Work\"\n";
        let (out, project) = with_folder(text, "~/projects/kestrel", None).unwrap();
        assert_eq!(project, "kestrel");
        let cfg = parse(&out).unwrap();
        assert_eq!(cfg.projects.iter().map(|p| (p.name.as_str(), p.folders.clone())).collect::<Vec<_>>(), [("Atlas", vec![]), ("kestrel", vec!["~/projects/kestrel".to_string()])]);
        assert!(out.starts_with("scan = [\"~/projects\"]\n\n# Mine.\n[[projects]]\nname = \"Atlas\""), "the rest stays as written: {out}");
        assert_eq!(cfg.projects[0].chrome_profile.as_deref(), Some("Work"));

        let (out, project) = with_folder(text, "~/projects/kestrel", Some("Atlas")).unwrap();
        assert_eq!(project, "Atlas");
        assert_eq!(parse(&out).unwrap().projects[0].folders, ["~/projects/kestrel"]);
        assert!(with_folder(text, "~/projects/kestrel", Some("Gone")).unwrap_err().to_string().contains("no project named Gone"));
    }

    #[test]
    fn a_folder_a_project_lists_stays_there_and_one_named_alike_joins_it() {
        let text = "[[projects]]\nname = \"Atlas\"\nrepos = []\nfolders = [\"~/work/notes\"]\n\n[[projects]]\nname = \"kestrel\"\nrepos = [\"github.com/me/kestrel\"]\nfolders = []\n";
        let (out, project) = with_folder(text, "~/work/notes", Some("kestrel")).unwrap();
        assert_eq!((out.as_str(), project.as_str()), (text, "Atlas"), "nothing changes");
        let (out, project) = with_folder(text, "~/code/kestrel", None).unwrap();
        assert_eq!(project, "kestrel");
        let cfg = parse(&out).unwrap();
        assert_eq!(cfg.projects.len(), 2);
        assert_eq!(cfg.projects[1].folders, ["~/code/kestrel"]);
        assert_eq!(project_with_folder(&cfg.projects, &expand("~/code/kestrel")).map(|p| p.name.as_str()), Some("kestrel"));
        assert!(project_with_folder(&cfg.projects, &expand("~/code")).is_none(), "only the folder itself");
    }

    #[test]
    fn experiment_presets_parse_without_eval_and_survive_saving_other_settings() {
        let text = "\
[[accounts]]
name = \"claude\"
harness = \"claude\"
home = \"~/.claude\"

[[accounts]]
name = \"codex\"
harness = \"codex\"
home = \"~/.codex\"

[experiments.review-bakeoff]
arms = [\"claude:sonnet\", \"claude:sonnet+codex:medium\"]
judge = \"codex:high\"
rubric = \"Prefer small diffs that reuse existing helpers.\"
";
        let cfg = parse(text).unwrap();
        assert!(check(&cfg).is_ok());
        let preset = cfg.experiments.get("review-bakeoff").expect("preset parsed");
        assert_eq!(preset.arms, vec!["claude:sonnet", "claude:sonnet+codex:medium"]);
        assert_eq!(preset.judge.as_deref(), Some("codex:high"));
        assert_eq!(preset.rubric.as_deref(), Some("Prefer small diffs that reuse existing helpers."));
        assert_eq!(preset.eval, None);

        // Saving another setting leaves `[experiments.*]` untouched in config.toml.
        let mut edited = cfg.clone();
        edited.appearance.theme = Theme::Dark;
        let saved = with_config(text, &edited).unwrap();
        assert!(saved.contains("[experiments.review-bakeoff]"), "{saved}");
        assert_eq!(parse(&saved).unwrap().experiments.get("review-bakeoff"), Some(preset));
    }

    /// The quick panel's switch for whether a session it starts is shown (config/sessions.rs).
    #[test]
    fn the_switch_reads_off_until_set_and_writes_back() {
        assert!(!parse("").unwrap().sessions.show_started, "off by default");
        let mut on = parse("").unwrap();
        on.sessions.show_started = true;
        let out = with_config("", &on).unwrap();
        assert!(out.contains("\nshow_started = true\n"), "{out}");
        assert!(parse(&out).unwrap().sessions.show_started);
        // Turned off again, the key stays, saying so.
        let off = with_config(&out, &parse("").unwrap()).unwrap();
        assert!(off.contains("\nshow_started = false\n"), "{off}");
    }
}
