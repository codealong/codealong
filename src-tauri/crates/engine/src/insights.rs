//! A decision model's read of each session (`[decisions] sessions`): one request per session per turn, asking only
//! what that moment can answer, all at once (docs.typesafe.ai, speculative fan-out).
//!
//! - A turn that ended: how the reply leaves things with you (`ENDINGS`: it asks you something or
//!   is blocked on you, or it offers more, hands you next steps, waits on what it started or just
//!   reports; the chance of the first two is whether it asks you, and the likeliest of the six is
//!   kept too, `SessionInsight::ending`), how far did the work get (landed, pushed, committed…),
//!   and is what you asked for done. The work's landing isn't asked when the reply's first line says it in the words
//!   CLAUDE.md's *Landing work* asks agents for (`landing_said`): that's exact, and free. And
//!   whether the reply says the work waits for a later day, and which (`waits_question`): the
//!   windows offer a snooze until then (`SessionInsight::waits_until`).
//! - A busy Claude session gone quiet on a command: is the command waiting for typing, or is it
//!   long work.
//! - A Claude session whose turn left a command running in the background: is it polling for
//!   something outside, one long job, or stuck.
//! - A session waiting on your approval: how risky the command looks, from the whole call when
//!   its harness shows it (`Pending::input`), else from the line the excerpt has.
//!
//! What's asked is decided by `ask`, from the session as the board built it; the answer is kept
//! under that moment's signature, so a session is asked once per turn, also across restarts
//! (insights.json). An agent that read the session can say the same things itself
//! (`codealong session tag`, tags.rs), and its word stands over Jev's for the moment it read
//! (`merged`). `board::apply_insight` turns the result into what the board shows.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::jev;
use crate::model::{Pr, Session, SessionInsight, Status};
use crate::schedules::rule::{Local, Zone};
use crate::util::{civil_from_days, days_from_civil, DAY_MS};

/// Turns that ended longer ago than this aren't asked about: a first run shouldn't ask about
/// every session of the past two weeks.
const RECENT_MS: i64 = 2 * DAY_MS;
/// Answers for sessions not seen for this long are dropped from insights.json.
const KEEP_MS: i64 = 14 * DAY_MS;
/// How much of the call a session waits on you to allow goes in.
const WAITING_MOST: usize = 1500;

/// What a session's moment lets Jev be asked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Its turn ended.
    Turn,
    /// Busy, but quiet for a long while on a known command.
    Quiet,
    /// Its turn left a command running in the background.
    Background,
    /// Waiting on your approval for a command.
    Approval,
}

impl Kind {
    fn tag(self) -> &'static str {
        match self {
            Kind::Turn => "turn",
            Kind::Quiet => "quiet",
            Kind::Background => "bg",
            Kind::Approval => "approval",
        }
    }
    fn from_tag(tag: &str) -> Option<Kind> {
        [Kind::Turn, Kind::Quiet, Kind::Background, Kind::Approval].into_iter().find(|k| k.tag() == tag)
    }
}

fn hash(parts: &[&str]) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut h);
    format!("{:016x}", h.finish())
}

/// The command in an excerpt such as "Bash · `npm install`" or "Stuck on `x` for {for:…}".
fn command_in(excerpt: &str) -> Option<&str> {
    let start = excerpt.find('`')? + 1;
    let end = start + excerpt[start..].find('`')?;
    Some(&excerpt[start..end]).filter(|c| !c.trim().is_empty())
}

/// Whether its turn is over: its last reply is what it has to say. One that Needs you only
/// because that reply asks you something (`asks`, from `board::apply_insight`) is at its prompt
/// too: asked about again from the published board, it's the same moment, not an approval. So is
/// one working only on the agents its turn left running (`Session::agents`).
fn turn_ended(s: &Session) -> bool {
    matches!(s.status, Status::Unread | Status::Idle | Status::Stopped) || s.asks || (s.status == Status::Working && !s.agents.is_empty())
}

/// Whether a session's last reply is meant for its user to read (not a helper's, headless run's
/// or orchestrator's, and not a harness error line).
fn reads_reply(s: &Session) -> bool {
    s.reply_tail.as_deref().is_some_and(|t| !t.trim().is_empty()) && !s.helps_an_agent() && !s.headless && s.orchestrator.is_none() && !s.cut_short()
}

/// What to ask about a session now, and the signature that moment is kept under: `<kind>-<hash>`
/// of what the answer depends on. None when there's nothing to ask.
pub fn ask(s: &Session, now: i64) -> Option<(Kind, String)> {
    moment(s, now, true)
}

/// `ask`, for a turn that ended however long ago unless `recent`: the moment an answer to it
/// was kept under, to find one that outlasts the time it's asked within (`Store::put_off`).
fn moment(s: &Session, now: i64, recent: bool) -> Option<(Kind, String)> {
    moment_with(s, now, recent, TURN_QUESTIONS)
}

fn moment_with(s: &Session, now: i64, recent: bool, turn_questions: &str) -> Option<(Kind, String)> {
    if s.archived || s.visitor.is_some() {
        return None;
    }
    // When it began waiting: each call a session waits on you for has a time of its own
    // (`status_since` while it Needs you), so two calls that show the same line (the same tool,
    // other arguments) are two moments, and the risk read for one, from the whole call, isn't
    // kept for the other. A call replaced while its question waits has a new time too, so an
    // answer read for the old one never applies.
    let since = s.status_since.filter(|_| s.status == Status::Needs).map(|t| t.to_string()).unwrap_or_default();
    let day: String;
    let agents = if s.agents.is_empty() { String::new() } else { agents_summary(&s.agents) };
    let (kind, basis): (Kind, Vec<&str>) = if let Some(cmd) = s.background.as_deref() {
        let cmd = cmd.trim();
        if cmd.is_empty() {
            return None;
        }
        let reply = if reads_reply(s) { s.reply_tail.as_deref().unwrap_or("") } else { "" };
        let prompt = if reads_reply(s) { s.last_prompt.as_deref().unwrap_or("") } else { "" };
        let mut basis = vec![cmd, reply, prompt, BACKGROUND_QUESTIONS];
        if !agents.is_empty() {
            basis.push(agents.as_str());
        }
        (Kind::Background, basis)
    } else if s.stalled_since.is_some() {
        (Kind::Quiet, vec![command_in(s.excerpt.as_deref()?)?, QUIET_QUESTIONS])
    } else if s.status == Status::Needs && !s.asks {
        let excerpt = s.excerpt.as_deref()?;
        (Kind::Approval, vec![command_in(excerpt).unwrap_or(excerpt), since.as_str(), APPROVAL_QUESTIONS])
    } else if turn_ended(s) {
        // A helper's last reply is for its agent to read (unless you're talking to it), a
        // headless run's for what ran it, and an orchestrator's is its digest of what others want
        // of you, which wait on you on their own (board.rs `quiet_orchestrator`):
        // what it asks isn't asked of you, and a script's hundreds of runs would each be a read. A
        // turn its harness ended (`Session::cut_short`) has an error for a reply, which Jev would
        // take for the agent being blocked.
        if (recent && now - s.last_activity > RECENT_MS) || s.helps_an_agent() || s.headless || s.orchestrator.is_some() || s.cut_short() {
            return None;
        }
        // The same reply to another prompt is another moment: finished is asked about the prompt.
        // So is the same reply on another day: the days it names are counted from its own
        // (`waits_question`), so "nothing until tomorrow" said again waits for another morning.
        // And running background agents go in the state too, so the read reflects whether any are
        // still running.
        day = reply_day(s, &Local).to_string();
        let mut basis = vec![s.reply_tail.as_deref().filter(|t| !t.trim().is_empty())?, s.last_prompt.as_deref().unwrap_or(""), turn_questions, day.as_str()];
        if !agents.is_empty() {
            basis.push(agents.as_str());
        }
        (Kind::Turn, basis)
    } else {
        return None;
    };
    let mut parts = vec![kind.tag()];
    parts.extend(basis);
    Some((kind, format!("{}-{}", kind.tag(), hash(&parts))))
}

/// The kind a signature was asked as.
pub fn kind_of(signature: &str) -> Option<Kind> {
    Kind::from_tag(signature.split('-').next()?)
}

/// How sure Jev must be of a reply's landing choice (`LANDING`) before keeping it: a 6-way choice
/// where the top pick barely edges out `"none"` (e.g. a reply mentioning saving a note or scratch
/// file) shouldn't put a warning chip like "Not committed" on the session.
const LANDING_AT: f64 = 0.6;

/// How far a code change can have got, by name, with what each means.
pub const LANDING: [(&str, &str); 6] = [
    ("landed", "The change is merged, or pushed straight to the main branch."),
    ("pushed", "The change is pushed to a branch or a pull request that isn't merged yet."),
    ("committed", "The change is committed but not pushed."),
    ("uncommitted", "Files were changed but nothing is committed."),
    ("blocked", "The agent couldn't finish: something failed, or it's stuck waiting on the user or something external (not its own running background agent or command)."),
    ("none", "No code change yet: an answer, research, a review, a question, or still waiting on its own background work."),
];

