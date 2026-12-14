//! What Codealong does with a harness's sessions, harness by harness, behind one interface.
//!
//! Each harness (Claude Code, Codex, OpenCode, Antigravity, Cursor) has a module of its own that knows
//! its files, formats and commands, and an `Adapter` that answers the questions the rest of the
//! app asks: of a session, where its record is, what it said and did, what it's waiting on you
//! for and how to answer, where it opens, how a prompt reaches it, how it's forked, stopped and
//! renamed; of a start, what its command line takes and what a terminal types; of a search,
//! what its records say in prose; and of an account, whether it's installed and signed in, how
//! it signs in, what its folders hold, where its skills go and which it reads, how Codealong runs it itself,
//! whether it has plan limits, and whether its provider may train on what it sends. The rest of
//! the app asks `adapter(session.harness)` or `of(account)` and never branches on which harness
//! it is. A new harness is a module with an
//! `Adapter`, a line in `ADAPTERS`, and a variant of `Harness`; each method a harness can't do
//! has a default that says so. .claude/rules/adding-a-harness.md lists the methods by what asks.
//!
//! Reading sessions for the board is a `Reader`, one a harness, which the engine keeps and
//! never looks inside: it holds what the harness's files said at the last read, says which
//! folders to watch, takes in the files that change, and builds sessions in `<harness>/session.rs`
//! using `board::StatusFacts`, `board::resolve_status`, and `board::finalize_session`.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use anyhow::{anyhow, bail, Result};

use crate::config::{AccountCfg, Config};
use crate::model::{BackgroundTask, Harness, Session, Target, Usage};

/// How much of the end of a background command's output is read for its list (`Adapter::task_output`).
pub const TASK_OUTPUT_BYTES: u64 = 16 * 1024;
use crate::state::SeenState;
use crate::transcript::Page;

/// What a session waits on you for, and your answer: they go between devices too, so they're in
/// codealong-peer.
pub use codealong_peer::api::{Answer, Link, Pending, Question, Requeued, SentFiles, Unqueued};
use codealong_peer::api::{ModelOption, Started};

/// What an adapter gets to work with besides the session: the account it's on.
pub struct Ctx<'a> {
    pub account: &'a AccountCfg,
}

/// A picture an account drew (`Adapter::draw`).
pub struct Drawn {
    /// The picture, as the harness wrote it (a PNG).
    pub image: Vec<u8>,
    /// What its agent answered after drawing it.
    pub said: String,
}

/// Typed error returned by `Adapter::aside_reply` when the session's record file is temporarily
/// missing or unreadable (as opposed to parsing cleanly and proving the question changed/cleared),
/// so aside delivery retries instead of classifying a transient record hiccup as `Stale`.
#[derive(Debug)]
pub struct AsideRecordUnavailable;

impl std::fmt::Display for AsideRecordUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Couldn't read that session's record right now; try again.")
    }
}

impl std::error::Error for AsideRecordUnavailable {}

pub trait Adapter: Sync {
    fn harness(&self) -> Harness;

    /// What finds its accounts on this Mac: its folder, the variable that moves it, and the
    /// command wrappers and aliases are made of (detect.rs).
    fn spec(&self) -> &'static crate::detect::Spec;

