//! A running session's model, effort level and mode. Asked by send.rs `switch`, cycle.rs,
//! acp_answers.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use anyhow::Result;
use codealong_core::switch::Switch;

use super::{Base, Ctx, ModePicker, Switched};
use crate::config::AccountCfg;
use crate::model::Session;

/// A running session's model, effort level and mode.
pub trait Switching: Base {
    /// The command that, typed into a running session's terminal with one of `models` after it,
    /// switches that session to the model, and only that session (`send::switch_model`). None
    /// where there's no such command.
    fn model_command(&self) -> Option<&'static str> {
        None
    }

    /// The command that, typed into a running session's terminal with one of `efforts` after it,
    /// sets that session's effort level, and only that session's (`send::switch_effort`). None
    /// where there's no such command.
    fn effort_command(&self) -> Option<&'static str> {
        None
    }

    /// Whether `model_command` and `effort_command`, typed into a running session's terminal
    /// while its turn runs, take effect at once, for the turn's next step, where another
    /// harness's would wait for the turn as a prompt does (`send::switch`).
    fn switches_mid_turn(&self) -> bool {
        false
    }

    /// One of its modes, by the id its records and its ACP agent give it (Claude Code's
    /// `acceptEdits`), named as its own windows name it. None for one it doesn't know, which a
    /// session Codealong runs names in its agent's words (acp.rs `overlay`).
    fn mode(&self, _id: &str) -> Option<crate::model::SessionMode> {
        None
    }

    /// What reads the mode a running session's terminal UI is in, by its id among
    /// `Session::modes`, afresh each time it's called, where the harness writes it as it
    /// switches (Antigravity's log): a switch with Shift+Tab sees each press through by it
    /// (cycle.rs). None where nothing says until later (Claude Code writes its mode with the
    /// next prompt), and a switch goes by the order of its modes instead.
    fn mode_said(&self, _ctx: &Ctx, _session: &Session) -> Option<Box<dyn FnMut() -> Option<String>>> {
        None
    }

    /// Where a running session's terminal UI lists its modes under a command, numbered (Codex's
    /// `/permissions`): the command and the ids of the modes it lists, in its order, as its
    /// harness has them now for that session, which may leave out one of `Session::modes`. A
    /// switch types the command and presses the mode's number (cycle.rs), where the others step
    /// through their modes with Shift+Tab. None where there's no such list; an error where there
    /// is one and it can't be told what it holds, which then isn't typed.
    fn mode_picker(&self, _ctx: &Ctx, _session: &Session) -> Option<Result<ModePicker>> {
        None
    }

    /// Presses `keys`, a moment apart, in the terminal UI of a running session that has no tab of
    /// its own (a background job, `Session::attach_command`), the way its harness reaches it
    /// there (Claude Code's service, as `claude attach` types): a mode switch's Shift+Tab
    /// (cycle.rs). None where its harness has no such way; a session in a tab has its keys
    /// pressed there (`launch::terminal_host`). Its reader lists a job's modes only where this
    /// reaches it.
    fn press_in_job(&self, _ctx: &Ctx, _session: &Session, _keys: &[crate::launch::Key]) -> Option<Result<()>> {
        None
    }

    /// Types a switch (`model_command` or `effort_command`, and the value: `text`) into a running
    /// session's terminal by `typ`, which answers whether it went in, and sees it through: a
    /// question the harness asks before it takes the switch is answered, and what it keeps of the
    /// switch beyond the session is put back. Answers what it came to, or None when it couldn't be
    /// typed. The default only types it.
    fn type_switch(&self, _account: &AccountCfg, _session: &Session, to: Switch, text: &str, typ: &mut dyn FnMut(&str) -> Result<bool>) -> Result<Option<Switched>> {
        Ok(typ(text)?.then(|| Switched::On(to.value().to_string())))
    }
}
