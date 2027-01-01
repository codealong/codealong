//! How Codealong runs a harness's sessions itself over the Agent Client Protocol (acp.rs), for
//! a harness that has an ACP adapter (`Adapter::acp`): the adapter's command, and the ways that
//! adapter differs from the others, each answered in the harness's own module so that nothing in
//! acp.rs branches on which harness it is. What only some adapters need has a default here
//! rather than on `Adapter`, which every harness carries.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::config::AccountCfg;

/// A harness's Agent Client Protocol adapter, as Codealong runs it (acp.rs).
pub trait Acp: Sync {
    /// The adapter's command and what goes in its environment, or why it can't run. An account's
    /// own `acp` in config.toml comes before this.
    fn launch(&self, account: &AccountCfg) -> std::result::Result<(String, Vec<(String, String)>), String>;

    /// Launch-time configuration `launch` passes to a managed adapter (Codex's
    /// `CODEX_CONFIG={"thread_unload_delay_secs":0}`), folded into `Agent::told` so an adapter
    /// started by an earlier build without it is marked stale and retired once idle
    /// (`acp/start_mode.rs`). None for harnesses without launch-level config.
    fn launch_stamp(&self) -> Option<Value> {
        None
    }

    /// Whether a session the adapter picked up still holds its on-disk lock after
    /// `session/close`, so another terminal or its app can't take it over while the adapter
    /// process keeps running (`acp::release`). Receives the running adapter's `told` stamp and
    /// managed package stamp so harnesses whose unlock depends on launch config and package
    /// versions (Codex) stay conservative for pre-handover, custom, or older adapters.
    fn holds_lock_after_close(&self, _told: Option<&Value>, _packages: Option<&str>) -> bool {
        false
    }

    /// Path to the on-disk writer lock that an adapter frees asynchronously right after
    /// `session/close` returns (Codex's `<CODEX_HOME>/thread-writer-locks/<id>.lock`), so
    /// `acp::release` and `acp::close` wait for the exclusive lock to drop before handing the
    /// session off to a terminal or app (`start::switch_place`). None when `session/close` is
    /// synchronous or the harness uses no per-session lock file.
    fn session_lock_file(&self, _home: &Path, _id: &str) -> Option<PathBuf> {
        None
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

    /// Names one of this ACP adapter's modes (`id`) for an account in `home`, when what the mode
    /// does depends on the account's settings (Antigravity's `default` following `settings.json`'s
    /// `toolPermission`, and `auto` when `toolPermission` disables it). None falls back to
    /// `Switching::mode`.
    fn mode(&self, _home: &Path, _id: &str) -> Option<crate::model::SessionMode> {
        None
    }

    /// Extra note appended to the confirmation message after switching a hosted session to `mode`
    /// (`send::switch_mode`), e.g. when the adapter doesn't apply that mode to commands in an
    /// already-running turn or ignores it under the account's settings.
    fn mode_switch_note(&self, _home: &Path, _mode: &str, _turn_running: bool) -> Option<&'static str> {
        None
    }

    /// The mode a session Codealong runs is put in as it starts or is picked up again (acp.rs
    /// `start_mode`), where the adapter starts every session in its own default, whatever the
    /// account's settings in `home` start the terminal UI in. None leaves it as the agent starts it.
    fn start_mode(&self, _home: &Path) -> Option<String> {
        None
    }

    /// The adapter's config option in the category `mode`, as it lists it as it opens a session, for
    /// an account whose agent has opened none since Codealong keeps what it offers
    /// (`acp/offered.rs`). None leaves its sessions with no modes to switch to until one opens.
    fn known_modes(&self, _account: &AccountCfg) -> Option<Value> {
        None
    }

    /// Whether the adapter picks a session up in the mode its last prompt ran in, so that a prompt
    /// says the mode better than what Codealong last switched it to (acp/modes.rs). False for one
    /// that picks every session up in a default of its own.
    fn resumes_in_mode(&self) -> bool {
        false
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

    /// Whether `error`, the JSON-RPC error the adapter answered a prompt with, says the process it
    /// ran that one session in ended under the turn, the adapter going on: the turn was cut off
    /// partway, and the session is picked up again to carry on (acp/lost.rs). False for an adapter
    /// that runs its sessions in one process, which ends with them all.
    fn session_ended(&self, _error: &Value) -> bool {
        false
    }

    /// Whether `error`, answered to a prompt, says the session's process had ended by itself and the
    /// adapter still holds the session, to answer every prompt so. Whether that one got to the
    /// process isn't said (acp/lost.rs).
    fn session_over(&self, _error: &Value) -> bool {
        false
    }

    /// Why session `id`'s process ended, where `line` of the adapter's log says so.
    fn end_logged<'a>(&self, _line: &'a str, _id: &str) -> Option<&'a str> {
        None
    }
}
