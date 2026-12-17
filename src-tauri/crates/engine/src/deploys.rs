//! Which merged PRs are deployed: a PR is in a deployment to production when the commit it
//! became on its base is the deployment's commit or behind it, as git here tells. A repo's
//! deployments and the commit each merged PR became are read with its PRs (codealong-github's
//! deployments.rs); this works out, for each merged PR, whether a deployment that has it went
//! live, is on its way or failed, and the board shows it on the PR (`apply`).
//!
//! Git is asked in the repo's checkout, so what it knows is what was last fetched there: a
//! deployment whose commit isn't here yet tells nothing until it is, and its PRs say nothing of
//! their deploy meanwhile rather than say they wait for one.
//!
//! `Deploys` holds what was worked out for each repo and works it out again in the background
//! when its deployments or its merged PRs change (`ask`), or a while after a deployment's commit
//! was missing here, which a fetch brings.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::board::LaneSeed;
use crate::github::{Deployment, Deploys as RepoDeploys, PrRaw, Went};
use crate::model::{DeployState, Origin, PrDeploy, PrItem, PrState};
use crate::procs;
use crate::throttle;

/// How long before a repo whose deployment's commit wasn't here is asked about again.
const MISSING_RETRY: Duration = Duration::from_secs(60);
/// How far before the earliest merge git looks back from each deployment: a commit's date on its
/// base is when the merge (or a merge queue's rebase, a little before it) made it.
const SLOP_MS: i64 = 3 * 24 * 60 * 60 * 1000;
const TIMEOUT: Duration = Duration::from_secs(15);

/// How far a merged PR that became `commit` has gone, by a repo's deployments to production (the
/// latest first) and `has`, which says whether a deployment's commit has `commit`, or None where
/// git here doesn't know it. None where nothing can be said.
pub fn deploy_of(commit: &str, deployments: &[Deployment], has: impl Fn(&str, &str) -> Option<bool>) -> Option<PrDeploy> {
    let mut having: Vec<(usize, &Deployment)> = Vec::new();
    // The newest deployment whose commit git here doesn't know, by its place in the list.
    let mut unknown: Option<usize> = None;
    for (i, d) in deployments.iter().enumerate() {
        match has(&d.commit, commit) {
            Some(true) => having.push((i, d)),
            Some(false) => {}
            None => {
                unknown.get_or_insert(i);
            }
        }
    }
    let said = |state: DeployState, d: &Deployment, at: Option<i64>| PrDeploy { state, environment: d.environment.clone(), at, says: d.description.clone(), url: d.log_url.clone() };
    // Live since the first that had it went live. One that's the earliest GitHub gave may not
    // have been the first: when it went is left unsaid.
    if let Some(&(i, d)) = having.iter().rev().find(|(_, d)| d.went == Went::Deployed) {
        let earliest = i + 1 == deployments.len();
        return Some(said(DeployState::Deployed, d, (!earliest).then(|| d.live_at.unwrap_or(d.created_at))));
    }
    if let Some(&(i, d)) = having.first() {
        // A newer one not known here may have had it too, and gone live.
        if unknown.is_some_and(|u| u < i) {
            return None;
        }
        return match d.went {
            Went::Going => Some(said(DeployState::Deploying, d, None)),
            Went::Failed => Some(said(DeployState::Failed, d, None)),
            _ => None,
        };
    }
    let newest = deployments.first()?;
    unknown.is_none().then(|| PrDeploy { state: DeployState::Waiting, environment: newest.environment.clone(), at: None, says: None, url: None })
}

/// A repo whose merged PRs' deploys are to be worked out.
#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    pub slug: String,
    /// A checkout of it, where git is asked.
    pub dir: PathBuf,
    pub deployments: Vec<Deployment>,
    /// Its PRs merged into its default branch, which is what's deployed: by number, the commit
    /// each became and when it merged.
    pub merged: Vec<(u64, String, i64)>,
}

