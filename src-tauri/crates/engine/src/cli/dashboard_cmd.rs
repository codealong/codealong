//! `codealong dashboard`: a project's dashboards (dashboards/), which the app's Dashboards view
//! shows. Dashboards are off until `[experimental] dashboards` is on (`dashboards_on`).
//!
//! - A change is a `dashboards::Op` (`apply_dash`): through the server when it runs, so the windows
//!   show it at once, else in the file.
//! - Who writes is worked out here (`writer`): the session running the command, else the schedule
//!   whose command it is (`CODEALONG_SCHEDULE`), else you.
//! - `put` takes a section as JSON in the shape `show --section` prints, or its content alone, or
//!   with --kind just what that kind lists (`body_from`).

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;

use crate::config::Config;
use crate::dashboards::{self, check, Body, Content, Dashboard, Entry, GroupBy, Keeper, Op, Stat, Tone, Width, Writer};
use crate::server;
use crate::util::{ago_words, now_ms};

use super::*;

#[derive(Subcommand, Debug)]
pub(super) enum DashboardCmd {
    /// A project's dashboards, each with its id, its name, its keeper, how many sections it has, how many of its items are flagged for your user, how many sections are stale, and whether your user shares it with the project's team (only they can, in Codealong). With --project all, every project's after its own, as the app lists them under All projects.
    List(DashAt),
    /// Make a dashboard in a project (the folder's, or --project; `all` for All projects), with no sections yet. Only `new` makes one: every other command turns down a name the project has no dashboard of. --bot or --schedule makes that its keeper, which the app's Refresh wakes or runs. Prints its id.
    New {
        #[arg(allow_hyphen_values = true)]
        name: String,
        #[command(flatten)]
        at: DashAt,
        #[command(flatten)]
        keeper: KeeperArgs,
    },
    /// A dashboard's sections: each one's id, kind, title, who wrote it and when, and whether it's stale. With --section, that section as JSON in the shape `put` takes, to change and put back; with --json, the dashboard whole.
    Show {
        dashboard: String,
        #[arg(long)]
        section: Option<String>,
        #[command(flatten)]
        at: DashAt,
    },
    /// Write a section whole, making it when it's new. Give it as JSON with --file (a path, or - for stdin): a section as `show --section` prints it ({"title", "width", "source", "staleAfter", "content": {"kind": …}}), or its content alone ({"kind": "items", "items": […]}), or with --kind only what that kind holds: a list of items, stats or entries, a note's Markdown, or a custom section's HTML. `codealong dashboard schema` says what each kind holds. Writing over a section another writer wrote says whose it replaced; `undo` puts it back.
    Put(PutArgs),
    /// Set one headline number in a section of them, making the section when it's new. Its value is shown as given (`7`, `98%`, `Dec 15`); one that's a number is kept in a history the app draws beside it.
    Stat {
        dashboard: String,
        section: String,
        #[arg(allow_hyphen_values = true)]
        label: String,
        #[arg(allow_hyphen_values = true)]
        value: String,
        /// Its id; made from its label without one, so the same label sets the same number.
        #[arg(long)]
        id: Option<String>,
        #[arg(long, value_enum)]
        tone: Option<Tone>,
        /// A line under it.
        #[arg(long, allow_hyphen_values = true)]
        detail: Option<String>,
        /// What a click opens: https://…, pr:owner/name#12, session:<key> or todo:<id>.
        #[arg(long)]
        link: Option<String>,
        /// The section's title, when it's new or to change it.
        #[arg(long, allow_hyphen_values = true)]
        title: Option<String>,
        #[command(flatten)]
        at: DashAt,
    },
    /// Add an entry to a feed: what happened, now, as written by whoever runs this. Makes the feed when it's new; a feed keeps its latest 200.
    Log {
        dashboard: String,
        section: String,
        #[arg(allow_hyphen_values = true)]
        text: String,
        #[arg(long, value_enum)]
        tone: Option<Tone>,
        /// A link to go with it, any number: https://…, pr:owner/name#12, session:<key> or todo:<id>.
        #[arg(long)]
        link: Vec<String>,
        /// The feed's title, when it's new or to change it.
        #[arg(long, allow_hyphen_values = true)]
        title: Option<String>,
        #[command(flatten)]
        at: DashAt,
    },
    /// Take a section off a dashboard.
    Remove {
        dashboard: String,
        section: String,
        #[command(flatten)]
        at: DashAt,
    },
    /// Put back a section's last version, or with --version one of `history`'s by its number, keeping what it holds now as a version (so `undo` again goes back to it).
    Undo {
        dashboard: String,
        section: String,
        /// The version to put back, by its number as `history` prints it.
        #[arg(long)]
        version: Option<u64>,
        #[command(flatten)]
        at: DashAt,
    },
    /// A section's versions: what it holds now, then the earlier ones it keeps (its last 5), each with its number, who wrote it and when.
    History {
        dashboard: String,
        section: String,
        #[command(flatten)]
        at: DashAt,
    },
    /// The order of a dashboard's sections: the ones named first, in that order, then the rest as they were.
    Order {
        dashboard: String,
        sections: Vec<String>,
        #[command(flatten)]
        at: DashAt,
    },
    /// Rename a dashboard.
    Rename {
        dashboard: String,
        #[arg(allow_hyphen_values = true)]
        name: String,
        #[command(flatten)]
        at: DashAt,
    },
    /// Move a dashboard to another project, or with `all` to All projects.
    Project {
        dashboard: String,
        #[arg(allow_hyphen_values = true)]
        to: String,
        #[command(flatten)]
        at: DashAt,
    },
    /// Set who keeps a dashboard: a bot (--bot), which its Refresh wakes and Codealong asks to write a section again once it's out of date, or a schedule (--schedule), which its Refresh runs; --none for neither.
    Keeper {
        dashboard: String,
        #[command(flatten)]
        keeper: KeeperArgs,
        #[arg(long, conflicts_with_all = ["bot", "schedule"])]
        none: bool,
        #[command(flatten)]
        at: DashAt,
    },
    /// Delete a dashboard and every section of it.
    Delete {
        dashboard: String,
        #[command(flatten)]
        at: DashAt,
    },
    /// Pin a dashboard to your user's sidebar, which then lists it whatever view shows. One that isn't pinned is listed there only while the Dashboards view shows: a dashboard made with `dashboard new` isn't, one your user makes in the app is. Pin one only when your user asks.
    Pin {
        dashboard: String,
        #[command(flatten)]
        at: DashAt,
    },
    /// Unpin a dashboard, so your user's sidebar lists it only while the Dashboards view shows.
    Unpin {
        dashboard: String,
        #[command(flatten)]
        at: DashAt,
    },
    /// What each kind of section holds, as JSON `put` takes, with an example of each.
    Schema,
}