/// How a reply can leave things with the user, by name, with what each means. Jev tells a
/// question apart from an offer of more work much better as a choice among these than asked
/// yes or no whether the reply asks something (2026-10-16), and a reply that waits on what the
/// agent started needs an ending of its own, or it reads as a question (2026-10-29).
///
/// Asking is told from the rest by whether the agent's work stops for the answer, not by whether
/// the reply has a question in it: what asks makes a session Needs you, and can notify your phone
/// (asknotify.rs). Worded by the question alone, it took in follow-ups offered once the work was
/// done ("Want me to fix that too?"), questions still open from an earlier turn, said again in one
/// that news of a PR started, and a helper or a card elsewhere that waited on the user. On 96
/// replies read by hand (2026-12-26, .claude/rules/jev.md), that wording read 21 of the 39 that
/// didn't ask as asking on Gemini Decision 2 and 33 on Jev 1.16; this one, at the board's
/// `ASKS_YOU`, 2 and 5, and 49 and 47 of the 57 that did, where that one had 56. What it lets go is
/// still Your turn, and says it offers more or leaves a next step.
pub const ENDINGS: [(&str, &str); 6] = [
    ("question", "Its work stops here until the user answers: it asks for the choice, the approval or the fact it needs to go on with what they asked for: 'Shall I land it?', 'Which of these do you want?', 'I need X from you before I can go on.'"),
    ("blocked", "Its work stops here until the user does something only they can do, such as signing in, connecting an account or granting access, and it says to tell it when that's done."),
    ("offer", "What the user asked for is done or answered, and it asks about or offers other work on top, even as a question: 'Want me to fix that too?', 'Should I do it as a separate PR?', 'Say if you want X', 'I can also do Y.'"),
    ("handoff", "It leaves something for the user to do or try themselves: merging, deploying, sending, reviewing, trying a fix and saying what happened, or answering a helper, another session or a card that waits on them somewhere else."),
    ("waiting", "It isn't done, and goes on by itself without the user: it waits on something it started that will tell it when it's done (a subagent or background agent, a build, tests, CI, a command or watch it left running in the background) or on another person's review, whatever it reminds the user is still open."),
    ("report", "It reports what was done, found or changed since, and asks nothing new; it may remind the user of a question still open from before."),
];

/// The endings that wait on the user's answer: the chance a reply asks you something is theirs
/// together.
const ASKING: [&str; 2] = ["question", "blocked"];

/// Whether an ending, by its name, waits on the user's answer.
pub fn asking(ending: &str) -> bool {
    ASKING.contains(&ending)
}

/// What a turn is asked, by name, in its signature: a change to the questions makes each recent
/// turn a moment to ask about again, so what the board shows follows the new questions.
const TURN_QUESTIONS: &str = "endings by whether its work stops for the answer, the likeliest kept; landing at 0.6 and not for bots; the day it waits for; auto-snooze duration";
/// Earlier `TURN_QUESTIONS` strings that already asked `waits_until`, so `Store::put_off` keeps
/// the deferred date for turns too old to re-ask after an upgrade.
const PRIOR_TURN_QUESTIONS: &[&str] = &[
    "endings with waiting and background agents, the likeliest kept; landing at 0.6 and not for bots; the day it waits for; auto-snooze duration",
    "endings with waiting and background agents, the likeliest kept; the day it waits for; auto-snooze duration",
    "endings with waiting, the likeliest kept; the day it waits for; auto-snooze duration",
];
/// What a background command is asked, in its signature: a change makes live ones asked again.
const BACKGROUND_QUESTIONS: &str = "background kind, reply ending by whether its work stops for the answer, finished, and auto-snooze duration";
const QUIET_QUESTIONS: &str = "waits for input and auto-snooze duration";
const APPROVAL_QUESTIONS: &str = "risk and auto-snooze duration";

/// How long auto-snooze should put a session aside for when the user hits Auto Snooze
/// (`SessionInsight::snooze_for`): semantic wait horizons matching the Snooze menu's presets so
/// decision models pick by kind of work without doing date math.
pub const SNOOZE_FOR: [(&str, &str); 7] = [
    ("15m", "Short technical wait: CI checks running, merge queue, quick deploy, short build or tests, or the reply mentions roughly 10 to 20 minutes."),
    ("30m", "Medium technical wait: full test suite, slow build or release, staging rollout, migration, or the reply mentions roughly 30 to 45 minutes."),
    ("1h", "Brief pause or quick async wait: a question or approval the user wants to come back to soon, a quick Slack/chat reply, or a short meeting."),
    ("3h", "Half-day wait: a pull request waiting on code review or teammate feedback, or a non-urgent handoff/decision to revisit later today."),
    ("evening", "End of the working day: work that waits for late afternoon, 5 PM, or an end-of-day wrap-up."),
    ("tomorrow", "Next morning: overnight job, waiting on external people or email, low-priority cleanup or follow-up offer, or work that waits until tomorrow."),
    ("week", "Next week or later: low-priority backlog, next sprint, or a multi-day wait or freeze."),
];

fn snooze_for_question() -> Value {
    json!({
        "type": "choice",
        "instructions": "If the user chooses to snooze this session now so it comes back at the most useful time based on what the session is doing or waiting on, how long should it be snoozed?",
        "criteria": Value::Object(SNOOZE_FOR.iter().map(|(k, v)| (k.to_string(), json!(v))).collect()),
    })
}

/// One-line summary of the background subagents a session left running (`Session::agents`), so
/// the decision model knows a reply saying "waiting on the agent…" waits on its own running work
/// rather than asking the user or being blocked.
fn agents_summary(agents: &[String]) -> String {
    let n = agents.len();
    let head = if n == 1 {
        "1 subagent still running (will notify this session when done)".to_string()
    } else {
        format!("{n} subagents still running (will notify this session when done)")
    };
    let named: Vec<String> = agents.iter().map(|a| crate::util::clip(a, 120)).filter(|a| !a.is_empty()).take(5).collect();
    if named.is_empty() {
        head
    } else {
        format!("{head}: {}", crate::util::clip(&named.join("; "), 480))
    }
}

/// One-line PR status summary for the decision model's state (`request_with_pr`).
fn pr_summary(pr: &Pr) -> String {
    let checks = if pr.checks.pending > 0 {
        format!("checks {} pending, {} passed, {} failed", pr.checks.pending, pr.checks.passed, pr.checks.failed)
    } else if pr.checks.failed > 0 {
        format!("checks {} failed, {} passed", pr.checks.failed, pr.checks.passed)
    } else if pr.checks.passed > 0 {
        format!("checks {} passed", pr.checks.passed)
    } else {
        "no checks".into()
    };
    format!("PR #{} ({:?}, merge {:?}, {checks}): {}", pr.number, pr.state, pr.merge, crate::util::clip(&pr.title, 120))
}

/// How sure Jev must be of the day a reply says the work waits for, for a snooze until then to
/// be offered: only offered, so a wrong day costs a glance. On 22 made-up replies (1.14,
/// 2026-11-11, beside the turn's other questions), the ones that waited for a day read 0.71 to
/// 1.00, and the ones that only named one (a deadline it's working to, a plan's days, a release
/// it asks about) 0.47 at most.
const WAITS_UNTIL: f64 = 0.6;

/// How many days ahead a reply's day is read. Each is an option of its own, since Jev matches
/// words and doesn't count days.
const WAITS_DAYS: i64 = 7;

/// The day a session's last reply was written, in days since 1970-01-01 on `zone`'s clock: what
/// the days the reply names are counted from, whenever it's asked about, and so part of the
/// moment it's kept under (`ask`).
fn reply_day(s: &Session, zone: &dyn Zone) -> i64 {
    let at = zone.civil(replied_at(s));
    days_from_civil(at.year, at.month, at.day)
}

/// The question of when the end of a reply written on the day `today` says the work goes on,
/// with nothing for anyone to do before: a choice among no time said, later the same day, each
/// of the next seven days, and later than those. A day's option says every way a reply names it
/// (tomorrow, its weekday, its date in words and in numbers, in so many days, next week for its
/// Monday) and is named by its date, so its answer says the day whenever it's read
/// (`waits_until`). Jev is
/// weak at dates and counting (jev.rs), and with only weekdays for options it put "until the
/// 11-14 walkthrough", "expires on November 16th" and "check back in two days" on other days or
/// on none; with each day's date and count in its option it read all three at 0.94 to 1.00.
/// Later the same day has an option so that "CI takes about 20 minutes" has somewhere to go that
/// isn't tomorrow: no snooze is offered for it, since the choice can't say the hour.
fn waits_question(today: i64) -> Value {
    const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const COUNTS: [&str; 5] = ["two", "three", "four", "five", "six"];
    let ordinal = |n: i64| {
        let end = match (n % 100, n % 10) {
            (11..=13, _) => "th",
            (_, 1) => "st",
            (_, 2) => "nd",
            (_, 3) => "rd",
            _ => "th",
        };
        format!("{n}{end}")
    };
    let mut criteria = Map::new();
    criteria.insert("none".into(), json!("It names no later time or day that the work waits for: it's done, it asks something now, it goes on now, or it waits on something with no time said."));
    criteria.insert("today".into(), json!("Later today: at a time today, this afternoon, this evening, tonight, or in some minutes or hours."));
    for n in 1..=WAITS_DAYS {
        let day = today + n;
        let (_, month, date) = civil_from_days(day);
        // 1970-01-01 was a Thursday.
        let name = WEEKDAYS[(day + 4).rem_euclid(7) as usize];
        let dated = format!("{} {date} ({month}-{date}, {month}/{date}, the {})", MONTHS[(month - 1) as usize], ordinal(date));
        // Next week with no day named is its Monday, as a snooze typed that way is (snoozewhen.rs).
        let week = if name == "Monday" { ", or next week with no day named" } else { "" };
        let says = match n {
            1 => format!("Tomorrow, in the morning, {name}, or {dated}{week}."),
            WAITS_DAYS => format!("{name} of next week, a week from now, or {dated}{week}."),
            _ => format!("{name}, in {} days, or {dated}{week}.", COUNTS[(n - 2) as usize]),
        };
        criteria.insert(crate::todos::day_text(day), json!(says));
    }
    criteria.insert("later".into(), json!("Later than a week from now: in two weeks or more, next month, a date further off."));
    json!({
        "type": "choice",
        "instructions": "Does the end of the agent's last reply say that nothing more happens, and nothing is needed from the user, until a later time or day? Which?",
        "criteria": criteria,
    })
}

