//! Dashboards: named pages in a project that sessions, schedules and people write to, and the main
//! window's Dashboards view shows (src/ui/dashboards/). A dashboard is a list of sections, each of
//! one kind (`Content`): headline numbers, items such as obligations or vulnerabilities, a feed of
//! what happened, a note, the sessions of one of the project's boards (live, worked out by the
//! window), or a section the writer draws itself (custom: its own HTML, which the app serves at
//! `codealong-dash://` into a sandboxed frame with no way into Codealong but the few asks the
//! window answers, src/ui/dashboards/CustomSection.tsx).
//!
//! Anyone on this Mac may write any section: a session (`codealong dashboard put`), a schedule's
//! command, or you. What guards against a mistake rather than a stranger is that each section keeps
//! who wrote it and when (`Written`), its last few versions to go back to (`Op::Restore`), and that
//! a write over another writer's section says so (`Applied::replaced`). Only `Op::Create` makes a
//! dashboard, so a misspelled name can't make a second one. A section that says how often it's
//! written (`stale_after`) and wasn't is stale: the window dims it, and the engine raises a notice
//! (`stale_notices`).
//!
//! A dashboard may have a keeper, a bot or a schedule, which the window's Refresh wakes or runs. A
//! bot that keeps one is also asked to write a section of it again once it's out of date, and the
//! notice says so (keepers.rs).
//! Each dashboard is a file of its own, `dashboards/<id>.json` next to the config, changed under
//! its lock (store.rs); one that doesn't parse is an error and is never written over.

pub mod check;
pub mod keepers;
pub(crate) mod portable;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::config::support_dir;
use crate::model::Notice;
use crate::store;

/// How many earlier versions a section keeps.
pub const KEEP_VERSIONS: usize = 5;
/// How many points of each headline number's history a section keeps.
pub const KEEP_POINTS: usize = 90;
/// How many entries a feed keeps, the latest.
pub const KEEP_ENTRIES: usize = 200;
/// Writes by one writer this close together are one version: a script that sets five numbers one
/// at a time is undone as one.
const BURST_MS: i64 = 10 * 60 * 1000;
/// A headline number written again with the same value adds a point only this long after the last.
const POINT_EVERY_MS: i64 = 6 * 60 * 60 * 1000;

/// The folder the dashboards are kept in.
pub fn folder() -> PathBuf {
    support_dir().join("dashboards")
}

fn file_in(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.json"))
}

/// How a thing on a dashboard stands, in the colors the app's chips have for it.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashTone"))]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Good,
    Info,
    Warn,
    Bad,
}

/// How bad an item is: a vulnerability's, a finding's.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashSeverity"))]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Critical,
    High,
    Medium,
    Low,
}

/// Where an item stands.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashStatus"))]
#[serde(rename_all = "camelCase")]
pub enum ItemStatus {
    Open,
    InProgress,
    Blocked,
    Waiting,
    Done,
}

/// How an items section groups its items; the window works the groups out (dashboards/model.ts).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashGroupBy"))]
#[serde(rename_all = "lowercase")]
pub enum GroupBy {
    /// In the order written.
    #[default]
    None,
    /// Overdue, the next 14 days, later, and no date.
    Due,
    Severity,
    Status,
    /// By each item's own `group`, in the order they first come.
    Group,
}

/// How much of a dashboard's width a section takes; auto leaves it to its kind.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashWidth"))]
#[serde(rename_all = "camelCase")]
pub enum Width {
    #[default]
    Auto,
    Full,
    Half,
    Third,
    TwoThirds,
}

/// A headline number. Codealong keeps the history of a value that's a number (`Section::trends`)
/// and draws it beside it, unless the writer gives its own (`trend`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashStat", optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct Stat {
    /// Made from its label when it's left out.
    #[serde(default)]
    pub id: String,
    pub label: String,
    /// As it's shown: `7`, `98%`, `Dec 15`. A number is taken as written.
    #[serde(deserialize_with = "text_or_number")]
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<Tone>,
    /// A line under it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// The writer's own points, oldest first, drawn in place of the history Codealong keeps.
    #[serde(default)]
    pub trend: Vec<f64>,
    /// Who wrote it, which Codealong says as it's written (`credit`): setting one number leaves the
    /// others whose they were. None of one written before 2026-12-23 (`Section::stat_by`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Writer>,
}

impl Stat {
    /// Whether it's the same number as another, whoever each says wrote it.
    fn is(&self, o: &Stat) -> bool {
        (&self.id, &self.label, &self.value, self.tone, &self.detail, &self.link, &self.trend) == (&o.id, &o.label, &o.value, o.tone, &o.detail, &o.link, &o.trend)
    }
}

/// A line of an item's history.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashLogLine"))]
pub struct LogLine {
    /// When, as the writer says it: `Nov 28`, `2026-11-28`, `9:04`.
    pub at: String,
    pub text: String,
}

/// One thing a section lists: an obligation, a vulnerability, a finding. Its `detail` is
/// Markdown; its links are `https://…`, `pr:owner/name#12`, `session:<key>` or `todo:<id>`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashItem", optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct Item {
    /// Made from its title when it's left out.
    #[serde(default)]
    pub id: String,
    pub title: String,
    /// A line under its title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<Severity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<ItemStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<Tone>,
    /// The day it's due, `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    /// When it began (`YYYY-MM-DD`, or a time in RFC 3339), for its age.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    /// The group it's in when its section groups by `group`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub links: Vec<String>,
    /// It wants you: the dashboard's entry in the sidebar counts it.
    #[serde(default)]
    pub flag: bool,
    #[serde(default)]
    pub log: Vec<LogLine>,
}