#[derive(Args, Debug, Default, Clone)]
pub(super) struct DashAt {
    /// The project, as the app names it, or `all` for All projects. Without it, the project of the worktree the current folder is in.
    #[arg(long)]
    pub(super) project: Option<String>,
}

#[derive(Args, Debug, Default, Clone)]
pub(super) struct KeeperArgs {
    /// A bot that keeps it, which its Refresh wakes: `bot:<slug>`, its slug, its name or its id.
    #[arg(long, conflicts_with = "schedule")]
    pub(super) bot: Option<String>,
    /// A schedule its Refresh runs now: its name or id.
    #[arg(long)]
    pub(super) schedule: Option<String>,
}

#[derive(Args, Debug)]
pub(super) struct PutArgs {
    dashboard: String,
    /// The section's id: lowercase letters, digits and dashes (`vulnerabilities`).
    section: String,
    /// The section as JSON: a path, or - for stdin. A live section needs none.
    #[arg(long)]
    file: Option<String>,
    /// What --file holds is only what this kind of section lists or says.
    #[arg(long, value_enum)]
    kind: Option<KindArg>,
    #[arg(long, allow_hyphen_values = true)]
    title: Option<String>,
    #[arg(long, value_enum)]
    width: Option<Width>,
    /// Where what it holds comes from, in a few words.
    #[arg(long, allow_hyphen_values = true)]
    source: Option<String>,
    /// How long it may go unwritten before it's stale: 26h, 8d.
    #[arg(long)]
    stale_after: Option<String>,
    /// How an items section groups its items.
    #[arg(long, value_enum)]
    group_by: Option<GroupBy>,
    /// A live section's board, by its name or id.
    #[arg(long)]
    board: Option<String>,
    /// A live section shows the sessions whose work moved on within this long: 7d.
    #[arg(long)]
    since: Option<String>,
    /// A custom section's data, as JSON: a path, or - for stdin.
    #[arg(long)]
    data: Option<String>,
    #[command(flatten)]
    at: DashAt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(super) enum KindArg {
    Stats,
    Items,
    Feed,
    Note,
    Live,
    Custom,
}

pub(super) fn dashboard(cmd: DashboardCmd, c: &mut Client, json: bool) -> Result<()> {
    dashboards_on(c.cfg()?)?;
    match cmd {
        DashboardCmd::List(at) => dash_list(c, &at, json),
        DashboardCmd::New { name, at, keeper } => {
            let project = dash_project(c, &at)?.ok_or_else(|| anyhow!("Give --project: this folder isn't in a worktree of a project."))?;
            let keeper = keeper_of(&keeper)?;
            let out = apply_dash(c, Op::Create { name, project, keeper, pinned: false })?;
            let d = out.dashboard.ok_or_else(|| anyhow!("The dashboard wasn't made."))?;
            say(json, &d, format!("Made the dashboard {} in {} ({}).\n", d.name, d.project, d.id))
        }
        DashboardCmd::Show { dashboard, section, at } => {
            let d = find_dash(c, &dashboard, &at)?;
            dash_show(&d, section.as_deref(), json)
        }
        DashboardCmd::Put(a) => dash_put(c, a, json),
        DashboardCmd::Stat { dashboard, section, label, value, id, tone, detail, link, title, at } => {
            let d = find_dash(c, &dashboard, &at)?;
            let by = writer(c);
            let stat = Stat { id: id.unwrap_or_default(), label, value, tone, detail, link, trend: vec![], by: None };
            let out = apply_dash(c, Op::Stat { id: d.id.clone(), section: section.clone(), title, stat, by })?;
            say_written(json, &out, &section)
        }
        DashboardCmd::Log { dashboard, section, text, tone, link, title, at } => {
            let d = find_dash(c, &dashboard, &at)?;
            let by = writer(c);
            let entry = Entry { at: 0, text, tone, links: link, by: None };
            let out = apply_dash(c, Op::Log { id: d.id.clone(), section: section.clone(), title, entry, by })?;
            say_written(json, &out, &section)
        }
        DashboardCmd::Remove { dashboard, section, at } => {
            let d = find_dash(c, &dashboard, &at)?;
            let out = apply_dash(c, Op::Remove { id: d.id.clone(), section: section.clone() })?;
            say(json, &out, format!("Took {section} off {}.\n", d.name))
        }
        DashboardCmd::Undo { dashboard, section, version, at } => {
            let d = find_dash(c, &dashboard, &at)?;
            // A version is named by its number, as `history` prints it: one rolled away meanwhile is
            // turned down rather than another put back.
            let out = apply_dash(c, Op::Restore { id: d.id.clone(), section: section.clone(), version })?;
            let by = out.dashboard.as_ref().and_then(|d| d.section(&section)).map(|s| format!(" It's as {} wrote it {}.", s.written.by.words(), ago_words(s.written.at, now_ms()))).unwrap_or_default();
            say(json, &out, format!("Put back an earlier version of {section}.{by}\n"))
        }
        DashboardCmd::History { dashboard, section, at } => {
            let d = find_dash(c, &dashboard, &at)?;
            dash_history(&d, &section, json)
        }
        DashboardCmd::Order { dashboard, sections, at } => {
            let d = find_dash(c, &dashboard, &at)?;
            let out = apply_dash(c, Op::Order { id: d.id.clone(), sections })?;
            let order = out.dashboard.as_ref().map(|d| d.sections.iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            say(json, &out, format!("{}'s sections are in this order: {order}.\n", d.name))
        }
        DashboardCmd::Rename { dashboard, name, at } => {
            let d = find_dash(c, &dashboard, &at)?;
            let out = apply_dash(c, Op::Rename { id: d.id.clone(), name })?;
            let now = out.dashboard.as_ref().map_or(d.name.clone(), |n| n.name.clone());
            say(json, &out, format!("Renamed the dashboard {} to {now}.\n", d.name))
        }
        DashboardCmd::Project { dashboard, to, at } => {
            let d = find_dash(c, &dashboard, &at)?;
            let to = dash_project(c, &DashAt { project: Some(to) })?.ok_or_else(|| anyhow!("Name the project to move it to."))?;
            let out = apply_dash(c, Op::Project { id: d.id.clone(), project: to.clone() })?;
            say(json, &out, format!("Moved {} to {to}.\n", d.name))
        }
        DashboardCmd::Keeper { dashboard, keeper, none, at } => {
            let d = find_dash(c, &dashboard, &at)?;
            let keeper = if none { None } else { Some(keeper_of(&keeper)?.ok_or_else(|| anyhow!("Give --bot, --schedule or --none."))?) };
            let said = keeper_words(keeper.as_ref());
            let asked = if matches!(keeper, Some(Keeper::Bot { .. })) { " The bot is asked to write a section again once it's out of date." } else { "" };
            let out = apply_dash(c, Op::Keeper { id: d.id.clone(), keeper })?;
            say(json, &out, format!("{}'s Refresh {said}.{asked}\n", d.name))
        }
        DashboardCmd::Delete { dashboard, at } => {
            let d = find_dash(c, &dashboard, &at)?;
            let out = apply_dash(c, Op::Delete { id: d.id.clone() })?;
            say(json, &out, format!("Deleted the dashboard {} from {}.\n", d.name, d.project))
        }
        DashboardCmd::Pin { dashboard, at } => pin_dash(c, &dashboard, &at, true, json),
        DashboardCmd::Unpin { dashboard, at } => pin_dash(c, &dashboard, &at, false, json),
        DashboardCmd::Schema => {
            print!("{SCHEMA}");
            Ok(())
        }
    }
}

fn pin_dash(c: &mut Client, dashboard: &str, at: &DashAt, pinned: bool, json: bool) -> Result<()> {
    let d = find_dash(c, dashboard, at)?;
    let out = apply_dash(c, Op::Pin { id: d.id.clone(), pinned })?;
    let line = if pinned { format!("Pinned {} to the sidebar.\n", d.name) } else { format!("Unpinned {}: the sidebar lists it while the Dashboards view shows.\n", d.name) };
    say(json, &out, line)
}

/// Dashboards are an experiment: while it's off the app shows none, so a command that wrote one
/// would do so out of sight.
fn dashboards_on(cfg: &Config) -> Result<()> {
    if !cfg.experimental.dashboards {
        bail!("Dashboards are an experiment, and they're turned off. Your user turns them on in Settings › Experimental, or with `dashboards = true` under `[experimental]` in config.toml.");
    }
    Ok(())
}

fn say(json: bool, v: &impl serde::Serialize, line: String) -> Result<()> {
    if json {
        return print_json(v);
    }
    print!("{line}");
    Ok(())
}

/// What a write says: what it wrote, and whose it replaced when that was another writer's.
fn say_written(json: bool, out: &dashboards::Applied, section: &str) -> Result<()> {
    let d = out.dashboard.as_ref().ok_or_else(|| anyhow!("The dashboard is gone."))?;
    let s = d.section(section).ok_or_else(|| anyhow!("{section} wasn't written."))?;
    let mut line = format!("Wrote {section} ({}) on {}.", held(&s.body.content), d.name);
    if let Some(r) = &out.replaced {
        line.push_str(&format!(" It replaced what {} wrote {}: `codealong dashboard undo {} {section}` puts that back.", r.by.words(), ago_words(r.at, now_ms()), d.id));
    }
    line.push_str(&team_words(out.team.as_deref()));
    say(json, out, format!("{line}\n"))
}

/// What a write to a dashboard its user shares says besides: who else reads it now.
fn team_words(team: Option<&str>) -> String {
    team.map(|project| format!(" Your user shares this dashboard with {project}'s team, who read what's on it: keep what's only your user's off it.")).unwrap_or_default()
}

/// What a section holds, in a few words.
fn held(c: &Content) -> String {
    let n = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    match c {
        Content::Stats { stats } => n(stats.len(), "headline number", "headline numbers"),
        Content::Items { items, .. } => n(items.len(), "item", "items"),
        Content::Feed { entries } => n(entries.len(), "entry", "entries"),
        Content::Note { text } => n(text.lines().count(), "line", "lines"),
        Content::Live { board, .. } => format!("the sessions on the board {board}"),
        Content::Custom { html, .. } => format!("a page of {} KB", html.len().div_ceil(1024)),
    }
}

fn keeper_words(k: Option<&Keeper>) -> String {
    match k {
        Some(Keeper::Bot { id }) => format!("wakes the bot {id}"),
        Some(Keeper::Schedule { id }) => format!("runs the schedule {id}"),
        None => "does nothing".into(),
    }
}

fn keeper_of(k: &KeeperArgs) -> Result<Option<Keeper>> {
    if let Some(name) = &k.bot {
        let file = crate::bots::load()?;
        let bot = file.find(name).ok_or_else(|| anyhow!("There's no bot named {}. `codealong bot list` lists them.", name.trim()))?;
        return Ok(Some(Keeper::Bot { id: bot.id.clone() }));
    }
    if let Some(name) = &k.schedule {
        let file = crate::schedules::load()?;
        let s = file.find(name).ok_or_else(|| file.missing(name))?;
        return Ok(Some(Keeper::Schedule { id: s.id.clone() }));
    }
    Ok(None)
}

/// Who's writing: the session running this, else the schedule whose command it is, else you.
fn writer(c: &mut Client) -> Writer {
    if let Ok((Some(key), _)) = super::whoami::find_me(c) {
        let session = c.board().ok().and_then(|b| b.lanes.iter().flat_map(|l| &l.sessions).find(|s| s.key == key).cloned());
        let (title, bot) = session.map(|s| (s.title.clone(), s.bot.map(|b| b.slug))).unwrap_or_default();
        return Writer::Session { key, title, bot };
    }
    if let Some(id) = std::env::var("CODEALONG_SCHEDULE").ok().filter(|s| !s.trim().is_empty()) {
        let name = crate::schedules::load().ok().and_then(|f| f.find(&id).map(|s| s.name.clone())).unwrap_or_else(|| id.clone());
        return Writer::Schedule { id, name };
    }
    Writer::You
}

/// The project a command is about, as `codealong board` has it: --project as the app names it
/// (`all` for All projects), else the project of the worktree the current folder is in.
fn dash_project(c: &mut Client, at: &DashAt) -> Result<Option<String>> {
    board_project(c, &BoardAt { project: at.project.clone() })
}

/// The dashboard a command names: by its id, by its name in the project it's about, or, but with
/// --project given, by a name only one project has. A name none has is turned down, saying what
/// there is: only `new` makes one.
fn find_dash(c: &mut Client, name: &str, at: &DashAt) -> Result<Dashboard> {
    let project = dash_project(c, at)?;
    let scan = dashboards::scan();
    say_unread(&scan.unread);
    dash_named(name, project.as_deref(), at.project.is_some(), scan.dashboards)
}

/// Says, on stderr, what in the folder doesn't read and so is left out.
fn say_unread(unread: &[(String, String)]) {
    for (file, why) in unread {
        let what = if file.is_empty() { "Part of the dashboards folder".to_string() } else { format!("dashboards/{file}") };
        eprintln!("{what} doesn't read, so it's left out: {why}");
    }
}

/// `strict`: the project was named, and a dashboard of another project of that name isn't it.
fn dash_named(name: &str, project: Option<&str>, strict: bool, all: Vec<Dashboard>) -> Result<Dashboard> {
    let name = name.trim();
    if let Some(d) = all.iter().find(|d| d.id == name) {
        return Ok(d.clone());
    }
    let named = |d: &&Dashboard| d.name.eq_ignore_ascii_case(name);
    if let Some(d) = project.and_then(|p| all.iter().filter(|d| d.project == p).find(named)) {
        return Ok(d.clone());
    }
    let hits: Vec<&Dashboard> = all.iter().filter(|d| !strict || project.is_none_or(|p| d.project == p)).filter(named).collect();
    match hits.as_slice() {
        [one] => Ok((*one).clone()),
        [] => {
            let there: Vec<&str> = all.iter().filter(|d| project.is_none_or(|p| d.project == p)).map(|d| d.name.as_str()).collect();
            let listed = if there.is_empty() { "none yet".to_string() } else { there.join(", ") };
            bail!("There's no dashboard {name}{}: there's {listed}. Only `codealong dashboard new` makes one, once your user wants it.", project.map(|p| format!(" in {p}")).unwrap_or_default())
        }
        many => bail!("{} projects have a dashboard called {name}: give --project, or its id ({}).", many.len(), many.iter().map(|d| d.id.as_str()).collect::<Vec<_>>().join(", ")),
    }
}

/// Makes a change: through the server when it runs, so the windows show it at once, else in the
/// file.
fn apply_dash(c: &mut Client, op: Op) -> Result<dashboards::Applied> {
    c.note();
    if c.app.is_none() {
        return dashboards::apply(op, now_ms());
    }
    c.call_server_typed("dashboard_op", serde_json::json!({ "op": op })).map_err(|e| {
        if e.to_string().starts_with(server::UNKNOWN_REQUEST) {
            anyhow!("The Codealong that's running is older than this command and has no dashboards. Update it, or quit it and open it again.")
        } else {
            e
        }
    })
}

fn dash_list(c: &mut Client, at: &DashAt, json: bool) -> Result<()> {
    let project = dash_project(c, at)?.ok_or_else(|| anyhow!("Give --project (or `all`): this folder isn't in a worktree of a project."))?;
    say_unread(&dashboards::scan().unread);
    let mut listed = dashboards::list(&project, now_ms());
    let told = say_teams(c, &project, &mut listed);
    if json {
        return print_json(&listed);
    }
    if listed.is_empty() {
        println!("{project} has no dashboards. `codealong dashboard new <name>` makes one, once your user wants it.");
        return Ok(());
    }
    let rows = listed
        .iter()
        .map(|l| vec![l.id.clone(), l.name.clone(), l.project.clone(), keeper_words(l.keeper.as_ref()), l.sections.to_string(), l.flagged.to_string(), l.stale.to_string(), team_column(l, told).into()])
        .collect();
    println!("{}", table_text(&["ID", "NAME", "PROJECT", "REFRESH", "SECTIONS", "FLAGGED", "STALE", "TEAM"], rows));
    Ok(())
}

/// Whether a team has it: `?` when the server didn't say (`told`), which isn't that none does.
fn team_column(l: &dashboards::Listed, told: bool) -> &'static str {
    match l.team {
        Some(dashboards::InTeam::Shared { .. }) => "shared",
        _ if !told => "?",
        _ => "-",
    }
}

/// Says of each dashboard how it stands with its project's team, which only the server knows.
/// Whether it did: not with none running (an agent's sandbox), nor from an older one.
fn say_teams(c: &mut Client, project: &str, listed: &mut [dashboards::Listed]) -> bool {
    if c.app.is_none() {
        return false;
    }
    let Ok(there) = c.call_server_typed::<Vec<dashboards::Listed>>("dashboards_list", serde_json::json!({ "project": project })) else { return false };
    for l in listed {
        l.team = there.iter().find(|t| t.id == l.id).and_then(|t| t.team.clone());
    }
    true
}

fn dash_show(d: &Dashboard, section: Option<&str>, json: bool) -> Result<()> {
    if let Some(id) = section {
        let s = d.section(id).ok_or_else(|| anyhow!("{} has no section {id}. Its sections are {}.", d.name, d.sections.iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join(", ")))?;
        return print_json(&s.body);
    }
    if json {
        return print_json(d);
    }
    let now = now_ms();
    println!("{} ({}) · Refresh {} · updated {}", d.name, d.project, keeper_words(d.keeper.as_ref()), ago_words(d.updated_at, now));
    if d.sections.is_empty() {
        println!("No sections yet: `codealong dashboard put` writes one.");
    }
    for s in &d.sections {
        let stale = if s.stale(now) { format!(" · STALE (it says it's written every {})", s.body.stale_after.as_deref().unwrap_or_default()) } else { String::new() };
        println!("  {} · {} · \"{}\" · {} · by {} {}{stale}", s.id, s.body.content.kind(), s.body.title, held(&s.body.content), s.written.by.words(), ago_words(s.written.at, now));
    }
    Ok(())
}

fn dash_history(d: &Dashboard, section: &str, json: bool) -> Result<()> {
    let s = d.section(section).ok_or_else(|| anyhow!("{} has no section {section}.", d.name))?;
    if json {
        return print_json(&serde_json::json!({ "now": { "written": s.written, "body": s.body }, "versions": s.history }));
    }
    let now = now_ms();
    println!("version {} (now): {} · by {} {}", s.written.rev, held(&s.body.content), s.written.by.words(), ago_words(s.written.at, now));
    for v in s.history.iter().rev() {
        println!("version {}: {} · by {} {}", v.written.rev, held(&v.body.content), v.written.by.words(), ago_words(v.written.at, now));
    }
    if s.history.is_empty() {
        println!("No earlier versions.");
    }
    Ok(())
}

fn dash_put(c: &mut Client, a: PutArgs, json: bool) -> Result<()> {
    let d = find_dash(c, &a.dashboard, &a.at)?;
    let section = a.section.trim().to_string();
    check::section_id(&section)?;
    let text = read_text(None, a.file.clone())?;
    let data = read_text(None, a.data.clone())?;
    let body = body_from(text.as_deref(), data.as_deref(), &a)?;
    let by = writer(c);
    let out = apply_dash(c, Op::Put { id: d.id.clone(), section: section.clone(), body, by })?;
    say_written(json, &out, &section)
}

/// A section from what `put` was given: its JSON (a section, its content alone, or with --kind
/// what that kind holds), with the options over it.
fn body_from(text: Option<&str>, data: Option<&str>, a: &PutArgs) -> Result<Body> {
    let mut body = match a.kind {
        Some(kind) => Body { title: String::new(), width: Width::Auto, source: None, stale_after: None, content: content_of_kind(kind, text, data, a)? },
        None => {
            let text = text.ok_or_else(|| anyhow!("Give the section as JSON with --file (a path, or - for stdin), or --kind with what it holds."))?;
            section_json(text)?
        }
    };
    if let Some(t) = &a.title {
        body.title = t.clone();
    }
    if let Some(w) = a.width {
        body.width = w;
    }
    if a.source.is_some() {
        body.source = a.source.clone();
    }
    if a.stale_after.is_some() {
        body.stale_after = a.stale_after.clone();
    }
    if let (Some(g), Content::Items { group_by, .. }) = (a.group_by, &mut body.content) {
        *group_by = g;
    }
    Ok(body)
}

/// A section as JSON: whole (with `content`), or its content alone, the section's own fields
/// beside its `kind`.
fn section_json(text: &str) -> Result<Body> {
    let v: Value = serde_json::from_str(text).context("reading the section's JSON")?;
    let Value::Object(mut map) = v else { bail!("A section is a JSON object: {{\"title\": …, \"content\": {{\"kind\": …}}}}.") };
    if map.contains_key("content") {
        return serde_json::from_value(Value::Object(map)).map_err(|e| anyhow!("That isn't a section `put` can read: {e}. `codealong dashboard schema` shows the shapes."));
    }
    let mut outer = serde_json::Map::new();
    for key in ["title", "width", "source", "staleAfter"] {
        if let Some(v) = map.remove(key) {
            outer.insert(key.into(), v);
        }
    }
    outer.insert("content".into(), Value::Object(map));
    serde_json::from_value(Value::Object(outer)).map_err(|e| anyhow!("That isn't a section `put` can read: {e}. `codealong dashboard schema` shows the shapes."))
}

fn content_of_kind(kind: KindArg, text: Option<&str>, data: Option<&str>, a: &PutArgs) -> Result<Content> {
    let need = |what: &str| text.ok_or_else(|| anyhow!("Give {what} with --file (a path, or - for stdin)."));
    let list = |what: &str| -> Result<Value> {
        let v: Value = serde_json::from_str(need(what)?).with_context(|| format!("reading {what}"))?;
        Ok(v)
    };
    let parse = |v: Value| serde_json::from_value::<Content>(v).map_err(|e| anyhow!("That isn't what `put --kind` reads: {e}. `codealong dashboard schema` shows the shapes."));
    match kind {
        KindArg::Stats => parse(serde_json::json!({ "kind": "stats", "stats": listed(list("the headline numbers")?, "stats")? })),
        KindArg::Items => parse(serde_json::json!({ "kind": "items", "items": listed(list("the items")?, "items")? })),
        KindArg::Feed => parse(serde_json::json!({ "kind": "feed", "entries": listed(list("the entries")?, "entries")? })),
        KindArg::Note => Ok(Content::Note { text: need("the note's Markdown")?.trim_end().to_string() }),
        KindArg::Live => Ok(Content::Live { board: a.board.clone().ok_or_else(|| anyhow!("A live section needs --board: one of the project's boards, by its name or id."))?, since: a.since.clone() }),
        KindArg::Custom => {
            let data = match data {
                Some(d) => serde_json::from_str(d).context("reading the custom section's data")?,
                None => Value::Null,
            };
            Ok(Content::Custom { html: need("the page's HTML")?.to_string(), data })
        }
    }
}

/// A list given as an array, or as an object holding one under `key`. Anything else, a
/// collector's error say, is turned down rather than taken for an empty list, which would write
/// over what the section shows.
fn listed(v: Value, key: &str) -> Result<Value> {
    match v {
        Value::Array(_) => Ok(v),
        Value::Object(mut m) => match m.remove(key) {
            Some(list @ Value::Array(_)) => Ok(list),
            _ => bail!("--kind {key} reads a list, or an object holding one under `{key}`; this object has none: {}. Nothing was written.", crate::util::one_line(&Value::Object(m).to_string(), 200)),
        },
        other => bail!("--kind {key} reads a list, not {}. Nothing was written.", crate::util::one_line(&other.to_string(), 200)),
    }
}

/// `codealong dashboard schema`.
const SCHEMA: &str = r#"A section, as `put --file` takes it and `show --section` prints it:

