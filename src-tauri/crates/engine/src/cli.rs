//! The `codealong` command, for agents and people: todos, sessions, worktrees, accounts, and
//! which session the caller is. It asks the running app through its socket (server.rs), so
//! answers are the board the windows show and todo changes go through the engine; with the app
//! closed it reads the files itself (`engine::light_snapshot`, `todos::change`).
//!
//! Output is JSON when stdout isn't a terminal or with `--json`, and tables otherwise. Ids take
//! a unique prefix. `--help` on any subcommand is the reference the agent skill points at, so
//! its text is written for an agent reading it cold.
//!
//! This file holds the commands as clap reads them (their help is the reference, so
//! `scripts/skill-reference.sh` after changing one), `main`, the dispatch (`run`), the hook
//! Claude Code and Codex call (`session_hook`) and the few helpers every family reads and prints
//! with. The handlers are in `cli/`, a file for each family of commands:
//!
//! - `client.rs`: `Client`, where answers come from (the server, or the files).
//! - `lookup.rs`: the session or worktree a command's words name.
//! - `whoami.rs`: which session runs the command (`find_me`), and `whoami`.
//! - `team.rs`: read-only `sessions team` search, `session share`, and `team ask`.
//! - `session.rs`: `sessions`, `session`. `pr.rs`: `pr`. `worktree.rs`: `worktrees`, `worktree`,
//!   `preview`, `reuse`. `todo.rs`: `todo`. `board_cmd.rs`: `board`, `canvas`.
//! - `start_cmd.rs`: `start`. `schedule.rs`: `schedule`, `orchestrator`. `bot.rs`: `bot`.
//!   `dashboard_cmd.rs`: `dashboard`. `exp.rs`: `exp`. `browser.rs`: `browser`. `mcp.rs`:
//!   the bot MCP server (`mcp`). `terminal.rs`: `terminal`, with `attach.rs` for
//!   `terminal attach`. `listen.rs`: `listen`.
//! - `present.rs`: `present`.
//! - `account.rs`: `accounts`, `account check`, `mcp`. `analytics.rs`: `tokens`, `analytics`.
//!   `devices.rs`: `devices`. `changes.rs`: `changes`. `hygiene.rs`: `hygiene`. `setup.rs`:
//!   `status`, `server`, `config`, `install`. `project.rs`: `project icon`.
//!
//! A family's file gets everything here with `use super::*`, and what another file needs of it
//! is `pub(super)` there and named here (`use self::<family>::*`), so one family calls another's
//! functions as if they were written here. A new command is a variant here with its help, a line
//! in `run` and a handler in its family's file. A file can't take the name of an engine module
//! this one names bare (`boards::`, `start::`): hence `board_cmd` and `start_cmd`.

mod account;
mod analytics;
mod archive;
mod attach;
mod board_cmd;
mod dashboard_cmd;
mod bot;
mod browser;
mod changes;
mod client;
mod devices;
mod exp;
mod handovers;
mod hygiene;
mod listen;
mod lookup;
mod mcp;
mod pr;
mod present;
mod project;
mod schedule;
mod session;
mod setup;
mod start_cmd;
mod team;
mod terminal;
mod todo;
mod whoami;
mod worktree;

use std::io::Read;

use anyhow::{anyhow, bail, Context, Result};
use clap::{ArgAction, Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use serde::Serialize;
use serde_json::Value;

use crate::actions::params;
use crate::api;
use crate::attachments;
use crate::boards;
use crate::insights;
use crate::model::Status;
use crate::start;
use crate::util::{expand, now_ms};

use self::account::*;
use self::analytics::*;
use self::archive::*;
use self::board_cmd::*;
use self::dashboard_cmd::*;
use self::bot::*;
use self::browser::*;
use self::changes::*;
use self::client::*;
use self::devices::*;
use self::exp::*;
use self::hygiene::*;
use self::listen::*;
use self::lookup::*;
use self::pr::*;
use self::project::*;
use self::schedule::*;
use self::session::*;
use self::setup::*;
use self::start_cmd::*;
use self::terminal::*;
use self::todo::*;
use self::whoami::*;
use self::worktree::*;

const ABOUT: &str = "Codealong from the command line: the todo list, every agent session on this machine, the worktrees they run in, and the accounts they run on.";
const LONG_ABOUT: &str = "Codealong from the command line: the todo list, every agent session on this machine, the worktrees they run in, and the accounts they run on.

Answers come from Codealong's server, which runs the engine whether or not the app is open, and todo changes go through it. A command starts the server when it isn't running (`codealong server`). Where it can't be started (an agent's sandbox may not let a command start it), the files are read directly and sessions show without git status or PRs.

Output is JSON when stdout isn't a terminal (so always, from an agent) or with --json. Times are epoch milliseconds. Ids take a unique prefix. A session is named by its key (claude:claude2:<uuid>) or its id; `me` means the session running this command (see whoami). A worktree is named by its path; `.` means the one the current folder is in.

A session or a todo named in what Codealong shows (a reply, a message to another session) is written as a link to it, with its title, every time: `[title](codealong://session/<key>)`, `[title](codealong://todo/<id>)`. Codealong draws it as what it names, as it stands now, and a click shows it. Leave links out of what leaves Codealong (a commit, a PR, another service), where they open nothing. A command that takes a key or an id takes its link too.";

#[derive(Parser, Debug)]
#[command(name = "codealong", version = crate::APP_VERSION, about = ABOUT, long_about = LONG_ABOUT, max_term_width = 100)]
pub struct Cli {
    /// JSON output. The default when stdout isn't a terminal.
    #[arg(long, global = true, conflicts_with = "table")]
    json: bool,
    /// Tables, even when piped.
    #[arg(long, global = true)]
    table: bool,
    /// Say on stderr whether Codealong's server or the files answered.
    #[arg(long, global = true)]
    verbose: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// Whether Codealong's server is running, any active board notices, whether the app is open, and where the data lives.
    Status,
    /// Codealong's server: the process that runs the engine, the sessions Codealong runs itself, your other devices, the schedules and the automatic reviews, whether or not the app is open, so quitting the app leaves them going. The app is a view of it. launchd runs it (`codealong serve`, with its output in Codealong's logs folder as server.log); a command starts it when it isn't running, and so does the app as it opens.
    Server {
        #[command(subcommand)]
        cmd: ServerCmd,
    },
    /// The configured accounts: harness, sign-in, with --usage how much of each plan limit is used, with --groups the configured routing groups (`--account <group>`), with --boundaries the configured boundaries (`[[boundaries]]`), and with --devices the accounts on your other Macs.
    Accounts {
        /// Read plan usage: from Codealong's server when it runs, else one call per Claude account. Don't loop it; the usage endpoint rate-limits.
        #[arg(long)]
        usage: bool,
        /// List the configured routing groups (`[[routing.groups]]`): strategy, members, boundary (if all members are in one), which projects default to each, and what each group would pick now.
        #[arg(long)]
        groups: bool,
        /// List the configured boundaries (`[[boundaries]]`): accounts, commercial-plan rule, decision model, and emblem policy.
        #[arg(long, conflicts_with_all = ["usage", "groups", "devices"])]
        boundaries: bool,
        /// List the accounts on your other Macs (Settings › Devices) instead, as they last said: each Mac's name for it, its harness and plan, whether it's signed in there, and who as where its harness says. Each Mac signs in for itself; an account is the same subscription as one here when it's signed in as the same person in the same organization.
        #[arg(long, conflicts_with_all = ["usage", "groups", "boundaries"])]
        devices: bool,
    },
    /// One account: which subscription the session running this command is signed in to (`check`), for a repository's guard hook or a script deciding what the agent may reach.
    Account {
        #[command(subcommand)]
        cmd: AccountCmd,
    },
    /// The services the accounts' agents reach through MCP servers and connectors (claude.ai's connectors, ChatGPT's apps, the servers an account's settings and plugins add), each once, with the accounts a session can start on that reach it, the one Auto would start first, and the model it would start it on when that isn't the account's default (`model`). A session reaches only its own account's: for a service yours doesn't, start a helper on an account that does (`codealong start --helper --account <account>`, with `--model <model>` when one is named) and have it answer in a few lines. Codealong's server reads them at launch and every hour; an account it hasn't read yet is read here.
    Mcp {
        /// Only the services with this in their names (`slack`, `drive`), with their tools.
        service: Option<String>,
        /// Every service's tools too, where its harness lists them without starting it.
        #[arg(long)]
        tools: bool,
    },
    /// What sessions on this machine used and cost, from the app's token ledger: tokens, what they'd cost at API prices, and what was paid (each account's plan, its `monthly` in config.toml, a day's share at a time; Claude's extra usage; and accounts that pay by the token). Rows by account, model, folder, session or day; JSON has them all.
    Tokens {
        /// How many days back, today included.
        #[arg(long, default_value_t = 30)]
        days: u32,
        /// One account's alone.
        #[arg(long)]
        account: Option<String>,
        /// What the table's rows are. `began` (how each session began) and `turn` (who began the turn each call was made in) have rows once `[experimental] analytics` is on.
        #[arg(long, value_enum, default_value_t = TokensBy::Account)]
        by: TokensBy,
    },
    /// Your part in the work, an experiment (`[experimental] analytics`, Settings › Experimental): what came in to your sessions and who from (you; Delegated, another session's agent; Automation, Codealong by itself; the session itself), what your prompts did with what the agent had said (set out new work, agreed, steered, redirected, asked), how sessions began, and how the ones you marked done stood (finished, or left asking you something, not landed…). The Analytics window's Your part and Sessions show the same; JSON has it all. `prompts` lists prompts of yours nothing has read yet, and `tag` says what one did.
    Analytics(AnalyticsArgs),
    /// Experiments (`[experimental] experiments`, Settings › Experimental): run pinned agent combinations side-by-side on the same task and base commit, optionally with a local reviewer, a mechanical gate command, and one blind judge or a panel of them, ranking the results or comparing them in pairs.
    Exp {
        #[command(subcommand)]
        cmd: ExpCmd,
    },
    /// Archive scrubbed coding-agent transcripts and lightweight git workspace deltas per project to GCS, S3/R2, or a local folder (`[transcript_archive]` and `[[projects]] archive` in config.toml).
    Archive {
        #[command(subcommand)]
        cmd: ArchiveCmd,
    },
    /// Which session runs this command, its worktree, the other agents running in that worktree now (`others`: none means no other agent shares the checkout, however many sessions worked there before), and its open todos: the ones linked to the session, then the worktree's when no other agent is running there (in a checkout several agents share, those are the others' work), and the rest of the worktree's project (`projectFolders`: the main checkout of each of its other repos, and its folders), the most recently active first. Run it first.
    Whoami {
        /// Plain text for a session-start hook, even when piped: a few lines when a session, a todo or the rest of its project is found, nothing otherwise.
        #[arg(long)]
        context: bool,
    },
    /// Todos: work meant for an agent. Each has a title, a description, labels, a status (todo, in-progress, done) and the worktrees and sessions that took it on. The app lists open ones under In progress, In review, Ready and Waiting.
    Todo {
        #[command(subcommand)]
        cmd: TodoCmd,
    },
    /// Schedules: a session Codealong starts, or a message it sends a session, at times (`weekdays 9:00`, `every 2h`), when a command it runs every so often prints something new (a watch), when something happens on the board (a PR merges, a PR's checks fail, a todo is ready), or when fired from a script (`schedule fire`). Codealong's server runs them, and the app lists them in its Schedules view with each one's runs. What's watched costs no usage: an agent runs only once something happens.
    Schedule {
        #[command(subcommand)]
        cmd: ScheduleCmd,
    },
    /// Bots: an agent Codealong keeps going for your user under a name of its own (`bot:security`), with a standing prompt (who it is, what it looks after and how), notes it keeps between its sessions, and the schedules that wake it (`schedule add --to-bot`). It has one session at a time: what's sent to it goes to that session (once its turn ends, if it's busy), compacted as it fills by default, and once its context has grown past 300k tokens or it's started afresh (or after `--fresh-after`, when set), the next message starts another, which goes on from its notes and is told of the one before. Its earlier sessions are archived, listed under it in the app; helpers an earlier one started report to the one it has now. A session of a bot's may start helpers and message sessions where its bot lets it, never reviews, archives or removes worktrees, and merges a PR only on its user's say-so. Ask with plain choices, then recheck reviews and required checks and merge only the commit asked about (`gh pr merge --match-head-commit <sha>` with the repo's method, never `--auto` or `--admin`). For a merge queue use the ask's `merge` option instead to queue just that commit. `session send bot:<slug>` writes to one, as `bot send` does.
    Bot {
        #[command(subcommand)]
        cmd: BotCmd,
    },
    /// Orchestrators: a bot that keeps watch over your sessions for you (`bot:orchestrator` or `bot:<project>-orchestrator` when that name is free; `orchestrator list` gives each one's), one for a project and one for All projects (every project without one of its own, and the sessions in none). A schedule wakes it when something it keeps watch over needs a look (a session newly waiting on you, a PR approved, sent back or failing its checks where no session of its own is told, two agents in one worktree), and it reads it, tags it and suggests replies, as the codealong skill's references/orchestrate.md says; nothing runs while nothing changes. Its session is quiet unless it asks you something, compacted as it fills by default with its notes kept between sessions (past 300k tokens of context, the next look starts another from them), and shown in the Bots band at the top of its project's Sessions. `orchestrator list` names its bot and its schedule: `bot show` has the bot, and `schedule show` the schedule that wakes it, with its runs.
    Orchestrator {
        #[command(subcommand)]
        cmd: OrchestratorCmd,
    },
    /// Sessions on the board: every agent, live or not, with its status and where it works. Lists by default. `find` searches. Use --devices to include your other machines. `cpu` is how many cores a session and everything it runs use, over the last minute, left out where that's next to none: with this machine strained, the highest say whose work it is. Use `sessions team` for teammates’ shared activity.
    Sessions(SessionsArgs),
    /// One session: in full (`show`: status, excerpt, folder, branch, PR, how to resume it, and where its own records are), its conversation (`transcript`), replies suggested for its user to send with a click (`suggest`), in the Codealong app (`open`), a message to it where it runs (`send`), what it waits on its user for (`pending`) and denying it (`answer`), stopping its turn (`stop`), naming it (`rename`) and forking it into the background (`fork`). A session on another of your machines is named by its key as `sessions --devices` lists it (`@<short>:…`) or by its id, and what's asked of it is asked of that machine, as Codealong's windows ask it; a message to it, or marking it done, isn't the command's to do there.
    Session {
        #[command(subcommand)]
        cmd: SessionCmd,
    },
    /// Worktrees the board knows: each with its branch, PR, status, and the agents running in it now (`agents`: sessions a process has open, or that are working or waiting on you; `working`: those working or waiting on you). `sessions` counts every session that worked there, running or not: it's history, not who's there. `cleanup` says whether it can be removed with nothing in it lost (`ok`), or why it stays (`why`); `codealong worktree remove` removes it. `improve` marks the one Improve Codealong starts its sessions in: a checkout of Codealong's own source.
    Worktrees(WorktreesArgs),
    /// One worktree: removing it (`remove`) once its work is done.
    Worktree {
        #[command(subcommand)]
        cmd: WorktreeCmd,
    },
    /// A PR and the sessions that worked on it, and linking a session to a PR by hand. A session is linked by itself when its records show it made, edited or commented on the PR (`gh pr create` and the like), or when it worked in a worktree on the PR's branch while the PR was open.
    Pr {
        #[command(subcommand)]
        cmd: PrCmd,
    },
    /// The people you share a project with (Team). `sessions team` lists what they share, and `session share` points one to a session.
    Team {
        #[command(subcommand)]
        cmd: TeamCmd,
    },
    /// A worktree's app, to open in the browser: the URL set for it, the Chrome profile it opens in, and whether a server in its folder serves it now. Set the URL when you know where the worktree's app opens (you started its dev server, or the repo's instructions say where it's served): the worktree's row in the app links to it and shows whether it's running.
    Preview {
        #[command(subcommand)]
        cmd: PreviewCmd,
    },
    /// Whether a worktree is reusable: it takes one piece of work after another, where others are kept for one piece of work each. New work in a repo starts in its reusable worktrees, from the quick panel and its suggestions alike. A main checkout is reusable unless marked otherwise; other worktrees are reusable when marked. The app's worktree menu has the same switch (Reuse for new work).
    Reuse {
        #[command(subcommand)]
        cmd: ReuseCmd,
    },
    /// Start a session for a todo (or several, on one prompt) or on a prompt, the way the app's New session does, and link it to the todos.
    Start(StartArgs),
    /// Chrome for agents: an MCP server a harness runs that drives Chrome through Chrome DevTools MCP, and shows the pages each session drove on its card.
    Browser {
        #[command(subcommand)]
        cmd: BrowserCmd,
    },
    /// Projects on this computer. Choose a project icon or draw a new one.
    Project {
        #[command(subcommand)]
        cmd: ProjectCmd,
    },
    /// Codealong's own settings (config.toml): show them as the app reads them, and check a file before or after editing it. Change settings by editing the file; the app watches it.
    Config {
        #[command(subcommand)]
        cmd: ConfigCmd,
    },
    /// Put the command on PATH, Codealong's plugin in each Claude Code account (the skill, the command for its Bash tool, and the hooks that let Codealong answer its permission prompts and questions) and the skill in each other account's skills folder (with a hook in a Codex account that hands Codealong its approval prompts), and the adapters Codealong runs sessions through.
    Install(InstallArgs),
    /// Your other devices (Settings › Devices): this device, the devices it's linked with, your devices on your tailnet that could be, and devices asking to link. Linking is how devices see each other's sessions; needs Devices on.
    Devices {
        #[command(subcommand)]
        cmd: Option<DevicesCmd>,
    },
    /// Run a command in a terminal of your user's, as them, once they allow it: in Codealong's own terminal drawer by default (`[apps] run_in = "codealong"`), or a new tab of their terminal beside your session's, in their own shell (its settings, PATH and sign-ins, outside any sandbox), where they can watch it and type into it, and what it prints comes back to you. For what your own shell can't or shouldn't do: a sign-in that opens a browser or asks for a password (gcloud auth login, aws sso login, gh auth refresh), a command that needs their identity rather than yours, a dev server or watcher they should see. They're asked in Codealong every time, exactly the command you give, and the app opens to ask them when it isn't open. Needs a session Codealong lists running this.
    Terminal {
        #[command(subcommand)]
        cmd: TerminalCmd,
    },
    /// Put files and folders in front of your user: images, films, recordings, documents, pages, code or whole folders you made for them to look at. They show in your session's conversation where you ran this, with what you say of them (--caption), images and players in place and a folder to look through, and stay on the session's list of files; from any of their machines, wherever this one's files are. Use it when you've made something to be looked at, once it's finished, rather than only writing its path (a path in your reply opens too, but isn't listed). It works in every harness; where yours has its own way to hand over a file (Claude Code's SendUserFile, an Antigravity artifact), that shows the same. A relative path is taken from the folder this runs in, and each has to be there. `warnings` says when one is in a folder macOS protects (Desktop, Documents, Downloads, a removable volume), which your user has to click to show.
    Present(PresentArgs),
    /// What changed since an earlier look, for an agent that keeps watch over every session on a loop (an orchestrator: the skill's references/orchestrate.md). Sessions that started (`new`), began a turn (`working`), wait on their user (`waiting`: a call to allow, a question, an error), ended a turn (`finished`) or stopped (`stopped`), a turn that another session's message, Codealong's, a background command's report or a scheduled wakeup began among them, each with its worktree, PRs, todos and `lastPromptAt` (when its user last prompted it, for `session suggest` and `session tag`; a message from another session or from Codealong doesn't move it), and for the first --texts of them, waiting ones first, what began its latest turn and its reply: `prompt` is its user's latest prompt, or a message sent after it, whose sender `promptFrom` names (`agent` for another session, `codealong` for Codealong's own); PRs in your repos opened, out of draft, approved, sent back, merged or closed, or asking your review (`prs`, null when they can't be read); todos added, started, done, reopened, set waiting, archived or unarchived; worktrees a second agent started working in (`shared`; not an app's chats, which are listed together for having no folder of yours); teammates' shared sessions that are new or turned to other work (`teammates`, as `sessions team` lists them, null when they can't be read), with `overlaps` where one names the same branch or issue as a session of yours. Headless runs (`claude -p`, `codex exec`, which a script or an agent started and reads itself) aren't sessions there, nor a second agent: they're counted by the worktree they ran in (`headless`). With them, every session that waits on you now (`waiting`, as `sessions --waiting` lists them), each saying whether it has suggested replies or a tag, why Codealong took away ones it had (`untagged`, `unsuggested`: it was sent a prompt, or a turn of its started, since), and `helper` when it works for another agent or a PR (`start --helper`, an automatic review), whose reply is that agent's or PR's to read, not a question for you; and every non-bot, non-helper idle or stopped session quiet for at least 12 hours (`idle`, oldest idle first, with its worktree, `unsaved`, PRs, todos, `idleSince`, `lastPromptAt`, tags, suggestions, and latest turn text within `--texts`). It prints a `cursor`: give it to --since next time, and what changed is told by difference from what this look saw, so a busy app or a GitHub error never makes a session or a PR look new. What it couldn't read is said in `notes`, and told once it can be. Without --since, or with a duration, it goes by times alone, which can't tell a review's change. The session running it is left out.
    Changes(ChangesArgs),
    /// Processes left over from old sessions, and this machine's load, memory and swap, for keeping a machine with many agents usable. It lists: the processes of sessions quiet for --after (an agent's own process and what it runs; not one working or waiting on you, unless it's archived), older copies of a background job's attach client (`claude attach <job>` in a second tab), a harness's background processes left with no parent, dev servers and watchers in a linked worktree no session has been active in for --after (never a repo's main checkout), and what an archived session quiet for --after left running on its own (`scratch`: its parent has gone, it runs a file in that session's own scratch folder, and its environment names that session; not one listening on a port, nor an app, which someone may be using). A quiet session's process is kept while it waits on a wakeup it scheduled itself that its process alone would fire (Claude Code's `ScheduleWakeup` or `CronCreate`: a loop's next tick, a check in two days), and listed under `kept` with when (`wakesAt`). With --kill it ends those, each with its child processes: it checks again that each process runs the same command first, stops a background job through its harness as Close does and asks the rest to end (SIGTERM), kills what's left after a while (SIGKILL), sweeps once more for dev processes that came back in the worktrees it cleared, and logs each to --log. A session whose process ended keeps its conversation and resumes as usual. It judges nothing, and kills nothing, when Codealong's server doesn't answer or is still reading after a start: without its board, every session would look old.
    Hygiene(HygieneArgs),
    /// Boards, the app's Kanban and Canvas: named sets of work in a project, each shown as Kanban (todos and sessions in columns) or as Canvas (the work laid out in space, in frames). A project has the boards made in it and no others: none until one's made, for a release, a fix, an investigation, or with --everything one that holds everything in the project. A board holds what its rule takes in (labels, stages, statuses, repos, accounts, how recent, words) and what's added by hand, less what's taken off, so add the session you're in to your user's board for the work you're on (`board add <board> --session me`). Name a board by its id or its name: a name in the project of the folder you're in or --project, or one only one project has. `list`, `new`, `add`, `remove`, `rule`, `set`, `rename`, `delete`, `pin` and `unpin` work with or without the app; `show`, `move`, `arrange` and `open` need the app open, since its main window works boards out. Boards are an experiment, off until your user turns them on in Settings › Experimental (`[experimental] boards = true` in config.toml); until then every board command says so and does nothing.
    Board {
        #[command(subcommand)]
        cmd: BoardCmd,
    },
    /// Dashboards, the app's Dashboards view: named pages in a project that sessions, schedules and people keep up to date for your user to read. A dashboard is a list of sections, each of one kind: headline numbers (`stat`), items such as obligations, vulnerabilities or findings, a feed of what happened (`log`), a note in Markdown, the sessions on one of the project's boards (live), or a page you draw yourself in a sandboxed frame (custom). `put` writes a section whole from JSON; `codealong dashboard schema` says what each kind holds. Any session may write any section: each keeps who wrote it and when, and its last 5 versions (`history`, `undo`), and a write over another writer's section says whose it replaced. Only `new` makes a dashboard, so make one only once your user wants it. A dashboard's keeper (a bot or a schedule) is what its Refresh wakes or runs. Name a dashboard by its id or its name: a name in the project of the folder you're in or --project, or one only one project has. Dashboards are an experiment, off until your user turns them on in Settings › Experimental (`[experimental] dashboards = true` in config.toml); until then every dashboard command says so and does nothing.
    Dashboard {
        #[command(subcommand)]
        cmd: DashboardCmd,
    },
    /// Listenings: a session that listens to a meeting. Codealong hears it on this Mac (the microphone, what the Mac plays, or only some apps), writes what's said to a transcript, a line for each thing said (`You` for the microphone, `Them` for what the Mac plays), and every so often tells the session which lines are new, as data rather than instructions; the session keeps notes of it or coaches its user through it. No audio is kept. Starting one through the microphone or the Mac's audio is its user's to do, in Codealong's windows (a session's menu, Listen…): the command lists them (`list`), ends one (`stop`), says what this Mac can hear with (`status`), and has a session hear a recording (`start --file`). Voice is an experiment, off until your user turns it on in Settings › Experimental (`[experimental] voice = true` in config.toml); until then every listen command says so and does nothing.
    Listen {
        #[command(subcommand)]
        cmd: ListenCmd,
    },
    /// `board show --as canvas` and `board arrange` on the one board a project has, by the names they had before boards.
    #[command(hide = true)]
    Canvas {
        #[command(subcommand)]
        cmd: CanvasCmd,
    },
    /// The reference for the skill: every subcommand's help, as Markdown.
    #[command(hide = true)]
    Reference,
}