/// One entry of a feed: what happened, when, and who said so.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashEntry", optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// When, in ms since the epoch; given as a number or in RFC 3339, else now.
    #[serde(default, deserialize_with = "time_of")]
    pub at: i64,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<Tone>,
    #[serde(default)]
    pub links: Vec<String>,
    /// Who added it. None of one its section was written with, which is the section's writer's
    /// until another adds to it (`credit`, `Section::entry_by`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Writer>,
}

impl Entry {
    /// Whether it's the same entry as another, whoever each says wrote it.
    fn is(&self, o: &Entry) -> bool {
        (self.at, &self.text, self.tone, &self.links) == (o.at, &o.text, o.tone, &o.links)
    }
}

/// What a section holds.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashContent"))]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Content {
    Stats {
        stats: Vec<Stat>,
    },
    Items {
        items: Vec<Item>,
        #[serde(default)]
        group_by: GroupBy,
    },
    Feed {
        entries: Vec<Entry>,
    },
    /// Markdown.
    Note {
        text: String,
    },
    /// The sessions on one of the project's boards, by its name or id, as the window works them
    /// out; those whose work moved on within `since` (`7d`), all of them without it.
    Live {
        board: String,
        #[serde(default)]
        since: Option<String>,
    },
    /// A page the writer draws itself, in a sandboxed frame: its HTML, and the data it's given.
    Custom {
        html: String,
        #[serde(default)]
        data: Value,
    },
}

impl Content {
    pub fn kind(&self) -> &'static str {
        match self {
            Content::Stats { .. } => "stats",
            Content::Items { .. } => "items",
            Content::Feed { .. } => "feed",
            Content::Note { .. } => "note",
            Content::Live { .. } => "live",
            Content::Custom { .. } => "custom",
        }
    }
}

/// Who wrote a section.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashWriter"))]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Writer {
    /// A session, with its title when it wrote, and its bot's name when it's a bot's.
    Session {
        key: String,
        title: String,
        #[serde(default)]
        bot: Option<String>,
    },
    /// A schedule's command.
    Schedule { id: String, name: String },
    /// You: from a window, or a terminal of your own.
    You,
    /// Whoever wrote it on a teammate's computer, by the teammate's name: what a copy of a dashboard
    /// a team shares says of every section (sharing/network/dashboards.rs). No file here has one.
    Teammate { name: String },
}

impl Writer {
    /// Whether two writers are the same one, whatever it was called when.
    pub fn same(&self, other: &Writer) -> bool {
        match (self, other) {
            (Writer::Session { key: a, .. }, Writer::Session { key: b, .. }) => a == b,
            (Writer::Schedule { id: a, .. }, Writer::Schedule { id: b, .. }) => a == b,
            (Writer::You, Writer::You) => true,
            _ => false,
        }
    }

    /// In a few words: `bot:security`, `the schedule Collect security data`, `you`.
    pub fn words(&self) -> String {
        match self {
            Writer::Session { bot: Some(bot), .. } => format!("bot:{bot}"),
            Writer::Session { title, key, .. } => format!("the session {}", if title.is_empty() { key } else { title }),
            Writer::Schedule { name, .. } => format!("the schedule {name}"),
            Writer::You => "you".into(),
            Writer::Teammate { name } => name.clone(),
        }
    }
}

/// Who wrote what a section holds now, and when.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashWritten"))]
pub struct Written {
    pub by: Writer,
    pub at: i64,
    /// The section's version number, each write's its own: what Undo and History name a version by,
    /// two written in the same millisecond too.
    #[serde(default)]
    pub rev: u64,
}

/// What a writer gives a section: all of it but who wrote it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashBody", optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct Body {
    /// Made from the section's id when it's left out.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub width: Width,
    /// Where what it holds comes from, in a few words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// How long it may go unwritten (`26h`, `8d`) before it's stale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale_after: Option<String>,
    pub content: Content,
}

/// An earlier version of a section.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashVersion"))]
pub struct Version {
    #[serde(flatten)]
    pub body: Body,
    pub written: Written,
}

/// A headline number's value at a time.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashPoint"))]
pub struct Point {
    pub at: i64,
    pub value: f64,
}

/// A section as the file keeps it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashSection"))]
#[serde(rename_all = "camelCase")]
pub struct Section {
    /// Lowercase letters, digits and dashes: `vulnerabilities`.
    pub id: String,
    #[serde(flatten)]
    pub body: Body,
    pub written: Written,
    /// Its earlier versions, the latest last.
    #[serde(default)]
    pub history: Vec<Version>,
    /// Each headline number's history, by its id, the oldest first.
    #[serde(default)]
    pub trends: BTreeMap<String, Vec<Point>>,
}

impl Section {
    /// Whether it went unwritten longer than it says it may.
    pub fn stale(&self, now: i64) -> bool {
        self.fresh_until().is_some_and(|end| now > end)
    }

