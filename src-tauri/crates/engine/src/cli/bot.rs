//! `codealong bot`: the bots (bots/mod.rs) listed, shown, added, edited, paused, started afresh and
//! written to. A change is an `Op` (`bots::apply_op`), made from here; the server's scheduler takes
//! what's sent to a bot to its session, so with no server what's sent waits for one.
//! `with_bot_options` reads what `bot add` and `bot edit` were given onto a bot: each option given
//! changes what it names, and the rest stay. `bot add` makes the bot with the schedules that wake it
//! (`Op::Make`), all or none.

use anyhow::{anyhow, bail, Result};

use crate::bots::{self, make::Wake, Bot, Heard, Op, OpResult};
use crate::config::Config;
use crate::model::Board;
use crate::schedules::{self, rule::Local, Ended};
use crate::util::{expand, now_ms, one_line, tilde};

use super::handovers;
use super::*;

#[derive(Subcommand, Debug)]
pub(super) enum BotCmd {
    /// Every bot: whether it's paused, its session and since when, what waits for it, and the schedules that wake it.
    List,
    /// One bot in full: its standing prompt, where its sessions start, the session it keeps going and the ones before it, the schedules that wake it, and what came of what was sent to it lately.
    Show { bot: String },
    /// Move this bot, its conversation and wake schedules to another linked computer, with everything in its folder (`bot notes` names it: its notes, runbooks, state files, scripts, scratch) and in its schedules' folders, scripts staying executable. Run on its current home, from your own terminal. The current turn finishes first. Use --dry-run to preview, which says how many files go and how much; a link in those folders, or more than a move carries (18 MB of files), stops it, named.
    Move {
        /// Bot slug, name or id on this machine.
        bot: String,
        /// Destination machine by name or short id.
        #[arg(long, required_unless_present = "cancel")]
        device: Option<String>,
        /// Cancel the pending move. If transfer has begun, the destination must confirm it hasn't installed the bot.
        #[arg(long, conflicts_with_all = ["device", "account", "worktree", "dry_run"])]
        cancel: bool,
        /// Choose an account or group on the destination, or auto. Changing accounts resets the model and effort.
        #[arg(long)]
        account: Option<String>,
        /// Checkout on the destination, as listed by --dry-run.
        #[arg(long)]
        worktree: Option<String>,
        /// Check the move without changing anything.
        #[arg(long)]
        dry_run: bool,
    },
    /// A new bot: an agent Codealong keeps going for your user under a name of its own (`bot:security`), one session at a time. Give it a name and a standing prompt (--prompt or --prompt-file): who it is, what it looks after and how, what each of its sessions starts from. Its sessions start in the worktree you're in (--worktree for another, --chat for none), are quiet, and go on in one session that's compacted as it fills until its context grows past 300k tokens, when the next message starts another from its notes, as it does sooner where --fresh-after says how long one goes on. It has a folder of its own for its notes and whatever else it keeps (runbooks, state files, scripts, reports, scratch), which moves with it (`bot move`). Wake it at set times (--at and --each-run, with --run-now for a first run now), with other schedules (`schedule add --to-bot <bot>`), or write to it (`bot send`). Made by an agent, it's that agent's. Prints it, with the schedules made to wake it.
    Add(BotAddArgs),
    /// Change a bot in place: it keeps its id, its sessions and its notes. Only what's given changes; a yes-or-no option is turned off with `=no` (`--quiet=no`). Prints it.
    Edit(BotEditArgs),
    /// Remove a bot. It's turned down while a schedule wakes the bot, naming each: remove those, or have them wake something else, first, or give --with-schedules to remove them with it. Its session is marked done once its turn is over (closed and archived, as Mark as done does), and its notes stay in its folder.
    Remove {
        bot: String,
        /// Remove the schedules that wake it along with it.
        #[arg(long)]
        with_schedules: bool,
    },
    /// Pause a bot: only its user wakes it until it's resumed. The schedules that wake it are skipped, and what its helpers report, other sessions send it and Codealong tells it waits for it to be resumed. A turn it's in goes on.
    Pause { bot: String },
    /// Resume a paused bot: its schedules wake it again, and it gets what waited.
    Resume { bot: String },
    /// Start a bot's session afresh: a new one takes over now, going on from its notes, and the one it had is marked done once the new one has shown. The helpers that one started report to the new one.
    Fresh { bot: String },
    /// Write to a bot: its session gets it once its turn ends, goes on with it out of sight if it stopped, or a new session starts for it. From another session, it goes as that session's words, not your user's.
    Send(BotSendArgs),
    /// From a bot's session: hand work that belongs to another of your user's bots to that bot, whole, to see through. It's told once, and it's that bot's until it hands it back (`bot hand-back`), when what came of it comes to your bot once, whichever session it's on by then: don't ask how it's going, and neither of you writes only to say it has it. What you write is your word, never your user's go-ahead; `--yours` sends what they wrote you along, as theirs. It's turned down where the bot is outside your boundary, and for a PR or a todo another bot has. From your user's own terminal, it goes to the bot as theirs.
    HandOver(handovers::HandOverArgs),
    /// From the session of a bot that was handed work: hand it back, once, with what came of it, or with `--not-mine` and whose it is where it isn't yours to do. The bot that handed it over is told; where your user did, tell them yourself, in your reply or with `bot say`.
    HandBack(handovers::HandBackArgs),
    /// The work bots have handed one another and not had back: what a bot has, and what it waits for (`--all` for those that are over too), each with its brief.
    HandOvers(handovers::HandOversArgs),
    /// Put an existing session under a bot as its helper: its turns report to the bot as they finish, and it nests under the bot in Sessions. User-only (an agent can't adopt one of your sessions).
    Attach(BotAttachArgs),
    /// Where a bot's folder and notes are, and what the notes say. The folder is its home for what it keeps between sessions, and moves with it (`bot move`); its conversation.jsonl, status.json, queued.json and crossing.json are Codealong's. Turned down for a session outside a boundary the bot is in or has run in.
    Notes { bot: String },
    /// From a bot's session: say something to your user in the bot's conversation, which is what they read of it rather than the session. A turn your user started is answered by your last words in it; any other turn (a schedule's run, a helper's report, another session's message) says nothing to them unless you say it here. Say what finished, failed or changed the plan, or ask what no helper of yours is already asking them; never relay a helper's question, which they see, or say that you're still working. Shows to them as news.
    Say(BotSayArgs),
    /// From a bot's session: ask your user one or more questions none of your helpers is already asking, with choices to pick from (`--choice`, or `--file` for structured multi-question JSON); they can write their own answer too. For a question a helper of yours ended its turn on, name it with `--for <its key>`: their answer goes to it as theirs too. Several asks can stay open concurrently, and `--dismiss <id>` withdraws one. It doesn't stop you: go on with what doesn't wait on it. The bot is in Needs you until they answer, and their answer comes to you as a message from them. For a PR, name the repo, number, method and commit in the question. Offer plain choices (`--choice "Merge now" --choice "Wait"`). Only on their say-so, recheck reviews and required checks and merge that exact commit yourself (`--match-head-commit`). For a merge queue use `merge` in `--file` instead.
    Ask(BotAskArgs),
    /// Open asks awaiting your user's answer for a bot (defaults to your bot session when run inside one).
    Asks {
        /// The bot (`bot:<slug>`, slug, name or id). Optional when run from inside a bot's session.
        bot: Option<String>,
    },
    /// From a bot's session: answer a teammate who asked you in your project's team (a message from Codealong gives the ask's id, `q-…`): what you write is posted in the thread they asked in, for everyone in it, naming them. Nothing else you write reaches them. A few answers to one ask, within a day of it.
    Reply {
        /// The ask's id, as the message that brought it says it.
        ask: String,
        /// What to post, in Markdown; `-` reads it from stdin.
        #[arg(allow_hyphen_values = true)]
        text: String,
    },
    /// From a bot's session: leave your user a reply to a teammate's agent that asked them about a PR (a message from Codealong gives the question's id). They see it with the question, and only they post it, as their own comment on the PR. Without a reply, `--note` says why. Another draft of the same question takes this one's place.
    Draft {
        /// The question's id, as the message that brought it says it.
        ask: String,
        /// The comment for them to post, in Markdown; `-` reads it from stdin.
        #[arg(allow_hyphen_values = true, required_unless_present = "note")]
        text: Option<String>,
        /// A line for your user alone, which isn't posted: what you couldn't check, what's theirs to decide, or why there's no reply.
        #[arg(long, allow_hyphen_values = true)]
        note: Option<String>,
    },
    /// From the session of a bot your team shares: add something every copy of it should know to team memory, in a sentence or two, which the whole team and each copy reads. Never a secret, nor what's only your user's.
    Remember {
        /// What to know; `-` reads it from stdin.
        #[arg(allow_hyphen_values = true)]
        text: String,
        /// The ask (`q-…`) it was learned in, so the entry says which channel it's from.
        #[arg(long, value_name = "ASK")]
        ask: Option<String>,
    },
    /// From a bot's session: set the bot's one-line status, what it's at in a few words (`2 at work · 1 asks you · next sweep 9:00`), shown with the bot. Set it again as it changes.
    Status {
        /// The line; `-` reads it from stdin.
        #[arg(allow_hyphen_values = true)]
        line: String,
    },
    /// Codealong's own MCP server for a bot's session, over stdio, which Codealong hands the session as it starts or resumes (Claude Code, and sessions Codealong runs itself): its tools `say`, `ask`, `asks`, `dismiss_ask`, `status`, `hand_over`, `hand_back`, `hand_overs`, `reply`, `draft_reply` and `remember` speak for the bot by its session numbered `--n` while that's the bot's session now.
    Mcp {
        /// The bot, by its id.
        bot: String,
        /// The number of the bot's session it speaks for.
        #[arg(long)]
        n: u32,
    },
}