#[derive(Args, Debug)]
struct SessionFilter {
    /// Only this account (claude, claude2, codex, opencode, antigravity, cursor).
    #[arg(long)]
    account: Option<String>,
    /// Only this status: needs (waiting on you), error, working, unread (its turn ended, not seen), idle, stopped.
    #[arg(long, conflicts_with = "waiting")]
    status: Option<String>,
    /// Only the sessions that wait on you, as Codealong's queue has them: needs, error and unread, less the snoozed ones.
    #[arg(long)]
    waiting: bool,
    /// Only the sessions whose work is finished, with nothing left for their user (`finished` on each, with `why`): a PR of its merged, a todo of its done or its own status line says so (`sure`), or only the read of its last reply does (it looks finished). Never one whose reply may ask something, hands its user a next step or waits on what it started, one with an open PR or an open todo, or one whose own worktree holds uncommitted or unpushed work. With --waiting, the ones still in Your turn, which Codealong lists after the turns that want something: the ones to read last, and to file with Mark as done.
    #[arg(long)]
    finished: bool,
    /// Only this project.
    #[arg(long)]
    project: Option<String>,
    /// Only sessions in this worktree (a path, or `.`).
    #[arg(long)]
    worktree: Option<String>,
    /// Only sessions with a running process.
    #[arg(long)]
    live: bool,
    /// Only sessions with this label (by name, any case), as `session label` puts one on. Repeatable: those with any of them.
    #[arg(long = "label", value_name = "NAME")]
    labels: Vec<String>,
    /// Your other machines' sessions too, as Codealong's windows show them beside this machine's: each key starts with `@<short>:`, the machine's short id (`devices` lists them), and a session command given one asks that machine. One that's away shows as it was last seen.
    #[arg(long)]
    devices: bool,
    /// Active within this long: 90m, 24h, 3d, 7d (the default), or all.
    #[arg(long, default_value = "7d")]
    since: String,
    /// Archived ones too.
    #[arg(long)]
    archived: bool,
    /// Headless runs too: `claude -p` and `codex exec` runs that a script or an agent started and reads itself (`headless` on each), often hundreds at a time.
    #[arg(long)]
    headless: bool,
    /// At most this many, most recently prompted first.
    #[arg(long, default_value_t = 50)]
    limit: usize,
}

#[derive(Args, Debug)]
#[command(args_conflicts_with_subcommands = false)]
struct SessionsArgs {
    #[command(subcommand)]
    cmd: Option<SessionsCmd>,
    #[command(flatten)]
    filter: SessionFilter,
}

