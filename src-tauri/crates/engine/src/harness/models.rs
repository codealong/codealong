//! The models and effort levels a start or a switch can ask for. Asked by start.rs, route.rs,
//! exhausted.rs, agentmove.rs, send.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use codealong_peer::api::ModelOption;

use super::Base;
use crate::config::AccountCfg;

/// The models and effort levels a start or a switch can ask for.
pub trait Models: Base {
    /// The models a start can ask for, as the harness's command line takes them, when it takes
    /// one. An app's new-session page picks its own, unless `app_takes_model`.
    fn models(&self, _account: &AccountCfg) -> Vec<ModelOption> {
        Vec::new()
    }

    /// Names each of `models` that's an alias for the newest of its family by the version it
    /// stands for (Claude Code's `opus` is Opus 5.6), where the account's files or the models its
    /// sessions `ran` on say which, so it's told apart and found by it.
    fn name_versions(&self, _account: &AccountCfg, _models: &mut [ModelOption], _ran: &[&str]) {}

    /// Whether a start on its command line takes a model at all, asked without the list, which
    /// can be slow to get.
    fn takes_model(&self) -> bool {
        false
    }

    /// Whether an account's command line would take this model: one it lists.
    fn offers_model(&self, account: &AccountCfg, model: &str) -> bool {
        self.models(account).iter().any(|m| m.id == model)
    }

    /// The effort levels a start can ask for, lowest first, each with what its picker calls it.
    fn efforts(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }

    /// The level a session on `model` (the account's own when None) is asked for when `effort`,
    /// one of `efforts`, is picked: the nearest that model takes, where the harness says which
    /// it takes. An ACP agent offers only the model's own, and leaves another unset.
    fn effort_for<'a>(&self, _account: &AccountCfg, _model: Option<&str>, effort: &'a str) -> &'a str {
        effort
    }

    /// The model an account starts on when none is asked for, when its files say.
    fn default_model(&self, _account: &AccountCfg) -> Option<String> {
        None
    }

    /// The effort level an account's own harness config file sets when Codealong passes none
    /// (Claude Code's `settings.json` `effortLevel`, Codex's `config.toml` `model_reasoning_effort`).
    fn default_effort(&self, _account: &AccountCfg) -> Option<String> {
        None
    }
}
