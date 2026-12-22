//! Whether a teammate's shared session is plainly the work of one of yours, told by what both
//! name rather than by judging what they say: the same branch, or the same issue. It's what wakes
//! the bot that keeps watch over a project (schedules/orchestrate.rs `found`) and what a
//! teammate's row in `codealong changes` says (changes.rs). Anything looser is for the bot to
//! weigh as it reads those rows (the codealong skill's references/orchestrate.md, *Overlaps*).
//!
//! What doesn't count, as each came up far more often in different work than in the same
//! (2026-12-22, a month of two people's pull requests): a file both change, and a pull request
//! both are on, which is nearly always one of them reviewing the other's.

use std::collections::BTreeMap;

use crate::model::{Board, Lane, Session};
use crate::sharing::team::TeamSessionSummary;
use crate::util::DAY_MS;

/// How lately both must have done something for their work to be under way at once.
const ACTIVE_MS: i64 = DAY_MS;
/// Branches everyone is on, which say nothing of what anyone works on, beside the one a worktree's
/// own work goes into (`GitInfo::base`).
const COMMON_BRANCHES: [&str; 4] = ["main", "master", "develop", "trunk"];

/// One of your sessions that a teammate's looks to be the same work as.
#[derive(Clone, Debug, PartialEq)]
pub struct Overlap {
    pub key: String,
    pub title: String,
    pub same: Same,
}

/// What both name.
#[derive(Clone, Debug, PartialEq)]
pub enum Same {
    Branch(String),
    Issue(String),
}

impl Same {
    pub fn words(&self) -> String {
        match self {
            Same::Branch(b) => format!("both are on branch {b}"),
            Same::Issue(i) => format!("both name {i}"),
        }
    }
}

/// The session of yours that `theirs` looks to be the same work as, or none. Of several, one you
/// or a bot started rather than a helper of it, then the first by its key, so it's the same one
/// each time it's asked.
pub fn overlap(board: &Board, theirs: &TeamSessionSummary, now: i64) -> Option<Overlap> {
    let recent = |at: i64| now - at < ACTIVE_MS;
    if !recent(theirs.last_activity) {
        return None;
    }
    let lanes = board.lanes.iter().filter(|l| l.device.is_none() && l.project.eq_ignore_ascii_case(&theirs.project));
    let mine = lanes.flat_map(|l| l.sessions.iter().map(move |s| (l, s))).filter(|(_, s)| works(s) && recent(s.last_activity));
    mine.filter_map(|(l, s)| Some((s, same(board, l, s, theirs)?)))
        .min_by(|(a, _), (b, _)| (a.helper.is_some(), &a.key).cmp(&(b.helper.is_some(), &b.key)))
        .map(|(s, same)| Overlap { key: s.key.clone(), title: s.title.clone(), same })
}

/// Whether a session does work of its own: not a bot's own conversation, a run a script reads, a
/// visit from another worktree, nor a review of a pull request.
fn works(s: &Session) -> bool {
    !s.archived && !s.headless && !s.listening && s.visitor.is_none() && s.bot.is_none() && s.orchestrator.is_none()
        && s.helper.as_ref().is_none_or(|h| h.pr.is_none())
}

fn same(board: &Board, lane: &Lane, s: &Session, theirs: &TeamSessionSummary) -> Option<Same> {
    let same_repo = lane.repo_slug.as_deref().unwrap_or(&lane.repo).eq_ignore_ascii_case(&theirs.repo);
    let branch = s.branch.as_deref().or(lane.branch.as_deref());
    let shared = branch.filter(|b| same_repo && theirs.branch.as_deref() == Some(*b));
    if let Some(b) = shared {
        // With a pull request open on it, one of the two is most likely reviewing it.
        let pr = theirs.pr.is_some() || lane.pr.as_ref().is_some_and(|p| p.state.is_open())
            || board.prs.iter().any(|p| p.head == b && p.state.is_open() && p.repo_slug.eq_ignore_ascii_case(&theirs.repo));
        let base = lane.git.as_ref().and_then(|g| g.base.as_deref()).map(|base| base.split_once('/').map_or(base, |(_, name)| name));
        if !pr && !COMMON_BRANCHES.contains(&b) && base != Some(b) {
            return Some(Same::Branch(b.to_string()));
        }
    }
    // What a branch both are on names says no more than that they're both on it.
    let its = |b| if shared.is_some() { None } else { b };
    let named = names(&[theirs.title.as_deref(), its(theirs.branch.as_deref())]);
    let mine = names(&[Some(&s.title), s.name.as_deref(), its(branch)]);
    named.iter().find_map(|(name, capitals)| {
        let also = mine.get(name)?;
        let told = match name.strip_prefix('#') {
            // A bare number is one repo's, and may be a pull request's there: one the board lists, or
            // while it lists none (GitHub not read yet), one either of them is on.
            Some(n) => same_repo && !theirs.pr.into_iter().chain(lane.pr.as_ref().map(|p| p.number)).any(|pr| pr.to_string() == n)
                && !board.prs.iter().any(|p| p.number.to_string() == n && p.repo_slug.eq_ignore_ascii_case(&theirs.repo)),
            // Written small by both (`node-22`), a short one is as likely a version.
            None => *capitals || *also || name.bytes().filter(u8::is_ascii_digit).count() >= 3,
        };
        told.then(|| Same::Issue(name.clone()))
    })
}