    /// The `codealong_peer::proto::KNOWS` capability a peer must advertise to read sessions and
    /// accounts of this harness (`peerfeed.rs`). None for harnesses every build reads.
    fn peer_capability(&self) -> Option<&'static str> {
        None
    }

    /// Whether a lowercased `Co-Authored-By:` or `Generated with …` credit line names this
    /// harness (`github::authored_by`). `email_domains` is true for `Co-Authored-By:` trailers.
    fn matches_author_line(&self, _lower: &str, _email_domains: bool) -> bool {
        false
    }

    /// Additional account folders besides `spec().default_dir` and `spec().siblings`, each with
    /// an optional suggested account name, for harnesses that keep several accounts under one
    /// root (Aside's `~/.aside/accounts.json` → `~/.aside/u/<id>`).
    fn extra_dirs(&self, _home: &Path) -> Vec<(PathBuf, Option<String>)> {
        Vec::new()
    }

    /// The files or databases the harness keeps the session in, most specific first.
    fn records(&self, account: &AccountCfg, session: &Session) -> Vec<PathBuf>;

    /// The session's conversation, a page back from `before` (from the newest when none).
    fn conversation(&self, _ctx: &Ctx, _session: &Session, _before: Option<u64>, _limit: usize) -> Result<Page> {
        bail!("Codealong can't read {} conversations yet.", self.harness().word())
    }

    /// What it can say of its copies of a conversation that hold only part of it, so their panel
    /// reads on back into the record they were copied from (transcript.rs `EARLIER`). None for a
    /// harness whose copies hold their whole conversation, or that makes none.
    fn copies(&self) -> Option<&dyn Copies> {
        None
    }

    /// Its background jobs, where it runs them in a service of its own that keeps their records
    /// (`BackgroundJobs`).
    fn background_jobs(&self) -> Option<&dyn BackgroundJobs> {
        None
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
    /// call there handed you or an agent reply linked in Markdown (`transcript::sent_at`).
    fn conversation_at(&self, _ctx: &Ctx, _session: &Session, _cursor: u64) -> Result<Vec<crate::transcript::Item>> {
        Ok(Vec::new())
    }

    /// What the session is writing that its record doesn't have yet, where the harness hands
    /// Codealong a reply as it's written: the panel shows it at the end of the conversation until
    /// the record catches up. Asked as a panel opens and as the record grows, so it only looks.
    fn writing(&self, _session: &Session) -> Option<String> {
        None
    }

    /// The ways a prompt can reach the session, best first (`send.rs` tries them in order):
    /// typed into its terminal, a new terminal that resumes it, or a way of the harness's own,
    /// a type of its module's that sends by it (`send::Own`). None: Codealong can't send it
    /// anything, and says to open it.
    fn routes(&self, _account: &AccountCfg, _session: &Session) -> Vec<crate::send::Route> {
        Vec::new()
    }

    /// Its app, as a sentence names it, for a session that lives there.
    fn app(&self) -> &'static str {
        self.harness().word()
    }

    /// The verb phrase used in headlines when a session waits on an approval (`board/headlines.rs`).
    fn approval_phrase(&self) -> &'static str {
        "asks for approval"
    }

    /// Short app label shown in the UI (`HARNESS_APP`), defaulting to the harness word.
    fn app_label(&self) -> &'static str {
        self.harness().word()
    }

    /// The ways to open a session where it lives, the usual one first (`board::targets`).
    fn targets(&self, session: &Session, opens: &Opens) -> Vec<Target>;

    /// Opens a session one of its own ways: an action its `targets` name besides the ones the
    /// engine does for every harness (`focus`, `resume`, `attach`).
    fn open(&self, _session: &Session, action: &str) -> Result<()> {
        bail!("Unknown action {action:?}")
    }

    /// The app one of those ways lands in, by bundle ID, so it can be asked to come forward
    /// after an open from a window that leaves Codealong inactive (`bar::target_app`).
    fn app_bundle(&self, _action: &str) -> Option<&'static str> {
        None
    }

    /// How a prompt typed into the session's terminal names its attachments: as paths it can
    /// read, or the way the harness itself mentions files.
    fn typed_attachments(&self) -> crate::attachments::Style {
        crate::attachments::Style::Path
    }

    /// Whether a prompt led by `!` typed into the session's terminal runs the rest in its own
    /// shell, as its box takes one (Claude Code's bash mode, Codex's shell command), rather than
    /// going to the agent as words: a command of yours for its shell is typed there then
    /// (`send::shell_routes`).
    fn typed_shell_commands(&self) -> bool {
        false
    }

    /// Whether the session's input box may still hold text of its own, which what's typed
    /// would be added to: the box is cleared first then.
    fn clears_before_typing(&self, _account: &AccountCfg, _session: &Session) -> bool {
        false
    }

    /// Whether the harness has a way in of its own for another session's message (one of its
    /// `routes` that `takes_agents`), which tells the session whose it is. An agent's message
    /// then goes only that way: typed into the terminal it would read as the user's own words.
    fn takes_messages(&self) -> bool {
        false
    }

    /// Whether a running turn takes in a held message between steps (rather than waiting for the
    /// turn to end).
    fn takes_between_steps(&self) -> bool {
        false
    }

    /// Whether what you send can reach the agent in the turn it's taking at once, rather than
    /// once the step it's on ends: its box's Send now. Asked of every session whose turn is
    /// running each time the board is put together, so it only looks, cheaply. `send` carries it
    /// out by the way the prompt goes: `sends_now_with` where it's typed, the Codex app's steer,
    /// OpenCode's `steer` delivery.
    fn steers(&self, _ctx: &Ctx, _session: &Session) -> bool {
        false
    }

    /// The keys typed after a prompt in place of Return to send it now (`steers`): characters
    /// as typing writes them. None where Return already sends it into the running turn.
    fn sends_now_with(&self) -> Option<&'static str> {
        None
    }

    /// The id a message just typed into the session, or handed it, since `since` (ms) went under
    /// in what its harness holds until the turn ends (`Session::queued`), for the window to show
    /// it there (`Sent::queued`). None where the harness lists nothing, or didn't hold it. It may
    /// wait a moment for the harness to write it.
    fn queued_as(&self, _account: &AccountCfg, _session: &Session, _text: &str, _since: i64) -> Option<String> {
        None
    }

    /// Sends a message it holds until the session's turn ends (`id`, one of `Session::queued`)
    /// into the turn it's taking now, and takes it out of what's held: Send now for a message
    /// already sent. Says what happened. Only a harness that lists what it holds has any.
    fn steer_queued(&self, _ctx: &Ctx, session: &Session, _id: &str) -> Result<String> {
        bail!("{} can't send what it holds for {} any sooner.", self.harness().word(), crate::send::quoted(&session.title))
    }

    /// Takes a message it holds until the session's turn ends (`id`, one of `Session::queued`)
    /// out of what's held, so it never goes: Remove beside a message already sent. Says what
    /// happened, with the others it held that went back in where taking one out took them all.
    /// Only a harness that lists what it holds has any.
    fn remove_queued(&self, _ctx: &Ctx, session: &Session, _id: &str) -> Result<Unqueued> {
        bail!("{} can't take back what it holds for {}.", self.harness().word(), crate::send::quoted(&session.title))
    }

    /// Whether `steer_queued` stops the step the turn is on, a running command cut short, as a
    /// stop does, rather than handing the message in beside it: then it goes in stops.log.
    fn steer_queued_stops(&self) -> bool {
        false
    }

    /// What a new terminal types to go on with a session that isn't running (`start::resume`),
    /// on the prompt, model and effort `ask` has where there are any, and the environment that
    /// carries the prompt: typed through the shell, as a new session's is, so no quoting of
    /// yours can break the command. `ask.session_id` is the session's own.
    fn resume(&self, _account: &AccountCfg, _session: &Session, _ask: &StartAsk) -> Result<(String, Vec<(String, String)>)> {
        bail!("{} can't go on with a session from a prompt.", self.harness().word())
    }

    /// What a new terminal types to open a session that isn't running, as a click on it does:
    /// the command that resumes it (`Session::resume_command`), which its header shows and its
    /// menu copies for you to run yourself, unless the harness opens it otherwise when Codealong
    /// does.
    fn resume_typed(&self, _account: &AccountCfg, session: &Session) -> Option<String> {
        session.resume_command.clone()
    }

    /// Extra environment variables for `resume_typed` when Codealong opens a stopped session in a
    /// terminal (`engine/open.rs`), e.g. suppressing Claude Code's account-mismatch dialog on a
    /// session Codealong moved from another account.
    fn resume_env(&self, _account: &AccountCfg, _session: &Session) -> Vec<(String, String)> {
        Vec::new()
    }

    /// Of the places its accounts start sessions in, the ones a session of its that isn't
    /// running can go on in (`start::resume`): a terminal, where `resume` says what to type
    /// (Background then a terminal behind your windows, or the background service where there's
    /// one: `resume_in_background`), its app (`app_way`), and Codealong, whose adapter loads a
    /// session by its ID (acp.rs).
    fn resumes_in(&self, _place: crate::start::Place) -> bool {
        false
    }

    /// Goes on with a session that isn't running under the harness's background service, in
    /// `cwd`, as `ask` says (`resumes_in(Background)` where `runs_in_background`). Returns the
    /// key it goes on under, when the service has said: a copy's, where it copied the session.
    fn resume_in_background(&self, _ctx: &Ctx, _session: &Session, _cwd: &Path, _ask: &StartAsk) -> Result<Option<String>> {
        bail!("{} can't go on with a session in the background.", self.harness().word())
    }

    /// The way its app goes on with a session that isn't running (`resumes_in` its app): the app
    /// opens it, and takes the prompt the way it takes one, when there is one.
    fn app_way(&self) -> Option<crate::send::Route> {
        None
    }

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

    /// The command that, typed into a running session's terminal, ends it the harness's own way,
    /// cleaning up the worktree it made for it (`Session::own_worktree`), where a hangup would
    /// leave that behind. Mark as done types it for a session with such a worktree
    /// (`idle::ending`). None where there's no such command.
    fn exit_command(&self) -> Option<&'static str> {
        None
    }

    /// Answers the question its exit command, typed into `s`, asks about the worktree `s` holds
    /// by keeping it, as Mark as done does (`idle::exit`): keeping loses nothing, and Codealong
    /// then removes the worktree itself where its own check finds nothing in it would be lost
    /// (cleanup.rs `after_end`), since what the harness asks about doesn't say. Err where it
    /// isn't asking that, or can't be answered from here.
    fn exit_keep(&self, _ctx: &Ctx, _s: &Session) -> Result<()> {
        bail!("{} doesn't ask about a worktree as it exits.", self.harness().word())
    }

    /// Whether a process found with no parent left (launchd's) is one the harness keeps in the
    /// background for its sessions, of no use once what started it has gone: `codealong hygiene`
    /// ends it, unless a live session runs under it.
    fn leftover(&self, _command: &str) -> bool {
        false
    }

    /// The next time after `now` the session wakes itself, by something it scheduled inside its
    /// own process, which started at `since` (a loop's next tick, a check at a time), that ending
    /// the process would lose: `codealong hygiene` keeps the process until then. None where
    /// nothing such is to come, or the harness has no such thing.
    fn wakes_at(&self, _ctx: &Ctx, _session: &Session, _since: i64, _now: i64) -> Option<i64> {
        None
    }

    /// The schedules the harness keeps itself for the account, outside Codealong's, for the
    /// Schedules view to list (schedules/harnesses.rs): what its sessions (`sessions`, the
    /// account's on the board) scheduled inside their processes, or what its app runs on a
    /// schedule. Read when a window asks, so it may read records.
    fn own_schedules(&self, _account: &AccountCfg, _sessions: &[&Session], _now: i64) -> Vec<crate::schedules::harnesses::Kept> {
        Vec::new()
    }

    /// Opens a link one of its `own_schedules` gave (`Kept::link`) where it lives: its app.
    fn open_link(&self, _url: &str) -> Result<()> {
        bail!("{} has no links to open.", self.harness().word())
    }

    /// Puts Codealong's hook in an account, which hands it the account's permission prompts as
    /// they come up, where its harness runs such hooks and Codealong doesn't go in as a plugin
    /// (Codex's `PermissionRequest`, codex/hook.rs), or brings it up to date; `codealong` gives
    /// the command it runs, made ready as it's asked. Whether it changed anything; false where
    /// there's no such hook.
    fn install_prompt_hook(&self, _account: &AccountCfg, _codealong: &mut dyn FnMut() -> Result<PathBuf>) -> Result<bool> {
        Ok(false)
    }

    /// Puts Codealong's own MCP server among those an account's agents have everywhere, where
    /// Codealong doesn't go in as a plugin (install.rs `devtools_mcp`), or takes it out (`on`
    /// false); one of that name someone else wrote stays (mcp.rs `Own`). Whether it changed
    /// anything; false where Codealong doesn't know where the harness keeps them.
    fn install_mcp_server(&self, _account: &AccountCfg, _server: &crate::mcp::Own, _on: bool) -> Result<bool> {
        Ok(false)
    }

    /// The last of what a command the session left running in the background printed
    /// (`Session::tasks`), as a terminal would show it: by default from the file its harness
    /// writes it to (`BackgroundTask::output`).
    fn task_output(&self, _ctx: &Ctx, _session: &Session, task: &BackgroundTask) -> Result<String> {
        let path = task.output.as_deref().ok_or_else(|| anyhow!("{} keeps no output for that command.", self.harness().word()))?;
        let len = std::fs::metadata(path).map_err(|_| anyhow!("Its output is gone: {} kept it in {}.", self.harness().word(), crate::util::tilde(Path::new(path))))?.len();
        // To the very end: a prompt, or a progress bar redrawn with carriage returns, has no
        // newline yet. A start partway through a line leaves that line out.
        let from = len.saturating_sub(TASK_OUTPUT_BYTES);
        let read = crate::util::read_range(Path::new(path), from, len).ok_or_else(|| anyhow!("Its output couldn't be read."))?;
        let whole = if from == 0 { read.as_str() } else { read.split_once('\n').map_or("", |(_, rest)| rest) };
        Ok(crate::util::terminal_text(whole))
    }

    /// Stops a command the session left running in the background (`Session::tasks`): the process
    /// running it (`shell_script`) that's a child of the session's own process, or one whose
    /// environment names the session and no other (`session_var`; macOS doesn't give another process the
    /// environment of its own programs, `/bin/zsh` among them, so that finds only a command a
    /// shell handed on to a program of its own, `node`, say), and what that started, for its
    /// harness to tell the agent it ended. Only one may run it: two running the same command
    /// can't be told apart, and neither is guessed at. Returns what happened, in a sentence.
    fn stop_task(&self, _ctx: &Ctx, session: &Session, task: &BackgroundTask) -> Result<String> {
        if task.ended_at.is_some() {
            bail!("That command has already ended.");
        }
        let command = task.command.trim();
        if command.is_empty() {
            bail!("{} didn't record that command, so Codealong can't tell which process runs it.", self.harness().word());
        }
        let table = crate::hygiene::processes()?;
        let named = |pid: u32| crate::procs::environment(pid).is_some_and(|env| names_only(&env, self.harness(), &session.id));
        let shell = task_shell(&table, session.pid, command, |c| self.shell_script(c), named)?;
        Ok(crate::hygiene::stopped(&crate::hygiene::end_tree(&table, shell)))
    }

    /// The command a shell the harness runs a command in is running, by the shell's command line
    /// as `ps` gives it; None for any other process. What `stop_task` finds a command by.
    fn shell_script(&self, _cmdline: &str) -> Option<String> {
        None
    }

    /// What the session waits on you to allow, if anything. Only asked of sessions that need you.
    fn pending(&self, _ctx: &Ctx, _session: &Session) -> Option<Pending> {
        None
    }

    /// Answers the pending request `id`, checking first that it's still the one waiting.
    /// Returns what happened, in a sentence.
    fn answer(&self, _ctx: &Ctx, _session: &Session, _id: &str, _answer: Answer) -> Result<String> {
        bail!("Answer it in {}: Codealong can't answer it from here.", self.harness().word())
    }

    /// Whether denying the pending request `id` ends the turn, as a stop does, so it goes in
    /// stops.log: a call's prompt answered No does; something the turn goes on past (a message
    /// held for you) doesn't.
    fn deny_stops(&self, _id: &str) -> bool {
        true
    }

    /// Denies the pending request `id` and tells it `words` in the same answer, as what to do
    /// instead, so it goes on with them in the turn it's taking. None where the harness can't
    /// take words with a deny: actions.rs then denies it and sends them once it no longer waits.
    fn deny_saying(&self, _ctx: &Ctx, _session: &Session, _id: &str, _words: &str) -> Result<Option<String>> {
        Ok(None)
    }

    /// Allows what an automatic review's session `session` waits on, where it's something
    /// Codealong allows a reviewer itself (autoreview.rs `Job::Allow`): a web search, which a
    /// review looks things up with, and which Cursor's command line asks about every time.
    /// Says what it allowed; None when it waits on something else, which stays yours to answer.
    fn allow_for_review(&self, _ctx: &Ctx, _session: &Session) -> Result<Option<String>> {
        Ok(None)
    }

    /// Answers the questions of the pending request `id` (`Pending::questions`): `answers` has
    /// each answered question's text for a key, and a choice's label, several for a question
    /// that takes more, or words of your own. Returns what happened, in a sentence.
    fn answer_questions(&self, _ctx: &Ctx, _session: &Session, _id: &str, _answers: &serde_json::Value) -> Result<String> {
        bail!("Answer it in {}: Codealong can't answer it from here.", self.harness().word())
    }

    /// Whether its agent asks questions without waiting on them, which your next message
    /// answers (Codex's `request_user_input_async`, codex/aside.rs): its reader says the session
    /// asks you while they're open, and that stands over what Codealong knows of a session it
    /// runs, whose turn may run on or have ended meanwhile (acp.rs `overlay`).
    fn asks_aside(&self) -> bool {
        false
    }

    /// The questions its agent asked without waiting on them that no message has answered, as
    /// the panel shows them (`asks_aside`). A session Codealong runs is answered from here, with
    /// the message `aside_reply` writes; one elsewhere says where (`Pending::cannot`).
    fn asked_aside(&self, _ctx: &Ctx, _session: &Session) -> Option<Pending> {
        None
    }

    /// Checked single-read version of `asked_aside`, distinguishing an open question (`Ok(Some)`),
    /// no open question (`Ok(None)`), and a temporarily missing/unreadable session record
    /// (`Err(AsideRecordUnavailable)`) without re-reading the record.
    fn asked_aside_checked(&self, ctx: &Ctx, session: &Session) -> Result<Option<Pending>> {
        Ok(self.asked_aside(ctx, session))
    }

    /// Whether `id` has the prefix/format of an async aside question owned by this harness.
    fn recognizes_aside_id(&self, _id: &str) -> bool {
        false
    }

    /// The message that answers the questions asked aside `id` with `answers`, by question, or
    /// declines them (none); None when `id` names nothing asked aside.
    fn aside_reply(&self, _ctx: &Ctx, _session: &Session, _id: &str, _answers: Option<&serde_json::Value>) -> Option<Result<String>> {
        None
    }

    /// Resolved path to the session's record file backing `aside_reply`, resolved once BEFORE
    /// acquiring an RPC writer lock so pre-write guards can check file metadata/deltas in O(1)
    /// without walking session directories or reparsing full rollouts under the writer lock.
    fn aside_record_path(&self, _ctx: &Ctx, _session: &Session) -> Option<PathBuf> {
        None
    }

    /// The whole input of each tool call the session made that has no result yet: the command
    /// it's running now, or the call waiting on you. The `codealong` command finds the session
    /// that runs it from these when no process above it is a session (cli/whoami.rs). The harness
    /// must have written the call before running it, which Claude Code doesn't always do
    /// (`.claude/rules/claude-code.md`).
    fn open_calls(&self, _ctx: &Ctx, _session: &Session) -> Vec<String> {
        Vec::new()
    }

    /// The whole input of each tool call of the session's turn, answered or not:
    /// `codealong browser mcp` finds the session that made a browser call among these when no
    /// process above it is the session's (cli/browser.rs), and the call may be answered by the
    /// time it asks. The open ones where a harness says no more.
    fn turn_calls(&self, ctx: &Ctx, session: &Session) -> Vec<String> {
        self.open_calls(ctx, session)
    }

    /// Whether the commands a session runs are children of its process (`Session.pid`), so
    /// that a command without that process above it isn't the session's. Not so where tools
    /// run in a service that serves every session.
    fn runs_its_commands(&self) -> bool {
        false
    }

    /// The environment variable its sessions give the commands they run, set to the session's
    /// ID, which whatever those start inherits: a process that has left the session's tree
    /// still says which session started it (`started_under`).
    fn session_var(&self) -> Option<&'static str> {
        None
    }

    /// Whether the session, which isn't running, would hold another agent's message for its
    /// user if it ran, by the mode its files say it last ran in: a message from a sender that
    /// doesn't skip permission prompts, to one that does. It's resumed on such a message only
    /// when it wouldn't (send/wake.rs `wakes`), so true wherever Codealong can't tell. A harness
    /// without a way in for other sessions' messages (`takes_messages`) gets them typed, and
    /// holds none.
    fn would_hold_messages(&self, _ctx: &Ctx, _session: &Session) -> bool {
        self.takes_messages()
    }

    /// Whether the live session skips permission prompts, as its own files say. A message it
    /// sends another session through Codealong may then claim that, as Claude Code's own
    /// messages between sessions claim their sender's permission class (send.rs). False when
    /// Codealong can't tell.
    fn skips_permission_prompts(&self, _ctx: &Ctx, _session: &Session) -> bool {
        false
    }

    /// Whether a new session started on `account` in `cwd` at `place` would start skipping
    /// permission prompts by default (via its configured wrapper command flags or account/repo
    /// settings), used to require user confirmation when an agent asks to move from a non-bypass
    /// session (agentmove.rs).
    fn starts_skipping_permissions(&self, _account: &AccountCfg, _cwd: &Path, _place: crate::start::Place) -> bool {
        false
    }

    /// Whether the adapter's configured launcher command (`account.command`) unconditionally
    /// bypasses permissions regardless of destination-worktree settings or config files — never
    /// reads relative paths or account defaults that a destination worktree could override.
    fn unconditionally_skips_permissions(&self, _account: &AccountCfg, _place: crate::start::Place) -> bool {
        false
    }

    /// Effective permission-bypass classification of a published session for handover fencing:
    /// `Some(true)` = confirmed skipping permissions / full access,
    /// `Some(false)` = confirmed not skipping permissions,
    /// `None` = unknown (unconfirmed predicted mode, unrecognized custom mode, or missing record).
    /// Harnesses whose display `SessionMode` can mask underlying permissions (such as Codex `Plan`
    /// over `danger-full-access` or `workspace-write` + `never` shown as `Other`) override this.
    fn effective_skips_permissions(&self, ctx: &Ctx, session: &Session) -> Option<bool> {
        if self.skips_permission_prompts(ctx, session) {
            return Some(true);
        }
        self.effective_skips_permissions_without_account(session)
    }

    /// Fallback effective permission classification when the session's account has been removed
    /// from `config.toml`: inspects ONLY fields on `session` itself and never touches disk or
    /// relative paths. Harnesses whose display `SessionMode` can mask underlying bypass behavior
    /// (Codex `Plan`, hosted Antigravity `default`) return `None` when account files are absent.
    fn effective_skips_permissions_without_account(&self, session: &Session) -> Option<bool> {
        let mode = session.mode.as_ref().filter(|m| !m.expected)?;
        match mode.kind {
            crate::model::ModeKind::Skips => Some(true),
            crate::model::ModeKind::Plan
            | crate::model::ModeKind::ReadOnly
            | crate::model::ModeKind::Asks
            | crate::model::ModeKind::Edits
            | crate::model::ModeKind::Auto => Some(false),
            crate::model::ModeKind::Other => None,
        }
    }

    /// A copy of the session's conversation as far as it's written, to go on with in a new
    /// terminal while the session itself carries on: what to type there. A harness that copies
    /// through a service has made the copy by the time this returns.
    fn fork(&self, _ctx: &Ctx, _session: &Session) -> Result<Typed> {
        bail!("{} can't fork a session.", self.harness().word())
    }

    /// A copy of the session's conversation as far as it's written that goes on with no window
    /// coming forward: a background job, or a session a service or Codealong runs. It starts in
    /// `cwd` on `prompt`, when that isn't empty (attachments not yet expanded), and otherwise
    /// waits for one. Returns the copy's key, when the harness has said it.
    fn fork_background(&self, _ctx: &Ctx, _session: &Session, _cwd: &Path, _prompt: &str) -> Result<Option<String>> {
        bail!("{} can't fork a session in the background.", self.harness().word())
    }

    /// Whether `fork_from` (Edit from here) is supported for this harness.
    fn supports_edit_from(&self) -> bool {
        false
    }

    /// What Edit from here does: a copy of the session's conversation up to just before your
    /// prompt at `cursor` (its item's `cursor` in `conversation`), going on with no window coming
    /// forward in `cwd` on `prompt`, your edit of that prompt. The session itself is left as it
    /// is, and so are the files: only the conversation goes back. Returns the copy's key, when the
    /// harness has said it. A prompt with nothing of the agent's before it can't be gone back to
    /// this way: the copy would have nothing in it. `src/harness.ts` `EDITS` lists the harnesses
    /// that have one. Rewind to this question goes back the same way from your answers to a
    /// call's questions (its result's `cursor`), `prompt` being your new answers: the copy has the
    /// call that asked, without its result.
    fn fork_from(&self, _ctx: &Ctx, _session: &Session, _cwd: &Path, _cursor: u64, _prompt: &str) -> Result<Option<String>> {
        bail!("{} can't fork a session from an earlier message.", self.harness().word())
    }

    /// Where its sessions' requests go, as `host:port`: a session whose turn a lost connection
    /// ended (`Session::connection_lost`) is told to carry on once this can be reached
    /// (reconnect.rs). None where its sessions are never marked so.
    fn api_address(&self) -> Option<&'static str> {
        None
    }

    /// Its sessions can move to another of its accounts (`move_to`), which a session stopped at
    /// its account's usage limit is offered (`start::limit_moves`).
    fn moves_accounts(&self) -> bool {
        false
    }

    /// A copy of the session's conversation as far as it's written that goes on under `to`,
    /// another account of the same harness, in a new terminal: what to type there. It starts on
    /// `prompt` when that isn't empty (on `model` and `effort` when asked), and otherwise waits
    /// for one. The session itself is left as it is; moving it (start.rs) closes it after unless
    /// `keep` is set. A harness whose accounts can't read each other's conversations, or would
    /// refuse what another account's model wrote, can't.
    fn move_to(&self, _ctx: &Ctx, _session: &Session, _to: &AccountCfg, _prompt: &str, _model: Option<&str>, _effort: Option<&str>) -> Result<Typed> {
        bail!("{} can't move a session to another account.", self.harness().word())
    }

    /// The same, for a session that runs with no window: the copy goes on under `to` the same
    /// way, in `cwd`. Returns the copy's key, when the harness has said it.
    fn move_to_background(&self, _ctx: &Ctx, _session: &Session, _to: &AccountCfg, _cwd: &Path, _prompt: &str, _model: Option<&str>, _effort: Option<&str>) -> Result<Option<String>> {
        bail!("{} can't move a session to another account in the background.", self.harness().word())
    }

    /// The same, for a session hosted in Codealong (ACP): copies the full native transcript under
    /// `to` and adopts it into `to`'s ACP adapter on `model`, `effort`, and `prompt`. Returns the
    /// copy's key.
    fn move_to_codealong(&self, _ctx: &Ctx, _session: &Session, _to: &AccountCfg, _cwd: &Path, _prompt: &str, _model: Option<&str>, _effort: Option<&str>, _author: Option<crate::acp::QueueAuthor>) -> Result<String> {
        bail!("{} can't move a session to another account in Codealong.", self.harness().word())
    }

    /// Whether `move_folder` is supported for this harness.
    fn supports_move_folder(&self) -> bool {
        false
    }

    /// What a new terminal in another folder types to go on with the session there as itself,
    /// keeping its ID and its conversation, on `prompt`, which tells it where it is now. `keep`
    /// is a folder it may still read without asking: the chat it came from. Moving it
    /// (start.rs) closes the session's own process first: one conversation runs in one place.
    fn move_folder(&self, _ctx: &Ctx, _session: &Session, _keep: Option<&Path>, _prompt: &str) -> Result<Typed> {
        bail!("Codealong can't move a {} session to another folder.", self.harness().word())
    }

    /// The same, for a session that runs with no window: it goes on in `cwd`, still with none.
    /// Returns the key it goes on under, when the harness has said it: its own, or a copy's
    /// where the harness copies rather than moves.
    fn move_folder_background(&self, _ctx: &Ctx, _session: &Session, _cwd: &Path, _keep: Option<&Path>, _prompt: &str) -> Result<Option<String>> {
        bail!("Codealong can't move a {} session to another folder in the background.", self.harness().word())
    }

    /// A throwaway copy of the session's conversation as far as it's written, to ask things of
    /// on the side while the session carries on, unaware: the process that runs the copy in
    /// `cwd` and how to talk to it (side.rs). The copy may do what the session itself may
    /// without asking, and no more: it has nobody to ask, so what would ask is refused. The
    /// harness keeps no record of it.
    fn side(&self, _ctx: &Ctx, _session: &Session, _cwd: &Path) -> Result<crate::side::Recipe> {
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
    fn fresh_side(&self, _ctx: &Ctx, _cwd: &Path, _rules: &str, _reads: &Path, _on: crate::side::RunsOn) -> Result<crate::side::Recipe> {
        bail!("{} can't answer questions about a PR here.", self.harness().word())
    }

    /// Which platforms this harness can draw session emblems on (`draw`). `dyn Adapter::draws` and
    /// `src/harness.ts` `draws` both derive from this so the engine and UI cannot diverge.
    fn draws_on(&self) -> DrawsOn {
        DrawsOn::None
    }

    /// Draws one picture as `prompt` asks, with the account's own image generation, in a
    /// throwaway run in `cwd` that may only look and keeps no record: what it drew, and what it
    /// answered once it had. It spends the account's usage (emblems.rs).
    fn draw(&self, _ctx: &Ctx, _cwd: &Path, _prompt: &str) -> Result<Drawn> {
        bail!("{} can't draw pictures.", self.harness().word())
    }

    /// Ends a live session that has no terminal of its own (a background job), keeping its
    /// conversation to resume later. A session in a terminal closes with its tab (idle.rs).
    /// Returns what happened, in a sentence.
    fn stop(&self, _ctx: &Ctx, _session: &Session) -> Result<String> {
        bail!("Codealong can't close this {} session; close it where it runs.", self.harness().word())
    }

    /// Whether `rename` is supported, and whether it applies to archived sessions too.
    fn rename_support(&self) -> RenameSupport {
        RenameSupport::None
    }

    /// Short note for the rename dialog explaining where this harness stores session names.
    fn name_kept(&self) -> &'static str {
        ""
    }

    /// Names the session where the harness keeps its name, so the harness shows it too, and
    /// returns the files that changed, for the engine to read again at once. `name` is one line
    /// (`session_name`).
    fn rename(&self, _ctx: &Ctx, _session: &Session, _name: &str) -> Result<Vec<PathBuf>> {
        bail!("Codealong can't rename {} sessions yet.", self.harness().word())
    }

    /// Whether `interrupt` can reach the session where it runs, asked of every session whose
    /// turn is running each time the board is put together, so it only looks, cheaply.
    fn interrupts(&self, _ctx: &Ctx, _session: &Session) -> bool {
        false
    }

    /// Stops the turn the session is taking, as its own Stop or Escape would, and leaves the
    /// session running. Returns what happened, in a sentence.
    fn interrupt(&self, _ctx: &Ctx, _session: &Session) -> Result<String> {
        bail!("Codealong can't stop this {} session; open it to stop it there.", self.harness().word())
    }

    // ---- The account, besides its sessions ----

    /// Whether an account kept in `home` is signed in, and the email it's for when its files say
    /// (Settings › Accounts). Reads no secret.
    fn signed_in(&self, _home: &Path) -> (bool, Option<String>) {
        (false, None)
    }

    /// What Settings says of an account's sign-in in place of an email, for a harness that's
    /// signed in to other providers rather than to an account of its own: which ones, or that it
    /// runs only models that need none. None says the email, or "Signed in".
    fn sign_in_note(&self, _home: &Path) -> Option<String> {
        None
    }

    /// What signs an account in, typed into a new terminal.
    fn sign_in_command(&self, account: &AccountCfg) -> String {
        account.command().to_string()
    }

    /// How an account is signed in for you at another device (signinrun.rs): a command that
    /// prints a page for a browser anywhere, and how to read it. None where its sign-in can't be.
    fn remote_sign_in(&self) -> Option<crate::signinrun::Remote> {
        None
    }

    /// Whether this harness's accounts are user-configured coding subscriptions (`[[accounts]]`,
    /// Settings › Accounts, Setup). Companion app integrations like Aside manage their own
    /// profiles (`managed_accounts`) outside `[[accounts]]`.
    fn is_account(&self) -> bool {
        true
    }

    /// Accounts synthesized from a non-subscription integration's own config and profile registry
    /// (e.g., `[aside]` + `~/.aside/accounts.json`), appended for session readers, transcript
    /// search, helper linking, and the token ledger without showing in Settings › Accounts.
    fn managed_accounts(&self, _cfg: &Config, _home: &Path) -> Vec<AccountCfg> {
        Vec::new()
    }

    /// Whether it's on this Mac: `on_path` says whether a command is on the PATH, and `home` is
    /// yours, where installers put their own copies.
    fn installed(&self, _home: &Path, _on_path: &dyn Fn(&str) -> bool) -> bool {
        false
    }

    /// Its command line's program, when `account` starts sessions with it and it isn't on this
    /// Mac (`missing_program`; `home` is yours): `places` offers nothing that needs it, and
    /// Settings › Accounts says so and offers a session that installs it (src/agentTasks.ts).
    /// None when it's there, or the account runs a command of your own.
    fn missing_cli(&self, _account: &AccountCfg, _home: &Path) -> Option<&'static str> {
        None
    }

    /// Why `account`'s command line is installed on this Mac (`home` is yours) but can't start
    /// sessions Codealong reads right now: `start::places_of` leaves out places that run it,
    /// `engine/open.rs` refuses to resume in a terminal, `usage::describe_in` marks the account
    /// not signed in, and `start::cli_unavailable_notices` surfaces the reason on the board until
    /// the CLI works again. Must be a fast filesystem check (never spawn a shell, as board publish
    /// calls it) and return `None` when the command line isn't installed.
    fn cli_unavailable(&self, _account: &AccountCfg, _home: &Path) -> Option<String> {
        None
    }

    /// What its folder `dir` holds, for finding its accounts on this Mac (detect.rs).
    fn folder_use(&self, _dir: &Path) -> FolderUse {
        FolderUse::default()
    }

    /// Whether a new account can take another's settings (`copy_settings`): Settings › Accounts
    /// offers it only then.
    fn copies_settings(&self) -> bool {
        false
    }

    /// Copies what you made yourself in `from`'s folder (its settings, instructions, skills…)
    /// into `to`'s, a new account of the same harness, as Settings › Accounts adds it, replacing
    /// nothing that's there. Its sign-in, sessions and history stay where they are.
    fn copy_settings(&self, _from: &AccountCfg, to: &AccountCfg) -> Result<()> {
        bail!("{} can't take another account's settings.", to.name)
    }

    /// Where an account reads personal skills, where install.rs puts Codealong's.
    fn skills_dir(&self, _account: &AccountCfg) -> Option<PathBuf> {
        None
    }

    /// The folders it reads skills from when a session runs in a folder of a worktree: `folders`
    /// are that folder and those above it up to the worktree's root, nearest first (skills.rs),
    /// and it reads skills folders in the ones it looks in.
    fn worktree_skills(&self, _folders: &[PathBuf]) -> Vec<crate::skills::Root> {
        Vec::new()
    }

    /// The folders an account reads its own skills from, whatever folder a session runs in:
    /// its personal ones, and those of what's installed in it.
    fn account_skills(&self, _account: &AccountCfg) -> Vec<crate::skills::Root> {
        Vec::new()
    }

    /// The skills and commands an account's harness holds in its program, which no folder
    /// shows, waiting up to `wait` for a list it hasn't read yet. One that takes long to list
    /// keeps what it read, and reads it again in the background.
    fn builtin_skills(&self, _account: &AccountCfg, _wait: Duration) -> Vec<crate::skills::Builtin> {
        Vec::new()
    }

    /// What a prompt says to run the skill `name`, in place of `/name` as the windows write it.
    /// None when a prompt's text can't name one: the skill isn't offered on its accounts.
    fn skill_mention(&self, _name: &str) -> Option<String> {
        None
    }

    /// How often an account ran each skill, and when last (ms), where the harness keeps count.
    fn skill_uses(&self, _account: &AccountCfg) -> HashMap<String, (u32, i64)> {
        HashMap::new()
    }

    /// Whether Codealong goes into an account as a plugin of the harness's own rather than a
    /// copy of its skill (install.rs): one that carries the skill, the `codealong` command and
    /// the hooks that hand a session its todo.
    fn installs_plugin(&self) -> bool {
        false
    }

    /// Its Agent Client Protocol adapter, through which Codealong runs its sessions itself
    /// (acp.rs), and what differs about it (`Acp`). None where it has none.
    fn acp(&self) -> Option<&dyn Acp> {
        None
    }

    /// Where an account can start a session, the usual place first, or why it can't (start.rs).
    /// `home` is yours: an app runs the account in the harness's default folder.
    fn places(&self, account: &AccountCfg, _home: &Path) -> std::result::Result<Vec<crate::start::Place>, String> {
        Err(format!("{} can't start sessions from Codealong.", account.name))
    }

    // ---- Searching what was said (search.rs) ----

    /// An account's session records that are files of lines, each with its session's key and
    /// when it last wrote: search reads them whole once, then on from where it stopped.
    fn search_files(&self, _account: &AccountCfg, _since: i64) -> Vec<(PathBuf, String, i64)> {
        Vec::new()
    }

    /// The prose on one line of such a record, if it has any: when, whether it's yours, and
    /// the text. Tool calls and their output stay out: they're most of a record and would match
    /// nearly anything, so a line that can hold no prose is passed over before it's parsed.
    fn prose(&self, _line: &[u8]) -> Option<(i64, bool, String)> {
        None
    }

    /// Its records of what came in to each session, for turns.rs: files of lines that only
    /// grow, written since `since`, each with its session's key. The ones search reads, unless
    /// the harness keeps some of its sessions' records where search doesn't look.
    fn turn_files(&self, account: &AccountCfg, since: i64) -> Vec<(PathBuf, String)> {
        self.search_files(account, since).into_iter().map(|(path, key, _)| (path, key)).collect()
    }

    /// What one line of a record `turn_files` lists says came in to its session from outside
    /// its agent, and who from, for turns.rs; `state` carries what earlier lines said (what the
    /// agent last said, a stop, a turn under way) from line to line and from one read to the
    /// next. Without a reader of its own a harness is read through its `prose`, where the line
    /// Codealong leads a message with tells an agent's and its own from yours
    /// (`turns::from_prose`).
    fn turn_step(&self, line: &[u8], state: &mut crate::turns::State) -> Option<crate::turns::Came> {
        let (at, you, text) = self.prose(line)?;
        crate::turns::from_prose(state, at, you, &text)
    }

    /// What was said, in sessions active since `since`, in the messages written after
    /// `after`, where the harness keeps them in a database rather than files.
    fn said(&self, _account: &AccountCfg, _since: i64, _after: i64) -> Vec<Said> {
        Vec::new()
    }

    // ---- What each model call used (ledger.rs) ----

    /// Whether it records what its calls used where Codealong can read it. The Analytics window
    /// names the accounts whose harness doesn't.
    fn records_tokens(&self) -> bool {
        false
    }

    /// What was said in the messages written after `after`, each message once, for turns.rs:
    /// `said` over every session, unless the harness keeps a message in more than one place (a
    /// fork's copies), where it's the session's that had it first.
    fn said_once(&self, account: &AccountCfg, after: i64) -> Vec<Said> {
        self.said(account, 0, after)
    }

    /// Its records of what model calls used, as files of lines that only grow, every one there
    /// is, each with the key of the session it's for (and its folder and parent session when the
    /// lines themselves don't carry them). The ledger reads each whole once, then on from where it
    /// stopped.
    fn token_files(&self, _account: &AccountCfg) -> Vec<crate::ledger::TokenFile> {
        Vec::new()
    }

    /// What one line of such a file says a model call used, if it says that. `state` carries
    /// what earlier lines said (the folder, the model, a running total) from line to line and
    /// from one read to the next; a line that can say nothing of the kind is passed over before
    /// it's parsed.
    fn token_use(&self, _line: &[u8], _state: &mut crate::ledger::TokenState) -> Option<crate::ledger::TokenUse> {
        None
    }

    /// The model a record's calls ran on, read from a companion file only when a line that
    /// reported tokens named no model and none was carried over yet (Antigravity's older
    /// transcripts, whose model is in `conversations/<id>.db`).
    fn token_model(&self, _path: &Path) -> Option<String> {
        None
    }

    /// What model calls used, where the harness keeps them in a database rather than files: the
    /// ones written after `after` (ms), and when the newest of them was written; or why the
    /// database couldn't be read, which the Analytics window and a notice say.
    fn token_uses_since(&self, _account: &AccountCfg, after: i64) -> std::result::Result<(Vec<crate::ledger::TokenUse>, i64), String> {
        Ok((Vec::new(), after))
    }

    // ---- Its records read as text, for where sessions worked and the PRs they made ----

    /// Text that marks a line of its records as what a tool gave back, which can name any
    /// folder: the engine passes over such lines when it looks for the folders sessions worked
    /// in without parsing them (engine/records.rs).
    fn output_marks(&self) -> &'static [&'static str] {
        &[]
    }

    /// Text on a line of its records that comes right before a folder a command ran in: a field
    /// of the line, or of a call's arguments. `cd` and `git worktree add` are the engine's own,
    /// whatever the harness.
    fn folder_marks(&self) -> &'static [&'static str] {
        &[]
    }

    /// Text a line of its records has when it may say the session made or changed a PR
    /// (`pr_made`) or pushed a branch (`pushed`): the engine decodes only lines with one of
    /// these, as it reads a whole record once for everything it looks for.
    fn pr_needles(&self) -> &'static [&'static str] {
        &[]
    }

    /// The PR a line of its records says the session made or changed, by its URL, with the
    /// line's time (prlinks.rs).
    fn pr_made(&self, _line: &str) -> Option<(String, i64)> {
        None
    }

    /// All PRs a line of its records says the session made or changed, by URL and time, with the
    /// log it came from (`source`) for harnesses whose command and output live on separate lines.
    fn pr_marks_on(&self, line: &str, _source: &crate::prlinks::Source<'_>) -> Vec<(String, i64)> {
        self.pr_made(line).into_iter().collect()
    }

    /// The branch a line of its records says the session pushed to, as the remote names it, with
    /// the line's time (prlinks.rs `line_push`): how often a session pushed to a PR's branch says
    /// whether it took the PR over (board.rs `pr_primary`).
    fn pushed(&self, _line: &str) -> Option<(String, i64)> {
        None
    }

    /// All branches a line of its records says the session pushed to, by remote branch name and
    /// time, with the log it came from (`source`) for harnesses whose command and output live on
    /// separate lines.
    fn pushes_on(&self, line: &str, _source: &crate::prlinks::Source<'_>) -> Vec<(String, i64)> {
        self.pushed(line).into_iter().collect()
    }

    /// Text a line of its records has when it may say the session made or showed you a page on
    /// the web (`artifact_made`), read as `pr_needles` are.
    fn artifact_needles(&self) -> &'static [&'static str] {
        &[]
    }

    /// The page on the web a line of its records says the session published, made or opened
    /// (an artifact Claude Code published), with the line's time (artifacts.rs).
    fn artifact_made(&self, _line: &str) -> Option<crate::model::Artifact> {
        None
    }

    /// Whether a link is to a page a session made, whose URL as its records have it is `made`
    /// (board.rs `sessions_with_page`): the same address, by default, whatever its query,
    /// fragment or trailing slash. A harness whose pages have more than one address says so.
    fn same_page(&self, made: &str, link: &str) -> bool {
        crate::artifacts::same_address(made, link)
    }

    // ---- Starting a session (start.rs) ----

    /// The models a start can ask for, as the harness's command line takes them, when it takes
    /// one. An app's new-session page picks its own, unless `app_takes_model`.
    fn models(&self, _account: &AccountCfg) -> Vec<ModelOption> {
        Vec::new()
    }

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

    /// The harness's native settings file (or folder, where the harness has no single settings
    /// file) for this account, opened by Settings › Accounts' Open settings button.
    fn settings_path(&self, _account: &AccountCfg) -> Option<PathBuf> {
        None
    }

    /// Whether its command line makes a new worktree for a session when asked.
    fn makes_worktrees(&self) -> bool {
        false
    }

    /// Whether a session it starts at `place` goes by the name it's asked to (`StartAsk::name`)
    /// from its first line. One that doesn't is named half a minute after its first prompt
    /// (schedules/runner.rs `run_name`).
    fn names_at_start(&self, _place: crate::start::Place) -> bool {
        false
    }

    /// Whether a session of `account` started at `place` in the checkout `folder` moves into a
    /// worktree of its own before it changes anything there (Claude Code's background jobs), so
    /// it can start in a checkout that holds other work without joining that work
    /// (`start::note_isolation`).
    fn isolates(&self, _account: &AccountCfg, _place: crate::start::Place, _folder: &Path) -> bool {
        false
    }

    /// The repo's own worktree creation hook, as the harness's settings in the repo's main
    /// checkout `main` declare it (Claude Code's `WorktreeCreate` hooks), run as the harness
    /// would run it there (worktree.rs): none when the repo declares none, Err with why when it
    /// declares some the account wouldn't run.
    fn setup_worktree(&self, _ctx: &Ctx, _main: &Path, _name: &str) -> std::result::Result<Vec<crate::cleanup::Hook>, String> {
        Ok(Vec::new())
    }

    /// The repo's own teardown for its worktree `worktree`, as the harness's settings in the
    /// repo's main checkout `main` declare it (Claude Code's `WorktreeRemove` hooks), run as the
    /// harness would run it there (cleanup.rs): none when the repo declares none, Err with why
    /// when it declares some the account wouldn't run.
    fn teardown(&self, _ctx: &Ctx, _main: &Path, _worktree: &Path) -> std::result::Result<Vec<crate::cleanup::Hook>, String> {
        Ok(Vec::new())
    }

    /// Gets a folder ready for a session of the account to start in, where the harness would
    /// otherwise stop to ask about it: the folder it runs in, a chat's own folder for a chat.
    fn before_start(&self, _account: &AccountCfg, _folder: &Path) {}

    /// Applies an account's configured `chrome_profile` to the harness's own state where the
    /// harness drives a Chrome browser (e.g. Claude Code's `chromeExtension.pairedDeviceId` for
    /// Claude in Chrome). Returns `true` when the harness state was updated.
    fn sync_chrome_profile(&self, _account: &AccountCfg) -> Result<bool> {
        Ok(false)
    }

    /// Chrome browser automation readiness for `account`, shown in Settings › Accounts.
    fn chrome_status(&self, _account: &AccountCfg, _home: &Path, _env: &crate::chrome::Env) -> Option<crate::model::ChromeStatus> {
        None
    }

    /// Runs a one-click Chrome setup action from Settings › Accounts (`ChromeSetupKind`).
    /// Returns `(note, mcp_changed)` so the engine only rereads MCP servers when config changed.
    fn setup_chrome(&self, _account: &AccountCfg, _kind: crate::model::ChromeSetupKind) -> Result<(String, bool)> {
        bail!("{} has no Chrome setup action.", self.harness().word())
    }

    /// Decodes one transcript line from this harness into harness-neutral browser events for
    /// `chrometabs`. `scope` uniquely identifies the transcript file so step indices in nested
    /// subagents never collide with their parent.
    fn browser_events(&self, _line: &str, _scope: &str) -> Vec<crate::chrometabs::Event> {
        Vec::new()
    }

    /// What a new terminal types to start a session (`Place::Terminal`).
    fn start_in_terminal(&self, account: &AccountCfg, _ask: &StartAsk) -> Typed {
        Typed { input: format!("{}\n", account.command()), env: Vec::new(), key: None }
    }

    /// Whether it has a background service of its own that runs a session with no terminal
    /// (`background_command`, `start_in_background`). Background starts a harness without one
    /// in its terminal, opened behind your windows (start.rs).
    fn runs_in_background(&self) -> bool {
        false
    }

    /// The command the login shell runs to start a session with no window (`Place::Background`
    /// where `runs_in_background`), everything in it quoted for the shell.
    fn background_command(&self, account: &AccountCfg, _ask: &StartAsk) -> String {
        account.command().to_string()
    }

    /// Runs `background_command`'s command in `cwd` and says what started.
    fn start_in_background(&self, _account: &AccountCfg, _cwd: &Path, _command: &str) -> Result<Started> {
        bail!("{} can't start a session in the background.", self.harness().word())
    }

    /// The link its app opens for a new session in `folder` with the prompt filled in
    /// (`Place::ClaudeApp`, `Place::CodexApp`).
    fn app_link(&self, _folder: &Path, _ask: &StartAsk) -> Option<String> {
        None
    }

    /// Starts a session in its app from `app_link`'s link, in the worktree the board calls
    /// `lane`, and says what happened: on the model and effort asked for where
    /// `app_takes_model`.
    fn start_in_app(&self, _account: &AccountCfg, _lane: &str, _folder: &Path, _ask: &StartAsk, _link: &str) -> Result<Started> {
        bail!("{} has no app Codealong can start a session in.", self.harness().word())
    }

    /// Whether a start in its app takes a model and an effort level (`models`, `efforts`), as
    /// one that makes the app's session itself can: a link to the app's new-session page takes
    /// none. A resume there goes as the app's own box sends it, which takes none either.
    fn app_takes_model(&self) -> bool {
        false
    }

    /// The folders its app has as projects, for an account the app runs: a session started
    /// anywhere else adds one there.
    fn app_projects(&self, _account: &AccountCfg) -> Vec<String> {
        Vec::new()
    }

    /// The folders an account's sessions worked in since `since`, for the projects a first run
    /// sets up.
    fn session_cwds(&self, _home: &Path, _since: i64) -> Vec<String> {
        Vec::new()
    }

    /// Why an account has no plan limits to show, when it keeps none Codealong can read.
    fn no_limits(&self, _account: &AccountCfg) -> Option<&'static str> {
        None
    }

    /// Whether an account's plan usage is somewhere slow to ask (`read_usage`), which the
    /// engine asks every couple of minutes off its thread. Usage that comes with the sessions
    /// is the reader's to say (`Reader::usage`).
    fn polls_usage(&self, _account: &AccountCfg) -> bool {
        false
    }

    /// Reads an account's plan usage where `polls_usage` says it is. It can take seconds.
    fn read_usage(&self, account: &AccountCfg, _now: i64) -> Usage {
        crate::usage::loading(account)
    }

    /// Whether the account's provider may train its models on what the account sends, as the
    /// provider says now (training.rs). It can take seconds.
    fn training(&self, account: &AccountCfg) -> crate::training::Training {
        crate::training::Training::unknown(account, format!("Codealong can't read {}'s data settings yet.", self.harness().word()))
    }

    /// Turns training off for the account at its provider, where `training` says Codealong can.
    fn stop_training(&self, account: &AccountCfg) -> Result<()> {
        bail!("Codealong can't turn training off for {}; its provider's settings can.", account.name)
    }

    /// The limit resets the account holds, as its provider says now (resets.rs). It can take
    /// seconds.
    fn resets(&self, account: &AccountCfg) -> crate::resets::Resets {
        crate::resets::Resets::none(account, format!("Codealong can't read {}'s limit resets.", self.harness().word()))
    }

    /// Uses one of the account's resets, `credit` when it names one, where `resets` says
    /// Codealong can.
    fn use_reset(&self, account: &AccountCfg, _credit: Option<&str>) -> Result<crate::resets::Outcome> {
        bail!("Codealong can't use {}'s limit resets.", account.name)
    }

    /// Who the account is signed in as and on what plan, from its own files alone (signin.rs):
    /// fast, asked before every command a guard hook checks. None where Codealong can't read it
    /// cheaply from local files (never touch the OS keychain here).
    fn local_sign_in(&self, _account: &AccountCfg) -> Option<crate::signin::Local> {
        None
    }

    /// The same, asked of its provider with the account's own sign-in. It can take seconds.
    fn verify_sign_in(&self, account: &AccountCfg) -> std::result::Result<crate::signin::Said, crate::signin::NotSaid> {
        Err(crate::signin::NotSaid::Refused(format!("Codealong can't ask {}'s provider about its sign-in", account.name)))
    }

    /// The MCP servers the account's agents have wherever they run: its provider's connectors,
    /// its settings' servers and its plugins' (mcp.rs). It can take seconds.
    fn mcp(&self, account: &AccountCfg) -> crate::mcp::Mcp {
        crate::mcp::Mcp::unknown(account, format!("Codealong can't read {}'s MCP servers yet.", self.harness().word()))
    }

    /// Archives a session in the harness itself, or takes it out of its archive, where the
    /// harness has one another program can reach. Elsewhere a session is archived in Codealong
    /// only, until it's active again, and so is one the harness won't archive just now: then it
    /// says why, which Mark as done passes on.
    fn archive(&self, _account: &AccountCfg, _id: &str, _archived: bool) -> Result<Option<String>> {
        Ok(None)
    }

    /// Whether this harness tracks archives natively (`archive` archives in the harness itself),
    /// so Codealong defers to the harness's own archive state unless Codealong archived it
    /// `only_here` (`ArchivedSession::only_here`).
    fn has_own_archive(&self) -> bool {
        false
    }

    /// The folder the harness keeps the sessions it starts without a folder of yours in (an
    /// app's chats, each in a folder it makes there), and what to call the lane that lists them
    /// all: a session with no lane would be on no list.
    fn chats(&self) -> Option<(PathBuf, &'static str)> {
        None
    }

    /// The session whose own scratch folder `path` is in, by its ID: a folder the harness gives
    /// each session for its temporary files, where an agent may make a worktree, which then
    /// shows the session too (board.rs).
    fn scratch_owner(&self, _path: &Path) -> Option<String> {
        None
    }

    /// The databases it keeps its sessions in, by file name, that run in WAL mode: while a
    /// session runs only their `-wal` file changes, which the engine's watcher would otherwise
    /// drop as noise.
    fn databases(&self) -> &'static [&'static str] {
        &[]
    }

    /// What reads its sessions for the board. `wake` tells the engine that something it read
    /// off the engine's thread changed what the board shows.
    fn reader(&self, wake: Wake) -> Box<dyn Reader>;
}