impl Wanted {
    /// What it's worked out from: the same again needs no asking.
    fn mark(&self) -> String {
        let deployed: Vec<String> = self.deployments.iter().map(|d| format!("{}:{:?}:{:?}:{:?}", d.commit, d.went, d.live_at, d.description)).collect();
        let merged: Vec<String> = self.merged.iter().map(|(n, c, _)| format!("{n}:{c}")).collect();
        format!("{}|{}|{}", self.dir.display(), deployed.join(","), merged.join(","))
    }
}

/// The repos whose merged PRs' deploys can be worked out: those with deployments to production,
/// a checkout here (its main one where it has one), and PRs merged into the branch the
/// checkout's remote has as its default.
pub fn wanted(prs: &HashMap<String, Vec<PrRaw>>, deploys: &HashMap<String, RepoDeploys>, seeds: &[LaneSeed]) -> Vec<Wanted> {
    let mut out: Vec<Wanted> = deploys
        .iter()
        .filter(|(_, d)| !d.deployments.is_empty())
        .filter_map(|(slug, d)| {
            let seed = seeds.iter().filter(|s| s.repo_slug.as_deref() == Some(slug.as_str())).min_by_key(|s| (s.origin != Origin::Main, s.path.clone()))?;
            let default = seed.default_branch.as_deref()?;
            let merged = prs
                .get(slug)?
                .iter()
                .filter(|p| p.state == PrState::Merged && p.base_ref.as_deref() == Some(default))
                .filter_map(|p| Some((p.number, d.merged.get(&p.number)?.clone(), p.merged_at?)))
                .collect::<Vec<_>>();
            (!merged.is_empty()).then(|| Wanted { slug: slug.clone(), dir: seed.path.clone(), deployments: d.deployments.clone(), merged })
        })
        .collect();
    out.sort_by(|a, b| a.slug.cmp(&b.slug));
    out
}

/// What a repo's merged PRs came to.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub slug: String,
    /// What it was worked out from (`Wanted::mark`).
    pub from: String,
    /// A deployment's commit wasn't here.
    pub missing: bool,
    pub prs: HashMap<u64, PrDeploy>,
}

/// Works out what a repo's merged PRs came to, asking git in its checkout.
pub fn work(want: &Wanted) -> Found {
    let reach = Reach::read(&want.dir, &want.deployments, want.merged.iter().map(|(_, _, at)| *at).min().unwrap_or(0) - SLOP_MS);
    let prs = want.merged.iter().filter_map(|(n, commit, _)| Some((*n, deploy_of(commit, &want.deployments, |d, c| reach.has(d, c))?))).collect();
    Found { slug: want.slug.clone(), from: want.mark(), missing: reach.missing(&want.deployments), prs }
}

/// What git here says of deployments' commits: which it has, and what's behind each, back to a
/// time.
#[derive(Debug, Default)]
struct Reach {
    /// Each commit read, with its parents.
    parents: HashMap<String, Vec<String>>,
    /// The deployments' commits git has.
    here: HashSet<String>,
}

impl Reach {
    /// Asks git in `dir`: which of the deployments' commits it has (`rev-list --no-walk`), then
    /// every commit behind them made since `since`, with its parents.
    fn read(dir: &Path, deployments: &[Deployment], since: i64) -> Reach {
        let commits: Vec<&str> = deployments.iter().map(|d| d.commit.as_str()).collect::<HashSet<_>>().into_iter().collect();
        let git = |args: &[&str]| {
            let dir = dir.to_string_lossy();
            let full = [&["-C", dir.as_ref(), "rev-list", "--ignore-missing"][..], args, &commits[..]].concat();
            procs::run_background("git", &full, None, TIMEOUT).ok()
        };
        let since = format!("--since={}", since / 1000);
        Reach::of(git(&["--no-walk"]), git(&["--parents", &since]))
    }

