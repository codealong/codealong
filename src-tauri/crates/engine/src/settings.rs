//! What the Settings window works from (`get_config`, `codealong config`, `--snapshot --config`):
//! config.toml as written and as parsed, with what its pickers offer on this Mac. The settings
//! themselves, and reading and writing them, are config.rs's; this asks the rest of the engine
//! for the pickers (browsers and Chrome's profiles, Aside's, the sounds, what a reviewer is told).

use serde::Serialize;

use crate::config::{config_path, editor_profiles, from_text, terminal_profiles, AsideProfile, Config, Profile, ShortcutsCfg};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{parse_with, render, with_config};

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
        assert!(parse_with(&rewritten, |_| &[]).is_err());
        // Validation still accepts whitespace-padded valid places and rejects unknown ones.
        let valid_only = "\
[[accounts]]
name = \"claude\"
harness = \"claude\"
home = \"~/.claude\"
start = \" terminal \"
";
        assert!(parse_with(valid_only, |_| &[]).is_ok());
        assert!(parse_with(text, |_| &[]).is_err());
    }
}