/// A harness's copies of a conversation that hold only part of it (Claude Code's, made at a
/// compaction): where one starts, and where the record it was copied from has that, so a panel
/// reads on back past the copy's start (transcript.rs `EARLIER`, `Adapter::copies`).
pub trait Copies: Sync {
    /// Where the record the session shows starts, when it's a copy that holds only part of the
    /// conversation of the session it was copied from (`Session::origin`): a mark that session's
    /// harness finds in its own record (`before_copy`). None for a record that holds its
    /// conversation from the start.
    fn copy_starts(&self, ctx: &Ctx, session: &Session) -> Option<String>;

    /// Where in the session's record the conversation that a copy of it starts with begins
    /// (`copy_starts`' `mark`): what comes before it is what the copy leaves out.
    fn before_copy(&self, ctx: &Ctx, session: &Session, mark: &str) -> Option<u64>;
}

/// The background jobs a harness runs in a service of its own (Claude Code's `claude --bg`), which
/// keeps a record of each after it ends: what drops them (`Adapter::background_jobs`). Their
/// conversations stay.
pub trait BackgroundJobs: Sync {
    /// The commands that drop the records of the jobs that held the worktree at `path`, to run once
    /// it's gone (cleanup.rs).
    fn forget_worktree(&self, ctx: &Ctx, path: &Path) -> Vec<crate::cleanup::AccountCommand>;