    pub(crate) fn fresh_until(&self) -> Option<i64> {
        let ms = crate::schedules::duration_ms(self.body.stale_after.as_deref()?)?;
        Some(self.written.at.saturating_add(ms))
    }

    fn flagged(&self) -> usize {
        match &self.body.content {
            Content::Items { items, .. } => items.iter().filter(|i| i.flag).count(),
            _ => 0,
        }
    }

    /// Who wrote a headline number it holds, which needn't be who wrote the section last.
    pub(crate) fn stat_by<'a>(&'a self, stat: &'a Stat) -> &'a Writer {
        self.author(stat.by.as_ref(), |c| match c {
            Content::Stats { stats } => stats.iter().find(|s| s.is(stat)).map(|s| s.by.as_ref()),
            _ => None,
        })
    }

    /// Who wrote an entry of the feed it holds.
    pub(crate) fn entry_by<'a>(&'a self, entry: &'a Entry) -> &'a Writer {
        self.author(entry.by.as_ref(), |c| match c {
            Content::Feed { entries } => entries.iter().find(|e| e.is(entry)).map(|e| e.by.as_ref()),
            _ => None,
        })
    }

    /// Whose a thing it holds is: as it says (`by`), else, of one from before that was kept, as the
    /// versions kept tell: going back from now, the writer of the first that had it. `held` finds it
    /// in a version, with what it says there.
    fn author<'a>(&'a self, by: Option<&'a Writer>, held: impl Fn(&'a Content) -> Option<Option<&'a Writer>>) -> &'a Writer {
        if let Some(by) = by {
            return by;
        }
        let mut before: Vec<&Version> = self.history.iter().filter(|v| v.written.rev <= self.written.rev).collect();
        before.sort_by_key(|v| v.written.rev);
        let mut who = &self.written.by;
        for v in before.into_iter().rev() {
            match held(&v.body.content) {
                Some(Some(by)) => return by,
                Some(None) => who = &v.written.by,
                None => break,
            }
        }
        who
    }

    fn version(&self) -> Version {
        Version { body: self.body.clone(), written: self.written.clone() }
    }

    /// The number the next write takes: after every one it has or keeps.
    fn next_rev(&self) -> u64 {
        self.history.iter().map(|v| v.written.rev).chain([self.written.rev]).max().unwrap_or(0) + 1
    }

    /// Keeps what it holds now as a version, unless the same writer wrote it moments ago.
    fn keep_version(&mut self, by: &Writer, now: i64) {
        if self.written.by.same(by) && now - self.written.at < BURST_MS {
            return;
        }
        self.history.push(self.version());
        let extra = self.history.len().saturating_sub(KEEP_VERSIONS);
        self.history.drain(..extra);
    }

    /// Keeps the histories of the headline numbers it holds now or in a version it keeps, and no
    /// others: a writer that names its numbers anew each time leaves nothing to pile up.
    fn prune_trends(&mut self) {
        let ids = |c: &Content| match c {
            Content::Stats { stats } => stats.iter().map(|s| s.id.clone()).collect::<Vec<_>>(),
            _ => vec![],
        };
        let mut kept: std::collections::HashSet<String> = ids(&self.body.content).into_iter().collect();
        kept.extend(self.history.iter().flat_map(|v| ids(&v.body.content)));
        self.trends.retain(|id, _| kept.contains(id));
    }

    /// Adds its headline numbers' values to their histories: all of them, or only the one set.
    fn note_points(&mut self, now: i64, only: Option<&str>) {
        let Content::Stats { stats } = &self.body.content else { return };
        for stat in stats.iter().filter(|s| only.is_none_or(|id| s.id == id)) {
            let Some(value) = number_in(&stat.value) else { continue };
            let points = self.trends.entry(stat.id.clone()).or_default();
            if points.last().is_some_and(|p| p.value == value && now - p.at < POINT_EVERY_MS) {
                continue;
            }
            points.push(Point { at: now, value });
            let extra = points.len().saturating_sub(KEEP_POINTS);
            points.drain(..extra);
        }
    }
}

/// A value as a number, when it's one: `7`, `1,204`, `98%`, `$3.50`.
pub fn number_in(value: &str) -> Option<f64> {
    let t: String = value.trim().trim_start_matches(['$', '€', '£']).trim_end_matches('%').chars().filter(|c| *c != ',').collect();
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// What a dashboard's Refresh wakes or runs.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashKeeper"))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Keeper {
    Bot { id: String },
    Schedule { id: String },
}

/// A dashboard as its file keeps it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct Dashboard {
    pub id: String,
    pub name: String,
    /// The project it's in, as the app names it, or All projects.
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keeper: Option<Keeper>,
    #[serde(default)]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub created_at: i64,
    /// When a section of it was last written, or it was made.
    #[serde(default)]
    pub updated_at: i64,
    /// Listed in the sidebar whatever view shows; one that isn't is listed only while the
    /// Dashboards view shows. One made in the app starts pinned, one made by `codealong dashboard
    /// new` doesn't. This Mac's own: a copy on another never is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>"))]
    pub pinned: bool,
    /// What a newer build wrote that this one doesn't know.
    #[serde(flatten)]
    #[cfg_attr(feature = "ts-bindings", ts(skip))]
    pub extra: Map<String, Value>,
}