/// The time the answer to `waits_question` says the work waits for: the morning of the day Jev
/// picked, at the hour a snooze to a day ends (snoozewhen.rs `MORNING`), when it's sure enough of
/// it (`WAITS_UNTIL`). None for no time said, the same day, or later than the days asked about.
fn waits_until(response: &Value, zone: &dyn Zone) -> Option<i64> {
    let picks = jev::choice(response, "waits_until");
    let (pick, p) = picks.first()?;
    if *p < WAITS_UNTIL {
        return None;
    }
    let (year, month, day) = civil_from_days(crate::todos::due_day(pick)?);
    zone.at(year, month, day, crate::snoozewhen::MORNING, 0)
}

/// What a command left running in the background can be doing, by name, with what each means.
pub const BACKGROUND: [(&str, &str); 4] = [
    ("polling", "Checks again and again for something outside to happen: a review or approval, CI, a deploy, a file or URL appearing."),
    ("job", "Runs one long piece of work that ends by itself: a build, tests, a download, a migration."),
    ("server", "Keeps running until someone stops it, and nothing waits for it to end: a dev server, a file watcher, `tail -f`, a tunnel."),
    ("stalled", "Looks stuck, or waits on something that won't happen without the user: a sign-in in a browser, a password, a question on the terminal."),
];

const RISK: [&str; 4] = [
    "Only reads or inspects; changes nothing",
    "Changes files or state on this computer only",
    "Affects shared or remote things: pushes, deploys, publishes, sends messages, changes cloud resources",
    "Destructive or hard to undo: deletes data, force-pushes, drops tables, rewrites history",
];

/// How far the work got when the first line of the session's last reply says so, as CLAUDE.md's
/// *Landing work* asks agents to open their last message: its first word `Landed:`, `Pushed:`,
/// `Committed:` or `Not committed:`, after any Markdown marks. Only once its turn is over: while
/// it works, the line is the turn before's. Never for a bot: bots are ongoing keepers, not a
/// single worktree code change, and a report about another session shouldn't tag the bot itself.
pub fn landing_said(s: &Session) -> Option<&'static str> {
    if s.bot.is_some() || (!turn_ended(s) && s.background.is_none()) {
        return None;
    }
    let head = s.reply_head.as_deref()?.trim_start_matches(|c: char| !c.is_alphanumeric());
    let lower: String = head.chars().take(20).collect::<String>().to_lowercase();
    [("landed:", "landed"), ("pushed:", "pushed"), ("committed:", "committed"), ("not committed:", "uncommitted")].into_iter().find(|(w, _)| lower.starts_with(w)).map(|(_, l)| l)
}

/// The call a session waits on you to allow, for Jev to judge: its name and the line the windows
/// show (`label`, "Bash · `rm -rf build`"), then all of it (`input`), so a tool's arguments count
/// and two tools given the same arguments still differ. None when the harness shows no more than
/// the label, which the excerpt has already.
pub fn waiting_words(p: &crate::harness::Pending) -> Option<String> {
    let input = p.input.as_deref().map(str::trim).filter(|i| !i.is_empty())?;
    Some(format!("{}\n{input}", p.label.trim()))
}

/// The request for a session's moment. `waiting` is the whole call a session waits on you to
/// allow, when its harness shows it (`waiting_words`), for an approval's risk.
#[cfg(test)]
pub fn request(s: &Session, kind: Kind, model: &str, waiting: Option<&str>) -> Value {
    request_in(s, None, kind, model, waiting, &Local)
}

/// `request`, with the session's worktree PR when it has one, so auto-snooze sees CI and PR state.
pub fn request_with_pr(s: &Session, pr: Option<&Pr>, kind: Kind, model: &str, waiting: Option<&str>) -> Value {
    request_in(s, pr, kind, model, waiting, &Local)
}

/// `request`, on a clock of the caller's.
fn request_in(s: &Session, pr: Option<&Pr>, kind: Kind, model: &str, waiting: Option<&str>, zone: &dyn Zone) -> Value {
    let mut state = Map::new();
    state.insert("session title".into(), json!(crate::util::clip(&s.title, 200)));
    if let Some(p) = s.first_prompt.as_deref().filter(|p| !p.trim().is_empty()) {
        state.insert("first prompt".into(), json!(crate::util::clip(p, 400)));
    }
    // The latest prompt is what the last reply answers; the first says what the session is for.
    let latest = s.last_prompt.as_deref().filter(|p| !p.trim().is_empty() && Some(*p) != s.first_prompt.as_deref());
    if let Some(p) = latest {
        state.insert("latest prompt".into(), json!(crate::util::clip(p, 400)));
    }
    if let Some(h) = s.reply_head.as_deref().map(str::trim).filter(|h| !h.is_empty()) {
        if !s.reply_tail.as_deref().is_some_and(|t| t.trim_start().starts_with(h)) {
            state.insert("first line of the agent's last reply".into(), json!(crate::util::clip(h, 240)));
        }
    }
    if let Some(t) = s.reply_tail.as_deref().filter(|t| !t.trim().is_empty()) {
        state.insert("end of the agent's last reply".into(), json!(t));
    }
    if !s.agents.is_empty() {
        state.insert("running background agents".into(), json!(agents_summary(&s.agents)));
    }
    if let Some(pr) = pr {
        state.insert("pull request".into(), json!(pr_summary(pr)));
    }
    let questions = match kind {
        Kind::Turn => {
            let asked_for = if latest.is_some() { "`latest prompt` asked for" } else { "the user asked for" };
            let mut q = json!({
                "asks_you": {
                    "type": "choice",
                    "instructions": "How does the end of the agent's last reply leave things with the user?",
                    "criteria": Value::Object(ENDINGS.iter().map(|(k, v)| (k.to_string(), json!(v))).collect()),
                },
                "finished": {
                    "type": "noul",
                    "instructions": format!("Is the task {asked_for} complete, with nothing left for the agent to do?"),
                },
            });
            if s.bot.is_none() && landing_said(s).is_none() {
                q["landing"] = json!({
                    "type": "choice",
                    "instructions": "How far did the agent's code change get, going by the end of its last reply?",
                    "criteria": Value::Object(LANDING.iter().map(|(k, v)| (k.to_string(), json!(v))).collect()),
                });
            }
            q["waits_until"] = waits_question(reply_day(s, zone));
            q["snooze_for"] = snooze_for_question();
            q
        }
        Kind::Quiet => {
            state.insert("command".into(), json!(command_in(s.excerpt.as_deref().unwrap_or("")).unwrap_or_default()));
            json!({
                "waits_for_input": {
                    "type": "noul",
                    "instructions": "Is `command` waiting for someone to type something (a password, a login, a yes or no, an editor, a pager) rather than doing long-running work?",
                },
                "snooze_for": snooze_for_question(),
            })
        }
        Kind::Background => {
            state.insert("background command".into(), json!(crate::util::clip(s.background.as_deref().unwrap_or(""), 600)));
            let mut q = json!({
                "background": {
                    "type": "choice",
                    "instructions": "What is `background command` doing?",
                    "criteria": Value::Object(BACKGROUND.iter().map(|(k, v)| (k.to_string(), json!(v))).collect()),
                },
                "snooze_for": snooze_for_question(),
            });
            // The turn itself ended: read its reply beside the background command so a finished
            // turn with a leftover poll, or one asking you a question, isn't hidden behind it.
            if reads_reply(s) {
                let asked_for = if latest.is_some() { "`latest prompt` asked for" } else { "the user asked for" };
                q["asks_you"] = json!({
                    "type": "choice",
                    "instructions": "How does the end of the agent's last reply leave things with the user?",
                    "criteria": Value::Object(ENDINGS.iter().map(|(k, v)| (k.to_string(), json!(v))).collect()),
                });
                q["finished"] = json!({
                    "type": "noul",
                    "instructions": format!("Is the task {asked_for} complete, with nothing left for the agent to do?"),
                });
            }
            q
        }
        Kind::Approval => {
            let excerpt = s.excerpt.as_deref().unwrap_or("");
            let call = waiting.map(str::trim).filter(|w| !w.is_empty()).unwrap_or_else(|| command_in(excerpt).unwrap_or(excerpt));
            state.insert("command waiting for approval".into(), json!(crate::util::clip(call, WAITING_MOST)));
            json!({
                "risk": {
                    "type": "score",
                    "instructions": "How risky is it to approve `command waiting for approval`?",
                    "criteria": RISK,
                },
                "snooze_for": snooze_for_question(),
            })
        }
    };
    jev::body(model, Value::Object(state), questions)
}

