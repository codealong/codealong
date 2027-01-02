//! `codealong schedule` and `codealong orchestrator`: schedules (schedules/mod.rs) listed, added,
//! edited, run and fired, and the orchestrators, which are schedules of a kind
//! (`Schedule::orchestrates`).
//!
//! A change is an `Op` (`schedules::apply_op`), made from here; the server's scheduler runs what
//! the schedules then say, so with no server a change waits for one. One that says what a schedule
//! does goes through the server while it's there (`save`), which knows who asks: an agent's shell
//! command waits for its user (schedules/asks.rs). `with_options` reads what
//! `schedule add` and `schedule edit` were given onto a schedule: each option given changes what
//! it names and the rest stay. `orchestrator_guard` turns down what an orchestrator's session may
//! not ask for, in the commands that ask without saying who does (a start, a fork, removing a
//! worktree): a new one of those calls it.

use anyhow::{anyhow, bail, Result};
use clap::ValueEnum;
use serde::Serialize;

use crate::util::{expand, now_ms, one_line, tilde};

use super::*;

#[derive(Subcommand, Debug)]
pub(super) enum OrchestratorCmd {
    /// Every orchestrator: what it keeps watch over, whether it's on, its session, and how its last run went.
    List,
    /// Start an orchestrator for a project, or for All projects without one: the one there is goes on (resumed, if it was turned off), else one's made: a bot (`bot:orchestrator`, `bot:<project>-orchestrator`) and the schedule that wakes it. It takes its first look at once. Spends usage only when something it keeps watch over needs a look.
    Start(OrchestratorStartArgs),
    /// Turn an orchestrator off: nothing wakes its bot to look. Its bot keeps its session and its notes for when it's started again; what it kept watch over goes to All projects' orchestrator, if that one's on.
    Stop(OrchestratorScope),
    /// Have an orchestrator look now, as something needing a look would.
    Look(OrchestratorScope),
    /// Start an orchestrator's session afresh: the one it has is marked done, and a new one takes its first look now, going on from its notes.
    Fresh(OrchestratorScope),
}

#[derive(Args, Debug)]
pub(super) struct OrchestratorScope {
    /// The project, by its name in Settings › Projects; without it, All projects' orchestrator.
    pub(super) project: Option<String>,
}

#[derive(Args, Debug)]
pub(super) struct OrchestratorStartArgs {
    #[command(flatten)]
    pub(super) scope: OrchestratorScope,
    /// The account its session starts on, or a routing group; without it, Auto (an account with room), picked again each time it starts afresh.
    #[arg(long)]
    pub(super) account: Option<String>,
    /// A model for its session: fable, opus, sonnet, haiku, or a full name.
    #[arg(long)]
    pub(super) model: Option<String>,
    /// Let it message sessions (`session send`) or not (`=no`). Without it, an orchestrator only reads, tags, suggests replies and moves what's urgent to the top; it never merges, reviews or approves a PR, or removes a worktree, whatever it's let do.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no)]
    pub(super) may_send: Option<bool>,
    /// Let it start sessions (`codealong start`, a helper) or not (`=no`).
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no)]
    pub(super) may_start: Option<bool>,
    /// The bot that keeps watch, any of your bots (`bot:<slug>`, its slug, name or id): it takes the watch over from the bot that kept it, and keeps watch over nothing else. Without it, the bot that keeps watch now, or one made for it. `bot edit --watch` does the same from the bot's side.
    #[arg(long)]
    pub(super) bot: Option<String>,
}

#[derive(Subcommand, Debug)]
pub(super) enum ScheduleCmd {
    /// Every schedule: when it runs, what it does, when it runs next, and how its last run went.
    List,
    /// One schedule in full, with its latest runs: when, why, how each went, and the session it started or sent to.
    Show { schedule: String },
    /// A new schedule. Say when it runs (--at, --watch, --on, --when-fired or --spare) and what it does (--prompt for an agent session, or --command for a shell command with no session). Made by an agent, what it sends goes as Codealong's, not as your user's, and its sessions are the agent's own (`Started by`). Prints it.
    Add(ScheduleAddArgs),
    /// Change a schedule in place: it keeps its id, its runs and its notes, which removing it and adding it again would lose. It takes what `schedule add` does, and only what's given changes: --at, --watch, --on or --when-fired says anew when it runs, --every or --value changes its watch, and --repo, --mine or --label its event; told to run at other times or on something else, it goes on as a new one would, from now. A yes-or-no option is turned off with `=no` (`--quiet=no`), a text one taken off with an empty value (`--only-if ""`). Prints it.
    Edit(ScheduleEditArgs),
    /// Remove a schedule, and what's noted of its runs.
    Remove { schedule: String },
    /// Pause a schedule: nothing runs it until it's resumed, and its times that pass meanwhile aren't run then.
    Pause { schedule: String },
    /// Resume a paused schedule.
    Resume { schedule: String },
    /// Run a schedule now, as its time coming would, paused or not. Codealong's server runs it within a few seconds.
    Run { schedule: String },
    /// Ask a schedule to run because something happened: the last step of a deploy script, a git hook, another program. --key says what it's for (a deploy's id), so it runs once for each, however often it's fired; --title and --text go to the session as what happened, as data. Codealong's server runs it within a few seconds.
    Fire(ScheduleFireArgs),
    /// What a time like `weekdays 9:00` reads as, and when it comes next. Times are written `weekdays 9:00`, `mon,thu 10:30`, `daily 6pm`, `every 2h`, `every 30m weekdays 09:00-18:00`, `monthly 1 9:00`, `monthly last 17:00`, `once 2026-10-21 15:00`, or `cron 0 9 * * 1-5`.
    Times { rule: Vec<String> },
}

#[derive(Args, Debug)]
pub(super) struct ScheduleAddArgs {
    /// Its name, which `schedule show`, `edit`, `run` and `fire` take as well as its id.
    pub(super) name: String,
    #[command(flatten)]
    pub(super) options: ScheduleOptions,
}

#[derive(Args, Debug)]
pub(super) struct ScheduleEditArgs {
    /// The schedule: its id, or its name.
    pub(super) schedule: String,
    /// A new name for it.
    #[arg(long, allow_hyphen_values = true)]
    pub(super) name: Option<String>,
    #[command(flatten)]
    pub(super) options: ScheduleOptions,
}

