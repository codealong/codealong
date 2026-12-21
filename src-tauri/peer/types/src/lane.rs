//! Worktrees (lanes) and their git, PR, cleanup, preview and device state, as every device sees
//! them (`model::Lane`). Re-exported from `model.rs`, so every path that names them stays as it
//! was and the generated wire types don't change.

use serde::{Deserialize, Serialize};

use crate::model::{Bay, Merge, Origin, PrState, Session, Status};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Checks {
    pub passed: u32,
    pub failed: u32,
    pub pending: u32,
    pub skipped: u32,
    /// Names of failing checks.
    pub failing: Vec<String>,
}

/// A label of yours, which todos and sessions wear: kept with the todos on each device
/// (todos.json), by an id of its own so it can be renamed.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Label {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// One of the label colors (todos.rs `LABEL_COLORS`); any other is gray.
    #[serde(default)]
    pub color: String,
}

/// A label on a PR, as its repo on GitHub defines it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PrLabel {
    pub name: String,
    /// Its color as GitHub keeps it, six hex digits in lowercase without the `#`; empty when
    /// GitHub gave none that reads as one.
    pub color: String,
    /// What it's for, when the repo says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Pr {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub state: PrState,
    pub checks: Checks,
    pub merge: Merge,
    pub updated_at: i64,
    pub merged_at: Option<i64>,
    pub closed_at: Option<i64>,
    /// It's approved, but by approvals of an earlier commit than the one it's at, which GitHub
    /// still counts where the repo doesn't dismiss them when commits come. Builds before
    /// 2026-10-20 don't send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub stale_approval: Option<StaleApproval>,
}

/// Approvals a PR has from before its latest commits (codealong's github.rs `stale_approval_of`):
/// GitHub counts them toward its review, and a merge would take in commits none of them saw.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StaleApproval {
    /// Who gave them, by login.
    pub by: Vec<String>,
    /// The commit the latest of them was of.
    pub commit: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GitInfo {
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// Uncommitted files, untracked included.
    pub dirty: u32,
    pub last_commit: Option<String>,
    pub last_commit_at: Option<i64>,
    /// Lines added and removed against the merge base with the default branch.
    pub added: Option<u32>,
    pub removed: Option<u32>,
    /// The default branch on the remote (`origin/main`), and how far HEAD has moved from it,
    /// whatever the branch tracks: commits only HEAD has (`base_ahead`) and commits only it has
    /// (`base_behind`). Other Macs' older versions don't send these.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub base: Option<String>,
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub base_ahead: Option<u32>,
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub base_behind: Option<u32>,
    /// When the worktree last took new work, from its HEAD's reflog (`git::reset_at`): another
    /// branch checked out, or its branch reset or made afresh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_at: Option<i64>,
    /// Commits HEAD has that no remote branch has (`git rev-list HEAD --not --remotes`, Claude
    /// Code's own rule for a worktree it removes): they'd go with the worktree. None count when
    /// their change is in the default branch already, as a squash merge leaves a branch's
    /// commits (`git::unpushed_by`). Other Macs' older versions don't send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpushed: Option<u32>,
    /// Why the worktree is locked (`git worktree lock`), when it is: Claude Code locks the one a
    /// session of its runs in, `claude session <name> (pid <n> start <time>)`, and a session that
    /// was hung up on leaves its lock behind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub id: String,
    pub icon: String,
    pub label: String,
    pub detail: Option<String>,
    pub kbd: Option<Vec<String>>,
    pub disabled: bool,
    /// `session`, `lane` or `pr`.
    pub group: String,
}

/// The project of worktrees in none of a device's projects. Such a lane is listed like any
/// project's, in All projects too, while it holds a session you haven't archived, and stays off
/// the board (`hidden`) without one; a device that has the repo in a project puts it there.
pub const ELSEWHERE: &str = "Elsewhere";