    /// From git's two answers: the deployments' commits it has, and what's behind them. Without
    /// either, nothing is known, as if none of the commits were here. With only the first, every
    /// PR that isn't itself a deployment's commit would read as waiting for a deploy, deployed or
    /// not, and would stay so until the repo's deployments or merged PRs changed, where a
    /// commit not here is asked about again a while on (`missing`).
    fn of(here: Option<String>, parents: Option<String>) -> Reach {
        match (here, parents) {
            (Some(here), Some(parents)) => Reach { parents: parents_of(&parents), here: here.lines().map(String::from).collect() },
            _ => Reach::default(),
        }
    }

    /// Whether `deployed` has `commit`: None where git here doesn't have `deployed`.
    fn has(&self, deployed: &str, commit: &str) -> Option<bool> {
        if !self.here.contains(deployed) {
            return None;
        }
        let mut seen: HashSet<&str> = HashSet::new();
        let mut next = vec![deployed];
        while let Some(at) = next.pop() {
            if at == commit {
                return Some(true);
            }
            if seen.insert(at) {
                next.extend(self.parents.get(at).into_iter().flatten().map(String::as_str));
            }
        }
        Some(false)
    }

    fn missing(&self, deployments: &[Deployment]) -> bool {
        deployments.iter().any(|d| !self.here.contains(&d.commit))
    }
}

/// `git rev-list --parents`: each line a commit, then its parents.
fn parents_of(out: &str) -> HashMap<String, Vec<String>> {
    out.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace().map(String::from);
            Some((words.next()?, words.collect()))
        })
        .collect()
}

/// What was worked out for a repo, and when.
struct Worked {
    found: Found,
    at: Instant,
}

/// The engine's word on deploys: what each repo's merged PRs came to, and the asking after it.
pub struct Deploys {
    back: Arc<dyn Fn(Found) + Send + Sync>,
    worked: HashMap<String, Worked>,
    /// The repos being worked out now.
    asking: HashSet<String>,
}

impl Deploys {
    pub fn new(back: Arc<dyn Fn(Found) + Send + Sync>) -> Deploys {
        Deploys { back, worked: HashMap::new(), asking: HashSet::new() }
    }

    /// Works out in the background, for each of `wanted`, what its merged PRs came to, where
    /// that may have changed: what it's worked out from changed, or a deployment's commit wasn't
    /// here a while ago. Each answer comes back through `back`, for `on_found`.
    pub fn ask(&mut self, wanted: Vec<Wanted>, now: Instant) {
        self.worked.retain(|slug, _| wanted.iter().any(|w| &w.slug == slug));
        for want in wanted {
            if self.asking.contains(&want.slug) || !self.stale(&want, now) {
                continue;
            }
            self.asking.insert(want.slug.clone());
            let back = self.back.clone();
            let slug = want.slug.clone();
            throttle::background("codealong-deploys", move || work(&want), move |found| {
                // One that fell over found nothing, which ends its asking all the same.
                back(found.unwrap_or(Found { slug, from: String::new(), missing: true, prs: HashMap::new() }))
            });
        }
    }

    fn stale(&self, want: &Wanted, now: Instant) -> bool {
        match self.worked.get(&want.slug) {
            Some(w) => w.found.from != want.mark() || (w.found.missing && now.duration_since(w.at) >= MISSING_RETRY),
            None => true,
        }
    }

    /// Works out every one of `wanted` now, on this thread: for an engine that makes one pass.
    pub fn work_now(&mut self, wanted: Vec<Wanted>, now: Instant) {
        for want in wanted {
            self.on_found(work(&want), now);
        }
    }

    /// What came back for a repo. True when the board has changed.
    pub fn on_found(&mut self, found: Found, now: Instant) -> bool {
        self.asking.remove(&found.slug);
        let changed = self.worked.get(&found.slug).is_none_or(|w| w.found.prs != found.prs);
        self.worked.insert(found.slug.clone(), Worked { found, at: now });
        changed
    }