    /// The account's jobs that aren't at work, by their records, each with the command that drops
    /// its own (job_sweep.rs).
    fn finished_jobs(&self, ctx: &Ctx) -> Vec<crate::job_sweep::Finished>;
}

/// Tells the engine a reader has something new that no file change will say (`Adapter::reader`).
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// What a reader goes by as it reads: how far back sessions go, and what you've seen, pinned
/// and archived in Codealong.
pub struct Look<'a> {
    pub seen: &'a SeenState,
    /// Sessions quiet since before then aren't read, unless they're pinned.
    pub since: i64,
    pub now: i64,
    /// The processes on this Mac, listed once for every reader that looks (`procs::Listing`):
    /// in the engine, as of its last tick, listed off its thread.
    pub ps: crate::procs::Listing,
}

impl Look<'_> {
    /// Whether a session was archived in Codealong and hasn't been active since.
    pub fn archived_here(&self, key: &str, last_activity: i64) -> bool {
        self.seen.archived_at(key).is_some_and(|at| last_activity <= at)
    }

    /// `archived_here`, for a harness with an archive of its own: only one archived in Codealong
    /// as the harness kept it (`ArchivedSession::only_here`), since the harness's own says the rest.
    pub fn archived_only_here(&self, key: &str, last_activity: i64) -> bool {
        self.seen.archived.iter().any(|a| a.key == key && a.only_here && last_activity <= a.at)
    }
}

