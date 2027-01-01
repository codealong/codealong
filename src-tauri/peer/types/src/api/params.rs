//! Request parameter shapes for peer and server actions (`api::params`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Place, StartSpec};

/// For a request about a session that carries nothing else: `session-pending`,
/// `session-way`, `session-stream`, `session-cancel`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Session {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
}

/// `notify-me`: where Apple's push service takes what a machine tells the phone that asks.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct NotifyMe {
    /// The app's token there, as hex; empty when the phone takes no notifications (any more).
    pub token: String,
    /// The app's ID, which a push names as its topic.
    pub app: String,
    /// The Apple developer team the app is signed by, which the key a push goes under is of too.
    pub team: String,
    /// The app is signed for development, so its token is for Apple's sandbox servers.
    pub sandbox: bool,
    /// 32 random bytes as hex, which the phone made for this machine alone: what a notification
    /// says is sealed with them (`super::Notice`).
    pub seal: String,
}

/// Without the token or the key, so that neither ends up in a log.
impl std::fmt::Debug for NotifyMe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotifyMe").field("on", &!self.token.is_empty()).field("app", &self.app).field("team", &self.team).field("sandbox", &self.sandbox).finish_non_exhaustive()
    }
}

/// `session-page`: the newest page without `before`, else the one before that cursor.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Page {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub before: Option<u64>,
}

/// `session-newer`: what was said after the cursor `after`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Newer {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub after: u64,
}

/// `session-tool-output`: full output of the clipped item at `(cursor, n)` in the session's
/// record (`Item::output_clipped`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ToolOutput {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub cursor: u64,
    pub n: u32,
}

/// `session-answer`: allows or denies the call `id`, or with `answers` answers the
/// questions it asks (keyed by each question's text). A deny with `message` tells it what to
/// do instead, as Claude Code's own "No, and tell Claude what to do differently" does: Macs
/// before 2026-10-05 deny it and drop the words.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Answer {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<super::Answer>,
    pub answers: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// `session-send`: a prompt, into the turn the session is taking at once with `now`. `fyi`
/// marks an agent's message as a one-way notice so the receiver is told not to reply unless
/// blocked. `side` is the secret the `codealong` command hands on when the copy answering in a
/// side conversation runs it, there to tell its session something its user asked it to: the Mac
/// believes it's that copy's only when the secret is the one it gave a copy of that session.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Send {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub text: String,
    pub now: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub fyi: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub side: String,
    /// When true, arms marking the session done once the turn started by this prompt finishes
    /// without follow-up work (Send and mark done).
    #[serde(rename = "doneAfter", alias = "done_after", default, skip_serializing_if = "std::ops::Not::not")]
    pub done_after: bool,
    /// `session send --yours`: `text` is your user's own words to the session sending it, which
    /// Codealong passes on to a helper of that session's as theirs once it finds them in what they
    /// wrote it (the engine's passon.rs); empty for their latest.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub yours: bool,
}

/// `session-steer` and `session-unqueue`: the queued message, by its id in
/// `Session::queued`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Steer {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub id: String,
}

/// `session-discard-held`: discards a held outbox message (`id`, one of `Pending::held`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct DiscardHeld {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub id: String,
}

/// `session-use-held`: answers the pending question (`pending_id`) with the held outbox
/// message (`held_id`, one of `Pending::held`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
#[serde(rename_all = "camelCase")]
pub struct UseHeld {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub pending_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_instance: Option<i64>,
    pub held_id: String,
}

/// `session-ack-returned`: the returned queued message ids already saved into the reply box.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct AckReturned {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub ids: Vec<String>,
}

/// `session-task-output` and `session-task-stop`: the command, by its id in `Session::tasks`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Task {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub id: String,
}

/// `session-run-command`: the command, led by `!` as the session's box takes one, or with
/// `block` a shell block from its conversation, whose own `!` is the shell's and whose
/// comments are left out. It runs in `folder`, or with none the folder the session works in.
/// With `fresh`, opens a new runner tab in `folder` instead of reusing an idle runner shell.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct RunCommand {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub folder: String,
    pub block: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub fresh: bool,
}

