//! Routing for the quick panel: what you type goes to TypeSafe's Jev, which answers a few typed
//! questions about it at once (docs.typesafe.ai): is it for a session that's already going, new
//! work, a search, or a note for later; which session; which worktree; and does it want a
//! worktree of its own. Jev picks from lists and gives a probability for every option, so the
//! code here decides what to suggest and how sure to sound, and the panel only acts on ⏎.
//!
//! Jev reads questions literally and is weak at dates and numbers, so times go in as words
//! ("5 minutes ago") and each question asks one plain thing.
//!
//! The request goes to the decision model that may read what's typed in the panel's project
//! (decisions.rs `for_project`; All projects' is `[decisions] default`), Jev unless you chose
//! another, through decisions.rs, which holds the keys. A session whose text may not go to that
//! model is offered by its title and where it works, none of what it said (`session_card`).
//! Images pasted into what you type go with it, each where it was in the text (`jev::Images`).
//!
//! Jev sees each session as a card: its title, where it is, its status and its latest line. A
//! message often names what was said in a conversation rather than its title ("the backoff we
//! found"), so the sessions whose prompts and replies share the most telling of its words
//! (search.rs `related`) come with the lines that share them, and come though they stopped too
//! long ago to be offered otherwise.
//!
//! Your other machines' sessions are offered after this one's, for the panel here, where their
//! keys say which machine (`@<short>:`): only a connected machine's, `ELSEWHERE_SESSIONS` at most,
//! each by its title and where it works and none of what it said, since what may read that is
//! the settings of the machine it runs on. They come from what that machine last sent
//! (`kept_elsewhere`), read with the board, so asking costs no wait on the machine, and a request
//! grows by a few cards at most. A phone asks each machine about its own.
//!
//! A bot (bots/mod.rs) is offered as the session it keeps going now, saying it's the bot's, by
//! name and for what its standing prompt says it does, however long ago it was last prompted: a
//! message for the bot is Jev's to send there, as one for any session is. Its earlier sessions stay
//! out, since what's sent to one goes to the bot anyway (actions/prompts.rs `to_bot_gone_on`).
//!
//! When the accounts that can start a session don't all reach the same services through MCP
//! servers and connectors (mcp.rs: Gmail on one, not on another), Jev is also asked which one the
//! message needs, so "what does my email say" starts on an account that has Gmail. `codealong
//! mcp` lists the same services, each led by the account Auto would start (`reach`), for an
//! agent that needs one its own account doesn't reach.

use std::collections::{BTreeMap, HashSet};
use std::time::Instant;

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Map, Value};

use crate::board::ELSEWHERE;
use crate::model::{Board, Lane, Origin, Reuse, Session, Status};

/// "All projects" in the panel: every lane but the hidden ones.
pub const ALL_PROJECTS: &str = "All projects";

/// Sessions offered to Jev at most: live ones first, then the most recently prompted.
const MAX_SESSIONS: usize = 60;
/// Worktrees offered at most, the most recently active first.
const MAX_LANES: usize = 120;
/// Sessions that aren't running are offered only if you prompted them this recently.
const STOPPED_WITHIN_MS: i64 = 3 * 24 * 3600 * 1000;
/// How much of a session's title, prompt or doing line goes in.
const TEXT_CHARS: usize = 240;
/// How much of a bot's explicit `takes` routing description goes in.
const TAKES_CHARS: usize = 500;
/// Sessions whose conversations share words with the message that go to Jev with their lines.
const RELATED: usize = 12;
/// Sessions on your other machines offered at most, after this one's: live ones first, then the
/// most recently prompted. Twelve took a request from about 19,100 tokens to 20,150, and no
/// longer to answer (jev.md).
const ELSEWHERE_SESSIONS: usize = 12;
/// Teammates' sessions at most, asked only whether one is doing the work already.
const TEAMMATE_SESSIONS: usize = 12;

/// Active/recent bot helpers offered at most across all eligible bots in one routing request.
const MAX_BOT_HELPERS: usize = 16;
/// Max helper titles shown on one bot's card in the `bot` choice question.
const BOT_CARD_HELPERS: usize = 5;

pub use codealong_peer::api::{Action, AgentPick, NeedPick, Pick, Route, TeammatePick};

/// What of your other machines the quick panel's routing keeps beside the board: connected
/// machines' worktrees (cut by `kept_elsewhere`) and their non-archived online bots (cut by
/// `kept_elsewhere_bots`), so linked bots keep their `takes` and aren't dropped by age or cap.
#[derive(Clone, Debug, Default)]
pub struct Elsewhere {
    pub lanes: Vec<Lane>,
    pub bots: Vec<crate::bots::Item>,
}

/// What goes to Jev, and how to read its answer back: option keys (`s1`, `w1`) stand for
/// session keys and lane ids, so long paths never reach the model as labels.
#[derive(Debug)]
pub struct Request {
    pub body: Value,
    sessions: Vec<String>,
    /// Which of `sessions` are running.
    running: Vec<bool>,
    /// Which of `sessions` are a bot's current session (never penalized by `STOPPED_WEIGHT`),
    /// storing that bot's id (`b-1` or `@dev:b-1`) so helper picks fold back into it.
    bot_of_session: Vec<Option<String>>,
    /// Eligible non-archived bots offered in the `bot` choice question (`b1`, `b2`, …).
    bots: Vec<String>,
    /// Active/recent bot helpers offered as `h1`, `h2`, … in `session` and `duplicate`:
    /// `(helper_session_key, parent_bot_id)`.
    helpers: Vec<(String, String)>,
    lanes: Vec<String>,
    lane_repos: Vec<String>,
    /// Which of `lanes` are chats, Codealong's own (`Lane::starts_chats`) or another app's folder
    /// of them (`Lane::chats`), which All projects offers.
    lane_chats: Vec<bool>,
    /// The repos what's typed names (`named_repos`), by `<project>/<repo>`.
    named: Vec<String>,
    /// The images pasted into what's typed, sent with it (`route`).
    images: crate::jev::Images,
    /// The `(account, model)` options offered for the `agent` question (`a1`, `a2`, …).
    agents: Vec<(String, Option<String>)>,
    /// One `(project, question_key, options)` per offered project with its own `routing_prompt`
    /// (`agent_p1`, `agent_p2`, …), in both scoped and All projects views.
    project_agents: Vec<(String, String, Vec<(String, Option<String>)>)>,
    /// The sessions that went with lines of their conversation sharing the message's words.
    pub related: Vec<String>,
    /// The services offered for the `needs` question (`c1`, `c2`, …).
    services: Vec<Service>,
    /// The teammates' sessions offered for the `teammate` question (`t1`, `t2`, …).
    teammates: Vec<TeammatePick>,
}

/// A service the accounts' agents reach through an MCP server or connector, as the `needs`
/// question offers it and `codealong mcp` lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Service {
    pub name: String,
    pub tools: Vec<String>,
    /// The accounts that reach it, in the order they're given.
    pub accounts: Vec<String>,
    /// The model Auto would start the first of them on (`led_by_auto`).
    pub model: Option<String>,
}

/// Jev's pick of a service counts when it's at least this sure, and surer than of none. Messages
/// about mail, chat and calendars came back 0.95 and more; "fix the flaky test" once gave GitHub
/// 0.63 (2026-10-20), and code work started on the one account with a GitHub app would be a
/// worse start, not a better one.
const NEEDS_AT: f64 = 0.7;
/// Tool names that go in to say what a service does, at most.
const SERVICE_TOOLS: usize = 12;

/// Sessions that could already be doing the work: running, and not waiting on you.
fn could_be_doing(s: &Session) -> bool {
    s.live && matches!(s.status, Status::Working | Status::Unread | Status::Idle)
}

/// A duplicate is only worth a warning when Jev is at least this sure.
const DUPLICATE_AT: f64 = 0.5;
/// Sessions Jev gives less than this are left out of the ranking.
const SCORED_AT: f64 = 0.01;
/// Scored sessions kept at most.
const SCORED: usize = 20;
/// How a session that isn't running counts against running ones Jev also picked. Sending to a
/// running session reaches it where it is; one that isn't running has to be resumed, a process
/// and often a terminal of its own, so when they're close the running one leads.
const STOPPED_WEIGHT: f64 = 0.5;

/// Whether a lane is in the panel's project, as the panel decides it (quick.ts `inProject`): All
/// projects has every project's, Elsewhere's among them.
pub(crate) fn in_project(lane: &Lane, project: &str) -> bool {
    project == ALL_PROJECTS || lane.project == project
}

fn status_words(s: &Session) -> &'static str {
    match s.status {
        Status::Needs if s.asks => "finished its turn asking the user a question; what the user sends it next is the answer",
        Status::Needs => "waiting on the user to answer a question or approve something",
        Status::Error => "stopped on an error",
        Status::Working => "working on a turn right now",
        Status::Unread => "finished its turn; the user hasn't read the reply yet",
        Status::Idle => "idle, waiting for the user's next message",
        Status::Stopped => "not running; it can be resumed",
    }
}

fn clip(s: &str) -> String {
    crate::util::clip(s, TEXT_CHARS)
}

/// Teammates' shared sessions (`team`, sharing/teamlanes.rs `lanes`) that could be doing the work:
/// the panel's project's with something done lately, the latest first. Not a helper's, whose own
/// session says what the work is.
fn teammates_at_work(team: &[Lane], project: &str, now: i64) -> Vec<TeammatePick> {
    let lanes = team.iter().filter(|l| in_project(l, project));
    let sessions = lanes.filter_map(|l| l.teammate.as_ref().map(|t| (l, t))).flat_map(|(l, t)| l.sessions.iter().map(move |s| (l, t, s)));
    let mut out: Vec<TeammatePick> = sessions
        .filter(|(_, _, s)| s.helper.is_none() && now - s.last_activity < STOPPED_WITHIN_MS)
        .map(|(l, t, s)| TeammatePick { key: s.key.clone(), project: l.project.clone(), person: t.name.clone(), title: s.title.clone(), repo: l.repo_slug.clone().unwrap_or_else(|| l.repo.clone()), branch: s.branch.clone(), last_activity: s.last_activity, p: 0.0 })
        .collect();
    out.sort_by(|a, b| b.last_activity.cmp(&a.last_activity).then_with(|| a.key.cmp(&b.key)));
    out.truncate(TEAMMATE_SESSIONS);
    out
}

/// Whether a teammate is on it already: one option for each of their sessions (`t1`, `t2`, …), by
/// what they share of it, but not whose it is, which the answer doesn't turn on. Asked apart from `duplicate`, so one of yours and one of theirs on the
/// same work don't share the odds between them.
fn teammate_question(teammates: &[TeammatePick], now: i64) -> Value {
    let mut criteria = Map::new();
    for (i, t) in teammates.iter().enumerate() {
        let mut card = Map::new();
        card.insert("title".into(), json!(clip(&t.title)));
        card.insert("repo".into(), json!(t.repo));
        if let Some(b) = &t.branch {
            card.insert("branch".into(), json!(b));
        }
        card.insert("last active".into(), json!(crate::util::ago_words(t.last_activity, now)));
        criteria.insert(format!("t{}", i + 1), Value::Object(card));
    }
    criteria.insert("none".into(), json!("None of these sessions is doing it, or their titles don't say enough to tell."));
    json!({
        "type": "choice",
        "instructions": "These sessions belong to the user's teammates, who work in the same repositories. Which of them is already doing the very work `message` asks for? Work in the same area, or a review of someone's pull request, isn't the same work.",
        "criteria": Value::Object(criteria),
    })
}

/// A lane's own line: `callsign`, or with its repo when the name alone doesn't say.
fn lane_name(l: &Lane) -> String {
    if l.origin == Origin::Main {
        format!("{} (main checkout of {})", l.callsign, l.repo)
    } else if l.callsign == l.repo {
        l.callsign.clone()
    } else {
        format!("{} (worktree of {})", l.callsign, l.repo)
    }
}

/// `said`: whether the model asked may have what it said, its latest words and lines of its
/// conversation, which its project or boundary group can keep from it (decisions.rs
/// `Decider::carries`); its title and where it works go either way. `what_for`: pre-authorized
/// description of what the bot is for (`Bot::takes` or, locally when allowed, its standing
/// prompt), already clipped and boundary-checked by the caller.
fn session_card(lane: &Lane, s: &Session, related: Option<&crate::search::Related>, what_for: Option<&str>, said: bool, now: i64) -> Value {
    let mut card = Map::new();
    card.insert("title".into(), json!(clip(&s.title)));
    if let Some(b) = s.bot.as_ref().filter(|b| b.current) {
        card.insert("bot".into(), json!(format!("This is the session of the bot {} (bot:{}), an agent kept going under that name. A message for {} goes here.", b.name, b.slug, b.name)));
        if let Some(p) = what_for.map(str::trim).filter(|p| !p.is_empty()) {
            card.insert("what the bot is for".into(), json!(p));
        }
    }
    card.insert("agent".into(), json!(s.account));
    if let Some(d) = &lane.device {
        card.insert("machine".into(), json!(format!("{}, another of the user's machines", d.name)));
    }
    // An orchestrator's session is in Codealong's chats; it's for the project it keeps watch over.
    match &s.orchestrator {
        Some(o) => card.insert("project".into(), json!(o.project.as_deref().unwrap_or("All projects"))),
        None => card.insert("project".into(), json!(lane.project)),
    };
    card.insert("repo".into(), json!(lane.repo));
    card.insert("worktree".into(), json!(lane_name(lane)));
    if let Some(b) = s.branch.as_deref().or(lane.branch.as_deref()) {
        card.insert("branch".into(), json!(b));
    }
    if let Some(pr) = &lane.pr {
        card.insert("pull request".into(), json!(clip(&format!("#{} {}", pr.number, pr.title))));
    }
    card.insert("status".into(), json!(status_words(s)));
    let doing = s.excerpt.as_deref().filter(|e| !e.trim().is_empty()).unwrap_or(&s.headline);
    if said && !doing.trim().is_empty() {
        card.insert("latest".into(), json!(clip(&doing.replace('`', ""))));
    }
    if let Some(at) = s.started_at {
        card.insert("started".into(), json!(crate::util::ago_words(at, now)));
    }
    card.insert("last prompted".into(), json!(crate::util::ago_words(s.last_prompt_at, now)));
    if let Some(r) = related.filter(|r| said && !r.lines.is_empty()) {
        let lines: Vec<String> = r.lines.iter().map(|(you, line)| format!("{}: {}", if *you { "the user" } else { "the agent" }, clip(&line.replace('`', "")))).collect();
        card.insert("lines of its conversation that share words with the message".into(), json!(lines));
    }
    Value::Object(card)
}

fn lane_card(l: &Lane, now: i64) -> Value {
    let mut card = Map::new();
    card.insert("worktree".into(), json!(lane_name(l)));
    card.insert("repo".into(), json!(l.repo));
    card.insert("project".into(), json!(l.project));
    if let Some(b) = &l.branch {
        card.insert("branch".into(), json!(b));
    }
    if let Some(pr) = &l.pr {
        card.insert("pull request".into(), json!(clip(&format!("#{} {}", pr.number, pr.title))));
    }
    let mut titles: Vec<&Session> = l.sessions.iter().filter(|s| s.visitor.is_none() && !s.archived && !s.helps_an_agent() && !s.headless && !s.title.trim().is_empty()).collect();
    titles.sort_by_key(|s| -s.last_prompt_at);
    let recent: Vec<String> = titles.iter().take(5).map(|s| clip(&s.title)).collect();
    if !recent.is_empty() {
        card.insert("recent sessions".into(), json!(recent));
    }
    card.insert("last active".into(), json!(crate::util::ago_words(l.last_activity, now)));
    // New work starts where new work goes in a repo, and in a worktree only to join the work
    // under way there (src/route.ts `suggestions`), so Jev knows which are reusable, and which
    // of those hold no work.
    card.insert(
        "reusable".into(),
        json!(match l.reuse {
            Some(Reuse::Free) | Some(Reuse::Landed) => "yes, and free: it holds no work now",
            Some(Reuse::Open) | Some(Reuse::Review) => "yes, with work under way",
            None => "no: it's kept for its own piece of work",
        }),
    );
    Value::Object(card)
}

/// The repos what's typed names, by `<project>/<repo>`: a word that is a repo's name, or a
/// project's (all its repos). Words split at anything but letters, digits, `-`, `_` and `.`, so
/// `spark-infra` doesn't name `spark`.
fn named_repos(text: &str, lanes: &[&Lane]) -> Vec<String> {
    let words: HashSet<String> = text
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .map(|w| w.trim_matches('.').to_lowercase())
        .filter(|w| !w.is_empty())
        .collect();
    let names = |l: &Lane| words.contains(&l.repo.to_lowercase()) || (l.project != ELSEWHERE && words.contains(&l.project.to_lowercase()));
    let mut out: Vec<String> = lanes.iter().filter(|l| names(l)).map(|l| format!("{}/{}", l.project, l.repo)).collect();
    out.sort();
    out.dedup();
    out
}

/// Whether `s` is a bot's current session (exempt from age expiry, remote cap and stopped penalty).
fn is_current_bot(s: &Session) -> bool {
    s.bot.as_ref().is_some_and(|b| b.current)
}

