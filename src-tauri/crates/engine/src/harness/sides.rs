//! Throwaway conversations: a copy of a session's to ask things of on the side, or one of its own
//! about a PR. Asked by side.rs, autoreview/verify.rs, bots/draft.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use serde_json::Value;

use super::{Base, Ctx};
use crate::model::Session;

/// Throwaway conversations: a copy of a session's to ask things of on the side, or one of its own
/// about a PR.
pub trait Sides: Base {
    /// A throwaway copy of the session's conversation as far as it's written, to ask things of
    /// on the side while the session carries on, unaware: the process that runs the copy in
    /// `cwd` and how to talk to it (side.rs). The copy may do what the session itself may
    /// without asking, and no more: it has nobody to ask, so what would ask is refused. The
    /// harness keeps no record of it.
    fn side(&self, _ctx: &Ctx, _session: &Session, _cwd: &Path) -> Result<Recipe> {
        bail!("{} has no side conversations.", self.harness().word())
    }

    /// Whether this harness supports a read-only conversation of its own (`fresh_side`).
    fn supports_fresh_side(&self) -> bool {
        false
    }

    /// A throwaway conversation of its own, not a copy of any session: what asks about a PR
    /// (side.rs `ask_pr`). The process that runs it in `cwd`, told `rules` with its first
    /// question, able to read the files in `reads` too, on the model and effort in `on` (the
    /// account's own where they're none), and how to talk to it. It may only look:
    /// it runs read-only where the harness has that, and otherwise in the usual mode with nobody
    /// to ask, where what would ask is refused but the lookups the adapter lets through (and
    /// tells it of). The harness keeps no record of it.
    /// `src/harness.ts` `FRESH_SIDES` lists the harnesses that have one.
    fn fresh_side(&self, _ctx: &Ctx, _cwd: &Path, _rules: &str, _reads: &Path, _on: RunsOn) -> Result<Recipe> {
        bail!("{} can't answer questions about a PR here.", self.harness().word())
    }

    /// A throwaway conversation that only writes, for something worked out from what it's told
    /// alone (bots/draft.rs): as `fresh_side`, which it is where the harness has no way to go
    /// without tools, and offered by the same harnesses. `cwd` is an empty folder.
    fn words_only(&self, ctx: &Ctx, cwd: &Path, rules: &str, on: RunsOn) -> Result<Recipe> {
        self.fresh_side(ctx, cwd, rules, cwd, on)
    }
}

/// What a line from a copy's process means.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// More of the answer.
    Said(String),
    /// A tool it started, as a line.
    Tool(String),
    /// The answer is finished, or it ended with this in the way.
    Done(Option<String>),
    /// A native mid-turn steer (`Dialect::steer`) took over the running turn: the active turn
    /// ends cleanly and the front queued turn becomes active without sending `Dialect::ask`.
    Steered,
}

/// How a dialect handles sending a prompt immediately while a turn is running.
#[derive(Debug, Clone, PartialEq)]
pub enum Steer {
    /// Native mid-turn steer is in flight (Codex `turn/steer`, Antigravity `agy acp` concurrent
    /// `session/prompt`): `Event::Steered` confirms it took over, or the dialect interrupts the
    /// active turn so `Event::Done` starts the queued prompt.
    Pending(Vec<Value>),
    /// Interrupt the active turn first (Claude Code `control_request` interrupt, or a dialect
    /// still handshaking); once `Event::Done` arrives (synchronously in `0` or later), `side.rs`
    /// immediately starts the queued prompt via `Dialect::ask`.
    InterruptFirst(Vec<Event>, Vec<Value>),
}

/// How to talk to one harness's copy: JSON lines to its stdin, JSON lines from its stdout.
/// It only turns lines into lines, so it's tested without a process.
pub trait Dialect: Send {
    /// What to write as the process starts.
    fn open(&mut self) -> Vec<Value>;
    /// What to write to ask it `text`. The first question may wait in here until the copy is
    /// made (`hear` then writes it).
    fn ask(&mut self, text: &str) -> Vec<Value>;
    /// What a line it wrote means, and what to write back.
    fn hear(&mut self, line: &Value) -> (Vec<Event>, Vec<Value>);
    /// Stops the active turn cleanly, keeping the copy alive for follow-ups. Returns any
    /// synchronous events (e.g. cancelling a prompt buffered before handshake finished) and lines
    /// to write to the copy.
    fn interrupt(&mut self) -> (Vec<Event>, Vec<Value>) {
        (Vec::new(), Vec::new())
    }
    /// Sends `text` immediately while a turn is running (native steer or interrupt-first).
    fn steer(&mut self, _text: &str) -> Steer {
        let (events, lines) = self.interrupt();
        Steer::InterruptFirst(events, lines)
    }
}

/// The process that runs a copy (`Adapter::side`).
pub struct Recipe {
    /// Found on the PATH Codealong gives the programs it runs, unless it's a path.
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// What it mustn't inherit from the app.
    pub unset: Vec<&'static str>,
    pub dialect: Box<dyn Dialect>,
}

/// The model and effort a conversation of its own runs on, as the agent menu picks them with its
/// account (`Adapter::fresh_side`); none for the account's own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RunsOn<'a> {
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
}
