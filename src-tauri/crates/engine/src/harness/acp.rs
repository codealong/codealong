//! How Codealong runs a harness's sessions itself over the Agent Client Protocol (acp.rs), for
//! a harness that has an ACP adapter (`Adapter::acp`): the adapter's command, and the ways that
//! adapter differs from the others, each answered in the harness's own module so that nothing in
//! acp.rs branches on which harness it is. What only some adapters need has a default here
//! rather than on `Adapter`, which every harness carries.

use std::path::Path;

use serde_json::Value;

use crate::config::AccountCfg;

/// A harness's Agent Client Protocol adapter, as Codealong runs it (acp.rs).
pub trait Acp: Sync {
    /// The adapter's command and what goes in its environment, or why it can't run. An account's
    /// own `acp` in config.toml comes before this.
    fn launch(&self, account: &AccountCfg) -> std::result::Result<(String, Vec<(String, String)>), String>;

    /// Whether a session the adapter picked up still holds its on-disk lock after
    /// `session/close`, so another terminal or its app can't take it over while the adapter
    /// process keeps running (`acp::release`).
    fn holds_lock_after_close(&self) -> bool {
        false
    }

    /// How long the adapter may sit unused before it's retired (`acp::spawn_idle_retirer`), for
    /// one that keeps what it loaded while it runs. None: it runs on.
    fn retire_idle_after(&self) -> Option<std::time::Duration> {
        None
    }

    /// What every session Codealong runs is opened with in `_meta` (`session/new`,
    /// `session/resume`, `session/load`, `session/fork`; acp.rs `session_params`), for options the
    /// adapter takes from the client there. None for none.
    fn session_meta(&self) -> Option<Value> {
        None
    }

    /// Whether Codealong answers a hosted session's `session/request_permission` itself rather
    /// than holding it for you (acp.rs `on_permission`), where the adapter asks for what the
    /// harness's own terminal UI auto-approves under the account's settings in `home` and current
    /// ACP `mode`. Plans (`is_plan`) never reach this.
    fn auto_allows(&self, _home: &Path, _mode: Option<&str>, _call: &Value) -> bool {
        false
    }

    /// The mode a session Codealong runs is put in as it starts or is picked up again (acp.rs
    /// `start_mode`), where the adapter starts every session in its own default, whatever the
    /// account's settings in `home` start the terminal UI in. None leaves it as the agent starts it.
    fn start_mode(&self, _home: &Path) -> Option<String> {
        None
    }

    /// The model, as `--model` takes it, that a new session Codealong runs goes on when none is
    /// asked for (acp.rs `start`), where the adapter starts every session on a default of its own
    /// whatever the account's settings start the terminal UI on: that one (`Adapter::default_model`),
    /// so Default means the same model in both places. None leaves it on what the agent starts it
    /// on, as claude-agent-acp and codex-acp start on the settings' own.
    fn start_model(&self, _account: &AccountCfg) -> Option<String> {
        None
    }

    /// The model, as `--model` takes it, that session `id` is put back on as it's picked up
    /// again without one asked for (`acp/start_mode.rs` `picked_up`), where the adapter's
    /// pick-up puts every session on its own default whatever the session ran on: the one the
    /// account's records in `home` say its latest turn ran on. None leaves it on what the agent
    /// picks it up on, as claude-agent-acp and codex-acp go on with the session's own.
    fn resumed_model(&self, _home: &Path, _id: &str) -> Option<String> {
        None
    }

    /// How long a prompt waits for the adapter to list its models (acp/modelless.rs), where a
    /// session begun while the adapter couldn't reach its API is on no model and can run no
    /// prompt. None sends the prompt at once.
    fn waits_for_models(&self) -> Option<std::time::Duration> {
        None
    }

    /// Managed ACP package name and minimum semver `(major, minor, patch)` verified to honor
    /// `_meta.steering.idleBehavior = "promptRequired"` on `_session/steering` (acp/steer.rs).
    /// None when the adapter does not use version-gated `_session/steering`.
    fn steer_prompt_required(&self) -> Option<(&'static str, (u64, u64, u64))> {
        None
    }

    /// What the agent is told after a message of Codealong's or another agent's as it goes into the
    /// turn it's taking, where its harness does something to the turn for it that the agent would
    /// take for its user's doing (acp/steer.rs `prompt_going_in`). Its reader leaves it out of the
    /// conversation.
    fn said_going_in(&self) -> Option<&'static str> {
        None
    }
}