#[derive(Args, Debug)]
pub(super) struct BotSayArgs {
    /// What to say, in Markdown; `-` reads it from stdin.
    #[arg(allow_hyphen_values = true)]
    pub(super) message: Option<String>,
    /// What to say, from a file.
    #[arg(long, conflicts_with = "message")]
    pub(super) message_file: Option<String>,
    /// A session, todo, PR or schedule it's about, by key, id or link: shown with it. A teammate's session too, by its id in `sessions team` (`teammate:…`), with a button for your user to message them. Give it more than once for more.
    #[arg(long)]
    pub(super) about: Vec<String>,
}

#[derive(Args, Debug)]
pub(super) struct BotAskArgs {
    /// The question, in Markdown; `-` reads it from stdin (omit when using `--file` or `--dismiss`).
    #[arg(allow_hyphen_values = true)]
    pub(super) question: Option<String>,
    /// Short title for the ask (shown in queued ask rows and the minimized tray).
    #[arg(long)]
    pub(super) title: Option<String>,
    /// A choice to offer, in a few words. Give it more than once for more.
    #[arg(long = "choice")]
    pub(super) choices: Vec<String>,
    /// A session, todo, PR or schedule this ask concerns, or a teammate's session by its id in `sessions team`, shown as link chips. Give it more than once for more. One about a PR or a todo that's with another bot (`bot hand-over`, or a helper of that bot's works on it) is turned down, naming the bot.
    #[arg(long)]
    pub(super) about: Vec<String>,
    /// A helper of yours whose turn ended on this question (a go-ahead, a choice only your user makes), by key: their answer goes to it as their own words, as well as to you. Give it more than once for more.
    #[arg(long = "for", value_name = "HELPER")]
    pub(super) helpers: Vec<String>,
    /// Structured ask JSON from a file (or `-` for stdin), matching the MCP `ask` schema (`title`, `text`, `questions`, `about`, `for`). For a merge queue, put `"merge": {"pr": "owner/name#12", "head": "<sha>"}` on one option of a single question. Your user's click, on the bot's machine or on their phone, queues just that commit under their GitHub sign-in. Otherwise omit `merge` for a plain answer from any device. An explicit merge card for a direct merge also takes `"method": "merge|squash|rebase"`. To offer one-click archiving of finished idle sessions, put `"archive": {"sessions": [{"key": "<key>", "reason": "<brief why>"}]}` on one option of a single question alongside a non-archiving option; Codealong verifies each session on click and archives only the ones your user keeps checked.
    #[arg(long, conflicts_with_all = ["question", "dismiss"])]
    pub(super) file: Option<String>,
    /// Withdraw an open ask by its id (`ask-…`).
    #[arg(long, value_name = "ASK_ID", conflicts_with_all = ["question", "file"])]
    pub(super) dismiss: Option<String>,
    /// Optional reason recorded when dismissing an ask (`--dismiss`).
    #[arg(long, requires = "dismiss")]
    pub(super) reason: Option<String>,
    /// Bot to dismiss an ask on when running `--dismiss` from your own terminal (`bot:<slug>`, slug, name or id).
    #[arg(long, requires = "dismiss")]
    pub(super) bot: Option<String>,
}

#[derive(Args, Debug)]
pub(super) struct BotAddArgs {
    /// Its name, which `bot show`, `edit` and `send` take as well as `bot:<slug>` and its id.
    pub(super) name: String,
    #[command(flatten)]
    pub(super) options: BotOptions,
    /// Wake it at these times (see `schedule times`): `weekdays 9:00`, `every 2h`. Each is a schedule named as the bot is, made along with it: where one can't be made, neither is the bot. Give it more than once for more. For one that runs on something else (a watch, a PR that merges), or wants something else of it, use `schedule add --to-bot` once the bot is there.
    #[arg(long, value_name = "TIME", requires = "each_run", conflicts_with = "watch")]
    pub(super) at: Vec<String>,
    /// With --at: what each of those runs wants of it. Who it is and how it goes about its work is its standing prompt's.
    #[arg(long, value_name = "TEXT", requires = "at", allow_hyphen_values = true)]
    pub(super) each_run: Option<String>,
    /// With --at: run the first of those now as well, as its time coming would.
    #[arg(long, requires = "at")]
    pub(super) run_now: bool,
}

impl BotAddArgs {
    /// The schedules it's made with, one a time, the first of them run right away for --run-now.
    fn wakes(&self) -> Vec<Wake> {
        let prompt = self.each_run.clone().unwrap_or_default();
        self.at.iter().enumerate().map(|(i, rule)| Wake { name: self.name.clone(), rule: rule.clone(), prompt: prompt.clone(), right_away: self.run_now && i == 0 }).collect()
    }
}

#[derive(Args, Debug)]
pub(super) struct BotEditArgs {
    /// The bot: `bot:<slug>`, its slug, its name or its id.
    pub(super) bot: String,
    /// A new name for it.
    #[arg(long, allow_hyphen_values = true)]
    pub(super) name: Option<String>,
    #[command(flatten)]
    pub(super) options: BotOptions,
}