/// Whether a current bot session `(lane, s)` belongs in `project`: by its lane's project, its
/// orchestrator watch scope, or its bot item's project (so an orchestrator or bot running in
/// Chats still shows up in the project it belongs to).
fn bot_in_project(lane: &Lane, s: &Session, bots: &[crate::bots::Item], project: &str) -> bool {
    if in_project(lane, project) {
        return true;
    }
    if s.orchestrator.as_ref().and_then(|o| o.project.as_deref()).is_some_and(|p| p.eq_ignore_ascii_case(project)) {
        return true;
    }
    s.bot
        .as_ref()
        .and_then(|b| bots.iter().find(|i| i.bot.id == b.id))
        .and_then(|i| i.project.as_deref())
        .is_some_and(|p| p.eq_ignore_ascii_case(project))
}

/// The sessions and worktrees to offer, in the panel's project. Each session once, from the
/// lane it runs in; archived ones, long-stopped ones, helpers (whose agent talks to them, not
/// you, unless you've taken one up: `Helper::yours`), headless runs (whose script does) and a
/// bot's earlier sessions stay out. After them come the sessions bots keep going now, and up to
/// `RELATED` sessions whose conversations share the message's words (`related`, the likeliest
/// first), however long ago they stopped: Jev can't pick a session it isn't shown. Returned with
/// those sessions' lines. Your other machines' sessions (`elsewhere`) come last
/// (`on_other_machines`); their worktrees aren't offered, as new work starts on this one.
fn candidates<'a, 'r>(board: &'a Board, elsewhere: &'a [Lane], elsewhere_bots: &'a [crate::bots::Item], project: &str, related: &'r [crate::search::Related], now: i64) -> (Vec<(&'a Lane, &'a Session)>, Vec<&'a Lane>, Vec<&'r crate::search::Related>) {
    let lanes: Vec<&Lane> = board.lanes.iter().filter(|l| in_project(l, project)).collect();
    let offered = offered(&lanes);
    let mut sessions = latest(offered.iter().copied(), MAX_SESSIONS, now);
    let related: Vec<&crate::search::Related> = related.iter().filter(|r| offered.iter().any(|(_, s)| s.key == r.key)).take(RELATED).collect();
    let local_bots: Vec<(&Lane, &Session)> = board
        .lanes
        .iter()
        .flat_map(|l| l.sessions.iter().map(move |s| (l, s)))
        .filter(|(l, s)| offerable(s) && is_current_bot(s) && bot_in_project(l, s, &board.bots, project))
        .collect();
    for pair in local_bots {
        if !sessions.iter().any(|(_, s)| s.key == pair.1.key) {
            sessions.push(pair);
        }
    }
    for r in &related {
        if !sessions.iter().any(|(_, s)| s.key == r.key) {
            sessions.extend(offered.iter().find(|(_, s)| s.key == r.key));
        }
    }
    sessions.extend(on_other_machines(elsewhere, elsewhere_bots, project, now));
    let mut lanes = lanes;
    lanes.sort_by(|a, b| b.last_activity.cmp(&a.last_activity).then(a.id.cmp(&b.id)));
    lanes.truncate(MAX_LANES);
    (sessions, lanes, related)
}

/// The sessions of `lanes` that could be offered, however long ago they stopped.
fn offered<'a>(lanes: &[&'a Lane]) -> Vec<(&'a Lane, &'a Session)> {
    lanes.iter().flat_map(|l| l.sessions.iter().map(move |s| (*l, s))).filter(|(_, s)| offerable(s)).collect()
}

/// Whether a session could be offered, however long ago it stopped: its own row, not archived,
/// not a helper an agent talks to, a headless run or a bot's earlier session (`candidates`).
fn offerable(s: &Session) -> bool {
    let earlier = s.bot.as_ref().is_some_and(|b| !b.current);
    s.visitor.is_none() && !s.archived && !s.helps_an_agent() && !s.headless && !earlier
}

/// Whether a session that could be offered is recent enough to be: running, or prompted lately.
fn lately(s: &Session, now: i64) -> bool {
    s.live || now - s.last_prompt_at < STOPPED_WITHIN_MS
}

/// The `most` sessions of `sessions` that ran lately, running ones first, then the most recently
/// prompted.
fn latest<'a>(sessions: impl Iterator<Item = (&'a Lane, &'a Session)>, most: usize, now: i64) -> Vec<(&'a Lane, &'a Session)> {
    let mut sessions: Vec<(&Lane, &Session)> = sessions.filter(|(_, s)| lately(s, now)).collect();
    sessions.sort_by(|a, b| b.1.live.cmp(&a.1.live).then(b.1.last_prompt_at.cmp(&a.1.last_prompt_at)).then(a.1.key.cmp(&b.1.key)));
    sessions.truncate(most);
    sessions
}

/// The sessions on your other machines to offer, in the panel's project: a connected machine's,
/// as `latest` picks them (`ELSEWHERE_SESSIONS` at most), plus any current bot sessions in the
/// project (exempt from `lately` and the cap, matching local bots). One that isn't connected
/// would only take a send that can't go.
fn on_other_machines<'a>(elsewhere: &'a [Lane], elsewhere_bots: &'a [crate::bots::Item], project: &str, now: i64) -> Vec<(&'a Lane, &'a Session)> {
    let lanes: Vec<&Lane> = elsewhere.iter().filter(|l| in_project(l, project) && connected(l)).collect();
    let mut out = latest(offered(&lanes).into_iter(), ELSEWHERE_SESSIONS, now);
    for l in elsewhere.iter().filter(|l| connected(l)) {
        for s in &l.sessions {
            if offerable(s) && is_current_bot(s) && bot_in_project(l, s, elsewhere_bots, project) && !out.iter().any(|(_, x)| x.key == s.key) {
                out.push((l, s));
            }
        }
    }
    out
}

/// Whether a worktree is another machine's that's connected and has said since (`DeviceTag::online`).
fn connected(l: &Lane) -> bool {
    l.device.as_ref().is_some_and(|d| d.online)
}

/// What of your other machines' worktrees (`lanes`, as peers.rs hands them to the windows) the
/// routing could offer sessions of, kept as they come (engine/handle.rs `peer_lanes`): a
/// connected machine's, with the sessions that could be offered and either ran lately or are a
/// bot's current session (stopped bots never expire from routing, matching local bots). Each
/// route goes by them again (`on_other_machines`), as a non-bot session kept here may have
/// stopped too long ago by then; one that wasn't kept can't come back before its machine says so,
/// which hands them over again.
pub fn kept_elsewhere(lanes: &[Lane], now: i64) -> Vec<Lane> {
    let kept = |s: &Session| offerable(s) && (is_current_bot(s) || lately(s, now));
    lanes
        .iter()
        .filter(|l| connected(l) && l.sessions.iter().any(kept))
        .map(|l| {
            let mut l = l.clone();
            l.sessions.retain(kept);
            l
        })
        .collect()
}

/// The linked bots kept beside `kept_elsewhere`: non-archived bots hosted on currently online
/// linked devices (`online_shorts`).
pub fn kept_elsewhere_bots(bots: &[crate::bots::Item], online_shorts: &HashSet<&str>) -> Vec<crate::bots::Item> {
    bots.iter()
        .filter(|b| b.bot.archived_at.is_none() && crate::peerfeed::split_remote(&b.bot.id).is_some_and(|(short, _)| online_shorts.contains(short)))
        .cloned()
        .collect()
}

/// The accounts a new session can start on: on, and with somewhere to start.
fn startable(cfg: &crate::config::Config) -> impl Iterator<Item = &crate::config::AccountCfg> {
    let home = crate::util::home();
    cfg.accounts.iter().filter(move |a| !a.disabled && crate::start::ordered_places(a, &home).is_ok_and(|p| !p.is_empty()))
}

/// Combines global `[routing] prompt` with an optional project `routing_prompt`.
fn combine_routing_prompts(global: &str, project: Option<&str>) -> Option<String> {
    match (global.trim(), project.map(str::trim).filter(|p| !p.is_empty())) {
        ("", None) => None,
        ("", Some(p)) => Some(p.to_string()),
        (g, None) => Some(g.to_string()),
        (g, Some(p)) => Some(format!("{g}\nFor this project specifically (takes precedence when applicable):\n{p}")),
    }
}

/// The agent, model and routing-group options offered to Jev for an `agent` question, with an
/// account that has room for each (from the group Auto starts from in `project`), plus a
/// `default` option for when no routing rule applies.
fn agent_candidates(board: &Board, cfg: &crate::config::Config, project: Option<&str>, now: i64) -> (Map<String, Value>, Vec<(String, Option<String>)>) {
    let mut cards = Map::new();
    let mut picks = Vec::new();
    let mut seen_harnesses = Vec::new();
    for a in startable(cfg) {
        let h = crate::model::Harness::from_config(&a.harness);
        if !seen_harnesses.contains(&h) {
            seen_harnesses.push(h);
        }
    }
    for h in seen_harnesses {
        let adapter = crate::harness::adapter(h);
        let word = h.word();
        if adapter.takes_model() {
            let Some(sample) = cfg.accounts.iter().find(|a| !a.disabled && crate::model::Harness::from_config(&a.harness) == h) else { continue };
            for m in adapter.models(sample) {
                let Some(acct) = crate::start::pick_account_where(cfg, project, &board.usage, &[], Some(&m.id), now, |a| crate::model::Harness::from_config(&a.harness) == h) else { continue };
                let key = format!("a{}", picks.len() + 1);
                cards.insert(key, json!({ "agent": word, "model": m.id, "description": m.label }));
                picks.push((acct, Some(m.id)));
            }
        } else {
            let Some(acct) = crate::start::pick_account_where(cfg, project, &board.usage, &[], None, now, |a| crate::model::Harness::from_config(&a.harness) == h) else { continue };
            let key = format!("a{}", picks.len() + 1);
            cards.insert(key, json!({ "agent": word }));
            picks.push((acct, None));
        }
    }
    for g in &cfg.routing.groups {
        let key = format!("a{}", picks.len() + 1);
        cards.insert(key, json!({ "group": g.name, "strategy": g.strategy.word() }));
        picks.push((g.name.clone(), None));
    }
    if !picks.is_empty() {
        cards.insert(
            "default".into(),
            json!("None of the routing rules apply to this message: use the default account or routing group."),
        );
    }
    (cards, picks)
}

fn agent_question(prompt: &str, cards: Map<String, Value>) -> Value {
    json!({
        "type": "choice",
        "instructions": format!("When starting a new session for `message`, does any of the user's routing rules pick a specific coding agent, model or routing group? If a rule matches, pick that option; if no rule applies, pick `default`.\n{prompt}"),
        "criteria": Value::Object(cards),
    })
}

/// The services the accounts that can start a session (`startable`, in the order their lists
/// keep) reach, given each account's reading (`readings`): each once whoever names it
/// (`mcp::key`), the first name read standing for it.
fn services(readings: &[crate::mcp::Mcp], startable: &[&str]) -> Vec<Service> {
    let mut by_key: BTreeMap<String, Service> = BTreeMap::new();
    let mut order = Vec::new();
    for account in startable {
        let Some(reading) = readings.iter().find(|m| m.account == *account) else { continue };
        for server in &reading.servers {
            let key = crate::mcp::key(&server.name);
            let service = by_key.entry(key.clone()).or_insert_with(|| {
                order.push(key);
                Service { name: server.name.clone(), tools: server.tools.clone(), accounts: Vec::new(), model: None }
            });
            if service.tools.is_empty() {
                service.tools = server.tools.clone();
            }
            if !service.accounts.iter().any(|a| a == account) {
                service.accounts.push(account.to_string());
            }
        }
    }
    order.into_iter().filter_map(|k| by_key.remove(&k)).collect()
}

/// The services to ask about: `services`, or none when every one of the `startable` accounts
/// reaches the same ones, since the answer would change nothing then.
fn differing(services: Vec<Service>, startable: usize) -> Vec<Service> {
    match services.iter().any(|s| s.accounts.len() < startable) {
        true => services,
        false => Vec::new(),
    }
}

/// The services to ask about, for the accounts that can start a session, each led by the account
/// Auto would start in the panel's `project` (`led_by_auto`).
fn service_candidates(board: &Board, cfg: &crate::config::Config, project: Option<&str>, now: i64) -> Vec<Service> {
    let names: Vec<&str> = startable(cfg).map(|a| a.name.as_str()).collect();
    led_by_auto(board, cfg, project, now, differing(services(&board.mcp, &names), names.len()))
}

/// Every service the accounts that can start a session reach, given each account's reading
/// (`readings`), each led by the account Auto would start: `codealong mcp`'s, for a session that
/// needs a service its own account doesn't reach and starts a helper on one that does. In no
/// project: what an agent asks for may be for any of them.
pub fn reach(board: &Board, readings: &[crate::mcp::Mcp], cfg: &crate::config::Config, now: i64) -> Vec<Service> {
    let names: Vec<&str> = startable(cfg).map(|a| a.name.as_str()).collect();
    led_by_auto(board, cfg, None, now, services(readings, &names))
}

/// Each service's accounts led by the one Auto would pick of them in `project`, on the model it
/// would pick: its routing group, the board's sessions and history, and its model fallback, as a
/// start on Auto has them (`start::resolve_group`).
fn led_by_auto(board: &Board, cfg: &crate::config::Config, project: Option<&str>, now: i64, services: Vec<Service>) -> Vec<Service> {
    services
        .into_iter()
        .map(|mut s| {
            if let Some(Ok(first)) = crate::start::resolve_group(cfg, Some(board), "auto", project, &[], None, None, false, now, |a| s.accounts.contains(&a.name)) {
                s.accounts.retain(|a| *a != first.account);
                s.accounts.insert(0, first.account);
                s.model = first.model;
            }
            s
        })
        .collect()
}

/// The request for what you typed, in the panel's project.
#[cfg(test)]
pub fn request(board: &Board, project: &str, text: &str, model: &str, now: i64) -> Result<Request> {
    request_with_routing(board, &[], &[], None, None, project, text, &[], model, now)
}

/// Normalizes any bot id (`b-1`, `bot:b-1`, `@mini:b-1`, `@mini:bot:b-1`) to its bare id (`b-1`).
fn bare_bot_id(id: &str) -> &str {
    let trimmed = id.trim();
    let own = crate::peerfeed::split_remote(trimmed).map(|(_, o)| o).unwrap_or(trimmed);
    own.strip_prefix(crate::bots::PREFIX).unwrap_or(own)
}

/// Formats a bot id as a `bot:` target key preserving any `@<device>:` prefix (`b-1` -> `bot:b-1`,
/// `@mini:b-1` -> `@mini:bot:b-1`) for folding helper hits when a bot has no current session.
fn bot_target_key(id: &str) -> String {
    let bare = bare_bot_id(id);
    match crate::peerfeed::split_remote(id.trim()) {
        Some((dev, _)) => crate::peerfeed::remote_key(dev, &format!("{}{bare}", crate::bots::PREFIX)),
        None => format!("{}{bare}", crate::bots::PREFIX),
    }
}

/// Finds a session across local lanes and connected linked lanes.
fn find_any_session<'a>(board: &'a Board, elsewhere: &'a [Lane], key: &str) -> Option<(&'a Lane, &'a Session)> {
    board.session(key).or_else(|| {
        elsewhere
            .iter()
            .filter(|l| connected(l))
            .find_map(|l| l.sessions.iter().find(|s| s.visitor.is_none() && s.key == key).map(|s| (l, s)))
    })
}

/// Whether `item` belongs in `project` (matching `All projects`, its own `project`, a project's
/// `default_bot`, its current session's lane, or its orchestrator watch scope).
fn item_in_project(item: &crate::bots::Item, board: &Board, elsewhere: &[Lane], project: &str) -> bool {
    if project == ALL_PROJECTS {
        return true;
    }
    if item.project.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(project)) {
        return true;
    }
    let bare = bare_bot_id(&item.bot.id);
    if board.projects.iter().any(|p| p.name.eq_ignore_ascii_case(project) && p.default_bot.as_deref().is_some_and(|d| bare_bot_id(d) == bare)) {
        return true;
    }
    if let Some((lane, s)) = item.session.as_deref().and_then(|k| find_any_session(board, elsewhere, k)) {
        if in_project(lane, project) {
            return true;
        }
        if let Some(o) = &s.orchestrator {
            return o.project.as_deref().is_none_or(|p| p.eq_ignore_ascii_case(project));
        }
    }
    false
}

/// Non-archived bots eligible for the `bot` choice question in `project`: local bots first, then
/// online linked bots, deduplicated by bare id.
fn eligible_bots<'a>(board: &'a Board, elsewhere: &'a [Lane], elsewhere_bots: &'a [crate::bots::Item], project: &str) -> Vec<(&'a crate::bots::Item, bool)> {
    let mut out = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for (item, here) in board.bots.iter().map(|b| (b, true)).chain(elsewhere_bots.iter().map(|b| (b, false))) {
        if item.bot.archived_at.is_some() {
            continue;
        }
        let bare = bare_bot_id(&item.bot.id);
        if bare.is_empty() || !seen.insert(bare) {
            continue;
        }
        if item_in_project(item, board, elsewhere, project) {
            out.push((item, here));
        }
    }
    out
}