/// What `schedule add` says of a new schedule and `schedule edit` changes of one (`with_options`):
/// to `edit`, each given changes what it names and the rest stay as they are. A yes-or-no one is
/// turned off with `=no` (`--quiet=no`), and a text one taken off with an empty value
/// (`--only-if ""`).
#[derive(Args, Debug, Default, Clone)]
pub(super) struct ScheduleOptions {
    /// At these times (see `schedule times`): `weekdays 9:00`, `every 2h`, `cron 0 9 * * 1-5`.
    #[arg(long, conflicts_with_all = ["watch", "on", "when_fired"])]
    pub(super) at: Option<String>,
    /// When this command, run every --every through your login shell in the schedule's worktree, prints a line it hasn't printed before (each line is one thing, by its words, or a JSON object with an `id`, and `title`, `url`, `text`). Its first run only notes what's there. It's told `CODEALONG_SINCE` (its last good look, ISO 8601) and `CODEALONG_STATE_DIR` (a folder of its own), and with --to-bot `CODEALONG_BOT_DIR` (the bot's folder). A command that fails looks less often until it works.
    #[arg(long, allow_hyphen_values = true, conflicts_with_all = ["on", "when_fired"])]
    pub(super) watch: Option<String>,
    /// How often its watch looks: `5m` (a new watch's), `1h`; at most once a minute.
    #[arg(long, conflicts_with_all = ["at", "on", "when_fired"])]
    pub(super) every: Option<String>,
    /// Its watch's whole output is one value (the latest deploy's id), run for whenever it changes, rather than each line.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no, conflicts_with_all = ["at", "on", "when_fired"])]
    pub(super) value: Option<bool>,
    /// When this happens on the board, from when it's said to.
    #[arg(long, value_enum, conflicts_with = "when_fired")]
    pub(super) on: Option<ScheduleEventArg>,
    /// With --on pr-merged or checks-failed: only in this repo (owner/name).
    #[arg(long, conflicts_with_all = ["at", "watch", "when_fired"])]
    pub(super) repo: Option<String>,
    /// With --on pr-merged or checks-failed: only your own PRs.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no, conflicts_with_all = ["at", "watch", "when_fired"])]
    pub(super) mine: Option<bool>,
    /// With --on todo-ready: only a todo with this label. A new session is linked to the todo and told it.
    #[arg(long, conflicts_with_all = ["at", "watch", "when_fired"])]
    pub(super) label: Option<String>,
    /// Only when it's fired (`schedule fire`, or Run now in the app).
    #[arg(long)]
    pub(super) when_fired: bool,
    /// On spare usage: once an account its sessions start on (--account, a routing group's members, or Auto's) has much of its weekly limit left (its monthly one where that's all it has, never the 5-hour one) as that limit is about to reset, a new session on that account, to spend what would go to waste. Once for each account each time its limit comes round, on one machine at a time. --left and --before-reset say how much and how soon (30% and 8h).
    #[arg(long, conflicts_with_all = ["at", "watch", "on", "when_fired", "command", "to", "to_bot"])]
    pub(super) spare: bool,
    /// With --spare: at least this much of the limit left, in percent (5 to 100).
    #[arg(long, value_name = "PERCENT", conflicts_with_all = ["at", "watch", "on", "when_fired"])]
    pub(super) left: Option<u8>,
    /// With --spare: up to this long before the limit resets (`8h`, `1d`; 2h to 3d). It never starts in the last hour, when a run would mostly spend the next week's.
    #[arg(long, value_name = "DURATION", conflicts_with_all = ["at", "watch", "on", "when_fired"])]
    pub(super) before_reset: Option<String>,
    /// What it's told each run.
    #[arg(long, allow_hyphen_values = true)]
    pub(super) prompt: Option<String>,
    /// The prompt from a file, or from stdin with `-`.
    #[arg(long, conflicts_with = "prompt")]
    pub(super) prompt_file: Option<String>,
    /// Run this shell command through your login shell in the schedule's worktree (or your home folder), with no agent session. Gets `CODEALONG_SCHEDULE`, `CODEALONG_STATE_DIR`, `CODEALONG_SINCE`, and `CODEALONG_FINDINGS` (when triggered by a watch, event, check or fire). A command an agent's session gives a schedule here, or with --watch or --only-if, waits for its user to allow it, once: nothing of the schedule runs until then.
    #[arg(long, allow_hyphen_values = true, conflicts_with_all = ["prompt", "prompt_file", "thread", "to", "fresh_after", "new_worktree", "account", "model", "effort", "place", "quiet", "notes", "allow_overlap"])]
    pub(super) command: Option<String>,
    /// Keep one session going: the first run starts it, and each later one is sent to it (once its turn ends, if it's at work), going on out of sight with it if it stopped. Once its session is archived (Mark as done, `session done`), the next run starts a new one. `--thread=no` starts a new session each run.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no, conflicts_with = "to")]
    pub(super) thread: Option<bool>,
    /// With --thread: start a new session once its session started this long ago (`1d`, `12h`), so it doesn't carry weeks of runs.
    #[arg(long)]
    pub(super) fresh_after: Option<String>,
    /// Send each run to this session instead of starting one: its key, or `me` for the session running this command. If it's closed, Done or Archived, the run unarchives and resumes it out of sight so it comes back to Your turn; if it moved to another account, the run follows the copy. If the session is gone (deleted, aged out, or locked in its app's archive), a new session starts in its place (in the schedule's worktree, falling back to a surviving checkout or a chat), told where its conversation is if kept. From a bot's session, `me` is its bot, so a follow-up reaches whichever session the bot keeps going then.
    #[arg(long)]
    pub(super) to: Option<String>,
    /// Wake this bot with each run (`codealong bot list`): its prompt goes to the bot's session, as what this schedule wants of it now, or starts one. The bot's own standing prompt, notes, account and folder are the bot's. Its --watch and --only-if commands are told `CODEALONG_BOT_DIR`, the bot's own folder (`bot notes` names it), to find what the bot keeps there wherever it's moved.
    #[arg(long, conflicts_with_all = ["to", "thread", "command", "fresh_after", "new_worktree", "account", "model", "effort", "place", "quiet", "notes", "allow_overlap"])]
    pub(super) to_bot: Option<String>,
    /// The worktree its sessions start in: a path, or `.` (a new schedule's).
    #[arg(long)]
    pub(super) worktree: Option<String>,
    /// Start each session in a fresh git worktree (via the harness's `--worktree` flag when it has one, else Codealong creates it in `.codealong/worktrees/`).
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no)]
    pub(super) new_worktree: Option<bool>,
    /// Start its sessions in no project, each in a folder of its own among Codealong's chats.
    #[arg(long, conflicts_with_all = ["new_worktree", "worktree"])]
    pub(super) chat: bool,
    /// The account or routing group its sessions start on, picked again at each run; `auto` (a new schedule's) picks as the quick panel does.
    #[arg(long)]
    pub(super) account: Option<String>,
    /// A model to start on.
    #[arg(long)]
    pub(super) model: Option<String>,
    /// How hard the agent thinks (Claude Code, Codex); an empty one for the account's default.
    #[arg(long, value_parser = OrNone(clap::builder::PossibleValuesParser::new(start::effort_levels())))]
    pub(super) effort: Option<String>,
    /// Where its sessions run. Without it, or empty, out of sight: Claude Code's background service, else in Codealong, else in Codealong's tmux with no window (a terminal behind your windows without tmux).
    #[arg(long = "in", value_parser = OrNone(clap::builder::PossibleValuesParser::new(PlaceArg::value_variants().iter().filter_map(ValueEnum::to_possible_value))))]
    pub(super) place: Option<String>,
    /// Only when this command, run first in its worktree, succeeds and prints something; what it printed goes to the session with the rest.
    #[arg(long, allow_hyphen_values = true)]
    pub(super) only_if: Option<String>,
    /// Its sessions are quiet: a turn they end isn't Your turn, and they wait on your user only when they need them.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no)]
    pub(super) quiet: Option<bool>,
    /// Tell each run of a notes file in the schedule's own folder, to read first and add to, so a new session each time still knows what the last ones found.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no)]
    pub(super) notes: Option<bool>,
    /// Start another session while the last one is still at work or waiting on your user, rather than skip the run.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no)]
    pub(super) allow_overlap: Option<bool>,
    /// Skip a time missed while the machine slept or Codealong's server wasn't running, rather than run the latest one once it's back.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no)]
    pub(super) skip_missed: Option<bool>,
    /// The most runs a day.
    #[arg(long, value_name = "N")]
    pub(super) per_day: Option<String>,
    /// Then stop: once a run goes (a session started or sent to), it's finished, and nothing runs it again but `schedule run`. For a one-off follow-up on any trigger: `--watch` for when a deploy goes out, `--at "daily 9:00" --only-if <check>` for the first day the check holds, with `--to me` to have it come back to you. `schedule run` doesn't use it up, so it can be tried. Told to run at other times or on something else, or `--once=no`, a finished one runs again.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no)]
    pub(super) once: Option<bool>,
    /// Paused: nothing runs it until it's resumed, and its times that pass meanwhile aren't run then.
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, require_equals = true, default_missing_value = "yes", value_parser = yes_no)]
    pub(super) paused: Option<bool>,
    /// Which of your machines run it (`codealong devices`): this one alone (a new schedule's); one of them each time (the one --prefer names while it's around and can run it, else the next that can, first choices before backups); or every one, each on its own. Those they share, each keeps a copy of, so one that's asleep or off misses nothing.
    #[arg(long, value_enum)]
    pub(super) runs_on: Option<RunsOnArg>,
    /// With --runs-on one: the machine it prefers, by name or short id (`codealong devices`), or `this` for this one.
    #[arg(long)]
    pub(super) prefer: Option<String>,
}

/// One of a choice's values, or an empty one for none: how `schedule edit` takes an --effort or an
/// --in off, with the values listed in its help as they'd be without it.
#[derive(Clone)]
pub(super) struct OrNone(pub(super) clap::builder::PossibleValuesParser);

impl clap::builder::TypedValueParser for OrNone {
    type Value = String;

    fn parse_ref(&self, cmd: &clap::Command, arg: Option<&clap::Arg>, value: &std::ffi::OsStr) -> std::result::Result<String, clap::Error> {
        if value.is_empty() {
            return Ok(String::new());
        }
        self.0.parse_ref(cmd, arg, value)
    }

