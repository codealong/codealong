//! Cross-provider session handoff: carrying any session's conversation, workspace state and next
//! step onto any other account or harness (Claude Code, Codex, OpenCode, Antigravity, Cursor).
//!
//! Same-harness native moves (`Adapter::moves_accounts`, e.g. Claude Code → Claude Code) still
//! use the lossless native `--resume <path> --fork-session` path when moving with default launch
//! settings (`move_or_handoff`). Every other transition — cross-provider, same-harness on a
//! harness without native moves, kept copies (`keep: true`), or moves with an explicit target
//! model, effort, place or directive — runs through the generic handoff engine here:
//!
//! 1. Read the canonical conversation via `transcript::page` (every harness implements it),
//!    pairing tool results onto their calls, dropping withdrawn prompts, and unwrapping any prior
//!    handoff header so chained handoffs (`Claude → Codex → Antigravity`) stay flat.
//! 2. Write the complete Markdown transcript to `<files_dir>/handoffs/<date>-<hash>-<slug>.md`
//!    (never touching the repo's working tree) so the target agent can read earlier turns on
//!    demand, and prune handoff files older than 30 days.
//! 3. Build a tiered, byte-budgeted inline handoff prompt:
//!    - Fixed header (source identity, workspace/branch/repo, PR, linked todos, prior handoff
//!      chain, reason, full transcript path, workspace rules).
//!    - Session footprint (deduplicated files touched + notable failed tool calls/errors).
//!    - Anchor (original user goal + latest compaction note if the session was compacted).
//!    - Compacted middle timeline (one-liners for older turns between anchor and tail).
//!    - High-fidelity recent turns (bulk of the budget, verbatim).
//!    - Immediate directive (user's next-step instruction, limit/cut-off carry-on, or safe
//!      inspect-and-confirm default) — never truncated.
//! 4. Start the target session in the same worktree via `start::launch` (reusing every harness's
//!    native launch, model/effort tuning, `--add-dir` for `files_dir`, and locked-screen rules).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Result};
use serde::Serialize;

use crate::attachments;
use crate::config::{AccountCfg, Config};
use crate::harness::{adapter, find, of, turn_running};
use crate::model::{Board, Lane, Session};
use crate::start::{self, Place, StartSpec, Started};
use crate::transcript::{self, Item};
use crate::util::{now_ms, tilde, DAY_MS};

/// Prefix of every handoff prompt's opening line, used both to match async target sessions
/// (`origins::Pending::opens`) and to unwrap chained handoffs (`A → B → C`).
pub const HEADER_PREFIX: &str = "# Handoff from \"";
const NEXT_STEP_HEADING: &str = "## Next step";

/// Maximum conversation items and pages read from the source session so giant transcripts don't
/// hang or exhaust memory.
const MAX_ITEMS: usize = 4000;
const PAGE_LIMIT: usize = 200;
const MAX_PAGES: usize = 40;

/// Inline prompt byte budgets: generous for CLI / Background / ACP / CodexApp (which creates its
/// thread over app-server), compact for URL-launched apps (`claude://code/new?q=...`).
pub const CLI_BUDGET: usize = 24 * 1024;
pub const URL_BUDGET: usize = 3_500;

/// Maximum age of saved full-transcript handoff files before lazy cleanup removes them.
const KEEP_FILES_MS: i64 = 30 * DAY_MS;

/// Maximum files and failures listed in the compact footprint index.
const MAX_FILES: usize = 25;
const MAX_FAILURES: usize = 8;
/// Maximum chars per compacted middle-turn line (T3 Code `compactText` style).
const COMPACT_MAX_CHARS: usize = 220;
/// Maximum chars for a single recent turn before head+tail clipping protects sibling recent turns.
const SINGLE_TURN_MAX_CHARS: usize = 6_000;
/// Maximum chars of error output kept inline for a failed tool call in recent turns.
const FAILED_OUTPUT_MAX_CHARS: usize = 600;

/// Parameters for `actions::HANDOFF` (`codealong session handoff`).
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct HandoffParams {
    pub account: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub prompt: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub keep: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dry_run: bool,
}

/// Parameters for a move or handoff request.
#[derive(Debug, Clone, Default)]
pub struct Ask {
    pub account: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub place: Option<Place>,
    /// Optional user instruction for what the target session should do next.
    pub prompt: String,
    /// When true, keep the original session open and unarchived (non-destructive handoff copy).
    pub keep: bool,
    /// Started beside its session (`keep`) only so the move can look again before the copy takes
    /// its place (`run_deferred_move`): a copy meant to take over, so it goes on with what's the
    /// session's own (a bot's tools), as a move's does.
    pub replaces: bool,
    /// What the session waited on its user for (`waited_for`), when the move withdrew that request
    /// (`stop_to_move`): the copy is told nothing it waited on went ahead.
    pub withdrew: Option<String>,
}

/// What the copy is told when the move withdrew a request its session waited on you for
/// (`{waited}`, `waited_for`): its transcript ends on what it asked, unanswered.
impl Ask {
    /// Whether the copy takes the session's place, and so goes on with what's its own (a bot's
    /// tools, bots/tools.rs): a move's, and a deferred move's, not a copy kept beside it.
    pub fn takes_over(&self) -> bool {
        !self.keep || self.replaces
    }
}

/// The tools of the session `s` that its copy goes on with, as `ask` moves it (`Ask::takes_over`).
fn copy_tools(s: &Session, ask: &Ask) -> Option<crate::bots::tools::BotTools> {
    ask.takes_over().then(|| crate::bots::tools::BotTools::of(s)).flatten()
}

const WITHDREW: &str = "This conversation moved here while it waited for your user {waited}, and the move withdrew that request unanswered: nothing it waited on went ahead. Carry on from there, and if it's still needed, ask again: your user is asked here.";

fn withdrew_note(waited: &str) -> String {
    WITHDREW.replace("{waited}", waited)
}

/// What a handoff's withdrawn-prompt notice (`withdrew_note`) comes to on its card in the
/// conversation (glance.rs).
pub fn glance(text: &str) -> Option<crate::glance::Glance> {
    const OPEN: &str = "This conversation moved here while it waited for your user ";
    const CLOSE: &str = ", and the move withdrew that request unanswered";
    let rest = text.strip_prefix(OPEN)?;
    let (waited, _) = rest.split_once(CLOSE)?;
    let line = if waited == "to approve its plan" {
        "Moved · withdrew plan approval".to_string()
    } else if let Some(tool) = waited.strip_prefix("to allow ") {
        format!("Moved · withdrew “allow {tool}”")
    } else if let Some(q) = waited.strip_prefix("to answer ") {
        format!("Moved · withdrew {q}")
    } else {
        "Moved · withdrew pending prompt".to_string()
    };
    Some(crate::glance::line(crate::glance::About::CarryOn, &line))
}

/// What a session waits on you for, as words that follow "waited for you".
fn waited_for(p: &crate::harness::Pending) -> String {
    if !p.questions.is_empty() {
        format!("to answer “{}”", p.label)
    } else if p.plan {
        "to approve its plan".into()
    } else {
        format!("to allow {}", p.label)
    }
}

/// What a native move types into the copy: your own words, else what the move withdrew, else a
/// carry-on when a usage limit stopped it (`GO_ON`), or it's a bot's and its account's sign-in did
/// (`GO_ON_SIGNED_OUT`), else nothing.
fn native_prompt(s: &Session, ask: &Ask) -> String {
    if !ask.prompt.trim().is_empty() {
        ask.prompt.trim().to_string()
    } else if let Some(waited) = &ask.withdrew {
        crate::send::by_codealong(&withdrew_note(waited))
    } else if s.limit.is_some() && !ask.keep {
        crate::send::by_codealong(start::GO_ON)
    } else if bot_signed_out(s) && !ask.keep {
        crate::send::by_codealong(crate::bots::switch::GO_ON_SIGNED_OUT)
    } else {
        String::new()
    }
}

/// Whether `s` is a bot's session its account's sign-in stopped, which goes on by itself where it's
/// moved (bots/switch.rs). Any other you move waits for you there, as it did here.
fn bot_signed_out(s: &Session) -> bool {
    s.bot.is_some() && s.signed_out.is_some()
}

/// A handoff's next step: your own words, else what the move withdrew, else the reason's own
/// (`Reason::default_directive`, which an empty one gets). A copy kept beside a session that a usage
/// limit stopped, or a bot's its account's sign-in did, waits for you, as a native one does
/// (`native_prompt`): the original goes on where it is once it can, and both would do its work.
fn directive(s: &Session, ask: &Ask) -> String {
    match &ask.withdrew {
        _ if !ask.prompt.trim().is_empty() => ask.prompt.clone(),
        Some(waited) => withdrew_note(waited),
        None if (s.limit.is_some() || bot_signed_out(s)) && !ask.takes_over() => Reason::Manual.default_directive().to_string(),
        None => ask.prompt.clone(),
    }
}

/// Why a session is being handed off, inferred from its board state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    Manual,
    Limit(String),
    /// A bot's, whose account is signed out (`bot_signed_out`).
    SignedOut(String),
    CutOff,
    ApiError(String),
}

impl Reason {
    pub fn of(s: &Session) -> Self {
        if let Some(limit) = &s.limit {
            let meter = limit.meter.as_deref().unwrap_or("usage");
            return Reason::Limit(format!("Stopped at {}'s {meter} limit", s.account));
        }
        if bot_signed_out(s) {
            return Reason::SignedOut(format!("Stopped as {}'s sign-in was turned down", s.account));
        }
        if s.cut_off.is_some() {
            return Reason::CutOff;
        }
        if let Some(err) = &s.api_error {
            let said = err.said.trim();
            return Reason::ApiError(if said.is_empty() { "Last turn ended on an API error".into() } else { said.to_string() });
        }
        if s.connection_lost.is_some() {
            return Reason::ApiError("Last turn ended because the API couldn't be reached".into());
        }
        Reason::Manual
    }

    fn line(&self) -> String {
        match self {
            Reason::Manual => "Handed off by the user to continue here.".into(),
            Reason::Limit(why) | Reason::SignedOut(why) => format!("{why}."),
            Reason::CutOff => "The previous session's last turn was cut off partway.".into(),
            Reason::ApiError(why) => format!("Previous turn ended on an API error: {why}"),
        }
    }

    fn default_directive(&self) -> &'static str {
        match self {
            Reason::Limit(_) => "The previous session stopped at its usage limit and was handed off here to carry on. Inspect the current workspace state and continue where it left off.",
            Reason::SignedOut(_) => "The previous session stopped as its account was signed out, and was handed off here to carry on. Inspect the current workspace state and continue where it left off.",
            Reason::CutOff => "The previous session's last turn was cut off partway (a command or edit may have been interrupted). Check what its last step did on disk, then carry on where it left off.",
            Reason::ApiError(_) => "The previous session's last turn ended on an API error. Inspect where things stand in the workspace and carry on where it left off.",
            Reason::Manual => "Review the handoff context and current workspace state, briefly confirm where things stand, and wait for the user's next instruction unless the context above leaves an obvious unfinished request from them.",
        }
    }
}

/// PR metadata carried in the handoff header when the source worktree has an open/linked PR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrSummary {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub state: String,
}

/// One prior handoff unwrapped from the start of a chained session (`Claude → Codex → Antigravity`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PriorHandoff {
    pub title: String,
    pub source_harness: String,
    pub source_account: String,
    pub source_key: Option<String>,
    pub transcript_file: Option<String>,
}

/// All inputs to the pure packet builder (`build_packet`), kept free of disk or board lookups so
/// every tier, budget, chaining and edge case is unit-tested directly.
pub struct PacketInput<'a> {
    pub source_key: &'a str,
    pub source_title: &'a str,
    pub source_harness: &'a str,
    pub source_account: &'a str,
    pub cwd: &'a str,
    pub branch: Option<&'a str>,
    pub repo: Option<&'a str>,
    pub pr: Option<PrSummary>,
    pub todos: Vec<String>,
    pub reason: Reason,
    pub directive: &'a str,
    pub transcript_file: Option<&'a Path>,
    pub budget: usize,
    pub read_capped: bool,
}

/// The built handoff packet: inline prompt + complete Markdown transcript + stats.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Packet {
    pub prompt: String,
    pub transcript_markdown: String,
    pub total_items: usize,
    pub omitted_items: usize,
    pub files: Vec<String>,
    pub failures: Vec<String>,
    pub prior_chain: Vec<PriorHandoff>,
    pub read_capped: bool,
}

/// Dry-run preview of a move or handoff (`--snapshot --handoff-plan`, `codealong session handoff --dry-run`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanPreview {
    pub source_key: String,
    pub source_title: String,
    pub source_harness: String,
    pub source_account: String,
    pub target_account: String,
    pub target_harness: String,
    /// `"native"` for lossless same-harness moves, `"handoff"` for generic packet handoffs.
    pub mode: &'static str,
    pub keep_source: bool,
    pub place: Place,
    pub budget_bytes: usize,
    pub prompt_bytes: usize,
    pub transcript_bytes: usize,
    pub total_items: usize,
    pub omitted_items: usize,
    pub files_count: usize,
    pub failures_count: usize,
    pub prior_handoffs: usize,
    pub prompt: String,
    pub launch: serde_json::Value,
}