    /// Says on each merged PR the board lists how far it has gone.
    pub fn apply(&self, prs: &mut [PrItem]) {
        for pr in prs.iter_mut().filter(|p| p.state == PrState::Merged) {
            pr.deploy = self.worked.get(&pr.repo_slug).and_then(|w| w.found.prs.get(&pr.number)).cloned();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 24 * 60 * 60 * 1000;

    fn deployment(commit: &str, went: Went, created_at: i64) -> Deployment {
        let live_at = (went == Went::Deployed).then_some(created_at + 600_000);
        Deployment { environment: "production".into(), commit: commit.into(), went, created_at, live_at, description: Some(format!("{went:?}")), log_url: Some(format!("https://github.com/o/r/actions/runs/{commit}")) }
    }

    /// Main as a line of commits, each behind the next: `c1` has `c0`, `c2` has both.
    fn line<'a>(commits: &'a [&'a str]) -> impl Fn(&str, &str) -> Option<bool> + 'a {
        move |deployed, commit| {
            let at = commits.iter().position(|c| *c == deployed)?;
            Some(commits[..=at].contains(&commit))
        }
    }

    #[test]
    fn a_pr_is_deployed_since_the_first_deployment_that_had_it_went_live() {
        let main = ["m1", "c1", "m2", "c2", "m3", "c3"];
        let deployments = [deployment("c3", Went::Deployed, 3 * DAY), deployment("c2", Went::Deployed, 2 * DAY), deployment("c1", Went::Deployed, DAY)];
        let got = deploy_of("m2", &deployments, line(&main)).unwrap();
        assert_eq!((got.state, got.at, got.url.as_deref()), (DeployState::Deployed, Some(2 * DAY + 600_000), Some("https://github.com/o/r/actions/runs/c2")));
        // The earliest GitHub gave may not have been the first to have it.
        assert_eq!(deploy_of("m1", &deployments, line(&main)).map(|d| (d.state, d.at)), Some((DeployState::Deployed, None)));
    }

    #[test]
    fn a_deploy_on_its_way_or_failed_says_so_until_one_that_has_it_goes_live() {
        let main = ["c1", "m2", "c2", "m3", "c3"];
        let going = [deployment("c3", Went::Going, 3 * DAY), deployment("c1", Went::Deployed, DAY)];
        let got = deploy_of("m3", &going, line(&main)).unwrap();
        assert_eq!((got.state, got.says.as_deref()), (DeployState::Deploying, Some("Going")));
        let failed = [deployment("c3", Went::Failed, 3 * DAY), deployment("c1", Went::Deployed, DAY)];
        assert_eq!(deploy_of("m3", &failed, line(&main)).map(|d| d.state), Some(DeployState::Failed));
        // A later deploy on its way after one that failed is what's said.
        let again = [deployment("c3", Went::Going, 4 * DAY), deployment("c2", Went::Failed, 3 * DAY), deployment("c1", Went::Deployed, DAY)];
        assert_eq!(deploy_of("m2", &again, line(&main)).map(|d| d.state), Some(DeployState::Deploying));
        // A newer one whose commit isn't here may have had it and gone live: nothing's said.
        let newer = [deployment("c9", Went::Deployed, 5 * DAY), deployment("c3", Went::Failed, 3 * DAY), deployment("c1", Went::Deployed, DAY)];
        assert_eq!(deploy_of("m3", &newer, line(&main)), None);
        let going = [deployment("c9", Went::Deployed, 5 * DAY), deployment("c3", Went::Going, 3 * DAY)];
        assert_eq!(deploy_of("m3", &going, line(&main)), None);
        // One that went live before a later one failed stays deployed.
        let since = [deployment("c3", Went::Failed, 3 * DAY), deployment("c2", Went::Deployed, 2 * DAY), deployment("c1", Went::Deployed, DAY)];
        assert_eq!(deploy_of("m2", &since, line(&main)).map(|d| d.state), Some(DeployState::Deployed));
    }

    #[test]
    fn a_pr_no_deployment_has_waits_only_when_git_knows_every_one() {
        let main = ["c1", "c2", "m3"];
        let deployments = [deployment("c2", Went::Deployed, 2 * DAY), deployment("c1", Went::Deployed, DAY)];
        let got = deploy_of("m3", &deployments, line(&main)).unwrap();
        assert_eq!((got.state, got.environment.as_str(), got.at), (DeployState::Waiting, "production", None));
        // A deployment whose commit isn't here yet could have it.
        let newer = [deployment("c4", Went::Deployed, 4 * DAY), deployment("c2", Went::Deployed, 2 * DAY)];
        assert_eq!(deploy_of("m3", &newer, line(&main)), None);
        assert_eq!(deploy_of("m3", &[], line(&main)), None);
    }

    fn seed(path: &str, slug: &str, origin: Origin) -> LaneSeed {
        LaneSeed {
            path: PathBuf::from(path),
            project: "P".into(),
            repo: "r".into(),
            repo_slug: Some(slug.into()),
            head_owners: Vec::new(),
            callsign: "r".into(),
            origin,
            branch: Some("main".into()),
            head: None,
            default_branch: Some("main".into()),
            elsewhere: false,
            chats: false,
            starts_chats: false,
            exact: false,
        }
    }

    fn merged(number: u64, base: &str) -> PrRaw {
        PrRaw { number, state: PrState::Merged, base_ref: Some(base.into()), merged_at: Some(5 * DAY), ..crate::board::fixtures::pr(PrState::Merged, 0) }
    }

    #[test]
    fn wanted_are_repos_with_deployments_and_prs_merged_into_the_default_branch() {
        let slug = "o/r".to_string();
        let open = PrRaw { number: 4, ..crate::board::fixtures::pr(PrState::Open, 0) };
        let prs = HashMap::from([(slug.clone(), vec![merged(1, "main"), merged(2, "release"), merged(3, "main"), open])]);
        let deploys = HashMap::from([
            (slug.clone(), RepoDeploys { deployments: vec![deployment("c1", Went::Deployed, DAY)], merged: HashMap::from([(1, "m1".into()), (2, "m2".into())]) }),
            ("o/none".into(), RepoDeploys { deployments: vec![], merged: HashMap::from([(1, "x".into())]) }),
        ]);
        let seeds = [seed("/w/r-a", "o/r", Origin::Script), seed("/w/r", "o/r", Origin::Main), seed("/w/none", "o/none", Origin::Main)];
        let got = wanted(&prs, &deploys, &seeds);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].slug.as_str(), got[0].dir.as_path()), ("o/r", Path::new("/w/r")), "the repo's main checkout");
        // Merged into a branch that isn't deployed, or with no commit said: left out.
        assert_eq!(got[0].merged, [(1, "m1".to_string(), 5 * DAY)]);
        assert!(wanted(&prs, &deploys, &[]).is_empty(), "no checkout here");
    }