/// What a read came to, for the engine to act on.
#[derive(Default)]
pub struct Applied {
    /// Something the board shows changed.
    pub dirty: bool,
    /// A session is there that wasn't before: its folder may have no lane yet.
    pub added: bool,
    /// Lines sessions wrote since the last read, which the engine checks for the PRs, Chrome
    /// tabs and worktrees they worked on.
    pub lines: Vec<NewLines>,
    /// Records read for the first time, with their sessions' keys, whose lines so far aren't in
    /// `lines`: a copy of a session moved here, or one resumed from before the window, has its
    /// whole conversation in it, and its subagents' logs theirs. The engine reads each once, off
    /// its thread, for what it reads every record for (`Engine::read_found_logs`).
    pub found: Vec<(PathBuf, String)>,
}

impl Applied {
    pub fn and(&mut self, other: Applied) {
        self.dirty |= other.dirty;
        self.added |= other.added;
        self.lines.extend(other.lines);
        self.found.extend(other.found);
    }
}

/// A stretch of a session's record written since it was last read.
pub struct NewLines {
    pub path: PathBuf,
    pub from: u64,
    pub to: u64,
    /// The session's key.
    pub key: String,
}

/// A harness's sessions on this Mac, read and kept for the board (`Adapter::reader`). Every
/// method gets the accounts config.toml has for the harness, or one of them.
pub trait Reader: Send {
    fn harness(&self) -> Harness;

    /// Reads every account's sessions afresh: at launch, and when config.toml changes.
    fn scan(&mut self, accounts: &[AccountCfg], look: &Look);

    /// The folders to watch for an account's changes, each with whether everything under it
    /// counts.
    fn watch(&self, account: &AccountCfg) -> Vec<(PathBuf, bool)>;

    /// Whether a changed path is the account's own, to hand to `apply`, rather than a file in
    /// some worktree.
    fn owns(&self, account: &AccountCfg, path: &Path) -> bool;

    /// Takes in an account's files that changed.
    fn apply(&mut self, account: &AccountCfg, paths: &[PathBuf], look: &Look) -> Applied;

    /// Every ten seconds: what the watcher doesn't say of the files (one a writer holds open).
    fn tick(&mut self, _accounts: &[AccountCfg], _look: &Look) -> Applied {
        Applied::default()
    }

    /// After each tick, once the processes are listed, off the engine's thread (`look.ps`): which
    /// processes came or went, and what they run, hold or show in a terminal.
    fn processes(&mut self, _accounts: &[AccountCfg], _look: &Look) -> Applied {
        Applied::default()
    }

    /// Every second or two, so it only looks, cheaply: a database whose writes the watcher
    /// never hears.
    fn glance(&mut self, _accounts: &[AccountCfg], _look: &Look) -> Applied {
        Applied::default()
    }

    /// Asks what only a running service knows, off the engine's thread, and wakes the engine
    /// when it has answered. Asked at launch and on each tick.
    fn poll(&mut self, _accounts: &[AccountCfg]) {}

    /// Archives made or undone in Codealong changed what's to be read.
    fn archives_changed(&mut self, _accounts: &[AccountCfg], _look: &Look) {}

    /// An account's sessions for the board, as of `look.now`.
    fn sessions(&self, account: &AccountCfg, look: &Look) -> Vec<Session>;

    /// Live processes of zero-turn sessions kept off the board (`(cwd, pid)`),
    /// so worktree cleanup and lock checks still treat their checkout as occupied.
    fn live_unlisted(&self, _account: &AccountCfg, _look: &Look) -> Vec<(String, Option<u32>)> {
        Vec::new()
    }

    /// The folders sessions ran in, for the lanes that show them.
    fn cwds(&self) -> Vec<String>;

    /// Each session's record that's a file of lines, with the session's key: the engine
    /// searches them for the worktrees and PRs a session worked on. A subagent's log counts for
    /// its session.
    fn logs(&self) -> Vec<(PathBuf, String)> {
        Vec::new()
    }

    /// An account's plan usage, when it comes with what's read anyway.
    fn usage(&self, _account: &AccountCfg, _now: i64) -> Option<Usage> {
        None
    }
}

/// Each harness's folder of chats, with its lane's name (`Adapter::chats`).
pub fn chat_roots() -> Vec<(PathBuf, &'static str)> {
    ADAPTERS.iter().filter_map(|a| a.chats()).collect()
}

/// The session whose scratch folder `path` is in, of whichever harness gives its sessions one
/// (`Adapter::scratch_owner`).
pub fn scratch_owner(path: &Path) -> Option<(Harness, String)> {
    ADAPTERS.iter().find_map(|a| Some((a.harness(), a.scratch_owner(path)?)))
}

/// Which harness a `Co-Authored-By:` or `Generated with …` credit line names (`Adapter::matches_author_line`).
pub fn author_of_line(line: &str, email_domains: bool) -> Option<Harness> {
    let lower = line.to_ascii_lowercase();
    ADAPTERS.iter().find(|a| a.matches_author_line(&lower, email_domains)).map(|a| a.harness())
}

/// The sessions a process's environment (`procs::environment`) says started it, by harness and
/// ID (`Adapter::session_var`), in the adapters' order. It can name more than one: a harness
/// passes on what it was started with, so a Codex thread's commands carry the
/// `CLAUDE_CODE_SESSION_ID` of a Claude Code session above Codex as well as their own thread's
/// ID, and one environment doesn't say which was set nearer.
pub fn started_under(env: &HashMap<String, String>) -> Vec<(Harness, String)> {
    ADAPTERS.iter().filter_map(|a| Some((a.harness(), env.get(a.session_var()?)?.clone()))).collect()
}

/// Whether what a process runs, as `ps` gives its command line (`listed`), is `command`, the whole
/// of it: as written, or as macOS's `ps` writes a control character, in octal (a tab `\011`, a
/// newline `\012`; letters beyond ASCII it leaves as they are). Where it's written some other
/// way it isn't found, rather than taken for another that starts the same. For finding a
/// background command's process (`Adapter::stop_task`).
pub fn listed_as(listed: &str, command: &str) -> bool {
    let (listed, command) = (listed.trim(), command.trim());
    let octal: String = command.chars().map(|c| if c.is_control() && (c as u32) < 0x80 { format!("\\{:03o}", c as u32) } else { c.to_string() }).collect();
    !command.is_empty() && (listed == command || listed == octal)
}

/// The one process in `table` of a session's that runs `command` (`Adapter::stop_task`): a child
/// of its process `root`, not any deeper (an agent it started has shells of its own under it),
/// or one whose environment names the session (`named`, asked only of processes running the
/// command), `script` saying what a process's command line runs. None found, or more than one,
/// is an error: Stop never guesses.
pub fn task_shell(table: &[crate::hygiene::Proc], root: Option<u32>, command: &str, script: impl Fn(&str) -> Option<String>, named: impl Fn(u32) -> bool) -> Result<u32> {
    let ours = |p: &crate::hygiene::Proc| root.is_some_and(|r| p.ppid == r) || named(p.pid);
    let found: Vec<u32> = table.iter().filter(|p| script(&p.command).is_some_and(|c| listed_as(&c, command))).filter(|p| ours(p)).map(|p| p.pid).collect();
    match found[..] {
        [shell] => Ok(shell),
        [] => bail!("Codealong couldn't find the process running it: it may have just ended."),
        _ => bail!("{} of its processes run exactly that, and Codealong can't tell which is this one: stop it where it runs.", found.len()),
    }
}

/// Whether an environment names the session `id` of `harness` and no other session: each
/// harness's commands keep the variables of whatever started it (`started_under`), so a command
/// of an agent a session started can name both, and isn't the first's.
pub fn names_only(env: &HashMap<String, String>, harness: Harness, id: &str) -> bool {
    started_under(env) == [(harness, id.to_string())]
}

/// A reader for each harness, in the adapters' order.
pub fn readers(wake: &Wake) -> Vec<Box<dyn Reader>> {
    ADAPTERS.iter().map(|a| a.reader(wake.clone())).collect()
}

/// The accounts config.toml has for a harness, plus any managed accounts synthesized by a
/// non-subscription integration (e.g., `[aside]`), deduplicated by folder.
pub fn accounts_of(cfg: &Config, h: Harness) -> Vec<AccountCfg> {
    accounts_of_in(cfg, h, &crate::util::home())
}

pub fn accounts_of_in(cfg: &Config, h: Harness, home: &Path) -> Vec<AccountCfg> {
    let mut out: Vec<AccountCfg> = cfg.accounts.iter().filter(|a| of(a).is_some_and(|x| x.harness() == h)).cloned().collect();
    let seen: HashSet<String> = out.iter().map(|a| crate::detect::folder_key(&a.home)).collect();
    for a in adapter(h).managed_accounts(cfg, home) {
        if !seen.contains(&crate::detect::folder_key(&a.home)) {
            out.push(a);
        }
    }
    out
}

/// Every account whose sessions Codealong reads: configured `[[accounts]]` plus any managed
/// integration accounts (`Adapter::managed_accounts`), deduplicated by folder.
pub fn all_accounts(cfg: &Config) -> Vec<AccountCfg> {
    all_accounts_in(cfg, &crate::util::home())
}