/// Result of launching a move or handoff, for `actions.rs` to wire origins and ownership handover.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub started: Started,
    pub in_terminal: bool,
    pub opening: Option<String>,
    pub lane_id: String,
    pub target_account: String,
    pub native: bool,
    /// Durable `origins::MoveLeg::id` allocated when the move was registered at launch, carried
    /// through `actions::hand_over_leg` so handover never infers leg identity from endpoints.
    pub leg_id: Option<u64>,
}

/// Directory for full Markdown handoff transcripts, inside Codealong's `files` folder so harnesses
/// that take `--add-dir` (`attachments::uses_files_dir`) can read them on demand without asking.
pub fn handoffs_dir() -> PathBuf {
    attachments::files_dir().join("handoffs")
}

/// Inline byte budget for `place`: compact for URL-scheme app links, generous for CLI/ACP/CodexApp.
pub fn budget_for(place: Place) -> usize {
    match place {
        Place::ClaudeApp => URL_BUDGET,
        Place::Terminal | Place::Background | Place::Codealong | Place::CodexApp => CLI_BUDGET,
    }
}

/// Whether a move to `target` with `ask` uses the lossless native same-harness fast path
/// (`Adapter::move_to`, `move_to_background`, or `move_to_codealong`) rather than a generic
/// handoff packet. All Claude Code → Claude Code moves preserve the full transcript natively
/// (including model/effort switches, follow-up prompts, Codealong-hosted sessions, and
/// `--keep`), except URL-only `Place::ClaudeApp` which cannot load a local transcript file.
pub fn uses_native_move(s: &Session, target: &AccountCfg, ask: &Ask) -> bool {
    let same_harness = of(target).is_some_and(|a| a.harness() == s.harness);
    if !same_harness || adapter(s.harness).moves_accounts().is_none() {
        return false;
    }
    !matches!(ask.place, Some(Place::ClaudeApp))
}

/// Picks the target `Place` for a lossless native same-harness move: what `asked` requests, else
/// Codealong when the source session is hosted there and `target` supports it, Background for a
/// background job, or Terminal otherwise.
pub fn native_place(s: &Session, target: &AccountCfg, asked: Option<Place>, home: &Path) -> Result<Place> {
    let offered = start::ordered_places(target, home).map_err(|e| anyhow!(e))?;
    if let Some(p) = asked {
        if !offered.contains(&p) {
            bail!("{} can't start a session there.", target.name);
        }
        return Ok(p);
    }
    if s.hosted && offered.contains(&Place::Codealong) {
        return Ok(Place::Codealong);
    }
    if s.attach_command.is_some() {
        return Ok(Place::Background);
    }
    Ok(Place::Terminal)
}

/// Resolves the target account (any enabled account other than `account`, same or different harness).
pub fn resolve_target<'a>(cfg: &'a Config, s: &Session, account: &AccountCfg, to: &str) -> Result<&'a AccountCfg> {
    let to = to.trim();
    if to.is_empty() {
        bail!("Name an account to move or hand off “{}” to.", s.title);
    }
    let target = cfg.accounts.iter().find(|a| a.name == to).ok_or_else(|| anyhow!("There's no account named {to} in config.toml."))?;
    if target.name == account.name {
        bail!("“{}” is on {to} already.", s.title);
    }
    target.ensure_on()?;
    Ok(target)
}

/// Picks the target `Place`: what `asked` requests (checked against `offered`), else the target
/// account's preferred start place (preferring non-URL places when a default isn't explicitly set
/// to an app).
pub fn resolve_place(target: &AccountCfg, asked: Option<Place>, home: &Path) -> Result<Place> {
    let offered = start::ordered_places(target, home).map_err(|e| anyhow!(e))?;
    if offered.is_empty() {
        bail!("{} can't start sessions from Codealong right now.", target.name);
    }
    if let Some(p) = asked {
        if !offered.contains(&p) {
            bail!("{} can't start a session there.", target.name);
        }
        return Ok(p);
    }
    Ok(offered[0])
}

/// Preview a move or handoff without launching or modifying anything (`--snapshot --handoff-plan`,
/// `codealong session handoff --dry-run`).
pub fn preview(board: &Board, cfg: &Config, key: &str, ask: &Ask) -> Result<PlanPreview> {
    let (s, account, lane, cwd) = session_home(board, cfg, key, false)?;
    let target = resolve_target(cfg, s, &account, &ask.account)?;
    let target_harness = of(target).map(|a| a.harness().word()).unwrap_or(target.harness.as_str());
    let home = crate::util::home();

    if uses_native_move(s, target, ask) {
        let place = native_place(s, target, ask.place, &home)?;
        let kind = match place {
            Place::Codealong => "native-move-codealong",
            Place::Background => "native-move-background",
            _ => "native-move-terminal",
        };
        let launch = serde_json::json!({
            "kind": kind,
            "cwd": cwd,
            "sourceAccount": account.name,
            "targetAccount": target.name,
            "model": ask.model,
            "effort": ask.effort,
        });
        return Ok(PlanPreview {
            source_key: s.key.clone(),
            source_title: s.title.clone(),
            source_harness: s.harness.word().into(),
            source_account: account.name.clone(),
            target_account: target.name.clone(),
            target_harness: target_harness.into(),
            mode: "native",
            keep_source: ask.keep,
            place,
            budget_bytes: 0,
            prompt_bytes: 0,
            transcript_bytes: 0,
            total_items: 0,
            omitted_items: 0,
            files_count: 0,
            failures_count: 0,
            prior_handoffs: 0,
            prompt: ask.prompt.clone(),
            launch,
        });
    }

    let place = resolve_place(target, ask.place, &home)?;
    let (items, read_capped) = collect_items(board, cfg, s)?;
    let preview_path = handoff_file_path(&handoffs_dir(), &s.title, &s.id);
    let budget = budget_for(place);
    let directive = directive(s, ask);
    let input = packet_input(board, s, lane, &cwd, &directive, Some(&preview_path), budget, read_capped);
    let packet = build_packet(&input, &items);
    let launch = start::plan_now(cfg, target, place, &cwd, &packet.prompt, ask.model.as_deref(), ask.effort.as_deref(), false, &crate::session_env::at(board, cfg, &cwd))?;

    Ok(PlanPreview {
        source_key: s.key.clone(),
        source_title: s.title.clone(),
        source_harness: s.harness.word().into(),
        source_account: account.name.clone(),
        target_account: target.name.clone(),
        target_harness: target_harness.into(),
        mode: "handoff",
        keep_source: ask.keep,
        place,
        budget_bytes: budget,
        prompt_bytes: packet.prompt.len(),
        transcript_bytes: packet.transcript_markdown.len(),
        total_items: packet.total_items,
        omitted_items: packet.omitted_items,
        files_count: packet.files.len(),
        failures_count: packet.failures.len(),
        prior_handoffs: packet.prior_chain.len(),
        prompt: packet.prompt,
        launch,
    })
}

/// Refuses moving or handing off a session owned by a configured `[apps.session_target]` app so
/// Codealong never stops, archives or resumes it outside that app.
fn refuse_host_app(s: &Session) -> Result<()> {
    if let Some(app) = &s.host_app {
        bail!("“{}” runs in {}; move or continue it there.", s.title, app.name);
    }
    Ok(())
}

/// Executes a move or handoff: native same-harness fast path when eligible, else generic handoff
/// packet + full transcript file + target launch. Closes the source session when `!ask.keep`.
pub(crate) fn execute_as(board: &Board, cfg: &Config, key: &str, ask: &Ask, prompt_author: Option<crate::acp::QueueAuthor>) -> Result<Outcome> {
    let (s, account, lane, cwd) = session_home(board, cfg, key, true)?;
    refuse_host_app(s)?;
    let target = resolve_target(cfg, s, &account, &ask.account)?;

    if uses_native_move(s, target, ask) {
        let home = crate::util::home();
        let place = native_place(s, target, ask.place, &home)?;
        let prompt = native_prompt(s, ask);
        let author = if !ask.prompt.trim().is_empty() { prompt_author } else { Some(crate::acp::QueueAuthor::Codealong) };
        let (started, leg_id) = start::move_to_with(board, cfg, key, &target.name, place, &prompt, ask.model.as_deref(), ask.effort.as_deref(), ask.keep, ask.takes_over(), author)?;
        return Ok(Outcome {
            started,
            in_terminal: place == Place::Terminal,
            opening: None,
            lane_id: lane.id.clone(),
            target_account: target.name.clone(),
            native: true,
            leg_id,
        });
    }

    if !ask.keep && turn_running(s) {
        bail!("“{}” is in the middle of a turn. Stop it or let it finish, then move it.", s.title);
    }

    let home = crate::util::home();
    let place = resolve_place(target, ask.place, &home)?;
    let (items, read_capped) = collect_items(board, cfg, s)?;
    if items.is_empty() && ask.prompt.trim().is_empty() {
        bail!("Nothing's been said in “{}” yet, so there's nothing to hand off.", s.title);
    }

    let budget = budget_for(place);
    let directive = directive(s, ask);
    // Write the full transcript file before building the inline packet so the exact path goes into
    // the handoff header (and is skipped cleanly if there are no items to write).
    let file_path = if items.is_empty() {
        None
    } else {
        let dir = handoffs_dir();
        let path = handoff_file_path(&dir, &s.title, &s.id);
        let input = packet_input(board, s, lane, &cwd, &directive, Some(&path), budget, read_capped);
        let md = render_full_markdown(&input, &normalize_items(&items).0);
        write_transcript_file(&path, &md).ok().map(|()| path)
    };

    let input = packet_input(board, s, lane, &cwd, &directive, file_path.as_deref(), budget, read_capped);
    let packet = build_packet(&input, &items);
    let opening = crate::origins::opening(&packet.prompt);

    let source_claim = (!ask.keep).then(|| crate::send::note_waking(key)).flatten();
    let spec = StartSpec {
        lane_id: lane.id.clone(),
        account: target.name.clone(),
        place,
        prompt: packet.prompt.clone(),
        model: ask.model.clone(),
        effort: ask.effort.clone(),
        worktree: false,
        todos: Vec::new(),
        from: None,
        helper: false,
        report: false,
        incognito: false,
        picked_by: None,
    };

    // A bot's session handed over goes on as the bot's, with its tools; a copy kept beside it isn't.
    let tools = copy_tools(s, ask);
    let start::Launched { started, in_terminal, place: actual_place, .. } = start::launch(board, cfg, &spec, Some(crate::acp::QueueAuthor::Codealong), tools.as_ref(), None)?;
    let mut leg_id = None;
    if let Some(copy) = &started.key {
        let copy_claim = crate::send::note_waking(copy);
        let was_pinned = board.pinned.iter().any(|k| k == key);
        leg_id = crate::origins::write_handoff(copy, key, !ask.keep, Some(s.last_activity), true, was_pinned).map_err(|e| {
            anyhow::anyhow!(
                "Its copy started under {} ({copy}), but the move couldn't be noted, so “{}” stays where it is: {e:#}",
                target.name,
                s.title
            )
        })?;
        if let Some(c) = copy_claim {
            c.keep();
        }
    }
    if let Some(c) = source_claim {
        c.keep();
    }

    let mut left = String::new();
    if !ask.keep {
        if s.live && !s.hosted {
            match crate::idle::close_one(board, cfg, key) {
                Ok(_) if s.attach_command.is_some() => left.push_str(" The old job is stopped."),
                Ok(_) => left.push_str(" Its old terminal is closed."),
                Err(e) => left.push_str(&format!(" The old one is still running: {e:#}")),
            }
        }
        if s.background.is_some() {
            left.push_str(" It had a command running in the background: ask the new session to start it again if it's still needed.");
        }
        if !s.agents.is_empty() {
            left.push_str(" It had agents running in the background: ask the new session to start them again if they're still needed.");
        }
    }

    let target_word = of(target).map(|a| a.harness().word()).unwrap_or(target.harness.as_str());
    let where_str = start::place_words(actual_place, cfg);
    let verb = if ask.keep { "Handed off" } else { "Moved" };
    let note = started.message.as_deref().map(|m| format!(" {m}")).unwrap_or_default();
    let message = format!("{verb} “{}” to {} ({target_word}): it goes on {where_str}.{note}{left}", s.title, target.name);

    Ok(Outcome {
        started: Started { key: started.key, message: Some(message) },
        in_terminal,
        opening,
        lane_id: lane.id.clone(),
        target_account: target.name.clone(),
        native: false,
        leg_id,
    })
}

/// Action entry for `actions::MOVE`: moves to another worktree when `to.lane` is set, otherwise
/// moves or hands off to another account/provider.
pub(crate) fn run_move(engine: &crate::engine::Handle, cfg: &Config, key: &str, to: crate::actions::params::Move, from: &crate::actions::From) -> std::result::Result<Started, String> {
    let words = |e: anyhow::Error| format!("{e:#}");
    let before = engine.board();
    let (s, acct) = find(&before, cfg, key).map_err(words)?;
    refuse_host_app(s).map_err(words)?;
    acct.ensure_on().map_err(words)?;
    if let Some(target) = cfg.accounts.iter().find(|a| a.name == to.account) {
        target.ensure_on().map_err(words)?;
    }
    if !to.lane.is_empty() {
        let _moving = one_move(&before, &crate::origins::current(), key, now_ms())?;
        let stopped = stop_to_move(engine, cfg, key, &crate::stops::who(&before, from))?;
        let board = engine.board();
        let withdrew = match &stopped {
            Stopped::Withdrew(waited) => Some(withdrew_note(waited)),
            _ => None,
        };
        let mut started = start::move_to_folder(&board, cfg, key, &to.lane, withdrew.as_deref()).map_err(words)?;
        if let Some(also) = stopped.said() {
            started.message = started.message.map(|m| format!("{m} {also}"));
        }
        if let Some(copy) = started.key.as_deref().filter(|k| *k != key) {
            crate::actions::hand_over(engine, key, copy);
        }
        return Ok(started);
    }
    let ask = Ask { account: to.account, model: to.model, effort: to.effort, place: to.place, prompt: to.prompt, keep: to.keep, replaces: false, withdrew: None };
    run_move_or_handoff(engine, cfg, key, ask, from)
}