  {"title": "Vulnerabilities", "width": "auto|full|half|third|twoThirds",
   "source": "GitHub alerts on 6 repos", "staleAfter": "26h",
   "content": {"kind": …, …}}

Every field but content is optional; the content alone ({"kind": …}) will do, its section's
fields beside its kind. With --kind, --file holds only what that kind lists or says.

stats: headline numbers, 1 to 12. A value that's a number is kept in a history the app draws.
  {"kind": "stats", "stats": [{"id": "open", "label": "Open vulnerabilities", "value": 7,
    "tone": "good|info|warn|bad", "detail": "2 critical · 3 high", "link": "https://…",
    "trend": [4, 5, 7]}]}

items: what a section lists, up to 500: obligations, vulnerabilities, findings.
  {"kind": "items", "groupBy": "none|due|severity|status|group", "items": [{
    "id": "ghsa-x", "title": "Webhooks are sent unsigned", "sub": "northwind-api · pen test",
    "detail": "Markdown, shown when it's picked", "severity": "critical|high|medium|low",
    "status": "open|inProgress|blocked|waiting|done", "tone": "bad", "due": "2026-12-15",
    "since": "2026-11-28", "group": "Next 14 days", "tags": ["northwind-api"],
    "links": ["https://…", "pr:owner/name#57", "session:<key>", "todo:<id>"],
    "flag": true, "log": [{"at": "Nov 28", "text": "Found in the pen test"}]}]}
  An item flagged is counted on the dashboard's entry in the sidebar.

feed: what happened, the latest last; `log` adds one entry at a time.
  {"kind": "feed", "entries": [{"at": "2026-12-04T09:00:00Z", "text": "Rotated the deploy keys",
    "tone": "good", "links": ["pr:owner/name#398"]}]}

note: Markdown.
  {"kind": "note", "text": "**One new critical since yesterday.** …"}

live: the sessions on one of the project's boards, worked out by the app as they change.
  {"kind": "live", "board": "Security", "since": "7d"}

custom: a page you draw, in a sandboxed frame that can't reach the network or Codealong. It's given
  `data` and the app's colors; window.codealong has data, onData(fn), open(url),
  show("pr:…|session:…|todo:…") and start(prompt), which puts a prompt in the quick panel for
  your user to send; the window asks your user before doing any of them. CSS variables --ink, --ink-2, --ink-3, --surface, --line, --chart-1…6 and
  the tones' --good, --info, --warn, --bad are set on :root.
  {"kind": "custom", "html": "<div id=chart></div><script>…</script>", "data": {…}}

Links are https://…, pr:owner/name#12, session:<key> or todo:<id>.
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn dash(id: &str, name: &str, project: &str) -> Dashboard {
        Dashboard { id: id.into(), name: name.into(), project: project.into(), keeper: None, sections: vec![], created_at: 0, updated_at: 0, pinned: false, extra: Default::default() }
    }