/// `terminal-watch`: the terminal `id` under the session, watched while `on`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct TerminalWatch {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub id: String,
    pub on: bool,
}

/// `terminal-input`: what's typed into the terminal `id` under the session, in order, then
/// `paste`, which `force` sends even where it would run commands as it's pasted.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct TerminalInput {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub id: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<crate::terminal::Input>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paste: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub force: bool,
}

/// `terminal-open`: a new shell under the session, at `size` when the device says one, with
/// `cell` from a Mac's window (`terminal::Cell`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct TerminalOpen {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<crate::terminal::Size>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell: Option<crate::terminal::Cell>,
}

/// `terminal-resize`: the terminal `id` under the session, at `size`, with `cell` from a Mac's
/// window (`terminal::Cell`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct TerminalResize {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub id: String,
    pub size: crate::terminal::Size,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell: Option<crate::terminal::Cell>,
}

/// `terminal-read`: the terminal `id` under the session, as text: what's selected, or `all` it
/// holds.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct TerminalRead {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub id: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub all: bool,
}

/// `terminal-close`: the terminal `id` under the session.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct TerminalClose {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub id: String,
}

/// `session-model`: the model, as its account's list names it (`opus`, `haiku[1m]`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Model {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub model: String,
}

/// `session-effort`: the level, as its account's list names it (`high`, `xhigh`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Effort {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub effort: String,
}

/// `session-mode`: the mode, by its id (`SessionMode::id`: `auto`, `acceptEdits`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Mode {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub mode: String,
}

/// `session-accept-all`: whether Codealong auto-accepts tool-call permission requests on this
/// hosted session (`on`), answering `allow_once` on your behalf while still asking for plans,
/// questions and links.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct AcceptAll {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub on: bool,
}

/// `session-resume`: where it goes on, and the prompt it goes on with, or none to wait for one.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Resume {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub resume: super::ResumeIn,
    pub prompt: String,
    /// When true, arms marking the session done once the turn started by this resume prompt
    /// finishes without follow-up work (Send and mark done).
    #[serde(rename = "doneAfter", alias = "done_after", default, skip_serializing_if = "std::ops::Not::not")]
    pub done_after: bool,
}

/// `session-archive`: archives, or unarchives with `archived` false.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Archive {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub archived: bool,
}

impl Default for Archive {
    fn default() -> Archive {
        Archive { key: String::new(), archived: true }
    }
}

/// `session-done`: whether to end work under way too (a turn, or a command its turn left
/// running in the background), and, for a session the `codealong` command ends once its own
/// turn has (`session done me --archive`), whether its user asked it to close, so it's
/// marked seen and archived then too. A window's or another device's Done archives anyway.
/// `end_helpers` and `keep_helpers`: what you chose for its helpers whose work isn't over
/// (`Session::unfinished`), by their keys on its device, as you were shown them: those to end
/// with it, their work stopped, and those to make your own sessions, which they stay though
/// one finished meanwhile. Of the rest, one whose work isn't over is made yours and one whose
/// work is over ends, as all do from a request that names none (the command, older builds).
/// `clean_up` is Archive's: the worktree made for it goes now rather than in a few days, so it's
/// Archived rather than Done (an older build marks it done).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Done {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub stop: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub archive: bool,
    /// For `codealong session done me --keep-unread`: closes the session once its turn ends and
    /// leaves its last reply unread in Your turn instead of marking it seen and Done.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub keep_unread: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub clean_up: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub end_helpers: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keep_helpers: Vec<String>,
}

/// `session-done-after`: arms or disarms marking a session done once its current turn finishes
/// without follow-up work.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct DoneAfter {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub armed: bool,
}

/// `session-rename`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Rename {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub name: String,
}

/// `session-emblem`: what the session is given, at most one of them, or none to say what it shows.
/// `emoji` is any one emoji; `picture` a PNG made small already, as base64, which the device asked
/// reads again before it keeps it, with what it shows in `name`; `reset` puts back the one
/// Codealong gives it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Emblem {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reset: bool,
}

