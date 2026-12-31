//! `[sessions]` keys with rules of their own: the quick panel's switch for whether a session it
//! starts is shown as it starts (`show_started`), set from outside Settings; and whether a session
//! goes to another account by itself or asks you (`moves`), as edit.rs writes them.

use anyhow::Result;

use super::{AgentMove, SessionsCfg, WhenBotSignedOut};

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

/// `[sessions]`' two choices of whether a session goes to another account by itself or asks you:
/// each one's key, what it says, and what it says by default.
pub(super) fn moves(sessions: &SessionsCfg) -> [(&'static str, &'static str, &'static str); 2] {
    [
        ("agent_move", sessions.agent_move.as_str(), AgentMove::default().as_str()),
        ("when_bot_signed_out", sessions.when_bot_signed_out.as_str(), WhenBotSignedOut::default().as_str()),
    ]
}

/// Sets `moves`: only a file that changes one, or has it already, gets its key.
pub(super) fn set_moves(doc: &mut toml_edit::DocumentMut, sessions: &SessionsCfg) {
    for (key, word, default) in moves(sessions) {
        if word != default || doc["sessions"].get(key).is_some() {
            super::edit::set_value(&mut doc["sessions"][key], toml_edit::Value::from(word));
        }
    }
}