/// Action entry for `actions::HANDOFF` (`codealong session handoff`): checks agent `--keep`
/// requirement, flagged-session fork blocks, `--mcp` resolution, boundary groups, usage-limit
/// exhaustion, and `--dry-run`. Agent self-moves without `--keep` are deferred until the current
/// turn finishes (`agentmove.rs`), either moving automatically or prompting the user per
/// `[sessions] agent_move` (always prompting when moving would escalate permissions).
pub(crate) fn run_handoff(engine: &crate::engine::Handle, load_cfg: fn() -> std::result::Result<std::sync::Arc<Config>, String>, key: &str, p: crate::actions::params::Handoff, from: &crate::actions::From) -> std::result::Result<serde_json::Value, String> {
    let words = |e: anyhow::Error| format!("{e:#}");
    let board = engine.board();
    crate::actions::ensure_fork_not_blocked(&board, key, from)?;
    let self_move = !p.dry_run && !p.keep && matches!(from, crate::actions::From::Command(Some(caller)) if caller == key);
    if !p.dry_run && !p.keep {
        if let crate::actions::From::Command(Some(caller)) = from {
            if caller != key {
                return Err("Pass --keep to hand off another session without closing or archiving it, or move it from Codealong's windows.".into());
            }
        }
    }
    let cfg = load_cfg()?;
    // What's checked before it goes, a dry run's preview among it, changes nothing (`execute_as`).
    let (s, source_acct, lane, cwd) = session_home(&board, &cfg, key, false).map_err(words)?;
    refuse_host_app(s).map_err(words)?;
    let check_boundary = matches!(from, crate::actions::From::Command(_) | crate::actions::From::Device);
    let check_explicit_exhausted = matches!(from, crate::actions::From::Command(Some(_)));
    let now = now_ms();

    let (target_name, resolved_model, mcp_service) = if let Some(mcp_query) = p.mcp.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
        // Always filter exhausted accounts for --mcp (in --dry-run, agent calls, and CLI calls
        // alike) so preview and execution pick the exact same non-exhausted destination.
        let pick = crate::agentmove::resolve_mcp_target(
            &board,
            &cfg,
            s,
            &source_acct,
            Some(lane.project.as_str()),
            mcp_query,
            p.model.as_deref(),
            p.place,
            check_boundary,
            true,
            now,
        )
        .map_err(words)?;
        (pick.account, pick.model, Some(pick.service))
    } else {
        let target = resolve_target(&cfg, s, &source_acct, &p.account).map_err(words)?;
        if check_boundary {
            let qualifies = crate::signin::current(target, now, crate::signin::Ask::IfStale).qualifies();
            if !crate::boundary::may_send(&cfg, &source_acct.name, &target.name, qualifies) {
                return Err(format!("“{}” is in a boundary that {} isn't in (or whose sign-in doesn't qualify), so its conversation can't be handed off there.", s.title, target.name));
            }
        }
        if check_explicit_exhausted {
            if let Some(out) = crate::exhausted::check(&board, &cfg, &target.name, p.model.as_deref(), now) {
                let noun = crate::exhausted::limit_noun(out.meter.as_deref());
                return Err(format!("{} is at its {noun} (resets in {}).", target.name, crate::exhausted::in_words(out.resets_at - now)));
            }
        }
        (target.name.clone(), p.model, None)
    };

    let ask = Ask { account: target_name, model: resolved_model, effort: p.effort, place: p.place, prompt: p.prompt, keep: p.keep, replaces: false, withdrew: None };
    if p.dry_run {
        return serde_json::to_value(preview(&board, &cfg, key, &ask).map_err(words)?).map_err(|e| format!("{e:#}"));
    }
    if self_move {
        let target = resolve_target(&cfg, s, &source_acct, &ask.account).map_err(words)?;
        let home = crate::util::home();
        let native = uses_native_move(s, target, &ask);
        let resolved_place = if native {
            native_place(s, target, ask.place, &home).map_err(words)?
        } else {
            resolve_place(target, ask.place, &home).map_err(words)?
        };
        let target_harness = of(target).map(|a| a.harness().word()).unwrap_or(target.harness.as_str()).to_string();
        let escalates = crate::agentmove::escalates_to(s, &source_acct, target, &cwd, resolved_place);
        let needs_confirm = crate::agentmove::needs_confirmation(cfg.sessions.agent_move, escalates);
        let (id, at) = crate::agentmove::new_id();
        let for_mcp = mcp_service.as_deref().map(|svc| format!(" for {svc}")).unwrap_or_default();
        let message = if needs_confirm && escalates {
            format!(
                "Asked your user to confirm moving “{}” to {} ({target_harness}){for_mcp} once this turn ends — {} skips permission prompts where this session doesn't, so your user must confirm first. Explain briefly why you want to move and end your turn without starting more work.",
                s.title, target.name, target.name
            )
        } else if needs_confirm {
            format!(
                "Asked your user to confirm moving “{}” to {} ({target_harness}){for_mcp} once this turn ends. Explain briefly why you want to move and end your turn without starting more work.",
                s.title, target.name
            )
        } else {
            format!(
                "Will move “{}” to {} ({target_harness}){for_mcp} once this turn ends. Wrap up briefly for your user and end your turn without starting more work.",
                s.title, target.name
            )
        };
        crate::agentmove::enqueue(crate::agentmove::MoveRequest {
            id,
            session: key.to_string(),
            source_account: source_acct.name.clone(),
            target_account: target.name.clone(),
            target_harness: target_harness.clone(),
            model: ask.model,
            effort: ask.effort,
            place: ask.place,
            prompt: ask.prompt,
            mcp: mcp_service.clone(),
            escalates,
            native,
            needs_confirm,
            at,
            why: None,
            until: None,
            signed_out: None,
        });
        return Ok(serde_json::json!({
            "deferred": true,
            "needsConfirmation": needs_confirm,
            "escalates": escalates,
            "targetAccount": target.name,
            "targetHarness": target_harness,
            "mcp": mcp_service,
            "mode": if native { "native" } else { "handoff" },
            "message": message,
        }));
    }
    let started = run_move_or_handoff(engine, &cfg, key, ask, from)?;
    serde_json::to_value(started).map_err(|e| format!("{e:#}"))
}

/// Result of settling a deferred self-move (`run_deferred_move`): the started target plus whether
/// the move replaced the source session (`moved: true`) or left it open (`moved: false`).
#[derive(Debug, Clone)]
pub(crate) struct DeferredMove {
    pub started: Started,
    pub moved: bool,
}

/// Executes a previously queued self-move (`agentmove.rs`), either automatically once the turn
/// ended or after the user confirmed it in Codealong. Unlike interactive moves, this never calls
/// `stop_to_move`: it checks staleness before launching, launches without closing the source first
/// (`keep: true`), then rechecks staleness against the fresh board before closing/archiving the
/// source so a prompt arriving during target startup never loses its live terminal or turn.
pub(crate) fn run_deferred_move(engine: &crate::engine::Handle, cfg: &Config, req: &crate::agentmove::MoveRequest) -> std::result::Result<DeferredMove, String> {
    let words = |e: anyhow::Error| format!("{e:#}");
    let board = engine.board();
    let Some((_, s)) = board.session(&req.session) else {
        return Err("That session isn't on the board any more.".into());
    };
    if let Some(why) = deferred_stale_reason(s, req.at) {
        return Err(why);
    }
    let _moving = one_move(&board, &crate::origins::current(), &req.session, now_ms())?;
    let ask = Ask {
        account: req.target_account.clone(),
        model: req.model.clone(),
        effort: req.effort.clone(),
        place: req.place,
        prompt: req.prompt.clone(),
        keep: true,
        replaces: true,
        withdrew: None,
    };
    let was_pinned = board.pinned.iter().any(|k| k == &req.session);
    let seen_through = Some(s.last_activity);
    let outcome = execute_as(&board, cfg, &req.session, &ask, Some(crate::acp::QueueAuthor::Agent)).map_err(words)?;
    let after = engine.board();
    settle_deferred_launch(engine, cfg, &after, req, outcome, was_pinned, seen_through)
}