#[derive(Subcommand, Debug)]
enum SessionsCmd {
    /// Check for overlapping work in teammates’ published sessions. Match all words across shared titles, people, projects, repos, branches and PR numbers. Read-only, newest activity first. An offline result is the last shared state. An empty list does not rule out private or unavailable work. Never searches conversation text.
    Team(team::TeamArgs),
    /// Sessions whose title, name, excerpt, account, worktree, branch or PR contains the words (all of them, any case), or whose prompts and replies do, for sessions active in the last `[search] days`. The session running it is left out: for whether another session covers something. A session whose title or name is the words comes first, then those whose title or name has them, then those whose row does, then those that only mention them; within each, as `sessions` orders them.
    Find {
        query: Vec<String>,
        #[command(flatten)]
        filter: SessionFilter,
    },
    /// Close the sessions that sat idle and want nothing from you: idle or unread, quiet for --after, nothing left running in the background, and a last reply that asks nothing (the decision model's read with `[decisions] sessions` on, else no question mark at its end). A session in a Ghostty, iTerm2, Terminal, Rex, tmux or Codealong terminal closes with its tab or pane, which closes only when every session in it qualifies; a Claude Code background job is stopped. Its agent's process ends; the conversation stays and resumes as usual. With --archive each is also marked seen and archived, as Mark as done does (Done, the worktree made for it kept a few days), and the ones Codealong can't close (in the Claude, Codex, Antigravity or Cursor apps, or run by Codealong through an agent that can't close one session and release its lock, such as a custom Codex `acp` command) are archived only. A session Codealong runs whose agent can (Claude Code's, Antigravity's, or Codealong's managed Codex adapter) has that session closed in its agent, and the next message picks it up again. Lists what it would do with --dry-run; run that first.
    CloseIdle {
        /// How long a session has been quiet: 90m, 24h, 3d, 1w.
        #[arg(long, default_value = "24h")]
        after: String,
        /// Archive them too, and archive the ones that can't be closed.
        #[arg(long)]
        archive: bool,
        /// Only say what would close and what stays open, and why.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand, Debug)]
enum SessionCmd {
    /// One session in full.
    Show { key: String },
    /// Show a session in the Codealong app: its window comes forward on the session's row in Sessions, with its conversation in the panel beside it, as Open in main window does in the floating bar. Nothing is opened where the session runs (its terminal, the Claude or Codex app). The app opens on it when it isn't open.
    Open {
        /// The session: its key, its id, a unique start of its id, or `me`.
        key: String,
    },
    /// Point a teammate to an already shared local session by direct message. Preview first, then pass --send with its confirmation to queue the link. Requires permission in Team settings > Sharing. Never changes access or sends files.
    Share(team::ShareArgs),
    /// Send a message to another session where it runs, on any account or harness. It's never your user's word: the message starts by saying it's from another agent and not the user, which session sent it, how to answer (`codealong session send <sender's key> "…"`) and the link that names that session to its user, so an answer arrives in your session as a new message. To give a helper of yours your user's own go-ahead, pass on what they wrote you with `--yours`, which goes as theirs. Claude Code sessions get it on their socket for messages between sessions; one that skips permission prompts takes it at once from a session that skips them too, along a helper/parent link, or from a Codealong PR review, and otherwise asks its user first (a Claude app session can't, so nothing is sent). Codex sessions get it as a prompt, typed into their terminal or sent to the Codex app, and one taking a turn there reads it at its next step, as a Claude Code session does. OpenCode sessions get it posted to their service, and sessions Codealong runs get it from Codealong, queued while they work and put into a turn still running once it has waited five minutes, where their agent takes that. Antigravity's command line (`agy`) and Cursor's command line (`cursor-agent`) get it typed into their terminal (`agy` holds one that comes while it works until its turn ends under its `Queued Messages` setting). One waiting on its user to answer a prompt gets it once they have: Codealong holds it until then, in the order sent, for up to a day, the answer says it's held (don't send it again), and your session is told if it can't be sent. Nothing is sent to a conversation in the Antigravity or Cursor apps, which take no prompts from outside. One that isn't running (`status` stopped, `live` false) Codealong resumes out of sight with the message, telling it it had stopped, and the answer says so: it takes a while to start, and spends its account's usage. Its user can turn that off (`[sessions] resume_for_any_session`), and with only `resume_for_sessions_it_started` on it's done just for the session that started yours and the ones yours started (`codealong start`), or for a bot's own session whose user lets it wake sessions (`bot edit --may-wake`, which also has sessions that skip permission prompts take its messages without asking). When automatic resuming is off (or the target skips permission prompts where your session doesn't), Codealong's server holds the message for up to a day and puts a Resume & send confirmation on the target session for its user to approve or decline (the answer says it's held; don't send it again). A helper your session marked done (`session done`) comes back from Done for its message, with its conversation and worktree, while those are kept. One its user marked done or archived never is, nor is it held. From a session in a boundary (`[[boundaries]]`), a message to one outside it is held for your user to read and let out; to one on another machine only where the boundary says `send_to_machines`, else it's turned down. You're told what came of it: don't send it again.
    Send(SendArgs),
    /// What a session waits on its user for, when Codealong can see it (`pending`): the tool call it asks to run (`id`, which `session answer` names; `label`, the call in a line; `input`, all of it; `cannot`, why Codealong can't answer it, when it can't) or the questions it asks (`questions`); null when it waits on nothing Codealong can see (Codex CLI approvals show when Codealong's permission hook is installed).
    Pending {
        /// The session: its key, its id, a unique start of its id, or `me`.
        key: String,
    },
    /// Deny the tool call a session waits on its user to allow, by the id `session pending` shows, if it's still the one waiting: Claude Code, Codex and Antigravity end the turn, an OpenCode session is told no, and Cursor skips the call. Only `deny`: letting a call through, or answering the questions a session asks, is its user's to do, in Codealong or where the session runs.
    Answer(AnswerArgs),
    /// Stop the turn a session is taking, as its Stop in Codealong does: the conversation stays, and the session waits for its next message. A command it had handed to the background may keep running. A Claude app, Cursor, or non-hosted Antigravity session can't be stopped from outside; the error says so.
    Stop {
        /// The session: its key, its id, a unique start of its id, or `me`.
        key: String,
    },
    /// Mark a session done, as Mark as done in Codealong does, from inside a session, which may mark only its own and the ones it started. `me`: once this turn finishes cleanly (no questions, next steps, errors, or uncommitted/unpushed worktree changes), this session closes, is marked seen, and moves to Done (its worktree kept a few days, as `[sessions] keep_done_worktrees` says, before Codealong removes it where nothing in it would be lost). If there is follow-up work or something doesn't close cleanly, it stays open in Your turn for its user to see. Pass `--keep-unread` to close its terminal while leaving its last reply unread in Your turn for its user to read and mark done. A prompt or message that comes to it before then calls that off. A session this one started with `codealong start`: it ends now and is marked seen and archived, and Codealong's main window says which session did it, with an Undo. Either is Done while its worktree is kept, and news on its PR brings it back meanwhile; then it's Archived (`session archive` cleans up at once). Where a session is archived, its helpers whose work isn't over (at work, or waiting on its user) are made its user's own sessions rather than ended. Never a session that's working, waiting on its user, or on another machine; any other session is its user's to mark done, in Codealong.
    Done {
        /// The session: `me`, or one this session started (its key, its id, or a unique start of its id).
        key: String,
        /// Backwards-compatible alias for the default on `me` (marking seen and Done once this turn finishes cleanly).
        #[arg(long, hide = true)]
        archive: bool,
        /// For `me`: close this session's terminal once this turn ends, while leaving its last reply unread in Your turn for its user to read and mark done.
        #[arg(long)]
        keep_unread: bool,
    },
    /// Archive one or more idle or stopped sessions on this machine (or bring them back with --unarchive), as Archive in Codealong does: each ends (its terminal closes, or its background job stops), the worktree made for it is removed at once unless something in it would be lost (said with why), and its job's record goes at the next cleanup, so it's Archived rather than Done (`session done` keeps the worktree a few days, for a session that may come back). Conversations stay on disk, so --unarchive brings one back (a removed worktree is made again from its branch when it resumes), and Codealong's main window shows one Undo for the batch. Refuses sessions that are working, waiting on their user, have an unread reply, are running a background command or Codealong terminal, are listening to a meeting, or have unfinished helpers; use `session done me` for your own session.
    Archive(ArchiveArgs),
    /// Mark the turn this session is taking seen, from inside it, when its user needs to do nothing about it: a loop's tick or a check that found nothing new, a watch with nothing to report. Once the turn ends it's idle rather than Your turn: in no queue, off the floating bar and the mark, and shown as its agent's call (Seen by agent, with --note). Run it as the turn's last step, just before the final reply. It holds only for the turn it's run in, and only if that turn ends as Your turn: one whose reply reads as asking its user something, a call to allow, a question, an error or a turn cut short (a lost connection, a usage limit) still wait on them. A prompt sent after it, or a turn that starts after it (a scheduled wakeup, another session's message), makes it void, and its user's Mark as unread brings it back. Never for a turn that changed code, finished what its user asked for, or says anything they'd want to read. Only `me`: another session's turn is its user's to see.
    Seen {
        /// The session: `me`.
        key: String,
        /// What the turn came to, in a sentence ("Nothing new on the deploy"); shown with it.
        #[arg(long, allow_hyphen_values = true)]
        note: Option<String>,
    },
    /// A session's conversation as its own record has it, for reading what another agent did and where it stands: the newest part (about 60 items), or the part before `--before`. Each item is a prompt (`you`), a reply (`agent`), a tool call (`tool`: `text` is the call in a line, with its input and output when the record has them there), a call's output (`result`), another session's message (`peer`, with the sending session's name in `from` where its record says), Codealong's own message (`codealong`) or a note (compaction, a message held for its user to allow). Oldest first; `before` is the cursor for the part before, null at the start; `lastPromptAt` is the session's as it was read, for `session suggest --prompt-at`. Inputs and outputs are cut short unless --full. Any harness, and sessions on your other devices.
    Transcript(TranscriptArgs),
    /// Wait for a session's turn to end, and print its reply: for a helper you started (`codealong start --helper`), or a session you sent a message. It also comes back when the session waits on your user (a call to allow, a question, an error: `waitsOnUser`, with what it waits on in `excerpt`), since they answer it in Codealong and you may want to tell them; then wait again with --until-done. A session Codealong runs (a Codex helper, say) whose turn is cut off by Codealong restarting is waited on through the restart, since Codealong tells it to carry on as it comes back (`[sessions] continue_after_restart`). `ended` says the turn is over, `blocked` that its provider's safety filter ended it, `reply` is its last reply, and `lastPromptAt` the session's as read, for `--since` next time. Fails once --timeout passes with it still working, or if the session is gone. A Claude Code agent can run it in the background and be told when it's done.
    Wait(SessionWaitArgs),
    /// Suggest replies to a session for its user to send with one click: what they might answer it, written by an agent that read it (a supervisor going over the sessions that wait on its user: `codealong sessions --waiting`, then `session transcript` for each). Codealong shows them above the session's box, wherever that shows; picking one sends it as the user's own message, and the user can type their own instead. Nothing reaches the session until they pick. Give --prompt-at the session's `lastPromptAt` as you read it: they're turned down if the user replied since (they'd answer the turn before), or while it takes a turn. They stay until something is sent to the session or a turn of its starts (`changes` says which, as `unsuggested`); suggesting again replaces them, and --clear takes them away. Write each as the user would send it, in their words and ready to go as it is: short, and the best first. Say why, or what to weigh, in --note. A session that asks its user questions (`session pending` shows them, with their choices) takes no replies, which would only decline them: --pick picks one of a question's own choices instead, with why in a few words after it, and its question box shows it picked, with why beside it, to answer with one click. The session's `suggestions` in `session show` and `sessions` are the ones it has now.
    Suggest(SuggestArgs),
    /// Tag a session with your read of where it stands, in the words Codealong's rows use, after reading its conversation (`session transcript`): whether its last reply asks its user something, how far its code change got, whether what was asked for is done, how risky the call it waits on looks, what a command it left running in the background does, and when its reply says the work goes on. Each shows on the session in Codealong as the decision model's read does (Asks you, Landed, Pushed, Destructive, Looks finished, a snooze offered until the time it waits for…), over the model's for the same moment, with who tagged it and the note; an orchestrator going over its sessions tags them so the user sees at a glance where each stands, with `[decisions] sessions` on or off. Say only what you read: a field left out stays the model's, except when the work goes on, which goes with how the reply ends (--waits-until). Give --prompt-at the session's `lastPromptAt` as you read it: the tag is turned down if the user replied since, or while it takes a turn, and goes once anything is sent to it or a turn of its starts (`changes` says which, as `untagged`); tagging again replaces it, and --clear takes it away. The session's `insight` in `session show` and `sessions` is the read it shows now, the model's, yours (`by`) or both.
    Tag(TagArgs),
    /// Put labels on a session, or take them off, as Labels in its menu in Codealong does: the labels todos wear (`todo labels`), by name, any case, a new name made a label in the next color. They sort the work for your user: they show on its row, its Sessions view filters by them, and a board whose rule names a label takes in the sessions with it (`board rule --label`). Unlike a tag (`session tag`), which is a read of one turn and goes when the next starts, a label stays until it's taken off; put one on only when your user asked, or an orchestrator's labelling is what they set it to do. A session on another of your machines is labelled there, with that machine's labels. Prints the labels it has now; `session show`, `sessions` (`--label` to list only those with one) say them too.
    Label(LabelArgs),
    /// Snooze a session or a bot, as Snooze in its menu in Codealong does: it leaves Needs you and Your turn on every device, and the mark stops counting it, until WHEN, when it's back as it is then (as Your turn when nothing else would bring it). A prompt sent to it ends the snooze, as does, for a Claude Code session (before 2.1.322, a wakeup in words ends it however its turn goes), a turn it takes by itself (a scheduled wakeup, another session's message) that leaves it waiting on its user, or a new ask from a bot; one that only reports doesn't. A bot's snooze carries across its session rotations. --wake ends it now. WHEN is on this machine's clock: a span from now (30m, 2h, 3d), a time (5pm, 17:30: the next one), a day (tomorrow, fri, next week, 2026-11-03: at 9 AM) or a day and a time (tomorrow 2pm, fri 17:00, 2026-11-03 15:00). A session on another device is snoozed on its machine.
    Snooze {
        /// The session: its key, its id, a unique start of its id, `me`, or a bot (`bot:<slug>`).
        key: String,
        #[command(flatten)]
        when: SnoozeWhen,
    },
    /// Move a session to the top of what waits on your user, as Move to top in its menu in Codealong does: the notch, the waiting window, the floating bar and the next key in every window go to it ahead of the rest, after any your user moved there themselves, that paged them or whose work is urgent, until they send it something or mark its finished turn seen. One that's running is first once its turn ends; one whose turn they already saw waits on them again. Keep it for what other work waits on or what can't wait (a deploy held up, a PR others are blocked behind), a few at a time, and say why in --note, which shows on it with your session's name. Turned down for one your user moved there themselves (theirs to undo), while it's snoozed, and after your user moves it back to its place, until it's sent something or its status changes. --lower moves back one an agent moved. A session on another device is moved on its machine.
    Raise(RaiseArgs),
    /// Say the work your own session is on is urgent, and why, or with --off that it no longer is. It stays urgent through your user's replies and while you work, and each time you wait on them their queue goes to you ahead of the rest, after what they moved to the top themselves and what paged them; it never rings their phone. For work that can't wait its turn: something is broken for people now, a deadline is hours away, others are blocked until it's done. Not for work that's merely important, nearly done, or waiting on an answer, which every session is. Say --off as soon as the pressure is gone. It ends by itself when the work is finished, or a day after you last said it. Turned down for a helper, which goes by the session it works for; where your user marked it themselves (theirs to undo); and for a day after they cleared it. Only `me`: another session's work is that session's to speak for.
    Urgent(UrgentArgs),
    /// Make a session Loud, or with --off no longer, as Loud in its menu in Codealong does. Your user's alone to run, in their own terminal: it's turned down in any session. A Loud session is the opposite of a quiet one: each time it waits on them their queue goes to it ahead of the rest, after what they moved to the top, what paged them and urgent work, until they say otherwise. One that was quiet no longer is
    Loud(LoudArgs),
    /// Page your user from your own live session, only when they asked you to interrupt them. It also puts your session at the top of what waits on them in Codealong until they take it up, whether or not the phone rings. Bark requests up to 30 seconds of ringing. Pushover repeats every 30 seconds for up to five minutes until acknowledged. Requires the local server, a caller it can identify by process and explicit permission in [paging]. Never enable paging or put yourself on the allow list.
    Page {
        /// Only the calling session can page.
        #[arg(value_parser = ["me"])]
        key: String,
        /// A short, non-sensitive reason. Sent only with [paging] include_note, never for a session in a boundary or a bot that has been in one.
        #[arg(long)]
        note: Option<String>,
        /// Check permission and whether keys are stored, without contacting the paging service or ringing.
        #[arg(long)]
        check: bool,
    },
    /// Set the emblem a session shows beside its title wherever it shows (its rows and header, the floating bar, the notch, cards, your other devices): any emoji (--emoji), a picture file (--picture), or a picture drawn now from words (--draw); --reset puts back the one Codealong gives it. One set here stays whatever kind of emblem Settings › Appearance has on, and with emblems off: nothing Codealong picks or draws later, nor a schedule's, takes its place until it's reset or set again. A helper shows the emblem of the session it works for until it's given one of its own. A bot's session wears its bot's face: set that with `bot edit --emoji`, `--picture` or `--draw`. With none of these it only says what the session shows. Any session may set any session's, on another of your machines too, as `session rename` may; drawing one for a session on another machine needs remote control on there, since it runs that machine's drawing account. Prints what it shows now.
    Emblem(EmblemArgs),
    /// Name a session where its harness keeps names (Claude Code's /rename, a Codex thread's name, an OpenCode session's title), so the harness shows the name as Codealong does.
    Rename {
        /// The session: its key, its id, a unique start of its id, or `me`.
        key: String,
        #[arg(allow_hyphen_values = true)]
        name: String,
    },
    /// Fork a session into a copy that goes on in the background, as /fork in its box in Codealong does: a Claude Code background job, an OpenCode session, or a Codex thread Codealong runs. The session carries on unaware. Given a prompt, the copy starts on it; without one it waits for its first message. With --from, the copy goes only up to just before a prompt of the session's and starts on PROMPT in its place. This sends the replacement immediately. Claude Code and Codex copies made with --from run in Codealong. Prints the copy's key when its harness says it at once.
    Fork {
        /// The session: its key, its id, a unique start of its id, or `me`.
        key: String,
        /// What the copy starts on.
        #[arg(allow_hyphen_values = true)]
        prompt: Option<String>,
        /// A prompt's `cursor`, as `session transcript` prints it: the copy leaves out that prompt and all after it, and PROMPT goes in its place. Only the conversation goes back: files stay as they are.
        #[arg(long, value_name = "CURSOR", requires = "prompt")]
        from: Option<u64>,
    },
    /// Hand off or move a session to another account or provider (Claude Code, Codex, OpenCode, Antigravity, Cursor), named with --to or picked for an MCP server/connector with --mcp. Same-harness Claude Code moves use native lossless resume; every other handoff writes the full Markdown transcript to Codealong's files folder and starts a fresh session in the same worktree seeded with a tiered handoff brief (workspace, PR, todos, files touched, failures, original goal, compacted earlier turns, and verbatim recent turns). Respects boundaries and usage limits. From inside a session, moving `me` without --keep waits for the current turn to end before moving (or asks your user to confirm first, per `[sessions] agent_move`, and always asks when moving would escalate permissions). With --keep, the original session stays open; without it, the original is closed and archived, and the new session takes its place: its todos, its pin with its labels (quiet or snoozed as it was), its cards on boards, its terminals, side conversations and schedules, its helpers, and the messages held for it (another agent's is dropped, with a notice, when the new session skips permission prompts and the original didn't). With --dry-run, prints the handoff plan and prompt without launching anything.
    Handoff(HandoffArgs),
    /// For the Codealong plugin's hooks, with the hook's input on stdin. `permission-request`
    /// hands Claude Code's permission request to the app, to be answered from Codealong as well
    /// as the prompt, and prints the answer for Claude Code. It prints nothing, and exits 0,
    /// when the app isn't running or nobody answers there. `message-display` hands the app a
    /// batch of a reply as Claude Code shows it, and prints nothing. `pkill-options` prints a denial
    /// for a shell command with a `pkill` whose options come after its pattern, on macOS, and
    /// nothing for any other. `chrome-ready` ensures the
    /// account's configured Chrome profile has an open window (in the background) before a Claude
    /// in Chrome tool runs. `codex-permission-request` notes Codex's approval request for the
    /// app, and prints nothing; `session-start:<harness>` prints what `whoami --context` would for
    /// the session of that harness it names on stdin (Codex's `SessionStart` hook); `bot-compacted`
    /// reminds a bot's Claude Code session of its standing prompt and notes after compaction.
    #[command(hide = true)]
    Hook { event: String },
}

#[derive(Args, Debug)]
struct HandoffArgs {
    /// The session: its key, its id, a unique start of its id, or `me`.
    key: String,
    /// Target account name in config.toml (same or different provider).
    #[arg(long, value_name = "ACCOUNT", required_unless_present = "mcp", conflicts_with = "mcp")]
    to: Option<String>,
    /// Move to the best account that reaches this MCP server or connector (part of its name, as `codealong mcp` matches it).
    #[arg(long, value_name = "SERVICE", required_unless_present = "to", conflicts_with = "to")]
    mcp: Option<String>,
    /// Optional instruction for what the new session should do next.
    #[arg(allow_hyphen_values = true)]
    prompt: Option<String>,
    /// Model to start on, where the target harness takes one.
    #[arg(long, value_name = "MODEL")]
    model: Option<String>,
    /// Effort level to start with, where the target harness takes one.
    #[arg(long, value_name = "LEVEL")]
    effort: Option<String>,
    /// Where to start: terminal, background, codealong, claude-app or codex-app.
    #[arg(long = "in", value_name = "PLACE")]
    place: Option<String>,
    /// Keep the source session open and unarchived instead of closing and archiving it.
    #[arg(long)]
    keep: bool,
    /// Print the handoff plan and prompt without launching anything.
    #[arg(long)]
    dry_run: bool,
}

#[derive(Args, Debug)]
struct ArchiveArgs {
    /// One or more sessions on this machine: each by key, id, unique start of its id, or a `codealong://session/…` link.
    #[arg(required = true)]
    keys: Vec<String>,
    /// Bring the sessions back out of the archive instead.
    #[arg(long)]
    unarchive: bool,
}

#[derive(Args, Debug)]
struct SendArgs {
    /// The session: its key, its id, or a unique start of its id.
    key: String,
    /// The message. Or --message-file.
    #[arg(conflicts_with = "message_file", allow_hyphen_values = true)]
    message: Option<String>,
    /// Read the message from a file, or from stdin with `-`.
    #[arg(long, value_name = "FILE")]
    message_file: Option<String>,
    /// A file to send with it, such as a screenshot or a log: copied into Codealong's store, and the session gets its full path to open (Claude Code's Read tool shows images). Repeatable.
    #[arg(long, value_name = "FILE")]
    attach: Vec<String>,
    /// One-way notice: tells the other session not to reply unless something is blocked.
    #[arg(long)]
    fyi: bool,
    /// Put it into the turn the session is taking, as Send now does in Codealong. Without it, a session at work takes it where its way in puts it: a session Codealong runs holds it till the turn ends, or five minutes into a longer one where its agent takes it mid-turn, and Antigravity's `agy` till the turn ends; Claude Code and the Codex app may take it at their next step. For what changes what it should be doing now (a constraint it's about to run into, a correction, a stop), not news or its next task. Where its way in can't take it mid-turn, it waits for the turn to end as any send does, and the answer says where it went; a bot (`bot:<slug>`) takes its messages only once its session's turn ends.
    #[arg(long)]
    now: bool,
    /// Pass on your user's own words to a helper this session started (`codealong start --helper`), as theirs: the message is one they wrote to this session in the last two days, whole and as they wrote it, or left out for their latest. Codealong finds it in what they wrote here (a bot's conversation, else this session's record) and sends it headed as their words, with when and to whom they wrote it, which a message of yours never is, so the helper can take a go-ahead in it as theirs. Nothing of yours goes with it: send that on its own.
    #[arg(long, conflicts_with_all = ["fyi", "attach"])]
    yours: bool,
}

#[derive(Args, Debug)]
struct TranscriptArgs {
    /// The session: its key, its id, a unique start of its id, or `me`.
    key: String,
    /// The part before this cursor (the `before` of the part read last).
    #[arg(long)]
    before: Option<u64>,
    /// Tool calls' inputs and outputs whole, not cut short.
    #[arg(long)]
    full: bool,
}

#[derive(Args, Debug)]
struct SessionWaitArgs {
    /// The session: its key, its id, or a unique start of its id.
    key: String,
    /// Only a reply written after this (epoch ms): when you sent it the message to wait on. Without it, a reply after its last prompt as the first look finds it.
    #[arg(long, value_name = "MS")]
    since: Option<i64>,
    /// Read --since from a file, or from stdin with `-`: one you wrote the time to as you sent (`date +%s000 > <file>`), so the command has no `$(…)` for a guard on your commands to refuse.
    #[arg(long, value_name = "FILE", conflicts_with = "since")]
    since_file: Option<String>,
    /// How long to wait at most: 30m (the default), 2h.
    #[arg(long, default_value = "30m")]
    timeout: String,
    /// Wait on while it waits on your user to allow a call or answer a question, until its turn ends: for after you've told them. It still comes back on an error.
    #[arg(long)]
    until_done: bool,
}

#[derive(Args, Debug)]
struct SuggestArgs {
    /// The session: its key, its id, or a unique start of its id.
    key: String,
    /// The replies, the best first, each as its user would send it. At most 6.
    #[arg(required_unless_present_any = ["clear", "picks"])]
    replies: Vec<String>,
    /// For a session that asks questions: the choice to pick for its user, by its label as `session pending` shows it, in place of replies, and why, in a few words (at most 120 characters), shown beside it. Once for each question, or more for one that takes several (one why for each question); write `<header>: <label>` for a label more than one question offers.
    #[arg(long = "pick", value_names = ["CHOICE", "WHY"], num_args = 1..=2, action = ArgAction::Append, conflicts_with = "replies", requires = "pending", allow_hyphen_values = true)]
    picks: Vec<String>,
    /// Why each of `picks`, in their order, empty where a --pick gave none (`parse_from`).
    #[arg(skip)]
    why: Vec<String>,
    /// With --pick: the id of the questions you read, as `session pending` shows it. The picks are turned down once it asks others.
    #[arg(long, value_name = "ID", requires = "picks")]
    pending: Option<String>,
    /// Why, or what to weigh before picking, in a sentence or two; shown with them.
    #[arg(long, allow_hyphen_values = true)]
    note: Option<String>,
    /// The session's `lastPromptAt` as you read it: `session transcript` prints it with what it read, as do `sessions` and `session show`. The replies are turned down if it's been sent a prompt since, since they'd answer the turn before, and shown only until it's sent another.
    #[arg(long, value_name = "MS", required_unless_present = "clear")]
    prompt_at: Option<i64>,
    /// Take the session's suggested replies away.
    #[arg(long, conflicts_with_all = ["replies", "picks", "note", "prompt_at"])]
    clear: bool,
}

#[derive(Args, Debug)]
struct TagArgs {
    /// The session: its key, its id, or a unique start of its id.
    key: String,
    /// Whether its last reply ends by asking the user something it waits on before it can go on: a question, a choice, a go-ahead, information, or something only they can do, such as signing in. Not an offer of more work ("say if you want X", "I can also do Y"), next steps the user takes on their own (merging a ready PR, sending a draft), or a report: those are no, however much the user has to decide. Yes turns Your turn into Needs you, with the question.
    #[arg(long, value_name = "YES|NO", value_parser = yes_no)]
    asks_you: Option<bool>,
    /// How its last reply leaves things with its user, which says whether it asks too (so --asks-you can be left out): question (it asks them something, or for a decision, and won't go on without it), blocked (it can't go on until they do something only they can, such as signing in), offer (its work is done and it offers more), handoff (its work is done and it leaves them a next step to take themselves: merging, deploying, sending, reviewing), waiting (it isn't done and goes on by itself, waiting on something it started) or report (it reports what was done or found, and asks nothing). A handoff shows as Next step is yours and one that waits as Waits on its own work; a session that hands its user a step or still waits isn't Finished, whatever else is known of it.
    #[arg(long, value_name = "ENDING", value_parser = clap::builder::PossibleValuesParser::new(insights::ENDINGS.map(|(k, _)| k)))]
    ending: Option<String>,
    /// How far its code change got, going by what you read: landed (merged, or on the main branch), pushed (on a branch or PR not merged), committed (not pushed), uncommitted (changed files, nothing committed), blocked (it couldn't finish) or none (no code change: an answer, research, a review).
    #[arg(long, value_name = "LANDING", value_parser = clap::builder::PossibleValuesParser::new(insights::LANDING.map(|(k, _)| k)))]
    landing: Option<String>,
    /// Whether the task its user asked for is complete, with nothing left for it to do. A worktree whose sessions are all finished and quiet says Looks finished.
    #[arg(long, value_name = "YES|NO", value_parser = yes_no)]
    finished: Option<bool>,
    /// How risky the call it waits on its user to allow looks: 0 reads only, 1 changes files or state on this machine, 2 affects shared or remote things (pushes, deploys, sends), 3 destructive or hard to undo. Shown while it waits.
    #[arg(long, value_name = "0-3", value_parser = clap::value_parser!(u8).range(0..=3))]
    risk: Option<u8>,
    /// What the command its turn left running in the background does: polling (checks again and again for something outside), job (one long piece of work that ends by itself), server (keeps running until stopped; its turn is over) or stalled (stuck, or waiting on its user).
    #[arg(long, value_name = "KIND", value_parser = clap::builder::PossibleValuesParser::new(insights::BACKGROUND.map(|(k, _)| k)))]
    background: Option<String>,
    /// When its last reply says the work goes on, with nothing for it or its user to do before then, as `session snooze` reads a time: a day (thu, tomorrow, next week, 2026-11-16: that morning at 9), a day and a time (thu 2pm, thu 15:00 utc), a time (5pm) or a span (3h). Give the hour where the reply names one, UTC's as it is (`utc` after it, the day UTC's too). Its words count from when the reply was written, as the reply means them and as a decision model reads them: "tomorrow" in a reply from last night is this morning. Where the session takes a turn by itself before then (a check-in, a scheduled wakeup) whose report its user should see, give the time of that: such a turn ends a snooze only when it leaves the session waiting on them, and only a Claude Code session's. A time that has passed is turned down: its work is due, so leave it out and say --finished no. Codealong then offers its user a snooze until then, in the session's Snooze menu and above its box, saying you read it so, and the session isn't Finished. Say it with how the reply ends (--ending): an ending given without it says the reply waits for no time, which takes away a time a decision model read. Not with an ending that asks its user something (question, blocked), which waits on them now. Only where the reply says so ("nothing to do until Thursday's cutover", "the freeze lifts Monday"): not a deadline it's working to, nor a day it merely names.
    #[arg(long, value_name = "WHEN")]
    waits_until: Option<String>,
    /// Why, in a sentence or two; shown with the tag.
    #[arg(long, allow_hyphen_values = true)]
    note: Option<String>,
    /// The session's `lastPromptAt` as you read it: `session transcript` prints it with what it read, as do `sessions` and `session show`. The tag is turned down if it's been sent a prompt since, since it would read the turn before, and shown only until it's sent another.
    #[arg(long, value_name = "MS", required_unless_present = "clear")]
    prompt_at: Option<i64>,
    /// Take the session's tag away.
    #[arg(long, conflicts_with_all = ["asks_you", "ending", "landing", "finished", "risk", "background", "waits_until", "note", "prompt_at"])]
    clear: bool,
}

#[derive(Args, Debug)]
struct LabelArgs {
    /// The session: its key, its id, a unique start of its id, or `me`.
    key: String,
    /// A label to put on it, by name (made if new). Repeatable.
    #[arg(long, value_name = "NAME", required_unless_present = "remove")]
    add: Vec<String>,
    /// A label to take off it, by name. Repeatable.
    #[arg(long, value_name = "NAME")]
    remove: Vec<String>,
}

#[derive(Args, Debug)]
struct EmblemArgs {
    /// The session: its key, its id, a unique start of its id, or `me`.
    key: String,
    /// Any one emoji (🦜, 🛡️, 👩‍🚀), not only those Codealong picks from.
    #[arg(long, conflicts_with_all = ["picture", "draw"])]
    emoji: Option<String>,
    #[command(flatten)]
    picture: PictureArgs,
    /// Put it back to the emblem Codealong gives it: what it was picked or drawn before, or one picked or drawn as `[emblems]` has them; none while emblems are off.
    #[arg(long, conflicts_with_all = ["emoji", "picture", "draw"])]
    reset: bool,
}

/// A picture for an emblem, as `session emblem` and `bot edit` take it: from a file, or drawn now.
#[derive(Args, Debug, Default, Clone)]
pub(super) struct PictureArgs {
    /// A picture file on this machine: a PNG (on a Mac a JPEG, GIF or WebP too), at most 20 MB and 4096 pixels a side. A copy is kept, never the path, made 64 pixels square as a drawn one is: a plain white background made clear and the picture cut to what's on it; one with nothing clear or white round it, a photo, is cut to its middle square. It shows at 16 to 20 points, so one thing, big, on clear or white suits best, with no text or fine detail.
    #[arg(long, value_name = "FILE", conflicts_with = "draw")]
    pub(super) picture: Option<String>,
    /// Draw it now, as the account that draws emblems does (Settings › Appearance): of what the words say ("a red shield with eyes"), or with none of the words it was drawn as last, else of what it's for. The words go to that account with a session's title, or a bot's name and standing prompt, so it's drawn only where their boundary lets that account read them. Takes a minute or so and an image turn of that account's usage; the command waits for it, and says why if it fails.
    #[arg(long, value_name = "WHAT", num_args = 0..=1, default_missing_value = "")]
    pub(super) draw: Option<String>,
}

#[derive(Args, Debug)]
struct PresentArgs {
    /// The files and folders, each a path.
    #[arg(required = true, value_name = "PATH")]
    paths: Vec<String>,
    /// What they are, in a sentence: it's shown over them, and names them on the session's list.
    #[arg(long, allow_hyphen_values = true)]
    caption: Option<String>,
    /// The session to show them in: `me` (the default), or another session on this machine, by its key.
    #[arg(long, default_value = "me")]
    session: String,
}

#[derive(Args, Debug)]
struct RaiseArgs {
    /// The session: its key, its id, a unique start of its id, or `me`.
    key: String,
    /// Why it should come first, in a sentence; shown on it.
    #[arg(long, allow_hyphen_values = true)]
    note: Option<String>,
    /// Move it back to its place.
    #[arg(long, conflicts_with = "note")]
    lower: bool,
}

#[derive(Args, Debug)]
struct UrgentArgs {
    /// Only the calling session's work can be marked.
    #[arg(value_parser = ["me"])]
    key: String,
    /// What's at stake, in a few words ("Customers are being charged twice"); shown on the session wherever it shows, 160 characters at most.
    #[arg(long, allow_hyphen_values = true, required_unless_present = "off")]
    note: Option<String>,
    /// It's no longer urgent.
    #[arg(long, conflicts_with = "note")]
    off: bool,
}

#[derive(Args, Debug)]
struct LoudArgs {
    /// The session: its key, its id or a unique start of its id.
    key: String,
    /// It's no longer Loud.
    #[arg(long)]
    off: bool,
}

/// `yes` or `no`, as a flag's value.
fn yes_no(s: &str) -> std::result::Result<bool, String> {
    match s.trim().to_lowercase().as_str() {
        "yes" | "y" | "true" => Ok(true),
        "no" | "n" | "false" => Ok(false),
        _ => Err("yes or no".to_string()),
    }
}

#[derive(Args, Debug)]
struct AnswerArgs {
    /// The session: its key, its id, a unique start of its id, or `me`.
    key: String,
    /// The id of the call it waits on, as `session pending` shows it.
    id: String,
    /// What to answer: `deny`, the only answer the command gives.
    answer: AnswerArg,
}

#[derive(ValueEnum, Clone, Copy, Debug)]
enum AnswerArg {
    Deny,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq)]
enum TokensBy {
    Account,
    Model,
    Folder,
    Session,
    Day,
    Began,
    Turn,
}

#[derive(Args, Debug)]
#[command(args_conflicts_with_subcommands = false)]
struct AnalyticsArgs {
    #[command(subcommand)]
    cmd: Option<AnalyticsCmd>,
    /// How many days back, today included.
    #[arg(long, default_value_t = 30)]
    days: u32,
    /// One account's alone.
    #[arg(long)]
    account: Option<String>,
}

#[derive(Subcommand, Debug)]
enum AnalyticsCmd {
    /// Prompts of yours that nothing has read yet for what they did, the newest first: each with its id, its session, what it says and the end of the agent's reply before it. For an agent asked to read them: say what each did with `analytics tag`.
    Prompts {
        /// How many to list.
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Says what a prompt did with what its agent had last said, by its id as `analytics prompts` lists it: `sets-out` (asks for new work, unrelated to the reply before it), `agrees` (goes along with what the agent said or proposed, adding nothing), `steers` (keeps the agent's direction and adjusts it), `redirects` (rejects it and replaces it), `asks` (only asks for information) or `command` (a slash command). It stands over a decision model's read of the same prompt.
    Tag {
        id: String,
        stance: String,
    },
}

#[derive(Subcommand, Debug)]
enum TeamCmd {
    /// Ask a teammate a question about a PR, or several with answers to pick from (`--file`): something only they can say (a decision, a check of something they own), when a review request on GitHub wouldn't tell them what you need. The PR waits on them in Codealong with your question over its box, said to be an agent's, until they answer on the PR or put it away. Their answer comes on the PR: `codealong pr nudge <pr>` or `pr watch <pr>` has your session told of it. What they pick with `--file` comes to your session as a message too, question by question. Asking again about the same PR replaces your question. It goes at once, to each of their computers, or waits here until one connects. Needs a person's permission in Team settings > Sharing on this computer, and a PR in a repo the project shares. From a session in a boundary it's held for your user to let out first. Never put secrets in it.
    Ask(team::AskArgs),
}

#[derive(Subcommand, Debug)]
enum PrCmd {
    /// One PR: its state, branches, the worktrees on its branch, the sessions that worked on it (each with how often its records show it pushed to the PR's branch, `pushes`), which is its primary one (`primary`) and why (`primaryBy`: picked, pushed, opened, started or helper), and whether that one is nudged (`nudge`) and of what (`nudgeAbout`: everything where the PR is watched, else what `[pull_requests] nudge_about` keeps it to). As JSON, the latest review an agent wrote of it is there whole (`agentReview`: the commit it's of, who wrote it, its text, its comments on lines and its verdict), one kept in Codealong too; not to a session outside the boundary of the one that wrote it, or for a review another of your machines wrote, outside that of a session of the PR's. Where it's with one of your user's bots, which bot (`bot`): the one it was handed to, else, while it's open, the one whose helper works on it. Only that bot asks your user about it.
    Show {
        /// The PR: its URL, owner/name#number, or a number (#123) in the repo of the current folder's worktree.
        pr: String,
    },
    /// Link a session to a PR it worked on that Codealong can't see by itself: a PR opened another way (the website, an API tool), or one worked on from a worktree that isn't on its branch.
    Link(PrLinkArgs),
    /// Take a session off a PR it's listed on but didn't work on. It stays off, however it matched, until linked again.
    Unlink(PrLinkArgs),
    /// Have a PR's primary session told of what happens on it: while it runs, it gets a message when someone else reviews the PR, asks for changes or comments (with what they wrote), when it's approved, merged or closed, and when its checks fail or its branch comes to conflict with its base, with where the PR stands. One on this machine that has stopped is resumed out of sight with what asks for work (comments, changes asked for, failing checks, conflicts), unless another of the PR's sessions runs (`[sessions] resume_for_pr_news`). Its primary session is the one that pushed to its branch most, the one that opened it counting as once at least and winning a tie, never an automatic review of it, unless another was made it here or from the PR's menu in the app (Primary session); the PR's other sessions aren't told. What the signed-in user did, which is what its own agent did through gh, isn't told. Run from a session, that session becomes the one told, unless another running session is the PR's primary (--take). Off for a PR until turned on for it, here or from its card in the app, unless `[pull_requests] nudge_by_default` in config.toml turns it on for every PR of yours; one turned on approved already tells its session that now. `[pull_requests] nudge_about` can keep what it tells to comments and requests for changes ("feedback"), and failing checks and conflicts ("feedback-and-checks"), each with a merge too ("feedback-and-merges", "feedback-checks-and-merges").
    Nudge(PrNudgeArgs),
    /// Watch a PR: have its primary session told of everything that happens on it, whatever `[pull_requests] nudge_about` or its repo's team keep nudges to. It's `pr nudge`, with an approval, a merge and a close told too, for when what a session does next hangs on what happens to the PR, its approval say. It takes the same options, and run from a session it makes that session the one told in the same way. A PR approved already tells its session that now. A primary session on this machine that has stopped is resumed out of sight to be told all of this, spending its account's usage, unless you archived it, another of the PR's sessions runs, or `[sessions] resume_for_pr_news` is off. Archiving the session ends the watch; the session that takes the PR over next isn't watching. Run where there's no session to tell (outside one, on a PR with none), it says so and changes nothing. --off stops the watch and leaves its nudge as it was, telling what its settings say; `pr nudge --off` stops both.
    Watch(PrNudgeArgs),
    /// Start an agent's review of a PR now, as Review with… does in the app: a round of Codealong's own reviews (Settings › Automation), whatever `[reviews] auto` says and of a commit reviewed already too, in a session of its own where `[reviews] start` says, its review posted where `[reviews] post` says (one of a PR of yours is kept and handed back to its primary session). That reviewer's session for the PR is asked again when it has one. Not while a round of it is under way. The answer names the round's session: `codealong session wait <key>` waits for its turn, and `codealong pr show <pr>` says where the review stands.
    Review(PrReviewArgs),
    /// Snooze your review of a PR that asks for it, or a PR of yours that waits on you to merge it, as Snooze in its menu in Codealong does: it leaves Review requested (or Ready to merge), the floating bar's reviews and the mark until WHEN, waiting under Snoozed, and is back then if it still waits on you. --wake ends it now. WHEN as `session snooze` takes it: 30m, 5pm, tomorrow, fri 17:00.
    Snooze {
        /// The PR: its URL, owner/name#number, or a number (#123) in the repo of the current folder's worktree.
        pr: String,
        #[command(flatten)]
        when: SnoozeWhen,
    },
}

/// When a snooze ends (snoozewhen.rs), `auto` (the default when omitted), or Wake now.
#[derive(Args, Debug)]
struct SnoozeWhen {
    /// When it comes back, in a word or a few: auto (default), 30m, 2h, 5pm, tomorrow, tomorrow 2pm, fri 17:00, next week, 2026-11-03 15:00.
    #[arg(conflicts_with = "wake")]
    when: Vec<String>,
    /// Wake it now, ending its snooze.
    #[arg(long)]
    wake: bool,
}

impl SnoozeWhen {
    /// Whether this asks for auto-snooze (no time given, or `auto`).
    fn is_auto(&self) -> bool {
        !self.wake && (self.when.is_empty() || self.when.join(" ").trim().eq_ignore_ascii_case("auto"))
    }

    /// When the snooze ends, or none for --wake. Callers handle `is_auto()` first.
    fn until(&self) -> Result<Option<i64>> {
        if self.wake {
            return Ok(None);
        }
        crate::snoozewhen::until(&self.when.join(" "), crate::util::now_ms(), &crate::schedules::rule::Local).map(Some).map_err(|e| anyhow!(e))
    }
}

#[derive(Args, Debug)]
struct PrReviewArgs {
    /// The PR: its URL, owner/name#number, or a number (#123) in the repo of the current folder's worktree.
    pr: String,
    /// The account to review on, on its own model: an account or a routing group in config.toml. Without it, the reviewer `[reviews]` names (`[reviews.own]` for a PR of yours), else the account Auto would start.
    #[arg(long)]
    account: Option<String>,
}

#[derive(Args, Debug)]
struct PrNudgeArgs {
    /// The PR: its URL, owner/name#number, or a number (#123) in the repo of the current folder's worktree.
    pr: String,
    /// The session to tell, made the PR's primary: a session key or id. Without it, the session running this command, if it runs in one.
    #[arg(long)]
    session: Option<String>,
    /// Make the session the PR's primary even while another running session is.
    #[arg(long)]
    take: bool,
    /// Turn it off again, for this PR.
    #[arg(long, conflicts_with_all = ["session", "take"])]
    off: bool,
}

#[derive(Args, Debug)]
struct PrLinkArgs {
    /// The PR: its URL, owner/name#number, or a number (#123) in the repo of the current folder's worktree.
    pr: String,
    /// A session key, id, or `me`.
    #[arg(long, default_value = "me")]
    session: String,
}

#[derive(Subcommand, Debug)]
enum PreviewCmd {
    /// A worktree's preview: where it opens, whether that URL was set or found, the server serving it now, and the Chrome profile it opens in. `running` false means nothing listening in the worktree's folder serves it: its app isn't running.
    Show(PreviewAt),
    /// Set the URL a worktree's app opens at, or the Chrome profile it opens in. It's linked to the server listening in the worktree's folder: the one on --port, else the port a localhost URL names, else the one that serves a page. A project's `chrome_profile` in config.toml opens all its worktrees' previews in that profile; --chrome-profile sets one worktree's own.
    Set(PreviewSetArgs),
    /// Take a worktree's URL away. A page a server in its folder serves still shows, at localhost.
    Clear(PreviewAt),
}

#[derive(Subcommand, Debug)]
enum WorktreeCmd {
    /// Remove a worktree, only when nothing in it would be lost: no uncommitted or untracked files (files git ignores, such as dependencies and env files, go with it), no commit that isn't on some remote (unless HEAD is the last commit of a PR that merged on GitHub), no session running in it or lock held on it, and no worktree inside it; never a main checkout or a reusable worktree. It goes through the repo's own WorktreeRemove hook when its .claude/settings.json declares one and a Claude Code account trusts the repo, else `git worktree remove` and `git branch -d` for its branch (kept when its work isn't merged); then `claude rm <job>` for a background job that held it, which keeps that job's conversation. Checked again as it goes. It can't be undone: try --dry-run first.
    Remove(WorktreeRemoveArgs),
}

#[derive(Args, Debug)]
struct WorktreeRemoveArgs {
    /// The worktree: its path, or `.` for the one the current folder is in.
    worktree: String,
    /// Only say whether it can go and what would run.
    #[arg(long)]
    dry_run: bool,
}

#[derive(Subcommand, Debug)]
enum ReuseCmd {
    /// Whether a worktree is reusable, and what it holds: `free` (nothing uncommitted or unlanded and no agent at work: new work can start there), `open` (work under way), `review` (its PR is open) or `landed` (its PR merged; new work starts once it's back on the default branch).
    Show(ReuseAt),
    /// Make a worktree reusable: new work can start there once its work lands, and agents can join the work under way.
    On(ReuseAt),
    /// Keep a worktree for its own piece of work: the quick panel stops suggesting new work there.
    Off(ReuseAt),
}

#[derive(Args, Debug)]
struct ReuseAt {
    /// The worktree: its path, or `.` for the one the current folder is in.
    #[arg(long, default_value = ".")]
    worktree: String,
}

#[derive(Args, Debug)]
struct PreviewAt {
    /// The worktree: its path, or `.` for the one the current folder is in.
    #[arg(long, default_value = ".")]
    worktree: String,
}

#[derive(Args, Debug)]
struct PreviewSetArgs {
    /// Where the app opens: `https://feature.app.test`, `localhost:5173/admin`, or a port alone. Without a scheme, local names take http and others https. Leave it out to keep the URL (and port) already set and change only the Chrome profile.
    url: Option<String>,
    /// Which of the worktree's servers is the app, when more than one serves a page (a dev server and Storybook, say), or when a proxy's URL names none.
    #[arg(long)]
    port: Option<u16>,
    /// The Chrome profile it opens in, over its project's: the name Chrome's profile picker shows, the Google account signed in to it, or its folder (`Profile 2`). Kept when the URL changes.
    #[arg(long, value_name = "NAME")]
    chrome_profile: Option<String>,
    /// Open it in its project's Chrome profile again (or the default browser, when the project names none), not one of its own.
    #[arg(long, conflicts_with = "chrome_profile")]
    no_chrome_profile: bool,
    #[command(flatten)]
    at: PreviewAt,
}

#[derive(Args, Debug)]
struct WorktreesArgs {
    #[arg(long)]
    project: Option<String>,
    /// Only this bay: needs, working, unread, review, idle, merged.
    #[arg(long)]
    bay: Option<String>,
    /// Hidden ones too (worktrees outside every project that need nothing).
    #[arg(long)]
    all: bool,
    /// Only reusable ones (`codealong reuse`): where new work can start, or join the work under way.
    #[arg(long)]
    reusable: bool,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq)]
enum PlaceArg {
    Terminal,
    /// Nothing comes forward: Claude Code's background service, with no terminal until you attach one; any other agent in Codealong's tmux with no window until Show in opens one (a terminal opened behind your windows without tmux, or with `[apps] tmux = "never"`).
    Background,
    ClaudeApp,
    CodexApp,
    /// In Codealong itself, over the account's Agent Client Protocol adapter.
    Codealong,
}

/// Whether a first argument is one of the subcommands (hidden ones included), or asks for help
/// or the version. `main.rs` starts the app for anything else.
pub fn is_cli_arg(arg: &str) -> bool {
    use clap::CommandFactory;
    matches!(arg, "help" | "--help" | "-h" | "--version" | "-V") || Cli::command().get_subcommands().any(|c| c.get_name() == arg || c.get_all_aliases().any(|a| a == arg))
}

/// Whether a whole command line (program name first) is for the command rather than the app:
/// its first argument is a subcommand, help or the version, or one of the global flags, which
/// may come before the subcommand (`codealong --verbose todo add …`). A line that starts with
/// a global flag and names no subcommand still goes to the command, so clap says what's
/// missing instead of a second app starting.
pub fn is_cli(args: &[String]) -> bool {
    use clap::CommandFactory;
    let globals: Vec<String> = Cli::command().get_arguments().filter(|a| a.is_global_set()).filter_map(|a| a.get_long().map(|l| format!("--{l}"))).collect();
    match args.get(1) {
        Some(first) => is_cli_arg(first) || globals.contains(first),
        None => false,
    }
}

/// Reads the command line. A --pick of `session suggest` is a choice and, after it, why: clap
/// keeps an argument's values in one list, so which go together is read from its occurrences.
///
/// Free text may start with a hyphen, as agents quote commands in what they write (`--ff-only is
/// safe here`): an argument that takes it allows hyphens, so clap takes such a word as its value
/// rather than as an unknown flag. That works for an argument of one value. `session suggest`'s
/// replies take several, and allowing hyphens there would have them take the flags after them as
/// replies too, so its words are put in order first (`replies_last`).
fn parse_from<T: Into<std::ffi::OsString> + Clone>(args: impl IntoIterator<Item = T>) -> Result<Cli, clap::Error> {
    let matches = Cli::command().try_get_matches_from(replies_last(args.into_iter().map(Into::into).collect()))?;
    let mut cli = Cli::from_arg_matches(&matches)?;
    if let Cmd::Session { cmd: SessionCmd::Suggest(a) } = &mut cli.cmd {
        let picked: Vec<Vec<String>> = matches
            .subcommand_matches("session")
            .and_then(|m| m.subcommand_matches("suggest"))
            .and_then(|m| m.get_occurrences::<String>("picks"))
            .map(|o| o.map(|values| values.cloned().collect()).collect())
            .unwrap_or_default();
        a.picks = picked.iter().map(|p| p[0].clone()).collect();
        a.why = picked.iter().map(|p| p.get(1).cloned().unwrap_or_default()).collect();
    }
    Ok(cli)
}

/// `session suggest`'s words with its flags first and its session and replies after `--`, where
/// clap takes each word as it is. A flag is a word shaped like one (`--name`, `--name=value`,
/// `-x`); one the command doesn't have stays among the flags, for clap to turn down. Each flag
/// takes the values it needs, then up to as many more as it can that aren't shaped like flags,
/// and a --pick is given both of its own, an empty why where it has none, so that clap, letting
/// its values start with a hyphen, doesn't take the flag after it for its why. Any other command
/// line is left as it is.
fn replies_last(args: Vec<std::ffi::OsString>) -> Vec<std::ffi::OsString> {
    let Some(words) = args.iter().map(|a| a.to_str()).collect::<Option<Vec<&str>>>() else { return args };
    // The globals before the subcommands take no value, so the first two other words name them.
    let path: Vec<usize> = (1..words.len()).filter(|&i| !words[i].starts_with('-')).take(2).collect();
    if path.iter().map(|&i| words[i]).ne(["session", "suggest"]) {
        return args;
    }
    let mut cli = Cli::command();
    cli.build();
    let Some(suggest) = cli.find_subcommand("session").and_then(|s| s.find_subcommand("suggest")) else { return args };
    let flag_shaped = |w: &str| match w.strip_prefix("--") {
        Some(long) => long.split('=').next().is_some_and(|name| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')),
        None => w.len() == 2 && w.starts_with('-') && w.as_bytes()[1].is_ascii_alphabetic(),
    };
    let known = |w: &str| {
        suggest.get_arguments().find(|a| match w.strip_prefix("--") {
            Some(long) => a.get_long() == Some(long),
            None => w.strip_prefix('-').and_then(|s| s.chars().next()) == a.get_short(),
        })
    };
    let (mut flags, mut positional) = (Vec::new(), Vec::new());
    let mut rest = words[path[1] + 1..].iter().copied().peekable();
    while let Some(w) = rest.next() {
        if w == "--" {
            positional.extend(rest.by_ref());
        } else if !flag_shaped(w) {
            positional.push(w);
        } else {
            flags.push(w);
            let Some(range) = known(w).and_then(|a| a.get_num_args()) else { continue };
            let mut taken = 0;
            while taken < range.max_values() && rest.peek().is_some_and(|next| taken < range.min_values() || !flag_shaped(next)) {
                flags.extend(rest.next());
                taken += 1;
            }
            if w == "--pick" && taken == 1 {
                flags.push("");
            }
        }
    }
    let ahead = words[..=path[1]].iter().copied();
    ahead.chain(flags).chain(["--"]).chain(positional).map(Into::into).collect()
}

/// Runs the command line and returns the exit code: 0, 1 for an error, 2 for usage.
pub fn main(args: &[String]) -> i32 {
    let cli = match parse_from(args) {
        Ok(c) => c,
        Err(e) => {
            let _ = e.print();
            return if e.use_stderr() { 2 } else { 0 };
        }
    };
    // A hook needs none of what the client reads, and must never fail Claude Code's prompt.
    if let Cmd::Session { cmd: SessionCmd::Hook { event } } = &cli.cmd {
        session_hook(event);
        return 0;
    }
    // Its stdout is the harness's MCP connection, and it needs nothing the client reads.
    if let Cmd::Browser { cmd: BrowserCmd::Mcp { extra } } = &cli.cmd {
        return browser_mcp(extra);
    }
    if let Cmd::Bot { cmd: BotCmd::Mcp { bot, n } } = &cli.cmd {
        return mcp::bot_mcp(bot, *n);
    }
    // SAFETY: isatty reads a descriptor's kind and touches nothing.
    let json = !cli.table && (cli.json || unsafe { libc::isatty(1) } == 0);
    // A guard hook runs it before every command: one question to the server, no board.
    if let Cmd::Account { cmd: AccountCmd::Check { group, boundary } } = &cli.cmd {
        return account_check(group.as_deref(), boundary.as_deref(), json);
    }
    let mut client = Client::new(cli.verbose, starts_server(&cli.cmd), !json);
    let ran = run(cli.cmd, &mut client, json);
    // What it noted in the ledger itself, with no server to (usage it read), goes in first.
    crate::ledger::finish_notes();
    match ran {
        Ok(()) => 0,
        Err(e) => {
            if json {
                eprintln!("{}", serde_json::json!({ "error": format!("{e:#}") }));
            } else {
                eprintln!("error: {e:#}");
            }
            1
        }
    }
}

#[derive(Subcommand, Debug)]
enum AccountCmd {
    /// Which session runs this command (found as `whoami` finds it: `how` is `process`, `record` or `environment`, the last being a variable an agent can set itself), its account and harness, and who that account is signed in as: the provider's organization or workspace, the plan, whether the plan is under the provider's commercial terms (`commercial`; a Claude Team or Enterprise seat, a ChatGPT Business, Enterprise or Edu workspace), and whether the provider said so with the account's own sign-in (`verified`) or only its files did. Unknown is never commercial. `groups` are the routing groups the account is in, and `boundary` the boundary it qualifies for; with --group, `inGroup` says whether it's in that routing group (or boundary); with --boundary, `inBoundary` says whether it's in that boundary (`[[boundaries]]` in config.toml), which takes a verified commercial sign-in unless `require_commercial = false`. Codealong's server keeps the provider's answer for minutes and asks again at once when the account's files show another sign-in, so a hook can run it before every command. Exits 0 when a session runs it and it passes every asked check (or none was asked), 1 when it doesn't, 3 when no session runs it (a person's own terminal), 2 on an error.
    Check {
        /// A routing group (or boundary) the session's account must be in.
        #[arg(long)]
        group: Option<String>,
        /// A boundary (`[[boundaries]]`) the session's account must be in.
        #[arg(long)]
        boundary: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
enum BrowserCmd {
    /// An MCP server over stdio, for a harness's MCP settings (`"command": "codealong", "args": ["browser", "mcp"]`): Google's chrome-devtools-mcp, run with npx (Node.js has it) once the session first calls one of its tools (and stopped after 15 minutes without a browser call, starting again on the next one), connected to the Chrome you have open, with its sign-ins. Turn on remote debugging at chrome://inspect/#remote-debugging and allow the connection when Chrome asks, or set `[browser] allow_own_connections = true` for Codealong to allow its own (macOS, with Accessibility for Codealong). It connects to Chrome's default profile. The pages a session opens or acts on show on its card in Codealong, which brings each one back. Usage statistics are off, and pages open in the background. Arguments after `--` go to chrome-devtools-mcp (`-- --isolated` for a fresh profile, `-- --browser-url=http://127.0.0.1:9222` for a Chrome started with a debugging port).
    Mcp {
        /// chrome-devtools-mcp's own arguments.
        #[arg(last = true)]
        extra: Vec<String>,
    },
}

#[derive(Subcommand, Debug)]
enum ServerCmd {
    /// Start it, unless it's running, and say how it stands.
    Start,
    /// Stop it, and quit the app with it. The sessions Codealong runs itself are cut off, and carry on once it starts again (`[sessions] continue_after_restart`).
    Stop,
}

/// Whether a command starts the server when it isn't running: every one that reads or changes
/// what it holds, but not those that say how things stand or set up the files, nor a session's
/// start hook, which goes on without. On a Mac only an installed app's binary starts one by
/// itself: a server goes on running the binary that started it, and a debug build in a worktree
/// goes when the worktree does (`codealong server start` still starts one from it).
fn starts_server(cmd: &Cmd) -> bool {
    may_start_server() && !matches!(cmd, Cmd::Status | Cmd::Server { .. } | Cmd::Config { .. } | Cmd::Install(_) | Cmd::Whoami { context: true })
}

/// Whether a command may start Codealong's server when none answers: an installed copy's, unless
/// told not to (`NO_SERVER`).
fn may_start_server() -> bool {
    let installed = !crate::os::is_macos() || crate::serve::this_binary().is_some_and(|exe| crate::install::in_a_bundle(&exe));
    installed && std::env::var_os(NO_SERVER).is_none()
}

/// Set, a command never starts the server: it reads the files when none answers.
const NO_SERVER: &str = "CODEALONG_NO_SERVER";

fn run(cmd: Cmd, c: &mut Client, json: bool) -> Result<()> {
    match cmd {
        Cmd::Status => status(c, json),
        Cmd::Server { cmd } => server_cmd(cmd, json),
        Cmd::Accounts { devices: true, .. } => accounts_on_devices(json),
        Cmd::Accounts { boundaries: true, .. } => accounts_boundaries(c, json),
        Cmd::Accounts { usage, groups, .. } => accounts(c, usage, groups, json),
        Cmd::Account { cmd: AccountCmd::Check { group, boundary } } => std::process::exit(account_check(group.as_deref(), boundary.as_deref(), json)),
        Cmd::Mcp { service, tools } => mcp(c, service.as_deref(), tools, json),
        Cmd::Tokens { days, account, by } => tokens(c, days, account.as_deref(), by, json),
        Cmd::Analytics(args) => match args.cmd {
            Some(AnalyticsCmd::Prompts { limit }) => analytics_prompts(c, limit, json),
            Some(AnalyticsCmd::Tag { id, stance }) => analytics_tag(c, &id, &stance, json),
            None => analytics(c, args.days, args.account.as_deref(), json),
        },
        Cmd::Exp { cmd } => exp(cmd, c, json),
        Cmd::Archive { cmd } => archive_cmd(cmd, c, json),
        Cmd::Whoami { context } => whoami(c, context, json),
        Cmd::Todo { cmd } => todo(cmd, c, json),
        Cmd::Schedule { cmd } => schedule(cmd, c, json),
        Cmd::Orchestrator { cmd } => orchestrator(cmd, c, json),
        Cmd::Bot { cmd } => bot(cmd, c, json),
        Cmd::Sessions(args) => match args.cmd {
            Some(SessionsCmd::Team(args)) => team::list(c, args, json),
            Some(SessionsCmd::Find { query, filter }) => sessions(c, &filter, &query, json),
            Some(SessionsCmd::CloseIdle { after, archive, dry_run }) => close_idle(c, &after, archive, dry_run, json),
            None => sessions(c, &args.filter, &[], json),
        },
        Cmd::Session { cmd: SessionCmd::Show { key } } => session_show(c, &key, json),
        Cmd::Session { cmd: SessionCmd::Open { key } } => session_open(c, &key, json),
        Cmd::Session { cmd: SessionCmd::Share(args) } => team::share(c, args, json),
        Cmd::Team { cmd: TeamCmd::Ask(args) } => team::ask(c, args, json),
        Cmd::Session { cmd: SessionCmd::Send(args) } => session_send(c, args, json),
        Cmd::Session { cmd: SessionCmd::Pending { key } } => session_pending(c, &key, json),
        Cmd::Session { cmd: SessionCmd::Answer(a) } => {
            let answer = match a.answer {
                AnswerArg::Deny => api::Answer::Deny,
            };
            session_act(c, &a.key, api::SESSION_ANSWER, params::Answer { id: a.id, answer: Some(answer), ..Default::default() }, json)
        }
        Cmd::Session { cmd: SessionCmd::Stop { key } } => session_act(c, &key, api::SESSION_CANCEL, params::Session::default(), json),
        Cmd::Session { cmd: SessionCmd::Done { key, archive: _, keep_unread } } => session_done(c, &key, keep_unread, json),
        Cmd::Session { cmd: SessionCmd::Archive(a) } => session_archive(c, a, json),
        Cmd::Session { cmd: SessionCmd::Seen { key, note } } => session_seen(c, &key, note, json),
        Cmd::Session { cmd: SessionCmd::Transcript(a) } => session_transcript(c, &a, json),
        Cmd::Session { cmd: SessionCmd::Wait(a) } => session_wait(c, &a, json),
        Cmd::Session { cmd: SessionCmd::Suggest(a) } => session_suggest(c, a, json),
        Cmd::Session { cmd: SessionCmd::Tag(a) } => session_tag(c, a, json),
        Cmd::Session { cmd: SessionCmd::Label(a) } => session_label(c, a, json),
        Cmd::Session { cmd: SessionCmd::Raise(a) } => session_raise(c, a, json),
        Cmd::Session { cmd: SessionCmd::Urgent(a) } => session_urgent(c, a, json),
        Cmd::Session { cmd: SessionCmd::Loud(a) } => session_loud(c, a, json),
        Cmd::Session { cmd: SessionCmd::Page { note, check, .. } } => session_page(c, note, check, json),
        Cmd::Session { cmd: SessionCmd::Snooze { key, when } } => session_snooze(c, &key, &when, json),
        Cmd::Session { cmd: SessionCmd::Emblem(a) } => session_emblem(c, a, json),
        Cmd::Session { cmd: SessionCmd::Rename { key, name } } => session_act(c, &key, api::SESSION_RENAME, params::Rename { name, ..Default::default() }, json),
        Cmd::Session { cmd: SessionCmd::Fork { key, prompt, from: Some(cursor) } } => session_act(c, &key, api::SESSION_EDIT, params::Edit { cursor, prompt: prompt.unwrap_or_default(), ..Default::default() }, json),
        Cmd::Session { cmd: SessionCmd::Fork { key, prompt, from: None } } => session_act(c, &key, api::SESSION_FORK, params::Fork { prompt: prompt.unwrap_or_default(), ..Default::default() }, json),
        Cmd::Session { cmd: SessionCmd::Handoff(a) } => session_handoff(c, a, json),
        Cmd::Session { cmd: SessionCmd::Hook { event } } => {
            session_hook(&event);
            Ok(())
        }
        Cmd::Browser { cmd: BrowserCmd::Mcp { extra } } => std::process::exit(browser_mcp(&extra)),
        Cmd::Worktrees(args) => worktrees(c, &args, json),
        Cmd::Worktree { cmd: WorktreeCmd::Remove(a) } => worktree_remove(c, &a.worktree, a.dry_run, json),
        Cmd::Pr { cmd: PrCmd::Show { pr } } => pr_show(c, &pr, json),
        Cmd::Pr { cmd: PrCmd::Link(a) } => pr_link(c, &a, true, json),
        Cmd::Pr { cmd: PrCmd::Unlink(a) } => pr_link(c, &a, false, json),
        Cmd::Pr { cmd: PrCmd::Nudge(a) } => pr_nudge(c, &a, false, json),
        Cmd::Pr { cmd: PrCmd::Watch(a) } => pr_nudge(c, &a, true, json),
        Cmd::Pr { cmd: PrCmd::Review(a) } => pr_review(c, &a, json),
        Cmd::Pr { cmd: PrCmd::Snooze { pr, when } } => pr_snooze(c, &pr, &when, json),
        Cmd::Preview { cmd: PreviewCmd::Show(a) } => preview_show(c, &a.worktree, json),
        Cmd::Preview { cmd: PreviewCmd::Set(a) } => {
            // What's left out stays: the URL set (and its port, unless one is given), and the worktree's own profile.
            let chrome_profile = if a.no_chrome_profile { Some(None) } else { a.chrome_profile.map(Some) };
            preview_set(c, &a.at.worktree, crate::previews::Change { url: a.url, port: a.port.map(Some), chrome_profile, ..Default::default() }, json)
        }
        Cmd::Preview { cmd: PreviewCmd::Clear(a) } => preview_set(c, &a.worktree, crate::previews::Change { clear: true, ..Default::default() }, json),
        Cmd::Reuse { cmd: ReuseCmd::Show(a) } => reuse_show(c, &a.worktree, json),
        Cmd::Reuse { cmd: ReuseCmd::On(a) } => reuse_set(c, &a.worktree, true, json),
        Cmd::Reuse { cmd: ReuseCmd::Off(a) } => reuse_set(c, &a.worktree, false, json),
        Cmd::Start(args) => start_cmd(c, &args, json),
        Cmd::Project { cmd: ProjectCmd::Icon(a) } => project_icon(c, a, json),
        Cmd::Config { cmd } => config_cmd(cmd, json),
        Cmd::Install(args) => install(c, &args, json),
        Cmd::Devices { cmd } => devices_cmd(c, cmd, json),
        Cmd::Terminal { cmd } => terminal_cmd(c, cmd, json),
        Cmd::Present(args) => present::present(c, args, json),
        Cmd::Changes(args) => changes(c, &args, json),
        Cmd::Hygiene(args) => hygiene(c, &args, json),
        Cmd::Board { cmd } => board(cmd, c, json),
        Cmd::Dashboard { cmd } => dashboard(cmd, c, json),
        Cmd::Listen { cmd } => listen(cmd, c, json),
        Cmd::Canvas { cmd: CanvasCmd::Show(at) } => board(BoardCmd::Show(BoardShowArgs { board: None, at, layout: boards::Layout::Canvas }), c, json),
        Cmd::Canvas { cmd: CanvasCmd::Arrange(a) } => board(BoardCmd::Arrange(BoardArrangeArgs { board: None, at: a.at, plan: a.plan, rest: a.rest, show: a.show }), c, json),
        Cmd::Reference => {
            print!("{}", reference_text());
            Ok(())
        }
    }
}

/// Every subcommand's help, as the skill's reference. `scripts/skill-reference.sh` writes it to
/// `skills/codealong/references/reference.md`; a test checks the file is current.
pub fn reference_text() -> String {
    use clap::CommandFactory;
    fn walk(cmd: &mut clap::Command, path: &str, out: &mut String) {
        let name = cmd.get_name().to_string();
        let full = if path.is_empty() { name.clone() } else { format!("{path} {name}") };
        let mut help = Vec::new();
        cmd.write_long_help(&mut help).ok();
        let help = String::from_utf8_lossy(&help).trim_end().to_string();
        out.push_str(&format!("## {full}\n\n```\n{help}\n```\n\n"));
        let subs: Vec<String> = cmd.get_subcommands().filter(|c| !c.is_hide_set() && c.get_name() != "help").map(|c| c.get_name().to_string()).collect();
        for s in subs {
            let mut sub = cmd.find_subcommand_mut(&s).unwrap().clone();
            sub.build();
            walk(&mut sub, &full, out);
        }
    }
    let mut cmd = Cli::command().term_width(88);
    cmd.build();
    let mut out = String::from("# codealong command reference\n\nGenerated from `codealong --help` by `scripts/skill-reference.sh`. Don't edit by hand.\n\n");
    walk(&mut cmd, "", &mut out);
    out
}

/// A hook of the Codealong plugin's (plugin/hooks/hooks.json, and the `MessageDisplay` hook
/// install.rs adds there), or the ones Codealong puts in a Codex account
/// (`codex-permission-request`, `session-start:<harness>`, codex/hook.rs). An event that is a
/// harness's own is its adapter's to run (`Adapter::hook_runner`). Whatever goes wrong it prints
/// nothing, so the harness's own prompt stays the way to answer.
fn session_hook(event: &str) {
    let starting = event.strip_prefix("session-start:");
    let own = crate::harness::all().find_map(|a| a.hook_runner(event));
    if starting.is_none() && own.is_none() && !matches!(event, "chrome-ready" | "bot-compacted") {
        return;
    }
    let mut input = String::new();
    let read_ok = std::io::stdin().take(16 << 20).read_to_string(&mut input).is_ok();
    if let Some(harness) = starting {
        if read_ok {
            whoami::session_start(harness, &input);
        }
        return;
    }
    // Claude Code's `SessionStart` once it has compacted a session's conversation (its `compact`
    // matcher): a bot's session is handed its standing prompt again.
    if event == "bot-compacted" {
        if read_ok {
            whoami::bot_compacted("claude", &input);
        }
        return;
    }
    // The session's account folder, from the environment Claude Code gives its hooks.
    let home = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| crate::util::home().join(".claude"));
    if event == "chrome-ready" {
        crate::chrometabs::ensure_chrome_profile_for_home(&home);
        return;
    }
    if !read_ok {
        return;
    }
    let Ok(hook) = serde_json::from_str::<Value>(&input) else { return };
    if let Some(run) = own {
        run(&hook, &home);
    }
}

/// `text`, or the text of `file`, or of stdin when `file` is `-`.
fn read_text(text: Option<String>, file: Option<String>) -> Result<Option<String>> {
    if let Some(t) = text {
        return Ok(Some(t));
    }
    let Some(f) = file else { return Ok(None) };
    if f == "-" {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        return Ok(Some(s));
    }
    Ok(Some(std::fs::read_to_string(expand(&f)).with_context(|| format!("reading {f}"))?))
}

/// `text` with each file kept in Codealong's store and referred to on a line of its own after
/// it, as the app's windows attach them.
fn with_attachments(mut text: String, files: &[String]) -> Result<String> {
    for f in files {
        let kept = attachments::import(&expand(f))?;
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&kept.reference());
        text.push('\n');
    }
    Ok(text)
}

/// A value of an enum as its JSON spells it: `changes-requested`.
fn word(v: &impl Serialize) -> String {
    serde_json::to_value(v).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

// ---- shared bits ----

fn parse_since(s: &str) -> Result<Option<i64>> {
    if s == "all" {
        return Ok(None);
    }
    let (num, unit) = s.split_at(s.trim_end_matches(|c: char| c.is_ascii_alphabetic()).len());
    let n: i64 = num.parse().map_err(|_| anyhow!("--since is like 90m, 24h, 3d, or all, not {s}."))?;
    let ms = match unit {
        "m" => n * 60_000,
        "h" => n * 3_600_000,
        "d" => n * 86_400_000,
        "w" => n * 7 * 86_400_000,
        _ => bail!("--since is like 90m, 24h, 3d, or all, not {s}."),
    };
    Ok(Some(ms))
}

fn parse_status(s: &str) -> Result<Status> {
    serde_json::from_value(Value::String(s.to_lowercase())).map_err(|_| anyhow!("--status is needs, error, working, unread, idle or stopped, not {s}."))
}

fn lower_debug(v: &impl std::fmt::Debug) -> String {
    format!("{v:?}").to_lowercase()
}

/// `3m`, `2h`, `5d`; `now` under a minute.
fn ago(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    match s {
        0..=59 => "now".into(),
        60..=3599 => format!("{}m", s / 60),
        3600..=86_399 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86_400),
    }
}

fn print_json(v: &impl Serialize) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}

/// Columns padded to their widest cell, two spaces apart; the last column isn't padded.
fn table_text(head: &[&str], rows: Vec<Vec<String>>) -> String {
    let cols = head.len();
    let mut width = vec![0usize; cols];
    for row in std::iter::once(&head.iter().map(|h| h.to_string()).collect::<Vec<_>>()).chain(rows.iter()) {
        for (i, cell) in row.iter().enumerate().take(cols) {
            width[i] = width[i].max(cell.chars().count());
        }
    }
    let mut out = String::new();
    let line = |row: &[String], out: &mut String| {
        let mut parts = Vec::new();
        for (i, cell) in row.iter().enumerate().take(cols) {
            if i + 1 == cols {
                parts.push(cell.clone());
            } else {
                parts.push(format!("{cell:<w$}", w = width[i]));
            }
        }
        out.push_str(parts.join("  ").trim_end());
        out.push('\n');
    };
    line(&head.iter().map(|h| h.to_string()).collect::<Vec<_>>(), &mut out);
    if rows.is_empty() {
        out.push_str("(none)\n");
    }
    for r in &rows {
        line(r, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Session;
    use crate::todos::{self, Todo, TodoStatus};

    pub(super) use crate::caller::tests::boundary_cfg;

    #[test]
    fn paging_only_asks_for_the_caller_and_never_takes_keys_on_the_command_line() {
        let page = |args: &[&str]| Cli::try_parse_from([&["codealong", "session", "page"], args].concat()).map(|c| c.cmd);
        assert!(matches!(page(&["me", "--note", "Look now"]), Ok(Cmd::Session { cmd: SessionCmd::Page { note: Some(n), check: false, .. } }) if n == "Look now"));
        assert!(matches!(page(&["me", "--check"]), Ok(Cmd::Session { cmd: SessionCmd::Page { check: true, .. } })));
        assert!(page(&["other"]).is_err());
        assert!(page(&["me", "--device", "elsewhere"]).is_err());
        assert!(Cli::try_parse_from(["codealong", "config", "bark"]).is_ok());
        assert!(Cli::try_parse_from(["codealong", "config", "bark", "--server", "https://bark.example.com"]).is_ok());
        assert!(Cli::try_parse_from(["codealong", "config", "bark", "--key", "abc"]).is_err());
        assert!(Cli::try_parse_from(["codealong", "config", "apns", "AuthKey_ABC123DEFG.p8"]).is_ok());
        assert!(Cli::try_parse_from(["codealong", "config", "apns"]).is_err());
        assert!(page(&["me", "--provider", "bark"]).is_err());
        assert!(Cli::try_parse_from(["codealong", "config", "pushover", "--device", "phone"]).is_ok());
        assert!(Cli::try_parse_from(["codealong", "config", "pushover", "--device", "phone", "--token", "abc"]).is_err());
    }

    #[test]
    fn the_command_line_parses() {
        Cli::command().debug_assert();
        let cli = Cli::try_parse_from(["codealong", "todo", "add", "Fix the tests", "-l", "bug", "--worktree", "."]).unwrap();
        let Cmd::Todo { cmd: TodoCmd::Add(a) } = cli.cmd else { panic!() };
        assert_eq!((a.title.as_str(), a.label.as_slice(), a.worktree.as_deref()), ("Fix the tests", &["bug".to_string()][..], Some(".")));
        let cli = Cli::try_parse_from(["codealong", "sessions", "find", "vault", "evidence", "--account", "claude2", "--since", "3d"]).unwrap();
        let Cmd::Sessions(s) = cli.cmd else { panic!() };
        let Some(SessionsCmd::Find { query, filter }) = s.cmd else { panic!() };
        assert_eq!((query.join(" "), filter.account.as_deref(), filter.since.as_str()), ("vault evidence".into(), Some("claude2"), "3d"));
        let cli = Cli::try_parse_from(["codealong", "sessions", "--live", "--json"]).unwrap();
        assert!(cli.json && matches!(cli.cmd, Cmd::Sessions(SessionsArgs { cmd: None, .. })));
        assert!(Cli::try_parse_from(["codealong", "todo", "add"]).is_err());
        // A PR's nudge names the session told, or takes it over; turning it off names none.
        let cli = Cli::try_parse_from(["codealong", "pr", "nudge", "#12", "--session", "claude:claude:a", "--take"]).unwrap();
        let Cmd::Pr { cmd: PrCmd::Nudge(n) } = cli.cmd else { panic!() };
        assert_eq!((n.pr.as_str(), n.session.as_deref(), n.take, n.off), ("#12", Some("claude:claude:a"), true, false));
        assert!(Cli::try_parse_from(["codealong", "pr", "nudge", "#12", "--off"]).is_ok());
        assert!(Cli::try_parse_from(["codealong", "pr", "nudge", "#12", "--off", "--take"]).is_err());
        assert!(Cli::try_parse_from(["codealong", "pr", "nudge", "#12", "--off", "--session", "me"]).is_err());
        // Watching takes the same.
        let cli = Cli::try_parse_from(["codealong", "pr", "watch", "#12", "--take"]).unwrap();
        let Cmd::Pr { cmd: PrCmd::Watch(n) } = cli.cmd else { panic!() };
        assert_eq!((n.pr.as_str(), n.session, n.take, n.off), ("#12", None, true, false));
        assert!(Cli::try_parse_from(["codealong", "pr", "watch", "#12", "--off"]).is_ok());
        assert!(Cli::try_parse_from(["codealong", "pr", "watch", "#12", "--off", "--take"]).is_err());
        // A review by hand names its account, or goes on the one Settings names.
        let cli = Cli::try_parse_from(["codealong", "pr", "review", "acme/app#12", "--account", "cursor"]).unwrap();
        let Cmd::Pr { cmd: PrCmd::Review(r) } = cli.cmd else { panic!() };
        assert_eq!((r.pr.as_str(), r.account.as_deref()), ("acme/app#12", Some("cursor")));
        let cli = Cli::try_parse_from(["codealong", "pr", "review", "#12"]).unwrap();
        assert!(matches!(cli.cmd, Cmd::Pr { cmd: PrCmd::Review(PrReviewArgs { account: None, .. }) }));
        // The plugin's hook, under a subcommand every older app knows: one that doesn't know
        // `hook` fails with a usage error, where an unknown first word would start the app.
        let cli = Cli::try_parse_from(["codealong", "session", "hook", "permission-request"]).unwrap();
        assert!(matches!(cli.cmd, Cmd::Session { cmd: SessionCmd::Hook { ref event } } if event == "permission-request"));
        let cli = Cli::try_parse_from(["codealong", "session", "hook", "message-display"]).unwrap();
        assert!(matches!(cli.cmd, Cmd::Session { cmd: SessionCmd::Hook { ref event } } if event == "message-display"));
        let cli = Cli::try_parse_from(["codealong", "session", "hook", "chrome-ready"]).unwrap();
        assert!(matches!(cli.cmd, Cmd::Session { cmd: SessionCmd::Hook { ref event } } if event == "chrome-ready"));
        assert!(is_cli(&["codealong".into(), "session".into(), "hook".into()]));
        let cli = Cli::try_parse_from(["codealong", "todo", "move", "t-1", "--after", "t-2"]).unwrap();
        let Cmd::Todo { cmd: TodoCmd::Move(m) } = cli.cmd else { panic!() };
        assert_eq!((m.id.as_str(), m.after.as_deref(), m.top), ("t-1", Some("t-2"), false));
        assert!(Cli::try_parse_from(["codealong", "todo", "move", "t-1"]).is_err());
        assert!(Cli::try_parse_from(["codealong", "todo", "move", "t-1", "--top", "--bottom"]).is_err());
        let cli = Cli::try_parse_from(["codealong", "todo", "wait", "t-1", "--for", "Graham's letter"]).unwrap();
        let Cmd::Todo { cmd: TodoCmd::Wait(w) } = cli.cmd else { panic!() };
        assert_eq!((w.id.as_str(), w.what.as_deref()), ("t-1", Some("Graham's letter")));
        assert!(matches!(Cli::try_parse_from(["codealong", "todo", "ready", "t-1"]).unwrap().cmd, Cmd::Todo { cmd: TodoCmd::Ready { .. } }));
        assert!(Cli::try_parse_from(["codealong", "todo", "list", "--ready", "--waiting"]).is_err());
        let cli = Cli::try_parse_from(["codealong", "session", "send", "claude:claude2:abc", "Which test fails?", "--attach", "shot.png", "--attach", "run.log"]).unwrap();
        let Cmd::Session { cmd: SessionCmd::Send(s) } = cli.cmd else { panic!() };
        assert_eq!((s.key.as_str(), s.message.as_deref(), s.attach.len()), ("claude:claude2:abc", Some("Which test fails?"), 2));
        let cli = Cli::try_parse_from(["codealong", "session", "send", "abc", "--message-file", "-"]).unwrap();
        let Cmd::Session { cmd: SessionCmd::Send(s) } = cli.cmd else { panic!() };
        assert_eq!((s.message, s.message_file.as_deref(), s.now), (None, Some("-"), false));
        // Into the turn it's taking, as Send now does.
        let cli = Cli::try_parse_from(["codealong", "session", "send", "abc", "Production reads are refused to you", "--now"]).unwrap();
        let Cmd::Session { cmd: SessionCmd::Send(s) } = cli.cmd else { panic!() };
        assert!(s.now && !s.fyi);
        assert_eq!(session::send_params("hi".into(), s.fyi, s.now, String::new()), crate::actions::params::Send { text: "hi".into(), now: true, ..Default::default() });
        // To a bot, which takes messages only once its session's turn ends, the answer says so.
        assert_eq!(session::bot_sent_words(false), "Sent to the bot: it goes within a few seconds.");
        assert!(session::bot_sent_words(true).contains("never into the turn") && session::bot_sent_words(true).contains("--now"));
        // Nor to one that's paused, where it waits, unless it's its user's.
        let bots = crate::bots::File { bots: vec![crate::bots::Bot { id: "b-1".into(), slug: "atlas".into(), name: "Atlas".into(), paused: true, ..Default::default() }] };
        let to = |schedule: &str, codealong| crate::schedules::Fired { schedule: schedule.into(), codealong, by_hand: true, ..Default::default() };
        assert_eq!(bot::waits_words(&to("b-1", true), &bots).as_deref(), Some("Atlas is paused, so this waits until its user resumes it."));
        assert_eq!((bot::waits_words(&to("b-1", false), &bots), bot::waits_words(&to("b-2", true), &bots)), (None, None));
        let json = session::bot_sent_json(serde_json::json!({ "sent": { "fresh": false } }), true);
        assert!(json["notNow"].as_str().is_some_and(|w| w.contains("once its turn ends")) && json["sent"]["fresh"] == false);
        assert!(session::bot_sent_json(serde_json::json!({ "sent": {} }), false).get("notNow").is_none());
        assert!(Cli::try_parse_from(["codealong", "session", "send", "abc", "hi", "--message-file", "m.txt"]).is_err());
        // What the command does to a session is what a window does, through the app's actions.
        let cli = Cli::try_parse_from(["codealong", "session", "answer", "abc", "toolu_1", "deny"]).unwrap();
        let Cmd::Session { cmd: SessionCmd::Answer(a) } = cli.cmd else { panic!() };
        assert_eq!((a.key.as_str(), a.id.as_str()), ("abc", "toolu_1"));
        // Allowing is its user's to do.
        assert!(Cli::try_parse_from(["codealong", "session", "answer", "abc", "toolu_1", "allow"]).is_err());
        assert!(matches!(Cli::try_parse_from(["codealong", "session", "stop", "me"]).unwrap().cmd, Cmd::Session { cmd: SessionCmd::Stop { ref key } } if key == "me"));
        assert!(matches!(Cli::try_parse_from(["codealong", "session", "done", "me"]).unwrap().cmd, Cmd::Session { cmd: SessionCmd::Done { ref key, archive: false, keep_unread: false } } if key == "me"));
        assert!(matches!(Cli::try_parse_from(["codealong", "session", "done", "me", "--archive"]).unwrap().cmd, Cmd::Session { cmd: SessionCmd::Done { archive: true, keep_unread: false, .. } }));
        assert!(matches!(Cli::try_parse_from(["codealong", "session", "done", "me", "--keep-unread"]).unwrap().cmd, Cmd::Session { cmd: SessionCmd::Done { keep_unread: true, .. } }));
        // Handoff to another account or provider, with optional prompt, model, effort, place, --keep and --dry-run.
        let cli = parse_from(["codealong", "session", "handoff", "claude:claude:abc", "--to", "codex", "Finish the tests", "--model", "o3", "--effort", "high", "--in", "background", "--keep", "--dry-run"]).unwrap();
        let Cmd::Session { cmd: SessionCmd::Handoff(h) } = cli.cmd else { panic!() };
        assert_eq!(
            (h.key.as_str(), h.to.as_deref(), h.mcp.as_deref(), h.prompt.as_deref(), h.model.as_deref(), h.effort.as_deref(), h.place.as_deref(), h.keep, h.dry_run),
            ("claude:claude:abc", Some("codex"), None, Some("Finish the tests"), Some("o3"), Some("high"), Some("background"), true, true),
        );
        // Or targeting an MCP server/connector with --mcp (mutually exclusive with --to).
        let cli = parse_from(["codealong", "session", "handoff", "me", "--mcp", "slack", "Check #eng-ops"]).unwrap();
        let Cmd::Session { cmd: SessionCmd::Handoff(h) } = cli.cmd else { panic!() };
        assert_eq!((h.key.as_str(), h.to.as_deref(), h.mcp.as_deref(), h.prompt.as_deref()), ("me", None, Some("slack"), Some("Check #eng-ops")));
        assert!(Cli::try_parse_from(["codealong", "session", "handoff", "me", "--to", "codex", "--mcp", "slack"]).is_err());
        assert!(Cli::try_parse_from(["codealong", "session", "handoff", "abc"]).is_err());
        assert!(matches!(Cli::try_parse_from(["codealong", "session", "seen", "me", "--note", "Nothing new on the deploy"]).unwrap().cmd, Cmd::Session { cmd: SessionCmd::Seen { ref key, ref note } } if key == "me" && note.as_deref() == Some("Nothing new on the deploy")));
        assert!(matches!(Cli::try_parse_from(["codealong", "session", "seen", "me"]).unwrap().cmd, Cmd::Session { cmd: SessionCmd::Seen { note: None, .. } }));
        assert!(matches!(Cli::try_parse_from(["codealong", "session", "pending", "abc"]).unwrap().cmd, Cmd::Session { cmd: SessionCmd::Pending { .. } }));
        // A snooze's time is the words after the session, quoted or not; --wake takes none.
        let cli = Cli::try_parse_from(["codealong", "session", "snooze", "abc", "tomorrow", "2pm"]).unwrap();
        assert!(matches!(cli.cmd, Cmd::Session { cmd: SessionCmd::Snooze { ref key, ref when } } if key == "abc" && when.when == ["tomorrow", "2pm"] && !when.wake));
        assert!(matches!(Cli::try_parse_from(["codealong", "session", "snooze", "abc", "--wake"]).unwrap().cmd, Cmd::Session { cmd: SessionCmd::Snooze { ref when, .. } } if when.wake && when.until().unwrap().is_none()));
        let raise = |args: &[&str]| Cli::try_parse_from([&["codealong", "session", "raise"], args].concat()).map(|c| c.cmd);
        assert!(matches!(raise(&["abc", "--note", "the deploy waits on it"]), Ok(Cmd::Session { cmd: SessionCmd::Raise(RaiseArgs { ref key, ref note, lower: false }) }) if key == "abc" && note.as_deref() == Some("the deploy waits on it")));
        let urgent = |args: &[&str]| Cli::try_parse_from([&["codealong", "session", "urgent"], args].concat()).map(|c| c.cmd);
        assert!(matches!(urgent(&["me", "--note", "Checkout is down"]), Ok(Cmd::Session { cmd: SessionCmd::Urgent(UrgentArgs { off: false, note: Some(_), .. }) })));
        assert!(matches!(urgent(&["me", "--off"]), Ok(Cmd::Session { cmd: SessionCmd::Urgent(UrgentArgs { off: true, note: None, .. }) })));
        assert!(urgent(&["me"]).is_err() && urgent(&["abc", "--note", "x"]).is_err() && urgent(&["me", "--off", "--note", "x"]).is_err(), "it says why, and only of itself");
        assert!(matches!(raise(&["abc", "--lower"]), Ok(Cmd::Session { cmd: SessionCmd::Raise(RaiseArgs { lower: true, note: None, .. }) })));
        assert!(raise(&["abc", "--lower", "--note", "x"]).is_err());
        // Without a time, or with `auto`, it asks for auto-snooze; --wake conflicts with a time.
        assert!(matches!(Cli::try_parse_from(["codealong", "session", "snooze", "abc"]).unwrap().cmd, Cmd::Session { cmd: SessionCmd::Snooze { ref when, .. } } if when.is_auto()));
        assert!(matches!(Cli::try_parse_from(["codealong", "session", "snooze", "abc", "auto"]).unwrap().cmd, Cmd::Session { cmd: SessionCmd::Snooze { ref when, .. } } if when.is_auto()));
        assert!(Cli::try_parse_from(["codealong", "session", "snooze", "abc", "5pm", "--wake"]).is_err());
        let cli = Cli::try_parse_from(["codealong", "pr", "snooze", "northwind/app#12", "30m"]).unwrap();
        let Cmd::Pr { cmd: PrCmd::Snooze { pr, when } } = cli.cmd else { panic!() };
        assert_eq!(pr, "northwind/app#12");
        assert!(when.until().unwrap().is_some_and(|t| t > crate::util::now_ms()));
        // A tag says each thing by the board's names, and needs the prompt that was read.
        let cli = parse_from(["codealong", "session", "tag", "abc", "--landing", "pushed", "--finished", "yes", "--asks-you", "no", "--risk", "2", "--background", "polling", "--prompt-at", "4", "--note", "PR #12 is up"]).unwrap();
        assert!(matches!(cli.cmd, Cmd::Session { cmd: SessionCmd::Tag(ref a) } if a.landing.as_deref() == Some("pushed") && a.finished == Some(true) && a.asks_you == Some(false) && a.risk == Some(2) && a.background.as_deref() == Some("polling") && a.prompt_at == Some(4)));
        let cli = parse_from(["codealong", "session", "tag", "abc", "--ending", "handoff", "--prompt-at", "4"]).unwrap();
        assert!(matches!(cli.cmd, Cmd::Session { cmd: SessionCmd::Tag(ref a) } if a.ending.as_deref() == Some("handoff") && a.asks_you.is_none()));
        assert!(Cli::try_parse_from(["codealong", "session", "tag", "abc", "--ending", "done", "--prompt-at", "4"]).is_err());
        let cli = parse_from(["codealong", "session", "tag", "abc", "--waits-until", "thu 2pm", "--prompt-at", "4"]).unwrap();
        assert!(matches!(cli.cmd, Cmd::Session { cmd: SessionCmd::Tag(ref a) } if a.waits_until.as_deref() == Some("thu 2pm") && a.ending.is_none()));
        assert!(Cli::try_parse_from(["codealong", "session", "tag", "abc", "--clear", "--waits-until", "thu"]).is_err());
        // When its work goes on is read as a snooze's time is, and said with something an older
        // Mac knows too: alone, it would take the session's tag away there.
        {
            use crate::schedules::rule::tests::{ms, Fake};
            // Wednesday, 2026-11-11, 2:10 PM.
            let zone = Fake { offset_hours: -8, summer: None };
            let now = ms(&zone, 2026, 11, 11, 14, 10);
            let said = |args: &[&str]| {
                let Cmd::Session { cmd: SessionCmd::Tag(a) } = parse_from([&["codealong", "session", "tag", "abc", "--prompt-at", "4"][..], args].concat()).unwrap().cmd else { panic!() };
                tag_said(a, now, &zone)
            };
            let tag = said(&["--ending", "report", "--waits-until", "thu 2pm"]).unwrap();
            assert_eq!((tag.waits_until, tag.ending.as_deref(), tag.asks_you), (Some(ms(&zone, 2026, 11, 12, 14, 0)), Some("report"), Some(0.0)));
            assert_eq!(said(&["--asks-you", "no", "--waits-until", "mon"]).unwrap().waits_until, Some(ms(&zone, 2026, 11, 16, 9, 0)));
            // Said with how the reply ends, of which it's part: not alone, nor under another read.
            assert!(said(&["--waits-until", "thu"]).unwrap_err().to_string().starts_with("Say how its reply ends too"));
            assert!(said(&["--finished", "no", "--waits-until", "mon"]).unwrap_err().to_string().starts_with("Say how its reply ends too"));
            // Nor with a reply that asks: that waits on its user now, whatever Mac it's on.
            assert!(said(&["--ending", "question", "--waits-until", "mon"]).unwrap_err().to_string().contains("waits on them now"));
            assert!(said(&["--asks-you", "yes", "--waits-until", "mon"]).is_err());
            assert!(said(&["--ending", "handoff", "--waits-until", "mon"]).is_ok());
            assert!(said(&["--ending", "report", "--waits-until", "whenever"]).unwrap_err().to_string().starts_with("Couldn't read"));
            assert!(said(&["--note", "nothing read"]).unwrap_err().to_string().starts_with("Say something about it"));
            // A reply's words count from when it was written, as Jev counts them: one from 11 PM
            // last night that waits till tomorrow waited till this morning.
            let late = ms(&zone, 2026, 11, 10, 23, 0);
            let from_last_night = |when: &str| {
                let Cmd::Session { cmd: SessionCmd::Tag(a) } = parse_from(["codealong", "session", "tag", "abc", "--prompt-at", "4", "--ending", "report", "--waits-until", when]).unwrap().cmd else { panic!() };
                tag_said(a, late, &zone)
            };
            let tag = from_last_night("tomorrow 3pm").unwrap();
            assert_eq!((tag.waits_until, tag.waits_words.as_deref()), (Some(ms(&zone, 2026, 11, 11, 15, 0)), Some("tomorrow 3pm")), "with the words, for the session's Mac to read again");
            assert_eq!(from_last_night("20h").unwrap().waits_until, Some(ms(&zone, 2026, 11, 11, 19, 0)));
            assert_eq!(from_last_night("thu 15:00 utc").unwrap().waits_until, Some(ms(&zone, 2026, 11, 12, 7, 0)));
            // Whether it has passed is the session's Mac's to say, on its own clock: a time gone by
            // here can be still to come there, and one before the reply here, in a zone ahead of
            // the session's, still sends its words.
            assert_eq!(from_last_night("tomorrow").unwrap().waits_until, Some(ms(&zone, 2026, 11, 11, 9, 0)));
            let tag = from_last_night("today 3pm").unwrap();
            assert_eq!((tag.waits_until, tag.waits_words.as_deref()), (Some(ms(&zone, 2026, 11, 10, 15, 0)), Some("today 3pm")));
        }
        // The finished ones, alone or among what waits.
        let cli = parse_from(["codealong", "sessions", "--finished", "--waiting"]).unwrap();
        assert!(matches!(cli.cmd, Cmd::Sessions(ref a) if a.filter.finished && a.filter.waiting));
        assert!(Cli::try_parse_from(["codealong", "session", "tag", "abc", "--landing", "merged", "--prompt-at", "4"]).is_err());
        assert!(Cli::try_parse_from(["codealong", "session", "tag", "abc", "--risk", "4", "--prompt-at", "4"]).is_err());
        assert!(Cli::try_parse_from(["codealong", "session", "tag", "abc", "--finished", "maybe", "--prompt-at", "4"]).is_err());
        assert!(Cli::try_parse_from(["codealong", "session", "tag", "abc", "--finished", "yes"]).is_err(), "it needs the prompt that was read");
        assert!(matches!(Cli::try_parse_from(["codealong", "session", "tag", "abc", "--clear"]).unwrap().cmd, Cmd::Session { cmd: SessionCmd::Tag(ref a) } if a.clear));
        assert!(matches!(Cli::try_parse_from(["codealong", "session", "label", "abc", "--add", "release", "--add", "Bug", "--remove", "ui"]).unwrap().cmd, Cmd::Session { cmd: SessionCmd::Label(ref a) } if a.add == ["release", "Bug"] && a.remove == ["ui"]));
        assert!(Cli::try_parse_from(["codealong", "session", "label", "abc"]).is_err(), "a label to put on or take off");
        assert!(Cli::try_parse_from(["codealong", "session", "tag", "abc", "--clear", "--finished", "yes"]).is_err());
        // Picks stand in for replies, never beside them.
        let cli = parse_from(["codealong", "session", "suggest", "abc", "--pick", "Read only first", "--pending", "toolu_1", "--prompt-at", "4"]).unwrap();
        assert!(matches!(cli.cmd, Cmd::Session { cmd: SessionCmd::Suggest(ref a) } if a.picks == ["Read only first"] && a.why == [""] && a.replies.is_empty() && a.pending.as_deref() == Some("toolu_1")));
        // Each with why, where it says, after its choice.
        let cli = parse_from(["codealong", "session", "suggest", "abc", "--pick", "Lint", "Fast", "--pick", "Tests", "--pending", "toolu_1", "--prompt-at", "4"]).unwrap();
        assert!(matches!(cli.cmd, Cmd::Session { cmd: SessionCmd::Suggest(ref a) } if a.picks == ["Lint", "Tests"] && a.why == ["Fast", ""]));
        assert!(Cli::try_parse_from(["codealong", "session", "suggest", "abc", "Yes", "--pick", "Yes", "--pending", "toolu_1", "--prompt-at", "4"]).is_err());
        assert!(Cli::try_parse_from(["codealong", "session", "suggest", "abc", "--pick", "Yes", "--pending", "toolu_1"]).is_err(), "it needs the prompt that was read");
        assert!(Cli::try_parse_from(["codealong", "session", "suggest", "abc", "--pick", "Yes", "--prompt-at", "4"]).is_err(), "and the questions");
        let cli = Cli::try_parse_from(["codealong", "session", "rename", "abc", "Fix the flaky test"]).unwrap();
        assert!(matches!(cli.cmd, Cmd::Session { cmd: SessionCmd::Rename { ref name, .. } } if name == "Fix the flaky test"));
        assert!(Cli::try_parse_from(["codealong", "session", "rename", "abc"]).is_err());
        // An emblem: an emoji, a picture, one drawn from words or as it would be, put back, or only
        // asked about; one of them at a time.
        let emblem = |args: &[&str]| match Cli::try_parse_from(["codealong", "session", "emblem"].iter().chain(args).copied()).map(|c| c.cmd) {
            Ok(Cmd::Session { cmd: SessionCmd::Emblem(a) }) => Ok(a),
            Ok(other) => panic!("{other:?}"),
            Err(e) => Err(e),
        };
        assert_eq!(emblem(&["me", "--emoji", "🦜"]).unwrap().emoji.as_deref(), Some("🦜"));
        assert_eq!(emblem(&["me", "--picture", "~/kestrel.png"]).unwrap().picture.picture.as_deref(), Some("~/kestrel.png"));
        assert_eq!(emblem(&["me", "--draw", "a red shield with eyes"]).unwrap().picture.draw.as_deref(), Some("a red shield with eyes"));
        assert_eq!(emblem(&["me", "--draw"]).unwrap().picture.draw.as_deref(), Some(""), "drawn again, of the words it was drawn as");
        assert!(emblem(&["me", "--reset"]).unwrap().reset);
        let asked = emblem(&["me"]).unwrap();
        assert!(asked.emoji.is_none() && asked.picture.picture.is_none() && asked.picture.draw.is_none() && !asked.reset);
        for both in [&["me", "--emoji", "🦜", "--reset"][..], &["me", "--emoji", "🦜", "--draw"], &["me", "--picture", "a.png", "--draw", "x"], &["me", "--picture", "a.png", "--reset"]] {
            assert!(emblem(both).is_err(), "{both:?}");
        }
        // A bot's face, the same words.
        let edit = |args: &[&str]| match Cli::try_parse_from(["codealong", "bot", "edit", "kestrel"].iter().chain(args).copied()).map(|c| c.cmd) {
            Ok(Cmd::Bot { cmd: BotCmd::Edit(e) }) => Ok(e.options),
            Ok(other) => panic!("{other:?}"),
            Err(e) => Err(e),
        };
        assert_eq!(edit(&["--picture", "face.png"]).unwrap().face.picture.as_deref(), Some("face.png"));
        assert_eq!(edit(&["--draw", "a heron in a hat"]).unwrap().face.draw.as_deref(), Some("a heron in a hat"));
        assert!(edit(&["--reset-face"]).unwrap().reset_face);
        assert_eq!(edit(&["--drawn"]).unwrap().drawn, Some(true), "drawn in the background, as before");
        assert_eq!(edit(&["--emoji", "🦉", "--drawn=no"]).unwrap().emoji.as_deref(), Some("🦉"));
        for both in [&["--drawn", "--draw", "x"][..], &["--picture", "a.png", "--draw"], &["--reset-face", "--emoji", "🦉"], &["--reset-face", "--drawn=no"]] {
            assert!(edit(both).is_err(), "{both:?}");
        }
        assert!(matches!(Cli::try_parse_from(["codealong", "bot", "add", "Kestrel", "--draw", "a kestrel"]).unwrap().cmd, Cmd::Bot { cmd: BotCmd::Add(ref a) } if a.options.face.draw.as_deref() == Some("a kestrel")));
        let cli = Cli::try_parse_from(["codealong", "session", "fork", "abc"]).unwrap();
        assert!(matches!(cli.cmd, Cmd::Session { cmd: SessionCmd::Fork { prompt: None, .. } }));
        let cli = Cli::try_parse_from(["codealong", "session", "fork", "abc", "Try it with the cache off"]).unwrap();
        assert!(matches!(cli.cmd, Cmd::Session { cmd: SessionCmd::Fork { prompt: Some(ref p), from: None, .. } } if p.starts_with("Try")));
        let cli = Cli::try_parse_from(["codealong", "session", "fork", "abc", "Try it with the cache off", "--from", "18342"]).unwrap();
        assert!(matches!(cli.cmd, Cmd::Session { cmd: SessionCmd::Fork { prompt: Some(_), from: Some(18342), .. } }));
        // From a prompt, the copy needs what to start on in its place.
        assert!(Cli::try_parse_from(["codealong", "session", "fork", "abc", "--from", "18342"]).is_err());
    }

    #[test]
    fn free_text_may_start_with_a_hyphen() {
        // Agents quote commands in what they write: `--ff-only fails safely` is a note, not a flag.
        let cmd = |args: &[&str]| parse_from(["codealong"].iter().chain(args).copied()).unwrap().cmd;
        let suggest = |args: &[&str]| match cmd(&[&["session", "suggest", "abc"], args].concat()) {
            Cmd::Session { cmd: SessionCmd::Suggest(a) } => a,
            other => panic!("{other:?}"),
        };
        let a = suggest(&["--ff-only is fine", "-n first", "--note", "--ff-only fails safely", "--prompt-at", "4"]);
        assert_eq!((a.replies.as_slice(), a.note.as_deref(), a.prompt_at), (&["--ff-only is fine".to_string(), "-n first".to_string()][..], Some("--ff-only fails safely"), Some(4)));
        let a = suggest(&["Yes", "--note", "-", "--prompt-at", "4"]);
        assert_eq!((a.replies.as_slice(), a.note.as_deref()), (&["Yes".to_string()][..], Some("-")));
        // A pick's why, and a pick without one, which still ends at the flag after it.
        let a = suggest(&["--pick", "Merge", "--ff-only keeps it linear", "--pick", "Tests", "--pending", "toolu_1", "--prompt-at", "4"]);
        assert_eq!((a.picks.as_slice(), a.why.as_slice(), a.pending.as_deref()), (&["Merge".to_string(), "Tests".to_string()][..], &["--ff-only keeps it linear".to_string(), String::new()][..], Some("toolu_1")));
        let a = suggest(&["--pick", "-1", "--pending", "toolu_1", "--prompt-at", "4"]);
        assert_eq!((a.picks.as_slice(), a.why.as_slice()), (&["-1".to_string()][..], &[String::new()][..]));
        // Replies and flags in any order, globals among them; a flag it doesn't have is still
        // turned down rather than sent as a reply, and picks still stand in for replies.
        let a = suggest(&["Yes", "--prompt-at", "4", "--json", "- then push", "--note=--x"]);
        assert_eq!((a.replies.as_slice(), a.note.as_deref(), a.prompt_at), (&["Yes".to_string(), "- then push".to_string()][..], Some("--x"), Some(4)));
        let a = suggest(&["--prompt-at", "4", "--", "--ff-only"]);
        assert_eq!(a.replies, ["--ff-only"]);
        assert!(parse_from(["codealong", "session", "suggest", "abc", "Yes", "--notes", "x", "--prompt-at", "4"]).is_err());
        assert!(parse_from(["codealong", "session", "suggest", "abc", "Yes", "--pick", "Yes", "--pending", "t", "--prompt-at", "4"]).is_err());
        assert!(parse_from(["codealong", "session", "suggest", "abc", "--pick", "Yes", "--prompt-at", "4"]).is_err(), "picks need the questions");
        let Cmd::Session { cmd: SessionCmd::Tag(t) } = cmd(&["session", "tag", "abc", "--note", "--force was refused", "--prompt-at", "4"]) else { panic!() };
        assert_eq!((t.note.as_deref(), t.prompt_at), (Some("--force was refused"), Some(4)));
        let Cmd::Session { cmd: SessionCmd::Send(s) } = cmd(&["session", "send", "abc", "--no-verify is off the table", "--attach", "a.log"]) else { panic!() };
        assert_eq!((s.message.as_deref(), s.attach.as_slice()), (Some("--no-verify is off the table"), &["a.log".to_string()][..]));
        let Cmd::Session { cmd: SessionCmd::Send(s) } = cmd(&["session", "send", "abc", "--message-file", "-"]) else { panic!() };
        assert_eq!((s.message, s.message_file.as_deref()), (None, Some("-")));
        assert!(matches!(cmd(&["session", "rename", "abc", "-- draft"]), Cmd::Session { cmd: SessionCmd::Rename { ref name, .. } } if name == "-- draft"));
        assert!(matches!(cmd(&["session", "fork", "abc", "--dry-run it first"]), Cmd::Session { cmd: SessionCmd::Fork { prompt: Some(ref p), .. } } if p == "--dry-run it first"));
        let Cmd::Todo { cmd: TodoCmd::Add(a) } = cmd(&["todo", "add", "--strict mode for the parser", "-d", "- a list item", "--wait-for", "-", "-l", "bug"]) else { panic!() };
        assert_eq!((a.title.as_str(), a.description.as_deref(), a.wait_for.as_deref(), a.label.as_slice()), ("--strict mode for the parser", Some("- a list item"), Some("-"), &["bug".to_string()][..]));
        let Cmd::Todo { cmd: TodoCmd::Update(u) } = cmd(&["todo", "update", "t-1", "--title", "--strict mode", "-d", "-x drops it"]) else { panic!() };
        assert_eq!((u.title.as_deref(), u.description.as_deref()), (Some("--strict mode"), Some("-x drops it")));
        let Cmd::Todo { cmd: TodoCmd::Wait(w) } = cmd(&["todo", "wait", "t-1", "--for", "-rc2"]) else { panic!() };
        assert_eq!(w.what.as_deref(), Some("-rc2"));
        let Cmd::Start(s) = cmd(&["start", "--prompt", "--help isn't what I mean: fix the flag", "--account", "codex"]) else { panic!() };
        assert_eq!((s.prompt.as_deref(), s.account.as_str()), (Some("--help isn't what I mean: fix the flag"), "codex"));
        let Cmd::Terminal { cmd: TerminalCmd::Read(r) } = cmd(&["terminal", "read", "mg3", "--grep", "--verbose", "--wait", "10s"]) else { panic!() };
        assert_eq!((r.grep.as_deref(), r.wait.as_deref()), (Some("--verbose"), Some("10s")));
    }

    /// An orchestrator closing finished todos for its user didn't work on them (2026-10-14).
    #[test]
    fn a_todo_is_closed_without_linking_when_asked() {
        let cmd = |a: &[&str]| Cli::try_parse_from(std::iter::once("codealong").chain(a.iter().copied())).map(|c| c.cmd);
        assert!(matches!(cmd(&["todo", "done", "t-1"]), Ok(Cmd::Todo { cmd: TodoCmd::Done { no_link: false, .. } })));
        assert!(matches!(cmd(&["todo", "done", "t-1", "--no-link"]), Ok(Cmd::Todo { cmd: TodoCmd::Done { no_link: true, .. } })));
        let Ok(Cmd::Todo { cmd: TodoCmd::Update(u) }) = cmd(&["todo", "update", "t-1", "--status", "done", "--no-link"]) else { panic!() };
        assert!(u.no_link);
        assert!(cmd(&["todo", "update", "t-1", "--title", "x", "--no-link"]).is_err(), "--no-link goes with --status");
    }

    #[test]
    fn the_app_knows_its_own_subcommands() {
        for a in ["status", "todo", "sessions", "reference", "install", "config", "--help", "-V"] {
            assert!(is_cli_arg(a), "{a}");
        }
        for a in ["-psn_0_12345", "/Users/me/file.txt", "--snapshot", ""] {
            assert!(!is_cli_arg(a), "{a}");
        }
    }

    // It ends at the parse, before `main` makes a client, so no server, socket or window can hold
    // it up: check-release.sh asks a downloaded app for its version beside a running one.
    #[test]
    fn the_version_is_said_before_anything_can_wait() {
        let line = ["codealong", "--version"].map(String::from);
        assert!(is_cli(&line));
        let Err(said) = parse_from(&line) else { panic!("--version went on to run") };
        assert_eq!(said.kind(), clap::error::ErrorKind::DisplayVersion);
        assert!(!said.use_stderr(), "it exits 0");
    }

    #[test]
    fn global_flags_before_the_subcommand_still_mean_the_command() {
        let line = |a: &[&str]| std::iter::once("codealong").chain(a.iter().copied()).map(String::from).collect::<Vec<_>>();
        assert!(is_cli(&line(&["--verbose", "todo", "add", "x"])));
        assert!(is_cli(&line(&["--json", "sessions"])));
        assert!(is_cli(&line(&["--table"])));
        assert!(is_cli(&line(&["todo", "list"])));
        assert!(!is_cli(&line(&[])));
        assert!(!is_cli(&line(&["-psn_0_12345"])));
        assert!(!is_cli(&line(&["/Users/me/file.txt"])));
        assert!(Cli::try_parse_from(line(&["--verbose", "todo", "list"])).is_ok());
    }

    #[test]
    fn since_and_status_read_plainly() {
        assert_eq!(parse_since("90m").unwrap(), Some(90 * 60_000));
        assert_eq!(parse_since("3d").unwrap(), Some(3 * 86_400_000));
        assert_eq!(parse_since("all").unwrap(), None);
        assert!(parse_since("soon").is_err());
        assert_eq!(parse_status("Needs").unwrap(), Status::Needs);
        assert!(parse_status("busy").is_err());
        assert_eq!(parse_todo_status("in_progress").unwrap(), TodoStatus::InProgress);
        assert_eq!(ago(30_000), "now");
        assert_eq!(ago(5 * 3_600_000), "5h");
    }

    #[test]
    fn several_todos_start_on_one_prompt() {
        let t = |id: &str, title: &str, description: &str| Todo { private_copy: false, id: id.into(), project: String::new(), title: title.into(), description: description.into(), status: TodoStatus::Todo, labels: vec![], worktrees: vec![], sessions: vec![], created_at: 0, updated_at: 0, done_at: None, pending: vec![], depends_on: vec![], waiting: None, review: None, due: None, primary: None, archived_at: None, snoozed_until: None };
        let (a, b, c) = (t("t-a", " Fix the header ", "\nIt wraps.\n"), t("t-b", "Add a logout button", ""), t("t-c", "", "No title."));
        // The same text as `todosPrompt`'s test in src/todos.test.ts.
        let footer = "When one is ready for me to review, say so with `codealong todo review <id>`. When the work on one is merged or I say it's done, mark it done with `codealong todo done <id>`.";
        assert_eq!(todos::prompt_for(&[&a, &b], |_| false), format!("Work on these 2 todos:\n\n1. Fix the header\n\nIt wraps.\n\n2. Add a logout button\n\nThese are Codealong todos t-a (1) and t-b (2). {footer}"));
        assert!(todos::prompt_for(&[&a, &b, &c], |_| false).contains("3. Untitled\n\nNo title.\n\nThese are Codealong todos t-a (1), t-b (2) and t-c (3)."));
        assert_eq!(todos::prompt_for(&[&a], |_| false), todos::prompt(&a, false));
        let cli = Cli::try_parse_from(["codealong", "start", "--todo", "t-a", "--todo", "t-b"]).unwrap();
        let Cmd::Start(s) = cli.cmd else { panic!() };
        assert_eq!(s.todo, vec!["t-a".to_string(), "t-b".to_string()]);
        assert!(Cli::try_parse_from(["codealong", "start", "--todo", "t-a", "--prompt", "Fix it"]).is_err());
        // Taking a todo over is for starts on todos.
        assert!(Cli::try_parse_from(["codealong", "start", "--todo", "t-a", "--take"]).is_ok());
        assert!(Cli::try_parse_from(["codealong", "start", "--prompt", "Fix it", "--take"]).is_err());
    }

    #[test]
    fn a_helper_starts_on_a_prompt_and_is_waited_for() {
        let cli = Cli::try_parse_from(["codealong", "start", "--helper", "--prompt", "Review the diff", "--account", "codex"]).unwrap();
        let Cmd::Start(s) = cli.cmd else { panic!() };
        assert!(s.helper && s.place.is_none());
        // A helper works for an agent: no todo of its user's, none taken over.
        assert!(Cli::try_parse_from(["codealong", "start", "--helper", "--todo", "t-a"]).is_err());
        // Being told what it does is for helpers.
        let Cmd::Start(s) = Cli::try_parse_from(["codealong", "start", "--helper", "--report", "--prompt", "Review it"]).unwrap().cmd else { panic!() };
        assert!(s.helper && s.report);
        assert!(Cli::try_parse_from(["codealong", "start", "--report", "--prompt", "Review it"]).is_err());
        let cli = Cli::try_parse_from(["codealong", "session", "wait", "abc", "--timeout", "2h", "--since", "5"]).unwrap();
        let Cmd::Session { cmd: SessionCmd::Wait(w) } = cli.cmd else { panic!() };
        assert_eq!((w.key.as_str(), w.timeout.as_str(), w.since), ("abc", "2h", Some(5)));
        let Cmd::Session { cmd: SessionCmd::Wait(w) } = Cli::try_parse_from(["codealong", "session", "wait", "abc"]).unwrap().cmd else { panic!() };
        assert_eq!((w.timeout.as_str(), w.since), ("30m", None));
    }

    #[test]
    fn a_session_started_on_a_todo_is_told_of_its_primary_session() {
        let t = |id: &str, primary: Option<&str>| Todo { private_copy: false,
            id: id.into(),
            project: String::new(),
            title: "Fix the header".into(),
            description: String::new(),
            status: TodoStatus::InProgress,
            labels: vec![],
            worktrees: vec![],
            sessions: vec![],
            created_at: 0,
            updated_at: 0,
            done_at: None,
            pending: vec![],
            depends_on: vec![],
            waiting: None,
            review: None,
            due: None,
            primary: primary.map(|s| todos::Primary { session: s.into(), since: 0 }),
            archived_at: None,
            snoozed_until: None,
        };
        let (a, b) = (t("t-a", Some("claude:claude:s1")), t("t-b", None));
        // The same text as `todoPrompt`'s test in src/todos.test.ts.
        let footer = "This is Codealong todo t-a. When it's ready for me to review, say so with `codealong todo review t-a`. When the work is merged or I say it's done, mark it done with `codealong todo done t-a`.";
        // One that runs gets what this one finds; one that stopped left its records.
        assert_eq!(
            todos::prompt(&a, true),
            format!("Fix the header\n\n{footer}\n\nt-a's primary session is claude:claude:s1, which is running: send it what you find with `codealong session send claude:claude:s1 \"…\"` rather than do the same work.")
        );
        assert_eq!(todos::prompt(&a, false), format!("Fix the header\n\n{footer}\n\nSession claude:claude:s1 had t-a before you: `codealong session show claude:claude:s1` has its records."));
        // A todo no session has been on says nothing of one.
        assert!(!todos::prompt(&b, false).contains("session "));
        assert!(todos::prompt_for(&[&b, &a], |t| t.id == "t-a").ends_with("t-a's primary session is claude:claude:s1, which is running: send it what you find with `codealong session send claude:claude:s1 \"…\"` rather than do the same work."));
        let cli = Cli::try_parse_from(["codealong", "todo", "start", "t-a", "--take"]).unwrap();
        let Cmd::Todo { cmd: TodoCmd::Start { take, .. }, .. } = cli.cmd else { panic!() };
        assert!(take);
    }

    pub(super) fn session(key: &str, live: bool, visitor: Option<&str>) -> Session {
        Session { live, status_since: Some(0), visitor: visitor.map(String::from), ..crate::fixtures::session(key) }
    }

    pub(super) fn todo(id: &str, status: TodoStatus, sessions: &[&str], worktrees: &[&str]) -> Todo {
        let strings = |xs: &[&str]| xs.iter().map(|x| x.to_string()).collect();
        Todo { private_copy: false, id: id.into(), project: String::new(), title: id.to_uppercase(), description: String::new(), status, labels: vec![], worktrees: strings(worktrees), sessions: strings(sessions), created_at: 0, updated_at: 0, done_at: None, pending: vec![], depends_on: vec![], waiting: None, review: None, due: None, primary: None, archived_at: None, snoozed_until: None }
    }

    #[test]
    fn the_skill_reference_is_current() {
        let path = crate::fixtures::manifest_dir().join("../../../skills/codealong/references/reference.md");
        let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(on_disk == reference_text(), "skills/codealong/references/reference.md is out of date: run scripts/skill-reference.sh");
    }

    /// The guides an agent follows (`skills/codealong/`) show commands to run as they are: each one
    /// in a block of its own is a command this binary has, with options it takes.
    #[test]
    fn the_commands_the_skill_shows_are_ones_it_takes() {
        // A line in words as a shell has them, for what the guides write: spaces and quotes.
        fn words(line: &str) -> Vec<String> {
            let (mut out, mut word, mut quote) = (vec![], String::new(), None);
            for c in line.chars() {
                match (quote, c) {
                    (Some(q), _) if c == q => quote = None,
                    (None, '"' | '\'') => quote = Some(c),
                    (None, ' ') if word.is_empty() => {}
                    (None, ' ') => out.push(std::mem::take(&mut word)),
                    _ => word.push(c),
                }
            }
            out.extend(Some(word).filter(|w| !w.is_empty()));
            out
        }
        let skill = crate::fixtures::manifest_dir().join("../../../skills/codealong");
        let mut shown = 0;
        for file in ["SKILL.md", "references/setup.md"] {
            let text = std::fs::read_to_string(skill.join(file)).unwrap();
            for block in text.split("```bash\n").skip(1).filter_map(|b| b.split("```").next()) {
                for line in block.lines().map(str::trim).filter(|l| l.starts_with("codealong ")) {
                    shown += 1;
                    if let Err(e) = Cli::try_parse_from(words(line)) {
                        panic!("{file} shows a command that isn't one: {line}\n{e}");
                    }
                }
            }
        }
        assert!(shown > 0, "no command found in the skill's guides");
    }

    #[test]
    fn tables_line_up() {
        let text = table_text(&["A", "BB"], vec![vec!["x".into(), "y".into()], vec!["long".into(), "z".into()]]);
        assert_eq!(text, "A     BB\nx     y\nlong  z\n");
        assert!(table_text(&["A"], vec![]).contains("(none)"));
    }

    /// A command starts the server only when it reads or changes what it holds, and on a Mac only
    /// from an installed app's binary, which a test's isn't.
    #[test]
    fn only_an_installed_apps_command_starts_the_server_by_itself_on_a_mac() {
        use crate::os::{as_if, Os};
        let tokens = Cmd::Tokens { days: 30, account: None, by: TokensBy::Account };
        as_if(Os::MacOs, || assert!(!starts_server(&tokens)));
        as_if(Os::Linux, || {
            assert!(starts_server(&tokens));
            assert!(!starts_server(&Cmd::Status) && !starts_server(&Cmd::Whoami { context: true }));
            assert!(starts_server(&Cmd::Whoami { context: false }));
        });
    }
}