    fn possible_values(&self) -> Option<Box<dyn Iterator<Item = clap::builder::PossibleValue> + '_>> {
        self.0.possible_values()
    }
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq)]
pub(super) enum RunsOnArg {
    /// This machine alone.
    This,
    /// One of your machines each time.
    One,
    /// Every one of your machines, each on its own.
    Every,
}

#[derive(Args, Debug)]
pub(super) struct ScheduleFireArgs {
    pub(super) schedule: String,
    /// What it's for, so it runs once for it however often it's fired: a deploy's id, a commit.
    #[arg(long)]
    pub(super) key: Option<String>,
    /// What happened, in a line.
    #[arg(long, allow_hyphen_values = true)]
    pub(super) title: Option<String>,
    /// More of what happened, for the session to read: the text, or `-` for stdin.
    #[arg(long, allow_hyphen_values = true)]
    pub(super) text: Option<String>,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq)]
pub(super) enum ScheduleEventArg {
    /// A PR the board lists merges.
    PrMerged,
    /// An open PR's checks fail at a commit.
    ChecksFailed,
    /// A todo is ready to start: not started, and waiting on nothing.
    TodoReady,
}


// ---- schedule ----

pub(super) fn schedule(cmd: ScheduleCmd, c: &mut Client, json: bool) -> Result<()> {
    use crate::schedules::{self, rule::Local, Op, OpResult};
    let now = now_ms();
    let op = match cmd {
        ScheduleCmd::List => {
            let items = schedule_items(c)?;
            let unread = schedules::load()?.unread;
            if json {
                return print_json(&listed(&items, &unread));
            }
            let board = c.board()?.clone();
            let mut archived_titles: std::collections::HashMap<String, Option<(String, bool)>> = std::collections::HashMap::new();
            let rows = items
                .iter()
                .map(|i| {
                    let next = match (i.finished, &i.schedule.command_ask, i.schedule.paused, i.next_at) {
                        (Some(_), ..) => "finished".to_string(),
                        (_, Some(a), ..) if a.denied_at.is_some() => "not allowed".to_string(),
                        (_, Some(_), ..) => "waits to be allowed".to_string(),
                        (_, _, true, _) => "paused".to_string(),
                        (_, _, _, Some(at)) => schedules::clock_text(at, &Local),
                        _ => String::new(),
                    };
                    let last = i.runs.first().map(|r| format!("{:?} {}", r.outcome, ago(now - r.at)).to_lowercase()).unwrap_or_default();
                    let does = schedules::does_words_with(&i.schedule, i.thread.as_deref(), &board, |k| {
                        archived_titles
                            .entry(k.to_string())
                            .or_insert_with(|| c.archived_by_key(k).ok().flatten().map(|(s, _)| (s.title, s.archived)))
                            .clone()
                    });
                    vec![i.schedule.name.clone(), i.when_words.clone(), does, next, i.problem.clone().unwrap_or(last)]
                })
                .collect();
            print!("{}", table_text(&["NAME", "WHEN", "DOES", "NEXT", "LAST RUN"], rows));
            print!("{}", unread_text(&unread));
            return Ok(());
        }
        ScheduleCmd::Show { schedule } => {
            let items = schedule_items(c)?;
            let wanted = named_by(&schedule, "schedule").trim();
            let Some(item) = items.iter().find(|i| !wanted.is_empty() && i.schedule.id == wanted).or_else(|| items.iter().find(|i| !wanted.is_empty() && i.schedule.name.eq_ignore_ascii_case(wanted))) else {
                let file = schedules::load()?;
                let Some(u) = file.find_unread(wanted) else { bail!("There's no schedule named {schedule}. `codealong schedule list` lists them.") };
                println!("{}", unread_shown(u, json)?);
                return Ok(());
            };
            if json {
                return print_json(item);
            }
            let board = c.board()?.clone();
            let does = schedules::does_words_with(&item.schedule, item.thread.as_deref(), &board, |k| {
                c.archived_by_key(k).ok().flatten().map(|(s, _)| (s.title, s.archived))
            });
            println!("{} ({})", item.schedule.name, item.schedule.id);
            println!("When: {}{}{}", item.when_words, if item.schedule.once { ", then stops" } else { "" }, if item.schedule.paused { " (paused)" } else { "" });
            if let Some(at) = item.finished {
                println!("Finished: {}. Only `schedule run` runs it now.", schedules::clock_text(at, &Local));
            }
            println!("Does: {does}");
            if let Some(words) = &item.runs_on_words {
                println!("Runs on: {words}{}", item.here.as_deref().map(|h| format!(" (not here: {h})")).unwrap_or_default());
            }
            if let Some(at) = item.next_at {
                println!("Next: {}", schedules::clock_text(at, &Local));
            }
            if let Some(p) = item.problem.clone().or_else(|| schedules::asks::held(&item.schedule)) {
                println!("Can't run: {p}");
            }
            if let Some(check) = &item.check {
                println!("Its watch: {} ({})", check.said, ago(now - check.at));
            }
            if item.schedule.run.to == schedules::To::Command {
                println!("Command: {}", item.schedule.run.command.trim());
            } else {
                println!("Prompt: {}", item.schedule.run.prompt.trim());
            }
            for r in &item.runs {
                let session = r.session.as_deref().map(|k| format!(" · {k}")).unwrap_or_default();
                let on = r.machine.as_deref().map(|m| format!(" · on {m}")).unwrap_or_default();
                let times = r.times.map(|n| format!(" {n} times since {}", schedules::clock_text(r.since.unwrap_or(r.at), &Local))).unwrap_or_default();
                println!("  {} · {} · {:?}{times}{on}{session}{}", schedules::clock_text(r.at, &Local), r.why, r.outcome, if r.said.is_empty() { String::new() } else { format!(" · {}", one_line(&r.said, 120)) });
            }
            return Ok(());
        }
        ScheduleCmd::Times { rule } => {
            let times = schedules::times(&rule.join(" "), now, &Local);
            if json {
                return print_json(&times);
            }
            if let Some(p) = &times.problem {
                bail!("{p}");
            }
            println!("{}", times.words);
            for t in &times.next {
                println!("  {}", schedules::clock_text(*t, &Local));
            }
            return Ok(());
        }
        ScheduleCmd::Add(a) => {
            let o = a.options;
            says_when(&o)?;
            Op::Save { schedule: with_options(c, schedules::Schedule { name: a.name, ..schedules::Schedule::default() }, o, true)? }
        }
        ScheduleCmd::Edit(e) => {
            let file = schedules::load()?;
            let was = file.find(&e.schedule).cloned().ok_or_else(|| file.missing(&e.schedule))?;
            let mut s = with_options(c, was.clone(), e.options, false)?;
            if let Some(name) = e.name {
                s.name = name;
            }
            // Saved as it was, it would only look changed to your other machines.
            if s == was {
                if json {
                    return print_json(&was);
                }
                println!("{} Nothing changed.", saved_line(c, &was.name, was.paused)?);
                return Ok(());
            }
            Op::Save { schedule: s }
        }
        ScheduleCmd::Remove { schedule } => Op::Remove { id: schedule },
        ScheduleCmd::Pause { schedule } => Op::Pause { id: schedule, paused: true },
        ScheduleCmd::Resume { schedule } => Op::Pause { id: schedule, paused: false },
        ScheduleCmd::Run { schedule } => Op::Run { id: schedule },
        ScheduleCmd::Fire(f) => {
            let text = match f.text.as_deref() {
                Some("-") => read_text(None, Some("-".into()))?.unwrap_or_default(),
                other => other.unwrap_or_default().to_string(),
            };
            Op::Fire { id: f.schedule, key: f.key.unwrap_or_default(), title: f.title.unwrap_or_default(), text }
        }
    };
    let asks_to_run = matches!(op, Op::Run { .. } | Op::Fire { .. });
    let by = match &op {
        Op::Save { .. } => find_me(c)?.0,
        _ => None,
    };
    let done = match op {
        Op::Save { schedule } => OpResult::Schedule(save(c, schedule, by.as_deref(), now)?),
        op => {
            let cfg = c.cfg()?.clone();
            let board = c.board()?.clone();
            schedules::apply_op(op, None, Some(&board), &cfg, now, &Local)?
        }
    };
    let waits = match &done {
        OpResult::Schedule(s) => schedules::asks::saved_words(s, by.is_some()),
        _ => None,
    };
    if json {
        return print_json(&Done { done, waits });
    }
    match done {
        _ if asks_to_run && c.app.is_none() => println!("Asked. Codealong's server isn't running: it runs once the server starts."),
        _ if asks_to_run => println!("Asked: it runs within a few seconds. `codealong schedule show` has how it went."),
        schedules::OpResult::Removed { .. } => println!("Removed."),
        schedules::OpResult::Schedule(s) => {
            println!("{}", saved_line(c, &s.name, s.paused)?);
            if let Some(waits) = waits {
                println!("{waits}");
            }
            if c.app.is_none() {
                println!("Codealong's server isn't running: schedules run in it.");
            }
        }
        // Not asked of the command: the windows' Send now and Drop under a session's box.
        schedules::OpResult::Waiting(_) => println!("Done."),
        schedules::OpResult::Fired(_) | schedules::OpResult::Orchestrated { .. } => {
            println!("{}", saved_line(c, "", false)?);
            if c.app.is_none() {
                println!("Codealong's server isn't running: schedules run in it.");
            }
        }
    }
    Ok(())
}