/// Finalizes a deferred move after target startup completes: if the source stayed clean, promotes
/// the kept launch note to a confirmed move leg, closes its terminal/job, and hands over/archives
/// it; if a new prompt or turn arrived while the target was starting, leaves the source open and
/// unarchived and settles the target as a kept copy.
pub(crate) fn settle_deferred_launch(
    engine: &crate::engine::Handle,
    cfg: &Config,
    after: &Board,
    req: &crate::agentmove::MoveRequest,
    outcome: Outcome,
    was_pinned: bool,
    seen_through: Option<i64>,
) -> std::result::Result<DeferredMove, String> {
    settle_deferred_launch_with(
        engine,
        cfg,
        after,
        req,
        outcome,
        was_pinned,
        seen_through,
        |copy, from, through, pinned| {
            let source_claim = crate::send::note_waking(from);
            let leg_id = crate::origins::write_handoff(copy, from, true, through, true, pinned)?;
            if leg_id.is_some() {
                if let Some(c) = source_claim {
                    c.keep();
                }
            }
            Ok(leg_id)
        },
        |from, copy, id| crate::actions::hand_over_leg(engine, from, copy, id),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn settle_deferred_launch_with(
    engine: &crate::engine::Handle,
    cfg: &Config,
    after: &Board,
    req: &crate::agentmove::MoveRequest,
    mut outcome: Outcome,
    was_pinned: bool,
    seen_through: Option<i64>,
    promote: impl FnOnce(&str, &str, Option<i64>, bool) -> Result<Option<u64>>,
    hand_over: impl FnOnce(&str, &str, Option<u64>),
) -> std::result::Result<DeferredMove, String> {
    let still_clean = after.session(&req.session).is_some_and(|(_, s)| deferred_stale_reason(s, req.at).is_none());
    if !still_clean {
        match &outcome.started.key {
            Some(copy) => crate::actions::labels_follow(engine, after, &req.session, copy),
            None => crate::origins::pending_handoff(&req.session, &outcome.lane_id, &outcome.target_account, outcome.opening, outcome.in_terminal, true, false, seen_through),
        }
        let note = " The original session moved on while the copy started, so it was kept open.";
        outcome.started.message = Some(match outcome.started.message {
            Some(m) => format!("{m}{note}"),
            None => note.trim_start().to_string(),
        });
        return Ok(DeferredMove { started: outcome.started, moved: false });
    }
    let seen_through = after.session(&req.session).map(|(_, s)| s.last_activity).map_or(seen_through, |a| Some(seen_through.map_or(a, |b| a.max(b))));
    // `run_deferred_move` launched with `keep: true` so the source stayed open during startup;
    // `execute_as` / `start::move_to_with` therefore recorded `copy` as a kept handoff with
    // `leg_id: None`. Promote it to a confirmed move leg before closing or handing over so a failed
    // origins write leaves the source untouched and surfaces the error to the caller.
    let leg_id = match (&outcome.started.key, outcome.leg_id) {
        (Some(_), Some(id)) => Some(id),
        (Some(copy), None) => match promote(copy, &req.session, seen_through, was_pinned) {
            Ok(Some(id)) => Some(id),
            Ok(None) => return Ok(DeferredMove { started: outcome.started, moved: false }),
            Err(e) => {
                let title = after.session(&req.session).map(|(_, s)| s.title.as_str()).unwrap_or(&req.session);
                return Err(format!("Its copy started under {} ({copy}), but the move couldn't be noted, so “{title}” stays where it is: {e:#}", outcome.target_account));
            }
        },
        (None, _) => None,
    };
    if let Some(m) = outcome.started.message.as_mut() {
        if let Some(rest) = m.strip_prefix("Handed off ") {
            *m = format!("Moved {rest}");
        }
    }
    if let Some((_, s)) = after.session(&req.session) {
        let mut left = String::new();
        if s.live && !s.hosted {
            match crate::idle::close_one(after, cfg, &req.session) {
                Ok(_) if s.attach_command.is_some() => left.push_str(" The old job is stopped."),
                Ok(_) => left.push_str(" Its old terminal is closed."),
                Err(e) => left.push_str(&format!(" The old one is still running: {e:#}")),
            }
        }
        if s.background.is_some() {
            left.push_str(" It had a command running in the background: ask the new session to start it again if it's still needed.");
        }
        if !s.agents.is_empty() {
            left.push_str(" It had agents running in the background: ask the new session to start them again if they're still needed.");
        }
        if !left.is_empty() {
            if let Some(m) = outcome.started.message.as_mut() {
                m.push_str(&left);
            }
        }
    }
    match (&outcome.started.key, leg_id) {
        (Some(copy), Some(id)) => hand_over(&req.session, copy, Some(id)),
        (Some(_), None) => {}
        (None, _) => {
            if let Some(c) = crate::send::note_waking(&req.session) {
                c.keep();
            }
            if !outcome.native {
                crate::origins::pending_handoff(&req.session, &outcome.lane_id, &outcome.target_account, outcome.opening, outcome.in_terminal, false, was_pinned, seen_through);
            } else {
                crate::actions::archive_moved(engine, &req.session);
            }
        }
    }
    Ok(DeferredMove { started: outcome.started, moved: true })
}

/// Why a deferred self-move queued at `at` must be cancelled instead of executed, when the session
/// has moved on, been archived, been cut short, or started another turn.
pub(crate) fn deferred_stale_reason(s: &Session, at: i64) -> Option<String> {
    if s.archived {
        return Some(format!("“{}” was archived before the move ran.", s.title));
    }
    if crate::board::agent_seen_spent(s, at) {
        return Some(format!("“{}” moved on before the move ran, so the queued move was cancelled.", s.title));
    }
    if s.cut_short() {
        return Some(format!("“{}” was interrupted before the move ran, so the queued move was cancelled.", s.title));
    }
    if turn_running(s) {
        return Some(format!("“{}” is in the middle of a turn, so the queued move was cancelled instead of interrupting it.", s.title));
    }
    None
}

/// Takes the move of session `key` on, until what it returns goes: a session goes on in one place,
/// so a second move of it is refused while one is under way, whichever button, window or command
/// asked for it, and once it has moved. `board` can be from before the first was done, so a copy
/// made in the last moments counts though it isn't there yet; one that's gone since doesn't, and
/// the session may move again. A bot's session was once moved twice, a second apart: both copies
/// answered its user, and the one that wasn't the bot's was left in the list as a session of its own.
fn one_move(board: &Board, origins: &crate::origins::Store, key: &str, now: i64) -> std::result::Result<crate::placemove::Claim, String> {
    let claim = crate::placemove::claim(key).ok_or_else(|| "It's moving already.".to_string())?;
    if let Some(account) = origins.moving_out(key, now) {
        return Err(format!("It's moving to {account} already, and hasn't started there yet. To move it elsewhere, mark that start as done first."));
    }
    let there = |k: &str| board.session(k).is_some() || origins.sessions.get(k).is_some_and(|e| now - e.at < crate::origins::LAUNCHING_TIMEOUT_MS);
    match origins.moved_to(key, there) {
        Some(copy) => {
            let title = board.session(key).map_or(key, |(_, s)| s.title.as_str());
            Err(format!("“{title}” has moved to {} already.", copy.split(':').nth(1).unwrap_or(&copy)))
        }
        None => Ok(claim),
    }
}

fn run_move_or_handoff(engine: &crate::engine::Handle, cfg: &Config, key: &str, mut ask: Ask, from: &crate::actions::From) -> std::result::Result<Started, String> {
    let words = |e: anyhow::Error| format!("{e:#}");
    let before = engine.board();
    // A copy kept beside it leaves it where it is, so there can be as many as you like.
    let _moving = if ask.keep { None } else { Some(one_move(&before, &crate::origins::current(), key, now_ms())?) };
    let stopped = if ask.keep { Stopped::Nothing } else { stop_to_move(engine, cfg, key, &crate::stops::who(&before, from))? };
    if let Stopped::Withdrew(waited) = &stopped {
        ask.withdrew = Some(waited.clone());
    }
    let board = engine.board();
    let was_pinned = board.pinned.iter().any(|k| k == key);
    let seen_through = board.session(key).map(|(_, s)| s.last_activity);
    let prompt_author = crate::acp::QueueAuthor::from_sender(&crate::actions::sender_of(from));
    let mut outcome = execute_as(&board, cfg, key, &ask, prompt_author).map_err(words)?;
    if let Some(also) = stopped.said() {
        outcome.started.message = outcome.started.message.map(|m| format!("{m} {also}"));
    }
    if ask.keep {
        match &outcome.started.key {
            Some(copy) => crate::actions::labels_follow(engine, &board, key, copy),
            None => crate::origins::pending_handoff(key, &outcome.lane_id, &outcome.target_account, outcome.opening, outcome.in_terminal, true, false, seen_through),
        }
    } else {
        match (&outcome.started.key, outcome.leg_id) {
            (Some(copy), Some(id)) => crate::actions::hand_over_leg(engine, key, copy, Some(id)),
            (Some(_), None) => {}
            (None, _) => {
                if !outcome.native {
                    // Atomic begin/settle: keep the source unarchived until the async target
                    // session appears on the board and `finish_pending_handover` settles the move.
                    crate::origins::pending_handoff(key, &outcome.lane_id, &outcome.target_account, outcome.opening, outcome.in_terminal, false, was_pinned, seen_through);
                } else {
                    crate::actions::archive_moved(engine, key);
                }
            }
        }
    }
    Ok(outcome.started)
}

/// What stopping a session so it could move did (`stop_to_move`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stopped {
    /// It wasn't taking a turn.
    Nothing,
    /// Its turn was stopped.
    Turn,
    /// It waited on its user for something (`waited_for`), and the move withdrew the request.
    Withdrew(String),
}

impl Stopped {
    /// What the session is told where it goes on: that the move withdrew what it waited on you
    /// for, when it did.
    pub(crate) fn told(&self) -> Option<String> {
        match self {
            Stopped::Withdrew(waited) => Some(withdrew_note(waited)),
            _ => None,
        }
    }

    /// What the move's answer adds about it.
    fn said(&self) -> Option<String> {
        match self {
            Stopped::Nothing => None,
            Stopped::Turn => Some("Its turn was stopped first, so it goes on from where it was interrupted.".into()),
            Stopped::Withdrew(waited) => Some(format!("It was waiting for you {waited}: the move withdrew that request, and the copy asks again if it still needs it.")),
        }
    }
}

/// Stops the turn a session is taking so it can move, as Stop does (`cancel`), and waits for the
/// board to show the turn ended: a copy made mid-turn would see it cut off, where one made after
/// sees it interrupted. `who` asked for the move, for stops.log.
///
/// A session Codealong runs that waits on you to allow a call (or answer its questions) isn't
/// taking a turn by the board (`turn_running`), but its request stays open in its adapter after
/// the move archives it, where an Allow would still run the call, while the copy shows the call
/// with nothing to answer it. So the move withdraws the request, as Stop does, and the copy is
/// told nothing it waited on went ahead.
pub(crate) fn stop_to_move(engine: &crate::engine::Handle, cfg: &Config, key: &str, who: &str) -> std::result::Result<Stopped, String> {
    let words = |e: anyhow::Error| format!("{e:#}");
    let running = || engine.read(|b| b.session(key).is_some_and(|(_, s)| crate::harness::turn_running(s)));
    if let Some(asked) = crate::acp::pending(key) {
        let title = engine.read(|b| b.session(key).map(|(_, s)| s.title.clone())).unwrap_or_default();
        crate::stops::noted(crate::stops::Stop::Move, key, &title, who, || crate::acp::cancel(key)).map_err(words)?;
        // The host says when the turn has ended, and the board must have caught up for the move's
        // own check (`start::move_to_with`).
        wait_for_end(|| crate::acp::in_turn(key) || running(), &title)?;
        return Ok(Stopped::Withdrew(waited_for(&asked)));
    }
    if !running() {
        return Ok(Stopped::Nothing);
    }
    let board = engine.board();
    let (s, account) = find(&board, cfg, key).map_err(words)?;
    if !crate::harness::stoppable(s, Some(&account)) {
        return Err(format!("“{}” is in the middle of a turn Codealong can't stop. Stop it where it runs, then move it.", s.title));
    }
    crate::stops::noted(crate::stops::Stop::Move, key, &s.title, who, || if crate::acp::hosts(key) { crate::acp::cancel(key) } else { adapter(s.harness).interrupt(&crate::harness::Ctx::of(&account), s).map(|_| ()) }).map_err(words)?;
    wait_for_end(running, &s.title)?;
    Ok(Stopped::Turn)
}

/// Waits up to 30 seconds for a stopped turn to end.
fn wait_for_end(in_turn: impl Fn() -> bool, title: &str) -> std::result::Result<(), String> {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while in_turn() {
        if std::time::Instant::now() > until {
            return Err(format!("Stopped “{title}”, but its turn still hadn't ended 30 seconds later. Move it once it has."));
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    Ok(())
}

/// Finds a session, its account, its own lane, and working directory without requiring its ID to
/// be shell-safe (unlike native `--resume <id>`, generic handoffs never pass the source ID to a shell).
/// `goes`: a move that goes, which makes its worktree again where it's gone, for the copy to go on
/// in (`worktree::goes_on_in`); a preview or a dry run changes nothing, and goes by its lane's
/// folder there.
fn session_home<'a>(board: &'a Board, cfg: &'a Config, key: &str, goes: bool) -> Result<(&'a Session, std::borrow::Cow<'a, AccountCfg>, &'a Lane, PathBuf)> {
    let (s, account) = find(board, cfg, key)?;
    account.ensure_on()?;
    let own = |l: &&Lane| l.sessions.iter().any(|x| x.key == key && x.visitor.is_none());
    let holds = |l: &&Lane| l.sessions.iter().any(|x| x.key == key);
    let lane = board.lanes.iter().find(own).or_else(|| board.lanes.iter().find(holds)).ok_or_else(|| anyhow!("That session isn't on the board any more."))?;
    let cwd = match goes {
        true => crate::worktree::goes_on_in(cfg, s, Path::new(&lane.path)).cwd,
        false if Path::new(&s.cwd).is_dir() => PathBuf::from(&s.cwd),
        false => PathBuf::from(&lane.path),
    };
    if !cwd.is_dir() {
        bail!("{} isn't there any more.", tilde(&cwd));
    }
    Ok((s, account, lane, cwd))
}

fn packet_input<'a>(board: &'a Board, s: &'a Session, lane: &'a Lane, cwd: &'a Path, directive: &'a str, transcript_file: Option<&'a Path>, budget: usize, read_capped: bool) -> PacketInput<'a> {
    let pr = lane.pr.as_ref().map(|p| PrSummary {
        number: p.number,
        title: p.title.clone(),
        url: p.url.clone(),
        state: format!("{:?}", p.state).to_lowercase(),
    });
    let todos: Vec<String> = board.todos.iter().filter(|t| t.sessions.iter().any(|k| k == &s.key)).map(|t| t.title.clone()).collect();
    PacketInput {
        source_key: &s.key,
        source_title: &s.title,
        source_harness: s.harness.word(),
        source_account: &s.account,
        cwd: cwd.to_str().unwrap_or(&s.cwd),
        branch: s.branch.as_deref().or(lane.branch.as_deref()),
        repo: (!lane.repo.is_empty()).then_some(lane.repo.as_str()),
        pr,
        todos,
        reason: Reason::of(s),
        directive,
        transcript_file,
        budget,
        read_capped,
    }
}

/// Reads the source session's canonical conversation via `transcript::page` (every harness
/// implements it), walking backwards from the newest page up to `MAX_ITEMS` / `MAX_PAGES`.
/// Falls back to the board's cached prompt/reply snippets if the harness hasn't flushed a record yet.
fn collect_items(board: &Board, cfg: &Config, s: &Session) -> Result<(Vec<Item>, bool)> {
    let mut pages: Vec<Vec<Item>> = Vec::new();
    let mut before: Option<u64> = None;
    let mut total = 0usize;
    let mut read_capped = false;

    for page_idx in 0..MAX_PAGES {
        match transcript::page(board, cfg, &s.key, before, PAGE_LIMIT) {
            Ok(page) => {
                total += page.items.len();
                let next = page.before;
                pages.push(page.items);
                match next {
                    Some(cursor) if total < MAX_ITEMS && page_idx + 1 < MAX_PAGES => before = Some(cursor),
                    Some(_) => {
                        read_capped = true;
                        break;
                    }
                    None => break,
                }
            }
            Err(_) if page_idx == 0 => {
                // Brand-new or unreadable record: synthesize minimal items from board metadata if any.
                return Ok((fallback_items(s), false));
            }
            Err(_) => {
                read_capped = true;
                break;
            }
        }
    }

    let items: Vec<Item> = pages.into_iter().rev().flatten().collect();
    if items.is_empty() {
        return Ok((fallback_items(s), false));
    }
    Ok((items, read_capped))
}

fn fallback_items(s: &Session) -> Vec<Item> {
    let mut out = Vec::new();
    if let Some(first) = s.first_prompt.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        out.push(transcript::item(s.started_at.unwrap_or(s.last_prompt_at), "you", first));
    }
    if let Some(last) = s.last_prompt.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        if out.first().map(|i| i.text.as_str()) != Some(last) {
            out.push(transcript::item(s.last_prompt_at, "you", last));
        }
    }
    let reply = s.reply_tail.as_deref().or(s.reply_head.as_deref()).or(s.excerpt.as_deref()).map(str::trim).filter(|t| !t.is_empty());
    if let Some(r) = reply {
        out.push(transcript::item(s.last_activity, "agent", r));
    }
    out
}