    #[test]
    fn a_dashboard_is_named_by_its_id_or_its_name_and_a_name_none_has_is_turned_down() {
        let all = vec![dash("d-1", "Security", "Northwind"), dash("d-2", "Security", "Atlas"), dash("d-3", "Release health", "Atlas")];
        assert_eq!(dash_named("d-2", None, false, all.clone()).unwrap().id, "d-2");
        assert_eq!(dash_named("security", Some("Atlas"), false, all.clone()).unwrap().id, "d-2");
        assert_eq!(dash_named("Release health", Some("Northwind"), false, all.clone()).unwrap().id, "d-3", "from a folder of Northwind, a name only one project has");
        let named = dash_named("Release health", Some("Northwind"), true, all.clone()).unwrap_err().to_string();
        assert!(named.contains("There's no dashboard Release health in Northwind"), "with --project Northwind, Atlas's isn't it: {named}");
        let two = dash_named("Security", None, false, all.clone()).unwrap_err().to_string();
        assert!(two.contains("2 projects have a dashboard called Security"), "{two}");
        let none = dash_named("Secruity", Some("Northwind"), false, all).unwrap_err().to_string();
        assert!(none.contains("There's no dashboard Secruity in Northwind: there's Security.") && none.contains("Only `codealong dashboard new` makes one"), "{none}");
    }