#[derive(Serialize, Deserialize, Clone, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Lane {
    /// The worktree path, which is also its identity.
    pub id: String,
    pub project: String,
    pub repo: String,
    /// `owner/name` on GitHub.
    pub repo_slug: Option<String>,
    /// What GitHub calls the repo now, when that isn't `repo_slug`: the repo or its owner was
    /// renamed, and the remote still has the old name, which GitHub redirects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_slug_now: Option<String>,
    pub path: String,
    pub callsign: String,
    pub origin: Origin,
    pub branch: Option<String>,
    /// Short commit when the HEAD is detached.
    pub detached: Option<String>,
    pub bay: Bay,
    pub glyph: Status,
    pub parked: bool,
    /// An Elsewhere lane with no session you haven't archived stays off the board.
    pub hidden: bool,
    /// One sentence; backtick spans render as code, `{ago:<ms>}` and `{for:<ms>}` as live times.
    pub headline: String,
    pub detail: Option<String>,
    pub sessions: Vec<Session>,
    pub pr: Option<Pr>,
    pub git: Option<GitInfo>,
    pub last_activity: i64,
    /// Jev reads every session here as finished, and nothing is running (`[decisions] sessions`): a
    /// worktree that may be ready to clean up.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub looks_finished: bool,
    pub targets: Vec<Target>,
    pub default_target: Option<String>,
    /// The device it's on, when that's another of your devices (peers.rs); none for this
    /// device's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub device: Option<DeviceTag>,
    /// Whose it is, when it's a teammate's: their shared work in a project team, which the windows
    /// list beside yours to read and comment on, never to act on (the engine's
    /// sharing/teamlanes.rs). None for your own, on any of your devices. It never goes on a board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub teammate: Option<TeammateTag>,
    /// The app it serves, to open in the browser: the URL set for it, or a page a server in its
    /// folder serves. Only this device's own, since the link only opens here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub preview: Option<Preview>,
    /// What it holds, for a worktree that takes one piece of work after another (reusable: its
    /// menu's Reuse for new work, or a main checkout left as it is). None for one kept for a
    /// single piece of work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reuse: Option<Reuse>,
    /// Not marked either way, but its branch has carried several merged PRs: Settings suggests
    /// making it reusable (`board::looks_reusable`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub looks_reusable: bool,
    /// Codealong's own chats (the engine's `config::chats_dir`): a session started here gets a
    /// folder of its own in it, for a question that belongs to none of your projects. It's on
    /// the board with no sessions too, hidden, so there's always one to start in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starts_chats: bool,
    /// The folder an app keeps the chats it starts with no folder of yours in (the engine's
    /// `chat_roots`), Codealong's own among them: its sessions are listed together for having no
    /// folder of yours, not for working on one thing, so they don't share a worktree.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub chats: bool,
    /// Codealong's own source: the worktree holds the Codealong app's `src-tauri/tauri.conf.json`
    /// (the engine's improve.rs). Improve Codealong starts its sessions here, on every device.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub codealong: bool,
    /// Whether it can be removed with nothing in it lost, and why not when it can't
    /// (`board::cleanup`): its menu's Clean up worktree. None until its git is read, and from
    /// another Mac's Codealong of before 2026-10-12.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup: Option<Cleanup>,
}

/// What in a worktree no remote has (`api::Removal::lost`): its uncommitted and untracked files and
/// its commits on no remote, the first few of each by name, and how many there are in all.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct Lost {
    /// Files by their path in the worktree, as git status lists them.
    pub files: Vec<String>,
    pub file_count: u32,
    /// Commits by subject, newest first.
    pub commits: Vec<String>,
    pub commit_count: u32,
    /// What Delete worktree is asked with (`api::params::Remove::seen`): the worktree as this was
    /// read, its HEAD and its counts. One that changed since stays, to be looked at again.
    pub stamp: String,
}

/// Whether a worktree can go (`Lane::cleanup`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Cleanup {
    /// Nothing in it would be lost: no uncommitted files, no commit only it has, nothing running
    /// in it.
    pub ok: bool,
    /// Why it stays, in a few words ("3 uncommitted files"); empty when it can go.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