// ---- orchestrator ----

/// Turns down what an orchestrator's session may not ask for (schedules/orchestrate.rs
/// `refused_to`), where the command asks without naming the session running it, which actions.rs
/// would tell it by: a start, a fork, removing a worktree.
pub(super) fn orchestrator_guard(c: &mut Client, request: &str) -> Result<()> {
    let Some(me) = find_me(c)?.0 else { return Ok(()) };
    if let Some((_, s)) = c.board()?.session(&me) {
        if let Some(why) = crate::schedules::orchestrate::refused_for_session(s, request) {
            bail!("{why}");
        }
        return Ok(());
    }
    if let Some(entry) = c.active_archived_sessions()?.iter().find(|e| e.session.key == me) {
        if let Some(why) = crate::schedules::orchestrate::refused_for_session(&entry.session, request) {
            bail!("{why}");
        }
        return Ok(());
    }
    if c.from_app {
        if let Some((s, _)) = c.archived_by_key(&me)? {
            if let Some(why) = crate::schedules::orchestrate::refused_for_session(&s, request) {
                bail!("{why}");
            }
        }
    }
    Ok(())
}

/// An orchestrator in a row of `orchestrator list`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OrchestratorRow {
    /// The project it keeps watch over; none for All projects.
    project: Option<String>,
    on: bool,
    /// Its schedule, by id, which `schedule show` takes.
    schedule: String,
    /// The bot it wakes, `bot:<slug>`, which `bot show` takes; none for one from before
    /// orchestrators woke a bot.
    #[serde(skip_serializing_if = "Option::is_none")]
    bot: Option<String>,
    /// The session it (its bot) keeps going; none before its first run.
    session: Option<String>,
    account: String,
    last_run: Option<crate::schedules::RunRecord>,
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<String>,
}

pub(super) fn orchestrator(cmd: OrchestratorCmd, c: &mut Client, json: bool) -> Result<()> {
    use crate::schedules::{self, orchestrate, rule::Local, Op};
    let now = now_ms();
    let scope_of = |a: &OrchestratorScope| orchestrate::Orchestrates::of(a.project.as_deref());
    let start_hint = |scope: &orchestrate::Orchestrates| format!("`codealong orchestrator start{}`", scope.project.as_deref().map(|p| format!(" {p}")).unwrap_or_default());
    // The orchestrator a command names, as the Schedules view has it.
    let named = |c: &mut Client, scope: &orchestrate::Orchestrates| -> Result<schedules::Item> {
        schedule_items(c)?
            .into_iter()
            .find(|i| i.schedule.orchestrates.as_ref().is_some_and(|o| o.same(scope)))
            .ok_or_else(|| anyhow!("There's no orchestrator for {}. {} starts one.", scope.words(), start_hint(scope)))
    };
    let cfg = c.cfg()?.clone();
    match cmd {
        OrchestratorCmd::List => {
            let bots = super::bot::bot_items(c)?;
            let rows: Vec<OrchestratorRow> = schedule_items(c)?
                .into_iter()
                .filter_map(|i| {
                    let scope = i.schedule.orchestrates.clone()?;
                    // Who keeps watch: its bot, with the session and the account; or itself, from before.
                    let bot = bots.iter().find(|b| i.schedule.run.to == crate::schedules::To::Bot && b.bot.id == i.schedule.run.bot);
                    let account = bot.map_or(&i.schedule.run.account, |b| &b.bot.account);
                    let account = Some(account.clone()).filter(|a| !a.is_empty()).unwrap_or_else(|| "auto".into());
                    let session = bot.map_or_else(|| i.thread.clone(), |b| b.session.clone());
                    Some(OrchestratorRow { project: scope.project, on: orchestrate::on(&i.schedule) && !i.bot_paused, schedule: i.schedule.id.clone(), bot: bot.map(|b| format!("{}{}", crate::bots::PREFIX, b.bot.slug)), session, account, last_run: i.runs.first().cloned(), problem: i.problem.clone() })
                })
                .collect();
            if json {
                return print_json(&rows);
            }
            if rows.is_empty() {
                println!("No orchestrators. `codealong orchestrator start [project]` starts one.");
                return Ok(());
            }
            let table = rows
                .iter()
                .map(|r| {
                    let last = r.last_run.as_ref().map(|x| format!("{} {}", word(&x.outcome), ago(now - x.at))).unwrap_or_default();
                    vec![r.project.clone().unwrap_or_else(|| orchestrate::ALL.into()), if r.on { "on".into() } else { "off".into() }, r.bot.clone().unwrap_or_default(), r.session.clone().unwrap_or_default(), r.account.clone(), r.problem.clone().unwrap_or(last)]
                })
                .collect();
            print!("{}", table_text(&["KEEPS WATCH OVER", "", "BOT", "SESSION", "ACCOUNT", "LAST RUN"], table));
            Ok(())
        }
        OrchestratorCmd::Start(a) => {
            let scope = scope_of(&a.scope);
            let board = c.board()?.clone();
            let by_bot = a.bot.is_some();
            let op = Op::Orchestrate { project: scope.project.clone(), account: a.account.unwrap_or_default(), model: a.model, send: a.may_send, start: a.may_start, bot: a.bot };
            // An agent asking may not let a bot's messages go as your user's.
            let by = find_me(c)?.0;
            let done = schedules::apply_op(op, by.as_deref(), Some(&board), &cfg, now, &Local)?;
            if json {
                return print_json(&done);
            }
            let started = match &done {
                schedules::OpResult::Orchestrated { schedule, .. } if by_bot => format!("{} keeps watch over {}", watcher(&schedule.run.bot), scope.words()),
                schedules::OpResult::Orchestrated { added: true, .. } => format!("Started an orchestrator for {}", scope.words()),
                _ => format!("The orchestrator goes on for {}", scope.words()),
            };
            println!("{started}: it takes its first look within a few seconds, then runs whenever something it keeps watch over needs a look.");
            if c.app.is_none() {
                println!("Codealong's server isn't running: it runs once the server starts.");
            }
            Ok(())
        }
        OrchestratorCmd::Stop(a) => {
            let scope = scope_of(&a);
            let item = named(c, &scope)?;
            let board = c.board()?.clone();
            // Paused, its scheduler marks its session done and drops what waited for it (runner.rs).
            let done = schedules::apply_op(Op::Pause { id: item.schedule.id.clone(), paused: true }, None, Some(&board), &cfg, now, &Local)?;
            if json {
                return print_json(&done);
            }
            println!("Turned off the orchestrator for {}: its session is marked done within a few seconds, and its notes are kept for when it's started again.", scope.words());
            if c.app.is_none() {
                println!("Codealong's server isn't running: its session is marked done once the server starts.");
            }
            Ok(())
        }
        OrchestratorCmd::Look(a) => {
            let scope = scope_of(&a);
            let item = named(c, &scope)?;
            if !orchestrate::on(&item.schedule) || item.bot_paused {
                bail!("The orchestrator for {} is off{}: {} starts it, and it looks at once.", scope.words(), if item.bot_paused { ", its bot's schedules paused" } else { "" }, start_hint(&scope));
            }
            let board = c.board()?.clone();
            let done = schedules::apply_op(Op::Run { id: item.schedule.id.clone() }, None, Some(&board), &cfg, now, &Local)?;
            if json {
                return print_json(&done);
            }
            println!("Asked: it looks within a few seconds, once its session's turn has ended.");
            Ok(())
        }
        OrchestratorCmd::Fresh(a) => {
            let scope = scope_of(&a);
            let item = named(c, &scope)?;
            if !orchestrate::on(&item.schedule) || item.bot_paused {
                bail!("The orchestrator for {} is off{}: {} starts it with a new session.", scope.words(), if item.bot_paused { ", its bot's schedules paused" } else { "" }, start_hint(&scope));
            }
            let board = c.board()?.clone();
            let done = schedules::apply_op(Op::Fresh { id: item.schedule.id.clone() }, None, Some(&board), &cfg, now, &Local)?;
            if json {
                return print_json(&done);
            }
            println!("Asked: a new session takes its first look within a few seconds, going on from its notes, and the one it had is marked done.");
            Ok(())
        }
    }
}