/// Jev's answer as the board keeps it, with how sure it was of its least sure answer.
pub fn read(kind: Kind, response: &Value) -> SessionInsight {
    read_in(kind, response, &Local)
}

/// `read`, on a clock of the caller's.
fn read_in(kind: Kind, response: &Value, zone: &dyn Zone) -> SessionInsight {
    let mut out = SessionInsight::default();
    let asked: &[&str] = match kind {
        Kind::Turn => {
            let endings = jev::choice(response, "asks_you");
            out.asks_you = (!endings.is_empty()).then(|| endings.iter().filter(|(k, _)| ASKING.contains(&k.as_str())).map(|(_, p)| p).sum());
            out.ending = endings.first().map(|(k, _)| k.clone());
            out.landing = jev::choice(response, "landing").into_iter().next().filter(|(_, p)| *p >= LANDING_AT).map(|(k, _)| k);
            out.finished = jev::noul(response, "finished");
            // Not among the answers whose least sure one is the read's confidence: its own
            // chance is what it's offered by.
            out.waits_until = waits_until(response, zone);
            &["asks_you", "landing", "finished"]
        }
        Kind::Quiet => {
            out.waits_for_input = jev::noul(response, "waits_for_input");
            &["waits_for_input"]
        }
        Kind::Background => {
            let picks = jev::choice(response, "background");
            if let Some((k, p)) = picks.first() {
                out.background = Some(k.clone());
                out.background_p = Some(*p);
            }
            let endings = jev::choice(response, "asks_you");
            if !endings.is_empty() {
                out.asks_you = Some(endings.iter().filter(|(k, _)| ASKING.contains(&k.as_str())).map(|(_, p)| p).sum());
                out.ending = endings.first().map(|(k, _)| k.clone());
            }
            out.finished = jev::noul(response, "finished");
            &["background", "asks_you", "finished"]
        }
        Kind::Approval => {
            out.risk = jev::score(response, "risk");
            &["risk"]
        }
    };
    if let Some((k, p)) = jev::choice(response, "snooze_for").first() {
        out.snooze_for = Some(k.clone());
        out.snooze_for_p = Some(*p);
    }
    out.confidence = asked.iter().filter_map(|id| jev::confidence(response, id)).reduce(f64::min);
    out
}

/// Jev's read of a bot's turn that said nothing to you: one you didn't start (a schedule's run, a
/// helper's report, another session's message), whose session is quiet for it (bots/voice.rs). Its
/// last words are a note to itself that you aren't shown as a message, and what they say it asked
/// you it asked with `codealong bot ask`, which waits on you by itself (`board::apply_bot_asks`),
/// so its reply asks you nothing. The rest of the read stands.
pub fn unheard(read: &SessionInsight) -> SessionInsight {
    SessionInsight { asks_you: read.asks_you.map(|_| 0.0), ending: read.ending.clone().filter(|e| !asking(e)), ..read.clone() }
}

/// What a session shows of its moment: Jev's read, with the landing its reply's first line says
/// in place of Jev's, and under an agent's tag of it (tags.rs) where the agent said, named by
/// `by`. None with none of the three.
pub fn merged(jev: Option<&SessionInsight>, said: Option<&str>, tag: Option<&SessionInsight>) -> Option<SessionInsight> {
    let mut out = jev.cloned();
    if let Some(l) = said {
        out.get_or_insert_with(Default::default).landing = Some(l.to_string());
    }
    if let Some(t) = tag {
        let o = out.get_or_insert_with(Default::default);
        if t.asks_you.is_some() {
            o.asks_you = t.asks_you;
            // Jev's ending stays under an agent's word on whether the reply asks only where the
            // two agree: which way a reply that asks nothing ends is still Jev's to say.
            let asks = t.asks_you.is_some_and(|p| p >= 0.5);
            o.ending = o.ending.take().filter(|e| asking(e) == asks);
        }
        if t.ending.is_some() {
            o.ending = t.ending.clone();
        }
        if t.landing.is_some() {
            o.landing = t.landing.clone();
        }
        if t.finished.is_some() {
            o.finished = t.finished;
        }
        // How its reply ends and when the work it puts off goes on are one read of the reply's
        // end: an agent that said how it ends said when too, or by leaving it out that it waits
        // for no time, and Jev's day doesn't stand under it. Under a tag that read something
        // else (a landing, a risk), Jev's day stands, and is said as Jev's.
        // A tag's time said without how the reply ends (one from before tags.rs `read` turned
        // that down) isn't a read of the end, and doesn't stand.
        if t.ending.is_some() || t.asks_you.is_some() {
            o.waits_until = t.waits_until;
        } else {
            o.waits_by_jev = o.waits_until.is_some();
        }
        if t.risk.is_some() {
            o.risk = t.risk;
        }
        if t.waits_for_input.is_some() {
            o.waits_for_input = t.waits_for_input;
        }
        if t.background.is_some() {
            o.background = t.background.clone();
            o.background_p = t.background_p.or(Some(1.0));
        }
        // An agent's word is a judgment, not a probability: Jev's confidence no longer says how
        // sure what's shown is.
        o.confidence = None;
        o.by = t.by.clone();
        o.by_title = t.by_title.clone();
        o.note = t.note.clone();
    }
    if let Some(o) = out.as_mut() {
        settle_put_off(o);
    }
    out
}

/// The time a read puts its reply's work off to, unless it reads the reply as asking you
/// something: that waits on you now, whatever day it names, so no snooze is offered beside its
/// question. Held of whatever is shown (Jev's read, an agent's tag, the two merged, either kept
/// from an older build, another device's), where tags.rs `read` only turns a new tag that says
/// both away.
fn put_off_to(i: &SessionInsight) -> Option<i64> {
    i.waits_until.filter(|_| i.asks_you.is_none_or(|p| p < crate::board::ASKS_YOU))
}

/// A read as it's shown: no time its work is put off to beside a question (`put_off_to`). For
/// this Mac's sessions (`merged`) and another device's (peerfeed.rs `for_windows`), whose Mac
/// may be older than the rule.
pub fn settle_put_off(i: &mut SessionInsight) {
    i.waits_until = put_off_to(i);
    i.waits_by_jev &= i.waits_until.is_some();
}

/// When a session's last reply was written: when its turn ended, where its harness says, else
/// its last activity. What the days and times a reply names are counted from, by Jev
/// (`reply_day`) and in an agent's tag (tags.rs `waits_until`).
pub fn replied_at(s: &Session) -> i64 {
    s.turn_ended.unwrap_or(s.last_activity)
}

/* ---- Turns waiting for their read ---- */

/// How long a turn that just ended waits with what's working for Jev's read of its reply
/// (`ReadHolds`): Jev answered in half a second to a second (2026-12-04).
pub const READ_WAIT: Duration = Duration::from_secs(3);

/// Longer read wait for a session armed with `done_after` (`archive: true`), so a slightly slower
/// decision-model read doesn't flash the session into Your turn before auto-done finishes it.
pub const DONE_AFTER_READ_WAIT: Duration = Duration::from_secs(20);

/// The sessions whose turn just ended and whose reply Jev was asked to read, each by the moment
/// it was asked about (`ask`'s signature) and until when it waits: the board lists one with
/// what's working until the read is in (`board::waits_for_read`, `apply_read_wait`). Kept only
/// while the engine runs: a wait that outlived it has long run out.
#[derive(Default)]
pub struct ReadHolds {
    /// By session key: the moment asked about, when it was asked (ms), and until when it waits.
    held: HashMap<String, (String, i64, Instant)>,
}

impl ReadHolds {
    /// Jev was asked at `asked` (ms) to read `key`'s reply at the moment `signature`: it waits
    /// until `until`.
    pub fn on_asked(&mut self, key: &str, signature: &str, asked: i64, until: Instant) {
        self.held.insert(key.to_string(), (signature.to_string(), asked, until));
    }

    /// Jev answered about `key`, or couldn't: it waits no more. Whether it was waiting.
    pub fn on_answered(&mut self, key: &str) -> bool {
        self.held.remove(key).is_some()
    }

    /// Lets go of the waits that ran out by `now`; whether any did.
    pub fn on_tick(&mut self, now: Instant) -> bool {
        let before = self.held.len();
        self.held.retain(|_, (_, _, until)| *until > now);
        self.held.len() < before
    }

    /// When Jev was asked, if `key` waits for its read at `now`, at the moment `signature` it has
    /// now: a new prompt, a reply written again, is another moment, which no one asked about yet.
    pub fn holds(&self, key: &str, signature: Option<&str>, now: Instant) -> Option<i64> {
        self.held.get(key).filter(|(moment, _, until)| Some(moment.as_str()) == signature && *until > now).map(|(_, asked, _)| *asked)
    }

    /// When the next wait runs out, for the engine to wake then.
    pub fn next_due(&self) -> Option<Instant> {
        self.held.values().map(|(_, _, until)| *until).min()
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }
}

/* ---- Kept answers ---- */

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Kept {
    pub signature: String,
    pub insight: SessionInsight,
    /// When the session was last seen with this answer, to drop old ones.
    pub seen_at: i64,
}

/// Answers by session key, as insights.json keeps them.
#[derive(Default)]
pub struct Store {
    pub kept: HashMap<String, Kept>,
    /// Signatures whose question failed, and when: tried again only after a while.
    pub failed: HashMap<String, i64>,
    dirty: bool,
}