/// Normalizes raw `transcript::Item`s into a clean chronological stream:
/// - drops withdrawn prompts;
/// - pairs `result` items onto their matching `tool` call by `id`;
/// - unwraps any leading prior handoff prompt so chained handoffs (`A → B → C`) stay flat.
pub fn normalize_items(raw: &[Item]) -> (Vec<Item>, Vec<PriorHandoff>) {
    let mut out: Vec<Item> = Vec::with_capacity(raw.len());
    let mut tool_idx: HashMap<String, usize> = HashMap::new();

    for it in raw {
        if it.withdrawn {
            continue;
        }
        if it.kind == "result" {
            if let Some(id) = it.id.as_deref() {
                if let Some(&idx) = tool_idx.get(id) {
                    let call = &mut out[idx];
                    if call.output.is_none() {
                        call.output = it.output.clone().or_else(|| (!it.text.trim().is_empty()).then(|| it.text.clone()));
                    }
                    call.failed = call.failed || it.failed;
                    if call.answers.is_empty() && !it.answers.is_empty() {
                        call.answers = it.answers.clone();
                    }
                    if call.link.is_none() {
                        call.link = it.link.clone();
                    }
                    continue;
                }
            }
            // Keep unpaired failed results or Q&A answers; skip routine orphan results.
            if !it.failed && it.answers.is_empty() {
                continue;
            }
        }
        if it.kind == "tool" {
            if let Some(id) = it.id.as_deref() {
                tool_idx.insert(id.to_string(), out.len());
            }
        }
        out.push(it.clone());
    }

    let mut prior_chain = Vec::new();
    if let Some(first_you) = out.iter().position(|it| it.kind == "you") {
        if let Some((priors, residual_directive)) = unwrap_prior_handoff(&out[first_you].text) {
            prior_chain = priors;
            match residual_directive {
                Some(dir) => out[first_you].text = dir,
                None => {
                    out.remove(first_you);
                }
            }
        }
    }

    (out, prior_chain)
}

/// Detects a prompt generated by `build_packet`, extracts its `PriorHandoff` chain, and returns
/// any explicit `## Next step` directive the user gave it so that intent stays in the conversation.
pub fn unwrap_prior_handoff(text: &str) -> Option<(Vec<PriorHandoff>, Option<String>)> {
    let trimmed = text.trim_start();
    let rest = trimmed.strip_prefix(HEADER_PREFIX)?;
    let first_line = rest.lines().next()?;
    let (title, meta) = first_line.rsplit_once("\" (")?;
    let meta = meta.strip_suffix(')')?;
    let (source_harness, source_account) = meta.split_once(" · ")?;

    let mut source_key = None;
    let mut transcript_file = None;
    let mut earlier = Vec::new();

    for line in trimmed.lines().skip(1) {
        if line.starts_with("## ") {
            break;
        }
        if let Some(v) = line.strip_prefix("- Source session: ") {
            source_key = Some(v.trim().trim_matches('`').to_string());
        } else if let Some(v) = line.strip_prefix("- Full transcript: ") {
            let path = v.trim().split(' ').next().unwrap_or("").trim_matches('`');
            if !path.is_empty() {
                transcript_file = Some(path.to_string());
            }
        } else if let Some(v) = line.strip_prefix("- Prior handoff: ") {
            if let Some(parsed) = parse_prior_line(v) {
                earlier.push(parsed);
            }
        }
    }

    earlier.push(PriorHandoff {
        title: title.to_string(),
        source_harness: source_harness.trim().to_string(),
        source_account: source_account.trim().to_string(),
        source_key,
        transcript_file,
    });

    // Preserve a user-written `## Next step` if it wasn't one of our boilerplate default directives.
    let residual = trimmed.rsplit_once(NEXT_STEP_HEADING).and_then(|(_, after)| {
        let body = after.trim();
        let is_default = body.is_empty()
            || body == Reason::Manual.default_directive()
            || body == Reason::CutOff.default_directive()
            || body == Reason::Limit(String::new()).default_directive()
            || body == Reason::SignedOut(String::new()).default_directive()
            || body == Reason::ApiError(String::new()).default_directive();
        (!is_default).then(|| body.to_string())
    });

    Some((earlier, residual))
}

/// Whether `prompt` is a handoff's (`build_packet`) that goes on with a turn that was stopped: at a
/// usage limit, cut off, on an API error, or as it waited on you (`withdrew_note`). One handed off
/// between turns, or by a harness's own copy (`native_prompt`), isn't. It goes without Codealong's
/// line over it, so it reads as a prompt of yours (`Item::kind`).
pub fn carries_on(prompt: &str) -> bool {
    let Some((_, next)) = unwrap_prior_handoff(prompt) else { return false };
    let reason = prompt.lines().take_while(|l| !l.starts_with("## ")).find_map(|l| l.strip_prefix("- Reason: "));
    reason.is_some_and(|r| r != Reason::Manual.line()) || next.is_some_and(|n| glance(&n).is_some())
}

fn parse_prior_line(line: &str) -> Option<PriorHandoff> {
    // Format: `"<title>" (<harness> · <account>) [— transcript: `<path>`]`
    let rest = line.trim().strip_prefix('"')?;
    let (title, after) = rest.split_once("\" (")?;
    let (who, tail) = after.split_once(')')?;
    let (source_harness, source_account) = who.split_once(" · ")?;
    let transcript_file = tail
        .split_once("transcript: ")
        .map(|(_, p)| p.trim().trim_matches('`').to_string())
        .filter(|p| !p.is_empty());
    Some(PriorHandoff {
        title: title.to_string(),
        source_harness: source_harness.trim().to_string(),
        source_account: source_account.trim().to_string(),
        source_key: None,
        transcript_file,
    })
}

/// Builds the full tiered handoff packet from canonical `transcript::Item`s.
pub fn build_packet(input: &PacketInput<'_>, raw_items: &[Item]) -> Packet {
    let (items, prior_chain) = normalize_items(raw_items);
    let transcript_markdown = render_full_markdown(input, &items);
    let files = extract_files(&items, input.cwd);
    let failures = extract_failures(&items);

    let header = render_header(input, &prior_chain);
    let directive_block = render_directive(&input.reason, input.directive);

    let fixed_bytes = header.len() + directive_block.len() + 64;
    let remaining = input.budget.saturating_sub(fixed_bytes);

    let mut sections: Vec<String> = vec![header];
    let mut used = 0usize;

    // 1. Footprint index (files touched + notable failures), up to ~12% of remaining (max 2,400 B).
    let footprint_budget = (remaining / 8).min(2_400);
    if let Some(fp) = render_footprint(&files, &failures, footprint_budget) {
        used += fp.len() + 2;
        sections.push(fp);
    }

    // Format every item for the high-fidelity tail once so we know if the entire session fits verbatim.
    let rendered_entries: Vec<(usize, String)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, it)| format_recent_item(it, input.cwd).map(|s| (i, s)))
        .collect();

    let total_entries = rendered_entries.len();
    let avail_for_history = remaining.saturating_sub(used);

    // Try fitting the entire conversation verbatim first: short sessions need zero compaction!
    let full_len: usize = rendered_entries.iter().map(|(_, s)| s.len() + 2).sum();
    let mut omitted_items = 0usize;

    if !rendered_entries.is_empty() && full_len <= avail_for_history {
        let body = rendered_entries.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>().join("\n\n");
        sections.push(format!("## Conversation\n\n{body}"));
    } else if !rendered_entries.is_empty() {
        // Tiered packing: Anchor (goal + latest compaction) + Compacted middle + High-fidelity tail.
        let anchor_budget = (avail_for_history / 6).min(3_200);
        let (anchor_block, anchor_indices) = render_anchor(&items, anchor_budget);
        let after_anchor = avail_for_history.saturating_sub(anchor_block.as_ref().map_or(0, |a| a.len() + 2));

        // Bulk (~75%) to recent turns verbatim; rest (~25%) to compacted middle timeline.
        let recent_budget = (after_anchor * 3) / 4;
        let mut recent: Vec<(usize, String)> = Vec::new();
        let mut recent_used = 0usize;
        for (idx, text) in rendered_entries.iter().rev() {
            let clipped = if text.chars().count() > SINGLE_TURN_MAX_CHARS {
                clip_head_tail(text, SINGLE_TURN_MAX_CHARS)
            } else {
                text.clone()
            };
            let add = clipped.len() + 2;
            if !recent.is_empty() && recent_used + add > recent_budget {
                break;
            }
            if recent.is_empty() && add > recent_budget && recent_budget > 200 {
                recent.push((*idx, clip_head_tail(&clipped, recent_budget.saturating_sub(40))));
                recent_used = recent_budget;
                break;
            }
            recent_used += add;
            recent.push((*idx, clipped));
        }
        recent.reverse();

        let recent_start = recent.first().map(|(i, _)| *i).unwrap_or(items.len());
        let middle_budget = after_anchor.saturating_sub(recent_used);

        // Middle turns: strictly before `recent_start`, excluding items already shown in `anchor`.
        let middle_candidates: Vec<String> = items
            .iter()
            .enumerate()
            .take(recent_start)
            .filter(|(i, _)| !anchor_indices.contains(i))
            .filter_map(|(_, it)| format_compact_item(it, input.cwd))
            .collect();

        let mut kept_middle: Vec<String> = Vec::new();
        let mut mid_used = 0usize;
        for line in middle_candidates.iter().rev() {
            let add = line.len() + 1;
            if mid_used + add > middle_budget {
                break;
            }
            mid_used += add;
            kept_middle.push(line.clone());
        }
        kept_middle.reverse();
        omitted_items = middle_candidates.len().saturating_sub(kept_middle.len());

        if let Some(a) = anchor_block {
            // Only emit the anchor if the first item wasn't already included in `recent`.
            if !anchor_indices.iter().all(|idx| *idx >= recent_start) {
                sections.push(a);
            }
        }
        if !kept_middle.is_empty() || omitted_items > 0 {
            let mut block = String::from("## Earlier turns (compacted)\n");
            if omitted_items > 0 {
                block.push_str(&format!("\n*[{omitted_items} earlier entries omitted — read the full transcript file if needed]*\n"));
            }
            if !kept_middle.is_empty() {
                block.push('\n');
                block.push_str(&kept_middle.join("\n"));
            }
            sections.push(block);
        }
        if !recent.is_empty() {
            let body = recent.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>().join("\n\n");
            sections.push(format!("## Recent turns\n\n{body}"));
        }
    }

    sections.push(directive_block);
    let prompt = sections.join("\n\n");

    Packet {
        prompt,
        transcript_markdown,
        total_items: total_entries,
        omitted_items,
        files,
        failures,
        prior_chain,
        read_capped: input.read_capped,
    }
}

fn render_header(input: &PacketInput<'_>, prior_chain: &[PriorHandoff]) -> String {
    let title = one_line_clean(input.source_title);
    let mut lines = vec![
        format!("{HEADER_PREFIX}{title}\" ({} · {})", input.source_harness, input.source_account),
        String::new(),
        format!("You are taking over this coding session from {} ({}).", input.source_harness, input.source_account),
        format!("- Source session: `{}`", input.source_key),
    ];

    let mut ws = format!("- Workspace: `{}`", input.cwd);
    let mut details = Vec::new();
    if let Some(repo) = input.repo.filter(|r| !r.is_empty()) {
        details.push(format!("repo {repo}"));
    }
    if let Some(branch) = input.branch.filter(|b| !b.is_empty()) {
        details.push(format!("branch `{branch}`"));
    }
    if !details.is_empty() {
        ws.push_str(&format!(" ({})", details.join(", ")));
    }
    lines.push(ws);

    if let Some(pr) = &input.pr {
        lines.push(format!("- Pull request: #{} \"{}\" ({}, {})", pr.number, one_line_clean(&pr.title), pr.state, pr.url));
    }
    if !input.todos.is_empty() {
        let joined: Vec<String> = input.todos.iter().take(5).map(|t| one_line_clean(t)).collect();
        lines.push(format!("- Linked todos: {}", joined.join("; ")));
    }
    for p in prior_chain {
        let mut l = format!("- Prior handoff: \"{}\" ({} · {})", one_line_clean(&p.title), p.source_harness, p.source_account);
        if let Some(path) = &p.transcript_file {
            l.push_str(&format!(" — transcript: `{path}`"));
        }
        lines.push(l);
    }
    lines.push(format!("- Reason: {}", input.reason.line()));
    if let Some(path) = input.transcript_file {
        let note = if input.read_capped {
            "(most recent turns captured; read on demand if you need earlier details)"
        } else {
            "(read on demand if you need earlier details)"
        };
        lines.push(format!("- Full transcript: `{}` {note}", path.display()));
    }
    lines.push(String::new());
    lines.push("The workspace on disk already reflects all changes the previous agent made. Inspect current files or `git status` / `git diff` rather than assuming, do not repeat failed attempts, and follow any project instructions (`CLAUDE.md`, `AGENTS.md`, etc.) in the workspace.".into());
    lines.join("\n")
}

fn render_directive(reason: &Reason, directive: &str) -> String {
    let dir = directive.trim();
    let body = if dir.is_empty() { reason.default_directive() } else { dir };
    format!("{NEXT_STEP_HEADING}\n\n{body}")
}

fn render_footprint(files: &[String], failures: &[String], budget: usize) -> Option<String> {
    if (files.is_empty() && failures.is_empty()) || budget < 120 {
        return None;
    }
    let mut parts = vec!["## Session footprint".to_string()];
    if !files.is_empty() {
        let list = files.iter().map(|f| format!("`{f}`")).collect::<Vec<_>>().join(", ");
        parts.push(format!("- Files referenced: {list}"));
    }
    if !failures.is_empty() {
        parts.push("- Notable failures:".into());
        for f in failures {
            parts.push(format!("  - {f}"));
        }
    }
    let text = parts.join("\n");
    if text.len() <= budget {
        Some(text)
    } else {
        Some(clip_chars(&text, budget.saturating_sub(12)))
    }
}