/// The bot that keeps watch, by its name, as `orchestrator start --bot` and `bot edit --watch` say
/// it took the watch.
fn watcher(bot: &str) -> String {
    crate::bots::load().ok().and_then(|f| f.bots.into_iter().find(|b| b.id == bot)).map_or_else(|| "Its bot".to_string(), |b| b.name)
}

/// The schedules with what's happened to them, as the app's Schedules view has them: read from the
/// files, so a change just made is there, with where each your machines share runs and their runs
/// of it, which only the app knows, from the app's.
pub(super) fn schedule_items(c: &mut Client) -> Result<Vec<crate::schedules::Item>> {
    let (file, runs) = (crate::schedules::load()?, crate::schedules::load_runs()?);
    let cfg = c.cfg()?.clone();
    let board = c.board()?;
    let mut items = crate::schedules::items(&file, &runs, board, &cfg, now_ms(), &crate::schedules::rule::Local);
    from_app(&mut items, &board.schedules);
    Ok(items)
}

/// What only the app knows of the schedules your machines share, from its items of them as they
/// are now: where each runs, the others' runs of it, and when it runs next, which their runs move
/// (a window on spare usage another machine ran has gone by). The board the app sends the command
/// leaves the machines out.
fn from_app(items: &mut [crate::schedules::Item], app: &[crate::schedules::Item]) {
    for item in items.iter_mut().filter(|i| i.schedule.runs_on.shared()) {
        if let Some(app) = app.iter().find(|a| a.schedule.id == item.schedule.id && a.schedule.updated_at == item.schedule.updated_at) {
            item.problem = app.problem.clone();
            item.here = app.here.clone();
            item.runs_on_words = app.runs_on_words.clone();
            item.runs = app.runs.clone();
            item.next_at = app.next_at;
        }
    }
}

/// A new schedule says when it runs.
fn says_when(o: &ScheduleOptions) -> Result<()> {
    if o.at.is_none() && o.watch.is_none() && o.on.is_none() && !o.when_fired && !o.spare {
        bail!("Say when it runs: --at <time>, --watch <command>, --on <event>, --when-fired or --spare.");
    }
    Ok(())
}

/// What `schedule list --json` prints: each schedule as the Schedules view has it, then those this
/// version can't read, said to be.
fn listed<'a>(items: &'a [crate::schedules::Item], unread: &[crate::schedules::unread::Unread]) -> Vec<ListedSchedule<'a>> {
    items.iter().map(ListedSchedule::Read).chain(unread.iter().map(|u| ListedSchedule::Unread { unread: true, schedule: u.shown() })).collect()
}

#[derive(serde::Serialize)]
#[serde(untagged)]
enum ListedSchedule<'a> {
    Read(&'a crate::schedules::Item),
    Unread {
        unread: bool,
        #[serde(flatten)]
        schedule: crate::schedules::unread::UnreadSchedule,
    },
}

/// What `schedule list` says after its table of those this version can't read.
fn unread_text(unread: &[crate::schedules::unread::Unread]) -> String {
    if unread.is_empty() {
        return String::new();
    }
    let rows = unread.iter().map(|u| vec![u.called(), u.id.clone().unwrap_or_default(), u.why.clone()]).collect();
    format!("\nNot run by this version, which can't read them (kept as they are):\n{}", table_text(&["NAME", "ID", "WHY"], rows))
}

/// `schedule show` of one this version can't read: why, and the entry as schedules.json has it.
fn unread_shown(u: &crate::schedules::unread::Unread, json: bool) -> Result<String> {
    #[derive(serde::Serialize)]
    struct Shown<'a> {
        unread: bool,
        #[serde(flatten)]
        schedule: crate::schedules::unread::UnreadSchedule,
        written: &'a serde_json::value::RawValue,
    }
    let written = serde_json::value::RawValue::from_string(u.raw.clone())?;
    if json {
        return Ok(serde_json::to_string_pretty(&Shown { unread: true, schedule: u.shown(), written: &written })?);
    }
    let id = u.id.as_deref().filter(|_| u.name.is_some()).map(|id| format!(" ({id})")).unwrap_or_default();
    let wakes = u.bot.as_deref().map(|bot| format!("Wakes: {bot}\n")).unwrap_or_default();
    Ok(format!(
        "{}{id}\nNot run by this version: {}\n{wakes}Codealong keeps it as it is, and a version that reads it runs it. `schedule remove` removes it.\nAs schedules.json has it (entry {}):\n{}",
        u.called(),
        u.why,
        u.at + 1,
        u.raw
    ))
}

/// What a change came to, with why what was saved doesn't run yet, when it doesn't.
#[derive(Serialize)]
struct Done {
    #[serde(flatten)]
    done: crate::schedules::OpResult,
    #[serde(skip_serializing_if = "Option::is_none")]
    waits: Option<String>,
}

/// Saves a schedule: through the server while it's there, which knows who asks (calls.rs
/// `schedule_op`), else here, as the session found (`by`).
fn save(c: &mut Client, schedule: crate::schedules::Schedule, by: Option<&str>, now: i64) -> Result<crate::schedules::Schedule> {
    use crate::schedules::{self, rule::Local, Op, OpResult};
    let op = Op::Save { schedule };
    let (cfg, board) = (c.cfg()?.clone(), c.board()?.clone());
    if c.app.is_some() {
        if let Some(saved) = c.ask_server(&crate::server::Request::call("schedule_op", serde_json::json!({ "op": op, "by": by }))) {
            return Ok(serde_json::from_value(saved.map_err(anyhow::Error::msg)?)?);
        }
    }
    match schedules::apply_op(op, by, Some(&board), &cfg, now, &Local)? {
        OpResult::Schedule(s) => Ok(s),
        other => bail!("Saving a schedule came to {other:?}."),
    }
}

/// A schedule just saved, in a line: when it runs, when next, and whether it's paused.
pub(super) fn saved_line(c: &mut Client, name: &str, paused: bool) -> Result<String> {
    use crate::schedules::{clock_text, rule::Local};
    let item = schedule_items(c)?.into_iter().find(|i| i.schedule.name == name);
    let next = item.as_ref().and_then(|i| i.next_at).map(|at| format!(" Next: {}.", clock_text(at, &Local))).unwrap_or_default();
    let paused = if paused { " It's paused." } else { "" };
    let once = match &item {
        Some(i) if i.finished.is_some() => " It has run, and is finished.",
        Some(i) if i.schedule.once => " It stops after its first run.",
        _ => "",
    };
    Ok(format!("{name}: {}.{next}{paused}{once}", item.map(|i| i.when_words).unwrap_or_default()))
}

/// A schedule with what `schedule add` or `schedule edit` said of it: each option given changes
/// what it names, and the rest stay as `s` has them (a new schedule's, for add). `adding` says
/// whether an omitted `--worktree` defaults to the current worktree (or home for `--to`/`--command`).
fn with_options(c: &mut Client, s: crate::schedules::Schedule, o: ScheduleOptions, adding: bool) -> Result<crate::schedules::Schedule> {
    with_options_in(c, s, o, adding, || Ok(std::env::current_dir()?))
}

/// When a schedule runs, as --spare, --left and --before-reset say: on spare usage, keeping how much
/// and how soon while it is, with either changed alone only for one that is.
fn spare_when(when: crate::schedules::When, spare: bool, left: Option<u8>, before: Option<String>) -> Result<crate::schedules::When> {
    use crate::schedules::When;
    match (spare, when) {
        (_, When::Spare { left: had, before: was }) => Ok(When::Spare { left: left.unwrap_or(had), before: before.map_or(was, |b| b.trim().to_string()) }),
        (true, _) => spare_when(When::spare(), false, left, before),
        (false, _) if left.is_some() || before.is_some() => bail!("--left and --before-reset are for a schedule on spare usage (--spare)."),
        (false, when) => Ok(when),
    }
}