/// Whether helper session `s` (or an ancestor in its helper chain) belongs to `item`.
fn session_helps_item(board: &Board, elsewhere: &[Lane], item: &crate::bots::Item, s: &Session) -> bool {
    let bare = bare_bot_id(&item.bot.id);
    let mut at = match s.helper.as_ref().and_then(|h| h.parent.as_deref()) {
        Some(p) => p,
        None => return false,
    };
    let mut visited: HashSet<&str> = HashSet::new();
    for _ in 0..8 {
        if !visited.insert(at) {
            return false;
        }
        let own = crate::peerfeed::split_remote(at).map(|(_, o)| o).unwrap_or(at);
        if own.strip_prefix(crate::bots::PREFIX).is_some_and(|b| b == bare) {
            return true;
        }
        if item.session.as_deref() == Some(at) || item.kept.as_deref() == Some(at) || item.past.iter().any(|p| p.key == at) {
            return true;
        }
        let Some((_, parent)) = find_any_session(board, elsewhere, at) else {
            return false;
        };
        if parent.bot.as_ref().is_some_and(|b| bare_bot_id(&b.id) == bare) {
            return true;
        }
        match parent.helper.as_ref().and_then(|h| h.parent.as_deref()) {
            Some(next) => at = next,
            None => return false,
        }
    }
    false
}

/// Collects live/recent non-archived local helper sessions belonging to any of `bots`, returning
/// `(lane, session, parent_bot_id)` sorted live first, then most recently active. Helper matching
/// is local only because `kept_elsewhere` keeps remote lanes free of helpers (though a local
/// helper working for a linked bot is still matched via its `@<device>:bot:<id>` parent).
fn collect_bot_helpers<'a>(board: &'a Board, elsewhere: &'a [Lane], bots: &[(&'a crate::bots::Item, bool)], now: i64) -> Vec<(&'a Lane, &'a Session, String)> {
    if bots.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<(&Lane, &Session, String)> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for lane in &board.lanes {
        for s in &lane.sessions {
            if s.visitor.is_some() || s.archived || s.headless || !s.helps_an_agent() || !lately(s, now) {
                continue;
            }
            if !seen.insert(s.key.as_str()) {
                continue;
            }
            if let Some((item, _)) = bots.iter().find(|(item, _)| session_helps_item(board, elsewhere, item, s)) {
                out.push((lane, s, item.bot.id.clone()));
            }
        }
    }
    out.sort_by(|a, b| b.1.live.cmp(&a.1.live).then(b.1.last_activity.cmp(&a.1.last_activity)).then(a.1.key.cmp(&b.1.key)));
    out.truncate(MAX_BOT_HELPERS);
    out
}

/// Whether a local bot's persisted `status.json` line may be sent to `decider`: authorized by the
/// session that wrote it (`st.session`), never for a status written on another machine
/// (`@<device>:`), using `of_session` when that writer is on the board and `for_session_anywhere`
/// when it has already left the board so a watched All-projects or boundary-restricted session's
/// status cannot leak after archival or a bot move.
fn bot_status_allowed(board: &Board, item: &crate::bots::Item, cfg: Option<&crate::config::Config>, decider: Option<&crate::decisions::Decider>) -> bool {
    let Some(st) = item.status.as_ref() else { return false };
    let writer = st.session.trim();
    if writer.is_empty() || crate::peerfeed::split_remote(writer).is_some() {
        return false;
    }
    let Some(cfg) = cfg else { return true };
    let Some(decider) = decider else { return false };
    if let Some((lane, s)) = crate::decisions::own_row(&board.lanes, writer) {
        return decider.carries(crate::decisions::of_session(cfg, &board.lanes, lane, s).as_ref());
    }
    let account = crate::boundary::account_of_key(writer).unwrap_or(item.bot.account.as_str());
    decider.carries(crate::decisions::for_session_anywhere(cfg, account).as_ref())
}

/// Pre-authorized description and local-text permission for a bot item (`takes`, or boundary-
/// checked local `prompt`).
fn bot_item_what_for(board: &Board, item: &crate::bots::Item, here: bool, session_said: bool, cfg: Option<&crate::config::Config>, decider: Option<&crate::decisions::Decider>) -> (Option<String>, bool) {
    let clean = |text: &str, max: usize| {
        let t = text.trim();
        (!t.is_empty()).then(|| crate::util::clip(&t.replace('`', ""), max))
    };
    if !here {
        return (clean(&item.bot.takes, TAKES_CHARS), false);
    }
    let bot_allowed = cfg.is_none_or(|c| decider.is_some_and(|d| d.carries(crate::decisions::for_bot(c, &board.lanes, &item.bot).as_ref())));
    if let Some(takes) = clean(&item.bot.takes, TAKES_CHARS) {
        let restricted = cfg.is_some_and(|c| {
            !c.boundaries.is_empty() && crate::bots::kept_out(c, &crate::boundary::Reader { account: String::new(), qualifies: false }, item)
        });
        if !restricted || bot_allowed {
            return (Some(takes), bot_allowed && session_said);
        }
    }
    if session_said && bot_allowed {
        return (clean(&item.bot.prompt, TEXT_CHARS), true);
    }
    (None, false)
}

/// Builds the dedicated `bot` choice question (`b1`, `b2`, … + `standalone`) for all eligible
/// non-archived bots in `project`, including stand-in bots without a live session.
#[allow(clippy::too_many_arguments)]
fn bot_question(
    board: &Board,
    elsewhere: &[Lane],
    bots: &[(&crate::bots::Item, bool)],
    helpers: &[(&Lane, &Session, String)],
    cfg: Option<&crate::config::Config>,
    decider: Option<&crate::decisions::Decider>,
    project: &str,
) -> (Value, Vec<String>) {
    let mut criteria = Map::new();
    let mut ids = Vec::with_capacity(bots.len());
    for (i, (item, here)) in bots.iter().enumerate() {
        let bare = bare_bot_id(&item.bot.id);
        let session_said = match item.session.as_deref().and_then(|k| find_any_session(board, elsewhere, k)) {
            Some((lane, s)) => *here && cfg.is_none_or(|c| decider.is_some_and(|d| d.carries(crate::decisions::of_session(c, &board.lanes, lane, s).as_ref()))),
            None => *here,
        };
        let (what_for, text_allowed) = bot_item_what_for(board, item, *here, session_said, cfg, decider);
        let mut card = Map::new();
        card.insert("name".into(), json!(clip(&item.bot.name)));
        card.insert("handle".into(), json!(format!("{}{}", crate::bots::PREFIX, item.bot.slug)));
        if let Some(p) = item.project.as_deref().filter(|p| !p.trim().is_empty()) {
            card.insert("project".into(), json!(p));
        }
        if !here {
            if let Some((dev, _)) = crate::peerfeed::split_remote(&item.bot.id) {
                let name = elsewhere
                    .iter()
                    .find_map(|l| l.device.as_ref().filter(|d| d.short == dev).map(|d| d.name.as_str()))
                    .unwrap_or(dev);
                card.insert("machine".into(), json!(format!("{name}, another of the user's machines")));
            }
        }
        let default_for: Vec<&str> = board
            .projects
            .iter()
            .filter(|p| (project == ALL_PROJECTS || p.name.eq_ignore_ascii_case(project)) && p.default_bot.as_deref().is_some_and(|d| bare_bot_id(d) == bare))
            .map(|p| p.name.as_str())
            .collect();
        if !default_for.is_empty() {
            card.insert("default for project".into(), json!(format!("yes: default coordinator bot for {}", default_for.join(", "))));
        }
        if let Some(wf) = what_for {
            card.insert("what the bot is for".into(), json!(wf));
        }
        if text_allowed && bot_status_allowed(board, item, cfg, decider) {
            if let Some(line) = item.status.as_ref().map(|s| s.line.trim()).filter(|l| !l.is_empty()) {
                card.insert("current status".into(), json!(clip(&line.replace('`', ""))));
            }
        }
        let active_helpers: Vec<String> = helpers
            .iter()
            .filter(|(_, _, bid)| bare_bot_id(bid) == bare)
            .take(BOT_CARD_HELPERS)
            .map(|(_, s, _)| clip(&s.title))
            .collect();
        if !active_helpers.is_empty() {
            card.insert("helpers currently working".into(), json!(active_helpers));
        }
        criteria.insert(format!("b{}", i + 1), Value::Object(card));
        ids.push(item.bot.id.clone());
    }
    criteria.insert(
        "standalone".into(),
        json!("Start an independent standalone session of its own rather than handing this to a bot: major new feature, deep interactive pairing, architecture design, or work outside every listed bot's scope."),
    );
    let q = json!({
        "type": "choice",
        "instructions": "If `message` asks for new work (not continuing a specific existing session), should one of these coordinator bots handle or delegate it (small features, tweaks, bug fixes, questions, follow-ups, or anything in a bot's scope), or should it start as an independent standalone session?",
        "criteria": Value::Object(criteria),
    });
    (q, ids)
}

/// Card for an active/recent helper of a bot, offered in `session` (where its odds fold back to
/// its parent bot) and `duplicate` (where it replaces the bot's own session).
fn helper_card(lane: &Lane, s: &Session, bot: &crate::bots::Bot, said: bool, now: i64) -> Value {
    let mut card = session_card(lane, s, None, None, said, now);
    if let Some(obj) = card.as_object_mut() {
        obj.insert("working for bot".into(), json!(format!("{} ({}{})", bot.name, crate::bots::PREFIX, bot.slug)));
    }
    card
}

/// What description of a bot goes on its routing card as `"what the bot is for"`:
/// - On a linked machine: only its explicit `takes` (already boundary-veiled by its home machine's
///   `bots::veil`), never falling back to its standing prompt.
/// - Locally: its explicit `takes` (shareable like a title, except when a boundary keeps the
///   bot out, in which case `decider` must carry `decisions::for_bot`); if `takes` is empty, falls
///   back to its standing prompt only when both `said` and `decisions::for_bot` allow it.
fn bot_what_for(board: &Board, elsewhere_bots: &[crate::bots::Item], s: &Session, here: bool, said: bool, cfg: Option<&crate::config::Config>, decider: Option<&crate::decisions::Decider>) -> Option<String> {
    let b = s.bot.as_ref().filter(|b| b.current)?;
    let item = if here { board.bots.iter().find(|i| i.bot.id == b.id) } else { elsewhere_bots.iter().find(|i| i.bot.id == b.id) }?;
    bot_item_what_for(board, item, here, said, cfg, decider).0
}

/// `request`, with your other machines' worktrees (`elsewhere`, `kept_elsewhere`), the sessions
/// whose conversations share its words (`related`), teammates' shared worktrees (`team`), and an
/// `agent` question when `[routing]
/// prompt` is set in `cfg`. With `cfg`, a session says what it said only when `decider`, the
/// model asked, may read it; one on another machine never does.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn request_with_routing(board: &Board, elsewhere: &[Lane], team: &[Lane], cfg: Option<&crate::config::Config>, decider: Option<&crate::decisions::Decider>, project: &str, text: &str, related: &[crate::search::Related], model: &str, now: i64) -> Result<Request> {
    request_with_elsewhere(board, elsewhere, &[], team, cfg, decider, project, text, related, model, now)
}

/// `request_with_routing`, with your other machines' online bots (`elsewhere_bots`) so linked
/// bots carry their `takes` and match their projects even when running in Chats.
#[allow(clippy::too_many_arguments)]
pub fn request_with_elsewhere(board: &Board, elsewhere: &[Lane], elsewhere_bots: &[crate::bots::Item], team: &[Lane], cfg: Option<&crate::config::Config>, decider: Option<&crate::decisions::Decider>, project: &str, text: &str, related: &[crate::search::Related], model: &str, now: i64) -> Result<Request> {
    let text = text.trim();
    if text.is_empty() {
        bail!("Nothing to route.");
    }
    let (sessions, lanes, related) = candidates(board, elsewhere, elsewhere_bots, project, related, now);
    if lanes.is_empty() {
        bail!("No worktrees in this project to route to.");
    }

    let mut session_cards = Map::new();
    for (i, (lane, s)) in sessions.iter().enumerate() {
        // What a session on another machine said is for its machine's settings to let go, and
        // this one can't read them: its accounts and boundaries are its own.
        let here = lane.device.is_none();
        let said = here && cfg.is_none_or(|c| decider.is_some_and(|d| d.carries(crate::decisions::of_session(c, &board.lanes, lane, s).as_ref())));
        let what_for = bot_what_for(board, elsewhere_bots, s, here, said, cfg, decider);
        session_cards.insert(format!("s{}", i + 1), session_card(lane, s, related.iter().copied().find(|r| r.key == s.key), what_for.as_deref(), said, now));
    }
    let mut lane_cards = Map::new();
    for (i, l) in lanes.iter().enumerate() {
        lane_cards.insert(format!("w{}", i + 1), lane_card(l, now));
    }
    lane_cards.insert(
        "none".into(),
        json!("None of these: the message needs no repository at all. It's a general question or task (how something works in general, a fact, a word, a snippet, a piece of writing) that names nothing in them."),
    );

    let bots_offered = eligible_bots(board, elsewhere, elsewhere_bots, project);
    let bot_helpers = collect_bot_helpers(board, elsewhere, &bots_offered, now);
    let mut helper_cards = Map::new();
    for (i, (lane, s, bot_id)) in bot_helpers.iter().enumerate() {
        let here = lane.device.is_none();
        let said = here && cfg.is_none_or(|c| decider.is_some_and(|d| d.carries(crate::decisions::of_session(c, &board.lanes, lane, s).as_ref())));
        if let Some((item, _)) = bots_offered.iter().find(|(item, _)| item.bot.id == *bot_id) {
            helper_cards.insert(format!("h{}", i + 1), helper_card(lane, s, &item.bot, said, now));
        }
    }

    let mut duplicate_options = Map::new();
    for (i, (_, s)) in sessions.iter().enumerate() {
        if could_be_doing(s) && !is_current_bot(s) {
            let k = format!("s{}", i + 1);
            duplicate_options.insert(k.clone(), session_cards[&k].clone());
        }
    }
    for (i, (_, s, _)) in bot_helpers.iter().enumerate() {
        let k = format!("h{}", i + 1);
        if could_be_doing(s) {
            if let Some(card) = helper_cards.get(&k) {
                duplicate_options.insert(k, card.clone());
            }
        }
    }
    duplicate_options.insert("none".into(), json!("None of these sessions is doing it."));

    let mut session_options = session_cards.clone();
    for (k, card) in &helper_cards {
        session_options.insert(k.clone(), card.clone());
    }
    session_options.insert(
        "none".into(),
        json!("None of these sessions: the message asks for new work, or names no session listed here."),
    );

    let mut images = crate::jev::Images::default();
    let message = images.swap(text);

    // A search is told apart by what it lacks: Jev took a session's own title, typed to find it,
    // for a message to that session until `find` said a search asks and says nothing, and that
    // words of a title are one (jev.md).
    let actions = json!({
        "send": "The message says something to one of the sessions in `sessions`: it tells it to do something, asks it a question, answers it, corrects it or follows up on its work.",
        "start": "The message asks for work, or asks a question, that no session in `sessions` is doing, so a new session should start on it.",
        "find": "The message asks for nothing and says nothing to anyone: it is only a few words to find a session by, such as a session's title or words from it, a branch, a pull request, a repo or a topic. Words that are, or are part of, a session's title are a search for that session.",
        "todo": "The message is a note to do something later rather than now, and says so (for example 'later', 'todo', 'remember to', 'at some point', 'next week').",
    });

    let in_project = Some(project).filter(|p| *p != ALL_PROJECTS);
    let global_prompt = cfg.map(|c| c.routing.prompt.trim()).unwrap_or_default();
    let main_prompt = (!global_prompt.is_empty()).then(|| global_prompt.to_string());
    // Cache candidate discovery per effective Auto group within this request so prompted projects
    // sharing a group don't re-enumerate models and re-read harness caches while typing.
    let mut candidate_cache: BTreeMap<String, (Map<String, Value>, Vec<(String, Option<String>)>)> = BTreeMap::new();
    let mut candidates_for = |c: &crate::config::Config, p: Option<&str>| -> (Map<String, Value>, Vec<(String, Option<String>)>) {
        let key = crate::config::auto_group(c, p).to_string();
        candidate_cache.entry(key).or_insert_with(|| agent_candidates(board, c, p, now)).clone()
    };
    let (agent_cards, agents) = match (cfg, main_prompt.as_deref()) {
        (Some(c), Some(_)) => candidates_for(c, in_project),
        _ => (Map::new(), Vec::new()),
    };
    let mut project_agent_questions: Vec<(String, String, Map<String, Value>)> = Vec::new();
    let mut project_agents: Vec<(String, String, Vec<(String, Option<String>)>)> = Vec::new();
    if let Some(c) = cfg {
        let offered_projects: HashSet<&str> = lanes.iter().map(|l| l.project.as_str()).collect();
        for p in &c.projects {
            let Some(rp) = p.routing_prompt.as_deref().map(str::trim).filter(|s| !s.is_empty()) else { continue };
            if !offered_projects.contains(p.name.as_str()) {
                continue;
            }
            if !decider.is_some_and(|d| d.carries(crate::decisions::for_project(c, Some(p.name.as_str())).as_ref())) {
                continue;
            }
            let Some(prompt) = combine_routing_prompts(global_prompt, Some(rp)) else { continue };
            let (cards, picks) = candidates_for(c, Some(p.name.as_str()));
            if cards.is_empty() {
                continue;
            }
            let q_key = format!("agent_p{}", project_agents.len() + 1);
            project_agent_questions.push((q_key.clone(), prompt, cards));
            project_agents.push((p.name.clone(), q_key, picks));
        }
    }
    let services = cfg.map(|c| service_candidates(board, c, in_project, now)).unwrap_or_default();

    let mut body = json!({
        "model": model,
        "state": {
            "message": message,
            "sessions": Value::Object(session_cards),
        },
        "questions": {
            "action": {
                "type": "choice",
                "instructions": "`message` was typed by a developer into a launcher for their coding agents. What should happen with it?",
                "criteria": actions,
            },
            "session": {
                "type": "choice",
                "instructions": "Which coding agent session is `message` about or meant for? A session with a `bot` is where that bot works: a message that names the bot, or asks for what it's for, is meant for it.",
                "criteria": Value::Object(session_options),
            },
            "worktree": {
                "type": "choice",
                "instructions": "Which repository worktree does the work in `message` belong in? Match the project, product, repo, feature or files it talks about.",
                "criteria": Value::Object(lane_cards),
            },
            "duplicate": {
                "type": "choice",
                "instructions": "Which of these sessions is already doing the work `message` asks for?",
                "criteria": Value::Object(duplicate_options),
            },
            "own_worktree": {
                "type": "noul",
                "instructions": "Does `message` ask for its work to be kept apart on a new branch or in a new worktree, rather than done in one of the worktrees listed?",
                "criteria": {
                    "true": "It says so: a new branch, a new worktree, in parallel, separately, without touching the work already under way.",
                    "false": "It says nothing about branches or worktrees. Most features, fixes, refactors, questions and reviews are done in a listed worktree.",
                },
            },
        },
    });
    if let Some(prompt) = main_prompt.filter(|_| !agent_cards.is_empty()) {
        body["questions"]["agent"] = agent_question(&prompt, agent_cards);
    }
    for (q_key, prompt, cards) in project_agent_questions {
        body["questions"][q_key] = agent_question(&prompt, cards);
    }

    if !services.is_empty() {
        body["questions"]["needs"] = needs_question(&services);
    }
    let bot_ids = if !bots_offered.is_empty() {
        let (q, ids) = bot_question(board, elsewhere, &bots_offered, &bot_helpers, cfg, decider, project);
        body["questions"]["bot"] = q;
        ids
    } else {
        Vec::new()
    };
    let teammates = teammates_at_work(team, project, now);
    if !teammates.is_empty() {
        body["questions"]["teammate"] = teammate_question(&teammates, now);
    }

    Ok(Request {
        body,
        sessions: sessions.iter().map(|(_, s)| s.key.clone()).collect(),
        running: sessions.iter().map(|(_, s)| s.live).collect(),
        bot_of_session: sessions.iter().map(|(_, s)| s.bot.as_ref().filter(|b| b.current).map(|b| b.id.clone())).collect(),
        bots: bot_ids,
        helpers: bot_helpers.iter().map(|(_, s, bot_id)| (s.key.clone(), bot_id.clone())).collect(),
        lanes: lanes.iter().map(|l| l.id.clone()).collect(),
        lane_repos: lanes.iter().map(|l| format!("{}/{}", l.project, l.repo)).collect(),
        lane_chats: lanes.iter().map(|l| l.starts_chats || l.chats).collect(),
        named: named_repos(text, &lanes),
        images,
        agents,
        project_agents,
        services,
        teammates,
        related: related.iter().filter(|r| !r.lines.is_empty()).map(|r| r.key.clone()).collect(),
    })
}