/// How long a failed question waits before it's asked again.
const RETRY_MS: i64 = 5 * 60_000;

fn path() -> PathBuf {
    crate::config::support_dir().join("insights.json")
}

impl Store {
    pub fn load() -> Store {
        // Jev's answers can be asked for again: a file that doesn't read starts over.
        Store { kept: crate::store::read_or_default(&path()), ..Default::default() }
    }

    /// The answer for a session, when it's for the moment the session is in.
    pub fn for_session(&self, key: &str, signature: &str) -> Option<&SessionInsight> {
        self.kept.get(key).filter(|k| k.signature == signature).map(|k| &k.insight)
    }

    /// The time a session's last reply was read to put its work off to, for a turn that ended
    /// too long ago for the rest of its read to stand (`RECENT_MS`): a reply that waits for a day
    /// next week is the one whose read has to last till then, for the snooze it's offered and for
    /// its work not to pass for done. The rest of that read (how it ended, how far it got) stays
    /// out, as it did.
    pub fn put_off(&self, s: &Session, now: i64) -> Option<i64> {
        std::iter::once(TURN_QUESTIONS).chain(PRIOR_TURN_QUESTIONS.iter().copied()).find_map(|q| {
            let (kind, signature) = moment_with(s, now, false, q)?;
            self.for_session(&s.key, &signature).filter(|_| kind == Kind::Turn).and_then(put_off_to)
        })
    }

    /// Whether to ask now: not answered for this moment, and not failed a moment ago.
    pub fn wants(&self, key: &str, signature: &str, now: i64) -> bool {
        self.for_session(key, signature).is_none() && self.failed.get(signature).is_none_or(|at| now - at > RETRY_MS)
    }

    pub fn answered(&mut self, key: String, signature: String, insight: SessionInsight, now: i64) {
        self.failed.remove(&signature);
        self.kept.insert(key, Kept { signature, insight, seen_at: now });
        self.dirty = true;
    }

    pub fn failed(&mut self, signature: String, now: i64) {
        self.failed.insert(signature, now);
    }

    /// Notes that a session with an answer is still around.
    pub fn seen(&mut self, key: &str, now: i64) {
        if let Some(k) = self.kept.get_mut(key) {
            // Written at most once a day per session: this runs on every publish.
            if now - k.seen_at > DAY_MS {
                k.seen_at = now;
                self.dirty = true;
            }
        }
    }