/// `session-emblem-draw`: `words` to draw a picture of, or none for what the session works on
/// (the words it was last drawn as, where it was).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct EmblemDraw {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
}

/// `session-suggest`: the replies, in place of any it had; none takes them away. `picks`
/// are choices of the questions it asks to pick in place of replies, each by its label or as
/// `<header>: <label>` (suggestions.rs `picked`), and `pending` the id of those questions as
/// they were read (`Pending::id`): picks for others are turned down. `by` and `by_title` name the session that
/// suggests them, as its own device knows it, and `prompt_at` is the session's last prompt as
/// it read it: they're turned down when the session's been sent another since. Macs before
/// 2026-10-09 ignore it, and Macs before 2026-10-10 take picks without replies for none.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Suggest {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub replies: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub picks: Vec<String>,
    /// Why each of `picks`, briefly, in their order: empty for a pick without one, and none
    /// at all for picks without any. Macs before 2026-10-11 ignore them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub why: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_at: Option<i64>,
}

/// `session-tag`: an agent's read of a session, each field as `SessionInsight` has it and
/// left out where the agent didn't say (`asks_you` and `finished` 0 or 1, `risk` 0 to 3,
/// `landing`, `background` and `ending` by their names), in place of any tag it had; with
/// every field left out, the tag is taken away. A Mac from before 2026-11-10 doesn't know
/// `ending` and tags without it, nor one from before 2026-11-11 `waits_until` (when the reply
/// says the work goes on, in ms since the epoch). `by` and `by_title` name the tagging session as its own
/// device knows it, `note` is why in a sentence or two, and `prompt_at` is the session's
/// last prompt as the agent read it: the tag is turned down when the session's been sent
/// another since, and goes once it is.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Tag {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asks_you: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub landing: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub risk: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ending: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waits_until: Option<i64>,
    /// The words `waits_until` was read from (`--waits-until`): the session's Mac reads them
    /// again from when its last reply was written, which only it knows (tags.rs
    /// `waits_until`). A Mac from before 2026-11-18 takes `waits_until` as sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waits_words: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_at: Option<i64>,
}

/// `session-fork`: the copy starts on `prompt`, or waits for one when it's empty. Forked from
/// one of the session's side conversations (`/fork` in its box), `side` is that one's id
/// (`Side::id`), and the copy is told what was said there first, which the session never
/// saw: only by a Mac that says `proto::SIDE_FORK`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Fork {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub prompt: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<String>,
    /// A window opening the copy in Codealong. Only sent to a device with FORK_POINT.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub point: Option<super::ForkPoint>,
}

/// `session-edit`: the copy goes up to just before the prompt whose conversation item has
/// `cursor` (`Item::cursor`), and starts on `prompt` in its place.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Edit {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub cursor: u64,
    pub prompt: String,
}

/// Sessions by key: `mark-seen`, `mark-unread`, `session-aside`, `session-watch`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Keys {
    pub keys: Vec<String>,
}

/// `worktree-remove`: whether only to say what would happen, and whether to throw away what
/// only it has (Delete worktree), as `seen` (its `Lost::stamp`) says you were shown. A Mac
/// before 2026-12-07 reads neither, and removes it only where nothing would be lost.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Remove {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub dry_run: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub discard: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub seen: String,
}

/// `image-keep` and `file-keep`: the file's name, and its bytes in base64.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Keep {
    pub name: String,
    pub data: String,
}