impl Dashboard {
    pub fn section(&self, id: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.id == id)
    }

    /// As the sidebar and `codealong dashboard list` have it.
    pub fn listed(&self, now: i64) -> Listed {
        Listed {
            id: self.id.clone(),
            name: self.name.clone(),
            project: self.project.clone(),
            keeper: self.keeper.clone(),
            pinned: self.pinned,
            updated_at: self.updated_at,
            sections: self.sections.len() as u32,
            flagged: self.sections.iter().map(Section::flagged).sum::<usize>() as u32,
            stale: self.sections.iter().filter(|s| s.stale(now)).count() as u32,
            team: None,
        }
    }
}

/// How a dashboard stands with its project's team (sharing/network/dashboards.rs).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashInTeam"))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum InTeam {
    /// Yours alone, in a project with a team it could be shared with.
    Yours,
    /// Yours, and the team has a copy to read; `trouble` says why that isn't as it is now.
    Shared {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts-bindings", ts(optional))]
        trouble: Option<String>,
    },
    /// A teammate's, by their name: this is your copy of it, to read.
    Theirs { by: String },
}

/// A dashboard as the sidebar lists it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashListed", optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keeper: Option<Keeper>,
    #[serde(default)]
    pub pinned: bool,
    pub updated_at: i64,
    pub sections: u32,
    /// How many of its items are flagged for you.
    pub flagged: u32,
    /// How many of its sections are stale.
    pub stale: u32,
    /// How it stands with its project's team; none for a project with no team.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<InTeam>,
}

/// A change to a dashboard. Each but `Create` names its dashboard by id.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashOp"))]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Op {
    /// A new dashboard, with no sections yet. A name another dashboard of its project has is
    /// turned down.
    Create {
        name: String,
        project: String,
        keeper: Option<Keeper>,
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
        pinned: bool,
    },
    Rename { id: String, name: String },
    /// Moves it to another project, or to All projects.
    Project { id: String, project: String },
    Delete { id: String },
    /// What its Refresh wakes or runs; none for nothing.
    Keeper { id: String, keeper: Option<Keeper> },
    /// Writes a section whole, making it when it's new.
    Put { id: String, section: String, body: Body, by: Writer },
    /// Sets one headline number in a section of them, making it when it's new.
    Stat { id: String, section: String, title: Option<String>, stat: Stat, by: Writer },
    /// Adds an entry to a feed, making it when it's new.
    Log { id: String, section: String, title: Option<String>, entry: Entry, by: Writer },
    /// Takes a section off.
    Remove { id: String, section: String },
    /// Puts back one of a section's earlier versions, by its number (`version`, its
    /// `written.rev`; none for the latest), keeping what it holds now as a version in its place.
    /// A version no longer kept is turned down, so a pick made before another write rolled the
    /// history can't put back another.
    Restore { id: String, section: String, version: Option<u64> },
    /// The order of its sections; the ones it leaves out go after, as they were.
    Order { id: String, sections: Vec<String> },
    /// Pins it to the sidebar, or unpins it.
    Pin { id: String, pinned: bool },
}

impl Op {
    fn dashboard(&self) -> &str {
        match self {
            Op::Create { .. } => "",
            Op::Rename { id, .. } | Op::Project { id, .. } | Op::Delete { id } | Op::Keeper { id, .. } | Op::Put { id, .. } | Op::Stat { id, .. } | Op::Log { id, .. } | Op::Remove { id, .. } | Op::Restore { id, .. } | Op::Order { id, .. } | Op::Pin { id, .. } => id,
        }
    }
}

/// What a change did: the dashboard as it is now, or none once it's deleted; its project, and the
/// project it left when it moved; and who wrote what a write replaced, when that was another.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashApplied", optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct Applied {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dashboard: Option<Dashboard>,
    pub id: String,
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced: Option<Written>,
    /// The project whose team has a copy of it, so what was written goes to them too: said by the
    /// server, for whoever wrote it (calls.rs `dashboard_op`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<String>,
}

/// What the folder holds: the dashboards that read, as they were made, and the files that don't,
/// each with why. One that doesn't read is never written over (store.rs), and while there is one
/// no name is given out, since it could be that one's.
#[derive(Default)]
pub struct Scan {
    pub dashboards: Vec<Dashboard>,
    pub unread: Vec<(String, String)>,
}

pub(crate) fn scan_in(dir: &Path) -> Scan {
    let mut out = Scan::default();
    // No folder is no dashboards yet; one that can't be listed is a trouble, not an empty one.
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return out,
        Err(e) => {
            out.unread.push((String::new(), format!("the folder can't be listed: {e}")));
            return out;
        }
    };
    for entry in entries {
        let p = match entry {
            Ok(entry) => entry.path(),
            Err(e) => {
                out.unread.push((String::new(), format!("a file in it can't be listed: {e}")));
                continue;
            }
        };
        if !p.extension().is_some_and(|x| x == "json") {
            continue;
        }
        let file = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match read_as(&p) {
            Ok(Some(d)) => out.dashboards.push(d),
            Ok(None) => {}
            Err(e) => out.unread.push((file, format!("{e:#}"))),
        }
    }
    out.dashboards.sort_by(|a, b| a.project.cmp(&b.project).then(a.created_at.cmp(&b.created_at)).then_with(|| a.id.cmp(&b.id)));
    out
}

