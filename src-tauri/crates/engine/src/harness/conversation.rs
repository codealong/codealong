//! A session's panel: its conversation page by page, what it's writing ahead of its record, and the
//! calls of its turn. Asked by transcript.rs, actions/prompts.rs, cli/whoami.rs, cycle.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use super::{Base, Ctx};
use crate::attachments;
use crate::model::Session;

/// A session's panel: its conversation page by page, what it's writing ahead of its record, and the
/// calls of its turn.
pub trait Conversation: Base {
    /// The session's conversation, a page back from `before` (from the newest when none).
    fn conversation(&self, _ctx: &Ctx, _session: &Session, _before: Option<u64>, _limit: usize) -> Result<Page> {
        bail!("Codealong can't read {} conversations yet.", self.harness().word())
    }

    /// What the session said and did after `after`.
    fn conversation_after(&self, _ctx: &Ctx, _session: &Session, _after: u64) -> Result<Page> {
        bail!("Codealong can't read {} conversations yet.", self.harness().word())
    }

    /// Full output of the clipped tool item at `(cursor, n)` in the session's record, loaded on
    /// demand when the call is expanded (`api::SESSION_TOOL_OUTPUT`).
    fn tool_output(&self, _ctx: &Ctx, _session: &Session, _cursor: u64, _n: u32) -> Result<Option<codealong_peer::api::ToolOutput>> {
        Ok(None)
    }

    /// What the session said and did at `cursor`, a place one of its items has: for the files a
    /// call there handed you or an agent reply linked in Markdown (`transcript::cited_at`).
    fn conversation_at(&self, _ctx: &Ctx, _session: &Session, _cursor: u64) -> Result<Vec<Item>> {
        Ok(Vec::new())
    }

    /// What the session is writing that its record doesn't have yet, where the harness hands
    /// Codealong a reply as it's written: the panel shows it at the end of the conversation until
    /// the record catches up. Asked as a panel opens and as the record grows, so it only looks.
    fn writing(&self, _session: &Session) -> Option<String> {
        None
    }

    /// The whole input of each tool call the session made that has no result yet: the command
    /// it's running now, or the call waiting on you. The `codealong` command finds the session
    /// that runs it from these when no process above it is a session (caller.rs). The harness
    /// must have written the call before running it, which Claude Code doesn't always do
    /// (`.claude/rules/claude-code.md`).
    fn open_calls(&self, _ctx: &Ctx, _session: &Session) -> Vec<String> {
        Vec::new()
    }

    /// The whole input of each tool call of the session's turn, answered or not:
    /// `codealong browser mcp` finds the session that made a browser call among these when no
    /// process above it is the session's (devtools.rs `browser_pages_on`), and the call may be
    /// answered by the time it asks. The open ones where a harness says no more.
    fn turn_calls(&self, ctx: &Ctx, session: &Session) -> Vec<String> {
        self.open_calls(ctx, session)
    }
}

/// Where a prompt's image bytes live in the session's record.
#[derive(Debug, Clone, PartialEq)]
pub enum ImageData {
    /// Base64-encoded bytes inline in the record (Claude Code, Codex, OpenCode).
    Base64(String),
    /// A local file path the record points to (Antigravity's `media[].uri`).
    Path(PathBuf),
}

/// An image a prompt came with, as the session's record has it.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    /// Its number where the prompt's text names it (`[Image #2]`).
    pub number: Option<u32>,
    /// Where its bytes live in the record.
    pub data: ImageData,
}

impl Image {
    /// Inline base64-encoded bytes, as Claude Code records them.
    pub fn from_base64(number: Option<u32>, base64: String) -> Image {
        Image { number, data: ImageData::Base64(base64) }
    }

    /// From a `data:image/png;base64,…` URL, which is how Codex and OpenCode record one.
    pub fn from_data_url(url: &str) -> Option<Image> {
        let (kind, base64) = url.strip_prefix("data:image/")?.split_once(',')?;
        kind.ends_with(";base64").then(|| Image::from_base64(None, base64.to_string()))
    }

    /// From a local file path on disk, which is how Antigravity records one (`media[].uri`).
    pub fn from_path(path: impl Into<PathBuf>) -> Image {
        Image { number: None, data: ImageData::Path(path.into()) }
    }

