//! What a team's file in a repo (`.codealong/config.toml`) sets, as the board has it, and each
//! repo's settings put together from it and yours: the engine's teamfile.rs reads the files.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::config_types::{pull_requests_for, repo_key, reviews_for, NudgeAbout, PullRequestsCfg, RepoCfg, ReviewsCfg, Verdict};
use crate::core::PrItem;

/// What a team's file sets.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamCfg {
    /// Added to what the reviewer of a PR here that waits on your review is told (`[reviews]`).
    pub review_instructions: String,
    /// Added to what the reviewer of a PR of yours here is told (`[reviews.own]`).
    pub own_review_instructions: String,
    /// Verdicts never submitted as anyone's review here, whatever their `[reviews] submit` says.
    pub never_submit: Vec<Verdict>,
    /// What a nudge tells a PR's session about, for everyone.
    pub nudge_about: Option<NudgeAbout>,
    /// Its PRs waiting on your review go ahead of the sessions that need you, for everyone
    /// (`[pull_requests] reviews_first`).
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub reviews_first: Option<bool>,
    /// What the team suggests each person turns on, for them to take or not.
    pub suggests: RepoCfg,
    /// It suggests they let their agents ask teammates about its pull requests (`[team] agents_ask`):
    /// apart from `suggests`, as that's a switch of their project's team on each computer, not
    /// config.toml's.
    #[serde(default)]
    pub suggests_asking: bool,
}

/// A branch's team file as the windows get it (`Board::team_files`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamFile {
    /// `owner/name`.
    pub repo: String,
    pub branch: String,
    /// It's the repo's default branch, which Settings shows.
    pub default: bool,
    /// The commit it was read at.
    pub commit: String,
    /// What it sets; none when it goes unused (`error`).
    pub settings: Option<TeamCfg>,
    /// Why it goes unused.
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub error: Option<String>,
    /// Keys it has that this Codealong passed over.
    pub skipped: Vec<String>,
    /// What it suggests that isn't how things go for you in its repo now: what Use them would
    /// change (`config::suggestions_left`). Set by the engine.
    pub offers: RepoCfg,
    /// Use them would let this computer's agents ask teammates about its pull requests: the file
    /// suggests it, and a team here that shares the repo has it off. Set by the engine.
    #[serde(default)]
    pub offers_asking: bool,
}

/// Each repo's settings where they aren't yours everywhere, for what acts on its pull requests:
/// your `[repos]` tables, and what the team files read set (`TeamFiles::settings`). The rules
/// that put them together are config_types.rs's (`reviews_for`, `pull_requests_for`).
#[derive(Debug, Clone, Default)]
pub struct RepoSettings {
    /// Your tables, by key (`github.com/owner/name`).
    pub mine: BTreeMap<String, RepoCfg>,
    /// What each team file read sets, by repo slug and branch.
    pub team: HashMap<(String, String), TeamCfg>,
    /// Each repo's default branch, for a PR that names no base.
    pub defaults: HashMap<String, String>,
    /// The branches read, by repo slug and branch, with a file or without one (`pending`).
    pub read: HashSet<(String, String)>,
    /// The repos checked out here, whose files are read.
    pub here: HashSet<String>,
    /// Nothing has been read yet: the engine has only just started.
    pub unread: bool,
}

impl RepoSettings {
    /// What a board as it's sent holds of these: your tables (`Board::repos`) and the team files
    /// read (`Board::team_files`), for a reader of a sent board, which doesn't get them (the
    /// `codealong` command). Enough for how each repo's settings go, as the windows work them out
    /// (repoSettings.ts), though not whether a repo's are still to be read (`pending`).
    pub fn sent(mine: &BTreeMap<String, RepoCfg>, files: &[TeamFile]) -> RepoSettings {
        let team = files.iter().filter_map(|f| Some(((f.repo.clone(), f.branch.clone()), f.settings.clone()?))).collect();
        let defaults = files.iter().filter(|f| f.default).map(|f| (f.repo.clone(), f.branch.clone())).collect();
        RepoSettings { mine: mine.clone(), team, defaults, ..RepoSettings::default() }
    }

