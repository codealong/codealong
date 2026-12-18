//! `[sessions]` keys set one at a time from outside Settings: the quick panel's switch for
//! whether a session it starts is shown as it starts (`show_started`).

use anyhow::Result;

/// Sets `[sessions] show_started` in config.toml and keeps everything else as written. The file
/// is read under its lock (`update`) and written as Settings writes it (`with_config`), so a
/// change saved a moment before isn't lost, and a file without a `[sessions]` table gets one,
/// commented as a new file would be.
pub fn save_show_started_with(on: bool, check: impl Fn(&super::Config) -> std::result::Result<(), String>) -> Result<()> {
    super::update(|text| {
        let mut cfg = super::parse_with(text, &check)?;
        cfg.sessions.show_started = on;
        Ok((super::with_config(text, &cfg)?, ()))
    })
}