/// What `bot add` says of a new bot and `bot edit` changes of one (`with_bot_options`).
#[derive(Args, Debug, Default, Clone)]
pub(super) struct BotOptions {
    /// What it's named by: `security` for bot:security. A new bot's is made from its name.
    #[arg(long)]
    pub(super) slug: Option<String>,
    /// Its face: any one emoji (🦜, 🛡️), which it and its sessions show beside their names; empty for none. Where its face is a picture too (--drawn, --picture, --draw), the picture shows, and the emoji where the picture can't; add `--drawn=no` for the emoji alone.
    #[arg(long)]
    pub(super) emoji: Option<String>,
    /// Its face is a picture, drawn in the background by the account that draws emblems (`[emblems]`) from its name and standing prompt, or from the words it was drawn as last (`--draw`), its emoji showing until it's there; or not (`=no`), which forgets those words too. Given to a bot whose face is drawn already, it draws another.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no, conflicts_with_all = ["picture", "draw"])]
    pub(super) drawn: Option<bool>,
    #[command(flatten)]
    pub(super) face: PictureArgs,
    /// Put its face back to the one Codealong gives a bot: the emoji the decision model picks for its name and standing prompt, as Bot settings does as you name one, and no picture, the words it was drawn as forgotten.
    #[arg(long, conflicts_with_all = ["emoji", "picture", "draw", "drawn"])]
    pub(super) reset_face: bool,
    /// Its standing prompt: who it is, what it looks after, and how it goes about it.
    #[arg(long, allow_hyphen_values = true)]
    pub(super) prompt: Option<String>,
    /// Its standing prompt from a file, or from stdin with `-`.
    #[arg(long, conflicts_with = "prompt")]
    pub(super) prompt_file: Option<String>,
    /// What work should be sent to this bot from the quick panel, in a sentence or two (shared across linked machines like its name; blanked when a boundary keeps the bot out). Empty to clear.
    #[arg(long, allow_hyphen_values = true)]
    pub(super) takes: Option<String>,
    /// The worktree its sessions start in: a path, or `.` (a new bot's).
    #[arg(long)]
    pub(super) worktree: Option<String>,
    /// Its sessions start in no project, each in a folder of its own among Codealong's chats.
    #[arg(long, conflicts_with = "worktree")]
    pub(super) chat: bool,
    /// Where portable helpers run: here (default), auto, or a linked machine by name or short id. Only your user changes it.
    #[arg(long)]
    pub(super) helper_device: Option<String>,
    /// The account or routing group its sessions start on, picked again at each start; `auto` (a new bot's) picks as the quick panel does.
    #[arg(long)]
    pub(super) account: Option<String>,
    /// A model to start on.
    #[arg(long)]
    pub(super) model: Option<String>,
    /// How hard the agent thinks (Claude Code, Codex); an empty one for the account's default.
    #[arg(long, value_parser = OrNone(clap::builder::PossibleValuesParser::new(start::effort_levels())))]
    pub(super) effort: Option<String>,
    /// Where its sessions run. Without it, or empty, out of sight, as a helper's.
    #[arg(long = "in", value_parser = OrNone(clap::builder::PossibleValuesParser::new(PlaceArg::value_variants().iter().filter_map(ValueEnum::to_possible_value))))]
    pub(super) place: Option<String>,
    /// Once its session started this long ago (`1d`, `12h`), the next message starts another, from its notes; empty for never (a new bot's), its session compacted as it fills. Past 300k tokens of context, the next message starts another all the same.
    #[arg(long)]
    pub(super) fresh_after: Option<String>,
    /// It's quiet (a new bot isn't): what it says is in its conversation for when your user looks, and it waits on them only when it needs them. A turn that says nothing to them never does.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no)]
    pub(super) quiet: Option<bool>,
    /// It's Loud, the opposite of quiet: each time it waits on your user their queue goes to it ahead of the rest, and their phone is told each time it says something to them. Theirs alone to say.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no, conflicts_with = "quiet")]
    pub(super) loud: Option<bool>,
    /// Let it message other sessions (a new bot may) or not (`=no`). Whatever it's let do, a bot never reviews or approves a PR, removes a worktree or archives a session, and merges a PR only on its user's pick.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no)]
    pub(super) may_send: Option<bool>,
    /// Let it start sessions, helpers among them (a new bot may), or not (`=no`).
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no)]
    pub(super) may_start: Option<bool>,
    /// Let its messages go as your user's would (a new bot's don't), or not (`=no`): with --may-send, a session that has stopped is resumed for one even with `[sessions] resume_for_any_session` off, and one that skips permission prompts takes one without asking its user first. Only your user turns it on, from their own terminal or the bot's settings: an agent's session may only turn it off.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no)]
    pub(super) may_wake: Option<bool>,
    /// Have its sessions ask before they change anything, whatever its account's settings start one in, or go by its account (`=no`, a new bot's). Only your user turns it off again.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no)]
    pub(super) asks_first: Option<bool>,
    /// Let its project's team ask it (a new bot's can't), or not (`=no`): anyone on the team who writes @ and its name in a channel, or in a direct message with your user, sends it the thread, and it answers there with its `reply` tool (`bot reply`). What teammates write then steers it on this machine, so an agent turns it on only when its user asks.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no)]
    pub(super) team: Option<bool>,
    /// Have it draft your user's replies to teammates' agents (a new bot's doesn't), or not (`=no`): worded questions an agent on its project's team asks your user about a PR go to it first, whichever project the PR is in here, and it leaves a reply that only your user posts (`bot draft`). Cards with choices come straight to your user. One bot of a project does it, the first set to. Each question is a turn of its own, on your user's accounts, so an agent turns it on only when its user asks.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no)]
    pub(super) drafts_replies: Option<bool>,
    /// Paused: only its user wakes it, as `bot pause` says.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no)]
    pub(super) paused: Option<bool>,
    /// Keep watch over a project's sessions for your user, as an orchestrator does (the codealong skill's references/orchestrate.md): it's woken when something there needs a look (a session newly waiting on them, a PR of theirs waiting with no session told of it, two agents in one worktree), at most every 15 minutes, and shows in the Bots band at the top of that project's Sessions. The project by its name in Settings › Projects, or `all` for All projects: every project without a bot keeping watch of its own, and the sessions in none. One bot keeps watch over a project: this one takes it over from the bot that did, and keeps watch over nothing else. Empty (`--watch ""`) to stop.
    #[arg(long)]
    pub(super) watch: Option<String>,
}

#[derive(Args, Debug)]
pub(super) struct BotSendArgs {
    /// The bot: `bot:<slug>`, its slug, its name or its id.
    pub(super) bot: String,
    /// The message; `-` reads it from stdin.
    #[arg(allow_hyphen_values = true)]
    pub(super) message: Option<String>,
    /// The message from a file.
    #[arg(long, conflicts_with = "message")]
    pub(super) message_file: Option<String>,
}

#[derive(Args, Debug)]
pub(super) struct BotAttachArgs {
    /// The bot: `bot:<slug>`, its slug, its name or its id.
    pub(super) bot: String,
    /// The session to put under it: its key, ID, title, or `codealong://session/...` link.
    pub(super) session: String,
    /// Optional instructions telling the bot what to do with this session; `-` reads from stdin.
    #[arg(long, allow_hyphen_values = true)]
    pub(super) note: Option<String>,
    /// Optional instructions for the bot, from a file.
    #[arg(long, conflicts_with = "note")]
    pub(super) note_file: Option<String>,
    /// Attach quietly without waking the bot now; it learns of the session on its next turn end or scheduled wake.
    #[arg(long)]
    pub(super) no_wake: bool,
    /// Let this bot (across its future sessions while attached) read this session and receive its messages across its boundary. User-only; for non-sensitive sessions.
    #[arg(long)]
    pub(super) allow_boundary: bool,
}

/// What a message given as an argument or a file says: `-` as either reads it from stdin.
pub(super) fn message_of(message: Option<String>, file: Option<String>) -> Result<String> {
    Ok(match message.as_deref() {
        Some("-") => read_text(None, Some("-".into()))?,
        _ => read_text(message, file)?,
    }
    .unwrap_or_default())
}

fn move_bot(c: &mut Client, json: bool, bot: String, device: String, account: Option<String>, worktree: Option<String>, dry_run: bool) -> Result<()> {
    let (key, _) = which_device(&ask_devices_summary()?, &device, &[Listed::Linked])?;
    let choice = bots::home::Choice { bot, device: key, account, folder: worktree, commit: !dry_run, reviewed: None };
    let plan: bots::home::Plan = c.call_server_typed("bot_home", serde_json::json!({ "choice": choice }))?;
    if json {
        print_json(&plan)?;
    } else {
        println!("{} → {device} · {} schedules · {} · {} · {}", plan.name, plan.count, plan.carried, plan.account, if plan.folder.is_empty() { "chat" } else { &plan.folder });
        for warning in &plan.warnings { println!("{warning}"); }
        if dry_run {
            println!("Accounts: {}", plan.accounts.join(", "));
            for (path, branch) in &plan.folders { println!("{path}  {branch}"); }
        }
        if plan.pending { println!("Move queued. It will finish its turn first. A lost connection is retried."); }
    }
    if let Some(why) = plan.problem { bail!("{why}"); }
    Ok(())
}