/// The issues some words name, each with whether it was written in capitals: `#42` (from `issue-42`
/// and `gh-42` too, but not a pull request's `PR #42`), and a tracker's or an advisory's, as
/// `ENG-1234` or `CVE-2026-12345`, whichever case a branch writes it in.
fn names(texts: &[Option<&str>]) -> BTreeMap<String, bool> {
    let mut out = BTreeMap::new();
    for text in texts.iter().flatten() {
        let mut before = "";
        for word in text.split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '#').filter(|w| !w.is_empty()) {
            let of_a_pr = matches!(before.to_ascii_lowercase().as_str(), "pr" | "prs" | "pull" | "request" | "requests");
            let number = word.strip_prefix('#').map(|n| n.split('-').next().unwrap_or(n)).filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
            match number {
                Some(n) if !of_a_pr => {
                    out.insert(format!("#{n}"), true);
                }
                Some(_) => {}
                None => tracked(word, &mut out),
            }
            before = word;
        }
    }
    out
}

/// The trackers' names in a word of parts joined by dashes: letters, then each part of digits
/// alone that follows them.
fn tracked(word: &str, out: &mut BTreeMap<String, bool>) {
    let parts: Vec<&str> = word.split('-').collect();
    for (i, letters) in parts.iter().enumerate() {
        if letters.len() < 2 || !letters.bytes().all(|b| b.is_ascii_alphabetic()) {
            continue;
        }
        let digits: Vec<&str> = parts[i + 1..].iter().take_while(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())).copied().collect();
        if digits.concat().len() < 2 {
            continue;
        }
        let name = match letters.to_ascii_lowercase().as_str() {
            "pr" | "pull" => continue,
            "issue" | "issues" | "gh" => format!("#{}", digits[0]),
            _ => format!("{}-{}", letters.to_ascii_uppercase(), digits.join("-")),
        };
        let capitals = letters.bytes().all(|b| b.is_ascii_uppercase());
        *out.entry(name).or_default() |= capitals;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{lane, session};
    use crate::model::{GitInfo, Helper, Merge, Pr, PrState, Status};

    const NOW: i64 = 1_800_000_000_000;

    fn theirs(title: &str, branch: &str) -> TeamSessionSummary {
        TeamSessionSummary {
            id: "teammate:1".into(), project: "Shop".into(), person: "Sam".into(), repo: "northwind/shop".into(),
            branch: Some(branch.into()), pr: None, title: Some(title.into()), status: Status::Working,
            last_activity: NOW - 1000, offline: false,
        }
    }

    fn mine(id: &str, title: &str, branch: &str) -> Lane {
        let mut l = lane(&format!("/{id}"), vec![session(id)]);
        (l.project, l.repo_slug, l.branch) = ("Shop".into(), Some("northwind/shop".into()), Some(branch.into()));
        (l.sessions[0].title, l.sessions[0].branch, l.sessions[0].last_activity) = (title.into(), None, NOW - 5000);
        l
    }

    fn board(lanes: Vec<Lane>) -> Board {
        Board { lanes, ..Board::default() }
    }

    fn told(b: &Board, t: &TeamSessionSummary) -> Option<String> {
        overlap(b, t, NOW).map(|o| o.same.words())
    }

    #[test]
    fn the_same_branch_is_the_same_work_unless_everyone_is_on_it_or_it_has_a_pull_request() {
        let b = board(vec![mine("a", "Retry failed checkouts", "checkout-retry")]);
        assert_eq!(told(&b, &theirs("Payments", "checkout-retry")).as_deref(), Some("both are on branch checkout-retry"));
        assert_eq!(told(&b, &theirs("Payments", "payments")), None);
        assert_eq!(told(&board(vec![mine("a", "Retry", "main")]), &theirs("Payments", "main")), None);
        // Another repo's branch of the same name is another branch.
        assert_eq!(told(&b, &TeamSessionSummary { repo: "northwind/docs".into(), ..theirs("Payments", "checkout-retry") }), None);
        // One of them is reviewing the other's.
        assert_eq!(told(&b, &TeamSessionSummary { pr: Some(7), ..theirs("Payments", "checkout-retry") }), None);
    }

    #[test]
    fn an_issue_in_the_name_of_a_branch_under_review_isnt_told_by_the_branch() {
        let mut l = mine("a", "Checkout retries", "eng-1234-retry");
        l.pr = Some(Pr {
            number: 7, title: "Retry".into(), url: String::new(), state: PrState::Open, checks: Default::default(), merge: Merge::Unknown,
            updated_at: NOW, merged_at: None, closed_at: None, stale_approval: None,
        });
        assert_eq!(told(&board(vec![l.clone()]), &theirs("Look it over", "eng-1234-retry")), None);
        // Each naming it apart from the branch still is.
        l.sessions[0].title = "ENG-1234 checkout retries".into();
        assert_eq!(told(&board(vec![l.clone()]), &theirs("Retry ENG-1234", "eng-1234-retry")).as_deref(), Some("both name ENG-1234"));
        // One that merged is nobody's to review: new work on its branch is work.
        l.pr.as_mut().unwrap().state = PrState::Merged;
        assert_eq!(told(&board(vec![l]), &theirs("Look it over", "eng-1234-retry")).as_deref(), Some("both are on branch eng-1234-retry"));
    }

    #[test]
    fn the_branch_a_repos_work_goes_into_is_everyones_whatever_its_called() {
        let mut l = mine("a", "Checkout retries", "next");
        assert!(told(&board(vec![l.clone()]), &theirs("Search page", "next")).is_some());
        l.git = Some(GitInfo { base: Some("origin/next".into()), ..GitInfo::default() });
        assert_eq!(told(&board(vec![l]), &theirs("Search page", "next")), None);
    }

    #[test]
    fn the_same_issue_is_the_same_work_however_each_writes_it() {
        let names_it = |a: &str, b: &str, t: &str, u: &str| told(&board(vec![mine("a", a, b)]), &theirs(t, u));
        assert_eq!(names_it("ENG-1234 checkout retries", "x", "Checkout", "sam/eng-1234-retry").as_deref(), Some("both name ENG-1234"));
        assert_eq!(names_it("Fix #42", "x", "Checkout", "issue-42-checkout").as_deref(), Some("both name #42"));
        assert_eq!(names_it("Patch CVE-2026-12345", "x", "cve-2026-12345 in the base image", "y").as_deref(), Some("both name CVE-2026-12345"));
        // Neither a year they share, part of a number, nor a version.
        assert_eq!(names_it("Patch CVE-2026-12345", "x", "Patch CVE-2026-99999", "y"), None);
        assert_eq!(names_it("Fix #42", "x", "Fix #420", "y"), None);
        assert_eq!(names_it("Upgrade", "node-22", "Upgrade images", "node-22-images"), None);
        assert_eq!(names_it("Checkout retries", "x", "Checkout retries", "y"), None, "titles alike are for the bot to weigh");
    }

    #[test]
    fn a_pull_requests_number_is_a_review_and_not_the_same_work() {
        // One the board lists by that number is told apart too (schedules/orchestrate.rs's test).
        let b = board(vec![mine("a", "Checkout retries #598", "retries")]);
        assert_eq!(told(&b, &theirs("Checkout PR #598", "main")), None);
        assert_eq!(told(&b, &theirs("Look at #598", "main")).as_deref(), Some("both name #598"));
        assert_eq!(told(&b, &TeamSessionSummary { pr: Some(598), ..theirs("Look at #598", "checkout") }), None, "theirs is on it, whatever the board lists");
    }

    #[test]
    fn only_work_under_way_on_both_sides_counts() {
        let on = |change: fn(&mut Session)| {
            let mut l = mine("a", "Retry", "checkout-retry");
            change(&mut l.sessions[0]);
            told(&board(vec![l]), &theirs("Payments", "checkout-retry")).is_some()
        };
        assert!(on(|_| {}));
        assert!(on(|s| s.helper = Some(Helper { parent: Some("claude:claude:boss".into()), ..Helper::default() })), "a helper's work is work");
        assert!(!on(|s| s.last_activity = NOW - 2 * DAY_MS));
        assert!(!on(|s| s.archived = true));
        assert!(!on(|s| s.headless = true));
        assert!(!on(|s| s.helper = Some(Helper { pr: Some("northwind/shop#7".into()), ..Helper::default() })), "an automatic review");
        let b = board(vec![mine("a", "Retry", "checkout-retry")]);
        assert_eq!(told(&b, &TeamSessionSummary { last_activity: NOW - 2 * DAY_MS, ..theirs("Payments", "checkout-retry") }), None);
        assert_eq!(told(&b, &TeamSessionSummary { project: "Docs".into(), ..theirs("Payments", "checkout-retry") }), None);
    }

    #[test]
    fn of_several_it_names_the_same_one_each_time_and_a_helper_last() {
        let mut helper = mine("a", "Helper", "checkout-retry");
        helper.sessions[0].helper = Some(Helper { parent: Some("x".into()), ..Helper::default() });
        let (b, c) = (mine("b", "First", "checkout-retry"), mine("c", "Second", "checkout-retry"));
        let title = |lanes: Vec<Lane>| overlap(&board(lanes), &theirs("Payments", "checkout-retry"), NOW).unwrap().title;
        assert_eq!(title(vec![helper.clone(), c.clone(), b.clone()]), "First");
        assert_eq!(title(vec![b, helper, c]), "First");
    }
}