/// Which service `message` needs: one option for each (`c1`, `c2`, …), its tools saying what it
/// does where its name doesn't.
fn needs_question(services: &[Service]) -> Value {
    let mut criteria = Map::new();
    for (i, s) in services.iter().enumerate() {
        let mut card = Map::new();
        card.insert("service".into(), json!(s.name));
        if !s.tools.is_empty() {
            let more = if s.tools.len() > SERVICE_TOOLS { ", …" } else { "" };
            card.insert("tools".into(), json!(format!("{}{more}", s.tools[..s.tools.len().min(SERVICE_TOOLS)].join(", "))));
        }
        criteria.insert(format!("c{}", i + 1), Value::Object(card));
    }
    criteria.insert(
        "none".into(),
        json!("None of these: the message needs no outside service, or one that isn't listed. Work on code, files, tests, branches, commits and pull requests needs none: the agents already have the repositories, git, GitHub's command line and a shell."),
    );
    json!({
        "type": "choice",
        "instructions": "The user's coding agents can reach these services through tools connected to them. Is what `message` asks about kept in one of them (mail, a calendar, chat messages, meeting notes, documents, designs, records), so that the agent must use that service to do it? Which one?",
        "criteria": Value::Object(criteria),
    })
}

/// How many runners-up the panel gets.
const TOP: usize = 3;

fn probabilities(answer: &Value) -> BTreeMap<String, f64> {
    answer
        .get("probabilities")
        .and_then(Value::as_object)
        .map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_f64()?))).collect())
        .unwrap_or_default()
}

/// Jev's session picks leaning toward running sessions: one that isn't running counts
/// `STOPPED_WEIGHT` as likely as Jev says, and the running ones share what it gives up, so the
/// sessions together stay as likely as Jev made them and "none" keeps its chance. With only
/// running or only stopped sessions picked, nothing changes.
fn favor_running(picks: Vec<(Pick, bool)>) -> Vec<Pick> {
    let total: f64 = picks.iter().map(|(p, _)| p.p).sum();
    let weighed: Vec<Pick> = picks.into_iter().map(|(p, running)| Pick { p: if running { p.p } else { p.p * STOPPED_WEIGHT }, ..p }).collect();
    let left: f64 = weighed.iter().map(|p| p.p).sum();
    if left <= 0.0 {
        return weighed;
    }
    let scale = total / left;
    weighed.into_iter().map(|p| Pick { p: p.p * scale, ..p }).collect()
}

fn ranked(mut picks: Vec<Pick>) -> Vec<Pick> {
    picks.sort_by(|a, b| b.p.partial_cmp(&a.p).unwrap_or(std::cmp::Ordering::Equal).then(a.id.cmp(&b.id)));
    picks
}

/// Reads an `agent` question's answer. Returns `None` when the question wasn't answered (for
/// example, omitted on a model refusal), `Some(vec![])` when `default` is at least as likely as
/// the top agent/group pick so Auto keeps its normal rule, and `Some(picks)` otherwise.
fn read_agents(answer: &Value, req_agents: &[(String, Option<String>)]) -> Option<Vec<AgentPick>> {
    let probs = probabilities(answer);
    if probs.is_empty() {
        return None;
    }
    let default_p = probs.get("default").copied().unwrap_or(0.0);
    let mut agents: Vec<AgentPick> = probs
        .iter()
        .filter_map(|(k, p)| {
            let n: usize = k.strip_prefix('a')?.parse().ok()?;
            let (account, model) = req_agents.get(n.checked_sub(1)?)?.clone();
            (*p >= SCORED_AT).then_some(AgentPick { account, model, p: *p })
        })
        .collect();
    agents.sort_by(|a, b| b.p.partial_cmp(&a.p).unwrap_or(std::cmp::Ordering::Equal).then(a.account.cmp(&b.account)));
    if agents.first().is_none_or(|top| top.p <= default_p) {
        return Some(Vec::new());
    }
    agents.truncate(TOP);
    Some(agents)
}

/// Reads the `bot` choice question into ranked bot picks and `standalone` probability.
fn read_bots(answer: &Value, req_bots: &[String]) -> (Vec<Pick>, f64) {
    if req_bots.is_empty() {
        return (Vec::new(), 1.0);
    }
    let probs = probabilities(answer);
    if probs.is_empty() {
        return (Vec::new(), 1.0);
    }
    let standalone = probs.get("standalone").copied().unwrap_or(0.0);
    let picks: Vec<Pick> = probs
        .iter()
        .filter_map(|(k, p)| {
            let n: usize = k.strip_prefix('b')?.parse().ok()?;
            let id = req_bots.get(n.checked_sub(1)?)?.clone();
            (*p >= SCORED_AT).then_some(Pick { id, p: *p })
        })
        .collect();
    let mut bots = ranked(picks);
    bots.truncate(SCORED);
    (bots, standalone)
}

/// Collects `s1..sN` session picks and, for non-search actions, folds `h1..hM` bot-helper picks
/// back into their parent bot (adding onto the bot's current session when offered, or emitting a
/// `bot:<id>` pick for a stand-in bot without a current session). When the user is searching
/// (`is_find`), helper matches keep their own session key so opening finds the helper itself.
fn read_session_picks(req: &Request, session_p: &BTreeMap<String, f64>, is_find: bool) -> Vec<(Pick, bool)> {
    let mut picked: Vec<(Pick, bool)> = session_p
        .iter()
        .filter_map(|(k, p)| {
            let n: usize = k.strip_prefix('s')?.parse().ok()?;
            let i = n.checked_sub(1)?;
            let favored = req.running.get(i).copied().unwrap_or(false) || req.bot_of_session.get(i).is_some_and(Option::is_some);
            Some((Pick { id: req.sessions.get(i)?.clone(), p: *p }, favored))
        })
        .collect();
    let mut stand_in_hits: BTreeMap<String, f64> = BTreeMap::new();
    for (k, p) in session_p {
        let Some(n) = k.strip_prefix('h').and_then(|s| s.parse::<usize>().ok()) else { continue };
        let Some((helper_key, bot_id)) = n.checked_sub(1).and_then(|i| req.helpers.get(i)) else { continue };
        if is_find {
            picked.push((Pick { id: helper_key.clone(), p: *p }, false));
            continue;
        }
        let bare = bare_bot_id(bot_id);
        let session_idx = req.bot_of_session.iter().position(|b| b.as_deref().is_some_and(|id| bare_bot_id(id) == bare));
        if let Some(idx) = session_idx {
            let key = &req.sessions[idx];
            if let Some((existing, favored)) = picked.iter_mut().find(|(x, _)| x.id == *key) {
                existing.p += *p;
                *favored = true;
            } else {
                picked.push((Pick { id: key.clone(), p: *p }, true));
            }
        } else {
            *stand_in_hits.entry(bot_target_key(bot_id)).or_default() += *p;
        }
    }
    for (id, p) in stand_in_hits {
        picked.push((Pick { id, p }, true));
    }
    picked
}

/// Reads Jev's answer into a route. The action is Jev's likeliest, with one correction made in
/// code: sending needs a session, so when "none" is the likelier session, new work is meant. A
/// search that fits none of the sessions stays a search: it's for something the panel finds by
/// its words (a PR, an older session), not work to start. Sessions are ranked with running ones
/// favored (`favor_running`), but for a search: opening a session resumes nothing, so it takes
/// Jev's own, and the panel can tell from them whether any fits (route.ts `suggestions`).
pub fn read(req: &Request, response: &Value, ms: u64) -> Result<Route> {
    let answers = response.get("answers").ok_or_else(|| anyhow!("TypeSafe's answer has no answers"))?;
    let action_p = probabilities(&answers["action"]);
    let session_p = probabilities(&answers["session"]);
    let lane_p = probabilities(&answers["worktree"]);

    let mut actions: Vec<(Action, f64)> = Action::ALL.iter().map(|a| (*a, action_p.get(a.key()).copied().unwrap_or(0.0))).collect();
    actions.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    let at = |id: &str, prefix: char, list: &[String]| -> Option<String> {
        let n: usize = id.strip_prefix(prefix)?.parse().ok()?;
        list.get(n.checked_sub(1)?).cloned()
    };
    let mut action = actions.first().map_or(Action::Start, |a| a.0);
    let picked = read_session_picks(req, &session_p, action == Action::Find);
    // Whether any session fits at all is Jev's call, before running ones are favored.
    let top_session = picked.iter().map(|(p, _)| p.p).fold(0.0, f64::max);
    let no_session = session_p.get("none").copied().unwrap_or(if req.sessions.is_empty() && req.helpers.is_empty() { 1.0 } else { 0.0 });
    if action == Action::Send && no_session > top_session {
        action = Action::Start;
    }
    let sessions = ranked(if action == Action::Find { picked.into_iter().map(|(p, _)| p).collect() } else { favor_running(picked) });
    // A pick of chats, Codealong's own or an app's folder of them, is a pick of a chat, as needing
    // no repo is, and no repo's: it goes to `no_repo` before the repos are summed and cut to the
    // likeliest. Their sessions are still there to send to.
    let chats = |k: &str| k.strip_prefix('w').and_then(|n| n.parse::<usize>().ok()).and_then(|n| req.lane_chats.get(n.checked_sub(1)?).copied()).unwrap_or(false);
    let no_repo = lane_p.get("none").copied().unwrap_or(0.0) + lane_p.iter().filter(|(k, _)| chats(k)).map(|(_, p)| p).sum::<f64>();
    let lane_p: BTreeMap<String, f64> = lane_p.into_iter().filter(|(k, _)| !chats(k)).collect();
    let mut repo_sum: BTreeMap<String, f64> = BTreeMap::new();
    for (k, p) in &lane_p {
        if let Some(repo) = at(k, 'w', &req.lane_repos) {
            *repo_sum.entry(repo).or_default() += p;
        }
    }
    let repos = ranked(repo_sum.into_iter().map(|(id, p)| Pick { id, p }).collect());
    // A repo named in what's typed, when it's Jev's likeliest, keeps the others out: "in
    // spark" leaves no row for a worktree of another repo Jev gave a little to. When Jev
    // leans elsewhere, the word may not mean the repo, and nothing is left out.
    let named = |repo: &str| req.named.iter().any(|n| n == repo);
    let only_named = repos.first().is_some_and(|top| named(&top.id));
    let repos: Vec<Pick> = repos.into_iter().filter(|r| !only_named || named(&r.id)).collect();
    let lanes = ranked(
        lane_p
            .iter()
            .filter(|(k, _)| !only_named || at(k, 'w', &req.lane_repos).is_some_and(|r| named(&r)))
            .filter_map(|(k, p)| Some(Pick { id: at(k, 'w', &req.lanes)?, p: *p }))
            .collect(),
    );

    let duplicate = ranked(
        probabilities(&answers["duplicate"])
            .iter()
            .filter_map(|(k, p)| {
                let id = at(k, 's', &req.sessions).or_else(|| {
                    let n: usize = k.strip_prefix('h')?.parse().ok()?;
                    Some(req.helpers.get(n.checked_sub(1)?)?.0.clone())
                })?;
                Some(Pick { id, p: *p })
            })
            .collect(),
    )
    .into_iter()
    .next()
    .filter(|d| d.p >= DUPLICATE_AT);

    let teammate = probabilities(&answers["teammate"])
        .iter()
        .filter_map(|(k, p)| Some(TeammatePick { p: *p, ..req.teammates.get(k.strip_prefix('t')?.parse::<usize>().ok()?.checked_sub(1)?)?.clone() }))
        .max_by(|a, b| a.p.total_cmp(&b.p))
        .filter(|t| t.p >= DUPLICATE_AT);

    let agents = read_agents(&answers["agent"], &req.agents).unwrap_or_default();
    let mut project_agents = BTreeMap::new();
    for (project, q_key, picks) in &req.project_agents {
        let Some(picked) = read_agents(&answers[q_key], picks) else { continue };
        if !picked.is_empty() || !agents.is_empty() {
            project_agents.insert(project.clone(), picked);
        }
    }

    let needs_p = probabilities(&answers["needs"]);
    let no_need = needs_p.get("none").copied().unwrap_or(0.0);
    let needs = needs_p
        .iter()
        .filter_map(|(k, p)| Some((req.services.get(k.strip_prefix('c')?.parse::<usize>().ok()?.checked_sub(1)?)?, *p)))
        .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
        .filter(|(_, p)| *p >= NEEDS_AT && *p > no_need)
        .map(|(s, p)| NeedPick { name: s.name.clone(), accounts: s.accounts.clone(), model: s.model.clone(), p });

    let (bots, standalone) = read_bots(&answers["bot"], &req.bots);

    Ok(Route {
        action,
        actions,
        sessions: sessions.into_iter().filter(|s| s.p >= SCORED_AT).take(SCORED).collect(),
        no_session,
        lanes: lanes.into_iter().take(TOP).collect(),
        no_repo,
        repos: repos.into_iter().take(TOP).collect(),
        own_worktree: answers["own_worktree"]["noul"].as_f64().unwrap_or(0.0),
        own_worktree_asked: answers["own_worktree"]["noul"].as_f64().unwrap_or(0.0),
        habit: Default::default(),
        duplicate,
        teammate,
        agents,
        project_agents,
        needs,
        bots,
        standalone,
        model: response["model"].as_str().unwrap_or_default().to_string(),
        ms,
        input_tokens: response["usage"]["input_tokens"].as_u64().unwrap_or(0),
    })
}