fn all_in(dir: &Path) -> Vec<Dashboard> {
    scan_in(dir).dashboards
}

/// Every dashboard that reads, as they were made.
pub fn all() -> Vec<Dashboard> {
    all_in(&folder())
}

/// The folder whole: the dashboards, and the files that don't read.
pub fn scan() -> Scan {
    scan_in(&folder())
}

/// A project's dashboards as the sidebar lists them. All projects lists every project's after its
/// own, as it does boards.
pub fn list(project: &str, now: i64) -> Vec<Listed> {
    listed_in(&all(), project, now)
}

fn listed_in(all: &[Dashboard], project: &str, now: i64) -> Vec<Listed> {
    let every = project == crate::route::ALL_PROJECTS;
    let mut out: Vec<&Dashboard> = all.iter().filter(|d| every || d.project == project).collect();
    out.sort_by(|a, b| (a.project != project).cmp(&(b.project != project)).then_with(|| a.project.cmp(&b.project)).then(a.created_at.cmp(&b.created_at)));
    out.into_iter().map(|d| d.listed(now)).collect()
}

/// One dashboard, whole.
pub fn get(id: &str) -> Result<Dashboard> {
    get_in(&folder(), id)
}

fn get_in(dir: &Path, id: &str) -> Result<Dashboard> {
    check::id(id)?;
    read_as(&file_in(dir, id))?.ok_or_else(|| anyhow!("There's no dashboard {id}."))
}

/// One dashboard, whole; none once it's gone.
pub(crate) fn find_in(dir: &Path, id: &str) -> Result<Option<Dashboard>> {
    check::id(id)?;
    read_as(&file_in(dir, id))
}

/// A dashboard's file, read: one whose id isn't its file's name (copied by hand, say) doesn't
/// read, since a change made to it would go to the dashboard its id names.
fn read_as(path: &Path) -> Result<Option<Dashboard>> {
    let Some(d) = store::read::<Dashboard>(path, "a dashboard")? else { return Ok(None) };
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if d.id != stem {
        bail!("its id is {}, not its file's name", d.id);
    }
    Ok(Some(d))
}

/// A custom section's page, as its writer gave it.
pub fn template(id: &str, section: &str) -> Result<String> {
    let d = get(id)?;
    match d.section(section).map(|s| &s.body.content) {
        Some(Content::Custom { html, .. }) => Ok(html.clone()),
        Some(_) => bail!("{section} isn't a custom section."),
        None => bail!("{} has no section {section}.", d.name),
    }
}

/// Makes a change.
pub fn apply(op: Op, now: i64) -> Result<Applied> {
    apply_in(&folder(), op, now)
}