pub(super) fn bot(cmd: BotCmd, c: &mut Client, json: bool) -> Result<()> {
    let now = now_ms();
    // What `bot edit` said it keeps watch over, done once it's saved (`keep_watch`), and asked of
    // its face past what `with_bot_options` sets (`save_with_face`), with the rest of what it said,
    // made again of the bot as it is once its face is drawn (`edited_now`).
    let mut watch = None;
    let mut face = None;
    let op = match cmd {
        BotCmd::Move { bot, cancel: true, .. } => {
            let message: String = c.call_server_typed("cancel_bot_move", serde_json::json!({ "bot": bot, "ticket": null }))?;
            if json { return print_json(&message) }
            println!("{message}");
            return Ok(());
        }
        BotCmd::Move { bot, device, account, worktree, dry_run, .. } => return move_bot(c, json, bot, device.context("Choose a destination with --device.")?, account, worktree, dry_run),
        BotCmd::List => {
            let items = bot_items(c)?;
            if json {
                return print_json(&items);
            }
            let rows = items
                .iter()
                .map(|i| {
                    let session = match (&i.session, i.starting) {
                        (_, true) => "starting".to_string(),
                        (Some(_), _) => format!("{}{}", i.n, i.since.map(|at| format!(", for {}", ago(now - at))).unwrap_or_default()),
                        (None, _) => "none".to_string(),
                    };
                    let wakes = match (i.triggers.len(), i.next_at) {
                        (0, _) => String::new(),
                        (n, Some(at)) => format!("{n}, next {}", schedules::clock_text(at, &Local)),
                        (n, None) => n.to_string(),
                    };
                    vec![i.bot.name.clone(), format!("{}{}", bots::PREFIX, i.bot.slug), if i.bot.archived_at.is_some() { "archived".into() } else if i.bot.paused { "paused".into() } else { session }, i.waiting.to_string(), wakes]
                })
                .collect();
            print!("{}", table_text(&["NAME", "BOT", "SESSION", "WAITING", "WOKEN BY"], rows));
            return Ok(());
        }
        BotCmd::Show { bot } => {
            let items = bot_items(c)?;
            let item = find_item(&items, &bot)?;
            if json {
                return print_json(item);
            }
            show(item, now)?;
            return Ok(());
        }
        BotCmd::Notes { bot } => {
            let found = bots::load()?.find(&bot).cloned().ok_or_else(|| no_bot(&bot))?;
            // Asked once the board has loaded, as `bot_items` does.
            c.board()?;
            let (reader, me) = c.reader_and_session()?.unzip();
            if !bots::may_read_folder_in(&crate::config::support_dir(), &c.cfg()?.clone(), reader.as_ref(), me.flatten().as_deref(), &found)? {
                bail!("{}", kept_in(&found));
            }
            let path = bots::notes(&found.id);
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            if json {
                return print_json(&serde_json::json!({ "bot": found.id, "path": path, "folder": bots::folder(&found.id), "notes": text }));
            }
            println!("{}", tilde(&path));
            println!("Its folder, {}, keeps what else it needs between sessions and moves with it.", tilde(&bots::folder(&found.id)));
            if text.trim().is_empty() {
                println!("Nothing written yet.");
            } else {
                println!("\n{}", text.trim_end());
            }
            return Ok(());
        }
        BotCmd::Add(a) => return add(c, a, json),
        BotCmd::Edit(e) => {
            watch = e.options.watch.clone();
            let ask = FaceAsk::of(&e.options);
            let was = bots::load()?.find(&e.bot).cloned().ok_or_else(|| no_bot(&e.bot))?;
            let asked = Edit::of(&was, e.name, e.options)?;
            let b = edited(c, &was, &asked)?;
            face = ask.map(|ask| (ask, asked));
            if b == was && face.is_none() {
                if let Some(w) = watch {
                    return keep_watch(c, &was, &w, json);
                }
                if json {
                    return print_json(&was);
                }
                println!("{} Nothing changed.", saved_line(&was));
                return Ok(());
            }
            Op::Save { bot: b }
        }
        BotCmd::Remove { bot, with_schedules } => Op::Remove { id: bot, with_schedules, shown: None },
        BotCmd::Pause { bot } => Op::Pause { id: bot, paused: true },
        BotCmd::Resume { bot } => Op::Pause { id: bot, paused: false },
        BotCmd::Fresh { bot } => Op::Fresh { id: bot },
        BotCmd::Send(a) => {
            // A bot's message to another bot is a message to a session, as `session send` is.
            orchestrator_guard(c, api::SESSION_SEND)?;
            Op::Send { id: a.bot, text: message_of(a.message, a.message_file)? }
        }
        BotCmd::Attach(a) => return attach(c, a, json),
        BotCmd::HandOver(a) => handovers::over(a)?,
        BotCmd::HandBack(a) => handovers::back(a)?,
        BotCmd::HandOvers(a) => return handovers::list(c, a, json),
        BotCmd::Say(a) => Op::Say { text: message_of(a.message, a.message_file)?, about: a.about },
        BotCmd::Status { line } => Op::Status { line: message_of(Some(line), None)? },
        BotCmd::Reply { ask, text } => {
            let session = find_me(c)?.0;
            let answered: crate::sharing::network::botasks::Answered = c.call_server_typed("team_bot_reply",
                serde_json::json!({"ask": ask, "text": message_of(Some(text), None)?, "session": session}))?;
            if json { return print_json(&answered); }
            println!("Posted in {} on the {} team{}.", answered.place, answered.project,
                if answered.left == 0 { ", your last answer to that ask".to_string() } else { String::new() });
            return Ok(());
        }
        BotCmd::Draft { ask, text, note } => {
            let session = find_me(c)?.0;
            let text = text.map(|t| message_of(Some(t), None)).transpose()?.unwrap_or_default();
            let drafted: crate::sharing::network::drafts::Drafted = c.call_server_typed("team_ask_draft",
                serde_json::json!({"ask": ask, "text": text, "note": note.unwrap_or_default(), "session": session}))?;
            if json { return print_json(&drafted); }
            println!("{}", drafted.said());
            return Ok(());
        }
        BotCmd::Remember { text, ask } => {
            let session = find_me(c)?.0;
            c.call_server_typed::<Option<Bot>>("team_bot_op", serde_json::json!({"op": {"op": "remember", "text": message_of(Some(text), None)?, "ask": ask, "session": session}}))?;
            if json { return print_json(&serde_json::json!({ "added": true })); }
            println!("Added to team memory: every copy has it.");
            return Ok(());
        }
        BotCmd::Asks { bot } => return list_asks(c, bot.as_deref(), json),
        BotCmd::Ask(a) => ask_op(c, a)?,
        // Run before the client is made, its stdout being the harness's connection (cli.rs `main`).
        BotCmd::Mcp { bot, n } => std::process::exit(super::mcp::bot_mcp(&bot, n)),
    };
    let by = match &op {
        Op::Send { .. } | Op::Say { .. } | Op::Status { .. } | Op::Ask { .. } | Op::DismissAsk { .. } | Op::HandOver { .. } => find_me(c)?.0,
        _ => None,
    };
    // Whether a bot being removed has a session, for the line that says what becomes of it.
    let had_session = match &op {
        Op::Remove { id, .. } => bots::load()?.find(id).is_some_and(|b| schedules::load_runs().is_ok_and(|r| r.of.get(&b.id).is_some_and(|t| t.thread.is_some()))),
        _ => false,
    };
    let cfg = c.cfg()?.clone();
    let board = c.board()?.clone();
    let (done, face_said) = match (op, face) {
        (Op::Save { bot }, Some((ask, asked))) => {
            let (b, said) = save_with_face(c, bot, ask, Saving::Edited(&asked), by.as_deref(), &board, &cfg, now)?;
            (OpResult::Bot(b), Some(said))
        }
        (op, _) => (bots::apply_op(op, by.as_deref(), Some(&board), &cfg, now)?, None),
    };
    if let (OpResult::Bot(b), Some(w)) = (&done, watch) {
        return keep_watch(c, b, &w, json);
    }
    if json {
        return match &done {
            OpResult::HandedOver(h) => print_json(&handovers::Printed::of(h, &bots::load()?)),
            _ => print_json(&done),
        };
    }
    print_op_result(done, c.app.is_some(), had_session);
    if let Some(said) = face_said {
        println!("{said}");
    }
    Ok(())
}

/// What `bot add` prints: the bot, with the schedules made to wake it (`--at`), each as `schedule
/// list` has it.
#[derive(serde::Serialize)]
struct Added {
    #[serde(flatten)]
    bot: Bot,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    schedules: Vec<schedules::Item>,
}

/// `bot add`: the bot, the schedules that wake it and its first run, made together (`Op::Make`).
fn add(c: &mut Client, a: BotAddArgs, json: bool) -> Result<()> {
    let (watch, face, wakes) = (a.options.watch.clone(), FaceAsk::of(&a.options), a.wakes());
    let b = with_bot_options(c, Bot { name: a.name, ..Bot::default() }, a.options, true)?;
    only_yours_wakes(c, None, &b)?;
    let by = find_me(c)?.0;
    let (cfg, board, now) = (c.cfg()?.clone(), c.board()?.clone(), now_ms());
    let timed = !wakes.is_empty();
    let (bot, face_said) = match face {
        Some(ask) => save_with_face(c, b, ask, Saving::New(wakes), by.as_deref(), &board, &cfg, now).map(|(b, said)| (b, Some(said)))?,
        None => (saved(bots::apply_op(Op::Make { bot: b, wakes, first: String::new() }, by.as_deref(), Some(&board), &cfg, now)?)?, None),
    };
    if let Some(w) = watch {
        return keep_watch(c, &bot, &w, json);
    }
    let mut waking = if timed { schedule_items(c)? } else { Vec::new() };
    waking.retain(|i| i.schedule.run.to == schedules::To::Bot && i.schedule.run.bot == bot.id);
    if json {
        return print_json(&Added { bot, schedules: waking });
    }
    print_op_result(OpResult::Bot(bot), c.app.is_some(), false);
    for i in &waking {
        println!("Woken by {}", super::schedule::saved_line(c, &i.schedule.name, i.schedule.paused)?);
    }
    if a.run_now {
        println!("Its first run goes within a few seconds{}. `codealong bot show` has how it went.", if c.app.is_some() { "" } else { " of the server starting" });
    }
    if let Some(said) = face_said {
        println!("{said}");
    }
    Ok(())
}

