//! What the floating bar shows, cut from the board: the sessions that need you, whose turn ended,
//! or that are running, in bar order, the rest of the sessions started in the last day, the ones
//! you snoozed, the PRs waiting on your review or your merge, the todos due, and the todos ready
//! to start. Each names its project, and the bar narrows them to the one picked in its project
//! menu.
//! The bar gets this instead of the board, and only when it changes: the board is about half a
//! megabyte and is published many times a minute, while this is a few kilobytes and changes far
//! less often.
//!
//! Your other devices' sessions are among them, each with its device, while `[devices] in_bar`
//! is on (it is unless you turn it off): what waits on you there waits on you wherever you sit.
//! Only the devices connected now: one that's away shows in the main window as it was when last
//! seen, but nothing of it can be answered from here, and what it shows isn't news. Their
//! worktrees are beside the board (shown.rs), and the feed is cut again whenever either changes
//! (lib.rs `Floating`).

use std::collections::BTreeMap;

use serde::Serialize;

use crate::config::Theme;
use crate::model::{Board, DeviceTag, LogoStatus, PrItem, Status};
use crate::shown::Shown;
use crate::todos;
pub use codealong_model::barfeed::{BarTodo, TodoQueue};

/// The bar's groups, most urgent first.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "BarGroup"))]
#[serde(rename_all = "lowercase")]
pub enum Group {
    Needs,
    Unread,
    Working,
    /// Started in the last day and in none of the others: listed apart, in `recent`.
    Recent,
    /// Snoozed and not running: listed apart, in `snoozed`, until the snooze's time.
    Snoozed,
}

/// How far back the bar's recent sessions go, and how many it lists at most.
const RECENT_MS: i64 = 24 * 60 * 60 * 1000;
const RECENT_MAX: usize = 20;