/// Extracts the anchor: the session's opening prompt (user prompt or collapsed schedule/bot
/// opener) and the latest compaction summary note (when the source harness compacted context).
fn render_anchor(items: &[Item], budget: usize) -> (Option<String>, HashSet<usize>) {
    let mut indices = HashSet::new();
    if budget < 200 {
        return (None, indices);
    }
    let mut parts = Vec::new();
    let first = items.iter().enumerate().find(|(_, it)| matches!(it.kind, "you" | "codealong") && !it.text.trim().is_empty());
    if let Some((i, first)) = first {
        indices.insert(i);
        let goal_budget = (budget * 2 / 3).min(1_600);
        parts.push(format!("**Original request:**\n{}", clip_chars(first.text.trim(), goal_budget)));
    }
    if let Some((i, note)) = items.iter().enumerate().rev().find(|(_, it)| it.kind == "note" && !it.stop && is_compaction_note(&it.text)) {
        indices.insert(i);
        let note_budget = (budget / 2).min(1_400);
        parts.push(format!("**Latest compaction summary:**\n{}", clip_chars(note.text.trim(), note_budget)));
    }
    if parts.is_empty() {
        return (None, indices);
    }
    let block = format!("## Goal & checkpoint\n\n{}", parts.join("\n\n"));
    (Some(block), indices)
}

fn is_compaction_note(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    text.len() > 80 && (lower.contains("compact") || lower.contains("summar") || lower.contains("context"))
}

fn extract_files(items: &[Item], cwd: &str) -> Vec<String> {
    // Keep the most-recently-touched deduplicated files in reverse-recency order, then reverse.
    let mut seen = HashSet::new();
    let mut recent = Vec::new();
    for it in items.iter().rev() {
        let Some(f) = it.file.as_deref().map(str::trim).filter(|f| !f.is_empty()) else { continue };
        let rel = relativize(f, cwd);
        if seen.insert(rel.clone()) {
            recent.push(rel);
            if recent.len() >= MAX_FILES {
                break;
            }
        }
    }
    recent.reverse();
    recent
}

fn extract_failures(items: &[Item]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut recent = Vec::new();
    for it in items.iter().rev() {
        if !it.failed {
            continue;
        }
        let label = one_line_clean(&it.text);
        let err_line = it
            .output
            .as_deref()
            .and_then(|o| o.lines().map(str::trim).find(|l| !l.is_empty()))
            .map(|l| clip_chars(l, 120));
        let entry = match err_line {
            Some(e) if !label.is_empty() => format!("{label} — {e}"),
            Some(e) => e,
            None if !label.is_empty() => label,
            None => continue,
        };
        let entry = clip_chars(&entry, 180);
        if seen.insert(entry.clone()) {
            recent.push(entry);
            if recent.len() >= MAX_FAILURES {
                break;
            }
        }
    }
    recent.reverse();
    recent
}

fn format_recent_item(it: &Item, cwd: &str) -> Option<String> {
    match it.kind {
        "you" => {
            let t = it.text.trim();
            (!t.is_empty()).then(|| format!("**User:**\n{t}"))
        }
        "agent" => {
            let t = it.text.trim();
            (!t.is_empty()).then(|| format!("**Assistant:**\n{t}"))
        }
        "peer" => {
            let t = it.text.trim();
            if t.is_empty() {
                return None;
            }
            let who = it.from.as_deref().unwrap_or("another agent");
            Some(format!("**Message from {who}:**\n{t}"))
        }
        "codealong" => {
            let t = it.text.trim();
            (!t.is_empty()).then(|| format!("**Codealong:**\n{t}"))
        }
        "note" => {
            let t = it.text.trim();
            (!t.is_empty()).then(|| format!("*[Note: {}]*", one_line_clean(t)))
        }
        "tool" => format_recent_tool(it, cwd),
        "result" => {
            if !it.answers.is_empty() {
                return Some(format_qa(&it.questions, &it.answers));
            }
            if it.failed {
                let out = it.output.as_deref().unwrap_or(&it.text).trim();
                if !out.is_empty() {
                    return Some(format!("- Tool error: {}", clip_tail(out, FAILED_OUTPUT_MAX_CHARS)));
                }
            }
            None
        }
        _ => None,
    }
}

fn format_recent_tool(it: &Item, cwd: &str) -> Option<String> {
    if !it.questions.is_empty() || !it.answers.is_empty() {
        return Some(format_qa(&it.questions, &it.answers));
    }
    let label = one_line_clean(&it.text);
    if label.is_empty() {
        return None;
    }
    let file_note = it.file.as_deref().filter(|f| !label.contains(*f)).map(|f| format!(" (`{}`)", relativize(f, cwd))).unwrap_or_default();
    if it.failed {
        let mut line = format!("- Tool failed: {label}{file_note}");
        if let Some(out) = it.output.as_deref().map(str::trim).filter(|o| !o.is_empty()) {
            line.push_str(&format!("\n  ```\n  {}\n  ```", clip_tail(out, FAILED_OUTPUT_MAX_CHARS)));
        }
        Some(line)
    } else {
        Some(format!("- Tool: {label}{file_note}"))
    }
}

fn format_compact_item(it: &Item, cwd: &str) -> Option<String> {
    match it.kind {
        "you" => {
            let t = one_line_clean(&it.text);
            (!t.is_empty()).then(|| format!("- User: {}", clip_chars(&t, COMPACT_MAX_CHARS)))
        }
        "agent" => {
            let t = one_line_clean(&it.text);
            (!t.is_empty()).then(|| format!("- Assistant: {}", clip_chars(&t, COMPACT_MAX_CHARS)))
        }
        "peer" => {
            let t = one_line_clean(&it.text);
            let who = it.from.as_deref().unwrap_or("agent");
            (!t.is_empty()).then(|| format!("- {who}: {}", clip_chars(&t, COMPACT_MAX_CHARS)))
        }
        "codealong" => {
            let t = one_line_clean(&it.text);
            (!t.is_empty()).then(|| format!("- Codealong: {}", clip_chars(&t, COMPACT_MAX_CHARS)))
        }
        "note" => {
            let t = one_line_clean(&it.text);
            (!t.is_empty()).then(|| format!("- Note: {}", clip_chars(&t, COMPACT_MAX_CHARS)))
        }
        "tool" => {
            if !it.answers.is_empty() {
                let qa = one_line_clean(&format_qa(&it.questions, &it.answers));
                return Some(format!("- {}", clip_chars(&qa, COMPACT_MAX_CHARS)));
            }
            if it.failed {
                let label = one_line_clean(&it.text);
                let file = it.file.as_deref().map(|f| format!(" ({})", relativize(f, cwd))).unwrap_or_default();
                return (!label.is_empty()).then(|| format!("- Failed tool: {}{file}", clip_chars(&label, COMPACT_MAX_CHARS)));
            }
            None
        }
        _ => None,
    }
}

fn format_qa(questions: &[crate::harness::Question], answers: &std::collections::BTreeMap<String, Vec<String>>) -> String {
    let mut lines = vec!["**Questions & answers:**".to_string()];
    if !answers.is_empty() {
        for (q, ans) in answers {
            lines.push(format!("- Q: {} → A: {}", one_line_clean(q), ans.join(", ")));
        }
    } else {
        for q in questions {
            lines.push(format!("- Q: {}", one_line_clean(&q.question)));
        }
    }
    lines.join("\n")
}

/// Renders the complete Markdown transcript saved to disk for on-demand reading by the target agent.
pub fn render_full_markdown(input: &PacketInput<'_>, items: &[Item]) -> String {
    let mut out = String::new();
    out.push_str(&format!("# Full transcript: {}\n\n", one_line_clean(input.source_title)));
    out.push_str(&format!("- Source: `{}` ({} · {})\n", input.source_key, input.source_harness, input.source_account));
    out.push_str(&format!("- Workspace: `{}`\n", input.cwd));
    if let Some(branch) = input.branch.filter(|b| !b.is_empty()) {
        out.push_str(&format!("- Branch: `{branch}`\n"));
    }
    if let Some(pr) = &input.pr {
        out.push_str(&format!("- PR: #{} \"{}\" ({})\n", pr.number, one_line_clean(&pr.title), pr.url));
    }
    out.push('\n');

    for it in items {
        match it.kind {
            "you" if !it.text.trim().is_empty() => {
                out.push_str(&format!("## User\n\n{}\n\n", it.text.trim()));
            }
            "agent" if !it.text.trim().is_empty() => {
                out.push_str(&format!("## Assistant\n\n{}\n\n", it.text.trim()));
            }
            "peer" if !it.text.trim().is_empty() => {
                let who = it.from.as_deref().unwrap_or("another agent");
                out.push_str(&format!("## Message from {who}\n\n{}\n\n", it.text.trim()));
            }
            "codealong" if !it.text.trim().is_empty() => {
                out.push_str(&format!("## Codealong\n\n{}\n\n", it.text.trim()));
            }
            "note" if !it.text.trim().is_empty() => {
                out.push_str(&format!("> Note: {}\n\n", it.text.trim()));
            }
            "tool" => {
                if !it.questions.is_empty() || !it.answers.is_empty() {
                    out.push_str(&format!("{}\n\n", format_qa(&it.questions, &it.answers)));
                    continue;
                }
                let label = one_line_clean(&it.text);
                if label.is_empty() {
                    continue;
                }
                let status = if it.failed { " [FAILED]" } else { "" };
                out.push_str(&format!("### Tool{status}: {label}\n"));
                if let Some(f) = it.file.as_deref() {
                    out.push_str(&format!("File: `{}`\n", relativize(f, input.cwd)));
                }
                if let Some(inp) = it.input.as_deref().map(str::trim).filter(|s| !s.is_empty() && !label.contains(*s)) {
                    out.push_str(&format!("\n```\n{}\n```\n", clip_chars(inp, 2_000)));
                }
                if let Some(res) = it.output.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    let cap = if it.failed { 3_000 } else { 1_000 };
                    out.push_str(&format!("\nOutput:\n```\n{}\n```\n", clip_tail(res, cap)));
                }
                out.push('\n');
            }
            _ => {}
        }
    }
    out
}

/// Deterministic, path-safe transcript file path under `dir`.
pub fn handoff_file_path(dir: &Path, title: &str, id: &str) -> PathBuf {
    let (y, m, d) = crate::util::civil_from_days(crate::util::today_local());
    let short: String = id.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect();
    let short = if short.is_empty() { "session".to_string() } else { short };
    let slug: String = title
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .take(5)
        .collect::<Vec<_>>()
        .join("-");
    let name = if slug.is_empty() {
        format!("{y:04}-{m:02}-{d:02}-{short}.md")
    } else {
        format!("{y:04}-{m:02}-{d:02}-{short}-{}.md", clip_ascii(&slug, 40))
    };
    dir.join(name)
}

fn write_transcript_file(path: &Path, markdown: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
        prune_old_files(parent, now_ms());
    }
    std::fs::write(path, markdown)?;
    Ok(())
}

fn prune_old_files(dir: &Path, now: i64) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        if crate::util::mtime_ms(&p).is_some_and(|mt| now - mt > KEEP_FILES_MS) {
            let _ = std::fs::remove_file(&p);
        }
    }
}

fn relativize(path: &str, cwd: &str) -> String {
    if !cwd.is_empty() {
        let prefix = cwd.trim_end_matches('/');
        if let Some(rest) = path.strip_prefix(prefix).and_then(|r| r.strip_prefix('/')) {
            if !rest.is_empty() {
                return rest.to_string();
            }
        }
    }
    path.to_string()
}

fn one_line_clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clip_ascii(s: &str, max: usize) -> &str {
    if s.len() <= max {
        s
    } else {
        let mut end = max;
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        &s[..end]
    }
}

/// Truncates `s` to at most `max_chars` characters with a clean ellipsis.
fn clip_chars(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut iter = s.char_indices();
    match iter.nth(max_chars) {
        None => s.to_string(),
        Some((byte_idx, _)) => {
            let keep = s[..byte_idx].trim_end();
            format!("{keep}…")
        }
    }
}

/// Keeps the tail of long error output (where exit codes and assertions live).
fn clip_tail(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    let skip = count - max_chars;
    let start = s.char_indices().nth(skip).map(|(i, _)| i).unwrap_or(0);
    let tail = s[start..].trim_start();
    format!("…\n{tail}")
}