    #[test]
    fn reach_follows_parents_back_from_each_deployment_git_has() {
        let reach = Reach { parents: parents_of("c2 m2\nm2 c1\nc1 m1 side\nm1\nside\n"), here: HashSet::from(["c2".to_string(), "c1".to_string()]) };
        assert_eq!(reach.has("c2", "m1"), Some(true));
        assert_eq!(reach.has("c2", "side"), Some(true), "a merge's second parent too");
        assert_eq!(reach.has("c1", "m2"), Some(false));
        assert_eq!(reach.has("c9", "m1"), None, "not here");
        assert!(reach.missing(&[deployment("c9", Went::Deployed, DAY)]));
        assert!(!reach.missing(&[deployment("c1", Went::Deployed, DAY)]));
    }

    #[test]
    fn a_walk_back_that_failed_knows_nothing_and_is_asked_again() {
        let deployments = [deployment("c2", Went::Deployed, 2 * DAY)];
        let walked = Reach::of(Some("c2\n".into()), Some("c2 m1\nm1\n".into()));
        assert_eq!(deploy_of("m1", &deployments, |d, c| walked.has(d, c)).map(|d| d.state), Some(DeployState::Deployed));
        // The deployment's commit was found but the walk behind it failed or ran out of time: the
        // PR it has would read as waiting for a deploy, with nothing to ask again.
        let unwalked = Reach::of(Some("c2\n".into()), None);
        assert_eq!(deploy_of("m1", &deployments, |d, c| unwalked.has(d, c)), None);
        assert!(unwalked.missing(&deployments), "asked again a while on");
        assert!(Reach::of(None, Some("c2 m1\nm1\n".into())).missing(&deployments));
    }