    /// The image's bytes, decoded from base64 or read from disk (capped at `MAX_IMAGE_BYTES`).
    pub fn bytes(&self) -> Option<Vec<u8>> {
        match &self.data {
            ImageData::Base64(b64) => data_encoding::BASE64.decode(b64.as_bytes()).ok(),
            ImageData::Path(path) => {
                let meta = std::fs::metadata(path).ok()?;
                if !meta.is_file() || meta.len() > attachments::MAX_IMAGE_BYTES as u64 {
                    return None;
                }
                std::fs::read(path).ok()
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub at: i64,
    /// `you`, `agent`, `tool` (a call, with its output when the record has it there), `result`
    /// (a call's output, by `id`), `codealong` (what Codealong sent by itself: a PR's news, a
    /// review handed back…), `peer` (another session's message, whole) or `note` (compaction,
    /// a message held for you to allow…).
    pub kind: &'static str,
    /// Prose for you, agent, peer and note; for a tool, a one-line label such as "Bash · `cargo test`".
    pub text: String,
    /// Who sent a `peer` message: the sending session's name, where its record says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// That session's key, where the message's byline gave it (send.rs `sender_key_of`): a window
    /// names the sender as a link to its session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_key: Option<String>,
    /// The id of the session's side conversation that sent a `peer` message (`Side::id`, send.rs
    /// `sender_side_of`): a window links the sender to that side conversation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_side: Option<String>,
    /// A `peer` message sent as an FYI, where its byline says so (send.rs `is_fyi`): a window
    /// marks it as one that waits on no answer.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub fyi: bool,
    /// What a `codealong` message comes to in a line (glance.rs), for its card, which a click
    /// opens to the whole of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glance: Option<crate::glance::Glance>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// A tool's whole input: the command, the file, the arguments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    /// What a shell command is for, in the agent's own words, where its harness has it say
    /// (Claude Code's `description`): a window's line for the call says it ahead of the command.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// True when `output` was clipped from a longer record (`OUTPUT_MAX`): the panel fetches the
    /// full output on demand when the call is expanded (`api::SESSION_TOOL_OUTPUT`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub output_clipped: bool,
    pub failed: bool,
    /// A reply the provider's refusal ended, as the session's flag goes by (`Session::flagged`): for
    /// what reads a reply as an answer (a review), not for the windows, which are told of none.
    #[serde(skip)]
    pub refused: bool,
    /// A shell command's call whose `input` is the whole command: its panel can run it again in
    /// a new terminal (runcode.rs).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub shell: bool,
    /// The folder a shell command ran in, when its record says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// A progress update the harness can only copy as part of the whole turn.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub fork_after_turn: bool,
    /// A prompt of yours the session took back before its agent answered, so the agent never
    /// saw it: Claude Code does that when a turn is stopped before any reply (claude/conversation.rs).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub withdrawn: bool,
    /// A note where the turn was stopped (`stopped`), which a window sets apart from the others:
    /// a stop nobody meant left only a call marked failed (asked 2026-10-26). Its text says who
    /// stopped it when Codealong did (stops.rs `attribute`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stop: bool,
    /// Its provider's safety filter blocked a reply here (`codealong_peer::api::Item::blocked`):
    /// whose it was is filled in from the session's model (`whose_filter`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked: Option<codealong_peer::api::BlockedReply>,
    /// A prompt the session took in while its turn went on, rather than one that began a turn: a
    /// message sent while it worked, which Claude Code hands to the turn (`queued_command`,
    /// claude/conversation.rs). The engine's alone (a bot's conversation, bots/voice.rs `turns`):
    /// never sent to a window.
    #[serde(skip)]
    pub queued: bool,
    /// The questions a call asks you (Claude Code's `AskUserQuestion`), so the panel shows them
    /// as questions rather than the call's input.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<crate::harness::Question>,
    /// Your answers to them, on the call's result: each question's text to what you picked or
    /// wrote, several where it took more.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub answers: BTreeMap<String, Vec<String>>,
    /// What a call made or opened that has a page on the web (an artifact Claude Code
    /// published), on the call's result: its line in the panel links to it. On a prompt of
    /// yours, the artifact it was about: the one you were looking at, or whose comment it hands on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<crate::harness::Link>,
    /// The files a call handed you to look at (Claude Code's `SendUserFile`), on the call: its
    /// line in the panel lists them, and a click opens one on the session's Mac.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sent: Option<crate::harness::SentFiles>,
    /// The file a call read or changed (a read, a write, an edit), as a full path on the
    /// session's Mac (`call_file`; a reader may leave one its record names from the session's
    /// folder for `files_from`): its line in the panel opens it on a click and offers the file's
    /// menu. It opens only there, so other devices read past it, as they do a command's folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The images a prompt of yours came with, as its record has them, until `shown` keeps them
    /// and puts them in its text.
    #[serde(skip)]
    pub images: Vec<Image>,
    /// Said in a session this one was copied from, in what the copy leaves out (`EARLIER`): its
    /// cursor is a place in that session's record, so what's done to a message by its place in
    /// this one's (Fork from here, Rewind) isn't offered on it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub earlier: bool,
    /// Where its line starts (or its message number); with `n`, unique in the session.
    pub cursor: u64,
    pub n: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "TranscriptPage"))]
#[serde(rename_all = "camelCase")]
pub struct PageOf<T> {
    /// Oldest first.
    pub items: Vec<T>,
    /// Where the next page back ends; none at the session's start.
    #[serde(default)]
    pub before: Option<u64>,
    /// Where reading on (for what comes next) starts.
    #[serde(default)]
    pub after: u64,
}

pub type Page = PageOf<Item>;

/// Whether an item is something you or the agent said, which is what a teammate reads of a
/// conversation: not a command you ran, nor a prompt taken back.
pub fn said(i: &Item) -> bool {
    matches!(i.kind, "you" | "agent") && !i.withdrawn && !i.earlier && i.input.is_none() && !i.shell
}