/// Where typed text goes on this device's board, for its quick panel or a linked phone's, with
/// your other machines' sessions for the panel here (`elsewhere`, `kept_elsewhere`): `route`,
/// with the settings as they stand, and only while `[decisions] quick_panel` is on. `team`:
/// teammates' shared worktrees, for the panel here.
pub fn suggest(board: &Board, elsewhere: &Elsewhere, team: &[Lane], project: &str, text: &str) -> Result<Route> {
    let cfg = crate::config::current()?;
    if !cfg.decisions.quick_panel {
        bail!("Suggestions in the quick panel are off.");
    }
    route(board, elsewhere, team, &cfg, project, text)
}

/// Routes what you typed: asks the decision model that may read the panel's project
/// (`route_on`). None may in a project whose `decisions` is `none`.
pub fn route(board: &Board, elsewhere: &Elsewhere, team: &[Lane], cfg: &crate::config::Config, project: &str, text: &str) -> Result<Route> {
    let in_project = Some(project).filter(|p| *p != ALL_PROJECTS);
    let decider = crate::decisions::for_project(cfg, in_project).ok_or_else(|| anyhow!("No decision model reads what's typed in {project}: its decisions is \"none\"."))?;
    route_on(board, elsewhere, team, cfg, &decider, project, text)
}

/// Routes what you typed with `decider`: builds the request, asks it, reads the answer.
pub fn route_on(board: &Board, elsewhere: &Elsewhere, team: &[Lane], cfg: &crate::config::Config, decider: &crate::decisions::Decider, project: &str, text: &str) -> Result<Route> {
    let searched = Instant::now();
    let lanes: Vec<&Lane> = board.lanes.iter().filter(|l| in_project(l, project)).collect();
    let keys: HashSet<&str> = offered(&lanes).into_iter().map(|(_, s)| s.key.as_str()).collect();
    let related = crate::search::related(text, RELATED, |key| keys.contains(key));
    if crate::perf::enabled() {
        crate::perf::log(&format!("route: {} sessions share words, in {} ms", related.len(), searched.elapsed().as_millis()));
    }
    // A fallback, or a retry without images, only while the settings stand as they were asked under.
    let then = crate::config::current().map(|c| crate::decisions::fingerprint(&c)).ok();
    let mut req = request_with_elsewhere(board, &elsewhere.lanes, &elsewhere.bots, team, Some(cfg), Some(decider), project, text, &related, decider.model(), crate::util::now_ms())?;
    let started = Instant::now();
    req.images.attach(&mut req.body);
    let response = crate::decisions::ask_while(crate::jev::Feature::QuickPanel, decider, &req.body, || then.is_some_and(crate::decisions::still))?;
    let route = read(&req, &response, started.elapsed().as_millis() as u64)?;
    crate::routelog::asked(project, text, crate::routelog::Asked { model: route.model.clone(), ms: route.ms, related: req.related.clone() });
    let habit = route.repos.first().map(|r| crate::starts::habit(&r.id)).unwrap_or_default();
    Ok(with_habit(route, habit))
}