pub fn all_accounts_in(cfg: &Config, home: &Path) -> Vec<AccountCfg> {
    let mut out = cfg.accounts.clone();
    let mut seen: HashSet<String> = out.iter().map(|a| crate::detect::folder_key(&a.home)).collect();
    for a in ADAPTERS {
        for acct in a.managed_accounts(cfg, home) {
            if seen.insert(crate::detect::folder_key(&acct.home)) {
                out.push(acct);
            }
        }
    }
    out
}

/// Opens a harness's SQLite database to read, without writing beside it where that can be
/// helped. The harnesses keep theirs in WAL mode, which a read-only connection can only open
/// while the `-shm` file is there: once the harness has closed the database cleanly it's gone,
/// and the plain open fails. So with no WAL to read, the file is all there is and it's read as
/// immutable, which makes nothing in a folder that isn't ours; a WAL with something in it is a
/// writer's, and SQLite has to read it too.
pub fn open_database(path: &Path) -> Option<rusqlite::Connection> {
    use rusqlite::{Connection, OpenFlags};
    if !path.is_file() {
        return None;
    }
    let wal = PathBuf::from(format!("{}-wal", path.to_string_lossy()));
    let written = std::fs::metadata(wal).is_ok_and(|m| m.len() > 0);
    // Opening is lazy: a database that can't be read only says so at the first read.
    let readable = |db: &Connection| db.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(())).is_ok();
    let plain = || Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok().filter(readable);
    let immutable = || {
        let uri = format!("file:{}?immutable=1", urlencoding::encode(&path.to_string_lossy()).replace("%2F", "/"));
        Connection::open_with_flags(uri, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok().filter(readable)
    };
    let db = if written { plain().or_else(immutable) } else { immutable().or_else(plain) }?;
    // A harness writes constantly while a session runs; a short wait beats an empty read.
    let _ = db.busy_timeout(std::time::Duration::from_millis(500));
    Some(db)
}

/// A database's size and time and its WAL's, by a name, at the last look. A running session
/// writes only to the WAL, through a file SQLite holds open, and FSEvents doesn't report those
/// writes (checked on this Mac), so watching the folder doesn't hear them: a stat of two files
/// every couple of seconds does (`Reader::glance`).
#[derive(Default)]
pub struct DatabaseMarks(HashMap<String, [Option<(u64, Option<SystemTime>)>; 2]>);

impl DatabaseMarks {
    /// Whether the database changed since the last look under this name. The first look only
    /// notes how it stands.
    pub fn changed(&mut self, name: &str, db: &Path) -> bool {
        let wal = PathBuf::from(format!("{}-wal", db.to_string_lossy()));
        let mark = [db, wal.as_path()].map(|p| std::fs::metadata(p).ok().map(|m| (m.len(), m.modified().ok())));
        let changed = self.0.get(name).is_some_and(|before| *before != mark);
        self.0.insert(name.to_string(), mark);
        changed
    }
}

/// The longest name a session takes: Claude Code's own limit.
pub const NAME_MAX: usize = 200;

mod acp;
pub use acp::Acp;
mod caps;
pub use caps::{caps, DrawsOn, HarnessCaps, RenameSupport};

/// A name as typed, made one line as Claude Code makes its names: control, line-break,
/// direction and zero-width characters become spaces, and then runs of spaces one; the ends are
/// trimmed and it's cut at 200 characters. Mirrored by `sessionName` in the UI's harness.ts.
pub fn session_name(raw: &str) -> Result<String> {
    let spaced: String = raw.chars().map(|c| if c.is_control() || matches!(c, '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}') { ' ' } else { c }).collect();
    let name: String = spaced.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(NAME_MAX).collect();
    let name = name.trim_end();
    if name.is_empty() {
        bail!("A session's name can't be empty.");
    }
    Ok(name.to_string())
}

/// Why a prompt with nothing of the agent's before it can't be forked from (`Adapter::fork_from`).
pub fn nothing_before(h: Harness) -> anyhow::Error {
    anyhow::anyhow!("Nothing of {}'s comes before that message, so a copy from there would be empty. Start a new session with your edit instead.", h.word())
}

/// Whether a session is in the middle of a turn that a Stop would end: working, or stuck mid-turn.
/// Not a turn that ended with a command or agents left running in the background (Claude Code's
/// `shell`, `Session::left_running`), which shows as working while they run: there's no turn to
/// stop.
pub fn turn_running(s: &Session) -> bool {
    s.live && !s.left_running() && (s.status == crate::model::Status::Working || s.stalled_since.is_some())
}

/// Whether Codealong can stop the turn a session is taking: one it runs itself, or one its
/// harness can reach.
pub fn stoppable(s: &Session, account: Option<&AccountCfg>) -> bool {
    turn_running(s) && (s.hosted || account.is_some_and(|account| adapter(s.harness).interrupts(&Ctx { account }, s)))
}

/// Whether what you send to a session can reach the agent in the turn it's taking at once
/// (`Adapter::steers` or, for a session Codealong runs itself, `acp::can_steer` when its ACP
/// adapter supports mid-turn steering via `_session/steering` or `agy acp`'s concurrent
/// `session/prompt`). A hosted session whose ACP turn stays open while waiting on background subagents (`claude-agent-acp`) can still be steered; one stuck
/// mid-turn takes nothing typed. An unhosted session whose turn is over with something left
/// running in the background takes a prompt as a new turn at once, so there's no turn to send
/// into.
pub fn steerable(s: &Session, account: Option<&AccountCfg>) -> bool {
    if s.hosted {
        // A turn its adapter holds open for the agents it left running is still one to send
        // into, though the board shows its reply asking you (`acp::steer_into`).
        return s.live && (s.status == crate::model::Status::Working || !s.agents.is_empty()) && crate::acp::can_steer(&s.key);
    }
    s.live && s.status == crate::model::Status::Working && !s.left_running() && account.is_some_and(|account| adapter(s.harness).steers(&Ctx { account }, s))
}

/// `program`, a harness's command line, when `command` (an account's, as config.toml gives it)
/// runs it and it isn't on this Mac: neither where `found` looks (the PATH Codealong gives
/// programs, where its installer puts it in `home`) nor, when `home` is yours, where your shell
/// finds it (`detect::shell_finds`). A command that runs another program is a wrapper or alias
/// of yours, and one that sets its own PATH finds the program there: neither is looked into
/// (`Adapter::missing_cli`).
pub fn missing_program(command: &str, program: &'static str, home: &Path, found: impl FnOnce() -> bool) -> Option<&'static str> {
    if crate::detect::program_of(command) != Some(program) || crate::detect::sets_var(command, "PATH") || found() {
        return None;
    }
    (home != crate::util::home() || !crate::detect::shell_finds(program)).then_some(program)
}

/// What one of a harness's folders holds (`Adapter::folder_use`).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct FolderUse {
    /// It holds sessions or a sign-in: the harness has run here.
    pub has_data: bool,
    pub last_used: Option<i64>,
    /// A sign-in kept in the folder itself, besides where `signed_in` looks.
    pub signed_in: bool,
}

/// A message in a session kept in a database (`Adapter::said`).
pub struct Said {
    /// The session's id, and the message's.
    pub session: String,
    pub id: String,
    pub at: i64,
    /// When it was last written: the next read asks for what came after the newest.
    pub updated: i64,
    /// You sent it; otherwise the agent said it.
    pub you: bool,
    pub text: String,
}

/// What a session's ways to open are said with (`Adapter::targets`).
pub use crate::board::Opens;

/// The account that draws emblems: `[emblems] account` while it can, else the first enabled
/// account whose harness can draw (`Adapter::draws`).
pub fn drawing_account(cfg: &Config) -> Option<&AccountCfg> {
    crate::config::drawing_account_with(cfg, |a| of(a).is_some_and(|h| h.draws()))
}

/// The effort levels `account`'s harness accepts, or empty when its harness is unknown or takes none.
pub fn efforts_of(account: &AccountCfg) -> &'static [(&'static str, &'static str)] {
    of(account).map_or(&[], Adapter::efforts)
}

/// Validates `[routing]` using each account's harness adapter for supported effort levels.
pub fn check_routing(cfg: &Config) -> std::result::Result<(), String> {
    crate::config::check_routing_with(cfg, efforts_of)
}

/// Validates the whole config using each account's harness adapter for routing effort levels.
pub fn check_config(cfg: &Config) -> std::result::Result<(), String> {
    crate::config::check_with(cfg, efforts_of)
}

/// Parses and validates `config.toml` text using the harness adapters for routing effort levels.
pub fn parse_config(text: &str) -> Result<Config> {
    crate::config::parse_with(text, efforts_of)
}

/// Harness callbacks supplied to `board::compose_with` so it avoids direct `crate::harness` calls.
pub fn board_hooks() -> crate::board::HarnessHooks {
    crate::board::HarnessHooks {
        scratch_owner,
        session_targets: |s, opens| adapter(s.harness).targets(s, opens),
    }
}

/// The sessions on this Mac that made the page a web link is to (`board::sessions_with_page_by`).
pub fn sessions_with_page<'a>(lanes: &'a [crate::model::Lane], url: &str) -> Vec<&'a Session> {
    crate::board::sessions_with_page_by(lanes, url, |h, a, b| adapter(h).same_page(a, b))
}

/// What a new terminal types to open a session: a new one (`Adapter::start_in_terminal`), or a
/// fork (`Adapter::fork`).
#[derive(Debug, Clone, PartialEq)]
pub struct Typed {
    /// Typed into the new terminal, Return included.
    pub input: String,
    /// Set in the terminal's shell.
    pub env: Vec<(String, String)>,
    /// The new session's key, when it's known before the harness writes the session.
    pub key: Option<String>,
}

/// A terminal UI's numbered list of its modes (`Adapter::mode_picker`).
#[derive(Debug, Clone, PartialEq)]
pub struct ModePicker {
    /// What opens it, typed in its box.
    pub command: &'static str,
    /// The ids of the modes it lists (`SessionMode::id`), the first numbered 1.
    pub listed: Vec<&'static str>,
}

/// What a switch typed into a running session's terminal came to (`Adapter::type_switch`).
#[derive(Debug, PartialEq)]
pub enum Switched {
    /// It's on this model or level now, which its harness may have set to another than asked.
    On(String),
    /// It went in, and nothing its harness keeps says what it set: only its terminal does, and
    /// its next reply names the level (Claude Code's `/effort` mid-turn, where the level asked
    /// for saves no default: max, or one over the session's cap).
    Unsaid,
}

/// What a running session is switched to, for it alone (`send::switch_model`,
/// `send::switch_effort`): another of its account's models, or effort levels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Switch<'a> {
    Model(&'a str),
    Effort(&'a str),
}

impl Switch<'_> {
    /// The model or the level, as its harness takes it.
    pub fn value(&self) -> &str {
        match self {
            Switch::Model(v) | Switch::Effort(v) => v,
        }
    }

    /// What's switched, as a sentence names it.
    pub fn what(&self) -> &'static str {
        match self {
            Switch::Model(_) => "model",
            Switch::Effort(_) => "effort",
        }
    }
}

/// What a start asks for (start.rs), for the adapter to put the way its harness takes it.
pub struct StartAsk<'a> {
    /// The prompt as typed, its attachments still named (`images/…`, `files/…`).
    pub prompt: &'a str,
    /// An id Codealong picked for the session, for a harness that takes one.
    pub session_id: &'a str,
    /// A model and an effort level the harness offers (`Adapter::models`, `efforts`).
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    /// In a new worktree the harness makes (`Adapter::makes_worktrees`).
    pub worktree: bool,
    /// Where the prompt's attachments are kept.
    pub images_dir: &'a Path,
    pub files_dir: &'a Path,
    /// Codealong's own tools, for a bot's session, where the harness takes a server per session.
    pub tools: Option<&'a crate::bots::tools::BotTools>,
    /// The name a schedule's or a bot's session goes by from its start, for a harness whose
    /// command line takes one. Any other gets it from the schedule half a minute after its first
    /// prompt (schedules/runner.rs `run_name`), going by the title its harness gave it until then.
    pub name: Option<&'a str>,
}

static ADAPTERS: [&dyn Adapter; 6] = [&crate::claude::ClaudeCode, &crate::codex::Codex, &crate::opencode::OpenCode, &crate::antigravity::Antigravity, &crate::cursor::Cursor, &crate::aside::Aside];

/// Every harness's adapter, in the order the app lists them.
pub fn all() -> impl Iterator<Item = &'static dyn Adapter> {
    ADAPTERS.iter().copied()
}

pub fn adapter(h: Harness) -> &'static dyn Adapter {
    *ADAPTERS.iter().find(|a| a.harness() == h).expect("every harness has an adapter")
}

/// Legacy top-level Claude model and effort lists included in `StartOptions` for older devices
/// that read them before each account carried its own lists (`start.rs::options`).
pub fn legacy_claude_lists(accounts: &[AccountCfg]) -> (Vec<codealong_peer::api::ModelOption>, Vec<codealong_peer::api::ModelOption>) {
    let claude = adapter(Harness::Claude);
    let models = accounts.iter().find(|a| Harness::from_config(&a.harness) == Harness::Claude).map(|a| claude.models(a)).unwrap_or_default();
    let efforts = claude.efforts().iter().map(|&(id, label)| codealong_peer::api::ModelOption::new(id, label)).collect();
    (models, efforts)
}

/// The adapter for a harness as config.toml names it (`claude`, `codex`…); None for a name
/// Codealong doesn't know, which `config::check_accounts` keeps out of a saved file.
pub fn named(name: &str) -> Option<&'static dyn Adapter> {
    crate::config::HARNESSES.contains(&name).then(|| adapter(Harness::from_config(name)))
}

/// The adapter for an account's harness (`named`).
pub fn of(account: &AccountCfg) -> Option<&'static dyn Adapter> {
    named(&account.harness)
}

/// Single serialized, coalescing queue for config-driven Chrome profile pairing so rapid reloads
/// or account saves never race detached workers out of order: the latest submitted account list
/// always wins.
struct ChromePairQueue {
    pending: std::sync::Mutex<Option<Vec<AccountCfg>>>,
    wake: std::sync::Condvar,
}