impl Lane {
    /// A worktree of which only where it is and whose it is are known: its folder, which is
    /// also its id, its project and its repo. Idle, with no branch, sessions, PR or git state,
    /// and nothing said of how it was made. Whatever builds a lane says what it knows and takes
    /// the rest from here (`..Lane::new(…)`), so a new field's neutral value goes here and
    /// nowhere else.
    pub fn new(path: &str, project: &str, repo: &str) -> Lane {
        Lane {
            id: path.to_string(),
            project: project.to_string(),
            repo: repo.to_string(),
            repo_slug: None,
            repo_slug_now: None,
            path: path.to_string(),
            callsign: String::new(),
            origin: Origin::Other,
            branch: None,
            detached: None,
            bay: Bay::Idle,
            glyph: Status::Idle,
            parked: false,
            hidden: false,
            headline: String::new(),
            detail: None,
            sessions: Vec::new(),
            pr: None,
            git: None,
            last_activity: 0,
            looks_finished: false,
            targets: Vec::new(),
            default_target: None,
            device: None,
            teammate: None,
            preview: None,
            reuse: None,
            looks_reusable: false,
            starts_chats: false,
            chats: false,
            codealong: false,
            cleanup: None,
        }
    }
}

/// What a reusable worktree holds (`board::reuse_of`).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Reuse {
    /// No work: nothing uncommitted or unlanded, and no agent at work. New work can start here.
    Free,
    /// Work under way: uncommitted changes, commits that haven't landed, or an agent at work.
    Open,
    /// Its PR is open.
    Review,
    /// Its PR merged and nothing has changed since: new work can start once it's back on the
    /// default branch.
    Landed,
}

/// A worktree's app: where it opens, and the server behind it while one runs.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    /// The URL set for the worktree (`codealong preview set`, or its menu), or
    /// `http://localhost:<port>` for a page a server in its folder serves.
    pub url: String,
    /// The URL was set for it; false when it's a page found serving there.
    pub set: bool,
    /// The port given with the URL: which of the worktree's servers is the app.
    pub port: Option<u16>,
    /// The server that serves it, while one listens in the worktree's folder; none when the app
    /// isn't running.
    pub server: Option<PreviewServer>,
    /// The Chrome profile it opens in: the worktree's own, or else its project's
    /// (`chrome_profile` in config.toml). None opens it in the default browser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chrome_profile: Option<String>,
    /// The profile was set for the worktree, not taken from its project.
    #[serde(default)]
    pub chrome_profile_set: bool,
}

/// A process listening on a TCP port, whose folder is in the worktree.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PreviewServer {
    pub pid: u32,
    pub port: u16,
    /// The process's name, such as `node`.
    pub name: String,
    /// The page's `<title>`.
    pub title: Option<String>,
    /// When the process started.
    pub started_at: i64,
    /// The key of the session whose command started it.
    pub session: Option<String>,
}

/// Whose a teammate's lane is (`Lane::teammate`): their name and the person it stands for, and
/// where what's said about its sessions goes, the team's room and the computer that shares them.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeammateTag {
    /// Their name in the team, as its Members list says it.
    pub name: String,
    /// The person, one for all their linked computers: what the windows' people filter picks.
    pub person: String,
    /// The team's room, and the member (one of their computers) whose feed it came in.
    pub room: String,
    pub owner: String,
    /// That computer isn't connected: what shows is the last it shared.
    pub offline: bool,
}

/// Which of your other devices a lane is on, as the windows mark it: its name, its short id, the
/// color you gave it (or the one its key picks), and whether it's connected now.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeviceTag {
    pub name: String,
    pub short: String,
    /// One of the label colors: gray, red, pink, purple, indigo, blue, teal, green.
    pub color: String,
    pub online: bool,
    pub last_seen: Option<i64>,
}