    #[test]
    fn reads_a_real_repo() {
        let dir = std::env::temp_dir().join(format!("codealong-deploys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git").arg("-C").arg(&dir).args(args).env("GIT_AUTHOR_NAME", "a").env("GIT_AUTHOR_EMAIL", "a@example.com").env("GIT_COMMITTER_NAME", "a").env("GIT_COMMITTER_EMAIL", "a@example.com").output().unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        git(&["init", "-q"]);
        let commit = |m: &str| {
            git(&["commit", "-q", "--allow-empty", "-m", m]);
            git(&["rev-parse", "HEAD"])
        };
        let (m1, c1, m2) = (commit("m1"), commit("c1"), commit("m2"));
        let deployments = [deployment(&c1, Went::Deployed, DAY), deployment("0000000000000000000000000000000000000000", Went::Going, 2 * DAY)];
        let want = Wanted { slug: "o/r".into(), dir: dir.clone(), deployments: deployments.to_vec(), merged: vec![(1, m1, crate::util::now_ms()), (2, m2.clone(), crate::util::now_ms())] };
        let found = work(&want);
        assert!(found.missing, "the deploy on its way is of a commit not here");
        assert_eq!(found.prs.get(&1).map(|d| d.state), Some(DeployState::Deployed));
        // Not in the one here, and the other could have it.
        assert_eq!(found.prs.get(&2), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn asks_again_only_when_what_it_goes_by_changed_or_a_commit_was_missing() {
        let mut deploys = Deploys::new(Arc::new(|_| {}));
        let want = Wanted { slug: "o/r".into(), dir: "/w/r".into(), deployments: vec![deployment("c1", Went::Deployed, DAY)], merged: vec![(1, "m1".into(), DAY)] };
        let t = Instant::now();
        assert!(deploys.stale(&want, t));
        let found = |missing: bool| Found { slug: "o/r".into(), from: want.mark(), missing, prs: HashMap::new() };
        deploys.on_found(found(false), t);
        assert!(!deploys.stale(&want, t + MISSING_RETRY));
        let later = Wanted { deployments: vec![deployment("c2", Went::Going, 2 * DAY), deployment("c1", Went::Deployed, DAY)], ..want.clone() };
        assert!(deploys.stale(&later, t), "a new deployment");
        deploys.on_found(found(true), t);
        assert!(!deploys.stale(&want, t + Duration::from_secs(5)));
        assert!(deploys.stale(&want, t + MISSING_RETRY), "a fetch may have brought it");
    }

    #[test]
    fn applies_to_merged_prs_of_repos_worked_out() {
        let mut deploys = Deploys::new(Arc::new(|_| {}));
        let live = PrDeploy { state: DeployState::Deployed, environment: "production".into(), at: Some(DAY), says: None, url: None };
        deploys.on_found(Found { slug: "o/r".into(), from: String::new(), missing: false, prs: HashMap::from([(7, live.clone())]) }, Instant::now());
        let item = |n: u64, state: PrState| -> PrItem {
            serde_json::from_value(serde_json::json!({
                "key": format!("o/r#{n}"), "repoSlug": "o/r", "repo": "r", "project": "P", "number": n, "title": "T", "url": "", "state": state,
                "author": null, "mine": true, "reviewRequested": false, "head": "b", "base": "main", "checks": crate::model::Checks::default(), "merge": crate::model::Merge::Unknown,
                "additions": 0, "deletions": 0, "changedFiles": 0, "createdAt": 0, "updatedAt": 0, "mergedAt": null, "closedAt": null, "lanes": [], "sessions": [],
            }))
            .unwrap()
        };
        let mut prs = [item(7, PrState::Merged), item(8, PrState::Merged), item(7, PrState::Open)];
        deploys.apply(&mut prs);
        assert_eq!(prs.map(|p| p.deploy), [Some(live), None, None]);
    }
}