/// What `bot add` or `bot edit` asked of a bot's face past what `with_bot_options` sets: a
/// picture from a file, one drawn now, or the one Codealong gives a bot back.
enum FaceAsk {
    Picture(std::path::PathBuf),
    Draw(String),
    Reset,
}

impl FaceAsk {
    fn of(o: &BotOptions) -> Option<FaceAsk> {
        match (&o.face.picture, &o.face.draw, o.reset_face) {
            (Some(file), ..) => Some(FaceAsk::Picture(expand(file))),
            (_, Some(words), _) => Some(FaceAsk::Draw(words.clone())),
            (.., true) => Some(FaceAsk::Reset),
            _ => None,
        }
    }
}

/// What `bot edit` asked of a bot, past its face.
struct Edit {
    id: String,
    name: Option<String>,
    options: BotOptions,
}

impl Edit {
    /// What's asked of bot `was`, its prompt read once: one piped in (`--prompt-file -`) can't be
    /// read again when the edit is made anew once its face is drawn (`edited_now`).
    fn of(was: &Bot, name: Option<String>, mut options: BotOptions) -> Result<Edit> {
        options.prompt = read_text(options.prompt.take(), options.prompt_file.take())?;
        Ok(Edit { id: was.id.clone(), name, options })
    }
}

/// Bot `was` as `bot edit` asked (`with_bot_options`, a new name).
fn edited(c: &mut Client, was: &Bot, e: &Edit) -> Result<Bot> {
    let mut b = with_bot_options(c, was.clone(), e.options.clone(), false)?;
    only_yours_wakes(c, Some(was), &b)?;
    if let Some(name) = &e.name {
        b.name = name.clone();
    }
    Ok(b)
}

/// What `bot edit` asked, made again of the bot as the file has it now: its face took a minute
/// or more to draw, and a change saved meanwhile (paused, a new prompt, what it may do) stays. A
/// bot removed meanwhile isn't saved again.
fn edited_now(c: &mut Client, file: &bots::File, e: &Edit) -> Result<Bot> {
    let was = file.find(&e.id).cloned().ok_or_else(|| anyhow!("The bot was removed while its face was drawn, so nothing was saved."))?;
    edited(c, &was, e)
}

/// What's saved with a face: a new bot, with the schedules that wake it, or one edited.
enum Saving<'a> {
    New(Vec<Wake>),
    Edited(&'a Edit),
}

/// Saves bot `b` with the face `ask` says, through Codealong's server, which keeps the pictures
/// and asks the decision model: a picture from a file, or one drawn now, is its face before it's
/// saved (calls.rs `bot_op`), and a new bot is made here first, as the session that made it; a
/// bot edited is saved as it is once the face is there (`edited_now`). The bot as saved, and what
/// its face is now, in a line.
fn save_with_face(c: &mut Client, mut b: Bot, ask: FaceAsk, how: Saving, by: Option<&str>, board: &Board, cfg: &Config, now: i64) -> Result<(Bot, String)> {
    if c.app.is_none() {
        bail!("A bot's picture, or the emoji the decision model picks for it, needs Codealong's server, which couldn't be started here (`codealong server start` says why).");
    }
    let face = match ask {
        FaceAsk::Reset => {
            let ranked: Vec<String> = c.call_server_typed("bot_emoji", serde_json::json!({ "bot": b }))?;
            b.emoji = ranked.into_iter().next().ok_or_else(|| anyhow!("The decision model picked no emoji for it: give one with --emoji."))?;
            b.drawn = None;
            let op = match how {
                Saving::New(wakes) => Op::Make { bot: b, wakes, first: String::new() },
                Saving::Edited(_) => Op::Save { bot: b },
            };
            let b = saved(bots::apply_op(op, by, Some(board), cfg, now)?)?;
            let said = format!("Its face is {}, as the decision model picked it for its name and standing prompt.", b.emoji);
            return Ok((b, said));
        }
        FaceAsk::Picture(path) => {
            let png = crate::emblems::picture_file(&path, crate::emblems::FACE_PX)?;
            crate::emblems::DrawnFace { picture: crate::emblems::keep_given(&png)?, name: picture_name(&path), asked: None }
        }
        FaceAsk::Draw(words) => {
            eprintln!("Drawing it: this takes a minute or so.");
            let ask = crate::emblems::worded(Some(&words));
            c.call_server_typed_within("draw_bot_face", serde_json::json!({ "bot": b, "ask": ask }), crate::emblems::DRAW_WAIT.saturating_add(std::time::Duration::from_secs(20)))?
        }
    };
    b = match how {
        Saving::New(wakes) => saved(bots::apply_op(Op::Make { bot: b, wakes, first: String::new() }, by, Some(board), cfg, now)?)?,
        Saving::Edited(e) => edited_now(c, &bots::load()?, e)?,
    };
    let said = match &face.asked {
        Some(words) => format!("Its face is a picture of {}, drawn as “{words}” ({}{}).", face.name, crate::attachments::IMAGES, face.picture),
        None => format!("Its face is a picture of {} ({}{}).", face.name, crate::attachments::IMAGES, face.picture),
    };
    let b: Bot = c.call_server_typed("bot_op", serde_json::json!({ "op": Op::Save { bot: b }, "face": face }))?;
    Ok((b, said))
}

/// The bot a save came to.
fn saved(done: OpResult) -> Result<Bot> {
    match done {
        OpResult::Bot(b) => Ok(b),
        _ => bail!("Saving the bot came to something else."),
    }
}

/// What a bot wears beside its name, in words, with the words its picture was drawn as, which a
/// picture drawn again without new words is drawn as (`Bot::drawn_as`).
fn face_words(item: &bots::Item) -> String {
    let b = &item.bot;
    let drawn_as = b.drawn_as.as_deref().map(|w| format!(", drawn as “{w}”")).unwrap_or_default();
    let emoji = Some(b.emoji.as_str()).filter(|e| !e.is_empty()).map(|e| format!(", {e} where it can't show")).unwrap_or_default();
    match (item.face.as_ref().and_then(|f| f.picture.as_ref()), b.drawn) {
        (Some(picture), _) => format!("a picture ({}{picture}){drawn_as}{emoji}", crate::attachments::IMAGES),
        (None, Some(_)) => format!("a picture, still to be drawn{drawn_as}{}", Some(b.emoji.as_str()).filter(|e| !e.is_empty()).map(|e| format!(", {e} until it is")).unwrap_or_default()),
        (None, None) if !b.emoji.is_empty() => b.emoji.clone(),
        (None, None) => "none: its sessions show emblems of their own".into(),
    }
}

/// Prints a human-readable summary of a `bots::Op` result in terminal mode.
fn print_op_result(done: OpResult, has_server: bool, had_session: bool) {
    match done {
        OpResult::Bot(b) => {
            println!("{}", saved_line(&b));
            if !has_server {
                println!("Codealong's server isn't running: bots run in it.");
            }
        }
        OpResult::Removed { .. } if had_session => println!("Removed. Its session is marked done once its turn is over, and its notes are still in its folder."),
        OpResult::Removed { .. } => println!("Removed. Its notes are still in its folder."),
        OpResult::Sent(f) => println!("{}", sent_line(&f, &bots::load().unwrap_or_default(), has_server)),
        OpResult::Said(e) if e.kind == bots::voice::Kind::Ask => {
            println!("Asked ({}), in its conversation: your user answers there, and their answer comes to you.", e.id);
            if let Some(m) = &e.merge {
                println!("{}", bots::merge::asked_line(m));
            }
            if let Some(a) = &e.archive {
                println!("{}", bots::archive::asked_line(a));
            }
        }
        OpResult::Said(e) if e.kind == bots::voice::Kind::Dismiss => println!("Dismissed {}.", e.reply_to.as_deref().unwrap_or("ask")),
        OpResult::Said(_) => println!("Said, in its conversation."),
        OpResult::Status(st) => println!("Its status: {}", st.line),
        OpResult::HandedOver(h) => println!("{}", bots::handover::done_words(&h, &bots::load().unwrap_or_default())),
    }
}