/// Clips an oversized single turn by keeping both its opening (~60%) and closing (~40%).
fn clip_head_tail(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars || max_chars < 40 {
        return clip_chars(s, max_chars);
    }
    let head_n = (max_chars * 3) / 5;
    let tail_n = max_chars.saturating_sub(head_n + 24);
    let head_end = s.char_indices().nth(head_n).map(|(i, _)| i).unwrap_or(s.len());
    let tail_start = s.char_indices().nth(count.saturating_sub(tail_n)).map(|(i, _)| i).unwrap_or(0);
    format!("{}\n\n…[clipped]…\n\n{}", s[..head_end].trim_end(), s[tail_start..].trim_start())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Harness;
    use std::collections::BTreeMap;

    fn sample_input<'a>(transcript_file: Option<&'a Path>, budget: usize, directive: &'a str) -> PacketInput<'a> {
        PacketInput {
            source_key: "claude:claude:abc12345",
            source_title: "Fix webhook retries",
            source_harness: "Claude Code",
            source_account: "claude",
            cwd: "/Users/me/work/api",
            branch: Some("fix/retries"),
            repo: Some("api"),
            pr: Some(PrSummary { number: 42, title: "Fix webhook retries".into(), url: "https://github.com/acme/api/pull/42".into(), state: "open".into() }),
            todos: vec!["Fix flaky retry backoff".into()],
            reason: Reason::Manual,
            directive,
            transcript_file,
            budget,
            read_capped: false,
        }
    }

    fn tool(id: &str, text: &str, file: Option<&str>) -> Item {
        Item { id: Some(id.into()), file: file.map(String::from), ..transcript::item(10, "tool", text) }
    }

    fn result(id: &str, output: &str, failed: bool) -> Item {
        Item { id: Some(id.into()), output: Some(output.into()), failed, ..transcript::item(11, "result", "") }
    }

    #[test]
    fn short_conversation_renders_verbatim_with_workspace_metadata_and_footprint() {
        let path = PathBuf::from("/tmp/handoffs/2026-11-24-abc-fix.md");
        let items = vec![
            transcript::item(1, "you", "Fix the exponential backoff bug in webhooks."),
            Item { withdrawn: true, ..transcript::item(2, "you", "Never mind this typo") },
            tool("t1", "Read · src/retry.rs", Some("/Users/me/work/api/src/retry.rs")),
            result("t1", "fn backoff() {}", false),
            tool("t2", "Bash · cargo test", None),
            result("t2", "thread 'backoff' panicked at overflow", true),
            transcript::item(12, "agent", "Found an overflow in `retry.rs:42` when attempt > 30."),
        ];
        let input = sample_input(Some(&path), CLI_BUDGET, "Add a saturating cap and regression test.");
        let packet = build_packet(&input, &items);

        assert!(packet.prompt.starts_with("# Handoff from \"Fix webhook retries\" (Claude Code · claude)"));
        assert!(packet.prompt.contains("branch `fix/retries`"));
        assert!(packet.prompt.contains("Pull request: #42"));
        assert!(packet.prompt.contains("Linked todos: Fix flaky retry backoff"));
        assert!(packet.prompt.contains("Full transcript: `/tmp/handoffs/2026-11-24-abc-fix.md`"));
        assert!(packet.prompt.contains("`src/retry.rs`"), "relativized to cwd");
        assert!(packet.prompt.contains("panicked at overflow"), "failure captured");
        assert!(!packet.prompt.contains("Never mind this typo"), "withdrawn prompt dropped");
        assert!(packet.prompt.contains("## Conversation"), "short session keeps full verbatim conversation");
        assert!(packet.prompt.contains("## Next step\n\nAdd a saturating cap and regression test."));
        assert_eq!(packet.omitted_items, 0);
        assert_eq!(packet.files, vec!["src/retry.rs"]);
        assert_eq!(packet.failures.len(), 1);
    }

    #[test]
    fn long_conversation_tiers_goal_compaction_middle_and_recent_within_budget() {
        let mut items = vec![
            transcript::item(1, "you", "Original goal: migrate billing ledger to double-entry accounting."),
        ];
        for i in 0..80 {
            items.push(transcript::item(10 + i * 2, "agent", format!("Step {i}: updated module {i} with intermediate notes and verification output. {}", "detail ".repeat(40))));
            items.push(transcript::item(11 + i * 2, "you", format!("Follow up {i}: check edge case {i} in ledger reconciliation.")));
        }
        items.push(transcript::item(500, "note", "Conversation compacted: completed schema migration and phase 1 backfill; remaining work is invoice reconciliation."));
        items.push(transcript::item(501, "you", "Now wire up invoice reconciliation tests."));
        items.push(transcript::item(502, "agent", "I wrote the test scaffold in tests/reconcile.rs; two assertions are failing on rounding."));

        let path = PathBuf::from("/tmp/handoffs/long.md");
        let input = sample_input(Some(&path), 4_500, "Fix the rounding assertions.");
        let packet = build_packet(&input, &items);

        assert!(packet.prompt.len() <= 5_200, "stays close to budget: {}", packet.prompt.len());
        assert!(packet.prompt.contains("Original goal: migrate billing ledger"), "preserves original goal");
        assert!(packet.prompt.contains("Latest compaction summary:"), "preserves compaction summary");
        assert!(packet.prompt.contains("## Earlier turns (compacted)"), "compacts middle");
        assert!(packet.prompt.contains("## Recent turns"), "keeps recent turns verbatim");
        assert!(packet.prompt.contains("two assertions are failing on rounding"), "latest turn verbatim");
        assert!(packet.prompt.ends_with("## Next step\n\nFix the rounding assertions."), "directive never truncated");
        assert!(packet.omitted_items > 0);
        // Full markdown transcript retains every turn, including step 0 and step 79.
        assert!(packet.transcript_markdown.contains("Step 0:"));
        assert!(packet.transcript_markdown.contains("Step 79:"));
    }

    #[test]
    fn long_scheduled_session_keeps_codealong_opener_as_original_request() {
        let mut items = vec![
            transcript::item(1, "codealong", "Audit nightly deploy failures and file issues.\n\nThis comes from the schedule “Nightly”: its 2:00 run."),
        ];
        for i in 0..80 {
            items.push(transcript::item(10 + i * 2, "agent", format!("Step {i}: inspected deploy logs and checked service health. {}", "detail ".repeat(40))));
            items.push(transcript::item(11 + i * 2, "you", "continue"));
        }
        let path = PathBuf::from("/tmp/handoffs/sched-long.md");
        let input = sample_input(Some(&path), 4_500, "Finish auditing the remaining services.");
        let packet = build_packet(&input, &items);

        let anchor = packet.prompt.split("**Original request:**\n").nth(1).and_then(|s| s.split("\n\n").next()).unwrap_or("");
        assert!(anchor.contains("Audit nightly deploy failures"), "expected schedule opener in anchor, got: {anchor:?}");
        assert_ne!(anchor.trim(), "continue", "later user follow-up must not replace schedule opener");
    }

    #[test]
    fn chained_handoff_unwraps_prior_header_without_nesting() {
        // First handoff: Claude → Codex.
        let p1_file = PathBuf::from("/tmp/handoffs/first.md");
        let first_items = vec![
            transcript::item(1, "you", "Build the export CLI."),
            transcript::item(2, "agent", "Scaffolded CLI flags."),
        ];
        let p1 = build_packet(&sample_input(Some(&p1_file), CLI_BUDGET, "Add CSV streaming."), &first_items);

        // Second handoff: Codex → Antigravity, where Codex's first user message was `p1.prompt`.
        let p2_file = PathBuf::from("/tmp/handoffs/second.md");
        let second_items = vec![
            transcript::item(10, "you", p1.prompt.clone()),
            transcript::item(11, "agent", "Implemented CSV streaming in src/csv.rs."),
        ];
        let input2 = PacketInput {
            source_key: "codex:codex:def67890",
            source_title: "Export CLI",
            source_harness: "Codex",
            source_account: "codex",
            ..sample_input(Some(&p2_file), CLI_BUDGET, "Review performance.")
        };
        let p2 = build_packet(&input2, &second_items);

        assert_eq!(p2.prior_chain.len(), 1);
        assert_eq!(p2.prior_chain[0].source_harness, "Claude Code");
        assert_eq!(p2.prior_chain[0].transcript_file.as_deref(), Some("/tmp/handoffs/first.md"));
        assert!(p2.prompt.contains("- Prior handoff: \"Fix webhook retries\" (Claude Code · claude) — transcript: `/tmp/handoffs/first.md`"));
        assert!(p2.prompt.contains("Add CSV streaming."), "kept user's previous directive");
        assert!(p2.prompt.contains("Implemented CSV streaming"), "kept second session's work");
        assert_eq!(p2.prompt.matches("# Handoff from \"").count(), 1, "no nested handoff headers");
    }

    #[test]
    fn questions_and_answers_and_multibyte_unicode_clip_safely() {
        let mut answers = BTreeMap::new();
        answers.insert("Which strategy?".into(), vec!["Tiered deterministic".into()]);
        let items = vec![
            Item { id: Some("q1".into()), ..transcript::item(1, "tool", "AskUserQuestion") },
            Item { id: Some("q1".into()), answers, ..transcript::item(2, "result", "") },
            transcript::item(3, "agent", "🔥".repeat(2000)),
        ];
        let input = sample_input(None, URL_BUDGET, "");
        let packet = build_packet(&input, &items);
        assert!(packet.prompt.contains("Which strategy? → A: Tiered deterministic"));
        assert!(packet.prompt.contains("## Next step"));
    }

    /// A copy kept beside a session a usage limit stopped waits for you, natively or in a handoff to
    /// another harness, as Keep original open says of it: the original carries on once its limit
    /// lifts, and both would take up the same work. One that takes the session's place carries on.
    #[test]
    fn a_copy_kept_beside_a_session_at_its_limit_waits() {
        let limited = Session { limit: Some(Default::default()), ..Session::new(Harness::Claude, "claude", "s1") };
        let bots = Session { bot: Some(crate::model::SessionBot { id: "b-1".into(), ..Default::default() }), ..limited.clone() };
        for s in [&limited, &bots] {
            let told = |ask: Ask| render_directive(&Reason::of(s), &directive(s, &ask));
            let to = Ask { account: "codex".into(), ..Default::default() };
            let kept = Ask { keep: true, ..to.clone() };
            assert_eq!(native_prompt(s, &kept), "");
            assert!(told(kept.clone()).contains("wait for the user's next instruction"), "{}", told(kept.clone()));
            assert!(told(Ask { prompt: "Look at #12".into(), ..kept.clone() }).ends_with("Look at #12"));
            for goes_on in [to, Ask { replaces: true, ..kept }] {
                assert!(told(goes_on.clone()).contains("handed off here to carry on"), "{}", told(goes_on));
            }
        }
    }

    /// A bot's session its account's sign-in stopped carries on where it's moved, natively or in a
    /// handoff; any other waits there for you, as it did where it was, and so does a copy kept
    /// beside a bot's.
    #[test]
    fn a_bots_session_moved_off_a_signed_out_account_carries_on() {
        let out = crate::model::SignedOut { at: 1, said: "OAuth token revoked · Please run /login".into(), ..Default::default() };
        let yours = Session { signed_out: Some(out), ..Session::new(Harness::Claude, "claude", "s1") };
        let bots = Session { bot: Some(crate::model::SessionBot { id: "b-1".into(), ..Default::default() }), ..yours.clone() };
        let ask = Ask { account: "claude2".into(), ..Default::default() };
        assert_eq!(native_prompt(&bots, &ask), crate::send::by_codealong(crate::bots::switch::GO_ON_SIGNED_OUT));
        assert_eq!(native_prompt(&bots, &Ask { prompt: "Look at #12 first".into(), ..ask.clone() }), "Look at #12 first");
        assert_eq!((native_prompt(&yours, &ask), native_prompt(&bots, &Ask { keep: true, ..ask })), (String::new(), String::new()));
        assert_eq!(Reason::of(&bots), Reason::SignedOut("Stopped as claude's sign-in was turned down".into()));
        assert!(Reason::of(&bots).default_directive().contains("handed off here to carry on"));
        assert_eq!(Reason::of(&yours), Reason::Manual);
        // To another harness: the bot's own goes on, by its reason; a copy beside it waits for you.
        let to = |s: &Session, keep: bool, prompt: &str| directive(s, &Ask { account: "codex".into(), keep, prompt: prompt.into(), ..Default::default() });
        assert_eq!((to(&bots, false, "").as_str(), to(&bots, true, "Look at #12").as_str(), to(&yours, true, "").as_str()), ("", "Look at #12", ""));
        assert_eq!(to(&bots, true, ""), Reason::Manual.default_directive());
    }

    /// A copy whose move withdrew the call its session waited on you to allow is told the call
    /// never ran, natively or in a handoff; your own words go first, and the withdrawal before a
    /// usage limit's carry-on.
    #[test]
    fn a_copy_is_told_the_call_its_move_withdrew_never_ran() {
        let call = crate::harness::Pending { id: "t1".into(), label: "Bash · `make deploy`".into(), ..Default::default() };
        let waited = waited_for(&call);
        assert_eq!(waited, "to allow Bash · `make deploy`");
        assert_eq!(waited_for(&crate::harness::Pending { label: "Ship it on Friday?".into(), questions: vec![crate::harness::Question { question: "Ship it on Friday?".into(), header: None, options: Vec::new(), multi_select: false, form: None }], ..call.clone() }), "to answer “Ship it on Friday?”");
        assert_eq!(waited_for(&crate::harness::Pending { plan: true, ..call.clone() }), "to approve its plan");
        let withdrew = Ask { account: "claude2".into(), withdrew: Some(waited.clone()), ..Default::default() };
        let mut limited = Session::new(Harness::Claude, "claude", "s1");
        limited.limit = Some(Default::default());
        let told = native_prompt(&limited, &withdrew);
        assert!(crate::send::from_codealong(&told).is_some(), "{told}");
        assert!(told.contains("while it waited for your user to allow Bash · `make deploy`, and the move withdrew that request unanswered"), "{told}");
        assert_eq!(native_prompt(&limited, &Ask { prompt: " Ship it ".into(), ..withdrew.clone() }), "Ship it");
        assert_eq!(native_prompt(&limited, &Ask { account: "claude2".into(), ..Default::default() }), crate::send::by_codealong(start::GO_ON));
        assert_eq!(native_prompt(&Session::new(Harness::Claude, "claude", "s1"), &Ask { account: "claude2".into(), ..Default::default() }), "");

        assert_eq!(directive(&limited, &withdrew), withdrew_note(&waited));
        assert_eq!(directive(&limited, &Ask { prompt: "Ship it".into(), ..withdrew.clone() }), "Ship it");
        assert_eq!(directive(&limited, &Ask::default()), "");
    }

    /// A copy that takes its session's place goes on with what's the session's own (a bot's
    /// tools): a move's, and a deferred move's, started beside it only to look again before it
    /// takes over; a copy kept beside it, which isn't the bot's, goes without.
    #[test]
    fn a_bots_copy_that_takes_over_goes_on_with_its_tools_and_a_kept_copy_without() {
        let bot = crate::model::SessionBot { id: "b-sec".into(), n: 14, current: true, ..Default::default() };
        let s = Session { bot: Some(bot), ..Session::new(Harness::Claude, "claude", "s1") };
        let tools = Some(crate::bots::tools::BotTools { bot: "b-sec".into(), n: 14, asks_first: false });
        let moved = Ask { account: "claude2".into(), ..Default::default() };
        let deferred = Ask { keep: true, replaces: true, ..moved.clone() };
        let kept = Ask { keep: true, ..moved.clone() };
        assert_eq!((moved.takes_over(), deferred.takes_over(), kept.takes_over()), (true, true, false));
        assert_eq!(copy_tools(&s, &moved), tools);
        assert_eq!(copy_tools(&s, &deferred), tools, "a deferred move's copy takes over");
        assert_eq!(copy_tools(&s, &kept), None, "a kept copy isn't the bot's");
        assert_eq!(copy_tools(&Session::new(Harness::Claude, "claude", "s2"), &moved), None);
    }

    #[test]
    fn uses_native_move_for_all_same_harness_claude_moves_except_claude_app() {
        let acct = |name: &str, harness: &str| AccountCfg {
            name: name.into(),
            harness: harness.into(),
            home: format!("~/.{name}"),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        };
        let claude_s = Session::new(Harness::Claude, "claude", "s1");
        let codex_s = Session::new(Harness::Codex, "codex", "s2");
        let claude2 = acct("claude2", "claude");
        let codex = acct("codex", "codex");
        let codex2 = acct("codex2", "codex");

        assert!(uses_native_move(&claude_s, &claude2, &Ask { account: "claude2".into(), ..Default::default() }));
        assert!(uses_native_move(&claude_s, &claude2, &Ask { account: "claude2".into(), keep: true, ..Default::default() }));
        assert!(uses_native_move(&claude_s, &claude2, &Ask { account: "claude2".into(), prompt: "Do X".into(), ..Default::default() }));
        assert!(uses_native_move(&claude_s, &claude2, &Ask { account: "claude2".into(), model: Some("opus".into()), ..Default::default() }));
        assert!(uses_native_move(&claude_s, &claude2, &Ask { account: "claude2".into(), place: Some(Place::Codealong), ..Default::default() }));
        assert!(!uses_native_move(&claude_s, &claude2, &Ask { account: "claude2".into(), place: Some(Place::ClaudeApp), ..Default::default() }));
        assert!(!uses_native_move(&claude_s, &codex, &Ask { account: "codex".into(), ..Default::default() }));
        assert!(!uses_native_move(&codex_s, &codex2, &Ask { account: "codex2".into(), ..Default::default() }));

        let hosted = Session { hosted: true, ..claude_s.clone() };
        let bg = Session { attach_command: Some("claude attach abc".into()), ..claude_s.clone() };
        let home = Path::new("/tmp");
        assert_eq!(native_place(&hosted, &claude2, None, home).unwrap(), Place::Codealong);
        assert_eq!(native_place(&bg, &claude2, None, home).unwrap(), Place::Background);
        assert_eq!(native_place(&claude_s, &claude2, None, home).unwrap(), Place::Terminal);
        assert_eq!(native_place(&claude_s, &claude2, Some(Place::Codealong), home).unwrap(), Place::Codealong);
    }

    #[test]
    fn transcript_file_is_written_and_stale_files_are_pruned() {
        let dir = crate::fixtures::scratch("handoff-files");
        let stale = dir.join("2020-01-01-old.md");
        std::fs::write(&stale, "old").unwrap();
        let old_time = std::time::SystemTime::now() - std::time::Duration::from_secs(60 * 60 * 24 * 45);
        std::fs::File::options().write(true).open(&stale).unwrap().set_modified(old_time).unwrap();

        let fresh = handoff_file_path(&dir, "Fix login & tests!", "abc12345-ffff");
        write_transcript_file(&fresh, "# Full transcript\n").unwrap();
        assert!(fresh.is_file());
        assert!(!stale.exists(), "files older than 30 days are pruned");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn withdrew_note_reads_back_concisely_for_its_card() {
        assert_eq!(glance(&withdrew_note("to approve its plan")).unwrap().words(), "Moved · withdrew plan approval");
        assert_eq!(glance(&withdrew_note("to allow Bash")).unwrap().words(), "Moved · withdrew “allow Bash”");
        assert_eq!(glance(&withdrew_note("to answer “Pick one”")).unwrap().words(), "Moved · withdrew “Pick one”");
        assert_eq!(glance(&withdrew_note("to allow Bash")).unwrap().about, crate::glance::About::CarryOn);
        assert_eq!(glance("Unrelated message"), None);
    }

    /// A move's preview, and a dry run's, change nothing: a session whose worktree is gone keeps it
    /// gone until the move goes, which makes it again for the copy (`session_home`).
    #[test]
    fn a_previewed_move_leaves_a_gone_worktree_gone() {
        let homes = (crate::fixtures::scratch("handoff-gone-a"), crate::fixtures::scratch("handoff-gone-b"));
        let main = crate::fixtures::scratch("handoff-gone-main");
        let git = |args: &[&str]| {
            let dir = main.to_string_lossy().into_owned();
            crate::procs::run("git", &[&["-C", dir.as_str()], args].concat(), None, std::time::Duration::from_secs(30)).expect("git")
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-q", "--allow-empty", "-m", "init"]);
        let root = main.join(".claude/worktrees/brave-otter");
        let root_s = root.to_string_lossy().into_owned();
        git(&["worktree", "add", "-q", "-b", "worktree-brave-otter", &root_s]);
        git(&["worktree", "remove", &root_s]);
        let s = Session { live: false, cwd: root_s.clone(), branch: Some("worktree-brave-otter".into()), ..crate::fixtures::session("claude:claude:gone") };
        let board = Board { lanes: vec![crate::fixtures::lane(&main.to_string_lossy(), vec![s])], ..Board::default() };
        let acct = |name: &str, home: &Path| AccountCfg { name: name.into(), harness: "claude".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let cfg = Config { accounts: vec![acct("claude", &homes.0), acct("claude2", &homes.1)], ..Config::default() };

        preview(&board, &cfg, "claude:claude:gone", &Ask { account: "claude2".into(), ..Default::default() }).unwrap();
        assert!(!root.exists(), "a preview made it again");
        let (_, _, _, cwd) = session_home(&board, &cfg, "claude:claude:gone", false).unwrap();
        assert_eq!(cwd, *main);
        assert!(!root.exists());
        let (_, _, _, cwd) = session_home(&board, &cfg, "claude:claude:gone", true).unwrap();
        assert_eq!(cwd, root);
        assert!(root.is_dir());
    }

    #[test]
    fn host_app_session_refuses_move_and_handoff() {
        let dir = crate::fixtures::scratch("handoff-host-app");
        let other = crate::fixtures::scratch("handoff-host-app-other");
        let acct = |name: &str, harness: &str| AccountCfg {
            name: name.into(), harness: harness.into(), home: dir.to_string_lossy().into_owned(),
            command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None,
        };
        let cfg = Config { accounts: vec![acct("antigravity", "antigravity"), acct("claude", "claude")], ..Config::default() };
        let mut s = Session {
            title: "Layout audit".into(),
            status: crate::model::Status::Idle,
            live: false,
            cwd: dir.to_string_lossy().into_owned(),
            ..Session::new(Harness::Antigravity, "antigravity", "s1")
        };
        crate::board::apply_host_app(&mut s, crate::model::SessionHostApp { name: "Atlas Desktop".into(), openable: true }, false);
        let board = Board {
            lanes: vec![
                crate::fixtures::lane(&dir.to_string_lossy(), vec![s.clone()]),
                crate::fixtures::lane(&other.to_string_lossy(), vec![]),
            ],
            ..Board::default()
        };
        let engine = crate::engine::Handle::over(board.clone());

        // Account move refused before stopping/moving.
        let err = run_move(&engine, &cfg, &s.key, crate::actions::params::Move { account: "claude".into(), ..Default::default() }, &crate::actions::From::Here).unwrap_err();
        assert!(err.contains("Atlas Desktop"), "{err}");

        // Folder move refused before stopping/moving.
        let err = run_move(&engine, &cfg, &s.key, crate::actions::params::Move { lane: other.to_string_lossy().into_owned(), ..Default::default() }, &crate::actions::From::Here).unwrap_err();
        assert!(err.contains("Atlas Desktop"), "{err}");

        // Direct execute_as refused even with keep = true.
        let err = execute_as(&board, &cfg, &s.key, &Ask { account: "claude".into(), keep: true, ..Default::default() }, None).unwrap_err().to_string();
        assert!(err.contains("Atlas Desktop"), "{err}");
    }

    /// A session a move takes elsewhere moves once, however many ask: not while another move of it
    /// is under way, nor once it has moved, though the board doesn't show its copy yet. Two clicks
    /// a second apart once made two copies of a bot's session, and both answered.
    #[test]
    fn a_session_is_moved_once_however_many_ask() {
        let dir = crate::fixtures::scratch("handoff-once");
        let acct = |name: &str| AccountCfg { name: name.into(), harness: "claude".into(), home: dir.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let cfg = Config { accounts: vec![acct("claude"), acct("claude2")], ..Config::default() };
        let key = "claude:claude:moves-once";
        let s = Session { title: "Atlas".into(), cwd: dir.to_string_lossy().into_owned(), status: crate::model::Status::Idle, ..crate::fixtures::session(key) };
        let board = Board { lanes: vec![crate::fixtures::lane(&dir.to_string_lossy(), vec![s])], ..Board::default() };
        let engine = crate::engine::Handle::over(board.clone());

        // While one is under way, every other way to move it is turned down before it starts one.
        let first = one_move(&board, &Default::default(), key, now_ms()).unwrap();
        let account = crate::actions::params::Move { account: "claude2".into(), ..Default::default() };
        let folder = crate::actions::params::Move { lane: dir.to_string_lossy().into_owned(), ..Default::default() };
        for to in [account, folder] {
            assert_eq!(run_move(&engine, &cfg, key, to, &crate::actions::From::Here).unwrap_err(), "It's moving already.");
        }
        let queued = crate::agentmove::MoveRequest { session: key.into(), target_account: "claude2".into(), at: now_ms(), ..Default::default() };
        assert_eq!(run_deferred_move(&engine, &cfg, &queued).unwrap_err(), "It's moving already.");
        // One that came to nothing leaves it free to move.
        drop(first);
        drop(one_move(&board, &Default::default(), key, now_ms()).unwrap());

        // Moved: not again, though the board is from before its copy.
        let (path, copy) = (dir.join("origins.json"), "claude:claude2:copy");
        crate::origins::write_handoff_in(&path, copy, key, true, None, true, false).unwrap();
        let moved: crate::origins::Store = crate::store::read_or_default(&path);
        let now = now_ms();
        assert_eq!(one_move(&board, &moved, key, now).err().unwrap(), "“Atlas” has moved to claude2 already.");
        // Its copy moves on from there, and a copy long gone doesn't keep it from moving again.
        assert!(one_move(&board, &moved, copy, now).is_ok());
        assert!(one_move(&board, &moved, key, now + crate::origins::LAUNCHING_TIMEOUT_MS + 1_000).is_ok());

        // One whose copy names itself only once it has started (Codex) is moving until it does: in
        // a terminal however long that takes, unless its start is stopped or ended; anywhere else,
        // where nothing says it was given up on, for its first moments. A copy kept beside it
        // isn't a move.
        let waits = |keep: bool, terminal: bool| {
            let start = crate::origins::Pending { from: key.into(), how: crate::model::OriginHow::Fork, lane: "/work".into(), account: "codex".into(), at: now, helper: false, report: false, opens: Some("# Handoff".into()), terminal, incognito: false };
            let handover = crate::origins::PendingHandover { keep, was_pinned: false, seen_through: None };
            crate::origins::Store { pending: vec![start], handovers: [(now, handover)].into(), ..Default::default() }
        };
        let turned_down = |store: &crate::origins::Store, after: i64| one_move(&board, store, key, now + after).err();
        let long = crate::origins::LAUNCHING_TIMEOUT_MS + 60_000;
        assert!(turned_down(&waits(false, true), 0).unwrap().starts_with("It's moving to codex already"));
        assert!(turned_down(&waits(false, true), long).is_some(), "its terminal waits on a screen of its own");
        assert!(turned_down(&crate::origins::Store { ended: [now].into(), ..waits(false, true) }, long).is_none());
        assert!(turned_down(&waits(false, false), 0).is_some());
        assert!(turned_down(&waits(false, false), long).is_none());
        assert!(turned_down(&waits(true, true), 0).is_none());
    }
}