/// `session-sent-file`: the call that handed it over, by its place in the conversation
/// (`Item::cursor` and `Item::n`), which of the files it lists (`file`, from 0), and the byte
/// the part starts at. Or, for a picture an agent's reply shows (`![alt](/full/path.png)`), that
/// reply's place and the `path` the reply writes, which only a Mac that says
/// `proto::SENT_PICTURES` reads: one from before goes by `file`, so `file` is past the end then.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SentFile {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub cursor: u64,
    pub n: u32,
    pub file: u32,
    pub from: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
    /// A local asset of the HTML page at `file`, relative to that page, decoded once by the
    /// viewer. Only a device advertising `proto::HTML_ASSETS` checks the page for it.
    /// With `proto::SESSION_FILES`, what the Markdown file there names too.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub asset: String,
    /// Inside the folder at `path`, the way there from it (`FileAt::entry`). Only a Mac that
    /// says `proto::SESSION_FILES` reads it, and `asked`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub entry: String,
    /// Someone there clicked to show it, knowing macOS may ask on the machine it's on. Without
    /// it a file in a folder macOS protects is refused, as it is for a device from before this.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub asked: bool,
}

/// `session-file-stat`: the files, at most `FILE_STATS_MAX`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct FileStat {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub files: Vec<super::FileAt>,
}

/// `session-folder-list` and `session-folder-tree`: the folder, and whether someone clicked to show
/// one macOS protects.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct FolderList {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub at: super::FileAt,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub asked: bool,
}

/// `image-read`: how a prompt refers to it, `images/<hash>.<ext>`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ImageRead {
    pub path: String,
}

/// A PR, by its repo (`owner/name`) and number: `pr-detail`, `pr-merge-box`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Pr {
    pub repo: String,
    pub number: u64,
}

/// `pr-review`: what the review says, and what it writes (optional for an approval). `draft`
/// is the stamp of the draft review the asking device showed (`pr::Draft::stamp`), none for
/// none shown: a review submits your draft, so the device asked refuses one whose draft isn't
/// the one shown, rather than publish what nobody read.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PrReview {
    pub repo: String,
    pub number: u64,
    pub verdict: crate::pr::Verdict,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub draft: Option<String>,
}

/// `pr-answer`: the PR (`owner/name#12`), the questions it answers, by their words, and your answers
/// as the comment says them.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct PrAnswer {
    pub pr: String,
    pub questions: Vec<String>,
    pub text: String,
}

/// `pr-questions-away`: the PR (`owner/name#12`), and the questions to put away, by their words.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct PrQuestionsAway {
    pub pr: String,
    pub questions: Vec<String>,
}

/// `pr-merge`: the PR's node id, as its merge box gave it, and what to do.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PrMerge {
    pub repo: String,
    pub number: u64,
    pub id: String,
    pub op: crate::pr::Op,
}

/// `session-snooze`: until when (ms since the epoch), or awake with none.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Snooze {
    pub keys: Vec<String>,
    pub until: Option<i64>,
    /// Until each one's account has room again, `until` at the latest: it comes back sooner
    /// once the usage limit that stopped it is over. A device of a build before 2026-11-26
    /// snoozes it until `until`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub room: bool,
    /// Event that wakes the snooze early before `until` (`SnoozeWake`). When `Room`, `room`
    /// is also set so older builds honor it; older callers that set only `room: true` read
    /// as `Some(SnoozeWake::Room)` via `wake_on`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake: Option<crate::model::SnoozeWake>,
}

impl Snooze {
    /// The early wakeup event requested, whether given as `wake` or the legacy `room` flag.
    pub fn wake_on(&self) -> Option<crate::model::SnoozeWake> {
        self.wake.or(self.room.then_some(crate::model::SnoozeWake::Room))
    }
}

/// `session-quiet`: quiet, or heard again.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Quiet {
    pub keys: Vec<String>,
    pub quiet: bool,
}

/// `session-label`: labels put on, by name or id, and taken off, by id or name.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Label {
    pub keys: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub add: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<String>,
}

/// `session-raise`: moved to the top, or back to their places. An agent's (`agent`, or one
/// asked through the command) says who it was and why, and goes after the ones you moved.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Raise {
    pub keys: Vec<String>,
    pub raised: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub agent: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// `session-urgent`: their work is urgent, or no longer, by your word.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Urgent {
    pub keys: Vec<String>,
    pub urgent: bool,
}

/// `session-loud`: Loud, or no longer.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Loud {
    pub keys: Vec<String>,
    pub loud: bool,
}

/// `session-pin`: pinned, or unpinned.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Pin {
    pub keys: Vec<String>,
    pub pinned: bool,
}