    /// Whether what `pr`'s repo's team says hasn't been read yet: nothing has been read since
    /// Codealong started, or its repo is checked out here and its base branch hasn't been read
    /// (with a file or without). What the team sets for a review (words for its reviewer, verdicts
    /// never submitted) goes for it, so it waits for this (autoreview/scheduling.rs `due`).
    pub fn pending(&self, pr: &PrItem) -> bool {
        if self.unread {
            return true;
        }
        if !self.here.contains(&pr.repo_slug) {
            return false;
        }
        match pr.base.as_deref().or_else(|| self.defaults.get(&pr.repo_slug).map(String::as_str)) {
            Some(branch) => !self.read.contains(&(pr.repo_slug.clone(), branch.to_string())),
            None => false,
        }
    }

    /// The team's settings for a PR into `base` of repo `slug`: its base branch's file.
    pub fn team_of(&self, slug: &str, base: Option<&str>) -> Option<&TeamCfg> {
        let branch = base.or_else(|| self.defaults.get(slug).map(String::as_str))?;
        self.team.get(&(slug.to_string(), branch.to_string()))
    }

    /// Your table for repo `slug`.
    pub fn mine_of(&self, slug: &str) -> Option<&RepoCfg> {
        self.mine.get(&repo_key(slug))
    }

    /// What's been read and which repos are here, in order, for telling a board from the last
    /// (engine/publish.rs `board_hash`): none of it is sent to the windows, and a branch read without a
    /// file changes nothing that is, yet what waits on it (`pending`) goes on once it's read.
    pub fn readiness(&self) -> (bool, Vec<&(String, String)>, Vec<&String>, Vec<(&String, &String)>) {
        let mut read: Vec<_> = self.read.iter().collect();
        read.sort();
        let mut here: Vec<_> = self.here.iter().collect();
        here.sort();
        let mut defaults: Vec<_> = self.defaults.iter().collect();
        defaults.sort();
        (self.unread, read, here, defaults)
    }

    /// `[reviews]` as it goes for `pr`, `global` itself where nothing's set for its repo.
    pub fn reviews<'a>(&self, global: &'a ReviewsCfg, pr: &PrItem) -> Cow<'a, ReviewsCfg> {
        match (self.team_of(&pr.repo_slug, pr.base.as_deref()), self.mine_of(&pr.repo_slug)) {
            (None, None) => Cow::Borrowed(global),
            (team, mine) => Cow::Owned(reviews_for(global, team, mine)),
        }
    }

    /// `[pull_requests]` as it goes for `pr`.
    pub fn pull_requests<'a>(&self, global: &'a PullRequestsCfg, pr: &PrItem) -> Cow<'a, PullRequestsCfg> {
        match (self.team_of(&pr.repo_slug, pr.base.as_deref()), self.mine_of(&pr.repo_slug)) {
            (None, None) => Cow::Borrowed(global),
            (team, mine) => Cow::Owned(pull_requests_for(global, team, mine)),
        }
    }

    /// What a nudge on `pr` tells about: `global` (`[pull_requests] nudge_about`), else as its
    /// repo's team or your table for it says.
    pub fn nudge_about(&self, global: NudgeAbout, pr: &PrItem) -> NudgeAbout {
        self.nudge_about_in(global, &pr.repo_slug, pr.base.as_deref())
    }

    /// What a nudge on a PR into `base` of repo `slug` tells about, its default branch's where
    /// `base` isn't known: `nudge_about` for a PR the board doesn't list yet (`codealong pr nudge`
    /// on one just opened).
    pub fn nudge_about_in(&self, global: NudgeAbout, slug: &str, base: Option<&str>) -> NudgeAbout {
        let global = PullRequestsCfg { nudge_about: global, ..PullRequestsCfg::default() };
        pull_requests_for(&global, self.team_of(slug, base), self.mine_of(slug)).nudge_about
    }

    /// Whether any reviews are on: everywhere, or in a repo your table turns them on for.
    pub fn reviews_on(&self, global: &ReviewsCfg) -> bool {
        global.auto || global.own.auto || self.mine.values().any(|m| m.reviews.auto == Some(true) || m.reviews.own.auto == Some(true))
    }

    /// `nudge_by_default` for each repo your table sets it for, by slug.
    pub fn nudges_by_default(&self) -> HashMap<String, bool> {
        self.mine.iter().filter_map(|(key, m)| Some((key.strip_prefix("github.com/")?.to_string(), m.pull_requests.nudge_by_default?))).collect()
    }
}