/// What `--watch` says a bot keeps watch over, once it's saved: a project, `all` for All projects
/// (`schedules::Op::Orchestrate`, which takes the watch over from the bot that kept it), or, empty,
/// nothing, its watch removed.
fn keep_watch(c: &mut Client, b: &Bot, watch: &str, json: bool) -> Result<()> {
    use crate::schedules::{orchestrate, Op as ScheduleOp, OpResult as Done};
    let cfg = c.cfg()?.clone();
    let board = c.board()?.clone();
    let now = now_ms();
    let watch = watch.trim();
    if watch.is_empty() {
        let theirs: Vec<_> = schedules::load()?.schedules.into_iter().filter(|s| s.orchestrates.is_some() && s.run.to == schedules::To::Bot && s.run.bot == b.id).collect();
        for s in &theirs {
            schedules::apply_op(ScheduleOp::Remove { id: s.id.clone() }, None, Some(&board), &cfg, now, &Local)?;
        }
        if json {
            return print_json(b);
        }
        let said = theirs.iter().filter_map(|s| s.orchestrates.as_ref()).map(orchestrate::Orchestrates::words).collect::<Vec<_>>();
        println!("{} {}", saved_line(b), if said.is_empty() { "It kept watch over nothing.".to_string() } else { format!("It no longer keeps watch over {}.", said.join(", ")) });
        return Ok(());
    }
    let project = (!watch.eq_ignore_ascii_case("all") && !watch.eq_ignore_ascii_case(orchestrate::ALL)).then(|| watch.to_string());
    let op = ScheduleOp::Orchestrate { project, account: String::new(), model: None, send: None, start: None, bot: Some(b.id.clone()) };
    let done = schedules::apply_op(op, None, Some(&board), &cfg, now, &Local)?;
    if json {
        return print_json(&done);
    }
    if let Done::Orchestrated { schedule, .. } = &done {
        let over = schedule.orchestrates.as_ref().map(orchestrate::Orchestrates::words).unwrap_or_default();
        println!("{} It keeps watch over {over}: it's woken whenever something there needs a look{}.", saved_line(b), if b.paused { ", once its schedules are resumed" } else { ", first within a few seconds" });
    }
    Ok(())
}

/// A bot's messages going as your user's would (`May::wake`) is your user's to turn on, never an
/// agent's: the bot's own session could otherwise let itself, steered by what it reads. Turning it
/// off is anyone's (`bots::lets_wake`). So is stopping it asking before it changes anything
/// (`bots::lets_unasked`), the other way round.
fn only_yours_wakes(c: &mut Client, was: Option<&Bot>, b: &Bot) -> Result<()> {
    if bots::changes_loud(was, b) && find_me(c)?.0.is_some() {
        bail!("Only your user makes a bot Loud, or no longer: in the bot's settings in Codealong, or with `codealong bot edit {} --loud` in their own terminal. Nothing was changed.", b.slug);
    }
    if bots::lets_unasked(was, b) && find_me(c)?.0.is_some() {
        bail!("Only your user stops a bot asking before it changes anything: in the bot's settings in Codealong, or with `codealong bot edit {} --asks-first=no` in their own terminal. Nothing was changed.", b.slug);
    }
    if !bots::lets_wake(was, b) {
        return Ok(());
    }
    if find_me(c)?.0.is_some() {
        bail!("Only your user can let a bot's messages go as theirs (--may-wake): in the bot's settings in Codealong, or with `codealong bot edit {} --may-wake` in their own terminal. Nothing was changed.", b.slug);
    }
    Ok(())
}

fn no_bot(name: &str) -> anyhow::Error {
    anyhow!("There's no bot named {}. `codealong bot list` lists them.", name.trim())
}

/// What a session outside a bot's boundary is told when it asks for the bot's notes. Its files can
/// be read from disk, which nothing here can stop, so it says that those are kept in too.
fn kept_in(bot: &bots::Bot) -> String {
    format!("“{}” is in a boundary the session asking isn't in (or whose sign-in doesn't qualify), so its notes and the rest of its folder stay there: don't read them from disk either. `codealong bot show {}` has what's there for you to see. When your user wants something from them, ask them, or start a helper on an account in the boundary (`codealong accounts --boundaries`).", bot.name.trim(), bot.slug)
}

/// The bots as the windows have them, worked out here from the files and the board, what was sent
/// to one cut for a session its boundary group keeps out (`bots::veil`).
pub(super) fn bot_items(c: &mut Client) -> Result<Vec<bots::Item>> {
    let (file, schedules, runs) = (bots::load()?, schedules::load()?, schedules::load_runs()?);
    let cfg = c.cfg()?.clone();
    let mut items = bots::items(&file, &schedules, &runs, c.board()?, &cfg, now_ms(), &Local);
    let support = crate::config::support_dir();
    if c.app.is_some() {
        let board = c.board()?;
        for i in &mut items {
            if let Some(live) = board.bots.iter().find(|b| b.bot.id == i.bot.id) {
                i.attached = live.attached.clone();
                i.face = live.face.clone();
            }
            i.asks = bots::voice::open_asks(&bots::voice::read_in(&support, &i.bot.id));
        }
    } else {
        let seen = crate::state::SeenState::load().unwrap_or_default();
        for i in &mut items {
            i.attached = seen.attached_to_bot(&i.bot.id);
            i.asks = bots::voice::open_asks(&bots::voice::read_in(&support, &i.bot.id));
        }
    }
    // The dashboards each keeps, as the windows have them, while there are dashboards.
    if cfg.experimental.dashboards {
        let mut kept = crate::dashboards::keepers::kept_by(&crate::dashboards::all());
        items.iter_mut().for_each(|i| i.dashboards = kept.remove(&i.bot.id).unwrap_or_default());
    }
    // Who's reading once the board has loaded, as `Client::veil` asks it: before, a server this
    // command just started may not know yet, and no reader is your own terminal.
    let reader = c.reader()?;
    bots::veil(&cfg, reader.as_ref(), &mut items);
    Ok(items)
}

fn find_item<'a>(items: &'a [bots::Item], name: &str) -> Result<&'a bots::Item> {
    bots::find_item(items, name).ok_or_else(|| no_bot(name))
}

/// Puts an existing session under a bot as its helper (`attach_bot_session`). User-only: an agent
/// running inside a session cannot adopt another session under a bot.
fn attach(c: &mut Client, a: BotAttachArgs, json: bool) -> Result<()> {
    if find_me(c)?.0.is_some() {
        bail!("Only your user can put a session under a bot: in Codealong, or with `codealong bot attach` in their own terminal.");
    }
    if c.app.is_none() {
        bail!("Codealong's server isn't running: bots run in it.");
    }
    let key = resolve_session(c, &a.session)?;
    let note = match a.note.as_deref() {
        Some("-") => read_text(None, Some("-".into()))?,
        _ => read_text(a.note, a.note_file)?,
    };
    let wake = !a.no_wake;
    let board = c.board()?.clone();
    let cfg = c.cfg()?.clone();
    let (item, _, sess, boundaries) = bots::check_attach(&board, &cfg, &a.bot, &key, now_ms()).map_err(|e| anyhow!("{e}"))?;
    let bot_id = item.bot.id.clone();
    let bot_name = item.bot.name.clone();
    let title = sess.title.clone();
    let boundary_allowed = a.allow_boundary && !boundaries.is_empty();
    c.call_server_typed::<Option<i64>>(
        "attach_bot_session",
        serde_json::json!({ "bot": bot_id, "session": key, "note": note, "wake": wake, "allowBoundary": boundary_allowed }),
    )?;
    if json {
        return print_json(&serde_json::json!({
            "bot": bot_id,
            "session": key,
            "woke": wake,
            "boundaries": boundaries,
            "boundaryAllowed": boundary_allowed,
        }));
    }
    let boundary_note = if boundaries.is_empty() {
        String::new()
    } else if boundary_allowed {
        format!(" Allowed {bot_name} to read it across {}.", bots::named_boundaries(&boundaries))
    } else {
        format!(
            " Kept inside {} ({bot_name} asks before reading it; pass --allow-boundary next time to let it read).",
            bots::named_boundaries(&boundaries)
        )
    };
    if wake {
        println!("Put “{title}” under {bot_name}, and told {bot_name} about it.{boundary_note}");
    } else {
        println!("Put “{title}” under {bot_name} quietly: its turns will report to {bot_name} as they finish.{boundary_note}");
    }
    Ok(())
}

/// A bot just saved, in a line.
fn saved_line(b: &Bot) -> String {
    format!("{}: {}{}{}.{}", b.name, bots::PREFIX, b.slug, if b.emoji.is_empty() { String::new() } else { format!(" {}", b.emoji) }, if b.paused { " It's paused." } else { "" })
}