/// `session-own`: the helpers to make sessions of your own.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Own {
    pub keys: Vec<String>,
}

/// `search`: sessions whose prompts and replies have every word.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Search {
    pub words: Vec<String>,
    /// Most sessions to return; omitted uses the quick panel's default (200).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// `route`: where `text` goes among `project`'s worktrees (empty for all of them).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Route {
    pub project: String,
    pub text: String,
}

/// `start`: a session in one of the device's worktrees.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Start {
    pub spec: StartSpec,
}

/// `start-pick`: what `codealong start` was given, for the device to pick by.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct StartPick {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub helper: bool,
    /// A folder on the device, `~/` for its home: the worktree it's in. Empty for `repo`'s
    /// main checkout there.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub folder: String,
    /// The repo (`owner/name`) whose main checkout an empty `folder` names.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub repo: String,
    /// In none of its worktrees: a folder of its own among the device's chats.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub chat: bool,
    /// An account, a routing group, or `auto`.
    pub account: String,
    /// None for the account's own first place (its `start` setting's).
    pub place: Option<Place>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// `side-ask`: the question for its side conversation, and the one it goes on in where a
/// window showed one as it was asked (`SideKept::id`). A device of a build before `from` asks
/// the open one, or starts a new one, so it's asked with `from` only when it says it knows
/// `proto::SIDE_FROM`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Side {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Marks the session seen as of when the question came, once its copy has it: an answer
    /// is later whenever the mark is taken, so it brings the session back (⌘⏎ in the side
    /// conversation's box). A device of a build before 2026-11-10 leaves it unseen.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub seen: bool,
    /// Sends the question immediately while the copy is answering, steering into or
    /// interrupting the active turn instead of queueing behind it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub now: bool,
}

/// `account-sign-in`: the account, by the name the device asked has it by.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct AccountSignIn {
    pub account: String,
}

/// `account-sign-in-code`, `account-sign-in-state`, `account-sign-in-cancel`: the sign-in, by
/// its id (`SignInRun::id`), and for `account-sign-in-code` the code its page gave you.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SignInStep {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub code: String,
}

/// `side-forget`: the kept side conversation, by its id (`SideKept::id`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SideForget {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub id: String,
}

/// `side-stop`: stops the session's running side conversation turn (the open one, or `from`
/// when viewing a closed one still answering), returning any drained queued question texts.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SideStop {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

/// `side-unqueue`, `side-steer`: acts on one queued turn (`SideTurn::id`) of a session's
/// side conversation.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SideTurnAct {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub id: String,
}

/// `bot-conversation`, `bot-send`, `bot-answer`, `bot-pause`, `bot-fresh`, `bot-dismiss`: kept
/// with the bots' other shapes.
pub use crate::bots::{BotAnswer, BotAskArchive, BotAskMerge, BotDismiss, BotFresh, BotPage, BotPause, BotSend};

/// `todo-list`: open by default, completed on request. Archived ones stay on the Mac.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct TodoList {
    pub done: bool,
}

/// `todo-change`: the phone picks a new id once per draft so retrying can't add a second
/// copy. An edit names only the fields that changed, and the version the phone saw.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "op", rename_all = "kebab-case", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum TodoChange {
    Create { id: String, title: String, description: String, project: String },
    Update { id: String, version: u64, title: Option<String>, description: Option<String>, project: Option<String>, status: Option<super::TodoStatus> },
}

/// `call-start`: who's called, and the caller's WebRTC offer.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct CallStart {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub offer: String,
}

/// `call-now`: the call, and the change of it the asker has (`calls::CallStands::change`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct CallNow {
    pub call: String,
    pub seen: u64,
}

/// `call-queue`: the call, and one of: an act of its to stop or to do now, by its id, or the row to
/// go to, by its key.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "CallQueueAsk"))]
#[serde(default)]
pub struct CallQueue {
    pub call: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancel: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub now: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show: Option<String>,
}

/// `call-end`: the call.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct CallEnd {
    pub call: String,
}