impl ChromePairQueue {
    fn new() -> Self {
        Self { pending: std::sync::Mutex::new(None), wake: std::sync::Condvar::new() }
    }

    fn enqueue(&self, accounts: Vec<AccountCfg>) {
        let mut guard = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(accounts);
        self.wake.notify_one();
    }

    fn take_pending(&self) -> Option<Vec<AccountCfg>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// Processes queued batches until empty, applying `apply` to each latest snapshot.
    fn drain_with(&self, mut apply: impl FnMut(&[AccountCfg])) {
        while let Some(accounts) = self.take_pending() {
            apply(&accounts);
        }
    }
}

/// Submits `accounts` to the single serialized Chrome-profile pairing worker, coalescing rapid
/// config reloads and account saves so the newest selection always wins.
pub fn schedule_chrome_profile_sync(accounts: Vec<AccountCfg>) {
    static QUEUE: std::sync::OnceLock<std::sync::Arc<ChromePairQueue>> = std::sync::OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let q = std::sync::Arc::new(ChromePairQueue::new());
        let worker = std::sync::Arc::clone(&q);
        let _ = std::thread::Builder::new().name("codealong-chrome-pair".into()).spawn(move || loop {
            {
                let mut guard = worker.pending.lock().unwrap_or_else(|e| e.into_inner());
                while guard.is_none() {
                    guard = worker.wake.wait(guard).unwrap_or_else(|e| e.into_inner());
                }
            }
            worker.drain_with(sync_chrome_profiles);
        });
        q
    });
    queue.enqueue(accounts);
}

/// Syncs every account's configured `chrome_profile` to its harness state (e.g. Claude Code's
/// paired Claude in Chrome browser), logging any failure without aborting.
pub fn sync_chrome_profiles(accounts: &[AccountCfg]) {
    for a in accounts {
        if a.chrome_profile.as_deref().map(str::trim).is_none_or(str::is_empty) {
            continue;
        }
        if let Some(ad) = of(a) {
            if let Err(e) = ad.sync_chrome_profile(a) {
                eprintln!("Couldn't pair Chrome profile for {}: {e:#}", a.name);
            }
        }
    }
}

/// The account a session belongs to: from `config.toml`'s `[[accounts]]`, or from a managed
/// integration (`Adapter::managed_accounts`, e.g. `[aside]`).
pub fn account_of<'a>(cfg: &'a Config, s: &Session) -> Option<Cow<'a, AccountCfg>> {
    if let Some(account) = cfg.accounts.iter().find(|a| a.name == s.account) {
        return Some(Cow::Borrowed(account));
    }
    adapter(s.harness).managed_accounts(cfg, &crate::util::home()).into_iter().find(|a| a.name == s.account).map(Cow::Owned)
}

/// A session on the board with its account, for an adapter.
pub fn find<'a>(board: &'a crate::model::Board, cfg: &'a Config, key: &str) -> Result<(&'a Session, Cow<'a, AccountCfg>)> {
    let (_, s) = board.session(key).ok_or_else(|| anyhow::anyhow!("That session isn't on the board any more."))?;
    let account = account_of(cfg, s).ok_or_else(|| anyhow::anyhow!("There's no account named {} in config.toml.", s.account))?;
    Ok((s, account))
}