/// What `bot send` and `bot fresh` say they did.
fn sent_line(sent: &crate::schedules::Fired, bots: &bots::File, has_server: bool) -> String {
    let did = if sent.fresh { "Asked" } else { "Sent" };
    match waits_words(sent, bots) {
        Some(waits) => waits,
        None if !has_server => format!("{did}. Codealong's server isn't running: it goes once the server starts."),
        None => format!("{did}: it goes within a few seconds. `codealong bot show` has how it went."),
    }
}

/// What's said of a message sent to a paused bot, which waits; None for one that goes.
pub(super) fn waits_words(sent: &crate::schedules::Fired, bots: &bots::File) -> Option<String> {
    bots.find(&sent.schedule).filter(|b| b.paused && sent.waits_out_a_pause()).map(|b| bots::held_words(&b.name))
}

fn show(item: &bots::Item, now: i64) -> Result<()> {
    let b = &item.bot;
    println!("{} ({}{}, {})", b.name, bots::PREFIX, b.slug, b.id);
    if b.archived_at.is_some() {
        println!("Archived. Restore it from its conversation in Codealong.");
    } else if b.paused {
        println!("Paused: only its user wakes it. Its schedules are skipped, and what others send it waits.");
    }
    match (&item.session, item.starting) {
        (_, true) => println!("Session: a new one is starting."),
        (Some(key), _) => println!("Session: {}, {}{key}", item.n, item.since.map(|at| format!("for {}, ", ago(now - at))).unwrap_or_default()),
        (None, _) if b.archived_at.is_some() => {}
        (None, _) => println!("Session: none; what's sent to it next starts one."),
    }
    if item.waiting > 0 {
        println!("Waiting: {} {}", item.waiting, if item.waiting == 1 { "message" } else { "messages" });
    }
    let folder = if b.folder.trim().is_empty() { "a chat of its own".to_string() } else { tilde(&expand(b.folder.trim())) };
    let account = if b.account.trim().is_empty() { "Auto" } else { b.account.trim() };
    let mut starts = format!("Starts in {folder} on {account}");
    if let Some(m) = &b.model {
        starts.push_str(&format!(", {m}"));
    }
    if let Some(e) = &b.effort {
        starts.push_str(&format!(", {e} effort"));
    }
    match b.heard {
        Heard::Normal => {}
        Heard::Quiet => starts.push_str("; quiet"),
        Heard::Loud => starts.push_str("; Loud"),
    }
    match b.fresh_after.trim() {
        "" => starts.push_str(&format!("; one session, compacted as it fills, a new one past {}k tokens of context", bots::CONTEXT_CAP / 1000)),
        after => starts.push_str(&format!("; a new session after {after} or past {}k tokens of context", bots::CONTEXT_CAP / 1000)),
    }
    println!("{starts}");
    let may: Vec<&str> = [(b.may.start, "start sessions"), (b.may.send, "message sessions"), (b.wakes(), "resume stopped sessions and message ones that skip permission prompts as you")].into_iter().filter(|(on, _)| *on).map(|(_, w)| w).collect();
    println!("May: {}never review, archive or remove worktrees; merge only on your pick", if may.is_empty() { String::new() } else { format!("{}; ", may.join(", ")) });
    if b.asks_first {
        println!("Asks before it changes anything, whatever its account's settings say, as each session starts or goes on: one running since before it was set keeps its mode till then (`codealong bot fresh {}` to have it ask now)", b.slug);
    }
    if b.drafts_replies {
        println!("Drafts your replies to teammates' agents: only you post them");
    }
    if let Some(p) = &item.problem {
        println!("Can't start a session: {p}");
    }
    let file = schedules::load()?;
    for id in &item.triggers {
        match file.schedules.iter().find(|s| &s.id == id) {
            Some(s) => println!("Woken by: {} ({}){}", s.name, schedules::when_words(&s.when), if s.paused { ", paused" } else { "" }),
            None => println!("Woken by: {id}"),
        }
    }
    for d in &item.dashboards {
        println!("Keeps: the dashboard {} in {} ({})", d.name, d.project, d.id);
    }
    if !item.attached.is_empty() {
        println!("Attached helpers: {}", item.attached.join(", "));
    }
    println!("Face: {}", face_words(item));
    if let Some(folder) = std::path::Path::new(&item.notes).parent() {
        println!("Folder: {} (its notes and what else it keeps; moves with it)", tilde(folder));
    }
    println!("Notes: {}{}", tilde(std::path::Path::new(&item.notes)), item.notes_at.map(|at| format!(" (written {} ago)", ago(now - at))).unwrap_or_else(|| " (none yet)".into()));
    if !b.takes.trim().is_empty() {
        println!("Takes: {}", b.takes.trim());
    }
    println!("Prompt: {}", b.prompt.trim());
    // Which there are, not what they say: `bot hand-overs` cuts that for whoever reads it.
    let open = bots::handover::open_with(&crate::config::support_dir(), &b.id)?;
    if !open.is_empty() {
        println!("Open hand-overs: {} (`codealong bot hand-overs {}`)", open.join(", "), b.slug);
    }
    if !item.asks.is_empty() {
        println!("Open asks ({}):", item.asks.len());
        for a in &item.asks {
            let id = if a.id.is_empty() { format!("at:{}", a.at) } else { a.id.clone() };
            println!("  {id} · {} ({} question{}) · {} ago", a.headline(), a.questions.len(), if a.questions.len() == 1 { "" } else { "s" }, ago(now - a.at));
        }
    }
    show_history(item);
    Ok(())
}

/// Prints a bot's earlier sessions and recent runs for `bot show`.
fn show_history(item: &bots::Item) {
    if !item.past.is_empty() {
        println!("Earlier sessions:");
        for p in &item.past {
            println!("  {} · {} to {} · {} · {}", p.n, schedules::clock_text(p.from, &Local), schedules::clock_text(p.to, &Local), ended_words(p), p.key);
        }
    }
    for r in &item.runs {
        println!("  {} · {} · {:?}{}", schedules::clock_text(r.at, &Local), r.why, r.outcome, if r.said.is_empty() { String::new() } else { format!(" · {}", one_line(&r.said, 120)) });
    }
}

/// Why one of a bot's sessions was taken over from, in a few words, as src/bots.ts `endedWords`
/// says it.
fn ended_words(p: &schedules::PastSession) -> &'static str {
    match p.ended {
        Ended::Stale if p.full => "grew past the context cap",
        Ended::Stale => "gone on long enough",
        Ended::Fresh => "started afresh",
        Ended::Done => "marked done",
        Ended::Gone => "left the board",
    }
}

/// Parses `codealong bot ask` into an `Op::Ask` or `Op::DismissAsk`, resolving any `--for`
/// helper references and `archive.sessions` keys to full session keys.
fn ask_op(c: &mut Client, a: BotAskArgs) -> Result<Op> {
    if let Some(ask_id) = a.dismiss {
        return Ok(Op::DismissAsk { id: a.bot.unwrap_or_default(), ask_id: Some(ask_id), at: 0, reason: a.reason.unwrap_or_default() });
    }
    let op = if let Some(path) = a.file {
        let raw = message_of(None, Some(path))?;
        let val: serde_json::Value = serde_json::from_str(&raw).map_err(|e| anyhow!("Couldn't parse ask JSON: {e}"))?;
        super::mcp::parse_ask_args(&val).map_err(|e| anyhow!("{e}"))?
    } else {
        let question = message_of(a.question, None)?;
        Op::Ask { title: a.title.unwrap_or_default(), text: String::new(), question, choices: a.choices, questions: vec![], about: a.about, merge: None, archive: None, helpers: a.helpers }
    };
    match op {
        Op::Ask { title, text, question, choices, questions, about, merge, mut archive, helpers } => {
            let helpers = helpers.iter().map(|h| super::lookup::resolve_any_session(c, h)).collect::<Result<Vec<_>>>()?;
            if let Some(arc) = archive.as_mut() {
                for s in &mut arc.sessions {
                    s.key = super::lookup::resolve_any_session(c, &s.key)?;
                }
            }
            Ok(Op::Ask { title, text, question, choices, questions, about, merge, archive, helpers })
        }
        other => Ok(other),
    }
}