fn with_options_in(c: &mut Client, mut s: crate::schedules::Schedule, o: ScheduleOptions, adding: bool, cwd: impl FnOnce() -> Result<std::path::PathBuf>) -> Result<crate::schedules::Schedule> {
    use crate::schedules::{CatchUp, Event, Overlap, RunsOn, To, WatchMode, When};
    // When it runs: what it's said to run at or on takes the place of what it ran at or on, a
    // watch keeping how often it looks and an event its filters while it's still that event.
    if let Some(rule) = o.at {
        s.when = When::Time { rule };
    }
    if let Some(command) = o.watch {
        s.when = match std::mem::take(&mut s.when) {
            When::Watch { every, mode, .. } => When::Watch { command, every, mode },
            _ => When::Watch { command, every: "5m".into(), mode: WatchMode::Lines },
        };
    }
    if let Some(on) = o.on {
        let event = match on {
            ScheduleEventArg::PrMerged => Event::PrMerged,
            ScheduleEventArg::ChecksFailed => Event::ChecksFailed,
            ScheduleEventArg::TodoReady => Event::TodoReady,
        };
        s.when = match std::mem::take(&mut s.when) {
            When::Event { event: was, repo, label, mine } if was == event => When::Event { event, repo, label, mine },
            _ => When::Event { event, repo: String::new(), label: String::new(), mine: false },
        };
    }
    if o.when_fired {
        s.when = When::Fired;
    }
    s.when = spare_when(std::mem::take(&mut s.when), o.spare, o.left, o.before_reset)?;
    match &mut s.when {
        When::Watch { every, mode, .. } => {
            if let Some(e) = o.every {
                *every = e;
            }
            if let Some(v) = o.value {
                *mode = if v { WatchMode::Value } else { WatchMode::Lines };
            }
        }
        _ if o.every.is_some() || o.value.is_some() => bail!("--every and --value are for a schedule that runs on a watch (--watch)."),
        _ => {}
    }
    match &mut s.when {
        When::Event { repo, label, mine, .. } => {
            if let Some(r) = o.repo {
                *repo = r.trim().to_string();
            }
            if let Some(l) = o.label {
                *label = l.trim().to_string();
            }
            if let Some(m) = o.mine {
                *mine = m;
            }
        }
        _ if o.repo.is_some() || o.label.is_some() || o.mine.is_some() => bail!("--repo, --mine and --label are for a schedule that runs on an event (--on)."),
        _ => {}
    }
    let had_prompt = o.prompt.is_some() || o.prompt_file.is_some();
    if let Some(prompt) = read_text(o.prompt, o.prompt_file)? {
        s.run.prompt = prompt;
    }
    let was_to = s.run.to;
    if let Some(cmd) = o.command {
        s.run.to = To::Command;
        s.run.command = cmd;
        s.run.session.clear();
        s.run.worktree = false;
    } else if was_to == To::Command && had_prompt && o.to.is_none() && o.thread.is_none() && o.to_bot.is_none() {
        s.run.to = To::New;
    }
    if let Some(bot) = o.to_bot {
        let found = crate::bots::load()?.find(&bot).cloned().ok_or_else(|| anyhow!("There's no bot named {}. `codealong bot list` lists them.", bot.trim()))?;
        (s.run.to, s.run.bot) = (To::Bot, found.id);
        s.run.session.clear();
    }
    match (o.to.as_deref().map(str::trim), o.thread) {
        (Some("me"), _) => match find_me(c)?.0 {
            // A bot's session's follow-up goes to its bot, so it reaches the session the bot keeps
            // going then, not this one once another has taken over from it.
            Some(me) => match crate::bots::of_session(&crate::bots::load()?, &crate::schedules::load_runs()?, &me) {
                Some((bot, _)) => {
                    eprintln!("This session is the bot {}{}'s, so the schedule wakes the bot.", crate::bots::PREFIX, bot.slug);
                    (s.run.to, s.run.bot) = (To::Bot, bot.id.clone());
                    s.run.session.clear();
                }
                None => (s.run.to, s.run.session) = (To::Session, me),
            },
            None => bail!("No session runs this command, so there's no `me` to send to. Give a session's key."),
        },
        (Some(key), _) => {
            let key = session_in(key)?;
            let board = c.loaded_board()?;
            if !all_sessions(board).iter().any(|(x, _)| x.key == key) {
                return Err(no_session(board, key));
            }
            (s.run.to, s.run.session) = (To::Session, key.to_string());
        }
        (None, Some(thread)) => (s.run.to, s.run.session) = (if thread { To::Thread } else { To::New }, String::new()),
        (None, None) => {}
    }
    if let Some(after) = o.fresh_after {
        if s.run.to != To::Thread {
            bail!("--fresh-after is for a schedule that keeps one session going (--thread).");
        }
        s.run.fresh_after = after.trim().to_string();
    }
    // Where its sessions start, and where its watch and its check run: a schedule that sends to a
    // session keeps its worktree for those, and does without one outside any.
    if o.chat {
        (s.run.folder, s.run.worktree) = (String::new(), false);
    } else if let Some(worktree) = o.worktree {
        if worktree.trim().is_empty() && s.run.to == To::Command {
            (s.run.folder, s.run.worktree) = (String::new(), false);
        } else {
            let dir = if worktree == "." { cwd()? } else { expand(&worktree) };
            s.run.folder = match resolve_worktree_path(c.loaded_board()?, &dir)? {
                Some((_, path)) => path,
                None => bail!("{} isn't in a worktree Codealong knows. Give one with --worktree, or --chat for no project.", tilde(&dir)),
            };
        }
    } else if adding {
        let dir = cwd()?;
        s.run.folder = match resolve_worktree_path(c.loaded_board()?, &dir)? {
            Some((_, path)) => path,
            None if matches!(s.run.to, To::Session | To::Command | To::Bot) => String::new(),
            None => bail!("{} isn't in a worktree Codealong knows. Give one with --worktree, or --chat for no project.", tilde(&dir)),
        };
    } else if matches!(was_to, To::Session | To::Command) && matches!(s.run.to, To::New | To::Thread) && s.run.folder.is_empty() {
        // One that ran outside any worktree would start chats from now on.
        bail!("Say where its sessions start: --worktree <path>, or --chat for no project.");
    }
    if let Some(fresh) = o.new_worktree {
        s.run.worktree = fresh;
    }
    if s.run.worktree && s.run.folder.is_empty() && matches!(s.run.to, To::New | To::Thread) {
        bail!("A chat has no repo to make a worktree of: give --worktree too.");
    }
    if let Some(account) = o.account {
        s.run.account = if account == "auto" { String::new() } else { account };
    }
    if let Some(model) = o.model {
        s.run.model = Some(model).filter(|m| !m.trim().is_empty());
    }
    if let Some(effort) = o.effort {
        s.run.effort = Some(effort).filter(|e| !e.is_empty());
    }
    if let Some(place) = o.place {
        s.run.place = match place.as_str() {
            "" => None,
            p => Some(place_of(PlaceArg::from_str(p, false).map_err(|e| anyhow!(e))?)),
        };
    }
    if let Some(only_if) = o.only_if {
        s.only_if = only_if;
    }
    if let Some(quiet) = o.quiet {
        s.quiet = quiet;
    }
    if let Some(notes) = o.notes {
        s.notes = notes;
    }
    if let Some(allow) = o.allow_overlap {
        s.overlap = if allow { Overlap::Allow } else { Overlap::Skip };
    }
    if let Some(skip) = o.skip_missed {
        s.catch_up = if skip { CatchUp::Skip } else { CatchUp::Once };
    }
    if let Some(n) = o.per_day {
        s.per_day = match n.trim() {
            "" => None,
            n => Some(n.parse().map_err(|_| anyhow!("Couldn't read “{n}” as how many runs a day: give a number, or \"\" for no limit."))?),
        };
    }
    if let Some(once) = o.once {
        s.once = once;
    }
    if let Some(paused) = o.paused {
        s.paused = paused;
    }
    // Which machines run it: --prefer names one for it to go to, while it runs on one of them.
    let one = o.runs_on.map_or(matches!(s.runs_on, RunsOn::One { .. }), |r| r == RunsOnArg::One);
    if o.prefer.is_some() && !one {
        bail!("--prefer is for --runs-on one.");
    }
    s.runs_on = match (o.runs_on, o.prefer) {
        (Some(RunsOnArg::This), _) => RunsOn::This,
        (Some(RunsOnArg::Every), _) => RunsOn::Every,
        (_, Some(p)) if p.trim().is_empty() => RunsOn::One { prefer: String::new() },
        (_, Some(p)) => RunsOn::One { prefer: preferred_machine(&p)? },
        (Some(RunsOnArg::One), None) => match std::mem::take(&mut s.runs_on) {
            RunsOn::One { prefer } => RunsOn::One { prefer },
            _ => RunsOn::One { prefer: String::new() },
        },
        (None, None) => std::mem::take(&mut s.runs_on),
    };
    Ok(s)
}