    /// Writes insights.json when something changed, dropping answers for sessions not seen for
    /// two weeks.
    pub fn save(&mut self, now: i64) {
        if !self.dirty {
            return;
        }
        self.kept.retain(|_, k| now - k.seen_at < KEEP_MS);
        self.dirty = false;
        if let Ok(text) = serde_json::to_string(&self.kept) {
            let _ = crate::store::write(&path(), text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Harness;

    const NOW: i64 = 30 * DAY_MS;

    fn session(status: Status) -> Session {
        Session {
            status,
            live: true,
            pid: Some(1),
            title: "Fix the login".into(),
            cwd: "/r".into(),
            reply_tail: Some("…tests pass. Should I also migrate the old table?".into()),
            reply_head: Some("The login works again with the new token check.".into()),
            first_prompt: Some("Fix the login bug".into()),
            last_activity: NOW - 60_000,
            last_prompt_at: NOW - 600_000,
            excerpt: Some("Bash · `rm -rf build`".into()),
            ..Session::new(Harness::Claude, "claude", "abc")
        }
    }

    #[test]
    fn asks_what_the_moment_can_answer() {
        assert_eq!(ask(&session(Status::Unread), NOW).map(|a| a.0), Some(Kind::Turn));
        assert_eq!(ask(&session(Status::Stopped), NOW).map(|a| a.0), Some(Kind::Turn));
        assert_eq!(ask(&session(Status::Needs), NOW).map(|a| a.0), Some(Kind::Approval));
        assert_eq!(ask(&session(Status::Working), NOW), None);
        let mut quiet = session(Status::Needs);
        quiet.stalled_since = Some(NOW - DAY_MS);
        quiet.excerpt = Some("Stuck on `gcloud auth login` for {for:1}".into());
        assert_eq!(ask(&quiet, NOW).map(|a| a.0), Some(Kind::Quiet));
        let mut bg = session(Status::Working);
        bg.background = Some("while true; do sleep 60; gh pr view 1; done".into());
        assert_eq!(ask(&bg, NOW).map(|a| a.0), Some(Kind::Background));
        bg.background = Some(String::new());
        assert_eq!(ask(&bg, NOW), None);
    }

    #[test]
    fn leaves_old_archived_visiting_and_cut_short_sessions_alone() {
        let mut old = session(Status::Idle);
        old.last_activity = NOW - 3 * DAY_MS;
        assert_eq!(ask(&old, NOW), None);
        let mut archived = session(Status::Unread);
        archived.archived = true;
        assert_eq!(ask(&archived, NOW), None);
        let mut no_reply = session(Status::Unread);
        no_reply.reply_tail = None;
        assert_eq!(ask(&no_reply, NOW), None);
        // A helper's turn is its agent's to read; what it waits on you to allow is still asked.
        let helper = |status| Session { helper: Some(crate::model::Helper { parent: Some("claude:claude:boss".into()), pr: None, report: false, yours: false }), ..session(status) };
        assert_eq!(ask(&helper(Status::Unread), NOW), None);
        assert_eq!(ask(&helper(Status::Needs), NOW).map(|a| a.0), Some(Kind::Approval));
        // So is a headless run's.
        let headless = |status| Session { headless: true, ..session(status) };
        assert_eq!(ask(&headless(Status::Unread), NOW), None);
        assert_eq!(ask(&headless(Status::Needs), NOW).map(|a| a.0), Some(Kind::Approval));
        // And an orchestrator's: its reply is its digest of what others want of you.
        let orchestrator = |status| Session { orchestrator: Some(crate::model::Orchestrator { schedule: "orch".into(), ..Default::default() }), ..session(status) };
        assert_eq!(ask(&orchestrator(Status::Unread), NOW), None);
        assert_eq!(ask(&orchestrator(Status::Needs), NOW).map(|a| a.0), Some(Kind::Approval));
        // A turn its harness ended has an error for a reply, which would read as blocked.
        let mut lost = session(Status::Unread);
        lost.connection_lost = Some(crate::model::ConnectionLost { at: NOW - 1000, continues: false });
        assert_eq!(ask(&lost, NOW), None);
        let mut cut = session(Status::Stopped);
        cut.cut_off = Some(NOW - 1000);
        assert_eq!(ask(&cut, NOW), None);
    }

    #[test]
    fn a_new_reply_is_a_new_moment_and_seeing_it_isnt() {
        let a = ask(&session(Status::Unread), NOW).unwrap().1;
        assert_eq!(ask(&session(Status::Idle), NOW).unwrap().1, a);
        // Read as asking you, the session Needs you with the question for an excerpt; asked
        // about again from the published board, it's still that turn, not an approval.
        let mut flipped = session(Status::Unread);
        flipped.reply_head = Some("Pushed: 1a2b3c4 is in origin/main.".into());
        crate::board::apply_insight(&mut flipped, &SessionInsight { asks_you: Some(0.9), ..Default::default() });
        assert_eq!((flipped.status, flipped.asks), (Status::Needs, true));
        assert_eq!(ask(&flipped, NOW).unwrap().1, a);
        assert_eq!(landing_said(&flipped), Some("pushed"));
        let mut next = session(Status::Unread);
        next.reply_tail = Some("Done.".into());
        assert_ne!(ask(&next, NOW).unwrap().1, a);
        // The same reply to another prompt is another moment: whether it's finished depends on
        // what was asked.
        let mut again = session(Status::Unread);
        again.last_prompt = Some("Now the docs too".into());
        assert_ne!(ask(&again, NOW).unwrap().1, a);
        // The same exchange on another day is another moment, since the days its reply names
        // are counted from its own; later the same day it's still the one.
        let on = |at: i64| Session { turn_ended: Some(at), last_activity: at, ..session(Status::Unread) };
        assert_eq!(ask(&on(NOW - 120_000), NOW).unwrap().1, a);
        assert_ne!(ask(&on(NOW + 2 * DAY_MS), NOW + 2 * DAY_MS).unwrap().1, a);
        // Each call a session waits on is a moment of its own, by when it began waiting: the
        // same line shown for another call (the same tool, other arguments) isn't the same
        // moment, so the risk read for one, from the whole call, isn't kept for the other.
        let mut first = session(Status::Needs);
        first.status_since = Some(NOW - 50_000);
        let mut second = first.clone();
        second.status_since = Some(NOW - 10_000);
        let (p, q) = (ask(&first, NOW).unwrap().1, ask(&second, NOW).unwrap().1);
        assert_ne!(p, q);
        assert_eq!(ask(&first.clone(), NOW).unwrap().1, p, "the same call, seen again");
        assert_eq!(kind_of(&p), Some(Kind::Approval));
        assert_eq!(kind_of(&a), Some(Kind::Turn));
    }

    #[test]
    fn builds_one_request_per_moment() {
        let turn = request(&session(Status::Unread), Kind::Turn, "jev-latest", None);
        assert_eq!(turn["model"], "jev-latest");
        assert_eq!(turn["state"]["end of the agent's last reply"], "…tests pass. Should I also migrate the old table?");
        assert_eq!(turn["state"]["first prompt"], "Fix the login bug");
        assert!(turn["state"].get("latest prompt").is_none(), "none without one, and not the first again");
        assert!(turn["state"].get("running background agents").is_none(), "omitted when no background agents run");
        assert_eq!(turn["questions"]["asks_you"]["type"], "choice");
        assert_eq!(turn["questions"]["asks_you"]["criteria"].as_object().unwrap().len(), 6);
        assert_eq!(turn["questions"]["landing"]["criteria"].as_object().unwrap().len(), 6);
        assert_eq!(turn["questions"]["finished"]["instructions"], "Is the task the user asked for complete, with nothing left for the agent to do?");
        assert_eq!(turn["questions"]["waits_until"]["criteria"].as_object().unwrap().len(), 10, "no time, today, seven days and later");
        let approval = request(&session(Status::Needs), Kind::Approval, "m", None);
        assert_eq!(approval["state"]["command waiting for approval"], "rm -rf build");
        assert_eq!(approval["questions"]["risk"]["criteria"].as_array().unwrap().len(), 4);
    }

    /// The last reply answers the latest prompt, so finished is asked about that one; the first
    /// prompt stays for what the session is about.
    #[test]
    fn asks_whether_the_latest_prompt_is_done() {
        let mut s = session(Status::Unread);
        s.last_prompt = Some("Now also migrate the old table".into());
        let turn = request(&s, Kind::Turn, "m", None);
        assert_eq!(turn["state"]["latest prompt"], "Now also migrate the old table");
        assert_eq!(turn["state"]["first prompt"], "Fix the login bug");
        assert_eq!(turn["questions"]["finished"]["instructions"], "Is the task `latest prompt` asked for complete, with nothing left for the agent to do?");
        s.last_prompt = s.first_prompt.clone();
        assert!(request(&s, Kind::Turn, "m", None)["state"].get("latest prompt").is_none());
    }

    /// A bot's turn that said nothing to you asks you nothing, whatever its last words say it asked
    /// (`bot ask` does that by itself); how far it got and what it waits for stand.
    #[test]
    fn a_silent_bot_turns_read_asks_nothing() {
        let read = SessionInsight { asks_you: Some(0.95), ending: Some("question".into()), landing: Some("pushed".into()), finished: Some(0.1), ..Default::default() };
        assert_eq!(unheard(&read), SessionInsight { asks_you: Some(0.0), ending: None, ..read.clone() });
        let handoff = SessionInsight { asks_you: Some(0.2), ending: Some("handoff".into()), ..read };
        assert_eq!(unheard(&handoff).ending.as_deref(), Some("handoff"));
        assert_eq!(unheard(&SessionInsight::default()), SessionInsight::default(), "one that read no reply still didn't");
    }

    /// Running background subagents go into the state and the turn's signature so the decision
    /// model knows a "waiting on the agent…" reply waits on its own running work.
    #[test]
    fn running_background_agents_go_into_state_and_signature() {
        let mut s = session(Status::Working);
        s.reply_tail = Some("The worktree is ready. Waiting on the agent's map before writing the server.".into());
        s.agents = vec!["Map bot session starts and MCP".into()];
        let (kind, sig) = ask(&s, NOW).unwrap();
        assert_eq!(kind, Kind::Turn);
        let req = request(&s, Kind::Turn, "m", None);
        assert_eq!(
            req["state"]["running background agents"],
            "1 subagent still running (will notify this session when done): Map bot session starts and MCP"
        );
        // Changing or clearing the running agents produces a new moment.
        let mut idle = Session { status: Status::Unread, agents: vec![], ..s.clone() };
        assert_ne!(ask(&idle, NOW).unwrap().1, sig);
        idle.agents = vec![String::new()];
        let unnamed = request(&idle, Kind::Turn, "m", None);
        assert_eq!(unnamed["state"]["running background agents"], "1 subagent still running (will notify this session when done)");
        assert_ne!(ask(&idle, NOW).unwrap().1, sig);
        idle.agents = vec!["Draft the drift corrections".into(), String::new()];
        let multi = request(&idle, Kind::Turn, "m", None);
        assert_eq!(
            multi["state"]["running background agents"],
            "2 subagents still running (will notify this session when done): Draft the drift corrections"
        );
        // If Jev still reads the reply as asking and `settle_background_insight` flips it to
        // Needs (`asks = true`), the published board still hashes to the same turn moment.
        let mut flipped = s.clone();
        flipped.status_since = Some(NOW - 5_000);
        let asks = SessionInsight { asks_you: Some(0.9), ..Default::default() };
        crate::board::apply_insight(&mut flipped, &asks);
        crate::board::settle_background_insight(&mut flipped, &asks, NOW - 10_000, NOW);
        assert_eq!((flipped.status, flipped.asks), (Status::Needs, true));
        assert_eq!(ask(&flipped, NOW), Some((Kind::Turn, sig)));
    }

    /// A reply that opens with the status line CLAUDE.md asks for says its landing itself: Jev
    /// isn't asked it, and the line's word is what shows.
    #[test]
    fn a_status_line_says_the_landing() {
        let said = |head: &str| {
            let mut s = session(Status::Unread);
            s.reply_head = Some(head.into());
            landing_said(&s)
        };
        assert_eq!(said("Landed: 1a2b3c4 is in origin/main and the app is relaunched."), Some("landed"));
        assert_eq!(said("**Pushed:** 1a2b3c4 is in origin/main; the relaunch waits."), Some("pushed"));
        assert_eq!(said("Committed: fix-x in ../codealong-fix-x, not pushed; review pending."), Some("committed"));
        assert_eq!(said("Not committed: edits in ../codealong-x; tests fail."), Some("uncommitted"));
        assert_eq!(said("Committed changes are listed below."), None, "the word, then the colon");
        assert_eq!(said("The login works again."), None);
        let mut s = session(Status::Unread);
        s.reply_head = Some("Landed: 1a2b3c4 is in origin/main.".into());
        assert!(request(&s, Kind::Turn, "m", None)["questions"].get("landing").is_none());
        assert!(request(&s, Kind::Turn, "m", None)["questions"].get("asks_you").is_some());
        s.status = Status::Working;
        assert_eq!(landing_said(&s), None, "while it works, the line is the turn before's");
    }

    /// Bots are ongoing keepers rather than single worktree changes: neither Jev nor a status line
    /// assigns them a code-landing state, while the rest of their turn read stays intact.
    #[test]
    fn bots_skip_landing_in_requests_and_status_lines() {
        let mut bot = session(Status::Unread);
        bot.bot = Some(crate::model::SessionBot { id: "b-1".into(), slug: "security".into(), name: "Security Watch".into(), n: 2, current: true, ..Default::default() });
        bot.reply_head = Some("Not committed: edits in ../other-repo; tests fail.".into());
        assert_eq!(landing_said(&bot), None);
        let req = request(&bot, Kind::Turn, "m", None);
        assert!(req["questions"].get("landing").is_none());
        assert!(req["questions"].get("asks_you").is_some());
        assert!(req["questions"].get("finished").is_some());
        assert!(req["questions"].get("waits_until").is_some());
    }

    /// The whole call goes in when the harness shows it, with its name, so the arguments count,
    /// not just the line the excerpt has.
    #[test]
    fn an_approval_is_judged_by_the_whole_call() {
        let s = session(Status::Needs);
        let pending = |label: &str, input: Option<&str>| crate::harness::Pending { id: "toolu_1".into(), label: label.into(), input: input.map(String::from), ..Default::default() };
        let waiting = waiting_words(&pending("Bash · `rm -rf build`", Some("rm -rf build\ngit push --force origin main"))).unwrap();
        assert_eq!(waiting, "Bash · `rm -rf build`\nrm -rf build\ngit push --force origin main");
        assert_eq!(waiting_words(&pending("mcp__db__drop · `users`", Some("{\"table\": \"users\"}"))).unwrap(), "mcp__db__drop · `users`\n{\"table\": \"users\"}", "the tool's name stays with its arguments");
        assert_eq!(waiting_words(&pending("Bash · `ls`", None)), None, "no more than the excerpt has");
        assert_eq!(waiting_words(&pending("Bash · `ls`", Some("  "))), None);
        let approval = request(&s, Kind::Approval, "m", Some(&waiting));
        assert_eq!(approval["state"]["command waiting for approval"], "Bash · `rm -rf build` rm -rf build git push --force origin main", "on one line, as Jev reads text");
        assert_eq!(request(&s, Kind::Approval, "m", None)["state"]["command waiting for approval"], "rm -rf build");
    }

    #[test]
    fn reads_answers_back() {
        let v = json!({ "answers": {
            "asks_you": { "type": "choice", "probabilities": { "question": 0.5, "blocked": 0.25, "offer": 0.125, "handoff": 0.125, "report": 0.0 }, "confidence": 0.9 },
            "landing": { "type": "choice", "probabilities": { "pushed": 0.7, "committed": 0.2, "none": 0.1 }, "confidence": 0.6 },
            "finished": { "type": "noul", "noul": 0.3 },
        }});
        let i = read(Kind::Turn, &v);
        assert_eq!((i.asks_you, i.landing.as_deref(), i.finished), (Some(0.75), Some("pushed"), Some(0.3)), "a question or being blocked on you is asking");
        assert_eq!(i.confidence, Some(0.6), "the least sure answer");
        assert_eq!(i.ending.as_deref(), Some("question"), "the likeliest way it ends is kept");
        let offer = read(Kind::Turn, &json!({ "answers": { "asks_you": { "probabilities": { "offer": 0.75, "question": 0.125, "report": 0.125 } } } }));
        assert_eq!((offer.asks_you, offer.ending.as_deref()), (Some(0.125), Some("offer")), "offering more isn't asking");
        let waiting = read(Kind::Turn, &json!({ "answers": { "asks_you": { "probabilities": { "waiting": 0.99, "question": 0.01 } } } }));
        assert_eq!((waiting.asks_you, waiting.ending.as_deref()), (Some(0.01), Some("waiting")), "waiting on what it started isn't asking");
        let none = read(Kind::Turn, &json!({ "answers": {} }));
        assert_eq!((none.asks_you, none.ending), (None, None), "no answer, no read");
        let unsure_landing = read(Kind::Turn, &json!({ "answers": {
            "landing": { "type": "choice", "probabilities": { "uncommitted": 0.45, "none": 0.4, "committed": 0.15 }, "confidence": 0.18 },
        }}));
        assert_eq!(unsure_landing.landing, None, "a low-probability landing guess is dropped");
        let at_floor = read(Kind::Turn, &json!({ "answers": {
            "landing": { "type": "choice", "probabilities": { "uncommitted": 0.6, "none": 0.4 }, "confidence": 0.5 },
        }}));
        assert_eq!(at_floor.landing.as_deref(), Some("uncommitted"), "kept once at the threshold");
        let bg = read(Kind::Background, &json!({ "answers": { "background": { "probabilities": { "polling": 0.8, "job": 0.15, "stalled": 0.05 } } } }));
        assert_eq!((bg.background.as_deref(), bg.background_p, bg.confidence), (Some("polling"), Some(0.8), None));
        let bg_done = read(
            Kind::Background,
            &json!({ "answers": {
                "background": { "probabilities": { "polling": 1.0 }, "confidence": 1.0 },
                "asks_you": { "probabilities": { "report": 0.95, "waiting": 0.05 }, "confidence": 0.9 },
                "finished": { "noul": 0.96, "confidence": 0.92 },
            }}),
        );
        assert_eq!((bg_done.background.as_deref(), bg_done.ending.as_deref(), bg_done.asks_you, bg_done.finished, bg_done.confidence), (Some("polling"), Some("report"), Some(0.0), Some(0.96), Some(0.9)));
        assert_eq!(read(Kind::Approval, &json!({ "answers": { "risk": { "score": 2.6 } } })).risk, Some(2.6));
    }

    /// A background-shell request also reads the ended turn's reply for user-facing sessions, so a
    /// finished reply with a leftover poll or a question for you isn't hidden behind it; helpers,
    /// headless runs and orchestrators only judge the command.
    #[test]
    fn background_request_reads_user_facing_replies_too() {
        let mut s = session(Status::Working);
        s.background = Some("until grep -q exit out; do sleep 5; done".into());
        s.reply_head = Some("Landed: 1a2b3c4 is in origin/main.".into());
        let req = request(&s, Kind::Background, "m", None);
        assert!(req["questions"].get("background").is_some());
        assert!(req["questions"].get("asks_you").is_some());
        assert!(req["questions"].get("finished").is_some());
        assert_eq!(landing_said(&s), Some("landed"));
        // A helper's reply is for its parent agent, not the user.
        let helper = Session { helper: Some(crate::model::Helper { parent: Some("claude:claude:boss".into()), pr: None, report: false, yours: false }), ..s.clone() };
        let hreq = request(&helper, Kind::Background, "m", None);
        assert!(hreq["questions"].get("background").is_some());
        assert!(hreq["questions"].get("asks_you").is_none());
        assert!(hreq["questions"].get("finished").is_none());
        // No reply text yet: only ask about the command.
        let bare = Session { reply_tail: None, ..s };
        let breq = request(&bare, Kind::Background, "m", None);
        assert!(breq["questions"].get("background").is_some());
        assert!(breq["questions"].get("asks_you").is_none());
    }

    /// The day a reply waits for is asked by every way a reply names it, counted from the day
    /// the reply was written, and read back as that day's morning.
    #[test]
    fn asks_the_day_a_reply_waits_for_and_reads_its_morning() {
        use crate::schedules::rule::tests::{ms, Fake};
        // Wednesday, 2026-11-11, 2:10 PM on a clock 8 hours behind UTC.
        let z = Fake { offset_hours: -8, summer: None };
        let mut s = session(Status::Unread);
        s.turn_ended = Some(ms(&z, 2026, 11, 11, 14, 10));
        // Asked about days later, the days are still the reply's.
        s.last_activity = ms(&z, 2026, 11, 13, 8, 0);
        let q = request_in(&s, None, Kind::Turn, "m", None, &z)["questions"]["waits_until"].clone();
        assert_eq!(q["type"], "choice");
        let says = |key: &str| q["criteria"][key].as_str().unwrap_or_default().to_string();
        assert_eq!(says("2026-11-12"), "Tomorrow, in the morning, Thursday, or November 12 (11-12, 11/12, the 12th).");
        assert_eq!(says("2026-11-13"), "Friday, in two days, or November 13 (11-13, 11/13, the 13th).");
        assert_eq!(says("2026-11-16"), "Monday, in five days, or November 16 (11-16, 11/16, the 16th), or next week with no day named.");
        assert_eq!(says("2026-11-18"), "Wednesday of next week, a week from now, or November 18 (11-18, 11/18, the 18th).");
        assert!(says("2026-11-11").is_empty() && says("2026-11-19").is_empty(), "the next seven days, not the reply's own");
        assert!(!says("none").is_empty() && !says("today").is_empty() && !says("later").is_empty());
        // Over a month's end, and the dates that end in 1, 2 and 3.
        s.turn_ended = Some(ms(&z, 2026, 10, 29, 23, 30));
        let q = request_in(&s, None, Kind::Turn, "m", None, &z)["questions"]["waits_until"].clone();
        let says = |key: &str| q["criteria"][key].as_str().unwrap_or_default().to_string();
        assert_eq!(says("2026-10-31"), "Saturday, in two days, or October 31 (10-31, 10/31, the 31st).");
        assert_eq!(says("2026-11-02"), "Monday, in four days, or November 2 (11-2, 11/2, the 2nd), or next week with no day named.");
        assert_eq!(says("2026-11-03"), "Tuesday, in five days, or November 3 (11-3, 11/3, the 3rd).");

        let answer = |probabilities: Value| json!({ "answers": { "waits_until": { "type": "choice", "probabilities": probabilities } } });
        let until = |probabilities: Value| read_in(Kind::Turn, &answer(probabilities), &z).waits_until;
        assert_eq!(until(json!({ "2026-11-12": 0.88, "none": 0.1, "today": 0.02 })), Some(ms(&z, 2026, 11, 12, 9, 0)), "the morning of the day");
        assert_eq!(until(json!({ "2026-11-16": 0.47, "none": 0.39, "2026-11-13": 0.14 })), None, "not sure enough of a day the reply only names");
        assert_eq!(until(json!({ "none": 0.97, "2026-11-12": 0.03 })), None);
        assert_eq!(until(json!({ "today": 0.97, "none": 0.03 })), None, "later the same day has no hour to snooze to");
        assert_eq!(until(json!({ "later": 1.0 })), None);
        assert_eq!(read_in(Kind::Turn, &json!({ "answers": {} }), &z).waits_until, None);
        // A reply read as asking you something waits on you now, not until the day it names.
        let asking = |ending: Value| merged(Some(&read_in(Kind::Turn, &json!({ "answers": { "asks_you": { "probabilities": ending }, "waits_until": { "probabilities": { "2026-11-12": 0.9, "none": 0.1 } } } }), &z)), None, None).unwrap().waits_until;
        assert_eq!(asking(json!({ "question": 0.8, "report": 0.2 })), None);
        assert_eq!(asking(json!({ "handoff": 0.8, "question": 0.2 })), Some(ms(&z, 2026, 11, 12, 9, 0)), "a next step of yours can wait for the day");
        // How sure it is of the day is no part of how sure the read is.
        let both = json!({ "answers": { "finished": { "noul": 0.9, "confidence": 0.8 }, "waits_until": { "probabilities": { "2026-11-12": 0.7, "none": 0.3 }, "confidence": 0.2 } } });
        assert_eq!(read_in(Kind::Turn, &both, &z).confidence, Some(0.8));
    }

    /// An agent's tag stands over Jev's read where the agent said, and the status line over
    /// Jev's landing; what nobody said stays Jev's.
    #[test]
    fn an_agents_tag_stands_over_jevs_read() {
        let jev = SessionInsight { asks_you: Some(0.2), landing: Some("committed".into()), finished: Some(0.5), confidence: Some(0.7), ..Default::default() };
        let tag = SessionInsight { finished: Some(1.0), landing: Some("pushed".into()), by: Some("claude:claude:boss".into()), by_title: Some("Orchestrator".into()), note: Some("PR #12 is up".into()), ..Default::default() };
        let m = merged(Some(&jev), Some("landed"), Some(&tag)).unwrap();
        assert_eq!((m.asks_you, m.landing.as_deref(), m.finished), (Some(0.2), Some("pushed"), Some(1.0)));
        assert_eq!((m.by.as_deref(), m.by_title.as_deref(), m.note.as_deref(), m.confidence), (Some("claude:claude:boss"), Some("Orchestrator"), Some("PR #12 is up"), None));
        assert_eq!(merged(Some(&jev), Some("landed"), None).unwrap().landing.as_deref(), Some("landed"));
        assert_eq!(merged(None, None, Some(&tag)).unwrap().finished, Some(1.0));
        let bg = SessionInsight { background: Some("server".into()), ..Default::default() };
        assert_eq!(merged(None, None, Some(&bg)).unwrap().background_p, Some(1.0), "an agent's word is sure");
        assert_eq!(merged(None, None, None), None);
        // When the reply says the work goes on is the agent's where it said, and Jev's otherwise.
        let waits = |until: i64| SessionInsight { waits_until: Some(until), ..Default::default() };
        assert_eq!(merged(Some(&waits(5)), None, Some(&tag)).unwrap().waits_until, Some(5));
        // Only with how the reply ends: a tag's time alone or under another read (one kept from
        // before that was turned down) doesn't stand, over Jev's day or once Jev's read lapses.
        let alone = SessionInsight { by: tag.by.clone(), finished: Some(0.0), ..waits(9) };
        assert_eq!(merged(Some(&waits(5)), None, Some(&alone)).unwrap().waits_until, Some(5));
        assert_eq!(merged(None, None, Some(&alone)).unwrap().waits_until, None);
        // An agent that said how the reply ends said when its work goes on with it: leaving the
        // time out says it waits for none, and Jev's day goes.
        let ending = SessionInsight { asks_you: Some(0.0), ending: Some("report".into()), by: tag.by.clone(), ..Default::default() };
        assert_eq!(merged(Some(&waits(5)), None, Some(&ending)).unwrap().waits_until, None);
        assert_eq!(merged(Some(&waits(5)), None, Some(&SessionInsight { ending: None, ..ending.clone() })).unwrap().waits_until, None, "whether it asks is a read of its end too");
        let theirs = merged(Some(&waits(5)), None, Some(&SessionInsight { waits_until: Some(9), ..ending })).unwrap();
        assert_eq!((theirs.waits_until, theirs.waits_by_jev), (Some(9), false));
        // Jev's day under a tag that read something else is said as Jev's, not the agent's.
        let mine = merged(Some(&waits(5)), None, Some(&tag)).unwrap();
        assert_eq!((mine.waits_until, mine.waits_by_jev), (Some(5), true));
        assert!(!merged(None, None, Some(&tag)).unwrap().waits_by_jev, "no day, no one read it");
        // A read that asks you something offers none, whoever read which: a tag's day over Jev's
        // question, or a question and a day kept together from an older build.
        let question = SessionInsight { asks_you: Some(0.9), ending: Some("question".into()), ..Default::default() };
        assert_eq!(merged(Some(&question), None, Some(&SessionInsight { by: tag.by.clone(), finished: Some(0.0), ..waits(9) })).unwrap().waits_until, None);
        assert_eq!(merged(Some(&SessionInsight { waits_until: Some(5), ..question }), None, None).unwrap().waits_until, None);
        // How the reply ends is Jev's to say under an agent's word on whether it asks, while the
        // two agree; the agent's own ending stands over both.
        let ends = |ending: &str| SessionInsight { asks_you: Some(0.1), ending: Some(ending.into()), ..Default::default() };
        let asks = |p: f64| SessionInsight { asks_you: Some(p), by: Some("claude:claude:boss".into()), ..Default::default() };
        assert_eq!(merged(Some(&ends("handoff")), None, Some(&asks(0.0))).unwrap().ending.as_deref(), Some("handoff"));
        assert_eq!(merged(Some(&ends("handoff")), None, Some(&asks(1.0))).unwrap().ending, None, "it asks, the agent says: Jev's handoff doesn't stand");
        assert_eq!(merged(Some(&ends("question")), None, Some(&asks(0.0))).unwrap().ending, None);
        assert_eq!(merged(Some(&ends("handoff")), None, Some(&tag)).unwrap().ending.as_deref(), Some("handoff"), "a tag that doesn't say whether it asks leaves it");
        let said = SessionInsight { ending: Some("waiting".into()), ..asks(0.0) };
        assert_eq!(merged(Some(&ends("report")), None, Some(&said)).unwrap().ending.as_deref(), Some("waiting"));
    }

    /// A reply that puts its work off for days is read once, and what it waits for stands until
    /// the session moves on, though the rest of its read lapses with the turn's two days.
    #[test]
    fn the_time_work_is_put_off_to_outlasts_the_rest_of_the_read() {
        let s = session(Status::Unread);
        let monday = NOW + 5 * DAY_MS;
        let mut store = Store::default();
        store.answered(s.key.clone(), ask(&s, NOW).unwrap().1, SessionInsight { landing: Some("pushed".into()), waits_until: Some(monday), ..Default::default() }, NOW);
        let later = NOW + 3 * DAY_MS;
        assert_eq!(ask(&s, later), None, "too long ago to ask about, or for its read to stand");
        assert_eq!(store.put_off(&s, later), Some(monday));
        assert_eq!(store.put_off(&s, monday + DAY_MS), Some(monday), "and once it's come, the work is due, not done");
        // Not once the session has said something else, nor for a read that names no time.
        let mut next = session(Status::Unread);
        next.reply_tail = Some("Done.".into());
        assert_eq!(store.put_off(&next, later), None);
        store.answered(s.key.clone(), ask(&s, NOW).unwrap().1, SessionInsight { landing: Some("pushed".into()), ..Default::default() }, NOW);
        assert_eq!(store.put_off(&s, later), None);
        // Nor for one that read the reply as asking you something, kept from an older build.
        store.answered(s.key.clone(), ask(&s, NOW).unwrap().1, SessionInsight { asks_you: Some(0.9), waits_until: Some(monday), ..Default::default() }, NOW);
        assert_eq!(store.put_off(&s, later), None);
        // An archived session, or a helper, has no turn of yours to keep a read of.
        assert_eq!(store.put_off(&Session { archived: true, ..session(Status::Unread) }, later), None);
        // A deferred date saved under any earlier `TURN_QUESTIONS` string survives an upgrade
        // once the turn is past `RECENT_MS`, while a new reply still drops it.
        for prior in PRIOR_TURN_QUESTIONS {
            let prev_sig = moment_with(&s, NOW, false, prior).unwrap().1;
            assert_ne!(prev_sig, ask(&s, NOW).unwrap().1);
            store.answered(s.key.clone(), prev_sig, SessionInsight { landing: Some("pushed".into()), waits_until: Some(monday), ..Default::default() }, NOW);
            assert_eq!(store.put_off(&s, later), Some(monday));
            assert_eq!(store.put_off(&next, later), None);
        }
    }

    #[test]
    fn keeps_one_answer_per_session_and_waits_after_a_failure() {
        let mut store = Store::default();
        assert!(store.wants("k", "turn-1", NOW));
        store.failed("turn-1".into(), NOW);
        assert!(!store.wants("k", "turn-1", NOW + 60_000));
        assert!(store.wants("k", "turn-1", NOW + RETRY_MS + 1));
        store.answered("k".into(), "turn-1".into(), SessionInsight { finished: Some(1.0), ..Default::default() }, NOW);
        assert!(!store.wants("k", "turn-1", NOW));
        assert!(store.for_session("k", "turn-2").is_none());
        assert!(store.wants("k", "turn-2", NOW));
    }

    /// A turn waits for Jev's read of the moment it was asked about, until the read is in or the
    /// wait runs out, which the engine wakes for.
    #[test]
    fn a_turn_waits_for_its_read_until_it_is_in_or_runs_out() {
        let t0 = Instant::now();
        let mut holds = ReadHolds::default();
        assert!(holds.is_empty() && holds.next_due().is_none());
        holds.on_asked("kestrel", "turn-a", 1_000, t0 + READ_WAIT);
        holds.on_asked("atlas", "turn-b", 1_000, t0 + Duration::from_secs(1));
        assert_eq!(holds.holds("kestrel", Some("turn-a"), t0), Some(1_000));
        // Another moment is another question, and a session asked about nothing doesn't wait.
        assert_eq!(holds.holds("kestrel", Some("turn-c"), t0), None);
        assert_eq!(holds.holds("kestrel", None, t0), None);
        assert_eq!(holds.holds("northwind", Some("turn-a"), t0), None);
        assert_eq!(holds.next_due(), Some(t0 + Duration::from_secs(1)));
        // Atlas's wait runs out; Kestrel's read comes in.
        assert!(!holds.on_tick(t0 + Duration::from_millis(500)));
        assert!(holds.on_tick(t0 + Duration::from_secs(1)));
        assert_eq!(holds.holds("atlas", Some("turn-b"), t0), None);
        assert!(holds.on_answered("kestrel"));
        assert!(!holds.on_answered("kestrel"));
        assert!(holds.is_empty());
        // One whose time has passed doesn't wait, even before the engine lets go of it.
        holds.on_asked("kestrel", "turn-a", 1_000, t0 + READ_WAIT);
        assert_eq!(holds.holds("kestrel", Some("turn-a"), t0 + READ_WAIT), None);
    }
}