/// Like `find`, falling back to the on-demand archived session index when `key` is archived.
pub fn find_with<'a>(board: &'a crate::model::Board, archived: &'a crate::archived::ArchivedIndex, cfg: &'a Config, key: &str) -> Result<(&'a Session, Cow<'a, AccountCfg>)> {
    let (_, s) = board.session(key).or_else(|| archived.get(key)).ok_or_else(|| anyhow::anyhow!("That session isn't on the board any more."))?;
    let account = account_of(cfg, s).ok_or_else(|| anyhow::anyhow!("There's no account named {} in config.toml.", s.account))?;
    Ok((s, account))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Status, Surface};

    #[test]
    fn a_background_commands_output_is_read_to_its_very_end() {
        let dir = crate::fixtures::scratch("task-output");
        let path = dir.join("b1.output");
        let account: AccountCfg = serde_json::from_value(serde_json::json!({ "name": "claude", "harness": "claude", "home": dir.to_string_lossy() })).unwrap();
        let session = Session::new(Harness::Claude, "claude", "s1");
        let task = BackgroundTask { id: "b1".into(), command: "npm run dev".into(), output: Some(path.to_string_lossy().into_owned()), ..BackgroundTask::default() };
        let read = || adapter(Harness::Claude).task_output(&Ctx { account: &account }, &session, &task);
        // A progress bar redrawn on one line, with no newline after it yet.
        std::fs::write(&path, "\u{1b}[32mready\u{1b}[0m\n 10%\r 60%").unwrap();
        assert_eq!(read().unwrap(), "ready\n 60%");
        // Past the bytes read, from the first whole line.
        std::fs::write(&path, format!("{}\nlast line", "x".repeat(TASK_OUTPUT_BYTES as usize))).unwrap();
        assert_eq!(read().unwrap(), "last line");
        std::fs::remove_dir_all(dir).unwrap();
        assert!(read().unwrap_err().to_string().starts_with("Its output is gone"));
    }

    #[test]
    fn an_environment_is_a_sessions_only_where_it_names_no_other() {
        let env = |vars: &[(&str, &str)]| vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<HashMap<_, _>>();
        assert!(names_only(&env(&[("CODEX_THREAD_ID", "a"), ("PATH", "/bin")]), Harness::Codex, "a"));
        assert!(!names_only(&env(&[("CODEX_THREAD_ID", "b")]), Harness::Codex, "a"));
        // A command of a Claude Code session a Codex thread started keeps the thread's id too.
        assert!(!names_only(&env(&[("CODEX_THREAD_ID", "a"), ("CLAUDE_CODE_SESSION_ID", "b")]), Harness::Codex, "a"));
        assert!(!names_only(&env(&[]), Harness::Codex, "a"));
    }

    #[test]
    fn stop_finds_the_one_shell_of_the_session_running_the_command() {
        let row = |pid: u32, ppid: u32, command: &str| crate::hygiene::Proc { pid, ppid, age_ms: 0, started: 0, command: command.into() };
        let script = |c: &str| c.strip_prefix("sh -c ").map(String::from);
        let table = [
            row(100, 1, "claude"),
            row(300, 100, "sh -c npm run dev"),
            row(301, 300, "node vite"),
            // Another session's, the same command.
            row(400, 200, "sh -c npm run dev"),
            // A shell under a server its agent started (app-server → shell).
            row(500, 1, "codex app-server"),
            row(510, 500, "sh -c cargo watch"),
            // An agent it started, whose own shell runs a command of the same name.
            row(600, 100, "claude -p review"),
            row(610, 600, "sh -c npm test"),
        ];
        let nobody = |_: u32| false;
        assert_eq!(task_shell(&table, Some(100), "npm run dev", script, nobody).unwrap(), 300);
        // With no process of its own here, the one whose environment names it.
        assert_eq!(task_shell(&table, None, "cargo watch", script, |p| p == 510).unwrap(), 510);
        assert!(task_shell(&table, None, "npm run dev", script, nobody).is_err(), "neither shell is known to be its");
        assert!(task_shell(&table, Some(100), "npm test", script, nobody).is_err(), "its agent's shell isn't its own");
        // Two of its own running the same command: neither is guessed at.
        let twice = [&table[..], &[row(302, 100, "sh -c npm run dev")]].concat();
        assert!(task_shell(&twice, Some(100), "npm run dev", script, nobody).unwrap_err().to_string().starts_with("2 of its processes"));
    }

    #[test]
    fn a_command_is_found_by_its_command_line_as_ps_writes_it() {
        assert!(listed_as("npm run dev -- --port 4321", " npm run dev -- --port 4321 "));
        assert!(!listed_as("npm run dev -- --port 4321 --open", "npm run dev -- --port 4321"), "the whole of it");
        // macOS's ps writes a tab and a newline in octal, a letter beyond ASCII as it is.
        assert!(listed_as("cargo build\\011-q\\012cargo test", "cargo build\t-q\ncargo test"));
        assert!(listed_as("echo café; npm run dev", "echo café; npm run dev"));
        // Never one that only starts the same.
        assert!(!listed_as("cargo build --release", "cargo build\ncargo test"));
        assert!(!listed_as("echo cafeteria; npm run prod", "echo café; npm run dev"));
        assert!(!listed_as("anything", ""));
    }

    #[test]
    fn a_process_environment_names_the_sessions_whose_commands_started_it() {
        let env = |vars: &[(&str, &str)]| vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<HashMap<_, _>>();
        let claude = env(&[("HOME", "/Users/me"), ("CLAUDE_CODE_SESSION_ID", "d6098a2f")]);
        assert_eq!(started_under(&claude), vec![(Harness::Claude, "d6098a2f".to_string())]);
        // A Codex thread's command, as 0.156.1 gives it, under a Claude Code session that started Codex.
        let codex = env(&[("CODEX_THREAD_ID", "01a17ddd"), ("CODEX_SESSION_ID", "01a17ddd"), ("CLAUDE_CODE_SESSION_ID", "d6098a2f")]);
        assert_eq!(started_under(&codex), vec![(Harness::Claude, "d6098a2f".to_string()), (Harness::Codex, "01a17ddd".to_string())]);
        // A terminal of yours names none.
        assert_eq!(started_under(&env(&[("HOME", "/Users/me")])), vec![]);
    }
    use crate::send::{agent_routes, Route};
    use serde_json::json;

    #[test]
    fn an_account_names_its_adapter_by_its_config_string() {
        assert_eq!(named("codex").map(|a| a.harness()), Some(Harness::Codex));
        assert_eq!(named("antigravity").map(|a| a.harness()), Some(Harness::Antigravity));
        // Harness::from_config reads anything unknown as Claude Code; an account's harness
        // doesn't, so nothing is asked of Claude Code's adapter for it.
        assert!(named("gemini").is_none());
    }

    #[test]
    fn a_command_line_is_missing_only_when_the_account_runs_it_and_nothing_finds_it() {
        // Another home than yours: your shell isn't asked, and `found` says.
        let home = Path::new("/Users/someone-else");
        assert_eq!(missing_program("cursor-agent", "cursor-agent", home, || false), Some("cursor-agent"));
        assert_eq!(missing_program("CURSOR_CONFIG_DIR=~/.cw cursor-agent", "cursor-agent", home, || false), Some("cursor-agent"));
        assert_eq!(missing_program("cursor-agent", "cursor-agent", home, || true), None);
        // A wrapper or alias of yours, a path, or a command that sets its own PATH is yours to
        // keep working.
        assert_eq!(missing_program("cursor-work", "cursor-agent", home, || panic!("looked for a wrapper's program")), None);
        assert_eq!(missing_program("/opt/agy/bin/agy", "agy", home, || false), None);
        assert_eq!(missing_program("PATH=/opt/agent/bin:$PATH cursor-agent", "cursor-agent", home, || panic!("looked past the command's own PATH")), None);
        assert_eq!(missing_program("XDG_PATH=/x cursor-agent", "cursor-agent", home, || false), Some("cursor-agent"));
    }

    #[test]
    fn an_account_whose_command_line_is_missing_starts_only_where_it_needs_none() {
        let dir = std::env::temp_dir().join(format!("ca-missing-cli-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let home = dir.as_path();
        let account = |harness: &str, command: Option<&str>| AccountCfg { name: harness.into(), harness: harness.into(), home: home.join(format!(".{harness}")).to_string_lossy().into_owned(), command: command.map(String::from), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        // Cursor's own command, which used to count as installed whatever was there.
        let cursor = account("cursor", Some("cursor-agent"));
        assert_eq!(adapter(Harness::Cursor).missing_cli(&cursor, home), Some("cursor-agent"));
        assert!(crate::start::places_of(&cursor, home).is_err());
        std::fs::create_dir_all(home.join(".local/bin")).unwrap();
        // Windows runs a file by its extension: npm's own commands there are `.cmd`s.
        let cli = home.join(".local").join("bin").join(if crate::os::is_windows() { "cursor-agent.cmd" } else { "cursor-agent" });
        std::fs::write(&cli, "#!/bin/sh\n").unwrap();
        crate::os::files::set_mode(&cli, 0o755).unwrap();
        assert_eq!(adapter(Harness::Cursor).missing_cli(&cursor, home), None);
        assert!(crate::start::places_of(&cursor, home).is_ok());
        // Antigravity's runs `agy` though config.toml gives no command.
        let agy = account("antigravity", None);
        assert_eq!(adapter(Harness::Antigravity).missing_cli(&agy, home), Some("agy"));
        let unavailable = crate::start::places_of(&agy, home).unwrap_err();
        assert!(unavailable.starts_with("agy, Antigravity's command line, isn't on this machine"), "{unavailable}");
        // config.toml isn't wrong for it: a start there is checked against what the harness offers.
        assert!(crate::start::check_start(&AccountCfg { start: Some("terminal".into()), ..agy }, "terminal", home).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_harness_has_its_own_adapter() {
        for h in [Harness::Claude, Harness::Codex, Harness::Opencode, Harness::Antigravity, Harness::Cursor] {
            assert_eq!(adapter(h).harness(), h);
        }
    }

    fn session(harness: Harness, surface: Surface, status: Status, live: bool, pid: Option<u32>) -> Session {
        Session { harness, surface, status, live, pid, title: "Fix the build".into(), cwd: "/tmp".into(), ..Session::new(Harness::Claude, "claude", "abc") }
    }

    /// A command of yours led by `!` goes only where its harness runs it in the session's own
    /// shell: typed into Claude Code's or Codex's terminal, or OpenCode's service; never the Codex
    /// app, a resume, or a terminal whose box would hand the agent the words.
    #[test]
    fn a_command_for_its_shell_goes_only_where_its_harness_runs_one() {
        use crate::send::shell_routes;
        let typed = || vec![Route::Type { pid: 9 }, Route::Resume];
        assert_eq!(shell_routes(adapter(Harness::Claude), typed()), vec![Route::Type { pid: 9 }]);
        assert_eq!(shell_routes(adapter(Harness::Codex), typed()), vec![Route::Type { pid: 9 }]);
        assert!(shell_routes(adapter(Harness::Cursor), typed()).is_empty());
        assert!(shell_routes(adapter(Harness::Antigravity), typed()).is_empty());
        assert!(shell_routes(adapter(Harness::Codex), vec![crate::codex::ipc::InApp.into()]).is_empty());
        let posted = || -> Route { crate::opencode::Posted.into() };
        assert_eq!(shell_routes(adapter(Harness::Opencode), vec![posted()]), vec![posted()]);
    }

    #[test]
    fn agents_reach_claude_code_only_on_its_socket() {
        let peer: Route = crate::claude::peer::Message { socket: "/tmp/cc-socks/42.sock".into(), session_id: "abc".into(), mode: None }.into();
        let s = session(Harness::Claude, Surface::Cli, Status::Working, true, Some(42));
        assert_eq!(agent_routes(&s, vec![Route::Type { pid: 42 }, peer.clone()]).unwrap(), vec![peer.clone()]);
        let daemon: Route = crate::claude::daemon::Background { socket: "/tmp/d/control.sock".into(), key_file: "/h/daemon/control.key".into(), job: "6e07c149".into() }.into();
        assert_eq!(agent_routes(&s, vec![daemon.clone(), peer.clone()]).unwrap(), vec![peer]);
        // Typing into its terminal would read as its user's words.
        let err = agent_routes(&s, vec![Route::Type { pid: 42 }]).unwrap_err();
        assert!(err.to_string().contains("doesn't take messages from other sessions"), "{err}");
        let err = agent_routes(&s, vec![daemon]).unwrap_err();
        assert!(err.to_string().contains("doesn't take messages from other sessions"), "{err}");
        // Other harnesses have no such socket; their terminal or service takes it.
        let codex = session(Harness::Codex, Surface::Cli, Status::Idle, true, Some(9));
        assert_eq!(agent_routes(&codex, vec![Route::Type { pid: 9 }]).unwrap(), vec![Route::Type { pid: 9 }]);
        let app = session(Harness::Codex, Surface::App, Status::Idle, true, None);
        let in_app = || -> Route { crate::codex::ipc::InApp.into() };
        assert_eq!(agent_routes(&app, vec![in_app()]).unwrap(), vec![in_app()]);
        let oc = session(Harness::Opencode, Surface::Cli, Status::Idle, true, Some(7));
        let posted = || -> Route { crate::opencode::Posted.into() };
        assert_eq!(agent_routes(&oc, vec![posted()]).unwrap(), vec![posted()]);
        // A message doesn't start a session again, or wait on someone to send it.
        for (s, route) in [
            (session(Harness::Claude, Surface::Cli, Status::Stopped, false, None), Route::Resume),
            (session(Harness::Claude, Surface::App, Status::Idle, false, None), crate::claude::app::InApp.into()),
            (session(Harness::Codex, Surface::Cli, Status::Stopped, false, None), Route::Resume),
        ] {
            let err = agent_routes(&s, vec![route]).unwrap_err();
            assert!(err.to_string().contains("isn't running"), "{err}");
        }
        let ag = session(Harness::Antigravity, Surface::App, Status::Idle, true, None);
        assert!(agent_routes(&ag, vec![crate::antigravity::OnClipboard.into()]).unwrap_err().to_string().contains("clipboard"));
    }

    #[test]
    fn offers_a_stop_only_while_a_turn_runs_where_codealong_can_reach_it() {
        let hosted = |status, live, stalled: Option<i64>| Session { hosted: true, stalled_since: stalled, ..session(Harness::Claude, Surface::Cli, status, live, None) };
        assert!(stoppable(&hosted(Status::Working, true, None), None));
        // Stuck mid-turn, on a command waiting for input, say.
        assert!(stoppable(&hosted(Status::Needs, true, Some(1)), None));
        assert!(!stoppable(&hosted(Status::Idle, true, None), None));
        assert!(!stoppable(&hosted(Status::Working, false, None), None));
        // A turn that ended with a command left running in the background shows as working, with
        // no turn to stop.
        assert!(!stoppable(&Session { background: Some("gh pr checks --watch".into()), ..hosted(Status::Working, true, None) }, None));

        let home = crate::fixtures::scratch("stoppable");
        let account = |harness: &str| -> AccountCfg { serde_json::from_value(json!({ "name": "a", "harness": harness, "home": home.to_string_lossy() })).unwrap() };
        // The Claude app runs its sessions' turns itself, and takes no stop from outside.
        let app = session(Harness::Claude, Surface::App, Status::Working, true, Some(1));
        assert!(!stoppable(&app, Some(&account("claude"))));
        assert!(!stoppable(&session(Harness::Antigravity, Surface::App, Status::Working, true, None), Some(&account("antigravity"))));
        // A Codex app thread stops through the app's windows, while they're there to ask.
        let thread = session(Harness::Codex, Surface::App, Status::Working, true, None);
        assert!(!stoppable(&thread, Some(&account("codex"))));
        std::fs::create_dir_all(home.join("ipc")).unwrap();
        std::fs::write(home.join("ipc/ipc.sock"), "").unwrap();
        assert!(stoppable(&thread, Some(&account("codex"))));
    }

    #[test]
    fn offers_send_now_only_while_a_turn_runs_where_its_harness_takes_one() {
        let home = crate::fixtures::scratch("steerable");
        let account = |harness: &str| -> AccountCfg { serde_json::from_value(json!({ "name": "a", "harness": harness, "home": home.to_string_lossy() })).unwrap() };
        // The Agent Client Protocol has no way to, and the Claude app takes messages only on its
        // socket, where none goes in sooner.
        let hosted = Session { hosted: true, ..session(Harness::Claude, Surface::Cli, Status::Working, true, None) };
        assert!(!steerable(&hosted, Some(&account("claude"))));
        assert!(!steerable(&session(Harness::Claude, Surface::App, Status::Working, true, Some(1)), Some(&account("claude"))));
        assert!(!steerable(&session(Harness::Antigravity, Surface::Cli, Status::Working, true, Some(1)), Some(&account("antigravity"))));
        // A Codex app thread takes a steer through the app's windows, while they're there to ask,
        // and only while its turn runs.
        let thread = session(Harness::Codex, Surface::App, Status::Working, true, None);
        assert!(!steerable(&thread, Some(&account("codex"))));
        std::fs::create_dir_all(home.join("ipc")).unwrap();
        std::fs::write(home.join("ipc/ipc.sock"), "").unwrap();
        assert!(steerable(&thread, Some(&account("codex"))));
        for status in [Status::Idle, Status::Unread, Status::Needs] {
            assert!(!steerable(&Session { status, ..thread.clone() }, Some(&account("codex"))));
        }
        assert!(!steerable(&Session { live: false, ..thread.clone() }, Some(&account("codex"))));
        assert!(!steerable(&thread, None));
        // A terminal session in no terminal Codealong types into.
        assert!(!steerable(&session(Harness::Codex, Surface::Cli, Status::Working, true, Some(u32::MAX)), Some(&account("codex"))));
        assert!(!steerable(&session(Harness::Claude, Surface::Cli, Status::Working, true, Some(u32::MAX)), Some(&account("claude"))));

        // What's typed after the prompt to send it now: Claude Code's Ctrl+X Ctrl+S; Return
        // already does for Codex's terminal UI.
        assert_eq!(adapter(Harness::Claude).sends_now_with(), Some("\u{18}\u{13}"));
        assert_eq!(adapter(Harness::Codex).sends_now_with(), None);
    }

    #[test]
    fn resumes_with_the_prompt_in_the_environment() {
        let ask = |prompt: &'static str, model: Option<&'static str>, effort: Option<&'static str>| StartAsk { prompt, session_id: "abc", model, effort, worktree: false, images_dir: Path::new("/i"), files_dir: Path::new("/f"), tools: None, name: None };
        let account = AccountCfg { name: "claude2".into(), harness: "claude".into(), home: "~/.claude2".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let claude = Session::new(Harness::Claude, "claude2", "abc");
        let (input, env) = adapter(Harness::Claude).resume(&account, &claude, &ask("-v please", None, None)).unwrap();
        assert_eq!(input, format!("claude2 --resume abc \"${}\"\n", crate::start::PROMPT_VAR));
        assert_eq!(env, vec![(crate::start::PROMPT_VAR.to_string(), " -v please".to_string())]);
        // On another model and effort, or with nothing to say yet: it opens on the conversation.
        let tuned = adapter(Harness::Claude).resume(&account, &claude, &ask("", Some("opus[1m]"), Some("high"))).unwrap();
        assert_eq!(tuned, ("claude2 --model 'opus[1m]' --effort high --resume abc\n".to_string(), Vec::new()));
        let codex = AccountCfg { name: "codex".into(), harness: "codex".into(), home: "~/.codex".into(), command: Some("codex".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let thread = Session::new(Harness::Codex, "codex", "01a0e379");
        let (input, env) = adapter(Harness::Codex).resume(&codex, &thread, &ask("-v please", None, None)).unwrap();
        assert_eq!(input, format!("codex -c check_for_update_on_startup=false resume -- 01a0e379 \"${}\"\n", crate::start::PROMPT_VAR));
        assert_eq!(env, vec![(crate::start::PROMPT_VAR.to_string(), "-v please".to_string())]);
        assert_eq!(adapter(Harness::Codex).resume(&codex, &thread, &ask(" ", None, None)).unwrap(), ("codex -c check_for_update_on_startup=false resume -- 01a0e379\n".to_string(), Vec::new()));
    }

    /// Only Claude Code takes Codealong as a plugin; the others get a copy of its skill.
    #[test]
    fn only_claude_code_takes_the_plugin() {
        for a in all() {
            assert_eq!(a.installs_plugin(), a.harness() == Harness::Claude, "{:?}", a.harness());
        }
    }

    #[test]
    fn names_are_one_line() {
        assert_eq!(session_name("  Fix the\nlogin   redirect\t").unwrap(), "Fix the login redirect");
        assert_eq!(session_name("a\u{200B}b\u{202E}c\u{FEFF}").unwrap(), "a b c");
        assert_eq!(session_name("Ünïcode · “quotes” and `code`").unwrap(), "Ünïcode · “quotes” and `code`");
        assert_eq!(session_name(&"x".repeat(250)).unwrap().chars().count(), 200);
        // Cut at 200, the space before the cut doesn't stay at the end.
        assert_eq!(session_name(&format!("{} y", "x".repeat(199))).unwrap(), "x".repeat(199));
        assert!(session_name(" \n\u{200B} ").is_err());
    }

    /// SQLite takes a WAL database's `-shm` and `-wal` away when its last connection closes, and
    /// a read-only connection can't make them: the database must still open.
    #[test]
    fn reads_a_wal_database_whether_or_not_its_writer_is_there() {
        let dir = crate::fixtures::scratch("wal");
        let path = dir.join("it's a db.db");
        let count = |db: &rusqlite::Connection| db.query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0)).unwrap();
        let writer = rusqlite::Connection::open(&path).unwrap();
        writer.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE t (x); INSERT INTO t VALUES (1);").unwrap();
        // While it's being written, what's still only in the WAL is read too.
        writer.execute_batch("PRAGMA wal_autocheckpoint=0; INSERT INTO t VALUES (2);").unwrap();
        assert_eq!(count(&open_database(&path).unwrap()), 2);
        drop(writer);
        assert!(!dir.join("it's a db.db-shm").exists(), "SQLite took the shared memory file with the last connection");
        assert_eq!(count(&open_database(&path).unwrap()), 2);
        assert!(!dir.join("it's a db.db-shm").exists() && !dir.join("it's a db.db-wal").exists(), "reading it left nothing beside it");
        assert!(open_database(&dir.join("missing.db")).is_none());
    }

    #[test]
    fn chrome_pair_queue_coalesces_rapid_updates_so_latest_wins() {
        let acct = |profile: &str| AccountCfg {
            name: "claude".into(),
            harness: "claude".into(),
            home: "~/.claude".into(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: Some(profile.into()),
            effort: None,
        };
        let q = ChromePairQueue::new();
        // Rapid consecutive updates before the worker drains collapse to the latest selection.
        q.enqueue(vec![acct("Personal")]);
        q.enqueue(vec![acct("Work")]);
        let mut seen = Vec::new();
        q.drain_with(|accounts| {
            seen.push(accounts[0].chrome_profile.clone().unwrap());
            // A newer update arriving while the worker runs is applied next in order.
            if seen.len() == 1 {
                q.enqueue(vec![acct("Staging")]);
                q.enqueue(vec![acct("Dev")]);
            }
        });
        assert_eq!(seen, vec!["Work", "Dev"]);
    }

    #[test]
    fn default_local_sign_in_does_not_call_signed_in() {
        struct Stub;
        impl Adapter for Stub {
            fn harness(&self) -> Harness {
                Harness::Antigravity
            }
            fn spec(&self) -> &'static crate::detect::Spec {
                adapter(Harness::Antigravity).spec()
            }
            fn records(&self, _account: &AccountCfg, _session: &Session) -> Vec<PathBuf> {
                Vec::new()
            }
            fn targets(&self, _session: &Session, _opens: &Opens) -> Vec<Target> {
                Vec::new()
            }
            fn signed_in(&self, _home: &Path) -> (bool, Option<String>) {
                panic!("default local_sign_in must stay free of signed_in / keychain calls");
            }
            fn sign_in_command(&self, _account: &AccountCfg) -> String {
                String::new()
            }
            fn installed(&self, _home: &Path, _on_path: &dyn Fn(&str) -> bool) -> bool {
                false
            }
            fn folder_use(&self, _home: &Path) -> FolderUse {
                FolderUse::default()
            }
            fn reader(&self, _wake: Wake) -> Box<dyn Reader> {
                unreachable!()
            }
        }
        let account = AccountCfg {
            name: "antigravity".into(),
            harness: "antigravity".into(),
            home: "~/.gemini/antigravity".into(),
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
        assert!(Stub.local_sign_in(&account).is_none());
    }
}