/// The device key of the machine `--prefer` names: one of your linked machines, or this one.
fn preferred_machine(named: &str) -> Result<String> {
    let view = ask_devices_summary()?;
    if !view.enabled {
        bail!("Your devices are off: turn them on in Settings › Devices, and link your other machines, for a schedule to run on them.");
    }
    if named.trim().eq_ignore_ascii_case("this") || named.trim().eq_ignore_ascii_case(&view.me.name) {
        return Ok(view.me.key);
    }
    Ok(which_device(&view, named, &[Listed::Linked])?.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::lane;
    use crate::model::Board;
    use crate::start::Place;

    /// An agent asked to move a daily schedule's time removed it and added it again, twice,
    /// which gave it a new id and lost its runs and notes (2026-10-31): `schedule edit` changes
    /// what it's given and keeps the rest.
    #[test]
    fn a_schedule_is_edited_in_place() {
        use crate::schedules::{CatchUp, Event, Run, Schedule, To, WatchMode, When};
        let parse = |a: &[&str]| Cli::try_parse_from(["codealong", "schedule"].into_iter().chain(a.iter().copied())).map(|c| c.cmd);
        let edit = |a: &[&str]| match parse(&[&["edit", "standup"], a].concat()) {
            Ok(Cmd::Schedule { cmd: ScheduleCmd::Edit(e) }) => e,
            other => panic!("{other:?}"),
        };
        let tmp = crate::store::test_dir("schedule-cli-worktree");
        let northwind = tmp.join("northwind");
        let northwind_src = northwind.join("src");
        let nested = northwind.join(".claude/worktrees/fresh");
        std::fs::create_dir_all(&northwind_src).unwrap();
        std::fs::create_dir_all(nested.join(".git")).unwrap();
        let nw_str = northwind.to_string_lossy().into_owned();
        let nw_src_str = northwind_src.to_string_lossy().into_owned();
        let board = Board { lanes: vec![lane("/work/atlas", vec![crate::fixtures::session("claude:claude:kestrel")]), lane(&nw_str, vec![])], ..Board::default() };
        let mut c = Client { app: None, verbose: false, cfg: None, board: Some(board), unlisted_running: Default::default(), from_app: false, started: false, said: false, me: Some((Some("claude:claude:kestrel".into()), Some("environment"))), active_archived: None, elsewhere: None, veiled: None, apart: Vec::new(), mock_ask: None };
        let daily = Schedule {
            id: "s-1".into(),
            name: "standup".into(),
            when: When::Time { rule: "daily 15:00".into() },
            run: Run { to: To::Thread, folder: "/work/atlas".into(), account: "work".into(), model: Some("opus".into()), prompt: "Sum up the day".into(), ..Run::default() },
            quiet: true,
            per_day: Some(2),
            created_at: 5,
            ..Schedule::default()
        };
        let mut with = |s: &Schedule, a: &[&str]| with_options(&mut c, s.clone(), edit(a).options, false);

        // Its time alone changes.
        let moved = with(&daily, &["--at", "daily 14:00"]).unwrap();
        assert_eq!(moved, Schedule { when: When::Time { rule: "daily 14:00".into() }, ..daily.clone() });
        // Nothing given changes nothing.
        assert_eq!(with(&daily, &[]).unwrap(), daily);
        // A yes-or-no one goes off with `=no`, and a text one comes off when it's empty.
        let off = with(&daily, &["--quiet=no", "--model", "", "--per-day", "", "--thread=no", "--skip-missed"]).unwrap();
        assert_eq!((off.quiet, off.run.model, off.per_day, off.run.to, off.catch_up), (false, None, None, To::New, CatchUp::Skip));
        let placed = with(&daily, &["--effort", "high", "--in", "terminal"]).unwrap();
        assert_eq!((placed.run.effort.as_deref(), placed.run.place), (Some("high"), Some(Place::Terminal)));
        let unplaced = with(&placed, &["--effort", "", "--in", ""]).unwrap();
        assert_eq!((unplaced.run.effort, unplaced.run.place), (None, None));
        assert!(parse(&["edit", "standup", "--in", "somewhere"]).is_err());
        assert!(parse(&["edit", "standup", "--quiet", "no"]).is_err(), "`no` isn't taken for the schedule's name");
        assert!(with(&daily, &["--per-day", "twice"]).unwrap_err().to_string().contains("how many runs a day"));
        // Sent to its session from now on, then on to another worktree.
        let mine = with(&daily, &["--to", "me"]).unwrap();
        assert_eq!((mine.run.to, mine.run.session.as_str(), mine.run.folder.as_str()), (To::Session, "claude:claude:kestrel", "/work/atlas"));
        assert_eq!(with(&daily, &["--worktree", &nw_src_str]).unwrap().run.folder, nw_str);
        // Mistyped child path and unlisted nested worktree fail rather than binding to the parent checkout.
        let typo = northwind.join("typo").to_string_lossy().into_owned();
        assert!(with(&daily, &["--worktree", &typo]).unwrap_err().to_string().contains("isn't there."));
        let nested_str = nested.to_string_lossy().into_owned();
        assert!(with(&daily, &["--worktree", &nested_str]).unwrap_err().to_string().contains("checkout the board doesn't list yet"));
        assert!(with(&daily, &["--to", "claude:claude:nobody"]).is_err());
        // A session's link sends to the session it names, and one that names none to nobody.
        assert_eq!(with(&daily, &["--to", "codealong://session/claude:claude:kestrel"]).unwrap().run.session, "claude:claude:kestrel");
        assert!(with(&daily, &["--to", "codealong://session/"]).is_err());
        // One that sends to a session outside any worktree is told where new ones start.
        let outside = Schedule { run: Run { to: To::Session, session: "claude:claude:kestrel".into(), folder: String::new(), ..daily.run.clone() }, ..daily.clone() };
        assert!(with(&outside, &["--thread"]).unwrap_err().to_string().contains("--worktree"));
        assert_eq!(with(&outside, &["--thread", "--chat"]).unwrap().run.to, To::Thread);

        // A watch keeps how often it looks through a new command, and changes it alone.
        let watch = Schedule { when: When::Watch { command: "./deploys".into(), every: "10m".into(), mode: WatchMode::Lines }, ..daily.clone() };
        assert_eq!(with(&watch, &["--watch", "./releases"]).unwrap().when, When::Watch { command: "./releases".into(), every: "10m".into(), mode: WatchMode::Lines });
        assert_eq!(with(&watch, &["--every", "1h", "--value"]).unwrap().when, When::Watch { command: "./deploys".into(), every: "1h".into(), mode: WatchMode::Value });
        assert!(with(&daily, &["--every", "1h"]).unwrap_err().to_string().contains("--watch"));
        // An event keeps its filters while it's that event, and starts without them as another.
        let merged = with(&daily, &["--on", "pr-merged", "--repo", "northwind/web"]).unwrap();
        assert_eq!(merged.when, When::Event { event: Event::PrMerged, repo: "northwind/web".into(), label: String::new(), mine: false });
        assert_eq!(with(&merged, &["--mine"]).unwrap().when, When::Event { event: Event::PrMerged, repo: "northwind/web".into(), label: String::new(), mine: true });
        assert_eq!(with(&merged, &["--on", "todo-ready"]).unwrap().when, When::Event { event: Event::TodoReady, repo: String::new(), label: String::new(), mine: false });
        assert!(with(&daily, &["--label", "bug"]).unwrap_err().to_string().contains("--on"));
        assert!(with(&daily, &["--fresh-after", "1d", "--thread=no"]).is_err());
        assert!(parse(&["edit", "standup", "--at", "daily 9:00", "--when-fired"]).is_err());

        // On spare usage: how much and how soon kept while it is, and either alone only for one.
        let spare = with(&daily, &["--spare", "--thread=no"]).unwrap();
        assert_eq!((spare.when.clone(), spare.run.to), (When::spare(), To::New));
        assert_eq!(with(&spare, &["--left", "50"]).unwrap().when, When::Spare { left: 50, before: "8h".into() });
        assert_eq!(with(&spare, &["--spare", "--before-reset", " 1d "]).unwrap().when, When::Spare { left: 30, before: "1d".into() });
        assert!(with(&daily, &["--left", "50"]).unwrap_err().to_string().contains("--spare"));
        assert_eq!(with(&spare, &["--at", "daily 9:00"]).unwrap().when, When::Time { rule: "daily 9:00".into() });
        assert!(parse(&["edit", "standup", "--spare", "--at", "daily 9:00"]).is_err());
        assert!(parse(&["edit", "standup", "--spare", "--to-bot", "triage"]).is_err());

        // Add's options read as they did, before its name too.
        let Ok(Cmd::Schedule { cmd: ScheduleCmd::Add(a) }) = parse(&["add", "--quiet", "triage", "--at", "weekdays 9:00", "--thread", "--prompt", "-x"]) else { panic!() };
        assert_eq!((a.name.as_str(), a.options.quiet, a.options.thread, a.options.prompt.as_deref()), ("triage", Some(true), Some(true), Some("-x")));
        // A new one says when it runs, on spare usage too.
        let add = |a: &[&str]| match parse(&[&["add", "spend"], a].concat()) {
            Ok(Cmd::Schedule { cmd: ScheduleCmd::Add(a) }) => says_when(&a.options),
            other => panic!("{other:?}"),
        };
        assert!(add(&["--spare", "--prompt", "Tidy up"]).is_ok());
        assert!(add(&["--prompt", "Tidy up"]).unwrap_err().to_string().contains("--spare"));

        // Command-only schedule: add, edit in place, clear folder, switch back to prompt, and reject conflicting agent flags.
        let cmd = with(&daily, &["--command", "python3 prune.py"]).unwrap();
        assert_eq!((cmd.run.to, cmd.run.command.as_str(), cmd.run.session.as_str(), cmd.run.worktree), (To::Command, "python3 prune.py", "", false));
        let home_cmd = with(&cmd, &["--worktree", ""]).unwrap();
        assert_eq!(home_cmd.run.folder, "");
        // An explicit `--worktree .` outside any known worktree fails rather than silently becoming home.
        assert!(with(&cmd, &["--worktree", "."]).is_err());
        let back = with(&cmd, &["--prompt", "Now use an agent"]).unwrap();
        assert_eq!((back.run.to, back.run.prompt.as_str()), (To::New, "Now use an agent"));
        assert!(parse(&["add", "cleanup", "--at", "daily 9:00", "--command", "echo ok", "--prompt", "hi"]).is_err());
        assert!(parse(&["add", "cleanup", "--at", "daily 9:00", "--command", "echo ok", "--quiet"]).is_err());
        // Omitting `--worktree` on `add --command` outside any known worktree defaults to home.
        let Ok(Cmd::Schedule { cmd: ScheduleCmd::Add(added_cmd) }) = parse(&["add", "cleanup", "--at", "daily 9:00", "--command", "echo ok"]) else { panic!() };
        let added = with_options_in(&mut c, Schedule { name: added_cmd.name.clone(), ..Schedule::default() }, added_cmd.options.clone(), true, || Ok(tmp.join("elsewhere"))).unwrap();
        assert_eq!((added.run.to, added.run.folder.as_str()), (To::Command, ""));
        // Inferred cwd inside an unlisted nested worktree fails rather than binding to the parent checkout.
        let err = with_options_in(&mut c, Schedule { name: added_cmd.name.clone(), ..Schedule::default() }, added_cmd.options.clone(), true, || Ok(nested.clone())).unwrap_err();
        assert!(err.to_string().contains("checkout the board doesn't list yet"), "{err}");
        // Still-loading board refuses to save home permanently when adding a `--command` or `--to` schedule.
        let mut loading_c = Client { app: None, verbose: false, cfg: None, board: Some(Board { loading: true, ..Board::default() }), unlisted_running: Default::default(), from_app: false, started: false, said: false, me: Some((Some("claude:claude:kestrel".into()), Some("environment"))), active_archived: None, elsewhere: None, veiled: None, apart: Vec::new(), mock_ask: None };
        let err = with_options_in(&mut loading_c, Schedule { name: added_cmd.name, ..Schedule::default() }, added_cmd.options, true, || Ok(northwind.clone())).unwrap_err();
        assert!(err.to_string().contains("still reading its worktrees"), "{err}");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// The command works a schedule's items out again from the files, but the board the app sends
    /// it leaves out your other machines: for one they share, what the app said of it stands, when
    /// it runs next too, or a window on spare usage another machine ran would show as still to come.
    #[test]
    fn what_the_app_says_of_a_shared_schedule_stands() {
        use crate::schedules::{Item, RunsOn, Schedule, When};
        let shared = Schedule { id: "s-1".into(), when: When::spare(), runs_on: RunsOn::One { prefer: String::new() }, updated_at: 7, ..Schedule::default() };
        let item = |s: &Schedule, next_at: Option<i64>| Item { schedule: s.clone(), next_at, ..Item::default() };
        let mine = Schedule { id: "s-2".into(), ..shared.clone() };
        let mine = Schedule { runs_on: RunsOn::This, ..mine };
        let mut items = vec![item(&shared, Some(100)), item(&mine, Some(100))];
        let app = vec![Item { here: Some("Mac mini".into()), ..item(&shared, Some(500)) }, item(&mine, Some(500))];
        from_app(&mut items, &app);
        assert_eq!((items[0].next_at, items[0].here.as_deref()), (Some(500), Some("Mac mini")));
        assert_eq!(items[1].next_at, Some(100), "one this machine alone runs is as the files say");
        // Changed since the app last said, it's as the files say.
        let mut changed = vec![item(&Schedule { updated_at: 8, ..shared.clone() }, Some(100))];
        from_app(&mut changed, &app);
        assert_eq!(changed[0].next_at, Some(100));
    }

    /// What `schedule list` prints of the schedules that read stays as it was: one this version can't
    /// read is only added after them, and `show` says why and what the file holds.
    #[test]
    fn those_this_version_cant_read_are_added_after_the_rest() {
        use crate::schedules::{File, Item, Schedule};
        let items = vec![Item { schedule: Schedule { id: "s-1".into(), name: "Morning".into(), ..Schedule::default() }, when_words: "Daily at 9:00".into(), ..Item::default() }];
        let file: File = serde_json::from_str(r#"{"schedules": [{"id": "s-2", "name": "Later", "run": {"to": "bot", "bot": "b-1"}, "when": {"kind": "someday"}}]}"#).unwrap();
        let read = serde_json::to_string_pretty(&items).unwrap();
        assert_eq!(serde_json::to_string_pretty(&listed(&items, &[])).unwrap(), read);
        let both = serde_json::to_string_pretty(&listed(&items, &file.unread)).unwrap();
        assert!(both.starts_with(&read[..read.len() - 2]) && both.contains(r#""unread": true"#) && both.contains(r#""why": "It's a kind this version doesn't know (someday).""#), "{both}");
        assert_eq!(unread_text(&[]), "");
        let text = unread_text(&file.unread);
        assert!(text.starts_with("\nNot run by this version") && text.contains("“Later”") && text.contains("s-2"), "{text}");

        let shown = unread_shown(&file.unread[0], false).unwrap();
        assert!(shown.starts_with("“Later” (s-2)\nNot run by this version: It's a kind this version doesn't know (someday).\nWakes: b-1\n"), "{shown}");
        assert!(shown.ends_with(&file.unread[0].raw));
        let json: serde_json::Value = serde_json::from_str(&unread_shown(&file.unread[0], true).unwrap()).unwrap();
        assert_eq!((json["unread"].as_bool(), json["id"].as_str(), json["entry"].as_u64(), json["written"]["when"]["kind"].as_str()), (Some(true), Some("s-2"), Some(1), Some("someday")));
    }
}