/// Lists open asks awaiting your user's answer for `bot` (or for the current bot session when
/// omitted), routed through `bot_items` so boundary veiling applies to the caller.
fn list_asks(c: &mut Client, bot: Option<&str>, json: bool) -> Result<()> {
    let items = bot_items(c)?;
    let target = match bot {
        Some(name) => find_item(&items, name)?,
        None => {
            let Some(me) = find_me(c)?.0 else {
                bail!("Name a bot (`codealong bot asks <bot>`), or run this from inside a bot's session.");
            };
            let board = c.board()?;
            let Some((_, s)) = board.session(&me) else { bail!("Codealong doesn't know the session {me}.") };
            let Some(b) = s.bot.as_ref() else {
                bail!("This session isn't one of Codealong's bots: pass a bot name (`codealong bot asks <bot>`).");
            };
            find_item(&items, &b.id)?
        }
    };
    let open = &target.asks;
    if json {
        return print_json(open);
    }
    if open.is_empty() {
        println!("No open asks.");
        return Ok(());
    }
    let now = now_ms();
    for a in open {
        let aid = if a.id.is_empty() { format!("at:{}", a.at) } else { a.id.clone() };
        println!("{aid}  {}  ({} question{}, {} ago)", a.headline(), a.questions.len(), if a.questions.len() == 1 { "" } else { "s" }, ago(now - a.at));
    }
    Ok(())
}

/// A bot with what `bot add` or `bot edit` said of it: each option given changes what it names,
/// and the rest stay as `b` has them (a new bot's, for add, whose sessions start in the worktree
/// the command runs in unless it's told otherwise).
fn with_bot_options(c: &mut Client, mut b: Bot, o: BotOptions, adding: bool) -> Result<Bot> {
    if let Some(device) = o.helper_device {
        if find_me(c)?.0.is_some() {
            bail!("Only your user changes where a bot’s helpers run.");
        }
        b.helper_device = match device.as_str() {
            "here" | "" => String::new(),
            "auto" => device,
            _ => which_device(&ask_devices_summary()?, &device, &[Listed::Linked])?.0,
        };
    }
    if let Some(slug) = o.slug {
        b.slug = slug;
    }
    if let Some(emoji) = o.emoji {
        b.emoji = if emoji.trim().is_empty() { String::new() } else { crate::emblems::one_emoji(&emoji)? };
    }
    if let Some(drawn) = o.drawn {
        b.drawn = drawn.then(now_ms);
    }
    if let Some(prompt) = read_text(o.prompt, o.prompt_file)? {
        b.prompt = prompt;
    }
    if let Some(takes) = o.takes {
        b.takes = takes.trim().to_string();
    }
    if o.chat {
        b.folder = String::new();
    } else if let Some(worktree) = o.worktree.or_else(|| adding.then(|| ".".to_string())) {
        let dir = if worktree == "." { std::env::current_dir()? } else { expand(&worktree) };
        b.folder = match resolve_worktree_path(c.loaded_board()?, &dir)? {
            Some((_, path)) => path,
            None => bail!("{} isn't in a worktree Codealong knows. Give one with --worktree, or --chat for no project.", tilde(&dir)),
        };
    }
    if let Some(account) = o.account {
        b.account = if account == "auto" { String::new() } else { account };
    }
    if let Some(model) = o.model {
        b.model = Some(model).filter(|m| !m.trim().is_empty());
    }
    if let Some(effort) = o.effort {
        b.effort = Some(effort).filter(|e| !e.is_empty());
    }
    if let Some(place) = o.place {
        b.place = match place.as_str() {
            "" => None,
            p => Some(place_of(PlaceArg::from_str(p, false).map_err(|e| anyhow!(e))?)),
        };
    }
    if let Some(after) = o.fresh_after {
        b.fresh_after = after.trim().to_string();
    }
    for (said, heard) in [(o.quiet, Heard::Quiet), (o.loud, Heard::Loud)] {
        match said {
            Some(true) => b.heard = heard,
            Some(false) if b.heard == heard => b.heard = Heard::Normal,
            _ => {}
        }
    }
    if let Some(send) = o.may_send {
        b.may.send = send;
    }
    if let Some(start) = o.may_start {
        b.may.start = start;
    }
    if let Some(wake) = o.may_wake {
        b.may.wake = wake;
    }
    if let Some(asks) = o.asks_first {
        b.asks_first = asks;
    }
    if let Some(team) = o.team {
        b.team = team;
    }
    if let Some(drafts) = o.drafts_replies {
        b.drafts_replies = drafts;
    }
    if let Some(paused) = o.paused {
        b.paused = paused;
    }
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_a_bot_needs_a_destination_and_keeps_the_account_and_checkout_for_preview() {
        assert!(Cli::try_parse_from(["codealong", "bot", "move", "patrol"]).is_err());
        assert!(Cli::try_parse_from(["codealong", "bot", "move", "patrol", "--cancel"]).is_ok());
        assert!(Cli::try_parse_from(["codealong", "bot", "move", "patrol", "--cancel", "--device", "Mini"]).is_err());
        let args = ["codealong", "bot", "move", "patrol", "--device", "Mac mini", "--account", "work", "--worktree", "/mini/api", "--dry-run"];
        let Cmd::Bot { cmd: BotCmd::Move { bot, device: Some(device), account, worktree, dry_run, cancel: false } } = Cli::try_parse_from(args).unwrap().cmd else { panic!() };
        assert_eq!((bot.as_str(), device.as_str(), account.as_deref(), worktree.as_deref(), dry_run), ("patrol", "Mac mini", Some("work"), Some("/mini/api"), true));
    }

    /// `bot add` with its times: a schedule for each, all told the same, the first run now.
    #[test]
    fn a_bot_is_added_with_its_times_what_each_wants_and_a_first_run() {
        let add = |rest: &[&str]| {
            let args = ["codealong", "bot", "add", "Morning brief", "--prompt", "Tell me what changed.", "--chat"];
            Cli::try_parse_from(args.iter().chain(rest)).map(|cli| match cli.cmd {
                Cmd::Bot { cmd: BotCmd::Add(a) } => a.wakes(),
                _ => panic!(),
            })
        };
        let wake = |rule: &str, right_away| Wake { name: "Morning brief".into(), rule: rule.into(), prompt: "Write today's brief.".into(), right_away };
        let each = ["--each-run", "Write today's brief."];
        assert_eq!(add(&[&["--at", "weekdays 9:00", "--at", "fri 16:00", "--run-now"], &each[..]].concat()).unwrap(), [wake("weekdays 9:00", true), wake("fri 16:00", false)]);
        assert_eq!(add(&[&["--at", "weekdays 9:00"], &each[..]].concat()).unwrap(), [wake("weekdays 9:00", false)]);
        assert!(add(&[]).unwrap().is_empty(), "one that only a message wakes");
        for lacking in [&["--at", "weekdays 9:00"][..], &["--run-now"], &each] {
            assert!(add(lacking).is_err(), "{lacking:?}");
        }
        assert!(add(&[&["--at", "weekdays 9:00", "--watch", "all"], &each[..]].concat()).is_err(), "an orchestrator is woken by what happens");
    }

    /// A bot edited with a face drawn for it is saved as it is once the face is there, with what
    /// the edit asked: a pause saved while it was drawn stays, and a bot removed meanwhile isn't
    /// made again.
    #[test]
    fn an_edit_waits_for_its_face_and_keeps_what_changed_meanwhile() {
        let mut c = Client { app: None, verbose: false, cfg: None, board: Some(Board::default()), unlisted_running: Default::default(), from_app: false, started: false, said: false, me: None, active_archived: None, elsewhere: None, veiled: None, mock_ask: None, apart: Vec::new() };
        let was = Bot { id: "b-1".into(), name: "Kestrel".into(), slug: "kestrel".into(), prompt: "Watch the builds.".into(), ..Bot::default() };
        let options = BotOptions { prompt: Some("Watch the builds and the deploys.".into()), face: PictureArgs { draw: Some("a kestrel".into()), ..Default::default() }, ..Default::default() };
        let edit = Edit { id: was.id.clone(), name: None, options };
        let now = bots::File { bots: vec![Bot { paused: true, ..was.clone() }] };
        let b = edited_now(&mut c, &now, &edit).unwrap();
        assert!(b.paused, "paused while its face was drawn");
        assert_eq!(b.prompt, "Watch the builds and the deploys.", "and as the edit asked");
        let gone = edited_now(&mut c, &bots::File { bots: Vec::new() }, &edit).unwrap_err();
        assert!(gone.to_string().contains("removed"), "{gone}");
        // A prompt from a file, or piped in, is read once, before the face is drawn: it's gone after.
        let dir = std::env::temp_dir().join(format!("codealong-bot-edit-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("prompt.md");
        std::fs::write(&file, "Watch the release train.").unwrap();
        let options = BotOptions { prompt_file: Some(file.display().to_string()), face: PictureArgs { picture: Some("kestrel.png".into()), ..Default::default() }, ..Default::default() };
        let edit = Edit::of(&was, None, options).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(edited_now(&mut c, &now, &edit).unwrap().prompt, "Watch the release train.");
    }
}