pub fn group_of(status: Status) -> Option<Group> {
    match status {
        Status::Needs | Status::Error => Some(Group::Needs),
        Status::Unread => Some(Group::Unread),
        Status::Working => Some(Group::Working),
        _ => None,
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BarFeed {
    /// True until the engine's first full scan has finished.
    pub loading: bool,
    /// The board's time: a change the bar shows ahead of the engine goes once a feed this new
    /// arrives (src/ahead.ts).
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub generated_at: i64,
    pub theme: Theme,
    /// Whether the floating bar shows what's behind it through macOS's glass (`[appearance] glass`,
    /// glass.rs, `src/glass.ts`). Docked in the notch it stays opaque black.
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub glass: bool,
    /// The zoom, in percent: the session or PR the notch shows draws at it (zoom.rs).
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub zoom: u32,
    /// Whether keyboard shortcuts show all the time (`[appearance] show_keys`, src/keysShown.ts).
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub show_keys: bool,
    /// How tool calls appear in conversations (`[appearance] tools`, src/toolDisplay.ts).
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub tools: crate::config::ToolDisplay,
    /// What the mark's colors say, as on the board, with your other devices' sessions it lists.
    pub logo_status: LogoStatus,
    pub perf_log: bool,
    /// The terminal app's name, for menu items such as "Show in Ghostty".
    pub terminal: String,
    /// The projects, in your order, for the bar's project menu.
    pub projects: Vec<String>,
    /// Project icons by name, for All projects badges in the notch.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub project_icons: BTreeMap<String, crate::model::ProjectIcon>,
    /// In bar order: by group, then each the longest first (with `queue_newest`, what waits on you
    /// the latest first). The notch, the quick panel and the waiting window work through what waits
    /// on you in this order (src/queue.ts `byPlace`).
    #[cfg_attr(feature = "ts-bindings", ts(type = "Array<Omit<BarItem, 'group'> & { group: 'needs' | 'unread' | 'working' }>"))]
    pub items: Vec<BarItem>,
    /// The other sessions started in the last day (by their last activity when the start isn't
    /// known), the newest status first, as the quick panel lists them.
    #[cfg_attr(feature = "ts-bindings", ts(type = "Array<Omit<BarItem, 'group'> & { group: 'recent' }>"))]
    pub recent: Vec<BarItem>,
    /// Sessions you snoozed, out of Needs you and Your turn until their time comes (running ones
    /// stay in Working), the soonest back first.
    #[cfg_attr(feature = "ts-bindings", ts(type = "Array<Omit<BarItem, 'group' | 'snoozedUntil'> & { group: 'snoozed'; snoozedUntil: number }>"))]
    pub snoozed: Vec<BarItem>,
    /// Open PRs that ask for your review, and yours that wait on you to merge them, each kind in
    /// the order Needs you is: the notch and the quick panel work through them in this order.
    pub reviews: Vec<BarReview>,
    /// Unassigned todos ready to start (not started, no session assigned, and waiting on
    /// nothing), in your order, but the ones in `due` and the ones snoozed.
    pub todos: Vec<BarTodo>,
    /// Unassigned todos that wait on you by their due date (`todo_lists`): the most overdue
    /// first. Both lists are the board's (`Board::todo_queue`).
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub due: Vec<BarTodo>,
    /// What waits on you, in the order the queue goes to it (`[queue] order`, config.rs
    /// `QueueCfg::kinds`): the notch works through its rows and draws its count by it. The
    /// reviews and todos of a kind left out aren't on the feed at all.
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub queue_order: Vec<String>,
    /// Each kind that goes by its wait has the latest first (`[queue] newest_first`), as `items` and
    /// `reviews` are ordered here.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub queue_newest: bool,
    /// The other devices whose sessions it lists, by short id: those connected now. One that
    /// wasn't on the feed before has just come back, and what it brings isn't news to sound or
    /// knock for (sounds.rs, src/mark.ts).
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub devices: Vec<String>,
    /// The sessions that are listening (listen.rs), each with its title: the bar shows that one
    /// is, for as long as it is, and what it last said that wasn't nothing (`Glance::cue`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub listenings: Vec<BarListening>,
    /// The meeting on offer (`Board::meeting`): the bar asks whether to take its notes.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub meeting: Option<crate::meetings::Offer>,
    /// The meeting counted down to before its offer (`Board::meeting_soon`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub meeting_soon: Option<crate::ear::Meeting>,
    /// Voice is turned on (`[experimental] voice`): the menu bar item's menu has Listen now.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub voice: bool,
}

/// A session that's listening, as the bar shows it. One started ahead of its session
/// (`Glance::starting`) has no session yet: its key and worktree are empty, its title its
/// meeting's name, and there's nothing to show for a click on it.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BarListening {
    pub key: String,
    /// The worktree its session is in, to show it there.
    pub lane_id: String,
    pub title: String,
    #[serde(flatten)]
    pub listening: crate::listen::Glance,
}

/// One session on the bar, with what its pill, tooltip and menu need.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BarItem {
    pub key: String,
    pub group: Group,
    pub status: Status,
    /// Working only in that it waits on a command left running in the background
    /// (`Session::waits_in_background`): its pill draws a clock, not a spinner.
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub waiting: bool,
    /// Needs you only because its last reply asks you something: marking it seen settles it.
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub asks: bool,
    /// Its last turn was cut off (`Session::cut_off`): marking it seen settles it too.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub cut_off: Option<i64>,
    pub title: String,
    pub account: String,
    pub lane_id: String,
    pub callsign: String,
    pub project: String,
    /// In a worktree the board keeps out of sight (Elsewhere's, while it holds no session you
    /// haven't archived): the bar shows it only with Elsewhere picked, as the quick panel does.
    pub hidden: bool,
    pub detail: Option<String>,
    /// When its status began (its last activity when that isn't known), for its age.
    pub since: i64,
    pub open_target: String,
    /// The lane's own entry for `open_target`, when it lists one: lanes list their first few
    /// sessions' targets only.
    pub target: Option<BarTarget>,
    /// The terminal app it runs in (`Session::terminal`), for its words where `target` is None.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub terminal: Option<String>,
    /// When it's back, while it's snoozed.
    pub snoozed_until: Option<i64>,
    /// Its snooze is until its account has room (`Session::snoozed_for_room`), `snoozed_until`
    /// the latest.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub snoozed_for_room: bool,
    /// What wakes the snooze early before `snoozed_until`, when snoozed until an event.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub snoozed_wake: Option<crate::model::SnoozeWake>,
    /// Quieted: its turns don't wait on you (`board::apply_quiet`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub quiet: bool,
    /// Ahead of the rest of what waits on you (`Session::raised`): first in its group, and in the
    /// notch's queue.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub raised: Option<crate::model::Raised>,
    /// It paged you, and you haven't taken it up since (`Session::paged`): with what needs you,
    /// its turn running or not.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub paged: Option<crate::model::Raised>,
    /// Its work is urgent (`Session::urgent`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub urgent: Option<crate::model::Raised>,
    /// It's Loud, or helps one that is (`Session::loud`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub loud: Option<crate::model::Raised>,
    /// Your turn only to be read, its work being finished (`Session::waits_finished`): last in
    /// its group, and in the notch's queue.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub finished: bool,
    /// Its turn is running and Codealong can stop it: its menu offers Stop.
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub stoppable: bool,
    /// Its emblem (`Session::emblem`), drawn on its pill beside its title.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub emblem: Option<crate::model::Emblem>,
    /// The device it's on, when that's another of yours: its key starts `@<short>:`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub device: Option<DeviceTag>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BarTarget {
    pub label: String,
    pub detail: Option<String>,
    pub disabled: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BarReview {
    pub key: String,
    pub number: u64,
    pub title: String,
    pub repo: String,
    /// `owner/name`, for asking GitHub about it.
    pub repo_slug: String,
    pub url: String,
    pub project: String,
    /// Who asked for your review, when GitHub says.
    pub requested_by: Option<String>,
    /// Since when it waits on you: the latest request to you, else the PR's last update. The
    /// queue in the notch and the quick panel keeps one you dealt with out until this moves on.
    pub since: i64,
    /// The PR's last update, which a card showing it refetches on.
    pub updated_at: i64,
    /// Codealong's agent approves the commit it's at (autoreview.rs `approved`): what's asked of
    /// you is a sign-off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub approves: bool,
    /// It goes ahead of the sessions that need you in the notch's queue (`PrItem::review_first`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub first: bool,
    /// It's yours, and waits on you to merge it rather than on your review
    /// (`PrItem::waits_on_merge`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub merge: bool,
}

/// The board's `TodoQueue`, on the day it says it is (one from before it did goes by the clock).
pub fn todo_queue(board: &Board) -> TodoQueue {
    let (due, ready) = todo_lists(board, due_day(&board.today).unwrap_or_else(crate::util::today_local));
    TodoQueue { due, ready }
}

/// Two that wait on you by when each began to: the longest wait first, or the latest first
/// (`[queue] newest_first`).
fn by_wait(a: i64, b: i64, newest: bool) -> std::cmp::Ordering {
    if newest { b.cmp(&a) } else { a.cmp(&b) }
}

/// The open PRs that wait on you, as the bar lists them (`BarFeed::reviews`).
///
/// The ones whose repo puts reviews first lead, as the queue goes to them (src/queue.ts
/// `byPlace`): the notch's count and the bar's pills open the first of each kind. PRs of yours
/// that wait on you to merge them are their own kind (`merges`, `PrItem::waits_on_merge`),
/// never first. Either kind is left out when `[queue]` leaves it out.
fn waiting_prs(board: &Board) -> Vec<BarReview> {
    let order = board.queue.kinds();
    let (reviews_on, merges_on) = (order.iter().any(|k| k == "reviews"), order.iter().any(|k| k == "merges"));
    let mut prs: Vec<_> = board.prs.iter().filter(|p| (reviews_on && p.waits_on_review()) || (merges_on && p.waits_on_merge() && !p.waits_on_review())).collect();
    let since = |p: &PrItem| p.waits_since();
    let first = |p: &PrItem| p.review_first && p.waits_on_review();
    let kind_rank = |p: &PrItem| {
        let kind = if p.waits_on_review() { "reviews" } else { "merges" };
        order.iter().position(|k| k == kind).unwrap_or(order.len())
    };
    prs.sort_by(|a, b| first(b).cmp(&first(a)).then(kind_rank(a).cmp(&kind_rank(b))).then(by_wait(since(a), since(b), board.queue.newest_first)).then_with(|| a.key.cmp(&b.key)));
    prs.into_iter()
        .map(|p| BarReview {
            key: p.key.clone(),
            number: p.number,
            title: p.title.clone(),
            repo: p.repo.clone(),
            repo_slug: p.repo_slug.clone(),
            url: p.url.clone(),
            project: p.project.clone(),
            // Whoever's question it waits on, over who asked GitHub for your review.
            requested_by: p.questions().next().map(crate::model::TeamAsk::asker).or_else(|| p.requested_by.clone()),
            since: since(p),
            updated_at: p.updated_at,
            approves: p.auto_review.as_ref().and_then(|a| a.approves.as_deref()).is_some_and(|a| p.head_oid.as_deref() == Some(a)),
            first: first(p),
            merge: !p.waits_on_review(),
        })
        .collect()
}

/// A row of what waits on you.
#[derive(Clone, Copy, Debug)]
pub enum Queued<'a> {
    Session(&'a BarItem),
    Review(&'a BarReview),
    Due(&'a BarTodo),
}

impl Queued<'_> {
    /// Its row's key in the windows (src/queue.ts `todoRowKey` for a todo's).
    pub fn key(&self) -> String {
        match self {
            Queued::Session(s) => s.key.clone(),
            Queued::Review(p) => p.key.clone(),
            Queued::Due(t) => format!("todo:{}", t.id),
        }
    }
}

/// What waits on you as one list, in the order the windows go through it (src/queue.ts `byPlace`): what
/// goes ahead of the rest first, then the reviews of repos that put them first, then a kind at a time
/// as `[queue] order` has them, each in the feed's own order. The todos ready to start aren't in it.
pub fn queued(feed: &BarFeed) -> Vec<Queued<'_>> {
    let sessions = |group: Group| feed.items.iter().filter(move |i| i.group == group && i.raised.is_none() && !i.hidden);
    let mut ahead: Vec<&BarItem> = feed.items.iter().filter(|i| matches!(i.group, Group::Needs | Group::Unread) && i.raised.is_some() && !i.hidden).collect();
    // Those that are equal there go by what they wait as, in your order, then as the feed has them.
    let kind = |i: &BarItem| feed.queue_order.iter().position(|k| k == if i.group == Group::Needs { "needs" } else { "unread" });
    ahead.sort_by(|a, b| crate::board::raised_order(a.raised.as_ref(), b.raised.as_ref()).then(kind(a).cmp(&kind(b))));
    let mut out: Vec<Queued> = ahead.into_iter().map(Queued::Session).collect();
    out.extend(feed.reviews.iter().filter(|r| r.first).map(Queued::Review));
    for kind in &feed.queue_order {
        match kind.as_str() {
            "needs" => out.extend(sessions(Group::Needs).map(Queued::Session)),
            "unread" => out.extend(sessions(Group::Unread).map(Queued::Session)),
            "reviews" => out.extend(feed.reviews.iter().filter(|r| !r.first && !r.merge).map(Queued::Review)),
            "merges" => out.extend(feed.reviews.iter().filter(|r| r.merge).map(Queued::Review)),
            "due" => out.extend(feed.due.iter().map(Queued::Due)),
            _ => {}
        }
    }
    out
}

/// The bar's feed, from the board and the worktrees of your other devices connected now. Status
/// times don't move while a status lasts, so ordering by them keeps pills in place while agents
/// work. Visitors, archived sessions and helpers that don't need you are left out, as on the board.
pub fn feed(shown: Shown) -> BarFeed {
    let board = shown.board;
    let there: Vec<_> = if board.devices.enabled && board.devices.in_bar { shown.connected().collect() } else { Vec::new() };
    let mut items: Vec<(i64, BarItem)> = Vec::new();
    let mut recent: Vec<(i64, BarItem)> = Vec::new();
    let mut snoozed: Vec<(i64, BarItem)> = Vec::new();
    for lane in board.lanes.iter().chain(there.iter().copied()) {
        for s in &lane.sessions {
            // A helper or a headless run is on the bar only while it needs you
            // (`Session::unattended`): its agent or script waits on it, not you.
            if s.visitor.is_some() || s.archived || s.unattended() {
                continue;
            }
            let waiting_helpers = s.waiting_on_helpers();
            let midturn = s.midturn_wait();
            let group = match group_of(s.status) {
                // A page or a bot's open question can wait on you while it works.
                _ if midturn.is_some() => Group::Needs,
                Some(Group::Working) => Group::Working,
                _ if s.snoozed_until.is_some() => Group::Snoozed,
                // Set aside, its side conversation is at work for it: with what's working, drawn
                // waiting, until that's done and it needs you again. Waiting for Jev's read of its
                // reply, it's with what's working for the moment that takes.
                _ if s.aside.is_some() || s.reading.is_some() => Group::Working,
                Some(g) => g,
                None if waiting_helpers => Group::Working,
                None if board.generated_at - s.started_at.unwrap_or(s.last_activity) <= RECENT_MS => Group::Recent,
                None => continue,
            };
            // A session that's hearing has a pill of its own for as long (`listenings`), which
            // stays put while its turns come and go every few seconds: it's among the others
            // only while it needs you, or is snoozed.
            if matches!(group, Group::Working | Group::Recent) && board.listenings.contains_key(&s.key) {
                continue;
            }
            let target = lane.targets.iter().find(|t| t.id == s.open_target).map(|t| BarTarget {
                label: t.label.clone(),
                detail: t.detail.clone(),
                disabled: t.disabled,
            });
            // One set aside has been waiting on its side conversation since you set it aside;
            // one waiting on reporting helpers since the earliest helper began.
            let at = midturn.or(s.aside).or_else(|| waiting_helpers.then(|| s.waiting_helpers.as_ref().map(|w| w.since)).flatten()).unwrap_or(s.status_since.unwrap_or(s.last_activity));
            let item = BarItem {
                key: s.key.clone(),
                group,
                status: if midturn.is_some() { Status::Needs } else if s.aside.is_some() || s.reading.is_some() || waiting_helpers { Status::Working } else { s.status },
                waiting: s.waits_in_background() || s.aside.is_some() || waiting_helpers,
                asks: s.asks,
                cut_off: s.cut_off,
                title: s.title.clone(),
                account: s.account.clone(),
                lane_id: lane.id.clone(),
                callsign: lane.callsign.clone(),
                project: lane.project.clone(),
                hidden: lane.hidden,
                detail: s.detail.clone(),
                since: at,
                open_target: s.open_target.clone(),
                target,
                terminal: s.terminal.clone(),
                snoozed_until: s.snoozed_until,
                snoozed_for_room: s.snoozed_for_room,
                snoozed_wake: s.snoozed_wake,
                quiet: s.quiet,
                raised: s.raised.clone(),
                paged: s.paged.clone(),
                urgent: s.urgent.clone(),
                loud: s.loud.clone(),
                finished: s.waits_finished(),
                stoppable: s.stoppable,
                emblem: s.emblem.clone(),
                device: lane.device.clone(),
            };
            match group {
                Group::Recent => recent.push((at, item)),
                Group::Snoozed => snoozed.push((s.snoozed_until.unwrap_or(at), item)),
                _ => items.push((at, item)),
            }
        }
    }
    // Each group is a queue, the longest first: a new one joins the end, where the group folds,
    // and can't push an old one down or out of sight. A turn that ended again after you answered
    // it goes behind the ones that waited longer, so working through them is first come, first
    // served. Only one moved to the top, that paged you, on urgent work or Loud goes ahead (`board::raised_order`), and the finished
    // turns that are only yours to read come after the rest of theirs (`Session::waits_finished`).
    // With `[queue] newest_first`, what waits on you is a stack instead, the latest first; Working
    // isn't gone through, so it stays as it is.
    let newest = board.queue.newest_first;
    items.sort_by(|(a_at, a), (b_at, b)| a.group.cmp(&b.group).then(crate::board::raised_order(a.raised.as_ref(), b.raised.as_ref())).then(a.finished.cmp(&b.finished)).then(by_wait(*a_at, *b_at, newest && a.group != Group::Working)).then_with(|| a.key.cmp(&b.key)));
    recent.sort_by(|(a_at, a), (b_at, b)| b_at.cmp(a_at).then_with(|| a.key.cmp(&b.key)));
    recent.truncate(RECENT_MAX);
    snoozed.sort_by(|(a_at, a), (b_at, b)| a_at.cmp(b_at).then_with(|| a.key.cmp(&b.key)));

    let mut devices: Vec<String> = there.iter().filter_map(|l| l.device.as_ref().map(|d| d.short.clone())).collect();
    devices.sort();
    devices.dedup();

    BarFeed {
        loading: board.loading,
        generated_at: board.generated_at,
        theme: board.theme,
        glass: board.glass,
        zoom: board.zoom,
        show_keys: board.show_keys,
        tools: board.tools,
        logo_status: board.logo_status.min(crate::board::logo_status(there.iter().copied(), &[])),
        perf_log: board.perf_log,
        terminal: board.apps.terminal.clone(),
        projects: board.projects.iter().map(|p| p.name.clone()).collect(),
        project_icons: board.projects.iter().filter_map(|p| Some((p.name.clone(), p.icon.clone()?))).collect(),
        items: items.into_iter().map(|(_, item)| item).collect(),
        recent: recent.into_iter().map(|(_, item)| item).collect(),
        snoozed: snoozed.into_iter().map(|(_, item)| item).collect(),
        reviews: waiting_prs(board),
        todos: board.todo_queue.ready.clone(),
        due: board.todo_queue.due.clone(),
        queue_order: board.queue.kinds(),
        queue_newest: newest,
        devices,
        // By when each began, so the one the bar names first stays the same one.
        listenings: {
            let mut listenings: Vec<BarListening> = board
                .listenings
                .iter()
                // A session on another Mac that hears with this one's ear (farear.rs) is on the bar
                // as hearing, whether or not the bar shows that Mac's sessions.
                .filter_map(|(key, l)| match (&l.starting, shown.session(key)) {
                    // Started ahead of its session, which is on its way: it's hearing all the same.
                    (Some(name), _) => Some(BarListening { key: String::new(), lane_id: String::new(), title: name.clone(), listening: l.clone() }),
                    (None, Some((lane, s))) => Some(BarListening { key: key.clone(), lane_id: lane.id.clone(), title: s.title.clone(), listening: l.clone() }),
                    (None, None) => None,
                })
                .collect();
            listenings.sort_by_key(|l| l.listening.started_at);
            listenings
        },
        meeting: board.meeting.clone(),
        meeting_soon: board.meeting_soon.clone(),
        voice: board.experimental.voice,
    }
}

/// The todos that wait on you, on `today` (days since 1970, here): open, awake, unassigned todos
/// (no session assigned: `todos::has_session`) due by `[queue] due_within` days from it, the most
/// overdue first and then in your order; and those ready to start but for those, in your order.
/// A snoozed todo is in neither until its time comes, nor one with a session assigned. A kind
/// `[queue]` leaves out has none: with `due` out, a todo due that's ready to start is among the
/// ready ones.
fn todo_lists(board: &Board, today: i64) -> (Vec<BarTodo>, Vec<BarTodo>) {
    let (due_on, ready_on) = (board.queue.waits("due"), board.queue.waits("ready"));
    if !due_on && !ready_on {
        return (Vec::new(), Vec::new());
    }
    let within = i64::from(board.queue.due_within.min(crate::config::DUE_WITHIN_MAX));
    let now = board.generated_at;
    let open = |t: &todos::Todo| t.archived_at.is_none() && t.snoozed_until.is_none_or(|at| at <= now);
    let day_of = |t: &todos::Todo| t.due.as_deref().and_then(due_day);
    let due_by = |t: &todos::Todo| due_on && t.status != todos::TodoStatus::Done && day_of(t).is_some_and(|d| d <= today + within);
    let mut due: Vec<BarTodo> = Vec::new();
    let mut ready: Vec<BarTodo> = Vec::new();
    for (i, t) in board.todos.iter().enumerate() {
        if !open(t) || todos::has_session(t) {
            continue;
        }
        let is_due = due_by(t);
        if !is_due && !(ready_on && todos::is_ready(t, &board.todos)) {
            continue;
        }
        if is_due {
            let day = day_of(t).unwrap_or(today);
            let (y, m, d) = crate::util::civil_from_days(day);
            due.push(BarTodo { since: crate::util::local_ms(y, m, d, 0, 0, 0, 0).unwrap_or(day * crate::util::DAY_MS), ..bar_todo(board, t, i) });
        } else {
            ready.push(bar_todo(board, t, i));
        }
    }
    due.sort_by_key(|t| (t.since, t.order));
    (due, ready)
}

/// A due date, `2026-10-03`, as days since 1970.
fn due_day(due: &str) -> Option<i64> {
    let mut parts = due.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    Some(crate::util::days_from_civil(y, m, d))
}

/// A todo on the bar, the `order`th in yours. Where it starts is the first linked worktree that's
/// on the board.
fn bar_todo(board: &Board, t: &todos::Todo, order: usize) -> BarTodo {
    let linked = t.worktrees.iter().find_map(|w| board.lanes.iter().find(|l| &l.id == w));
    BarTodo { id: t.id.clone(), title: t.title.clone(), project: t.project.clone(), callsign: linked.map(|l| l.callsign.clone()), due: t.due.clone(), since: t.created_at, order }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Lane, PrState, Session};

    const NOW: i64 = 1_790_200_000_000;

    fn session(key: &str, status: Status, since: i64) -> Session {
        Session { status, status_since: Some(since), last_activity: since, last_prompt_at: since, ..crate::fixtures::session(key) }
    }

    fn lane(id: &str, sessions: Vec<Session>, hidden: bool) -> Lane {
        Lane { hidden, ..crate::fixtures::lane(id, sessions) }
    }

    fn board(lanes: Vec<Lane>, prs: Vec<PrItem>) -> Board {
        Board { lanes, prs, ..Board::default() }
    }

    #[test]
    fn lists_what_needs_you_then_finished_turns_then_running_agents_each_the_longest_first() {
        let b = board(
            vec![
                lane("/a", vec![session("w1", Status::Working, NOW - 50), session("i1", Status::Idle, NOW), session("u1", Status::Unread, NOW - 10)], false),
                lane("/b", vec![session("n1", Status::Needs, NOW - 90), session("e1", Status::Error, NOW - 5), session("w2", Status::Working, NOW - 20), session("s1", Status::Stopped, NOW)], false),
                lane("/c", vec![session("u2", Status::Unread, NOW - 40), session("u3", Status::Unread, NOW)], false),
            ],
            vec![],
        );
        let got: Vec<(String, Group)> = feed(Shown::here(&b)).items.into_iter().map(|i| (i.key, i.group)).collect();
        let want = [("n1", Group::Needs), ("e1", Group::Needs), ("u2", Group::Unread), ("u1", Group::Unread), ("u3", Group::Unread), ("w1", Group::Working), ("w2", Group::Working)];
        assert_eq!(got, want.map(|(k, g)| (k.to_string(), g)));
    }

    #[test]
    fn a_working_bot_with_open_questions_waits_once_from_its_latest_ask() {
        let bot = crate::model::SessionBot { current: true, asked_at: Some(NOW - 20), ..Default::default() };
        let working = Session { bot: Some(bot), background: Some("Building".into()), ..session("bot", Status::Working, NOW - 50) };
        let mut b = board(vec![lane("/a", vec![working, session("first", Status::Needs, NOW - 30)], false)], vec![]);
        let f = feed(Shown::here(&b));
        assert_eq!(queued(&f).len(), 2);
        let i = &f.items[1];
        assert_eq!((i.key.as_str(), i.group, i.status, i.since), ("bot", Group::Needs, Status::Needs, NOW - 20));
        let s = &mut b.lanes[0].sessions[0];
        assert!(crate::changes::waits_on_user(s) && crate::automate::in_turn(s) && !s.waits_at_a_prompt());
        s.snoozed_until = Some(NOW + 60);
        assert!(!crate::changes::waits_on_user(s));
        assert_eq!(queued(&feed(Shown::here(&b))).len(), 1);
    }

    #[test]
    fn leaves_out_visitors_and_archived_sessions_and_marks_lanes_kept_out_of_sight() {
        let mut visitor = session("v", Status::Working, NOW);
        visitor.visitor = Some("worked here".into());
        let mut archived = session("x", Status::Unread, NOW);
        archived.archived = true;
        let mut elsewhere = lane("/elsewhere", vec![session("h", Status::Working, NOW - 1)], true);
        elsewhere.project = "Elsewhere".into();
        let b = board(vec![lane("/a", vec![visitor, archived], false), elsewhere, lane("/b", vec![session("ok", Status::Working, NOW)], false)], vec![]);
        let got: Vec<(String, String, bool)> = feed(Shown::here(&b)).items.into_iter().map(|i| (i.key, i.project, i.hidden)).collect();
        assert_eq!(got, vec![("h".to_string(), "Elsewhere".to_string(), true), ("ok".to_string(), "P".to_string(), false)]);
    }

    #[test]
    fn names_the_sessions_that_listen_the_first_to_begin_first() {
        use crate::listen::{Glance, Role};
        let mut b = board(vec![lane("/a", vec![session("coach", Status::Idle, NOW - 20), session("notes", Status::Idle, NOW - 10)], false)], vec![]);
        assert!(feed(Shown::here(&b)).listenings.is_empty());
        assert_eq!(feed(Shown::here(&b)).recent.len(), 2);
        b.listenings.insert("notes".into(), Glance { id: "n".into(), started_at: NOW - 900, ..Glance::default() });
        b.listenings.insert("coach".into(), Glance { id: "c".into(), started_at: NOW - 300, role: Role::Coach, cue: Some("Ask when they renew.".into()), cue_at: NOW - 5, ..Glance::default() });
        // One whose session the board has no more isn't named.
        b.listenings.insert("gone".into(), Glance::default());
        let f = feed(Shown::here(&b));
        let got: Vec<(&str, &str, Option<&str>)> = f.listenings.iter().map(|l| (l.key.as_str(), l.title.as_str(), l.listening.cue.as_deref())).collect();
        assert_eq!(got, vec![("notes", "Title notes", None), ("coach", "Title coach", Some("Ask when they renew."))]);
        // As the bar's page reads it: the glance's own fields beside the session's.
        let sent = serde_json::to_value(&f.listenings[1]).unwrap();
        assert_eq!((sent["key"].as_str(), sent["role"].as_str(), sent["cue"].as_str(), sent["cueAt"].as_i64()), (Some("coach"), Some("coach"), Some("Ask when they renew."), Some(NOW - 5)));
        // With where its session is, to show it there.
        assert_eq!(sent["laneId"].as_str(), Some(b.lanes[0].id.as_str()));
        // One started ahead of its session hears with none yet: named for its meeting, the last
        // to begin last, with no session or worktree to show.
        b.listenings.insert(String::new(), Glance { id: "s".into(), started_at: NOW - 3, starting: Some("Standup".into()), ..Glance::default() });
        let ahead = feed(Shown::here(&b)).listenings;
        assert_eq!(ahead.iter().map(|l| (l.key.as_str(), l.lane_id.as_str(), l.title.as_str())).collect::<Vec<_>>(), vec![("notes", b.lanes[0].id.as_str(), "Title notes"), ("coach", b.lanes[0].id.as_str(), "Title coach"), ("", "", "Standup")]);
        assert_eq!(serde_json::to_value(&ahead[2]).unwrap()["starting"].as_str(), Some("Standup"));
        // One that's hearing has that pill for its own: it isn't among the recent ones too, nor
        // the working ones as its turns come and go, but it is while it needs you.
        assert!(f.recent.is_empty() && f.items.is_empty());
        let mut b = board(vec![lane("/a", vec![session("busy", Status::Working, NOW - 20), session("asks", Status::Needs, NOW - 10), session("other", Status::Working, NOW - 5)], false)], vec![]);
        b.listenings.insert("busy".into(), Glance::default());
        b.listenings.insert("asks".into(), Glance::default());
        let f = feed(Shown::here(&b));
        assert_eq!(f.items.iter().map(|i| i.key.as_str()).collect::<Vec<_>>(), vec!["asks", "other"]);
        assert_eq!(f.listenings.len(), 2);
        // The meeting on offer is the board's, as it is.
        assert_eq!(f.meeting, None);
        b.meeting = Some(crate::meetings::Offer { meeting: crate::ear::Meeting { id: "e".into(), title: "Renewal call".into(), start: NOW, end: NOW + 1_800_000, ..Default::default() }, taking: false });
        let sent = serde_json::to_value(feed(Shown::here(&b))).unwrap();
        assert_eq!((sent["meeting"]["id"].as_str(), sent["meeting"]["title"].as_str(), sent["meeting"].get("taking")), (Some("e"), Some("Renewal call"), None));
        // So is the one counted down to.
        assert!(sent.get("meetingSoon").is_none());
        b.meeting_soon = Some(crate::ear::Meeting { id: "n".into(), title: "Standup".into(), start: NOW + 240_000, end: NOW + 1_140_000, ..Default::default() });
        let sent = serde_json::to_value(feed(Shown::here(&b))).unwrap();
        assert_eq!((sent["meetingSoon"]["id"].as_str(), sent["meetingSoon"]["start"].as_i64()), (Some("n"), Some(NOW + 240_000)));
    }

    #[test]
    fn lists_a_helper_only_while_it_needs_you() {
        let helper = |key: &str, status: Status| Session { helper: Some(crate::model::Helper { parent: Some("parent".into()), pr: None, report: false, yours: false }), ..session(key, status, NOW - 10) };
        let b = board(vec![lane("/a", vec![session("parent", Status::Working, NOW - 20), helper("busy", Status::Working), helper("done", Status::Idle), helper("asks", Status::Needs), helper("failed", Status::Error)], false)], vec![]);
        let f = feed(Shown::here(&b));
        let got: Vec<(String, Group)> = f.items.into_iter().map(|i| (i.key, i.group)).collect();
        assert_eq!(got, vec![("asks".to_string(), Group::Needs), ("failed".to_string(), Group::Needs), ("parent".to_string(), Group::Working)]);
        // Nor among the last day's sessions.
        assert!(f.recent.iter().all(|i| i.key != "done"));
    }

    #[test]
    fn one_moved_to_the_top_goes_first_in_its_group() {
        let raised = Session { raised: Some(crate::model::Raised { at: NOW, ..Default::default() }), ..session("late", Status::Unread, NOW - 10) };
        let b = board(vec![lane("/a", vec![session("early", Status::Unread, NOW - 50), raised, session("needs", Status::Needs, NOW - 5)], false)], vec![]);
        let got: Vec<(String, Group)> = feed(Shown::here(&b)).items.into_iter().map(|i| (i.key, i.group)).collect();
        assert_eq!(got, vec![("needs".to_string(), Group::Needs), ("late".to_string(), Group::Unread), ("early".to_string(), Group::Unread)]);
    }

    #[test]
    fn a_finished_turn_comes_after_the_turns_that_want_something() {
        let finished = Some(crate::model::Finished { sure: true, why: vec!["#12 merged".into()] });
        // It has waited longest, but it's only yours to read; one you've seen isn't on the bar
        // for being finished, and one moved to the top still goes first.
        let done = Session { finished: finished.clone(), ..session("done", Status::Unread, NOW - 90) };
        let top = Session { finished: finished.clone(), raised: Some(crate::model::Raised { at: NOW, ..Default::default() }), ..session("top", Status::Unread, NOW - 20) };
        let b = board(vec![lane("/a", vec![done, session("open", Status::Unread, NOW - 50), session("late", Status::Unread, NOW - 10), top], false)], vec![]);
        let got: Vec<(String, bool)> = feed(Shown::here(&b)).items.into_iter().map(|i| (i.key, i.finished)).collect();
        assert_eq!(got, vec![("top".to_string(), true), ("open".to_string(), false), ("late".to_string(), false), ("done".to_string(), true)]);
        let working = Session { finished, ..session("working", Status::Working, NOW - 90) };
        let b = board(vec![lane("/a", vec![working], false)], vec![]);
        assert!(!feed(Shown::here(&b)).items[0].finished, "only a turn that's yours to read");
    }

    #[test]
    fn lists_the_rest_of_the_last_days_sessions_apart_newest_status_first() {
        const HOUR: i64 = 60 * 60 * 1000;
        let started = |key: &str, status: Status, since: i64, at: Option<i64>| {
            let mut s = session(key, status, since);
            s.started_at = at;
            s
        };
        let mut b = board(
            vec![lane(
                "/a",
                vec![
                    started("old", Status::Idle, NOW - HOUR, Some(NOW - 30 * HOUR)),
                    started("i1", Status::Idle, NOW - 3 * HOUR, Some(NOW - 5 * HOUR)),
                    started("s1", Status::Stopped, NOW - HOUR, Some(NOW - 2 * HOUR)),
                    started("w", Status::Working, NOW, Some(NOW - HOUR)),
                    started("guess", Status::Idle, NOW - 2 * HOUR, None),
                    started("stale", Status::Idle, NOW - 25 * HOUR, None),
                ],
                false,
            )],
            vec![],
        );
        b.generated_at = NOW;
        let f = feed(Shown::here(&b));
        assert_eq!(f.items.iter().map(|i| i.key.as_str()).collect::<Vec<_>>(), vec!["w"]);
        let got: Vec<(&str, Group)> = f.recent.iter().map(|i| (i.key.as_str(), i.group)).collect();
        assert_eq!(got, vec![("s1", Group::Recent), ("guess", Group::Recent), ("i1", Group::Recent)]);
    }

    #[test]
    fn lists_snoozed_sessions_apart_soonest_back_first_unless_they_run() {
        let snoozed = |key: &str, status: Status, until: i64| {
            let mut s = session(key, status, NOW - 10);
            s.snoozed_until = Some(until);
            s
        };
        let mut b = board(
            vec![lane(
                "/a",
                vec![
                    snoozed("later", Status::Needs, NOW + 3_000),
                    snoozed("soon", Status::Unread, NOW + 1_000),
                    snoozed("idle", Status::Idle, NOW + 2_000),
                    snoozed("busy", Status::Working, NOW + 1_000),
                    session("n", Status::Needs, NOW),
                ],
                false,
            )],
            vec![],
        );
        b.generated_at = NOW;
        let f = feed(Shown::here(&b));
        let got: Vec<(&str, Group, Option<i64>)> = f.items.iter().map(|i| (i.key.as_str(), i.group, i.snoozed_until)).collect();
        assert_eq!(got, vec![("n", Group::Needs, None), ("busy", Group::Working, Some(NOW + 1_000))]);
        let got: Vec<(&str, Group)> = f.snoozed.iter().map(|i| (i.key.as_str(), i.group)).collect();
        assert_eq!(got, vec![("soon", Group::Snoozed), ("idle", Group::Snoozed), ("later", Group::Snoozed)]);
        assert!(f.recent.is_empty());
    }

    #[test]
    fn lists_a_session_set_aside_with_what_works_drawn_waiting_since_it_was_set_aside() {
        let mut aside = session("aside", Status::Needs, NOW - 600_000);
        aside.aside = Some(NOW - 60_000);
        let mut b = board(vec![lane("/a", vec![aside, session("n", Status::Needs, NOW)], false)], vec![]);
        b.generated_at = NOW;
        let f = feed(Shown::here(&b));
        let got: Vec<(&str, Group, Status, bool, i64)> = f.items.iter().map(|i| (i.key.as_str(), i.group, i.status, i.waiting, i.since)).collect();
        assert_eq!(got, vec![("n", Group::Needs, Status::Needs, false, NOW), ("aside", Group::Working, Status::Working, true, NOW - 60_000)]);
    }

    /// A turn that just ended, waiting a moment for Jev's read of its reply, is with what's working
    /// and off the mark meanwhile, drawn working: not on Your turn first and on Needs you after.
    #[test]
    fn lists_a_turn_waiting_for_its_read_with_what_works() {
        let mut reading = session("reading", Status::Unread, NOW - 2_000);
        reading.reading = Some(NOW - 1_500);
        let mut b = board(vec![lane("/a", vec![reading, session("u", Status::Unread, NOW)], false)], vec![]);
        b.generated_at = NOW;
        let f = feed(Shown::here(&b));
        let got: Vec<(&str, Group, Status, bool)> = f.items.iter().map(|i| (i.key.as_str(), i.group, i.status, i.waiting)).collect();
        assert_eq!(got, vec![("u", Group::Unread, Status::Unread, false), ("reading", Group::Working, Status::Working, false)]);
        let lanes = &b.lanes;
        assert_eq!(crate::board::logo_status_with(lanes, &[], true, true), LogoStatus::Unread);
        assert_eq!(crate::board::logo_status_with(&[lane("/a", lanes[0].sessions[..1].to_vec(), false)], &[], true, true), LogoStatus::Working);
    }

    /// A worktree of another device's, as peers.rs hands it to the windows.
    fn there(short: &str, online: bool, sessions: Vec<Session>) -> Lane {
        let tag = DeviceTag { name: format!("Mac {short}"), short: short.into(), color: "teal".into(), online, last_seen: None };
        Lane { device: Some(tag), ..lane(&format!("@{short}:/a"), sessions, false) }
    }

    #[test]
    fn lists_the_sessions_of_your_other_devices_connected_now_unless_turned_off() {
        let mut b = board(vec![lane("/a", vec![session("w", Status::Working, NOW - 10)], false)], vec![]);
        b.devices.enabled = true;
        b.logo_status = LogoStatus::Working;
        let mut elsewhere = crate::shown::Elsewhere::default();
        elsewhere.on_devices(&[there("abc", true, vec![session("@abc:n", Status::Needs, NOW - 20), session("@abc:i", Status::Idle, NOW)]), there("def", false, vec![session("@def:u", Status::Unread, NOW - 30)])]);
        let got = feed(elsewhere.beside(&b));
        let items: Vec<(&str, Option<&str>)> = got.items.iter().map(|i| (i.key.as_str(), i.device.as_ref().map(|d| d.name.as_str()))).collect();
        assert_eq!(items, vec![("@abc:n", Some("Mac abc")), ("w", None)], "an away device's aren't listed");
        assert_eq!(got.devices, vec!["abc"]);
        // The mark says what waits on you there too.
        assert_eq!(got.logo_status, LogoStatus::Needs);

        // Turned off, or with devices off, only this device's.
        b.devices.in_bar = false;
        let off = feed(elsewhere.beside(&b));
        assert_eq!(off.items.iter().map(|i| i.key.as_str()).collect::<Vec<_>>(), vec!["w"]);
        assert!(off.devices.is_empty());
        assert_eq!(off.logo_status, LogoStatus::Working);
        b.devices = crate::config::DevicesCfg { enabled: false, ..Default::default() };
        assert_eq!(feed(elsewhere.beside(&b)).items.len(), 1);
        // A session there that hears with this Mac's ear (farear.rs) is hearing here, in the
        // recording light, whether or not the bar lists that Mac's sessions.
        b.listenings.insert("@abc:i".into(), crate::listen::Glance { id: "l".into(), started_at: NOW - 60, ..Default::default() });
        let hearing: Vec<(String, String)> = feed(elsewhere.beside(&b)).listenings.into_iter().map(|l| (l.key, l.lane_id)).collect();
        assert_eq!(hearing, vec![("@abc:i".to_string(), "@abc:/a".to_string())]);
    }

    #[test]
    fn names_the_projects_in_your_order_for_the_bars_menu() {
        let b = Board {
            projects: serde_json::from_value(serde_json::json!([
                { "name": "Spruce", "lanes": 3, "repos": [] },
                { "name": "Spur", "lanes": 1, "repos": [] },
                { "name": "Elsewhere", "lanes": 2, "repos": [] }
            ]))
            .expect("projects"),
            ..Board::default()
        };
        assert_eq!(feed(Shown::here(&b)).projects, vec!["Spruce", "Spur", "Elsewhere"]);
    }

    #[test]
    fn lists_the_todos_due_the_most_overdue_first_and_leaves_them_out_of_the_ready_ones() {
        let todo = |id: &str, extra: serde_json::Value| -> todos::Todo {
            let mut v = serde_json::json!({ "id": id, "project": "P", "title": format!("Todo {id}") });
            v.as_object_mut().expect("an object").extend(extra.as_object().expect("an object").clone());
            serde_json::from_value(v).expect("a todo")
        };
        let running = Session { live: true, ..session("s1", Status::Working, NOW) };
        let stopped = Session { live: false, ..session("s2", Status::Idle, NOW) };
        let open = Session { live: true, ..session("s3", Status::Idle, NOW) };
        let unseen = Session { live: false, ..session("s4", Status::Unread, NOW) };
        let napping = Session { live: true, snoozed_until: Some(NOW + 60_000), ..session("s5", Status::Unread, NOW) };
        let archived = Session { archived: true, ..session("s6", Status::Idle, NOW) };
        let mut b = board(vec![lane("/a", vec![running, stopped, open, unseen, napping, archived], false)], vec![]);
        b.generated_at = NOW;
        b.todos = vec![
            // Any todo with an assigned session (linked, primary or pending) stays out of the
            // queue, whatever that session's status is.
            todo("at-work", serde_json::json!({ "due": "2026-11-17", "status": "in-progress", "sessions": ["s1"] })),
            todo("left-off", serde_json::json!({ "due": "2026-11-16", "status": "in-progress", "sessions": ["s2"] })),
            todo("idle", serde_json::json!({ "due": "2026-11-16", "status": "in-progress", "sessions": ["s3"] })),
            todo("launching", serde_json::json!({ "due": "2026-11-15", "pending": [{ "lane": "/a", "harness": "claude", "account": "claude", "at": NOW }] })),
            todo("rerun", serde_json::json!({ "sessions": ["s2"] })),
            todo("unseen", serde_json::json!({ "due": "2026-11-14", "status": "in-progress", "sessions": ["s4"] })),
            todo("just-started", serde_json::json!({ "due": "2026-11-14", "status": "in-progress", "primary": { "session": "s9", "since": NOW - 1000 } })),
            todo("nap", serde_json::json!({ "due": "2026-11-16", "status": "in-progress", "sessions": ["s5"] })),
            todo("gone-session", serde_json::json!({ "due": "2026-11-14", "status": "in-progress", "sessions": ["s8"] })),
            todo("archived-session", serde_json::json!({ "due": "2026-11-13", "status": "in-progress", "sessions": ["s6"] })),
            todo("today", serde_json::json!({ "due": "2026-11-18" })),
            todo("later", serde_json::json!({ "due": "2026-11-19" })),
            todo("overdue", serde_json::json!({ "due": "2026-11-10", "status": "in-progress" })),
            todo("done", serde_json::json!({ "due": "2026-11-01", "status": "done" })),
            todo("snoozed", serde_json::json!({ "due": "2026-11-17", "snoozedUntil": NOW + 60_000 })),
            todo("woke", serde_json::json!({ "due": "2026-11-17", "snoozedUntil": NOW - 60_000 })),
            todo("plain", serde_json::json!({})),
            todo("napping", serde_json::json!({ "snoozedUntil": NOW + 60_000 })),
        ];
        let (due, ready) = todo_lists(&b, crate::util::days_from_civil(2026, 11, 18));
        let ids = |l: &[BarTodo]| l.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        // Due today and before, open, awake and unassigned: the longest overdue first, an
        // unassigned in-progress one too.
        assert_eq!(ids(&due), vec!["overdue", "woke", "today"]);
        // By their day, and the same day in your order.
        assert!(due.windows(2).all(|w| (w[0].since, w[0].order) < (w[1].since, w[1].order)), "{due:?}");
        // Ready but for the due ones, the snoozed one and any with a session, in your order.
        assert_eq!(ids(&ready), vec!["later", "plain"]);
        assert_eq!(ready.iter().map(|t| t.order).collect::<Vec<_>>(), vec![11, 16]);
        // The feed takes them from the board, which goes by the day it says it is.
        let fed = |b: &mut Board| {
            b.todo_queue = todo_queue(b);
            feed(Shown::here(b))
        };
        b.today = "2026-11-19".into();
        assert_eq!(ids(&fed(&mut b).due), vec!["overdue", "woke", "today", "later"]);
        // `[queue] due_within` brings one in that many days ahead of its day.
        b.today = "2026-11-18".into();
        b.queue.due_within = 1;
        assert_eq!(ids(&fed(&mut b).due), vec!["overdue", "woke", "today", "later"]);
        // With due ones left out, one that's ready to start is among the ready ones, in your order.
        b.queue.order = vec!["needs".into(), "reviews".into(), "unread".into(), "ready".into()];
        let f = fed(&mut b);
        assert!(f.due.is_empty(), "{:?}", f.due);
        assert_eq!(ids(&f.todos), vec!["today", "later", "woke", "plain"]);
        // With ready ones left out, only the due ones wait.
        b.queue.order = vec!["needs".into(), "due".into(), "unread".into()];
        let f = fed(&mut b);
        assert!(f.todos.is_empty(), "{:?}", f.todos);
        assert_eq!(ids(&f.due), vec!["overdue", "woke", "today", "later"]);
    }

    #[test]
    fn lists_todos_ready_to_start_in_your_order_with_where_they_start() {
        let todo = |id: &str, extra: serde_json::Value| -> todos::Todo {
            let mut v = serde_json::json!({ "id": id, "project": "P", "title": format!("Todo {id}") });
            v.as_object_mut().expect("an object").extend(extra.as_object().expect("an object").clone());
            serde_json::from_value(v).expect("a todo")
        };
        let mut b = board(
            vec![lane("/a", vec![session("s1", Status::Idle, NOW - 10), session("s2", Status::Idle, NOW)], false), lane("/b", vec![session("s3", Status::Idle, NOW - 5)], false)],
            vec![],
        );
        b.todos = vec![
            todo("linked", serde_json::json!({ "worktrees": ["/gone", "/b"] })),
            todo("assigned", serde_json::json!({ "worktrees": ["/b"], "sessions": ["s2"] })),
            todo("started", serde_json::json!({ "status": "in-progress", "sessions": ["s1"] })),
            todo("waiting", serde_json::json!({ "waiting": { "note": "design", "since": NOW } })),
            todo("blocked", serde_json::json!({ "dependsOn": ["open"] })),
            todo("open", serde_json::json!({ "project": "" })),
            todo("finished", serde_json::json!({ "status": "done" })),
            todo("unblocked", serde_json::json!({ "dependsOn": ["finished"] })),
            todo("pending", serde_json::json!({ "pending": [{ "lane": "/a", "harness": "claude", "account": "claude", "at": NOW }] })),
            todo("primary", serde_json::json!({ "primary": { "session": "s1", "since": 0 } })),
        ];
        b.todo_queue = todo_queue(&b);
        let got: Vec<(String, String, Option<String>)> = feed(Shown::here(&b)).todos.into_iter().map(|t| (t.id, t.project, t.callsign)).collect();
        assert_eq!(
            got,
            vec![
                // The first linked worktree that's on the board.
                ("linked".to_string(), "P".to_string(), Some("b".to_string())),
                ("open".to_string(), String::new(), None),
                ("unblocked".to_string(), "P".to_string(), None),
            ]
        );
    }

    #[test]
    fn keeps_pills_in_place_while_a_status_lasts() {
        let mut a = session("a", Status::Working, NOW - 100);
        a.last_activity = NOW;
        let c = session("c", Status::Working, NOW - 50);
        let got: Vec<String> = feed(Shown::here(&board(vec![lane("/a", vec![a, c], false)], vec![]))).items.into_iter().map(|i| i.key).collect();
        assert_eq!(got, vec!["a".to_string(), "c".to_string()]);
    }

    #[test]
    fn idle_session_waiting_on_helpers_appears_in_working_as_waiting() {
        let mut coord = session("coord", Status::Idle, NOW - 200);
        coord.waiting_helpers = Some(crate::model::WaitingHelpers { working: 2, waiting: 0, since: NOW - 60 });
        let mut snoozed = session("snoozed", Status::Idle, NOW - 200);
        snoozed.snoozed_until = Some(NOW + 60_000);
        snoozed.waiting_helpers = Some(crate::model::WaitingHelpers { working: 1, waiting: 0, since: NOW - 50 });
        let f = feed(Shown::here(&board(vec![lane("/a", vec![coord, snoozed], false)], vec![])));
        let c = f.items.iter().find(|i| i.key == "coord").expect("coord pill");
        assert_eq!((c.group, c.status, c.waiting, c.since), (Group::Working, Status::Working, true, NOW - 60));
        assert!(f.items.iter().all(|i| i.key != "snoozed"));
        let s = f.snoozed.iter().find(|i| i.key == "snoozed").expect("snoozed pill");
        assert_eq!((s.group, s.waiting), (Group::Snoozed, false));
        // The Dock / menu bar mark agrees with the floating bar when only a waiting parent and its
        // unattended working helper are present (and stays idle when the parent is snoozed).
        let mut parent = session("parent", Status::Idle, NOW - 200);
        parent.waiting_helpers = Some(crate::model::WaitingHelpers { working: 1, waiting: 0, since: NOW - 60 });
        let mut kid = session("kid", Status::Working, NOW - 60);
        kid.helper = Some(crate::model::Helper { parent: Some(parent.key.clone()), pr: None, report: true, yours: false });
        let active_lane = lane("/a", vec![parent.clone(), kid.clone()], false);
        assert_eq!(crate::board::logo_status([&active_lane], &[]), crate::model::LogoStatus::Working);
        parent.snoozed_until = Some(NOW + 60_000);
        let snoozed_lane = lane("/a", vec![parent, kid], false);
        assert_eq!(crate::board::logo_status([&snoozed_lane], &[]), crate::model::LogoStatus::Idle);
    }

    #[test]
    fn carries_the_lanes_entry_for_how_a_session_opens() {
        let mut l = lane("/a", vec![session("s", Status::Needs, NOW)], false);
        l.targets = serde_json::from_value(serde_json::json!([
            { "id": "s|s|focus", "icon": "terminal", "label": "Respond in Ghostty", "detail": null, "kbd": null, "disabled": false, "group": "session" },
            { "id": "l|editor", "icon": "code", "label": "Open in Cursor", "detail": null, "kbd": null, "disabled": false, "group": "lane" }
        ]))
        .expect("targets");
        let item = &feed(Shown::here(&board(vec![l], vec![]))).items[0];
        assert_eq!((item.lane_id.as_str(), item.callsign.as_str(), item.open_target.as_str()), ("/a", "a", "s|s|focus"));
        assert_eq!(item.target.as_ref().map(|t| t.label.as_str()), Some("Respond in Ghostty"));
    }

    #[test]
    fn with_newest_first_what_waits_on_you_is_the_latest_first_and_working_as_it_was() {
        let pr = |n: u64, requested_at: i64| -> PrItem {
            serde_json::from_value(serde_json::json!({
                "key": format!("o/r#{n}"), "repoSlug": "o/r", "repo": "r", "project": "P", "number": n, "title": format!("PR {n}"),
                "url": "", "state": "open", "author": "ana", "mine": false, "reviewRequested": true, "requestedAt": requested_at, "head": "h", "base": null,
                "checks": { "passed": 0, "failed": 0, "pending": 0, "skipped": 0, "failing": [] }, "merge": "clean",
                "additions": 0, "deletions": 0, "changedFiles": 0, "createdAt": 0, "updatedAt": 50,
                "mergedAt": null, "closedAt": null, "lanes": [], "sessions": []
            }))
            .expect("a PR")
        };
        let raised = Session { raised: Some(crate::model::Raised { at: NOW, ..Default::default() }), ..session("up", Status::Unread, NOW - 90) };
        let sessions = vec![session("n1", Status::Needs, NOW - 50), session("n2", Status::Needs, NOW - 5), session("u1", Status::Unread, NOW - 40), session("u2", Status::Unread, NOW - 10), raised, session("w1", Status::Working, NOW - 30), session("w2", Status::Working, NOW - 20)];
        let first = PrItem { review_first: true, ..pr(3, 1) };
        let mut b = board(vec![lane("/a", sessions, false)], vec![pr(1, 10), pr(2, 20), first]);
        let got = |b: &Board| {
            let f = feed(Shown::here(b));
            (f.items.iter().map(|i| i.key.clone()).collect::<Vec<_>>(), f.reviews.iter().map(|r| r.number).collect::<Vec<_>>(), f.queue_newest)
        };
        assert_eq!(got(&b), (["n1", "n2", "up", "u1", "u2", "w1", "w2"].map(String::from).to_vec(), vec![3, 1, 2], false));
        b.queue.newest_first = true;
        assert_eq!(got(&b), (["n2", "n1", "up", "u2", "u1", "w1", "w2"].map(String::from).to_vec(), vec![3, 2, 1], true));
        assert_eq!(serde_json::to_value(feed(Shown::here(&b))).unwrap()["queueNewest"], serde_json::json!(true));
    }

    #[test]
    fn keeps_open_prs_that_ask_for_your_review_the_longest_wait_first_unless_snoozed() {
        let pr = |n: u64, requested: bool, state: PrState, updated: i64| -> PrItem {
            serde_json::from_value(serde_json::json!({
                "key": format!("o/r#{n}"), "repoSlug": "o/r", "repo": "r", "project": "P", "number": n, "title": format!("PR {n}"),
                "url": "", "state": state, "author": null, "mine": false, "reviewRequested": requested, "requestedBy": if n == 1 { Some("ana") } else { None }, "head": "h", "base": null,
                "checks": { "passed": 0, "failed": 0, "pending": 0, "skipped": 0, "failing": [] }, "merge": "clean",
                "additions": 0, "deletions": 0, "changedFiles": 0, "createdAt": 0, "updatedAt": updated,
                "mergedAt": null, "closedAt": null, "lanes": [], "sessions": []
            }))
            .expect("a PR")
        };
        // One you snoozed is off the bar until its time.
        let snoozed = PrItem { snoozed_until: Some(NOW + 1_000), ..pr(5, true, PrState::Open, 5) };
        let b = board(vec![], vec![pr(1, true, PrState::Open, 1), pr(2, true, PrState::Merged, 3), pr(3, false, PrState::Open, 4), pr(4, true, PrState::Draft, 2), snoozed]);
        let got: Vec<(u64, String, Option<String>)> = feed(Shown::here(&b)).reviews.into_iter().map(|r| (r.number, r.project, r.requested_by)).collect();
        assert_eq!(got, vec![(1, "P".to_string(), Some("ana".to_string())), (4, "P".to_string(), None)]);
        // A PR of yours that waits on you to merge it is its own kind, after reviews by default
        // and never first though its repo puts reviews first; snoozed, it's off the bar too.
        let merge = |n: u64, updated: i64| PrItem { mine: true, waits_to_merge: true, review_first: true, ..pr(n, false, PrState::Approved, updated) };
        let b = board(vec![], vec![pr(1, true, PrState::Open, 1), merge(6, 0), PrItem { snoozed_until: Some(NOW + 1_000), ..merge(7, 0) }]);
        let got: Vec<(u64, bool, bool)> = feed(Shown::here(&b)).reviews.into_iter().map(|r| (r.number, r.merge, r.first)).collect();
        assert_eq!(got, vec![(1, false, false), (6, true, false)]);
        // Put before reviews in `[queue]`, merges lead; either kind left out leaves only the other.
        let mut merges_first = b.clone();
        merges_first.queue.order = vec!["needs".into(), "merges".into(), "reviews".into(), "unread".into()];
        let got: Vec<(u64, bool)> = feed(Shown::here(&merges_first)).reviews.into_iter().map(|r| (r.number, r.merge)).collect();
        assert_eq!(got, vec![(6, true), (1, false)]);
        let mut only_merges = b.clone();
        only_merges.queue.order = vec!["needs".into(), "merges".into(), "unread".into()];
        let got: Vec<(u64, bool)> = feed(Shown::here(&only_merges)).reviews.into_iter().map(|r| (r.number, r.merge)).collect();
        assert_eq!(got, vec![(6, true)]);
        let mut only_reviews = b;
        only_reviews.queue.order = vec!["needs".into(), "reviews".into(), "unread".into()];
        let got: Vec<(u64, bool)> = feed(Shown::here(&only_reviews)).reviews.into_iter().map(|r| (r.number, r.merge)).collect();
        assert_eq!(got, vec![(1, false)]);
    }

    #[test]
    fn a_review_waits_since_its_request_else_the_prs_last_update() {
        let pr = |n: u64, requested_at: Option<i64>| -> PrItem {
            serde_json::from_value(serde_json::json!({
                "key": format!("o/r#{n}"), "repoSlug": "o/r", "repo": "r", "project": "P", "number": n, "title": format!("PR {n}"),
                "url": format!("https://github.com/o/r/pull/{n}"), "state": "open", "author": "ana", "mine": false, "reviewRequested": true, "requestedAt": requested_at, "head": "h", "base": null,
                "checks": { "passed": 0, "failed": 0, "pending": 0, "skipped": 0, "failing": [] }, "merge": "clean",
                "additions": 0, "deletions": 0, "changedFiles": 0, "createdAt": 0, "updatedAt": 50,
                "mergedAt": null, "closedAt": null, "lanes": [], "sessions": []
            }))
            .expect("a PR")
        };
        // The one asked for first waits first, whichever was updated last.
        let b = board(vec![], vec![pr(2, None), pr(1, Some(20))]);
        let got: Vec<(u64, i64, i64, String, String)> = feed(Shown::here(&b)).reviews.into_iter().map(|r| (r.number, r.since, r.updated_at, r.repo_slug, r.url)).collect();
        assert_eq!(got, vec![(1, 20, 50, "o/r".into(), "https://github.com/o/r/pull/1".into()), (2, 50, 50, "o/r".into(), "https://github.com/o/r/pull/2".into())]);
        // A teammate's agent's question has the PR wait since it was asked, by whom, though GitHub
        // asks nobody and an agent of yours is still reviewing it.
        let ask = crate::model::TeamAsk { id: "q".into(), project: "P".into(), from: "Sam".into(), bot: None, text: "Ship it?".into(), at: 70, card: None, draft: None, seen_to: false };
        let held = Some(crate::model::AutoReview { holds: true, ..serde_json::from_value(serde_json::json!({ "head": "h", "stage": "reviewing", "at": 0, "rounds": 1 })).expect("a review") });
        let asked = PrItem { review_requested: false, auto_review: held.clone(), team_asks: vec![ask], ..pr(4, None) };
        let unasked = PrItem { team_asks: vec![], ..asked.clone() };
        let b = board(vec![], vec![asked, unasked, PrItem { auto_review: held, ..pr(5, Some(10)) }]);
        let got: Vec<(u64, i64, Option<String>)> = feed(Shown::here(&b)).reviews.into_iter().map(|r| (r.number, r.since, r.requested_by)).collect();
        assert_eq!(got, vec![(4, 70, Some("Sam’s agent".into()))]);
        // One whose repo puts reviews first leads, however short its wait.
        let first = PrItem { review_first: true, ..pr(3, Some(40)) };
        let b = board(vec![], vec![pr(2, None), pr(1, Some(20)), first]);
        let got: Vec<(u64, bool)> = feed(Shown::here(&b)).reviews.into_iter().map(|r| (r.number, r.first)).collect();
        assert_eq!(got, vec![(3, true), (1, false), (2, false)]);
        // With `[queue]` leaving reviews out, none wait on you, first or not.
        let mut b = b;
        b.queue.order = vec!["needs".into(), "due".into(), "unread".into(), "ready".into()];
        let f = feed(Shown::here(&b));
        assert!(f.reviews.is_empty(), "{:?}", f.reviews);
        assert_eq!(f.queue_order, vec!["needs", "due", "unread", "ready"]);
    }

    #[test]
    fn carries_whether_glass_is_on() {
        let mut b = board(vec![], vec![]);
        b.glass = false;
        assert!(!feed(Shown::here(&b)).glass);
        b.glass = true;
        assert!(feed(Shown::here(&b)).glass);
    }
}