pub(crate) fn apply_in(dir: &Path, op: Op, now: i64) -> Result<Applied> {
    if let Op::Create { name, project, keeper, pinned } = op {
        return create_in(dir, &name, &project, keeper, pinned, now);
    }
    let id = op.dashboard().to_string();
    check::id(&id)?;
    // A change of name or project holds the names' lock first, as Create does, so two can't
    // both take a name; then the dashboard's own.
    let _names = matches!(op, Op::Rename { .. } | Op::Project { .. }).then(|| names_lock(dir)).transpose()?;
    let path = file_in(dir, &id);
    let _lock = store::lock(&path)?;
    let mut d = read_as(&path)?.ok_or_else(|| anyhow!("There's no dashboard {id}. `codealong dashboard list` lists a project's, and `codealong dashboard new` makes one."))?;
    if let Op::Delete { .. } = op {
        std::fs::remove_file(&path)?;
        read_again();
        return Ok(Applied { dashboard: None, id, project: d.project, left: None, replaced: None, team: None });
    }
    let left = match &op {
        Op::Project { project, .. } if *project != d.project => Some(d.project.clone()),
        _ => None,
    };
    if let Op::Rename { name, .. } | Op::Project { project: name, .. } = &op {
        let (name, project) = if matches!(op, Op::Rename { .. }) { (name.as_str(), d.project.as_str()) } else { (d.name.as_str(), name.as_str()) };
        name_free(dir, name, project, &id)?;
    }
    // Who keeps what, and what's called what, is read again at once: a bot's settings list the
    // dashboards it keeps. A write of a section waits for the next read, as it always has.
    let kept = matches!(op, Op::Rename { .. } | Op::Project { .. } | Op::Keeper { .. });
    let replaced = change(&mut d, op, now)?;
    store::save(&path, &d)?;
    if kept {
        read_again();
    } else {
        // Section writes should reach other computers without evicting the keeper scan.
        REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    Ok(Applied { project: d.project.clone(), dashboard: Some(d), id, left, replaced, team: None })
}

fn create_in(dir: &Path, name: &str, project: &str, keeper: Option<Keeper>, pinned: bool, now: i64) -> Result<Applied> {
    let name = check::name(name)?;
    if project.trim().is_empty() {
        bail!("A dashboard is in a project, or in All projects.");
    }
    std::fs::create_dir_all(dir)?;
    let _names = names_lock(dir)?;
    name_free(dir, &name, project, "")?;
    // An id another dashboard has would write over it.
    let id = std::iter::repeat_with(new_id).find(|id| !file_in(dir, id).exists()).unwrap_or_default();
    let d = Dashboard { id: id.clone(), name, project: project.to_string(), keeper, sections: vec![], created_at: now, updated_at: now, pinned, extra: Map::new() };
    let path = file_in(dir, &id);
    let _lock = store::lock(&path)?;
    store::save(&path, &d)?;
    read_again();
    Ok(Applied { project: d.project.clone(), dashboard: Some(d), id, left: None, replaced: None, team: None })
}

/// The lock that names are given out under, across every dashboard's file.
fn names_lock(dir: &Path) -> Result<store::Lock> {
    store::lock(&dir.join("names"))
}

/// Turns down a name another dashboard of the project has, or any name while a file doesn't read.
fn name_free(dir: &Path, name: &str, project: &str, id: &str) -> Result<()> {
    let scan = scan_in(dir);
    if let Some((file, why)) = scan.unread.first() {
        bail!("dashboards/{file} doesn't read ({why}): put it right or move it away first, so no name is given out twice.");
    }
    if scan.dashboards.iter().any(|d| d.id != id && d.project == project && d.name.eq_ignore_ascii_case(name.trim())) {
        bail!("{project} has a dashboard called {} already.", name.trim());
    }
    Ok(())
}

fn new_id() -> String {
    let id = crate::start::new_session_id();
    format!("d-{}", &id[..8])
}

/// Makes a change to a dashboard read under its lock: who wrote what a write replaced, when that
/// was another writer.
fn change(d: &mut Dashboard, op: Op, now: i64) -> Result<Option<Written>> {
    let mut replaced = None;
    match op {
        Op::Create { .. } | Op::Delete { .. } => {}
        // Where it's listed isn't a write of it: when it was last written stays as it was.
        Op::Pin { pinned, .. } => {
            d.pinned = pinned;
            return Ok(None);
        }
        Op::Rename { name, .. } => d.name = check::name(&name)?,
        Op::Project { project, .. } => d.project = project,
        Op::Keeper { keeper, .. } => d.keeper = keeper,
        Op::Put { section, mut body, by, .. } => {
            check::section_id(&section)?;
            check::body(&mut body, &section, now)?;
            replaced = write(d, &section, body, by, now, None)?;
        }
        Op::Stat { section, title, stat, by, .. } => replaced = set_stat(d, &section, title, stat, by, now)?,
        Op::Log { section, title, entry, by, .. } => replaced = log(d, &section, title, entry, by, now)?,
        Op::Remove { section, .. } => {
            let before = d.sections.len();
            d.sections.retain(|s| s.id != section);
            if d.sections.len() == before {
                bail!("{} has no section {section}.", d.name);
            }
        }
        Op::Restore { section, version, .. } => restore(d, &section, version, now)?,
        Op::Order { sections, .. } => order(d, &sections),
    }
    d.updated_at = now;
    Ok(replaced)
}

/// Says whose each headline number and feed entry is, as `by` writes `content` over what `was`
/// there: what's sent to a team goes by it (sharing/network/dashboards.rs), so it's kept for as long
/// as the thing is, and never taken from what the writer gives. A section of numbers written whole is
/// its writer's; `only` one set leaves the others whose they were. An entry that was there is whose
/// it was, whoever writes the feed again with it.
fn credit(content: &mut Content, was: Option<&Section>, by: &Writer, only: Option<&str>) {
    match content {
        Content::Stats { stats } => {
            for stat in stats {
                let theirs = was.filter(|_| only.is_some_and(|id| stat.id != id)).map(|s| s.stat_by(stat).clone());
                stat.by = Some(theirs.unwrap_or_else(|| by.clone()));
            }
        }
        Content::Feed { entries } => {
            for entry in entries {
                let had = was.and_then(|s| match &s.body.content {
                    Content::Feed { entries } => entries.iter().find(|e| e.is(entry)).map(|e| (e.by.is_some(), s.entry_by(e).clone())),
                    _ => None,
                });
                entry.by = match had {
                    Some((said, who)) => (said || !who.same(by)).then_some(who),
                    None => entry.by.take().filter(|b| b.same(by)),
                };
            }
        }
        _ => {}
    }
}

/// Writes a section whole: who wrote what it replaced, when that was another writer. Its headline
/// numbers' histories take the values written, or only `only`'s when one was set.
fn write(d: &mut Dashboard, id: &str, mut body: Body, by: Writer, now: i64, only: Option<&str>) -> Result<Option<Written>> {
    credit(&mut body.content, d.section(id), &by, only);
    if let Some(s) = d.sections.iter_mut().find(|s| s.id == id) {
        let replaced = (!s.written.by.same(&by)).then(|| s.written.clone());
        let rev = s.next_rev();
        s.keep_version(&by, now);
        s.body = body;
        s.written = Written { by, at: now, rev };
        s.note_points(now, only);
        s.prune_trends();
        return Ok(replaced);
    }
    if d.sections.len() >= check::MOST_SECTIONS {
        bail!("{} has {} sections, the most a dashboard has: remove one first.", d.name, check::MOST_SECTIONS);
    }
    let mut s = Section { id: id.to_string(), body, written: Written { by, at: now, rev: 1 }, history: vec![], trends: BTreeMap::new() };
    s.note_points(now, only);
    d.sections.push(s);
    Ok(None)
}

fn set_stat(d: &mut Dashboard, id: &str, title: Option<String>, stat: Stat, by: Writer, now: i64) -> Result<Option<Written>> {
    check::section_id(id)?;
    let mut stats = match d.section(id).map(|s| &s.body.content) {
        Some(Content::Stats { stats }) => stats.clone(),
        Some(other) => bail!("{id} is a section of {}, not of headline numbers.", other.kind()),
        None => vec![],
    };
    let mut stat = stat;
    if stat.id.trim().is_empty() {
        stat.id = check::id_of(&stat.label);
    }
    let set = stat.id.clone();
    match stats.iter_mut().find(|s| s.id == stat.id) {
        Some(old) => *old = stat,
        None => stats.push(stat),
    }
    let mut body = d.section(id).map(|s| s.body.clone()).unwrap_or(Body { title: String::new(), width: Width::Auto, source: None, stale_after: None, content: Content::Stats { stats: vec![] } });
    if let Some(t) = title {
        body.title = t;
    }
    body.content = Content::Stats { stats };
    check::body(&mut body, id, now)?;
    write(d, id, body, by, now, Some(&set))
}

fn log(d: &mut Dashboard, id: &str, title: Option<String>, entry: Entry, by: Writer, now: i64) -> Result<Option<Written>> {
    check::section_id(id)?;
    let mut entries = match d.section(id).map(|s| &s.body.content) {
        Some(Content::Feed { entries }) => entries.clone(),
        Some(other) => bail!("{id} is a section of {}, not a feed.", other.kind()),
        None => vec![],
    };
    let mut entry = entry;
    if entry.at <= 0 {
        entry.at = now;
    }
    entry.by = Some(by.clone());
    entries.push(entry);
    let extra = entries.len().saturating_sub(KEEP_ENTRIES);
    entries.drain(..extra);
    let mut body = d.section(id).map(|s| s.body.clone()).unwrap_or(Body { title: String::new(), width: Width::Auto, source: None, stale_after: None, content: Content::Feed { entries: vec![] } });
    if let Some(t) = title {
        body.title = t;
    }
    body.content = Content::Feed { entries };
    check::body(&mut body, id, now)?;
    write(d, id, body, by, now, None)
}

fn restore(d: &mut Dashboard, id: &str, version: Option<u64>, now: i64) -> Result<()> {
    let name = d.name.clone();
    let s = d.sections.iter_mut().find(|s| s.id == id).ok_or_else(|| anyhow!("{name} has no section {id}."))?;
    if s.history.is_empty() {
        bail!("{id} has no earlier version to go back to.");
    }
    let at = match version {
        None => s.history.len() - 1,
        Some(v) => s.history.iter().position(|h| h.written.rev == v).ok_or_else(|| anyhow!("{id} keeps no version {v} (any more): `codealong dashboard history` lists the ones it does."))?,
    };
    let back = s.history.remove(at);
    s.history.push(s.version());
    s.body = back.body;
    s.written = back.written;
    s.note_points(now, None);
    s.prune_trends();
    Ok(())
}

fn order(d: &mut Dashboard, ids: &[String]) {
    let rank = |s: &Section| ids.iter().position(|id| *id == s.id).unwrap_or(usize::MAX);
    d.sections.sort_by_key(rank);
}

/// What the notices go by: each section that says how often it's written, and the files that
/// don't read, as the folder held them when it was last read.
struct StaleSection {
    /// The dashboard's id, and its name.
    id: String,
    dashboard: String,
    project: String,
    keeper: Option<Keeper>,
    /// The section's id, and its title.
    section_id: String,
    section: String,
    written: Written,
    within: i64,
}

struct Seen {
    at: i64,
    sections: Vec<StaleSection>,
    unread: Vec<String>,
    /// What the keeper bots were asked (keepers.rs), and why that doesn't read when it doesn't.
    asks: keepers::Asks,
    asks_unread: Option<String>,
    /// The dashboards each bot keeps, by its id.
    kept: HashMap<String, Vec<keepers::Kept>>,
}

/// How long the notices go by one read of the folder: staleness is a matter of hours, and a
/// read a minute bounds what publishing the board spends on it, however often dashboards change.
const READ_EVERY_MS: i64 = 60_000;

static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

fn seen_in(scan: Scan, asks: std::result::Result<keepers::Asks, String>, at: i64) -> Seen {
    let sections = scan
        .dashboards
        .iter()
        .flat_map(|d| {
            d.sections.iter().filter_map(move |s| {
                let within = s.body.stale_after.as_deref().and_then(crate::schedules::duration_ms)?;
                Some(StaleSection { id: d.id.clone(), dashboard: d.name.clone(), project: d.project.clone(), keeper: d.keeper.clone(), section_id: s.id.clone(), section: s.body.title.clone(), written: s.written.clone(), within })
            })
        })
        .collect();
    let kept = keepers::kept_by(&scan.dashboards);
    let (asks, asks_unread) = match asks {
        Ok(asks) => (asks, None),
        Err(why) => (keepers::Asks::default(), Some(why)),
    };
    Seen { at, sections, unread: scan.unread.into_iter().map(|(f, _)| f).collect(), asks, asks_unread, kept }
}

/// What the folder held when it was last read, read again when that was over a minute ago.
fn with_seen<R>(now: i64, f: impl FnOnce(&Seen) -> R) -> Option<R> {
    let Ok(mut held) = SEEN.lock() else { return None };
    if held.as_ref().is_none_or(|s| now - s.at > READ_EVERY_MS) {
        *held = Some(seen_in(scan(), keepers::asks(), now));
    }
    held.as_ref().map(f)
}

/// The device feeder observes successful writes independently of the keeper scan.
pub(crate) static REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Has the next look read the folder again, not a minute on: a keeper set, or a bot asked.
pub(crate) fn read_again() {
    REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if let Ok(mut held) = SEEN.lock() {
        *held = None;
    }
}

/// One notice for the sections that went unwritten longer than they say they may, naming each,
/// and for the files that don't read; a section a bot keeps says the bot was asked to write it
/// again (keepers.rs `standing`). The folder is read again a minute on, so a write by any writer,
/// the command's straight to the file too, is seen.
pub fn stale_notices(now: i64, bots: &crate::bots::File) -> Vec<Notice> {
    with_seen(now, |s| notices_of(s, bots, now)).unwrap_or_default()
}

/// The dashboards each bot keeps, by its id, as the folder held them when it was last read.
pub fn kept_by_bots(now: i64) -> HashMap<String, Vec<keepers::Kept>> {
    with_seen(now, |s| s.kept.clone()).unwrap_or_default()
}

fn notices_of(seen: &Seen, bots: &crate::bots::File, now: i64) -> Vec<Notice> {
    let ago = |at: i64| crate::util::ago_words(at, now);
    let (mut late, mut asked) = (Vec::new(), Vec::new());
    for s in seen.sections.iter().filter(|s| now - s.written.at > s.within) {
        let said = format!("{} in {} ({}), last written by {} {}", s.section, s.dashboard, s.project, s.written.by.words(), ago(s.written.at));
        match keepers::standing(s, bots, &seen.asks, now) {
            keepers::Standing::Asked { bot, at: Some(at) } => asked.push(format!("{said}: bot:{bot} was asked to write it again {}", ago(at))),
            keepers::Standing::Asked { bot, at: None } => asked.push(format!("{said}: bot:{bot} is being asked to write it again")),
            keepers::Standing::Lapsed { bot, at } => late.push(format!("{said}, though bot:{bot} was asked to write it again {}", ago(at))),
            keepers::Standing::Yours => late.push(said),
        }
    }
    late.extend(seen.unread.iter().map(|f| if f.is_empty() { "the dashboards folder can't be listed whole".to_string() } else { format!("dashboards/{f} doesn't read, so it isn't shown") }));
    // With nothing written down of what they were asked, no bot is asked, nor said to be.
    if let Some(why) = seen.asks_unread.as_ref().filter(|_| !seen.kept.is_empty()) {
        late.push(format!("{} doesn't read ({why}), so no bot that keeps a dashboard is asked to write it again", keepers::FILE));
    }
    let (title, mut text) = match (late.len(), asked.len()) {
        (0, 0) => return vec![],
        // What only waits on the bots that keep it isn't for you to look at yet, but you're told.
        (0, 1) => ("A dashboard's bot was asked to write it again".to_string(), String::new()),
        (0, n) => (format!("Bots were asked to write {n} dashboard sections again"), String::new()),
        (1, _) => ("A dashboard needs a look".to_string(), format!("Not as they should be: {}.", late.join("; "))),
        (n, _) => (format!("{n} things on dashboards need a look"), format!("Not as they should be: {}.", late.join("; "))),
    };
    if !asked.is_empty() {
        let lead = if text.is_empty() { "Out of date, and asked of the bots that keep them" } else { " Out of date, and asked of the bots that keep them" };
        text.push_str(&format!("{lead}: {}.", asked.join("; ")));
    }
    vec![Notice { key: "dashboards".into(), title, text, ..Default::default() }]
}

/// Tells the windows of a dashboard's project, and of the project it left, that it changed.
pub fn changed(applied: &Applied, from: Option<&str>) {
    for project in std::iter::once(&applied.project).chain(applied.left.as_ref()) {
        crate::views::emit("dashboards-changed", &serde_json::json!({ "project": project, "id": applied.id, "from": from }));
    }
}

/// Tells the windows that copies of other computers' dashboards changed, or how this one's stand with
/// a team: which of them, and in which project, is theirs to read.
pub(crate) fn copies_changed() {
    crate::views::emit("dashboards-changed", &serde_json::json!({ "project": "", "id": "", "from": null }));
}

/// A value given as text or as a number, kept as text.
fn text_or_number<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<String, D::Error> {
    match Value::deserialize(d)? {
        Value::String(s) => Ok(s),
        Value::Number(n) => Ok(n.to_string()),
        other => Err(serde::de::Error::custom(format!("a value is text or a number, not {other}"))),
    }
}

/// A time given in ms since the epoch or in RFC 3339; none for now.
fn time_of<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<i64, D::Error> {
    match Value::deserialize(d)? {
        Value::Null => Ok(0),
        Value::Number(n) => n.as_i64().ok_or_else(|| serde::de::Error::custom("a time in ms is a whole number")),
        Value::String(s) => crate::util::parse_rfc3339_ms(&s).ok_or_else(|| serde::de::Error::custom(format!("{s} isn't a time in RFC 3339 (2026-12-04T09:00:00Z)"))),
        other => Err(serde::de::Error::custom(format!("a time is ms since the epoch or RFC 3339, not {other}"))),
    }
}