/// Weighs Jev's guess at a new worktree by how you've started work in the likeliest repo. A new
/// worktree is suggested only in a repo where you often start in one (`starts::frequent`):
/// prompts read as features and fixes, which Jev takes for work of its own, and elsewhere new
/// work goes to a reusable worktree.
fn with_habit(mut route: Route, habit: crate::starts::Habit) -> Route {
    route.own_worktree = if crate::starts::frequent(habit) { crate::starts::weigh(route.own_worktree_asked, habit) } else { 0.0 };
    route.habit = habit;
    route
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(key: &str, title: &str, status: Status, live: bool, at: i64) -> Session {
        Session { status, live, title: title.into(), last_activity: at, last_prompt_at: at, excerpt: Some("Ran `cargo test`".into()), branch: Some("feature".into()), ..crate::fixtures::session(key) }
    }

    fn lane(id: &str, project: &str, repo: &str, sessions: Vec<Session>, at: i64) -> Lane {
        Lane { project: project.into(), repo: repo.into(), callsign: repo.into(), branch: Some("main".into()), last_activity: at, ..crate::fixtures::lane(id, sessions) }
    }

    const NOW: i64 = 10 * 24 * 3600 * 1000;

    fn board() -> Board {
        let old = NOW - 5 * 24 * 3600 * 1000;
        let mut archived = session("c:a", "Archived one", Status::Idle, false, NOW);
        archived.archived = true;
        let mut helper = session("c:h", "Review the diff", Status::Working, true, NOW);
        helper.helper = Some(crate::model::Helper { parent: Some("c:1".into()), pr: None, report: false, yours: false });
        let mut run = session("c:p", "cwd-29", Status::Working, true, NOW);
        run.headless = true;
        let elsewhere = lane("/tmp/x", ELSEWHERE, "x", vec![session("c:x", "Scratch", Status::Idle, true, NOW)], NOW);
        Board {
            lanes: vec![
                lane("/p/api", "Acme", "api", vec![session("c:1", "Fix login", Status::Working, true, NOW - 60_000), session("c:old", "Old stopped", Status::Stopped, false, old), archived, helper, run], NOW - 60_000),
                lane("/p/web", "Acme", "web", vec![session("c:2", "Landing page copy", Status::Unread, true, NOW - 3_600_000)], NOW),
                lane("/p/blog", "Blog", "blog", vec![], NOW - 7_200_000),
                elsewhere,
            ],
            ..Default::default()
        }
    }

    #[test]
    fn offers_the_projects_live_and_recent_sessions_and_its_worktrees() {
        let b = board();
        let req = request(&b, "Acme", "  make the login button blue ", "jev-latest", NOW).unwrap();
        // Live first, then by last prompt; archived and long-stopped ones, helpers and headless
        // runs stay out.
        assert_eq!(req.sessions, vec!["c:1", "c:2"]);
        // The latest worktree first.
        assert_eq!(req.lanes, vec!["/p/web", "/p/api"]);
        assert_eq!(req.body["state"]["message"], "make the login button blue");
        assert_eq!(req.body["state"]["sessions"]["s1"]["title"], "Fix login");
        assert_eq!(req.body["state"]["sessions"]["s1"]["status"], "working on a turn right now");
        assert_eq!(req.body["state"]["sessions"]["s1"]["latest"], "Ran cargo test");
        assert_eq!(req.body["state"]["sessions"]["s1"]["last prompted"], "just now");
        assert!(req.body["questions"]["session"]["criteria"]["none"].is_string());
        assert!(req.body["questions"]["worktree"]["criteria"]["none"].is_string(), "a question can need no repo at all");
        assert_eq!(req.body["questions"]["worktree"]["criteria"]["w2"]["worktree"], "api (main checkout of api)");
        assert_eq!(req.body["questions"]["worktree"]["criteria"]["w2"]["recent sessions"], json!(["Fix login", "Old stopped"]));
        assert_eq!(req.body["questions"]["worktree"]["criteria"]["w2"]["reusable"], "no: it's kept for its own piece of work");
        assert_eq!(req.body["model"], "jev-latest");
        // Only running sessions that aren't waiting on you could already be doing it.
        let dup = req.body["questions"]["duplicate"]["criteria"].as_object().unwrap();
        assert_eq!(dup.keys().collect::<Vec<_>>(), vec!["none", "s1", "s2"]);
    }

    #[test]
    fn sessions_whose_conversations_share_the_words_come_with_their_lines() {
        let b = board();
        let related = |key: &str, line: &str| crate::search::Related { key: key.into(), shared: vec!["backoff".into()], lines: vec![(true, line.into()), (false, "Added `backoff` to the retries".into())] };
        let found = [related("c:old", "Retry the webhook with backoff"), related("c:2", "the backoff copy"), related("c:a", "archived"), related("claude:elsewhere", "not on the board")];
        let req = request_with_routing(&b, &[], &[], None, None, "Acme", "add jitter to the backoff", &found, "m", NOW).unwrap();
        // Stopped five days ago, too long to be offered otherwise, it comes after the others;
        // archived ones and ones not in the project stay out.
        assert_eq!(req.sessions, vec!["c:1", "c:2", "c:old"]);
        assert_eq!(req.related, vec!["c:old", "c:2"]);
        let lines = &req.body["state"]["sessions"]["s3"]["lines of its conversation that share words with the message"];
        assert_eq!(lines, &json!(["the user: Retry the webhook with backoff", "the agent: Added backoff to the retries"]));
        assert!(req.body["state"]["sessions"]["s1"].get("lines of its conversation that share words with the message").is_none());
    }

    /// Another machine's worktree in `project`, its keys and ids with `@<short>:` in front, as
    /// peers.rs hands them over.
    fn there(short: &str, online: bool, project: &str, sessions: Vec<Session>) -> Lane {
        let tag = crate::model::DeviceTag { name: format!("Mac {short}"), short: short.into(), color: "teal".into(), online, last_seen: None };
        Lane { device: Some(tag), ..lane(&format!("@{short}:/p/api"), project, "api", sessions, NOW) }
    }

    #[test]
    fn your_other_machines_sessions_come_after_this_ones_by_title_and_where_only() {
        let b = board();
        let old = NOW - 5 * 24 * 3600 * 1000;
        let elsewhere = kept_elsewhere(
            &[
                there("abc", true, "Acme", vec![session("@abc:c:8", "Retry the webhook", Status::Stopped, false, NOW - 120_000), session("@abc:c:9", "Deploy the api", Status::Working, true, NOW - 600_000), session("@abc:c:old", "Long stopped", Status::Stopped, false, old)]),
                there("def", false, "Acme", vec![session("@def:c:7", "Away", Status::Working, true, NOW)]),
                Lane { id: "@abc:/p/blog".into(), ..there("abc", true, "Blog", vec![session("@abc:c:6", "Blog post", Status::Idle, true, NOW)]) },
            ],
            NOW,
        );
        let cfg = crate::config::Config::default();
        let jev = crate::decisions::for_project(&cfg, None).unwrap();
        let req = request_with_routing(&b, &elsewhere, &[], Some(&cfg), Some(&jev), "Acme", "deploy the api again", &[], "m", NOW).unwrap();
        // This machine's first; there, a connected machine's in the project, running ones first.
        assert_eq!(req.sessions, vec!["c:1", "c:2", "@abc:c:9", "@abc:c:8"]);
        // New work starts here, so their worktrees aren't offered.
        assert_eq!(req.lanes, vec!["/p/web", "/p/api"]);
        let card = &req.body["state"]["sessions"]["s3"];
        assert_eq!(card["title"], "Deploy the api");
        assert_eq!(card["machine"], "Mac abc, another of the user's machines");
        assert_eq!(card["worktree"], "api (main checkout of api)");
        // What it said is for its own machine's settings to let go; this one's says it.
        assert!(card.get("latest").is_none(), "{card}");
        assert_eq!(req.body["state"]["sessions"]["s1"]["latest"], "Ran cargo test");
        assert!(req.body["state"]["sessions"]["s1"].get("machine").is_none());
        // A running one there could already be doing it too.
        let dup = req.body["questions"]["duplicate"]["criteria"].as_object().unwrap();
        assert_eq!(dup.keys().collect::<Vec<_>>(), vec!["none", "s1", "s2", "s3"]);
    }

    #[test]
    fn your_other_machines_offer_a_few_sessions_at_most() {
        let many: Vec<Session> = (0..ELSEWHERE_SESSIONS + 3).map(|i| session(&format!("@abc:c:{i}"), &format!("Session {i}"), Status::Idle, true, NOW - i as i64 * 60_000)).collect();
        let elsewhere = kept_elsewhere(&[there("abc", true, "Acme", many)], NOW);
        let req = request_with_routing(&board(), &elsewhere, &[], None, None, "Acme", "anything", &[], "m", NOW).unwrap();
        assert_eq!(req.sessions.len(), 2 + ELSEWHERE_SESSIONS);
        assert_eq!(req.sessions[2..4], ["@abc:c:0", "@abc:c:1"], "the latest of them");
        // All projects has them too.
        assert_eq!(request_with_routing(&board(), &elsewhere, &[], None, None, ALL_PROJECTS, "anything", &[], "m", NOW).unwrap().sessions.iter().filter(|k| k.starts_with("@abc:")).count(), ELSEWHERE_SESSIONS);
    }

    #[test]
    fn keeps_only_what_routing_could_offer_of_other_machines() {
        let mut archived = session("@abc:a", "Archived", Status::Idle, false, NOW);
        archived.archived = true;
        let mut helper = session("@abc:h", "Helper", Status::Working, true, NOW);
        helper.helper = Some(crate::model::Helper { parent: Some("@abc:1".into()), pr: None, report: false, yours: false });
        let stale = session("@abc:s", "Stopped long ago", Status::Stopped, false, NOW - 5 * 24 * 3600 * 1000);
        let kept = kept_elsewhere(
            &[
                there("abc", true, "Acme", vec![archived.clone(), helper, stale.clone(), session("@abc:1", "Live", Status::Idle, true, NOW)]),
                Lane { id: "@abc:/p/web".into(), ..there("abc", true, "Acme", vec![archived, stale]) },
                there("def", false, "Acme", vec![session("@def:1", "Away", Status::Idle, true, NOW)]),
            ],
            NOW,
        );
        // A worktree with nothing to offer, and a machine that isn't connected, aren't kept.
        assert_eq!(kept.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), vec!["@abc:/p/api"]);
        assert_eq!(kept[0].sessions.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(), vec!["@abc:1"]);
    }

    /// A bot is Jev's to send to: the session it keeps going now is offered as the bot's, with what
    /// its standing prompt says it's for, however long ago it was prompted; its earlier sessions,
    /// whose messages go to the bot anyway, aren't.
    #[test]
    fn a_bots_session_is_offered_as_the_bot_and_its_earlier_ones_are_not() {
        use crate::model::SessionBot;
        let old = NOW - 9 * 24 * 3600 * 1000;
        let mark = |n: u32, current: bool| SessionBot { id: "b-1".into(), slug: "atlas".into(), name: "Atlas".into(), n, current, ..Default::default() };
        let mut b = board();
        let mut now_on = session("c:bot2", "Atlas", Status::Stopped, false, old);
        now_on.bot = Some(mark(2, true));
        let mut before = session("c:bot1", "Atlas", Status::Stopped, false, NOW - 60_000);
        before.bot = Some(mark(1, false));
        b.lanes[0].sessions.extend([now_on, before]);
        let bot = crate::bots::Bot { id: "b-1".into(), slug: "atlas".into(), name: "Atlas".into(), prompt: "You keep the `deploys` of the api green.".into(), ..Default::default() };
        b.bots = vec![crate::bots::Item { bot, session: Some("c:bot2".into()), kept: Some("c:bot2".into()), n: 2, ..Default::default() }];

        let req = request(&b, "Acme", "ask atlas why the deploy failed", "m", NOW).unwrap();
        assert_eq!(req.sessions, vec!["c:1", "c:2", "c:bot2"]);
        let card = &req.body["state"]["sessions"]["s3"];
        assert!(card["bot"].as_str().unwrap().contains("bot Atlas (bot:atlas)"), "{card}");
        assert_eq!(card["what the bot is for"], "You keep the deploys of the api green.");
        assert!(req.body["questions"]["session"]["instructions"].as_str().unwrap().contains("`bot`"));
        // What the bot is for goes only to a model that may read both its session and the bot's
        // own settings (decisions.rs `for_bot`); a model that may not has the bot by name.
        let project = |name: &str, decisions: Option<&str>| crate::config::ProjectCfg { name: name.into(), repos: vec![], folders: vec![], chrome_profile: None, default: None, decisions: decisions.map(String::from), routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None };
        let mut cfg = crate::config::Config::default();
        cfg.decisions.models = vec![crate::config::DecisionModelCfg { name: "luna".into(), provider: "openai".into(), model: "gpt-6-luna".into(), fallback: None }];
        cfg.projects = vec![project("Blog", Some("luna"))];
        let jev = crate::decisions::for_project(&cfg, None).unwrap();
        let account = b.lanes[0].sessions.iter().find(|s| s.key == "c:bot2").unwrap().account.clone();
        b.bots[0].bot.account = account;
        b.bots[0].bot.folder = "/p/api".into();
        let for_it = |b: &Board, cfg: &crate::config::Config| request_with_routing(b, &[], &[], Some(cfg), Some(&jev), ALL_PROJECTS, "ask atlas", &[], "m", NOW).unwrap().body["state"]["sessions"].as_object().unwrap().values().find(|c| c["bot"].is_string()).cloned().unwrap();
        assert_eq!(for_it(&b, &cfg)["what the bot is for"], "You keep the deploys of the api green.");
        // Moved to a project whose model is another, the bot's prompt stays out, though its
        // session, still where it started, may be read.
        b.bots[0].bot.folder = "/p/blog".into();
        let card = for_it(&b, &cfg);
        assert!(card["bot"].is_string() && card.get("what the bot is for").is_none() && card["latest"].is_string(), "{card}");
        // On Auto, its prompt goes where every account it may land on agrees, which none does here.
        b.bots[0].bot.folder = "/p/api".into();
        b.bots[0].bot.account = "auto".into();
        assert!(for_it(&b, &cfg).get("what the bot is for").is_none());
        // And a session whose own project keeps it from the model says nothing of the bot's either.
        b.bots[0].bot.account = b.lanes[0].sessions.iter().find(|s| s.key == "c:bot2").unwrap().account.clone();
        cfg.projects = vec![project("Acme", Some("luna"))];
        let card = for_it(&b, &cfg);
        assert!(card.get("what the bot is for").is_none() && card.get("latest").is_none(), "{card}");
    }

    /// All projects puts every project's sessions in one request: a session whose project chose
    /// another model than the one asked goes by its title and where it works, nothing it said.
    #[test]
    fn a_session_says_what_it_said_only_to_a_model_its_project_lets_read_it() {
        use crate::config::{DecisionModelCfg, ProjectCfg};
        let mut b = board();
        b.lanes[3].sessions[0].excerpt = Some("Drafted the merger memo".into());
        b.lanes[1].sessions[0].excerpt = Some("Wrote the pricing copy".into());
        let mut cfg = crate::config::Config::default();
        cfg.decisions.models = vec![DecisionModelCfg { name: "luna".into(), provider: "openai".into(), model: "gpt-6-luna".into(), fallback: None }];
        cfg.projects = vec![ProjectCfg { name: "Acme".into(), repos: vec![], folders: vec![], chrome_profile: None, default: None, decisions: Some("luna".into()), routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None }];
        let related = [crate::search::Related { key: "c:2".into(), shared: vec!["copy".into()], lines: vec![(true, "rewrite the pricing copy".into())] }];
        let card = |req: &Request, key: &str| req.body["state"]["sessions"][format!("s{}", req.sessions.iter().position(|k| k == key).unwrap() + 1)].clone();
        let lines = "lines of its conversation that share words with the message";

        // All projects goes to the default, Jev: Acme's sessions by their titles alone.
        let jev = crate::decisions::for_project(&cfg, None).unwrap();
        let req = request_with_routing(&b, &[], &[], Some(&cfg), Some(&jev), ALL_PROJECTS, "the copy", &related, jev.model(), NOW).unwrap();
        assert_eq!((card(&req, "c:2")["title"].as_str(), card(&req, "c:2")["repo"].as_str()), (Some("Landing page copy"), Some("web")));
        assert!(card(&req, "c:2").get("latest").is_none() && card(&req, "c:2").get(lines).is_none());
        assert!(card(&req, "c:1").get("latest").is_none());
        assert_eq!(card(&req, "c:x")["latest"], "Drafted the merger memo");
        assert!(!req.body.to_string().contains("pricing copy"), "{}", req.body);

        // Asked of Luna, the other way round.
        let luna = crate::decisions::for_project(&cfg, Some("Acme")).unwrap();
        let req = request_with_routing(&b, &[], &[], Some(&cfg), Some(&luna), ALL_PROJECTS, "the copy", &related, luna.model(), NOW).unwrap();
        assert_eq!((card(&req, "c:2")["latest"].as_str(), card(&req, "c:2")[lines][0].as_str()), (Some("Wrote the pricing copy"), Some("the user: rewrite the pricing copy")));
        assert!(card(&req, "c:x").get("latest").is_none());
        assert!(!req.body.to_string().contains("merger"), "{}", req.body);
        assert_eq!(req.body["model"], "gpt-6-luna");

        // With a fallback, the default's text may go to two models, and a project that chose one
        // of them alone keeps its text from the request.
        cfg.decisions.models.push(DecisionModelCfg { name: "jev".into(), provider: "typesafe".into(), model: "jev-preview".into(), fallback: Some("luna".into()) });
        cfg.projects[0].decisions = Some("jev".into());
        let default = crate::decisions::for_project(&cfg, None).unwrap();
        let req = request_with_routing(&b, &[], &[], Some(&cfg), Some(&default), ALL_PROJECTS, "the copy", &related, default.model(), NOW).unwrap();
        assert!(card(&req, "c:2").get("latest").is_none() && card(&req, "c:x").get("latest").is_some());
    }

    #[test]
    fn a_pasted_image_goes_where_it_was_in_the_message() {
        let req = request(&board(), "Acme", "make it look like ![image](images/0123456789abcdef.png) please", "jev-1.14.0", NOW).unwrap();
        assert_eq!(req.body["state"]["message"], "make it look like image-0123456789abcdef please");
    }

    #[test]
    fn asks_apart_whether_a_teammate_is_doing_it_by_what_they_share() {
        let shared = |id: &str, project: &str, title: &str, at: i64| {
            let mut l = lane(&format!("team:r:o:{id}"), project, "web", vec![session(&format!("team:r:o:s-{id}"), title, Status::Working, false, at)], at);
            l.repo_slug = Some("acme/web".into());
            l.teammate = Some(crate::model::TeammateTag { name: "Sam".into(), person: "p".into(), room: "r".into(), owner: "o".into(), offline: false });
            l
        };
        let mut helper = shared("h", "Acme", "Look into the login button", NOW);
        helper.sessions[0].helper = Some(crate::model::Helper { parent: Some("team:r:o:s-1".into()), ..Default::default() });
        let team = [shared("1", "Acme", "Login button colors", NOW - 1000), helper, shared("old", "Acme", "Last week's", NOW - 5 * 24 * 3600 * 1000), shared("b", "Blog", "Blog post", NOW)];
        let ask = |team: &[Lane], project: &str| request_with_routing(&board(), &[], team, None, None, project, "make the login button blue", &[], "m", NOW).unwrap();
        let req = ask(&team, "Acme");
        let options = req.body["questions"]["teammate"]["criteria"].as_object().unwrap();
        assert_eq!(options.keys().collect::<Vec<_>>(), ["none", "t1"]);
        assert_eq!(options["t1"], json!({ "title": "Login button colors", "repo": "acme/web", "branch": "feature", "last active": "just now" }));
        // Theirs are nothing to send to, nor to weigh as one of yours.
        assert!(req.sessions.iter().all(|k| !k.starts_with("team:")) && !req.body["state"].to_string().contains("Login button colors"));
        assert!(!req.body.to_string().contains("Sam"), "nor whose they are");
        assert!(ask(&[], "Acme").body["questions"]["teammate"].is_null(), "nobody to ask about");
        assert_eq!(ask(&team, ALL_PROJECTS).teammates.len(), 2);

        let mut v = json!({ "answers": { "action": { "probabilities": { "start": 1.0 } }, "teammate": { "probabilities": { "t1": 0.8, "none": 0.2 } } } });
        let on = read(&req, &v, 1).unwrap().teammate.unwrap();
        assert_eq!((on.key.as_str(), on.person.as_str(), on.title.as_str(), on.p), ("team:r:o:s-1", "Sam", "Login button colors", 0.8));
        v["answers"]["teammate"]["probabilities"] = json!({ "t1": 0.45, "none": 0.55 });
        assert_eq!(read(&req, &v, 1).unwrap().teammate, None);
    }

    #[test]
    fn reads_a_duplicate_only_when_jev_is_fairly_sure() {
        let b = board();
        let req = request(&b, "Acme", "fix the login bug", "m", NOW).unwrap();
        let mut v = answer(&[("start", 1.0)], &[("s1", 0.5), ("s2", 0.005), ("none", 0.495)], &[("w1", 1.0)], 0.0);
        v["answers"]["duplicate"]["probabilities"] = json!({ "s1": 0.7, "none": 0.3 });
        let r = read(&req, &v, 1).unwrap();
        assert_eq!(r.duplicate, Some(Pick { id: "c:1".into(), p: 0.7 }));
        // Sessions Jev gives next to no chance aren't ranked.
        assert_eq!(r.sessions.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["c:1"]);
        v["answers"]["duplicate"]["probabilities"] = json!({ "s1": 0.45, "none": 0.55 });
        assert_eq!(read(&req, &v, 1).unwrap().duplicate, None);
    }

    #[test]
    fn all_projects_has_elsewheres_worktrees_and_elsewhere_only_its_own() {
        let b = board();
        assert_eq!(request(&b, ALL_PROJECTS, "hi", "m", NOW).unwrap().lanes.len(), 4);
        assert_eq!(request(&b, ELSEWHERE, "hi", "m", NOW).unwrap().lanes, vec!["/tmp/x"]);
        assert!(request(&b, "Nope", "hi", "m", NOW).is_err());
        assert!(request(&b, "Acme", "  ", "m", NOW).is_err());
    }

    fn answer(action: &[(&str, f64)], session: &[(&str, f64)], worktree: &[(&str, f64)], own: f64) -> Value {
        let map = |xs: &[(&str, f64)]| Value::Object(xs.iter().map(|(k, p)| (k.to_string(), json!(p))).collect());
        json!({
            "model": "jev-1.13.0",
            "answers": {
                "action": { "type": "choice", "probabilities": map(action) },
                "session": { "type": "choice", "probabilities": map(session) },
                "worktree": { "type": "choice", "probabilities": map(worktree) },
                "own_worktree": { "type": "noul", "noul": own },
                "duplicate": { "type": "choice", "probabilities": map(&[("none", 1.0)]) },
            },
            "usage": { "input_tokens": 1234, "output_tokens": 50 },
        })
    }

    #[test]
    fn reads_the_answer_back_into_keys_and_ids() {
        let b = board();
        let req = request(&b, "Acme", "the login fix should also cover sso", "m", NOW).unwrap();
        let r = read(&req, &answer(&[("send", 0.8), ("start", 0.15), ("find", 0.05)], &[("s1", 0.9), ("s2", 0.02), ("none", 0.08)], &[("w1", 0.3), ("w2", 0.7)], 0.1), 250).unwrap();
        assert_eq!(r.action, Action::Send);
        assert_eq!(r.actions[0], (Action::Send, 0.8));
        assert_eq!(r.sessions[0], Pick { id: "c:1".into(), p: 0.9 });
        assert_eq!(r.no_session, 0.08);
        assert_eq!(r.lanes[0].id, "/p/api");
        assert_eq!(r.repos[0], Pick { id: "Acme/api".into(), p: 0.7 });
        assert_eq!(r.no_repo, 0.0);
        assert_eq!((r.model.as_str(), r.ms, r.input_tokens), ("jev-1.13.0", 250, 1234));
    }

    #[test]
    fn reads_work_that_needs_no_repo() {
        let b = board();
        let req = request(&b, "Acme", "what's the difference between a mutex and a semaphore", "m", NOW).unwrap();
        let r = read(&req, &answer(&[("start", 0.9), ("send", 0.1)], &[("none", 1.0)], &[("w1", 0.1), ("w2", 0.2), ("none", 0.7)], 0.0), 1).unwrap();
        assert_eq!(r.no_repo, 0.7);
        // The worktrees keep what Jev gave them, so a runner-up still has its row.
        assert_eq!(r.lanes.iter().map(|p| (p.id.as_str(), p.p)).collect::<Vec<_>>(), vec![("/p/api", 0.2), ("/p/web", 0.1)]);
    }

    #[test]
    fn a_pick_of_chats_needs_no_repo() {
        let mut b = board();
        // A repo called Chats is a repo like any other; Codealong's chats and an app's folder of
        // them aren't.
        let own = Lane { starts_chats: true, hidden: true, ..lane("/chats", ELSEWHERE, "Chats", vec![], NOW) };
        let app = Lane { chats: true, ..lane("/apps/chats", ELSEWHERE, "chats", vec![], NOW) };
        b.lanes.extend([own, app, lane("/notes/chats", ELSEWHERE, "Chats", vec![], NOW - 1)]);
        let req = request(&b, ALL_PROJECTS, "what's the difference between a mutex and a semaphore", "m", NOW).unwrap();
        let w = |id: &str| format!("w{}", req.lanes.iter().position(|l| l == id).unwrap() + 1);
        let (own, app, folder) = (w("/chats"), w("/apps/chats"), w("/notes/chats"));
        let r = read(&req, &answer(&[("start", 1.0)], &[("none", 1.0)], &[(own.as_str(), 0.4), (app.as_str(), 0.2), (folder.as_str(), 0.3), ("none", 0.1)], 0.0), 1).unwrap();
        assert!((r.no_repo - 0.7).abs() < 1e-9, "{}", r.no_repo);
        assert_eq!(r.repos.iter().map(|p| (p.id.as_str(), p.p)).collect::<Vec<_>>(), vec![("Elsewhere/Chats", 0.3)]);
        assert_eq!(r.lanes.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["/notes/chats"]);
    }

    #[test]
    fn a_running_session_leads_a_stopped_one_jev_scored_a_little_higher() {
        let mut b = board();
        b.lanes[0].sessions[1].last_prompt_at = NOW - 3_600_000;
        let req = request(&b, "Acme", "the login fix should also cover sso", "m", NOW).unwrap();
        // c:1 and c:2 run; c:old doesn't.
        assert_eq!(req.sessions, vec!["c:1", "c:2", "c:old"]);
        let sends = |s1: f64, s3: f64| read(&req, &answer(&[("send", 1.0)], &[("s1", s1), ("s3", s3), ("none", 0.1)], &[("w1", 1.0)], 0.0), 1).unwrap();
        let r = sends(0.35, 0.55);
        assert_eq!(r.action, Action::Send);
        assert_eq!(r.sessions.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["c:1", "c:old"]);
        // Together they're as likely as Jev said, and none keeps its share.
        assert!((r.sessions.iter().map(|p| p.p).sum::<f64>() - 0.9).abs() < 1e-9);
        assert_eq!(r.no_session, 0.1);
        // One Jev is much surer of still leads.
        assert_eq!(sends(0.1, 0.8).sessions[0].id, "c:old");
        // With no running session picked, Jev's numbers stand.
        assert_eq!(sends(0.0, 0.9).sessions[0], Pick { id: "c:old".into(), p: 0.9 });
    }

    #[test]
    fn sending_without_a_likely_session_is_new_work() {
        let b = board();
        let req = request(&b, "Acme", "add a pricing page", "m", NOW).unwrap();
        let r = read(&req, &answer(&[("send", 0.55), ("start", 0.45)], &[("s1", 0.2), ("none", 0.7)], &[("w1", 1.0)], 0.9), 1).unwrap();
        assert_eq!(r.action, Action::Start);
        assert_eq!(r.own_worktree, 0.9);
    }

    #[test]
    fn a_search_that_fits_no_session_stays_a_search() {
        let b = board();
        let req = request(&b, "Acme", "PR 418", "m", NOW).unwrap();
        let r = read(&req, &answer(&[("find", 0.9), ("start", 0.1)], &[("s1", 0.1), ("none", 0.9)], &[("w1", 1.0)], 0.0), 1).unwrap();
        assert_eq!(r.action, Action::Find);
        assert_eq!(r.no_session, 0.9);
    }

    #[test]
    fn a_search_takes_jevs_sessions_as_they_are() {
        let mut b = board();
        b.lanes[0].sessions[1].last_prompt_at = NOW - 3_600_000;
        let req = request(&b, "Acme", "old stopped", "m", NOW).unwrap();
        // c:1 runs; c:old doesn't, and favoring c:1 would leave c:old less likely than none.
        let answered = |action: &str| read(&req, &answer(&[(action, 1.0)], &[("s1", 0.2), ("s3", 0.45), ("none", 0.35)], &[("w1", 1.0)], 0.0), 1).unwrap();
        let found = answered("find");
        assert_eq!(found.sessions, vec![Pick { id: "c:old".into(), p: 0.45 }, Pick { id: "c:1".into(), p: 0.2 }]);
        assert!(found.sessions[0].p > found.no_session);
        let sent = answered("send");
        assert_eq!(sent.action, Action::Send);
        assert!(sent.sessions[0].p < sent.no_session);
    }

    #[test]
    fn a_habit_of_existing_worktrees_outweighs_jevs_yes() {
        let b = board();
        let req = request(&b, "Acme", "add a settings page", "jev-latest", NOW).unwrap();
        let r = read(&req, &answer(&[("start", 1.0)], &[("none", 1.0)], &[("w1", 1.0)], 0.9), 1).unwrap();
        let r = with_habit(r, crate::starts::Habit { new: 1, of: 20 });
        assert_eq!(r.own_worktree_asked, 0.9);
        assert!(r.own_worktree < 0.5);
    }

    #[test]
    fn a_new_worktree_only_where_you_often_start_in_one() {
        let b = board();
        let req = request(&b, "Acme", "add a settings page", "jev-latest", NOW).unwrap();
        let r = read(&req, &answer(&[("start", 1.0)], &[("none", 1.0)], &[("w1", 1.0)], 0.9), 1).unwrap();
        // No habit yet: Jev's yes isn't enough.
        assert_eq!(with_habit(r.clone(), crate::starts::Habit::default()).own_worktree, 0.0);
        assert!(with_habit(r, crate::starts::Habit { new: 4, of: 6 }).own_worktree > 0.8);
    }

    #[test]
    fn a_repo_named_in_the_message_keeps_the_others_out_when_jev_agrees() {
        let b = board();
        // "web" is a repo; "web-app" or "webby" wouldn't be.
        let req = request(&b, "Acme", "Add a pricing section to web.", "m", NOW).unwrap();
        assert_eq!(req.named, vec!["Acme/web"]);
        let web = req.lanes.iter().position(|l| l == "/p/web").unwrap() + 1;
        let api = req.lanes.iter().position(|l| l == "/p/api").unwrap() + 1;
        let (w, a) = (format!("w{web}"), format!("w{api}"));
        let r = read(&req, &answer(&[("start", 1.0)], &[("none", 1.0)], &[(&w, 0.7), (&a, 0.3)], 0.0), 1).unwrap();
        assert_eq!(r.lanes.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["/p/web"]);
        assert_eq!(r.repos.len(), 1);
        // When Jev leans to another repo, the word may mean something else: nothing is left out.
        let r = read(&req, &answer(&[("start", 1.0)], &[("none", 1.0)], &[(&w, 0.3), (&a, 0.7)], 0.0), 1).unwrap();
        assert_eq!(r.lanes.len(), 2);
        assert!(request(&b, "Acme", "tidy the web-app and webby", "m", NOW).unwrap().named.is_empty());
    }

    fn reading(account: &str, servers: &[(&str, &[&str])]) -> crate::mcp::Mcp {
        let servers = servers.iter().map(|(name, tools)| crate::mcp::Server { tools: tools.iter().map(|t| t.to_string()).collect(), ..crate::mcp::Server::new(*name, "claude.ai connector") }).collect();
        crate::mcp::Mcp { account: account.into(), servers, note: None, as_of: Some(1), stale: None, playwright_non_chrome: false }
    }

    #[test]
    fn services_are_asked_about_only_when_the_accounts_differ() {
        let readings = [
            reading("claude", &[("Gmail", &["search_threads"]), ("Slack", &[])]),
            reading("claude2", &[("Slack", &["slack_read_channel"])]),
            reading("codex", &[("gmail", &[]), ("Slack", &[])]),
            reading("off", &[("Kestrel", &[])]),
        ];
        let asked = |startable: &[&str]| differing(services(&readings, startable), startable.len());
        let got = asked(&["claude", "claude2", "codex"]);
        let names = |s: &[Service]| s.iter().map(|s| (s.name.clone(), s.accounts.join(" "))).collect::<Vec<_>>();
        // Gmail and gmail are one; an account that can't start (off) isn't asked about.
        assert_eq!(names(&got), [("Gmail".to_string(), "claude codex".to_string()), ("Slack".to_string(), "claude claude2 codex".to_string())]);
        assert_eq!(got[1].tools, ["slack_read_channel"], "the tools of whichever account lists them");
        // Every account reaching the same services: nothing to ask, though they reach them.
        assert!(asked(&["claude", "codex"]).is_empty());
        assert_eq!(names(&services(&readings, &["claude", "codex"])).len(), 2);
        assert!(asked(&["claude2"]).is_empty());
        assert!(asked(&[]).is_empty());
        assert!(differing(services(&[], &["claude", "codex"]), 2).is_empty());
    }

    #[test]
    fn a_service_leads_with_the_account_and_model_auto_would_start() {
        use crate::model::{Meter, Severity};
        let (one, two) = (crate::fixtures::scratch("needs-one"), crate::fixtures::scratch("needs-two"));
        std::fs::write(one.join("settings.json"), r#"{"model": "claude-fable-5-1"}"#).unwrap();
        let account = |name: &str, dir: &std::path::Path| crate::config::AccountCfg { name: name.into(), harness: "claude".into(), home: dir.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let cfg = crate::config::Config { accounts: vec![account("claude", &one), account("claude2", &two)], ..Default::default() };
        let meter = |key: &str, percent: f64, model: Option<&str>| Meter { key: key.into(), label: key.into(), window: key.into(), percent, resets_at: None, severity: if percent >= 90.0 { Severity::Critical } else { Severity::Normal }, model: model.map(String::from) };
        let usage = |a: &crate::config::AccountCfg, meters: Vec<Meter>| crate::model::Usage { meters, as_of: Some(NOW), loading: false, ..crate::usage::loading(a) };
        let mut b = board();
        b.mcp = vec![reading("claude", &[("Gmail", &[]), ("Slack", &[])]), reading("claude2", &[("Slack", &[])])];
        // claude's week has room but its Fable limit is nearly used, so Auto starts it on another
        // model; claude2's week is nearly used.
        b.usage = vec![usage(&cfg.accounts[0], vec![meter("week", 10.0, None), meter("model:Fable", 95.0, Some("Fable"))]), usage(&cfg.accounts[1], vec![meter("week", 97.0, None)])];
        let got = service_candidates(&b, &cfg, None, NOW);
        let lead = |name: &str| got.iter().find(|s| s.name == name).map(|s| (s.accounts.clone(), s.model.clone())).unwrap();
        assert_eq!(lead("Gmail"), (vec!["claude".to_string()], Some("opus".to_string())));
        assert_eq!(lead("Slack"), (vec!["claude".to_string(), "claude2".to_string()], Some("opus".to_string())));
        // With claude's week nearly used instead, claude2 leads, on its own default.
        b.usage = vec![usage(&cfg.accounts[0], vec![meter("week", 97.0, None)]), usage(&cfg.accounts[1], vec![meter("week", 10.0, None)])];
        assert_eq!(service_candidates(&b, &cfg, None, NOW).iter().find(|s| s.name == "Slack").map(|s| (s.accounts[0].as_str(), s.model.clone())), Some(("claude2", None)));
        // Both reaching the same: nothing for Jev to ask, but `codealong mcp` still lists them,
        // led by Auto's pick, from the readings it's given.
        let same = [reading("claude", &[("Slack", &[])]), reading("claude2", &[("Slack", &[])])];
        b.mcp = same.to_vec();
        assert!(service_candidates(&b, &cfg, None, NOW).is_empty());
        let got = reach(&b, &same, &cfg, NOW);
        assert_eq!(got.iter().map(|s| (s.name.as_str(), s.accounts.clone())).collect::<Vec<_>>(), [("Slack", vec!["claude2".to_string(), "claude".to_string()])]);
        b.mcp = Vec::new();
        assert_eq!(reach(&b, &same, &cfg, NOW).len(), 1, "the readings given, not the board's");
    }

    #[test]
    fn the_needs_question_says_what_each_service_does() {
        let tools: Vec<String> = (1..=14).map(|i| format!("t{i}")).collect();
        let q = needs_question(&[Service { name: "Gmail".into(), tools, accounts: vec!["claude".into()], model: None }, Service { name: "Kestrel".into(), tools: vec![], accounts: vec!["codex".into()], model: None }]);
        assert_eq!(q["type"], "choice");
        assert_eq!(q["criteria"]["c1"]["service"], "Gmail");
        assert_eq!(q["criteria"]["c1"]["tools"], "t1, t2, t3, t4, t5, t6, t7, t8, t9, t10, t11, t12, …");
        assert!(q["criteria"]["c2"].get("tools").is_none());
        assert!(q["criteria"]["none"].is_string());
    }

    #[test]
    fn reads_the_service_the_work_needs_when_jev_is_sure_enough() {
        let b = board();
        let mut req = request(&b, "Acme", "what does my email say about the launch", "m", NOW).unwrap();
        assert!(req.body["questions"].get("needs").is_none(), "no settings, nothing to ask");
        req.services = vec![Service { name: "Gmail".into(), tools: vec![], accounts: vec!["codex".into(), "claude".into()], model: Some("gpt-6".into()) }, Service { name: "Slack".into(), tools: vec![], accounts: vec!["claude".into()], model: None }];
        let with_needs = |needs: Value| {
            let mut v = answer(&[("start", 1.0)], &[("none", 1.0)], &[("none", 1.0)], 0.0);
            v["answers"]["needs"] = json!({ "type": "choice", "probabilities": needs });
            read(&req, &v, 1).unwrap().needs
        };
        assert_eq!(with_needs(json!({ "c1": 0.8, "c2": 0.05, "none": 0.15 })), Some(NeedPick { name: "Gmail".into(), accounts: vec!["codex".into(), "claude".into()], model: Some("gpt-6".into()), p: 0.8 }));
        assert_eq!(with_needs(json!({ "c1": 0.45, "none": 0.55 })), None, "not sure enough");
        assert_eq!(with_needs(json!({ "c9": 0.9, "none": 0.1 })), None, "no such option");
        assert_eq!(read(&req, &answer(&[("start", 1.0)], &[("none", 1.0)], &[("w1", 1.0)], 0.0), 1).unwrap().needs, None, "not asked");
    }

    #[test]
    fn repos_add_up_their_worktrees() {
        let mut b = board();
        let mut wt = lane("/p/api-wt", "Acme", "api", vec![], NOW - 1);
        wt.origin = Origin::Script;
        b.lanes.push(wt);
        let req = request(&b, "Acme", "x", "m", NOW).unwrap();
        let (api, api_wt) = (req.lanes.iter().position(|l| l == "/p/api").unwrap() + 1, req.lanes.iter().position(|l| l == "/p/api-wt").unwrap() + 1);
        let web = req.lanes.iter().position(|l| l == "/p/web").unwrap() + 1;
        let (a, w, x) = (format!("w{api}"), format!("w{web}"), format!("w{api_wt}"));
        let r = read(&req, &answer(&[("start", 1.0)], &[("none", 1.0)], &[(&w, 0.4), (&a, 0.35), (&x, 0.25)], 0.0), 1).unwrap();
        // One worktree of web beats either of api's, but api is the likelier repo.
        assert_eq!(r.lanes[0].id, "/p/web");
        assert_eq!(r.repos[0].id, "Acme/api");
        assert!((r.repos[0].p - 0.6).abs() < 1e-9);
    }

    #[test]
    fn agent_question_has_default_and_project_routing_prompts() {
        use crate::config::{DecisionModelCfg, GroupMemberCfg, ProjectCfg, RoutingGroupCfg, RoutingStrategy};
        let mut b = board();
        b.lanes.push(lane("/p/atlas", "Atlas ", "atlas", vec![], NOW - 10_000));
        let mut cfg = crate::config::Config::default();
        cfg.routing.groups = vec![
            RoutingGroupCfg { name: "authorized".into(), strategy: RoutingStrategy::Usage, members: vec![GroupMemberCfg { account: "claude-work".into(), model: String::new(), effort: String::new() }] },
            RoutingGroupCfg { name: "personal".into(), strategy: RoutingStrategy::Usage, members: vec![GroupMemberCfg { account: "claude".into(), model: String::new(), effort: String::new() }] },
        ];
        cfg.projects = vec![
            ProjectCfg { name: "Acme".into(), repos: vec![], folders: vec![], chrome_profile: None, default: None, decisions: None, routing_prompt: Some("Use authorized for production.".into()), default_bot: None, icon: None, env: Default::default(), archive: None },
            ProjectCfg { name: "Atlas ".into(), repos: vec![], folders: vec![], chrome_profile: None, default: None, decisions: None, routing_prompt: Some("Use authorized for atlas prod.".into()), default_bot: None, icon: None, env: Default::default(), archive: None },
            ProjectCfg { name: "Unused".into(), repos: vec![], folders: vec![], chrome_profile: None, default: None, decisions: None, routing_prompt: Some("Use personal.".into()), default_bot: None, icon: None, env: Default::default(), archive: None },
        ];
        let jev = crate::decisions::for_project(&cfg, None).unwrap();

        // Scoped project with project-only routing_prompt: asks `agent_p1` (not global `agent`),
        // so repo starts get Acme's rule while a general chat stays on Auto.
        let req = request_with_routing(&b, &[], &[], Some(&cfg), Some(&jev), "Acme", "check production logs", &[], "m", NOW).unwrap();
        assert!(req.body["questions"].get("agent").is_none());
        let q = &req.body["questions"]["agent_p1"];
        assert!(q["instructions"].as_str().unwrap().contains("Use authorized for production."));
        assert!(q["criteria"]["default"].is_string());
        assert_eq!(q["criteria"]["a1"]["group"], "authorized");

        // When `authorized` beats `default`, it's in `project_agents["Acme"]`; when `default` wins or ties, it's empty.
        let with_p1 = |probs: Value| {
            let mut v = answer(&[("start", 1.0)], &[("none", 1.0)], &[("w1", 1.0)], 0.0);
            v["answers"]["agent_p1"] = json!({ "type": "choice", "probabilities": probs });
            read(&req, &v, 1).unwrap()
        };
        let picked = with_p1(json!({ "a1": 0.9, "a2": 0.05, "default": 0.05 }));
        assert!(picked.agents.is_empty());
        assert_eq!(picked.project_agents["Acme"][0].account, "authorized");
        assert!(with_p1(json!({ "a1": 0.2, "default": 0.8 })).project_agents.is_empty());
        assert!(with_p1(json!({ "a1": 0.5, "default": 0.5 })).project_agents.is_empty());

        // Another project with neither a project prompt nor a global prompt asks no agent question.
        let blog_req = request_with_routing(&b, &[], &[], Some(&cfg), Some(&jev), "Blog", "check production logs", &[], "m", NOW).unwrap();
        assert!(blog_req.body["questions"].get("agent").is_none() && blog_req.body["questions"].get("agent_p1").is_none());

        // Trailing whitespace in a project name works consistently in both scoped and All projects views.
        let atlas_scoped = request_with_routing(&b, &[], &[], Some(&cfg), Some(&jev), "Atlas ", "check atlas prod", &[], "m", NOW).unwrap();
        assert!(atlas_scoped.body["questions"]["agent_p1"]["instructions"].as_str().unwrap().contains("Use authorized for atlas prod."));
        let mut v = answer(&[("start", 1.0)], &[("none", 1.0)], &[("w1", 1.0)], 0.0);
        v["answers"]["agent_p1"] = json!({ "type": "choice", "probabilities": { "a1": 0.9, "default": 0.1 } });
        assert_eq!(read(&atlas_scoped, &v, 1).unwrap().project_agents["Atlas "][0].account, "authorized");

        // In All projects: only offered projects with a routing_prompt get an `agent_p{n}` question.
        let all_req = request_with_routing(&b, &[], &[], Some(&cfg), Some(&jev), ALL_PROJECTS, "check production logs", &[], "m", NOW).unwrap();
        assert!(all_req.body["questions"].get("agent").is_none());
        assert!(all_req.body["questions"]["agent_p1"]["instructions"].as_str().unwrap().contains("Use authorized for production."));
        assert!(all_req.body["questions"]["agent_p2"]["instructions"].as_str().unwrap().contains("Use authorized for atlas prod."));
        assert!(all_req.body["questions"].get("agent_p3").is_none(), "Unused has no offered lanes");
        let mut v = answer(&[("start", 1.0)], &[("none", 1.0)], &[("w1", 1.0)], 0.0);
        v["answers"]["agent_p1"] = json!({ "type": "choice", "probabilities": { "a1": 0.92, "default": 0.08 } });
        v["answers"]["agent_p2"] = json!({ "type": "choice", "probabilities": { "a1": 0.88, "default": 0.12 } });
        let r = read(&all_req, &v, 1).unwrap();
        assert!(r.agents.is_empty());
        assert_eq!(r.project_agents["Acme"][0].account, "authorized");
        assert_eq!(r.project_agents["Atlas "][0].account, "authorized");

        // With both global and project prompts: explicit `default` overrides the global pick, while
        // an omitted/refused `agent_p1` leaves `project_agents` without an entry so global stands.
        cfg.routing.prompt = "Use personal for quick fixes.".into();
        let both_req = request_with_routing(&b, &[], &[], Some(&cfg), Some(&jev), ALL_PROJECTS, "fix typo", &[], "m", NOW).unwrap();
        assert!(both_req.body["questions"]["agent"]["instructions"].as_str().unwrap().contains("Use personal for quick fixes."));
        let p1_inst = both_req.body["questions"]["agent_p1"]["instructions"].as_str().unwrap();
        assert!(p1_inst.contains("Use personal for quick fixes.") && p1_inst.contains("Use authorized for production."));
        let mut v = answer(&[("start", 1.0)], &[("none", 1.0)], &[("w1", 1.0)], 0.0);
        v["answers"]["agent"] = json!({ "type": "choice", "probabilities": { "a2": 0.85, "default": 0.15 } });
        // Omitted `agent_p1` (e.g. OpenAI refusal): does not discard global `personal`.
        let r_refused = read(&both_req, &v, 1).unwrap();
        assert_eq!(r_refused.agents[0].account, "personal");
        assert!(!r_refused.project_agents.contains_key("Acme"));
        // Explicit `default` win on `agent_p1`: overrides global `personal` with empty list.
        v["answers"]["agent_p1"] = json!({ "type": "choice", "probabilities": { "a1": 0.1, "default": 0.9 } });
        let r_default = read(&both_req, &v, 1).unwrap();
        assert_eq!(r_default.agents[0].account, "personal");
        assert_eq!(r_default.project_agents.get("Acme").map(Vec::as_slice), Some(&[][..]));

        // Privacy boundary in All projects: a project with `decisions = "none"`, a different model,
        // or a default with an unauthorized fallback never sends its `routing_prompt`.
        cfg.decisions.models = vec![DecisionModelCfg { name: "luna".into(), provider: "openai".into(), model: "gpt-6-luna".into(), fallback: None }];
        cfg.projects[0].decisions = Some("none".into());
        cfg.projects[1].decisions = Some("luna".into());
        let opted_out = request_with_routing(&b, &[], &[], Some(&cfg), Some(&jev), ALL_PROJECTS, "check prod", &[], "m", NOW).unwrap();
        let serialized = opted_out.body.to_string();
        assert!(!serialized.contains("Use authorized for production."), "{serialized}");
        assert!(!serialized.contains("Use authorized for atlas prod."), "{serialized}");

        // Default with fallback to `luna`, while Acme pinned `jev` alone: `default` carries both,
        // which exceeds Acme's single-model boundary, so Acme's `routing_prompt` stays out.
        cfg.decisions.models.push(DecisionModelCfg { name: "jev".into(), provider: "typesafe".into(), model: "jev-preview".into(), fallback: Some("luna".into()) });
        cfg.projects[0].decisions = Some("jev".into());
        let default_with_fallback = crate::decisions::for_project(&cfg, None).unwrap();
        let fb_req = request_with_routing(&b, &[], &[], Some(&cfg), Some(&default_with_fallback), ALL_PROJECTS, "check prod", &[], "m", NOW).unwrap();
        assert!(!fb_req.body.to_string().contains("Use authorized for production."), "{}", fb_req.body);
    }

    #[test]
    fn linked_bots_stay_past_expiry_and_cap_and_carry_takes_without_prompt() {
        use crate::model::SessionBot;
        let stale = NOW - 10 * 24 * 3600 * 1000;
        let mut bot_session = session("@abc:c:bot", "Coordinator", Status::Stopped, false, stale);
        bot_session.bot = Some(SessionBot { id: "@abc:b-1".into(), slug: "coord".into(), name: "Coordinator".into(), n: 4, current: true, ..Default::default() });
        let mut many: Vec<Session> = (0..ELSEWHERE_SESSIONS + 3).map(|i| session(&format!("@abc:c:{i}"), &format!("Session {i}"), Status::Idle, true, NOW - i as i64 * 60_000)).collect();
        many.push(bot_session);
        // Verify through `peerfeed::bots_for_windows` that a linked bot whose current session still
        // sits in Chats (Elsewhere) while its configured worktree is in Acme keeps `project = Acme`
        // and is offered when routing in Acme.
        let mut chats_lane = there("abc", true, ELSEWHERE, vec![{
            let mut cs = session("@abc:c:chatbot", "Chat Coord", Status::Idle, true, stale);
            cs.bot = Some(SessionBot { id: "@abc:b-3".into(), slug: "chat-coord".into(), name: "Chat Coord".into(), n: 1, current: true, ..Default::default() });
            cs
        }]);
        chats_lane.id = "@abc:/chats".into();
        chats_lane.starts_chats = true;
        let acme_lane = there("abc", true, "Acme", vec![]);
        let card = codealong_peer::bots::BotCard {
            id: "b-3".into(),
            slug: "chat-coord".into(),
            name: "Chat Coord".into(),
            takes: Some("Coordinates Acme from Chats.".into()),
            project: Some("Acme".into()),
            worktree: Some("/p/remote".into()),
            session: Some("c:chatbot".into()),
            ..Default::default()
        };
        let mut acme_worktree = acme_lane;
        acme_worktree.id = "@abc:/p/remote".into();
        let via_feed = crate::peerfeed::bots_for_windows("abc", "me", &[card], &[chats_lane.clone(), acme_worktree]);
        assert_eq!(via_feed[0].project.as_deref(), Some("Acme"));
        let kept_with_chats = kept_elsewhere(&[there("abc", true, "Acme", many), chats_lane], NOW);
        assert!(kept_with_chats[0].sessions.iter().any(|s| s.key == "@abc:c:bot"), "stopped current linked bot does not expire");

        let online: HashSet<&str> = ["abc"].into_iter().collect();
        let linked_bots = kept_elsewhere_bots(
            &[
                crate::bots::Item {
                    bot: crate::bots::Bot { id: "@abc:b-1".into(), slug: "coord".into(), name: "Coordinator".into(), takes: "Small UI tweaks and follow-ups.".into(), prompt: "SECRET STANDING PROMPT".into(), ..Default::default() },
                    project: Some("Acme".into()),
                    session: Some("@abc:c:bot".into()),
                    ..Default::default()
                },
                via_feed[0].clone(),
                crate::bots::Item {
                    bot: crate::bots::Bot { id: "@off:b-2".into(), slug: "away".into(), name: "Away".into(), takes: "Offline".into(), ..Default::default() },
                    project: Some("Acme".into()),
                    ..Default::default()
                },
            ],
            &online,
        );
        assert_eq!(linked_bots.len(), 2);
        let cfg = crate::config::Config::default();
        let jev = crate::decisions::for_project(&cfg, None).unwrap();
        let req = request_with_elsewhere(&board(), &kept_with_chats, &linked_bots, &[], Some(&cfg), Some(&jev), "Acme", "tweak the button", &[], "m", NOW).unwrap();
        assert!(req.sessions.iter().any(|k| k == "@abc:c:chatbot"), "linked bot running in Chats with configured Acme worktree is offered in Acme");
        let idx = req.sessions.iter().position(|k| k == "@abc:c:bot").expect("exempt from ELSEWHERE_SESSIONS cap");
        let card = &req.body["state"]["sessions"][format!("s{}", idx + 1)];
        assert_eq!(card["what the bot is for"], "Small UI tweaks and follow-ups.");
        assert!(!req.body.to_string().contains("SECRET STANDING PROMPT"), "linked bots never leak standing prompt");
        // Stopped bot isn't halved by STOPPED_WEIGHT against running sessions.
        let r = read(&req, &answer(&[("send", 1.0)], &[("s1", 0.35), (&format!("s{}", idx + 1), 0.55), ("none", 0.1)], &[("w1", 1.0)], 0.0), 1).unwrap();
        assert_eq!(r.sessions[0].id, "@abc:c:bot");
        assert!((r.sessions[0].p - 0.55).abs() < 1e-9);
    }

    #[test]
    fn local_bot_takes_respects_boundaries_and_prefers_takes_over_prompt() {
        use crate::model::SessionBot;
        let mut b = board();
        let mut bot_s = session("c:bot", "Atlas", Status::Stopped, false, NOW - 8 * 24 * 3600 * 1000);
        bot_s.account = "work".into();
        bot_s.bot = Some(SessionBot { id: "b-1".into(), slug: "atlas".into(), name: "Atlas".into(), n: 2, current: true, ..Default::default() });
        b.lanes[0].sessions.push(bot_s);
        let item = crate::bots::Item {
            bot: crate::bots::Bot { id: "b-1".into(), slug: "atlas".into(), name: "Atlas".into(), takes: "Deploys and small fixes.".into(), prompt: "Long standing prompt.".into(), account: "work".into(), folder: "/p/api".into(), ..Default::default() },
            session: Some("c:bot".into()),
            project: Some("Acme".into()),
            ..Default::default()
        };
        b.bots = vec![item];

        // Without a boundary restriction, `takes` is used instead of `prompt`.
        let mut cfg = crate::config::Config::default();
        let jev = crate::decisions::for_project(&cfg, None).unwrap();
        let req = request_with_elsewhere(&b, &[], &[], &[], Some(&cfg), Some(&jev), "Acme", "fix deploy", &[], "m", NOW).unwrap();
        let card = req.body["state"]["sessions"].as_object().unwrap().values().find(|c| c["bot"].is_string()).unwrap();
        assert_eq!(card["what the bot is for"], "Deploys and small fixes.");

        // With a boundary pinning `work` to `luna`, `jev` receives neither `takes` nor `prompt`.
        cfg.decisions.models = vec![crate::config::DecisionModelCfg { name: "luna".into(), provider: "openai".into(), model: "gpt-6-luna".into(), fallback: None }];
        cfg.boundaries.push(crate::config::BoundaryCfg { name: "Work".into(), accounts: vec!["work".into()], decisions: Some("luna".into()), ..Default::default() });
        let req = request_with_elsewhere(&b, &[], &[], &[], Some(&cfg), Some(&jev), ALL_PROJECTS, "fix deploy", &[], "m", NOW).unwrap();
        let card = req.body["state"]["sessions"].as_object().unwrap().values().find(|c| c["bot"].is_string()).unwrap();
        assert!(card.get("what the bot is for").is_none(), "{card}");
    }

    #[test]
    fn bot_question_helper_folding_and_duplicate_helpers_work_across_active_stand_in_and_linked_bots() {
        use crate::model::{Helper, SessionBot};
        let mut b = board();
        b.projects = vec![crate::model::ProjectSummary { name: "Acme".into(), lanes: 2, repos: vec![], default_bot: Some("b-coord".into()), icon: None }];

        // Active local bot with a live working helper.
        let mut bot_sess = session("c:bot", "Coordinator", Status::Idle, true, NOW - 60_000);
        bot_sess.bot = Some(SessionBot { id: "b-coord".into(), slug: "coord".into(), name: "Coordinator".into(), n: 3, current: true, ..Default::default() });
        let mut helper_live = session("c:h1", "Fix retry button spacing", Status::Working, true, NOW - 30_000);
        helper_live.helper = Some(Helper { parent: Some("c:bot".into()), pr: None, report: true, yours: false });

        // Stand-in local bot (no session) with a working helper started directly under `bot:b-stand`.
        let mut helper_stand = session("c:h2", "Cut v0.64 changelog", Status::Working, true, NOW - 20_000);
        helper_stand.helper = Some(Helper { parent: Some("bot:b-stand".into()), pr: None, report: true, yours: false });

        b.lanes[0].sessions.extend([bot_sess, helper_live, helper_stand]);
        b.bots = vec![
            crate::bots::Item {
                bot: crate::bots::Bot { id: "b-coord".into(), slug: "coord".into(), name: "Coordinator".into(), account: "claude".into(), folder: "/p/api".into(), takes: "Small UI tweaks and fixes.".into(), ..Default::default() },
                session: Some("c:bot".into()),
                project: Some("Acme".into()),
                status: Some(codealong_peer::bots::BotStatusLine { line: "Triaging Acme PRs".into(), at: NOW, session: "c:bot".into() }),
                ..Default::default()
            },
            crate::bots::Item {
                bot: crate::bots::Bot { id: "b-stand".into(), slug: "release".into(), name: "Release captain".into(), takes: "Releases and changelogs.".into(), ..Default::default() },
                session: None,
                project: Some("Acme".into()),
                ..Default::default()
            },
        ];
        let linked_bot = crate::bots::Item {
            bot: crate::bots::Bot { id: "@abc:b-rem".into(), slug: "ops".into(), name: "Ops".into(), takes: "Deploys on Mac mini.".into(), prompt: "PRIVATE PROMPT".into(), ..Default::default() },
            project: Some("Acme".into()),
            status: Some(codealong_peer::bots::BotStatusLine { line: "PRIVATE STATUS".into(), at: NOW, session: "@abc:c:ops".into() }),
            ..Default::default()
        };

        let cfg = crate::config::Config::default();
        let jev = crate::decisions::for_project(&cfg, None).unwrap();
        let req = request_with_elsewhere(&b, &[], &[linked_bot], &[], Some(&cfg), Some(&jev), "Acme", "use 400ms delay on retry button", &[], "m", NOW).unwrap();

        // Dedicated `bot` choice question offers active local, stand-in local, and online linked bots + standalone.
        assert_eq!(req.bots, vec!["b-coord", "b-stand", "@abc:b-rem"]);
        let bq = &req.body["questions"]["bot"]["criteria"];
        assert!(bq["b1"]["default for project"].as_str().unwrap().contains("Acme"));
        assert_eq!(bq["b1"]["current status"], "Triaging Acme PRs");
        assert_eq!(bq["b1"]["helpers currently working"], json!(["Fix retry button spacing"]));
        assert_eq!(bq["b2"]["what the bot is for"], "Releases and changelogs.");
        assert_eq!(bq["b2"]["helpers currently working"], json!(["Cut v0.64 changelog"]));
        assert_eq!(bq["b3"]["what the bot is for"], "Deploys on Mac mini.");
        assert!(bq["b3"].get("current status").is_none(), "linked bot never leaks status");
        assert!(!req.body.to_string().contains("PRIVATE PROMPT") && !req.body.to_string().contains("PRIVATE STATUS"));
        assert!(bq["standalone"].is_string());

        // Duplicate replaces the bot's own session (`c:bot`) with its working helpers (`h1`, `h2`).
        let bot_s_key = format!("s{}", req.sessions.iter().position(|k| k == "c:bot").unwrap() + 1);
        let dup = req.body["questions"]["duplicate"]["criteria"].as_object().unwrap();
        assert!(!dup.contains_key(&bot_s_key), "bot's own session excluded from duplicate");
        let h1_idx = req.helpers.iter().position(|(k, _)| k == "c:h1").unwrap() + 1;
        let h2_idx = req.helpers.iter().position(|(k, _)| k == "c:h2").unwrap() + 1;
        let h1_k = format!("h{h1_idx}");
        let h2_k = format!("h{h2_idx}");
        assert!(dup.contains_key(&h1_k) && dup.contains_key(&h2_k), "working helpers appear in duplicate");

        // Helper match in `session` folds into parent bot: `h1` -> `c:bot`, `h2` (stand-in) -> `bot:b-stand`;
        // `duplicate` returns the helper's real key; `bot` question populates `bots` and `standalone`.
        let mut resp = answer(&[("start", 0.6), ("send", 0.4)], &[(&bot_s_key, 0.1), (&h1_k, 0.5), (&h2_k, 0.3), ("none", 0.1)], &[("w1", 0.9)], 0.1);
        resp["answers"]["bot"] = json!({ "type": "choice", "probabilities": { "b1": 0.75, "b2": 0.1, "standalone": 0.15 } });
        resp["answers"]["duplicate"] = json!({ "type": "choice", "probabilities": { &h1_k: 0.8, "none": 0.2 } });
        let r = read(&req, &resp, 50).unwrap();
        assert_eq!(r.bots[0], Pick { id: "b-coord".into(), p: 0.75 });
        assert!((r.standalone - 0.15).abs() < 1e-9);
        assert_eq!(r.duplicate, Some(Pick { id: "c:h1".into(), p: 0.8 }));
        let c_bot = r.sessions.iter().find(|p| p.id == "c:bot").unwrap();
        assert!((c_bot.p - 0.6).abs() < 1e-9, "bot session absorbed its helper's 0.5: {c_bot:?}");
        let stand_hit = r.sessions.iter().find(|p| p.id == "bot:b-stand").unwrap();
        assert!((stand_hit.p - 0.3).abs() < 1e-9, "stand-in bot got bot:<id> hit: {stand_hit:?}");

        // For a search (`find`), helper hits keep their real session key so opening finds the helper itself.
        let find_resp = answer(&[("find", 0.9), ("send", 0.1)], &[(&h2_k, 0.85), ("none", 0.15)], &[("w1", 1.0)], 0.0);
        let find_r = read(&req, &find_resp, 20).unwrap();
        assert_eq!(find_r.action, Action::Find);
        assert_eq!(find_r.sessions[0].id, "c:h2", "find keeps helper session key unfolded");

        // Without any bots, no `bot` question is added and `standalone` defaults to 1.0.
        let plain = request(&board(), "Acme", "fix login", "m", NOW).unwrap();
        assert!(plain.body["questions"].get("bot").is_none());
        let plain_r = read(&plain, &answer(&[("start", 1.0)], &[("none", 1.0)], &[("w1", 1.0)], 0.0), 10).unwrap();
        assert!(plain_r.bots.is_empty() && (plain_r.standalone - 1.0).abs() < 1e-9);
    }

    #[test]
    fn bot_status_in_bot_question_is_authorized_by_its_writer_session() {
        let mut b = board();
        // Stand-in local bot whose status.json was written by an earlier local session that has left the board.
        let archived_writer = crate::bots::Item {
            bot: crate::bots::Bot { id: "b-watch".into(), slug: "watch".into(), name: "Watcher".into(), account: "claude".into(), folder: "/p/api".into(), takes: "Watches projects.".into(), ..Default::default() },
            session: None,
            project: Some("Acme".into()),
            status: Some(codealong_peer::bots::BotStatusLine { line: "SECRET WATCH STATUS".into(), at: NOW, session: "claude:claude:gone".into() }),
            ..Default::default()
        };
        // Local stand-in bot moved from another Mac: status writer carries `@mini:`.
        let moved_writer = crate::bots::Item {
            bot: crate::bots::Bot { id: "b-moved".into(), slug: "moved".into(), name: "Moved".into(), account: "claude".into(), folder: "/p/api".into(), takes: "Moved bot.".into(), ..Default::default() },
            session: None,
            project: Some("Acme".into()),
            status: Some(codealong_peer::bots::BotStatusLine { line: "REMOTE WRITTEN STATUS".into(), at: NOW, session: "@mini:claude:claude:old".into() }),
            ..Default::default()
        };
        b.bots = vec![archived_writer, moved_writer];

        // Another project has `decisions = "none"`, so `for_session_anywhere` refuses the archived writer.
        let mut cfg = crate::config::Config::default();
        cfg.projects.push(crate::config::ProjectCfg { name: "Secret".into(), decisions: Some("none".into()), ..Default::default() });
        let jev = crate::decisions::for_project(&cfg, Some("Acme")).unwrap();
        let req = request_with_elsewhere(&b, &[], &[], &[], Some(&cfg), Some(&jev), "Acme", "tweak api", &[], "m", NOW).unwrap();
        let bq = &req.body["questions"]["bot"]["criteria"];
        assert!(bq["b1"].get("current status").is_none(), "archived writer under restricted project must not leak: {}", bq["b1"]);
        assert!(bq["b2"].get("current status").is_none(), "remote-written status after move must never be sent: {}", bq["b2"]);
        assert!(!req.body.to_string().contains("SECRET WATCH STATUS"));
        assert!(!req.body.to_string().contains("REMOTE WRITTEN STATUS"));
    }
}