    #[test]
    fn a_write_to_a_dashboard_a_team_has_says_who_reads_it() {
        assert_eq!(team_words(None), "");
        assert!(team_words(Some("Northwind")).contains("Northwind's team"));
        // With no server to ask, that nothing is known of it isn't that no team has it.
        let mut l = dash("d-1", "Security", "Northwind").listed(0);
        assert_eq!((team_column(&l, true), team_column(&l, false)), ("-", "?"));
        l.team = Some(dashboards::InTeam::Shared { trouble: None });
        assert_eq!(team_column(&l, true), "shared");
    }

    fn put_args(kind: Option<KindArg>) -> PutArgs {
        PutArgs { dashboard: "Security".into(), section: "vulns".into(), file: None, kind, title: None, width: None, source: None, stale_after: None, group_by: None, board: None, since: None, data: None, at: DashAt::default() }
    }

    #[test]
    fn put_reads_a_section_whole_its_content_alone_or_what_its_kind_lists() {
        let whole = body_from(Some(r#"{"title": "Vulns", "staleAfter": "26h", "content": {"kind": "note", "text": "hi"}}"#), None, &put_args(None)).unwrap();
        assert_eq!((whole.title.as_str(), whole.stale_after.as_deref()), ("Vulns", Some("26h")));
        let flat = body_from(Some(r#"{"kind": "items", "title": "Vulns", "groupBy": "severity", "items": [{"title": "A", "severity": "high"}]}"#), None, &put_args(None)).unwrap();
        assert_eq!(flat.title, "Vulns");
        assert!(matches!(&flat.content, Content::Items { items, group_by: GroupBy::Severity } if items.len() == 1));
        let mut a = put_args(Some(KindArg::Items));
        a.group_by = Some(GroupBy::Due);
        a.title = Some("Upcoming".into());
        let listed = body_from(Some(r#"[{"title": "Access review", "due": "2026-12-15"}]"#), None, &a).unwrap();
        assert!(matches!(&listed.content, Content::Items { group_by: GroupBy::Due, .. }));
        assert_eq!(listed.title, "Upcoming");
        let note = body_from(Some("**Hi**\n"), None, &put_args(Some(KindArg::Note))).unwrap();
        assert_eq!(note.content, Content::Note { text: "**Hi**".into() });
        let custom = body_from(Some("<p>hi</p>"), Some(r#"{"n": 3}"#), &put_args(Some(KindArg::Custom))).unwrap();
        assert_eq!(custom.content, Content::Custom { html: "<p>hi</p>".into(), data: serde_json::json!({ "n": 3 }) });
        assert!(body_from(None, None, &put_args(Some(KindArg::Live))).unwrap_err().to_string().contains("needs --board"));
        // A collector's error isn't an empty list.
        let error = body_from(Some(r#"{"error": "rate limited"}"#), None, &put_args(Some(KindArg::Items))).unwrap_err().to_string();
        assert!(error.contains("this object has none") && error.contains("rate limited") && error.contains("Nothing was written"), "{error}");
        assert!(body_from(Some("null"), None, &put_args(Some(KindArg::Items))).is_err());
        let held = body_from(Some(r#"{"items": [{"title": "A"}]}"#), None, &put_args(Some(KindArg::Items))).unwrap();
        assert!(matches!(&held.content, Content::Items { items, .. } if items.len() == 1));
        let wrong = body_from(Some(r#"{"kind": "chart"}"#), None, &put_args(None)).unwrap_err().to_string();
        assert!(wrong.contains("dashboard schema"), "{wrong}");
    }
}
