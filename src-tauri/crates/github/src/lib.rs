//! Pull requests and checks through `gh api graphql`, a page of a repo's PRs at a time, and a
//! search for the PRs that wait on your review wherever they are. Uses your existing `gh`
//! sign-in; Codealong never handles a GitHub token itself.

// Recompile whenever another checkout builds into the shared target dir.
const _CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{anyhow, Result};
use serde_json::Value;

use codealong_model::{Checks, Harness, LastReview, LastReviewState, Merge, PrLabel, PrState, StaleApproval};
use codealong_sys::procs;
use codealong_sys::util::{now_ms, parse_rfc3339_ms};

mod deployments;
mod detail;
mod poll;
pub mod prmerge;
mod reviews;

/// Matches a commit trailer or `Generated with …` line to a harness; supplied by `harness` so
/// `codealong-github` carries no harness-specific matching rules.
pub type AuthorMatcher = fn(&str, bool) -> Option<Harness>;

/// Extracts `owner/name#number` from a GitHub pull request URL.
pub fn pr_key_from_url(url: &str) -> Option<String> {
    let rest = &url[url.find("github.com/")? + "github.com/".len()..];
    let mut parts = rest.splitn(4, '/');
    let (owner, name, pull, tail) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let number: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
    (pull == "pull" && !owner.is_empty() && !name.is_empty() && !number.is_empty()).then(|| format!("{owner}/{name}#{number}"))
}

pub use deployments::{is_production, Deployment, Deploys, Went};
pub use detail::{changes_since, detail, for_reading, parse_detail, pr_diff, since, PrComment, PrDetail, PrReview, Since};
pub use poll::{busy, poll_with, read_once_with, Answer, Ask, Glance, Points, Stamp, PAUSE_MS, REQUESTED, RESERVE};
pub use reviews::{add_to_draft, codealongs_only, comment, draft_review, drop_draft_comment, edit_draft, edit_draft_comment, pending_review, request_review, review, review_with, your_review, Draft, LineComment, PendingReview, Reviewed, Verdict, YourReview, REVIEW_MARK};
use poll::{answer_parts, saved_dir};
#[cfg(test)]
use detail::*;
#[cfg(test)]
use poll::*;
#[cfg(test)]
use reviews::*;

#[derive(Debug, Clone, PartialEq)]
pub struct PrRaw {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub state: PrState,
    pub head_ref: String,
    pub head_owner: Option<String>,
    /// You may write to the PR's repo, and so merge it, as its `viewerPermission` says (write
    /// or more): false for one you can only read, a fork's PR into a project you don't keep,
    /// say. None where GitHub didn't say (an answer kept from before it was asked).
    pub writes: Option<bool>,
    /// GitHub merges it by itself: it's in the merge queue, or auto-merge is on.
    pub merging: bool,
    /// The commit the PR's branch pointed at, to tell a merged PR from a reused branch.
    pub head_oid: Option<String>,
    pub updated_at: i64,
    pub merged_at: Option<i64>,
    pub closed_at: Option<i64>,
    pub checks: Checks,
    /// Asked only of open PRs.
    pub merge: Merge,
    pub author: Option<String>,
    pub base_ref: Option<String>,
    pub created_at: i64,
    pub additions: u64,
    pub deletions: u64,
    pub changed_files: u64,
    /// Your review is requested, directly or through a team.
    pub review_requested: bool,
    /// Who asked for it, who needn't be the author; None when the PR's last requests don't say.
    pub requested_by: Option<String>,
    /// When the latest request to you was made, when the PR's last requests say: what a review
    /// waits on you since, for the bar's queue (barfeed.rs).
    pub requested_at: Option<i64>,
    /// Whose reviews it still waits on (`asked_of_whom`). Asked only of open PRs.
    pub reviewers_asked: Vec<String>,
    /// You're assigned to it by someone else (`assigned_of`). Asked only of open PRs.
    pub assigned: Option<Assigned>,
    /// Which harness wrote the PR when its head commit or description says so (`Co-Authored-By:`
    /// or `Generated with …`).
    pub authored_by: Option<Harness>,
    /// Its labels, in the order of their names (`labels_of`).
    pub labels: Vec<PrLabel>,
    /// The review you last submitted on it (`last_review_of`).
    pub last_review: Option<LastReview>,
    /// Approved only by approvals of an earlier commit (`stale_approval_of`). Asked only of open
    /// PRs.
    pub stale_approval: Option<StaleApproval>,
    /// When its head commit was made, near enough when it was pushed: GitHub no longer says when
    /// a commit was pushed. For whose move it is (`board::turn_of`).
    pub head_at: Option<i64>,
    /// What was said on it lately and the reviews asked of whom, oldest first (`said_of`), for
    /// whose move it is. Asked only of open PRs.
    pub said: Vec<Said>,
    /// What was said is known only from this time on: GitHub has more before the earliest it
    /// gave. None when it gave all of it.
    pub said_from: Option<i64>,
    /// The reviewers whose review that counts asks for changes (`changes_asked_of`). Asked only of
    /// open PRs.
    pub changes_asked: Vec<ChangesAsked>,
}

/// Something said on a PR, or a review asked for, as its timeline has it: a comment, a review or
/// a reply on a thread (a review of its own on GitHub) by `who`, or `who` asking `asked` for a
/// review. A bot's words are left out.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    pub who: String,
    pub at: i64,
    /// The reviewer asked, for a review request.
    pub asked: Option<String>,
    /// A comment's link, which tells one Codealong posted an agent's review as
    /// (`board::PrLinks::agent_posts`).
    pub url: Option<String>,
}

/// A reviewer's review that asks for changes and still counts: who, when, and of which commit.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangesAsked {
    pub who: String,
    pub at: i64,
    pub commit: Option<String>,
}

/// Who assigned you to a PR, and when.
#[derive(Debug, Clone, PartialEq)]
pub struct Assigned {
    pub by: String,
    pub at: i64,
}

impl PrRaw {
    /// Your assignment to it, while that asks for your review: an open PR that isn't a draft or
    /// yours, which someone else assigned you to after your latest review. An author who asks for
    /// your review by assigning you, as some do, rather than asking GitHub for it, left a PR
    /// waiting on nobody (2026-10-28). GitHub ends a request for your review at
    /// any review you submit, but an assignment stays, so only a review after it answers it.
    pub fn assigned_review(&self, login: Option<&str>) -> Option<&Assigned> {
        let mine = login.is_some() && self.author.as_deref() == login;
        let reviewed = self.last_review.as_ref().and_then(|l| l.at);
        let asks = self.state.is_open() && self.state != PrState::Draft && !mine;
        self.assigned.as_ref().filter(|a| asks && reviewed.is_none_or(|r| r < a.at))
    }
}

/// One repo's PRs, who `gh` is signed in as, and what its deploys go by.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RepoPrs {
    pub login: Option<String>,
    pub prs: Vec<PrRaw>,
    pub deploys: Deploys,
}

/// Open PRs anywhere on GitHub that wait on your review, each with its repo as GitHub names it
/// now, and who `gh` is signed in as.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Requested {
    pub login: Option<String>,
    pub prs: Vec<(String, PrRaw)>,
}

/// The PRs sessions here made or changed in repos whose own PRs aren't read (`Ask::made`), each
/// with its repo as it was asked for (`parse_made`), and who `gh` is signed in as. One GitHub
/// doesn't show you (its repo deleted, or no longer yours to see) isn't there.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Made {
    pub login: Option<String>,
    pub prs: Vec<(String, PrRaw)>,
    /// The PRs asked for, as `Ask::made` had them.
    pub asked: Vec<String>,
}

/// A repo's open PRs, `OPEN_PRS` of them a `PAGE` at a time (`paged`).
const OPEN_QUERY: &str = r#"
query($owner: String!, $name: String!, $first: Int!, $after: String) {
  repository(owner: $owner, name: $name) {
    open: pullRequests(states: OPEN, first: $first, after: $after, orderBy: {field: UPDATED_AT, direction: DESC}) { pageInfo { hasNextPage endCursor } nodes { ...pr mergeStateStatus ...asked } }
  }
}
"#;

/// A repo's latest merged and closed PRs, `DONE_PRS` of them a `PAGE` at a time, and which of
/// its PRs the search says wait on your review, asked beside them while `OPEN_QUERY`'s pages
/// are read.
const DONE_QUERY: &str = r#"
query($owner: String!, $name: String!, $requested: String!, $first: Int!, $after: String) {
  viewer { login }
  repository(owner: $owner, name: $name) {
    done: pullRequests(states: [MERGED, CLOSED], first: $first, after: $after, orderBy: {field: UPDATED_AT, direction: DESC}) { pageInfo { hasNextPage endCursor } nodes { ...pr } }
  }
  requested: search(query: $requested, type: ISSUE, first: 50) { nodes { ... on PullRequest { number } } }
}
"#;

const OPEN_PRS: u64 = 100;
const DONE_PRS: u64 = 40;
/// The PRs each search for those that wait on your review lists.
const SEARCHED_PRS: u64 = 50;

/// How many PRs a query asks for. GitHub gives a query about ten seconds, and a PR with all the
/// board reads of it takes a quarter of a second in a busy repo: one with 173 open PRs answered
/// 20 of them in 5.6 s, and 30 or more with a 504 after 11 s, as it did the fifty of the
/// searches (2026-11-01). Its merged and closed ones took half as long.
const PAGE: u64 = 20;

/// A query's answer with the list at `at` (its connection's path, `/data/…`) read whole, up to
/// `most` of it, `page` at a time: the query takes `$first: Int!` and `$after: String` for the
/// list and asks its `pageInfo { hasNextPage endCursor }`. The rest of the answer is the first
/// page's. `ask` runs `gh` with its arguments.
fn paged(ask: &dyn Fn(&[&str]) -> Result<String>, query: &str, fields: &[String], at: &str, most: u64, page: u64) -> Result<Value> {
    let mut answer: Option<Value> = None;
    let mut nodes: Vec<Value> = Vec::new();
    let mut after: Option<String> = None;
    loop {
        let first = format!("first={}", page.min(most - nodes.len() as u64));
        let query = format!("query={query}");
        let after_arg = after.as_ref().map(|cursor| format!("after={cursor}"));
        let mut args = vec!["api", "graphql", "-f", &query, "-F", &first];
        if let Some(after) = &after_arg {
            args.extend(["-f", after]);
        }
        for field in fields {
            args.extend(["-f", field]);
        }
        let answered: Value = serde_json::from_str(&ask(&args)?)?;
        let list = answered.pointer(at).ok_or_else(|| anyhow!("no {at} in response"))?;
        let had = nodes.len();
        nodes.extend(list.get("nodes").and_then(Value::as_array).into_iter().flatten().cloned());
        let more = list.pointer("/pageInfo/hasNextPage").and_then(Value::as_bool) == Some(true);
        after = list.pointer("/pageInfo/endCursor").and_then(Value::as_str).filter(|_| more).map(String::from);
        answer.get_or_insert(answered);
        // A page that brought nothing ends it too, whatever it says of the next: asking for that
        // again could go on for ever.
        if after.is_none() || nodes.len() == had || nodes.len() as u64 >= most {
            break;
        }
    }
    let mut answer = answer.unwrap_or_default();
    if let Some(list) = answer.pointer_mut(at) {
        *list = serde_json::json!({ "nodes": nodes });
    }
    Ok(answer)
}

/// `paged` through `gh`, each answer printed with its headers (`-i`), which say how long to wait
/// when GitHub turns one down for a limit.
fn gh_paged(query: &str, fields: &[String], at: &str, most: u64) -> Result<Value> {
    let ask = |args: &[&str]| {
        let args = [args, &["-i"]].concat();
        answer_of(read(|| procs::run_output("gh", &args, None, Duration::from_secs(30)), said_failing)?)
    };
    paged(&ask, query, fields, at, most, PAGE)
}

/// The answer in what `gh api -i` printed, or why there's none, in `gh`'s words alone: what an
/// answer that failed in part has in it is PRs' own words, which say nothing of why.
fn answer_of(o: procs::Output) -> Result<String> {
    let (limits, body) = answer_parts(&o.out);
    if o.ok {
        return Ok(body.to_string());
    }
    Err(TurnedDown { said: format!("gh {}", o.err.trim()), limits }.into())
}

/// PRs that ask for your review, in every repo, and those someone else assigned you to
/// (`ASSIGNED_SEARCH`): the board reads a repo's PRs only while one of its worktrees is on a branch
/// of its own, so a request in a repo checked out only on its default branch is found here, as is
/// one past the `OPEN_PRS` a busy repo's read holds (`board::pr_items`). The
/// assignments are a search of their own, so they never take the requests' places among the fifty,
/// and being found by the first still says a team you're on was asked (`asked_of`): one advanced
/// search for either (`review-requested:@me OR assignee:@me`, which the plain search answered
/// with no PRs) cost 4 points to these two's 7 (2026-10-28). Each is read a `PAGE` at a time
/// (`paged`), the assignments' in `ASSIGNED_QUERY`.
const REQUESTED_QUERY: &str = r#"
query($requested: String!, $first: Int!, $after: String) {
  viewer { login }
  search(query: $requested, type: ISSUE, first: $first, after: $after) { pageInfo { hasNextPage endCursor } nodes { ... on PullRequest { ...pr mergeStateStatus ...asked repository { nameWithOwner } } } }
}
"#;

const ASSIGNED_QUERY: &str = r#"
query($assigned: String!, $first: Int!, $after: String) {
  assigned: search(query: $assigned, type: ISSUE, first: $first, after: $after) { pageInfo { hasNextPage endCursor } nodes { ... on PullRequest { ...pr mergeStateStatus ...asked repository { nameWithOwner } } } }
}
"#;

/// Whose reviews an open PR still waits on (`asked_of`, `asked_of_whom`), who asked for the
/// latest of them (`asker_of`), and the reviews that stand on it, which say whether its approvals
/// are of the commit it's at (`stale_approval_of`). A team's name costs no points: GitHub charges
/// for connections, not fields. The standing reviews are a point for a hundred PRs, as any
/// connection is, however many each brings (a repo's query went from 6 to 7 at 20 a PR and at 100
/// alike, 2026-10-20), so they're asked for a hundred, as many as GitHub gives a page: one from each
/// reviewer, which is all of them but on a PR with more. Its last comments and reviews (`said`),
/// with the review requests, say who spoke last (`said_of`). The assignments come in the review
/// requests' connection (`assigned_of`), which costs what it did alone however many it gives
/// (a repo's query stayed at 8, 2026-10-28).
const ASKED_FIELDS: &str = r#"
fragment asked on PullRequest {
  reviewRequests(first: 20) { nodes { requestedReviewer { __typename ... on User { login } ... on Team { name } } } }
  timelineItems(itemTypes: [REVIEW_REQUESTED_EVENT, ASSIGNED_EVENT, UNASSIGNED_EVENT], last: 20) { nodes { __typename ... on ReviewRequestedEvent { createdAt actor { login } requestedReviewer { __typename ... on User { login } } } ... on AssignedEvent { createdAt actor { login } assignee { __typename ... on User { login } } } ... on UnassignedEvent { createdAt assignee { __typename ... on User { login } } } } }
  said: timelineItems(itemTypes: [ISSUE_COMMENT, PULL_REQUEST_REVIEW], last: 20) { pageInfo { hasPreviousPage } nodes { __typename ... on IssueComment { createdAt url author { __typename login } } ... on PullRequestReview { submittedAt author { __typename login } } } }
  latestOpinionatedReviews(first: 100, writersOnly: true) { pageInfo { hasNextPage } nodes { state submittedAt author { __typename login } commit { oid } } }
}
"#;

/// What's read of each PR, for the board and for a link to one. Its labels cost a point for a
/// hundred PRs, as any connection does, however many each may bring (a repo's query went from 5
/// to 6 at 20 a PR and at 100 alike, 2026-10-17), so they're asked for a hundred, which is as many
/// as GitHub lets a PR have: one page always holds them all. They come in the order of their
/// names, as GitHub lists them.
const PR_FIELDS: &str = r#"
fragment pr on PullRequest {
  number title url body state isDraft reviewDecision updatedAt createdAt mergedAt closedAt headRefName headRefOid baseRefName
  mergeCommit { oid }
  additions deletions changedFiles
  author { login }
  headRepositoryOwner { login }
  baseRepository { viewerPermission }
  isInMergeQueue autoMergeRequest { enabledAt }
  labels(first: 100, orderBy: {field: NAME, direction: ASC}) { nodes { name color description } }
  viewerLatestReview { state submittedAt body commit { oid } }
  commits(last: 1) { nodes { commit { message committedDate statusCheckRollup { contexts(first: 100) { nodes {
    __typename
    ... on CheckRun { name status conclusion }
    ... on StatusContext { context state }
  } } } } } }
}
"#;

/// An organization's display name on GitHub (`acme` → `Acme Corp`). Personal accounts
/// keep their login, since a person's name makes an odd project name.
pub fn display_name(owner: &str) -> Option<String> {
    let jq = r#"if .type == "Organization" then (.name // "") else "" end"#;
    let out = procs::run("gh", &["api", &format!("users/{owner}"), "--jq", jq], None, Duration::from_secs(5)).ok()?;
    let name = out.trim().to_string();
    (!name.is_empty()).then_some(name)
}

/// Whether GitHub has a commit in a repo, on a branch or not: it keeps a merged PR's once its
/// branch is gone. None when it didn't say (offline, or a repo `gh` can't see).
pub fn has_commit(slug: &str, sha: &str) -> Option<bool> {
    match procs::run("gh", &["api", &format!("repos/{slug}/commits/{sha}"), "--jq", ".sha"], None, Duration::from_secs(10)) {
        Ok(_) => Some(true),
        Err(e) => no_commit(&format!("{e:#}")).then_some(false),
    }
}

/// GitHub's answer for a commit it doesn't have: "No commit found for SHA: 1a2b3c4 (HTTP 422)".
fn no_commit(said: &str) -> bool {
    said.contains("No commit found for SHA")
}

/// What GitHub calls a repo now (`oldorg/app` → `neworg/app`). A repo that was
/// renamed, or whose owner was renamed or changed, still answers to its old name, which older
/// checkouts' remotes keep: GitHub redirects it. A repo GitHub refuses you for good goes by its
/// own name, as nothing else you could clone (clones.rs): one it doesn't have for you (`HTTP
/// 404`: deleted, or no longer yours to see), one it won't show (`HTTP 451`), and one it forbids
/// you (`HTTP 403`, as an organization's SAML sign-in does a token not allowed in it) that isn't
/// a rate limit, which passes. None when GitHub didn't answer.
pub fn current_slug(slug: &str) -> Option<String> {
    match procs::run("gh", &["api", &format!("repos/{slug}"), "--jq", ".full_name"], None, Duration::from_secs(10)) {
        Ok(out) => slug_of(&out),
        Err(e) if refused_for_good(&format!("{e:#}")) => slug_of(slug),
        Err(_) => None,
    }
}

/// Whether `gh api` failed with GitHub refusing what it asked for good (`current_slug`).
fn refused_for_good(failure: &str) -> bool {
    let forbidden = failure.contains("(HTTP 403)") && !failure.to_lowercase().contains("rate limit");
    failure.contains("(HTTP 404)") || failure.contains("(HTTP 451)") || forbidden
}

fn slug_of(out: &str) -> Option<String> {
    let name = out.trim();
    let (owner, repo) = name.split_once('/')?;
    let part = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    (part(owner) && part(repo)).then(|| name.to_string())
}

/// A repo's PRs as GitHub answers (`OPEN_QUERY` and `DONE_QUERY`, as one answer), with its
/// deployments beside them where this sign-in may read them (deployments.rs), for `parse`.
fn fetch_text(owner: &str, name: &str) -> std::result::Result<String, Failure> {
    let repo = [format!("owner={owner}"), format!("name={name}")];
    let done = [repo.clone().as_slice(), &[format!("requested=repo:{owner}/{name} is:pr is:open review-requested:@me")]].concat();
    let open = || gh_paged(&format!("{OPEN_QUERY}{PR_FIELDS}{ASKED_FIELDS}"), &repo, "/data/repository/open", OPEN_PRS);
    let done = || gh_paged(&format!("{DONE_QUERY}{PR_FIELDS}"), &done, "/data/repository/done", DONE_PRS);
    let (prs, deployments) = std::thread::scope(|scope| {
        let deployments = scope.spawn(|| deployments::fetch_deployments(owner, name));
        (joined(done, open, "/data/repository", "open"), deployments.join().ok().and_then(Result::ok))
    });
    let prs = prs.map_err(|e| failed(&e, &format!("PRs for {owner}/{name}")))?;
    Ok(with_deployments(prs, deployments))
}

/// A repo's PRs as GitHub answered, with its deployments put in beside them, where they came.
fn with_deployments(prs: String, deployments: Option<Value>) -> String {
    let Some(found) = deployments.and_then(|d| d.pointer("/data/repository/deployments").cloned()) else { return prs };
    let Ok(mut answer) = serde_json::from_str::<Value>(&prs) else { return prs };
    match answer.pointer_mut("/data/repository").and_then(Value::as_object_mut) {
        Some(repo) => {
            repo.insert("deployments".into(), found);
            answer.to_string()
        }
        None => prs,
    }
}

/// The open PRs that wait on your review, wherever they are (`REQUESTED_QUERY` and
/// `ASSIGNED_QUERY`, as one answer), as GitHub answers, for `parse_requested`.
fn fetch_requested_text() -> std::result::Result<String, Failure> {
    let requested = || gh_paged(&format!("{REQUESTED_QUERY}{PR_FIELDS}{ASKED_FIELDS}"), &[format!("requested={REQUESTED_SEARCH}")], "/data/search", SEARCHED_PRS);
    let assigned = || gh_paged(&format!("{ASSIGNED_QUERY}{PR_FIELDS}{ASKED_FIELDS}"), &[format!("assigned={ASSIGNED_SEARCH}")], "/data/assigned", SEARCHED_PRS);
    joined(requested, assigned, "/data", "assigned").map_err(|e| failed(&e, "the PRs that wait on your review"))
}

/// Two answers read at once, as one: `first`'s, with the list `key` of `second`'s under `at`
/// in both.
fn joined(first: impl FnOnce() -> Result<Value> + Send, second: impl FnOnce() -> Result<Value> + Send, at: &str, key: &str) -> Result<String> {
    let (first, second) = std::thread::scope(|scope| {
        let second = scope.spawn(second);
        (first(), second.join().unwrap_or_else(|_| Err(anyhow!("a read of PRs panicked"))))
    });
    let (mut answer, second) = (first?, second?);
    let list = second.pointer(&format!("{at}/{key}")).cloned().ok_or_else(|| anyhow!("no {at}/{key} in response"))?;
    answer.pointer_mut(at).and_then(Value::as_object_mut).ok_or_else(|| anyhow!("no {at} in response"))?.insert(key.into(), list);
    Ok(answer.to_string())
}

const REQUESTED_SEARCH: &str = "is:pr is:open archived:false review-requested:@me sort:updated-desc";
/// Others' PRs you're assigned to, of which those assigned since your latest review wait on it
/// (`PrRaw::assigned_review`); your own, which people often assign themselves, never do.
const ASSIGNED_SEARCH: &str = "is:pr is:open archived:false assignee:@me -author:@me sort:updated-desc";

/// What went wrong asking `gh`. The board says it in `Display`'s words, and the engine goes by
/// which it is: an account out of requests is left alone until its hour ends, and one that asked
/// for too much at once for as long as GitHub says. `said` is what GitHub said of a limit, for
/// `server.log`.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// `gh` couldn't be started: it isn't on this Mac.
    NotInstalled,
    /// `gh` isn't signed in, or GitHub turned its sign-in away.
    SignedOut,
    /// The account has no requests left this hour; when the hour ends, where GitHub said.
    RateLimited { resets: Option<i64>, said: String },
    /// The account asked for too much in a short time, however many requests are left this hour:
    /// GitHub's secondary rate limit. How long GitHub said to wait, in milliseconds, where it did.
    SecondaryLimit { wait: Option<i64>, said: String },
    /// Anything else, in the words the board says it in.
    Other(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Failure::NotInstalled => "GitHub: install the gh CLI and sign in with `gh auth login` to see PRs",
            Failure::SignedOut => "GitHub: sign in again with `gh auth login` to see PRs",
            Failure::RateLimited { .. } => "GitHub: your account's rate limit is used up, so PRs wait until it resets. `gh` and your agents draw on the same limit.",
            Failure::SecondaryLimit { .. } => "GitHub: your account asked for too much in a short time, so PRs wait a while before Codealong asks again. `gh` and your agents draw on the same limit.",
            Failure::Other(text) => text,
        })
    }
}

impl Failure {
    /// In a few words, for a notice's title.
    pub fn title(&self) -> &'static str {
        match self {
            Failure::RateLimited { .. } => "GitHub rate limit reached",
            Failure::SecondaryLimit { .. } => "GitHub asked for a pause",
            Failure::NotInstalled => "GitHub CLI isn't installed",
            Failure::SignedOut => "Signed out of GitHub",
            Failure::Other(_) => "GitHub didn't answer",
        }
    }

    /// Whether it's GitHub turning the account down for one of its limits, as it would whatever
    /// else was asked of it now.
    pub fn rate_limited(&self) -> bool {
        matches!(self, Failure::RateLimited { .. } | Failure::SecondaryLimit { .. })
    }
}

/// What an answer's headers say of the account's limits (`answer_parts`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Limits {
    points: Option<Points>,
    /// How long to wait before asking again (`Retry-After`), in milliseconds.
    retry_after: Option<i64>,
}

impl std::fmt::Display for Limits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(wait) = self.retry_after {
            write!(f, " (retry after {} s)", wait / 1000)?;
        }
        if let Some(points) = self.points {
            write!(f, " ({} points left this hour)", points.left)?;
        }
        Ok(())
    }
}

/// Why GitHub gave a query no answer, as `gh` says it, with what the answer's headers say of the
/// account's limits, for `failed`.
#[derive(Debug)]
struct TurnedDown {
    said: String,
    limits: Limits,
}

impl std::fmt::Display for TurnedDown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.said)
    }
}

impl std::error::Error for TurnedDown {}

/// Why a query asked with `-i` answered nothing, for `failed`: `gh`'s words, and how its answer
/// begins.
fn unanswered(o: &procs::Output) -> anyhow::Error {
    let (limits, body) = answer_parts(&o.out);
    TurnedDown { said: format!("gh {} {}", o.err.trim(), body.chars().take(400).collect::<String>()), limits }.into()
}

/// Why a `gh` call for `what` failed, from what `gh` said, and what the answer's headers say of
/// the account's limits where they came with it (`TurnedDown`).
fn failed(e: &anyhow::Error, what: &str) -> Failure {
    let msg = e.to_string();
    let limits = e.downcast_ref::<TurnedDown>().map(|t| t.limits).unwrap_or_default();
    if msg.contains("couldn't start") {
        Failure::NotInstalled
    } else if msg.contains("auth login") || msg.contains("HTTP 401") {
        Failure::SignedOut
    } else if let Some(limit) = limited(&msg, limits) {
        limit
    } else {
        // What the board says leaves out why, so `server.log` has it.
        eprintln!("GitHub: couldn't load {what}: {}", before_page(&msg));
        Failure::Other(format!("GitHub: couldn't load {what}"))
    }
}

/// What was said of a failure without the web page it came with, for `server.log`: GitHub's gateway
/// answers in HTML, which says no more than `gh`'s `HTTP 502` before it.
fn before_page(said: &str) -> &str {
    let lower = said.to_ascii_lowercase();
    let page = ["<html", "<!doctype"].iter().filter_map(|tag| lower.find(tag)).min();
    said[..page.unwrap_or(said.len())].trim()
}

/// Which of GitHub's limits a call was turned down for, if it was, as GitHub documents them
/// (`.claude/rules/github.md`). Its words tell the two apart, and are the whole of it where a
/// refusal comes with no headers. A secondary limit's says how long to wait in `Retry-After`; with
/// none, and no points left either, it's the hour that's waited out. When the hour ends is known
/// only from a counter that's spent, or as good as: GitHub has more than one (`Points`).
fn limited(said: &str, limits: Limits) -> Option<Failure> {
    let words = said.to_lowercase();
    let any = words.contains("rate limit");
    if !any && !words.contains("http 429") {
        return None;
    }
    let secondary = !any || words.contains("secondary rate limit");
    let spent = limits.points.is_some_and(|p| p.left == 0);
    let said = format!("{}{limits}", said.split_whitespace().collect::<Vec<_>>().join(" "));
    Some(if secondary && (limits.retry_after.is_some() || !spent) {
        Failure::SecondaryLimit { wait: limits.retry_after, said }
    } else {
        Failure::RateLimited { resets: limits.points.filter(|p| p.left < RESERVE).map(|p| p.resets), said }
    })
}

/// A read of GitHub's, `ask`, asked once more at once when its connection was never made or was
/// lost (`connection_lost`), which `said` finds in what a `gh` that failed printed. While
/// something fills this Mac's connection, some of the reads a poll starts together give up on
/// GitHub's handshake after Go's ten seconds as the others get through in three to seven, and one
/// that did put up the notice that GitHub didn't answer until the next poll, a minute later (five
/// times or more on 2026-12-26). One GitHub turned down would be turned down again, and one that took
/// `gh`'s whole time has waited long enough. A 502 or 504 is GitHub giving up on a query that took it
/// ten seconds, for which it takes points too: the same query at once would only spend more, so it's
/// the next poll's, a minute later. One whose answer came back with nothing in it, or
/// stopped partway (`CUT_OFF`), is asked once more too. Only for what changes nothing on GitHub: a
/// change whose connection was lost, or whose answer was cut off, may have been made.
fn read<T>(ask: impl Fn() -> Result<T>, said: impl Fn(&T) -> &str) -> Result<T> {
    let answer = ask();
    let words = words_of(&answer, said);
    let why = if connection_lost(&words) {
        "connection was lost"
    } else if cut_off(&words) {
        "answer was empty or cut off"
    } else {
        return answer;
    };
    eprintln!("GitHub's {why}, so it's asked again: {}", words.trim());
    ask()
}

/// What went wrong with a read, as `read` goes by it: what `said` finds in what was printed, or why
/// nothing was.
fn words_of<T>(answer: &Result<T>, said: impl Fn(&T) -> &str) -> String {
    match answer {
        Ok(printed) => said(printed).to_string(),
        Err(e) => format!("{e:#}"),
    }
}

/// All that `gh api graphql` says of an answer with no body, or whose body stopped partway: Go's
/// words for JSON that ends too soon, of what GitHub sent and never of what it was asked
/// (`parseErrorResponse` in `gh` 2.91.0's api.go). Seen twice in a day by 2027-01-01. Not one
/// of `util::GO_CONNECTION_LOST`, which `agy` goes by too: a Go program says it of any JSON that
/// ends too soon, whoever's it was.
const CUT_OFF: &str = "unexpected end of JSON input";

/// What's said of an answer that was empty or stopped partway where `gh` printed it as it came and
/// exited well, as it does with a REST one (`rest`).
const UNSAID: &str = "gh said nothing of it";

/// Whether a read's answer was empty or cut off, by what was said of it.
fn cut_off(said: &str) -> bool {
    said == UNSAID || said.lines().any(|l| l.trim_end().ends_with(CUT_OFF))
}

/// What a `gh` that failed printed on stderr, for `read`. Nothing for one GitHub turned down, by
/// the status its answer begins with (`-i`): a refusal with no body has `CUT_OFF` for its only
/// words, and would be turned down again.
fn said_failing(o: &procs::Output) -> &str {
    let turned_down = o.out.starts_with("HTTP/") && o.out.split_whitespace().nth(1) != Some("200");
    if o.ok || turned_down { "" } else { &o.err }
}

/// A read outside the poll, whose failure is said where its answer would show: asked once more as the
/// poll's are (`read`). One that was empty or cut off both times says `DIDNT_ANSWER`, with what `gh`
/// said of it in `server.log`; any other failure is in `gh`'s words, for `gh_failed`.
fn read_whole(ask: impl Fn() -> Result<procs::Output>, said: impl Fn(&procs::Output) -> &str) -> Result<String> {
    let answer = read(ask, &said);
    let words = words_of(&answer, &said);
    if cut_off(&words) {
        eprintln!("GitHub's answer was empty or cut off again: {}", words.trim());
        return Err(anyhow!(DIDNT_ANSWER));
    }
    answer.and_then(answer_of)
}

/// GitHub's answer to the GraphQL `query` about PR `number` of `slug`, which changes nothing, or why
/// there's none (`gh_failed`). Asked with its headers (`said_failing`).
pub(crate) fn query_pr(query: &str, slug: &str, number: u64, timeout: Duration) -> Result<String> {
    let (owner, name) = slug.split_once('/').ok_or_else(|| anyhow!("bad repo {slug}"))?;
    let (query, owner, name, number) = (format!("query={query}"), format!("owner={owner}"), format!("name={name}"), format!("number={number}"));
    let args = ["api", "graphql", "-i", "-f", &query, "-f", &owner, "-f", &name, "-F", &number];
    read_whole(|| procs::run_output("gh", &args, None, timeout), |o| if o.ok && !is_json(answer_parts(&o.out).1) { UNSAID } else { said_failing(o) }).map_err(gh_failed)
}

/// GitHub's answer to a REST read, `gh api` with `args`, which `whole` tells from one that was cut
/// off (`said_of_rest`).
pub(crate) fn rest(args: &[&str], whole: impl Fn(&str) -> bool, timeout: Duration) -> Result<String> {
    let args = [&["api"], args].concat();
    read_whole(|| procs::run_output("gh", &args, None, timeout), |o| said_of_rest(o, &whole))
}

/// What's said of a REST read, for `read`. `gh` reads none of the answer and exits well whatever
/// came, so one that isn't `whole` is `UNSAID`. A refusal's is the one it reads, so `CUT_OFF` is a
/// refusal with nothing in it, which would be turned down again.
fn said_of_rest(o: &procs::Output, whole: impl Fn(&str) -> bool) -> &str {
    match o.ok {
        true if !whole(&o.out) => UNSAID,
        false if !cut_off(&o.err) => &o.err,
        _ => "",
    }
}

/// Whether an answer came whole: JSON that stops partway, or isn't there, doesn't parse.
pub(crate) fn is_json(body: &str) -> bool {
    serde_json::from_str::<serde::de::IgnoredAny>(body).is_ok()
}

/// What a `gh` that couldn't reach GitHub says, beside a lost connection's words
/// (`connection_lost`: "error connecting to api.github.com" over "check your internet connection or
/// https://githubstatus.com", seen on 2026-10-17 starting a review just after a wake), which a try a
/// few minutes later may get past: `procs::run`'s for one that took too long, and the gateway errors
/// GitHub answers with while it's struggling, in gh's `HTTP <code>: <reason>`. And `DIDNT_ANSWER`,
/// which `gh_failed` says in place of all of them.
const UNREACHABLE: &[&str] = &["timed out after", "HTTP 502", "HTTP 503", "HTTP 504", DIDNT_ANSWER];

/// Whether a `gh` call's connection to GitHub was never made or was lost, as it says it: its own
/// words for a name that didn't look up, or a line ending in Go's (`util::GO_CONNECTION_LOST`).
fn connection_lost(said: &str) -> bool {
    said.contains("error connecting to") || said.lines().any(|l| codealong_sys::util::GO_CONNECTION_LOST.iter().any(|w| l.trim_end().ends_with(w)))
}

/// Whether a `gh` call failed for want of reaching GitHub, not because of what it asked: gh's
/// words for it (`UNREACHABLE`), or for a connection lost or never made (`connection_lost`).
/// What's tried again later rather than given up on. `said` is the error as `util::words` has it,
/// lines and all.
pub fn unreachable(said: &str) -> bool {
    UNREACHABLE.iter().any(|w| said.contains(w)) || connection_lost(said)
}

/// What's said of a read from GitHub that couldn't reach it (`unreachable`), whatever `gh` said:
/// the same words each time, as the board's notice has them (`Failure::title`), so a PR's details,
/// whose reads all fail for it together, say it once (PrInspector.tsx, report.ts
/// `GITHUB_DIDNT_ANSWER`, which a test holds to these words).
pub const DIDNT_ANSWER: &str = "GitHub didn't answer.";

/// A `gh` read's failure as it's said: `DIDNT_ANSWER` for one that couldn't reach GitHub, else
/// gh's own words after "GitHub: ".
pub(crate) fn gh_failed(e: anyhow::Error) -> anyhow::Error {
    if unreachable(&format!("{e:#}")) {
        anyhow!(DIDNT_ANSWER)
    } else {
        anyhow!("GitHub: {e}")
    }
}

/// One PR, as the board reads PRs, for a link to one the board doesn't list; and who `gh` is
/// signed in as.
pub fn one_with(slug: &str, number: u64, match_author: AuthorMatcher) -> Result<(PrRaw, Option<String>)> {
    let (owner, name) = slug.split_once('/').ok_or_else(|| anyhow!("bad repo {slug}"))?;
    let args = [format!("query={ONE_QUERY}{PR_FIELDS}{ASKED_FIELDS}"), format!("owner={owner}"), format!("name={name}"), format!("number={number}")];
    // Said where the link is, in a sentence of its own: nothing here is a notice.
    let out = procs::run("gh", &["api", "graphql", "-f", &args[0], "-f", &args[1], "-f", &args[2], "-F", &args[3]], None, Duration::from_secs(20)).map_err(|e| match failed(&e, "the PR") {
        Failure::NotInstalled => anyhow!("Install the gh CLI and sign in with `gh auth login` to see PRs."),
        Failure::SignedOut => anyhow!("Sign in again with `gh auth login` to see PRs."),
        Failure::RateLimited { said, .. } | Failure::SecondaryLimit { said, .. } => {
            eprintln!("GitHub: couldn't load the PR: {said}");
            anyhow!("GitHub didn't answer for {slug}#{number}.")
        }
        _ if e.to_string().contains("Could not resolve") => anyhow!("GitHub has no PR #{number} in {slug} that you can see."),
        _ => anyhow!("GitHub didn't answer for {slug}#{number}."),
    })?;
    parse_one_with(&out, match_author)
}

const ONE_QUERY: &str = r#"
query($owner: String!, $name: String!, $number: Int!) {
  viewer { login }
  repository(owner: $owner, name: $name) { pullRequest(number: $number) { ...pr mergeStateStatus ...asked } }
}
"#;

pub fn parse_one_with(json: &str, match_author: AuthorMatcher) -> Result<(PrRaw, Option<String>)> {
    let v: Value = serde_json::from_str(json)?;
    let n = v.pointer("/data/repository/pullRequest").filter(|n| !n.is_null()).ok_or_else(|| anyhow!("GitHub didn't return the PR"))?;
    let login = v.pointer("/data/viewer/login").and_then(Value::as_str);
    let pr = parse_alone(n, login, match_author).ok_or_else(|| anyhow!("GitHub's answer for the PR didn't read"))?;
    Ok((pr, login.map(String::from)))
}

/// A PR asked for by its number (`...pr mergeStateStatus ...asked`) rather than among its repo's.
fn parse_alone(n: &Value, login: Option<&str>, match_author: AuthorMatcher) -> Option<PrRaw> {
    let mut pr = parse_pr(n, match_author)?;
    // As on the board, where it's asked only of open PRs. Without the review search, a request
    // to a team you're on isn't counted as yours, but the team is among those asked.
    if pr.state.is_open() {
        pr.review_requested = asked_of(n, login, false);
        pr.requested_by = pr.review_requested.then(|| asker_of(n, login)).flatten();
        pr.requested_at = pr.review_requested.then(|| asked_at(n, login)).flatten();
        pr.reviewers_asked = asked_of_whom(n, login);
        pr.assigned = assigned_of(n, login);
        ((pr.said, pr.said_from), pr.changes_asked) = (said_of(n), changes_asked_of(n));
    } else {
        pr.merge = Merge::Unknown;
    }
    Some(pr)
}

// ---- The PRs sessions made where the board reads no repo's PRs ----
//
// A session's records name the PRs it made or changed (prlinks.rs), wherever they are: an
// upstream project's, a list's it added you to, a repo of yours with no checkout here. Those in
// repos whose PRs aren't read (board.rs `polled_slugs`) are read here, by their numbers, a
// `MADE_GROUP` of them to a query, the queries at once. 26 such PRs, 24 of them there to see,
// cost 2 points in one query and took 8 s (2026-11-03). With no glance to tell a change (one
// for them took 2.6 s more, a point a minute), what was read stands for `RESYNC_MS` while the
// PRs asked for stay the same, as long as `BUSY_MS` while one's checks run.

/// PRs asked for in one query.
const MADE_GROUP: usize = 20;

/// The key the PRs sessions made go by, among stamps and kept answers.
pub const MADE: &str = "made";

/// A query for `n` PRs by their numbers, `m0` to `m<n-1>`, each read as `ONE_QUERY` reads one.
fn made_query(n: usize) -> String {
    let vars: Vec<String> = (0..n).map(|i| format!("$o{i}: String!, $n{i}: String!, $k{i}: Int!")).collect();
    let fields: String = (0..n).map(|i| format!("  m{i}: repository(owner: $o{i}, name: $n{i}) {{ pullRequest(number: $k{i}) {{ ...pr mergeStateStatus ...asked }} }}\n")).collect();
    format!("query({}) {{\n  viewer {{ login }}\n{fields}}}\n{PR_FIELDS}{ASKED_FIELDS}", vars.join(", "))
}

/// GitHub's answer for the PRs `keys` names (`owner/name#number`), `MADE_GROUP` to a query, put
/// together as one answer for `parse_made`, with the keys asked for (`asked`): GitHub answers a
/// repo's old name with the repo as it's named now. A PR GitHub doesn't show fails its query, with
/// the rest answered (as `glance_some` has it), so a query fails only when it answered nothing,
/// and then the read does: the PRs read before stand, rather than the group's going missing.
fn fetch_made_text(keys: &[String]) -> std::result::Result<String, Failure> {
    let answers: Vec<std::result::Result<Value, Failure>> = std::thread::scope(|scope| {
        let asked: Vec<_> = keys.chunks(MADE_GROUP).map(|group| scope.spawn(move || fetch_made_group(group))).collect();
        asked.into_iter().map(|a| a.join().unwrap_or_else(|_| Err(Failure::Other("GitHub: couldn't load the PRs sessions made".into())))).collect()
    });
    let mut data = serde_json::Map::new();
    for (i, answer) in answers.into_iter().enumerate() {
        let Value::Object(part) = answer? else { continue };
        for (key, value) in part {
            // Each group numbers its PRs from 0: they're numbered across the groups here.
            let key = match key.strip_prefix('m').and_then(|n| n.parse::<usize>().ok()) {
                Some(n) => format!("m{}", i * MADE_GROUP + n),
                None => key,
            };
            data.insert(key, value);
        }
    }
    Ok(serde_json::json!({ "data": data, "asked": keys }).to_string())
}

/// One query of `fetch_made_text`'s: what came back under `data`.
fn fetch_made_group(keys: &[String]) -> std::result::Result<Value, Failure> {
    let mut fields = vec![("-f", format!("query={}", made_query(keys.len())))];
    for (i, key) in keys.iter().enumerate() {
        let (slug, number) = key.split_once('#').unwrap_or((key, ""));
        let (owner, name) = slug.split_once('/').unwrap_or((slug, ""));
        fields.extend([("-f", format!("o{i}={owner}")), ("-f", format!("n{i}={name}")), ("-F", format!("k{i}={number}"))]);
    }
    let mut args = vec!["api", "graphql", "-i"];
    for (flag, field) in &fields {
        args.extend([*flag, field.as_str()]);
    }
    let o = read(|| procs::run_output("gh", &args, None, Duration::from_secs(30)), said_failing).map_err(|e| failed(&e, "the PRs sessions made"))?;
    let data = serde_json::from_str::<Value>(answer_parts(&o.out).1).ok().and_then(|v| v.get("data").cloned()).filter(|d| d.as_object().is_some_and(|d| d.values().any(|v| !v.is_null())));
    // With nothing answered, why is in what it printed: a refusal for want of points comes as an
    // error in the answer.
    data.ok_or_else(|| failed(&unanswered(&o), "the PRs sessions made"))
}

/// The PRs `fetch_made_text` read, each under its repo as it was asked for: the name the session's
/// records and a project's remote know it by, which GitHub's link spells as it is now. The link's
/// spelling is kept where it's the same name in another case.
pub fn parse_made_with(json: &str, match_author: AuthorMatcher) -> Result<Made> {
    let v: Value = serde_json::from_str(json)?;
    let data = v.get("data").and_then(Value::as_object).ok_or_else(|| anyhow!("no data in response"))?;
    let asked: Vec<&str> = v.get("asked").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    let login = data.get("viewer").and_then(|w| w.get("login")).and_then(Value::as_str);
    let mut prs: Vec<(String, PrRaw)> = data
        .iter()
        .filter_map(|(alias, repo)| {
            let i: usize = alias.strip_prefix('m')?.parse().ok()?;
            let pr = parse_alone(repo.get("pullRequest").filter(|n| !n.is_null())?, login, match_author)?;
            let linked = pr_key_from_url(&pr.url)?;
            let (now, _) = linked.split_once('#')?;
            let slug = match asked.get(i).and_then(|key| key.split_once('#')) {
                Some((was, _)) if !was.eq_ignore_ascii_case(now) => was,
                _ => now,
            };
            Some((slug.to_string(), pr))
        })
        .collect();
    prs.sort_by(|(a, p), (b, q)| (a.to_lowercase(), p.number).cmp(&(b.to_lowercase(), q.number)));
    Ok(Made { login: login.map(String::from), prs, asked: asked.iter().map(|k| k.to_string()).collect() })
}

// ---- Whether a commit is the last of a PR that merged ----
//
// GitHub deletes a merged PR's branch, so a worktree whose branch went in through one is left
// with commits on no remote, and when the default branch changed the same files again since,
// nothing in git says its work landed (`git::unpushed_by`). GitHub still ties each commit to the
// PRs it was in (`associatedPullRequests`), the merged ones too, and keeps their commits; a
// commit that's a merged PR's `headRefOid` went in with everything it holds. Read for real on
// 2026-11-18, over 31 worktrees' HEADs in one repo: each of the 27 whose PR had merged was its
// PR's `headRefOid` exactly, a commit GitHub never had was `null` under its alias with no error,
// and the query cost 1 point. Asked for by ghpoll.rs (`Heads`), kept in `HEADS_FILE`.

/// Commits asked about in one query: 20 aliases of 5 PRs each could return 100 nodes, a point.
const HEADS_GROUP: usize = 20;

/// Where what GitHub said of worktrees' HEADs is kept between launches, in the cache folder.
const HEADS_FILE: &str = "merged-heads.json";

/// What GitHub said of a commit: the merged PR whose last commit it is (`owner/name#number`), or
/// none, and when it was said, by the clock.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Head {
    pub pr: Option<String>,
    pub at: i64,
}

/// The file `HEADS_FILE` is.
pub fn heads_file() -> PathBuf {
    saved_dir().join(HEADS_FILE)
}

/// How long what GitHub said of a commit is kept: one no worktree is at any more drops out, and
/// one still wanted is asked again.
pub const HEAD_KEPT_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// What's kept in `file` and not kept too long (`HEAD_KEPT_MS`): nothing when it's missing or
/// doesn't parse, as any answer kept here.
pub fn kept_heads(file: &Path) -> HashMap<String, Head> {
    let mut kept: HashMap<String, Head> = std::fs::read_to_string(file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    let now = now_ms();
    kept.retain(|_, h| now - h.at < HEAD_KEPT_MS);
    kept
}

/// Keeps `heads` in `file`, in one step, readable only by you: it names private repos' PRs.
pub fn keep_heads(file: &Path, heads: &HashMap<String, Head>) {
    if let Ok(text) = serde_json::to_string(heads) {
        let _ = codealong_sys::store::write_private(file, text);
    }
}

/// What's kept of a commit goes by its repo too, by the name the repo's remote has: GitHub's no
/// is for the repo it was asked of, where a fork can have the same commit.
pub fn head_key(slug: &str, head: &str) -> String {
    format!("{} {head}", slug.to_lowercase())
}

/// The commit a `head_key` is of.
pub fn head_of_key(key: &str) -> Option<&str> {
    key.rsplit_once(' ').map(|(_, head)| head)
}

/// The merged PR whose last commit `head` is, as kept (`HEADS_FILE`), in whichever repo: what
/// cleanup.rs goes by when it checks a worktree again.
pub fn merged_pr(head: &str) -> Option<String> {
    kept_heads(&heads_file()).into_iter().find(|(key, h)| h.pr.is_some() && head_of_key(key) == Some(head)).and_then(|(_, h)| h.pr)
}

/// Whether `branch` heads a pull request open in the repo `slug`, as GitHub says now (`gh pr
/// list --head`): what the worktree sweep asks before removing a worktree whose board shows no
/// PR, as a poll reads only a repo's most recently updated open PRs. One from a fork whose
/// branch has the same name isn't this branch's.
pub fn has_open_pr(slug: &str, branch: &str) -> Result<bool> {
    let o = procs::run_output("gh", &["pr", "list", "--repo", slug, "--head", branch, "--state", "open", "--json", "isCrossRepository", "--limit", "20"], None, Duration::from_secs(30))?;
    if !o.ok {
        return Err(anyhow!("gh {}", o.err.trim()));
    }
    open_here(&o.out).ok_or_else(|| anyhow!("gh's answer didn't read: {}", o.out.chars().take(200).collect::<String>()))
}

/// Whether `gh pr list --json isCrossRepository` listed a PR from the repo itself.
fn open_here(json: &str) -> Option<bool> {
    let prs: Vec<Value> = serde_json::from_str(json).ok()?;
    Some(prs.iter().any(|pr| pr.get("isCrossRepository").and_then(Value::as_bool) == Some(false)))
}

/// A query for `n` commits of one repo, `c0` to `c<n-1>`, and the PRs each was in.
fn heads_query(n: usize) -> String {
    let vars: Vec<String> = (0..n).map(|i| format!("$c{i}: GitObjectID!")).collect();
    let fields: String = (0..n).map(|i| format!("    c{i}: object(oid: $c{i}) {{ ... on Commit {{ associatedPullRequests(first: 5) {{ nodes {{ number merged headRefOid }} }} }} }}\n")).collect();
    format!("query($owner: String!, $name: String!, {}) {{\n  repository(owner: $owner, name: $name) {{\n{fields}  }}\n}}\n", vars.join(", "))
}

/// For each of `heads`, commits in the repo `slug`, the merged PR whose last commit it is, or
/// none: GitHub tied it to no PR that merged at it, or never had it. A commit GitHub didn't
/// answer for is left out, and why the asking stopped comes with what it had found by then.
pub fn merged_heads(slug: &str, heads: &[String]) -> (Vec<(String, Option<String>)>, Option<Failure>) {
    let (owner, name) = slug.split_once('/').unwrap_or((slug, ""));
    let mut said = Vec::new();
    for group in heads.chunks(HEADS_GROUP) {
        let mut fields = vec![format!("query={}", heads_query(group.len())), format!("owner={owner}"), format!("name={name}")];
        fields.extend(group.iter().enumerate().map(|(i, head)| format!("c{i}={head}")));
        let mut args = vec!["api", "graphql", "-i"];
        for field in &fields {
            args.extend(["-f", field.as_str()]);
        }
        let o = match read(|| procs::run_output("gh", &args, None, Duration::from_secs(30)), said_failing) {
            Ok(o) => o,
            Err(e) => return (said, Some(failed(&e, "merged PRs"))),
        };
        // With no repository answered, why is in what it printed: a refusal for want of points
        // comes as an error in the answer.
        match parse_heads(answer_parts(&o.out).1, slug, group) {
            Some(found) => said.extend(found),
            None => return (said, Some(failed(&unanswered(&o), "merged PRs"))),
        }
    }
    (said, None)
}

/// What `heads_query` brought for `heads`, in order: the merged PR whose `headRefOid` each is, by
/// `slug`, or none for a commit GitHub never had (`null` with no error). A commit an error names
/// (its alias `null` too), or whose alias came back without its PRs, is left out: it wasn't
/// answered. None when no repository came back.
fn parse_heads(json: &str, slug: &str, heads: &[String]) -> Option<Vec<(String, Option<String>)>> {
    let v: Value = serde_json::from_str(json).ok()?;
    let repo = v.pointer("/data/repository").filter(|r| r.is_object())?;
    // An error's path is `["repository", "c3", ...]`.
    let failed: BTreeSet<&str> = v.get("errors").and_then(Value::as_array).into_iter().flatten().filter_map(|e| e.get("path")?.get(1)?.as_str()).collect();
    Some(
        heads
            .iter()
            .enumerate()
            .filter_map(|(i, head)| {
                let alias = format!("c{i}");
                if failed.contains(alias.as_str()) {
                    return None;
                }
                let commit = repo.get(&alias)?;
                if commit.is_null() {
                    return Some((head.clone(), None));
                }
                let nodes = commit.pointer("/associatedPullRequests/nodes")?.as_array()?;
                let merged = nodes.iter().find(|n| n.get("merged").and_then(Value::as_bool) == Some(true) && n.get("headRefOid").and_then(Value::as_str) == Some(head.as_str()));
                Some((head.clone(), merged.and_then(|n| n.get("number")?.as_u64()).map(|n| format!("{slug}#{n}"))))
            })
            .collect(),
    )
}

pub fn parse_with(json: &str, match_author: AuthorMatcher) -> Result<RepoPrs> {
    let v: Value = serde_json::from_str(json)?;
    let repo = v.pointer("/data/repository").ok_or_else(|| anyhow!("no repository in response"))?;
    let requested: std::collections::HashSet<u64> = v
        .pointer("/data/requested/nodes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|n| n.get("number").and_then(Value::as_u64))
        .collect();
    let login = v.pointer("/data/viewer/login").and_then(Value::as_str);
    let mut prs = Vec::new();
    for key in ["open", "done"] {
        let Some(nodes) = repo.pointer(&format!("/{key}/nodes")).and_then(Value::as_array) else { continue };
        for n in nodes {
            if let Some(mut pr) = parse_pr(n, match_author) {
                pr.review_requested = pr.state.is_open() && asked_of(n, login, requested.contains(&pr.number));
                pr.requested_by = pr.review_requested.then(|| asker_of(n, login)).flatten();
                pr.requested_at = pr.review_requested.then(|| asked_at(n, login)).flatten();
                if pr.state.is_open() {
                    pr.reviewers_asked = asked_of_whom(n, login);
                    pr.assigned = assigned_of(n, login);
                    ((pr.said, pr.said_from), pr.changes_asked) = (said_of(n), changes_asked_of(n));
                }
                // The open and the done are read apart, and each a page at a time (`paged`), so a
                // PR merged or updated between two reads can come twice: as it was last updated, and
                // ended where both say the same second, which is all `updatedAt` tells.
                let last = |p: &PrRaw| (p.updated_at, !p.state.is_open());
                match prs.iter_mut().find(|p: &&mut PrRaw| p.number == pr.number) {
                    Some(had) if last(had) < last(&pr) => *had = pr,
                    Some(_) => {}
                    None => prs.push(pr),
                }
            }
        }
    }
    let deployments = repo.get("deployments").map(deployments::parse_deployments).unwrap_or_default();
    let deploys = Deploys { deployments, merged: deployments::merged_commits(repo) };
    Ok(RepoPrs { login: login.map(String::from), prs, deploys })
}

/// The searches' PRs that still wait on your review: the requests' search can go on listing one
/// you've reviewed, which the PR's own requests settle (`asked_of`), and the assignments' lists
/// every PR of someone else's you're assigned to, of which only those assigned since your latest
/// review wait on it (`assigned_review`). One that both list is the requests'.
pub fn parse_requested_with(json: &str, match_author: AuthorMatcher) -> Result<Requested> {
    let v: Value = serde_json::from_str(json)?;
    let nodes = v.pointer("/data/search/nodes").and_then(Value::as_array).ok_or_else(|| anyhow!("no search in response"))?;
    let assigned = v.pointer("/data/assigned/nodes").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let login = v.pointer("/data/viewer/login").and_then(Value::as_str);
    // `found`: the requests' search lists it, which says a team you're on was asked.
    let read = |n: &Value, found: bool| -> Option<(String, PrRaw)> {
        let slug = n.pointer("/repository/nameWithOwner").and_then(Value::as_str)?;
        let mut pr = parse_pr(n, match_author)?;
        pr.review_requested = pr.state.is_open() && asked_of(n, login, found);
        pr.requested_by = asker_of(n, login);
        pr.requested_at = asked_at(n, login);
        pr.reviewers_asked = asked_of_whom(n, login);
        pr.assigned = assigned_of(n, login);
        ((pr.said, pr.said_from), pr.changes_asked) = (said_of(n), changes_asked_of(n));
        (pr.review_requested || pr.assigned_review(login).is_some()).then(|| (slug.to_string(), pr))
    };
    // A search read a page at a time (`paged`) can list a PR twice, when one updated meanwhile
    // moved it up a page.
    let mut prs: Vec<(String, PrRaw)> = Vec::new();
    for (slug, pr) in nodes.iter().filter_map(|n| read(n, true)).chain(assigned.iter().filter_map(|n| read(n, false))) {
        if !prs.iter().any(|(s, p)| *s == slug && p.number == pr.number) {
            prs.push((slug, pr));
        }
    }
    Ok(Requested { login: login.map(String::from), prs })
}

/// Whether a PR still waits on your review. GitHub's search is the only place that says a team
/// you're on was asked, but it can go on listing a PR for a while after you've reviewed it; the
/// PR's own review requests are as they are now. So a request to you is read from the PR, and
/// the search (`found`) counts only while the PR waits on a team, or on a reviewer you can't see.
fn asked_of(n: &Value, login: Option<&str>, found: bool) -> bool {
    let (Some(requests), Some(login)) = (n.pointer("/reviewRequests/nodes").and_then(Value::as_array), login) else { return found };
    requests.iter().any(|r| {
        let who = r.get("requestedReviewer").filter(|w| !w.is_null());
        match who.and_then(|w| w.get("__typename")).and_then(Value::as_str) {
            Some("User") => who.and_then(|w| w.get("login")).and_then(Value::as_str).is_some_and(|l| l.eq_ignore_ascii_case(login)),
            Some("Team") | None => found,
            _ => false,
        }
    })
}

/// Whose reviews a PR still waits on besides yours, as its review requests list them: people by
/// their login, teams by their name. Yours is `review_requested`, which counts a team you're on
/// too. A reviewer GitHub doesn't let you see (an empty `requestedReviewer`) is left out.
fn asked_of_whom(n: &Value, login: Option<&str>) -> Vec<String> {
    let Some(requests) = n.pointer("/reviewRequests/nodes").and_then(Value::as_array) else { return Vec::new() };
    requests
        .iter()
        .filter_map(|r| {
            let who = r.get("requestedReviewer").filter(|w| !w.is_null())?;
            let name = match who.get("__typename").and_then(Value::as_str) {
                Some("User") => who.get("login").and_then(Value::as_str).filter(|l| !login.is_some_and(|me| l.eq_ignore_ascii_case(me))),
                Some("Team") => who.get("name").and_then(Value::as_str),
                _ => None,
            };
            name.map(String::from)
        })
        .collect()
}

/// Who asked for your review: whoever made the latest request to you, else the latest to a team
/// or to a reviewer you can't see, which is how a request through a team you're on reads. It's
/// often not the author: a teammate asks for a review of a bot's PR.
fn asker_of(n: &Value, login: Option<&str>) -> Option<String> {
    latest_request(n, login)?.pointer("/actor/login").and_then(Value::as_str).map(String::from)
}

/// When your review was last asked for (the request `asker_of` reads), for how long it has
/// waited on you.
fn asked_at(n: &Value, login: Option<&str>) -> Option<i64> {
    latest_request(n, login)?.get("createdAt").and_then(Value::as_str).and_then(parse_rfc3339_ms)
}

/// The latest request to you among the PR's last review requests, else the latest to a team or
/// to a reviewer you can't see, which is how a request through a team you're on reads.
fn latest_request<'a>(n: &'a Value, login: Option<&str>) -> Option<&'a Value> {
    let events: Vec<&Value> = events_of(n, &["ReviewRequestedEvent"]).collect();
    fn reviewer(e: &Value) -> Option<&Value> {
        e.get("requestedReviewer").filter(|w| !w.is_null())
    }
    let you = events.iter().rev().find(|e| {
        let asked = reviewer(e).and_then(|w| w.get("login")).and_then(Value::as_str);
        login.is_some_and(|me| asked.is_some_and(|l| l.eq_ignore_ascii_case(me)))
    });
    let team = || events.iter().rev().find(|e| reviewer(e).and_then(|w| w.get("__typename")).and_then(Value::as_str) != Some("User"));
    you.or_else(team).copied()
}

/// The PR's last review requests and assignments (`timelineItems` in `ASKED_FIELDS`) of the
/// kinds named, oldest first.
fn events_of<'a>(n: &'a Value, kinds: &'a [&str]) -> impl Iterator<Item = &'a Value> {
    let events = n.pointer("/timelineItems/nodes").and_then(Value::as_array).into_iter().flatten();
    events.filter(|e| e.get("__typename").and_then(Value::as_str).is_some_and(|k| kinds.contains(&k)))
}

/// Who assigned you to a PR and when, as its last assignments say, while you're still assigned
/// to it. One you made yourself isn't anyone asking.
fn assigned_of(n: &Value, login: Option<&str>) -> Option<Assigned> {
    let me = login?;
    let yours = |e: &&Value| e.pointer("/assignee/login").and_then(Value::as_str).is_some_and(|l| l.eq_ignore_ascii_case(me));
    let last = events_of(n, &["AssignedEvent", "UnassignedEvent"]).filter(yours).last()?;
    let by = last.pointer("/actor/login").and_then(Value::as_str).filter(|by| !by.eq_ignore_ascii_case(me))?;
    let at = last.get("createdAt").and_then(Value::as_str).and_then(parse_rfc3339_ms)?;
    (last.get("__typename").and_then(Value::as_str) == Some("AssignedEvent")).then(|| Assigned { by: by.to_string(), at })
}

fn parse_pr(n: &Value, match_author: AuthorMatcher) -> Option<PrRaw> {
    let s = |k: &str| n.get(k).and_then(Value::as_str);
    let ts = |k: &str| s(k).and_then(parse_rfc3339_ms);
    let state = match (s("state")?, n.get("isDraft").and_then(Value::as_bool).unwrap_or(false), s("reviewDecision")) {
        ("MERGED", _, _) => PrState::Merged,
        ("CLOSED", _, _) => PrState::Closed,
        (_, true, _) => PrState::Draft,
        (_, _, Some("APPROVED")) => PrState::Approved,
        (_, _, Some("CHANGES_REQUESTED")) => PrState::Changes,
        _ => PrState::Open,
    };
    let contexts = n
        .pointer("/commits/nodes/0/commit/statusCheckRollup/contexts/nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let commit_msg = n.pointer("/commits/nodes/0/commit/message").and_then(Value::as_str);
    let authored_by = commit_msg.and_then(|t| authored_by_with(t, match_author)).or_else(|| s("body").and_then(|t| authored_by_with(t, match_author)));
    Some(PrRaw {
        number: n.get("number")?.as_u64()?,
        title: s("title")?.to_string(),
        url: s("url")?.to_string(),
        state,
        head_ref: s("headRefName")?.to_string(),
        head_owner: n.pointer("/headRepositoryOwner/login").and_then(Value::as_str).map(String::from),
        writes: n.pointer("/baseRepository/viewerPermission").and_then(Value::as_str).map(|p| prmerge::writes(Some(p))),
        merging: n.get("isInMergeQueue").and_then(Value::as_bool).unwrap_or(false) || n.get("autoMergeRequest").is_some_and(|a| !a.is_null()),
        head_oid: s("headRefOid").map(String::from),
        updated_at: ts("updatedAt").unwrap_or(0),
        merged_at: ts("mergedAt"),
        closed_at: ts("closedAt"),
        checks: tally(&contexts),
        merge: merge_of(s("mergeStateStatus")),
        author: n.pointer("/author/login").and_then(Value::as_str).map(String::from),
        base_ref: s("baseRefName").map(String::from),
        created_at: ts("createdAt").unwrap_or(0),
        additions: n.get("additions").and_then(Value::as_u64).unwrap_or(0),
        deletions: n.get("deletions").and_then(Value::as_u64).unwrap_or(0),
        changed_files: n.get("changedFiles").and_then(Value::as_u64).unwrap_or(0),
        review_requested: false,
        requested_by: None,
        requested_at: None,
        reviewers_asked: Vec::new(),
        assigned: None,
        authored_by,
        labels: labels_of(n),
        last_review: last_review_of(n),
        stale_approval: (state == PrState::Approved).then(|| stale_approval_of(n)).flatten(),
        head_at: n.pointer("/commits/nodes/0/commit/committedDate").and_then(Value::as_str).and_then(parse_rfc3339_ms),
        said: Vec::new(),
        said_from: None,
        changes_asked: Vec::new(),
    })
}

/// What was said on a PR lately, and the reviews asked for, oldest first: its last comments and
/// reviews (`said` in `ASKED_FIELDS`), a bot's left out, and its last review requests. A reply on
/// a thread is a review on GitHub, so it's there; one by someone GitHub no longer knows isn't.
/// With it, the time what was said is known from, where GitHub has more before (a bot's comments
/// count toward the twenty it gives, so its people's words can be further back).
fn said_of(n: &Value) -> (Vec<Said>, Option<i64>) {
    let nodes = n.pointer("/said/nodes").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let when = |w: &Value| w.get("createdAt").or_else(|| w.get("submittedAt")).and_then(Value::as_str).and_then(parse_rfc3339_ms);
    let more = n.pointer("/said/pageInfo/hasPreviousPage").and_then(Value::as_bool).unwrap_or(false);
    let from = if more { nodes.iter().filter_map(when).min() } else { None };
    let words = nodes.iter().filter_map(|w| {
        let author = w.get("author").filter(|a| !is_bot(a))?;
        let url = w.get("url").and_then(Value::as_str).map(String::from);
        Some(Said { who: author.get("login").and_then(Value::as_str)?.to_string(), at: when(w)?, asked: None, url })
    });
    let asks = events_of(n, &["ReviewRequestedEvent"]).filter_map(|e| {
        let asked = e.pointer("/requestedReviewer/login").and_then(Value::as_str)?;
        let at = e.get("createdAt").and_then(Value::as_str).and_then(parse_rfc3339_ms)?;
        Some(Said { who: e.pointer("/actor/login").and_then(Value::as_str).unwrap_or_default().to_string(), at, asked: Some(asked.to_string()), url: None })
    });
    let mut all: Vec<Said> = words.chain(asks).collect();
    all.sort_by_key(|s| s.at);
    (all, from)
}

/// An author that's an app's bot (`github-actions`, `vercel`), which GitHub names without the
/// `[bot]` that REST and its pages add: never someone to ask for a review, nor whose words count.
fn is_bot(author: &Value) -> bool {
    author.get("__typename").and_then(Value::as_str) == Some("Bot")
}

/// The reviewers whose review that counts asks for changes, from the PR's
/// `latestOpinionatedReviews`: each reviewer's latest that approved or asked for changes. A bot's
/// is left out: it can't be asked again.
fn changes_asked_of(n: &Value) -> Vec<ChangesAsked> {
    let reviews = n.pointer("/latestOpinionatedReviews/nodes").and_then(Value::as_array).into_iter().flatten();
    reviews
        .filter(|r| r.get("state").and_then(Value::as_str) == Some("CHANGES_REQUESTED") && !r.get("author").is_some_and(is_bot))
        .filter_map(|r| {
            Some(ChangesAsked {
                who: r.pointer("/author/login").and_then(Value::as_str)?.to_string(),
                at: r.get("submittedAt").and_then(Value::as_str).and_then(parse_rfc3339_ms)?,
                commit: r.pointer("/commit/oid").and_then(Value::as_str).map(String::from),
            })
        })
        .collect()
}

/// The approvals an approved PR has, where none is of the commit it's at: the repo doesn't dismiss
/// an approval when commits come (GitHub's "dismiss stale approvals"), so GitHub goes on counting
/// it, and can call the PR ready to merge with commits no reviewer approved. Read from its
/// `latestOpinionatedReviews` from people who may write to the repo, the ones that count, each
/// reviewer's latest that approved or asked for changes. None while one of them approves the
/// commit it's at, or one whose commit GitHub doesn't say, which can't be told stale; for a PR with
/// more reviewers than a page holds, one of whom may approve it; and for a PR whose reviews weren't
/// asked for, a merged or closed one.
fn stale_approval_of(n: &Value) -> Option<StaleApproval> {
    let head = n.get("headRefOid").and_then(Value::as_str)?;
    if n.pointer("/latestOpinionatedReviews/pageInfo/hasNextPage").and_then(Value::as_bool) != Some(false) {
        return None;
    }
    let reviews = n.pointer("/latestOpinionatedReviews/nodes").and_then(Value::as_array)?;
    let approvals: Vec<&Value> = reviews.iter().filter(|r| r.get("state").and_then(Value::as_str) == Some("APPROVED")).collect();
    let commit = |r: &Value| r.pointer("/commit/oid").and_then(Value::as_str).map(String::from);
    if approvals.is_empty() || approvals.iter().any(|r| commit(r).is_none_or(|c| c == head)) {
        return None;
    }
    let latest = approvals.iter().max_by_key(|r| r.get("submittedAt").and_then(Value::as_str).and_then(parse_rfc3339_ms))?;
    let by = approvals.iter().filter_map(|r| r.pointer("/author/login").and_then(Value::as_str).map(String::from)).collect();
    Some(StaleApproval { by, commit: commit(latest)? })
}

/// The review you last submitted on a PR. GitHub's `viewerLatestReview` is one object, which costs
/// no points, and it leaves out a draft of yours: with one begun after an approval, it still gave
/// the approval (2026-10-20). A state it doesn't say, or a draft after all, is no review.
fn last_review_of(n: &Value) -> Option<LastReview> {
    let r = n.get("viewerLatestReview").filter(|r| !r.is_null())?;
    let state = match r.get("state").and_then(Value::as_str)? {
        "APPROVED" => LastReviewState::Approved,
        "CHANGES_REQUESTED" => LastReviewState::Changes,
        "COMMENTED" => LastReviewState::Commented,
        "DISMISSED" => LastReviewState::Dismissed,
        _ => return None,
    };
    let words = r.get("body").and_then(Value::as_str).is_some_and(|b| !b.trim().is_empty() && !codealongs_only(b));
    Some(LastReview { state, commit: r.pointer("/commit/oid").and_then(Value::as_str).map(String::from), at: r.get("submittedAt").and_then(Value::as_str).and_then(parse_rfc3339_ms), words })
}

/// A PR's labels. A color that isn't six hex digits is left empty, since it goes into a window's
/// styles as it is; a label without a name is left out.
fn labels_of(n: &Value) -> Vec<PrLabel> {
    let nodes = n.pointer("/labels/nodes").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    nodes
        .iter()
        .filter_map(|l| {
            let name = l.get("name").and_then(Value::as_str).filter(|s| !s.trim().is_empty())?;
            let color = l.get("color").and_then(Value::as_str).filter(|c| c.len() == 6 && c.bytes().all(|b| b.is_ascii_hexdigit()));
            let description = l.get("description").and_then(Value::as_str).filter(|s| !s.trim().is_empty());
            Some(PrLabel { name: name.to_string(), color: color.unwrap_or_default().to_ascii_lowercase(), description: description.map(String::from) })
        })
        .collect()
}

/// Which harness wrote a commit or PR when a `Co-Authored-By:` trailer or `Generated with …`
/// line says so. Trailers are checked from the bottom up before `Generated with` lines so an
/// explicit trailer wins when a commit message or description mentions both.
pub fn authored_by_with(text: &str, match_line: AuthorMatcher) -> Option<Harness> {
    for line in text.lines().rev() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.get(..15).filter(|p| p.eq_ignore_ascii_case("co-authored-by:")).and_then(|_| trimmed.get(15..)) {
            if let Some(h) = match_line(rest, true) {
                return Some(h);
            }
        }
    }
    for line in text.lines().rev() {
        let cleaned = line.trim_start_matches(|c: char| !c.is_ascii_alphabetic());
        let rest = cleaned
            .get(..15)
            .filter(|p| p.eq_ignore_ascii_case("generated with "))
            .and_then(|_| cleaned.get(15..))
            .or_else(|| cleaned.get(..13).filter(|p| p.eq_ignore_ascii_case("generated by ")).and_then(|_| cleaned.get(13..)));
        if let Some(rest) = rest {
            if let Some(h) = match_line(rest, false) {
                return Some(h);
            }
        }
    }
    None
}


/// GitHub's `mergeStateStatus`. `HAS_HOOKS` is clean with server-side hooks to run on merge.
fn merge_of(status: Option<&str>) -> Merge {
    match status {
        Some("CLEAN") | Some("HAS_HOOKS") => Merge::Clean,
        Some("DIRTY") => Merge::Conflicts,
        Some("BEHIND") => Merge::Behind,
        Some("BLOCKED") | Some("DRAFT") => Merge::Blocked,
        Some("UNSTABLE") => Merge::Unstable,
        _ => Merge::Unknown,
    }
}

pub fn tally(contexts: &[Value]) -> Checks {
    let mut c = Checks::default();
    for ctx in contexts {
        let s = |k: &str| ctx.get(k).and_then(Value::as_str);
        match ctx.get("__typename").and_then(Value::as_str) {
            Some("CheckRun") => {
                let name = s("name").unwrap_or("check").to_string();
                if s("status") != Some("COMPLETED") {
                    c.pending += 1;
                    continue;
                }
                match s("conclusion") {
                    Some("SUCCESS") | Some("NEUTRAL") => c.passed += 1,
                    Some("SKIPPED") | Some("CANCELLED") | Some("STALE") => c.skipped += 1,
                    _ => {
                        c.failed += 1;
                        c.failing.push(name);
                    }
                }
            }
            Some("StatusContext") => match s("state") {
                Some("SUCCESS") => c.passed += 1,
                Some("PENDING") | Some("EXPECTED") => c.pending += 1,
                _ => {
                    c.failed += 1;
                    c.failing.push(s("context").unwrap_or("status").to_string());
                }
            },
            _ => {}
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_branch_has_a_pr_open_only_from_the_repo_itself() {
        assert_eq!(open_here("[]"), Some(false));
        assert_eq!(open_here(r#"[{"isCrossRepository":false}]"#), Some(true));
        // A fork's branch of the same name is another branch.
        assert_eq!(open_here(r#"[{"isCrossRepository":true}]"#), Some(false));
        assert_eq!(open_here("not json"), None);
    }

    /// Minimal synthetic author matcher for testing trailer/credit parsing in isolation;
    /// real per-harness `Adapter::matches_author_line` rules are tested in `codealong-engine::github`.
    fn test_author(s: &str, email_domains: bool) -> Option<Harness> {
        let lower = s.to_ascii_lowercase();
        if lower.contains("alpha") || (email_domains && lower.contains("@acme.test")) {
            Some(Harness::Claude)
        } else if lower.contains("beta") {
            Some(Harness::Codex)
        } else {
            None
        }
    }

    fn authored_by(text: &str) -> Option<Harness> {
        authored_by_with(text, test_author)
    }

    fn parse(json: &str) -> Result<RepoPrs> {
        parse_with(json, test_author)
    }

    fn parse_one(json: &str) -> Result<(PrRaw, Option<String>)> {
        parse_one_with(json, test_author)
    }

    fn parse_requested(json: &str) -> Result<Requested> {
        parse_requested_with(json, test_author)
    }

    fn parse_made(json: &str) -> Result<Made> {
        parse_made_with(json, test_author)
    }

    fn parse_pr(n: &Value) -> Option<PrRaw> {
        super::parse_pr(n, test_author)
    }

    fn fresh(dir: &Path, slugs: &[String], made: &[String], now: SystemTime) -> Option<Vec<Answer>> {
        poll::fresh(dir, slugs, made, now, test_author)
    }

    #[test]
    fn what_changed_since_a_commit_is_its_files_diffs_unless_the_branch_was_rewritten() {
        let ahead = r#"{"status":"ahead","files":[{"filename":"a.rs","patch":"@@ -1 +1 @@\n-a\n+b"},{"filename":"logo.png"}]}"#;
        let diff = changes_of(ahead).unwrap().unwrap();
        assert!(diff.starts_with("diff --git a/a.rs b/a.rs\n@@ -1 +1 @@\n-a\n+b\n"), "{diff}");
        assert!(diff.contains("diff --git a/logo.png b/logo.png\n(GitHub shows no diff"), "{diff}");
        assert_eq!(changes_of(r#"{"status":"diverged","files":[]}"#).unwrap(), None);
        assert!(changes_of("not json").is_err());
    }

    #[test]
    fn what_changed_since_your_review_is_a_comparison_unless_the_branch_was_rewritten() {
        let ahead = r#"{"status":"ahead","ahead_by":3,"behind_by":0,"total_commits":3,"commits":[{"sha":"a"}],"files":[{"filename":"src/a.rs","status":"modified","additions":2,"deletions":1,"patch":"@@ -1 +1,2 @@\n-a\n+b\n+c"},{"filename":"src/b.rs","status":"renamed","additions":0,"deletions":0,"previous_filename":"src/old.rs"}]}"#;
        let s = since_of(ahead).unwrap();
        assert!(s.follows && !s.more_files);
        assert_eq!(s.commits, 3);
        assert_eq!(s.files.iter().map(|f| (f.path.as_str(), f.status.as_str(), f.additions, f.patch.is_some(), f.previous.as_deref())).collect::<Vec<_>>(), [("src/a.rs", "modified", 2, true, None), ("src/b.rs", "renamed", 0, false, Some("src/old.rs"))]);
        let same = since_of(r#"{"status":"identical","ahead_by":0,"total_commits":0,"files":[]}"#).unwrap();
        assert!(same.follows && same.commits == 0 && same.files.is_empty());
        for status in ["diverged", "behind"] {
            let s = since_of(&format!(r#"{{"status":"{status}","ahead_by":4,"behind_by":9,"total_commits":4,"files":[{{"filename":"x"}}]}}"#)).unwrap();
            assert!(!s.follows && s.files.is_empty() && s.commits == 0, "{status}");
        }
        assert!(since_of("not json").is_err());
    }

    #[test]
    fn reads_your_last_review_and_the_commit_it_was_of() {
        let pr = |latest: &str| -> Value { serde_json::from_str(&format!(r#"{{"number":7,"viewerLatestReview":{latest}}}"#)).unwrap() };
        let approved = pr(r#"{"state":"APPROVED","submittedAt":"2026-10-12T09:30:00Z","commit":{"oid":"abc1234"}}"#);
        assert_eq!(last_review_of(&approved), Some(LastReview { state: LastReviewState::Approved, commit: Some("abc1234".into()), at: parse_rfc3339_ms("2026-10-12T09:30:00Z"), words: false }));
        // Whether it says anything of your own, which an agent's review sent as yours doesn't.
        let words = |body: &str| last_review_of(&pr(&serde_json::json!({ "state": "APPROVED", "submittedAt": "2026-10-12T09:30:00Z", "body": body }).to_string())).unwrap().words;
        let agents = format!("Fine.\n{REVIEW_MARK}northwind/shop#7 abc1234 -->");
        assert_eq!((words("Three retries, please."), words(" \n"), words(&agents)), (true, false, false));
        assert!(words(&reviews::submit_body("Three retries, please.", &agents).unwrap()), "yours, submitted with an agent's draft");
        let dismissed = pr(r#"{"state":"DISMISSED","submittedAt":"2026-10-11T08:00:00Z","commit":null}"#);
        assert_eq!(last_review_of(&dismissed).map(|r| (r.state, r.commit)), Some((LastReviewState::Dismissed, None)));
        // None before any review of yours, and a draft isn't one.
        assert_eq!(last_review_of(&pr("null")), None);
        assert_eq!(last_review_of(&pr(r#"{"state":"PENDING","submittedAt":null,"commit":{"oid":"abc1234"}}"#)), None);
        assert!(PR_FIELDS.contains("viewerLatestReview { state submittedAt body commit { oid } }"), "{PR_FIELDS}");
    }

    #[test]
    fn an_approval_of_an_earlier_commit_is_stale_until_one_approves_the_head() {
        let review = |state: &str, who: &str, at: &str, oid: &str| format!(r#"{{"state":"{state}","submittedAt":"{at}","author":{{"login":"{who}"}},"commit":{oid}}}"#);
        let page = |reviews: &[String], more: bool| -> Value { serde_json::from_str(&format!(r#"{{"headRefOid":"c0ffee1","latestOpinionatedReviews":{{"pageInfo":{{"hasNextPage":{more}}},"nodes":[{}]}}}}"#, reviews.join(","))).unwrap() };
        let pr = |reviews: &[String]| page(reviews, false);
        let ana = review("APPROVED", "ana", "2026-10-19T23:38:11Z", r#"{"oid":"a11ce55"}"#);
        let ken = review("APPROVED", "ken", "2026-10-18T10:00:00Z", r#"{"oid":"0be11ed"}"#);
        // Both approved before the PR's latest commit: named, with the latest one's commit.
        assert_eq!(stale_approval_of(&pr(&[ken.clone(), ana.clone()])), Some(StaleApproval { by: vec!["ken".into(), "ana".into()], commit: "a11ce55".into() }));
        // One that approves the commit it's at is enough, and one whose commit GitHub doesn't say
        // can't be told stale.
        assert_eq!(stale_approval_of(&pr(&[ana.clone(), review("APPROVED", "ken", "2026-10-20T08:00:00Z", r#"{"oid":"c0ffee1"}"#)])), None);
        assert_eq!(stale_approval_of(&pr(&[ana.clone(), review("APPROVED", "ken", "2026-10-20T08:00:00Z", "null")])), None);
        // A request for changes approves nothing, and a PR without its reviews read says nothing.
        assert_eq!(stale_approval_of(&pr(&[review("CHANGES_REQUESTED", "ken", "2026-10-20T08:00:00Z", r#"{"oid":"c0ffee1"}"#), ana.clone()])).map(|s| s.by), Some(vec!["ana".to_string()]));
        assert_eq!(stale_approval_of(&pr(&[review("CHANGES_REQUESTED", "ken", "2026-10-20T08:00:00Z", r#"{"oid":"0be11ed"}"#)])), None);
        assert_eq!(stale_approval_of(&serde_json::json!({ "headRefOid": "c0ffee1" })), None);
        // Nor does a page with more after it, whose reviewers may approve the commit it's at.
        assert_eq!(stale_approval_of(&page(&[ana.clone()], true)), None);
        // Only an approved PR's are: one whose review GitHub says still waits has none that count.
        let node = |decision: &str| -> Value {
            serde_json::from_str(&format!(r#"{{"number":7,"title":"t","url":"u","state":"OPEN","isDraft":false,"reviewDecision":"{decision}","headRefName":"b","headRefOid":"c0ffee1","latestOpinionatedReviews":{{"pageInfo":{{"hasNextPage":false}},"nodes":[{ana}]}}}}"#)).unwrap()
        };
        assert_eq!(parse_pr(&node("APPROVED")).and_then(|p| p.stale_approval).map(|s| s.commit), Some("a11ce55".into()));
        assert_eq!(parse_pr(&node("REVIEW_REQUIRED")).and_then(|p| p.stale_approval), None);
        assert!(ASKED_FIELDS.contains("latestOpinionatedReviews(first: 100, writersOnly: true) { pageInfo { hasNextPage } nodes { state submittedAt author { __typename login } commit { oid } } }"), "{ASKED_FIELDS}");
    }

    #[test]
    fn reads_who_said_what_when_on_an_open_pr() {
        // As GitHub answered for a PR whose reviewer asked for changes, was asked again after the
        // fixes and found them fixed (2026-10-22), with a bot's comment and a review
        // by someone GitHub no longer knows.
        let node = r#"{"number":7,"title":"t","url":"u","state":"OPEN","isDraft":false,"reviewDecision":"CHANGES_REQUESTED","headRefName":"b","headRefOid":"b4908ef","author":{"login":"wren"},
            "commits":{"nodes":[{"commit":{"message":"m","committedDate":"2026-10-22T07:04:12Z"}}]},
            "timelineItems":{"nodes":[{"__typename":"ReviewRequestedEvent","createdAt":"2026-10-22T07:07:43Z","actor":{"login":"wren"},"requestedReviewer":{"__typename":"User","login":"otto"}}]},
            "said":{"pageInfo":{"hasPreviousPage":false},"nodes":[
                {"__typename":"IssueComment","createdAt":"2026-10-22T06:59:13Z","author":{"__typename":"User","login":"otto"}},
                {"__typename":"PullRequestReview","submittedAt":"2026-10-22T06:59:15Z","author":{"__typename":"User","login":"otto"}},
                {"__typename":"IssueComment","createdAt":"2026-10-22T07:05:00Z","author":{"__typename":"Bot","login":"vercel"}},
                {"__typename":"PullRequestReview","submittedAt":"2026-10-22T07:06:00Z","author":null},
                {"__typename":"IssueComment","createdAt":"2026-10-22T07:11:37Z","author":{"__typename":"User","login":"otto"}}]},
            "latestOpinionatedReviews":{"pageInfo":{"hasNextPage":false},"nodes":[{"state":"CHANGES_REQUESTED","submittedAt":"2026-10-22T06:59:15Z","author":{"__typename":"User","login":"otto"},"commit":{"oid":"c2a5d6b"}},{"state":"APPROVED","submittedAt":"2026-10-22T05:00:00Z","author":{"__typename":"User","login":"ana"},"commit":{"oid":"9edc816"}},{"state":"CHANGES_REQUESTED","submittedAt":"2026-10-22T05:01:00Z","author":{"__typename":"Bot","login":"ci-app"},"commit":{"oid":"9edc816"}}]}}"#;
        let answer = format!(r#"{{"data":{{"viewer":{{"login":"wren"}},"repository":{{"open":{{"nodes":[{node}]}},"done":{{"nodes":[]}}}},"requested":{{"nodes":[]}}}}}}"#);
        let pr = parse(&answer).unwrap().prs.remove(0);
        let at = |s: &str| parse_rfc3339_ms(s).unwrap();
        assert_eq!(pr.head_at, Some(at("2026-10-22T07:04:12Z")));
        let said: Vec<(&str, i64, Option<&str>)> = pr.said.iter().map(|s| (s.who.as_str(), s.at, s.asked.as_deref())).collect();
        assert_eq!(
            said,
            vec![
                ("otto", at("2026-10-22T06:59:13Z"), None),
                ("otto", at("2026-10-22T06:59:15Z"), None),
                ("wren", at("2026-10-22T07:07:43Z"), Some("otto")),
                ("otto", at("2026-10-22T07:11:37Z"), None),
            ]
        );
        // A bot's request for changes is no one to ask again.
        assert_eq!(pr.changes_asked, vec![ChangesAsked { who: "otto".into(), at: at("2026-10-22T06:59:15Z"), commit: Some("c2a5d6b".into()) }]);
        // GitHub gave all of it; with more before, it's known from the earliest it gave, a bot's too.
        assert_eq!(pr.said_from, None);
        let more = parse(&answer.replace(r#""hasPreviousPage":false"#, r#""hasPreviousPage":true"#)).unwrap().prs.remove(0);
        assert_eq!(more.said_from, Some(at("2026-10-22T06:59:13Z")));
        // Only an open PR's: one that ended says nothing of it.
        let closed = parse(&answer.replace(r#""state":"OPEN""#, r#""state":"CLOSED""#)).unwrap().prs.remove(0);
        assert!(closed.said.is_empty() && closed.changes_asked.is_empty());
        assert!(ASKED_FIELDS.contains("said: timelineItems(itemTypes: [ISSUE_COMMENT, PULL_REQUEST_REVIEW], last: 20)"), "{ASKED_FIELDS}");
        assert!(ASKED_FIELDS.contains("... on IssueComment { createdAt url author"), "{ASKED_FIELDS}");
    }

    #[test]
    fn finds_your_draft_review_among_a_prs_pending_ones() {
        let out = r#"{"data":{"repository":{"pullRequest":{"id":"PR_1","reviews":{"nodes":[{"id":"R_other","body":"x","viewerDidAuthor":false,"commit":{"oid":"aaa"}},{"id":"R_mine","body":"Started","viewerDidAuthor":true,"commit":{"oid":"bbb"}}]}}}}}"#;
        assert_eq!(pending_of(out).unwrap(), ("PR_1".into(), Some(PendingReview { id: "R_mine".into(), body: "Started".into(), commit: Some("bbb".into()) })));
        let none = r#"{"data":{"repository":{"pullRequest":{"id":"PR_1","reviews":{"nodes":[]}}}}}"#;
        assert_eq!(pending_of(none).unwrap(), ("PR_1".into(), None));
    }

    /// Whether `gh` was asked for your review of a PR (`your_review`).
    fn asks_for_draft(args: &[&str]) -> bool {
        args.iter().any(|a| a.strip_prefix("query=") == Some(DRAFT_QUERY))
    }

    /// GitHub's answer to `DRAFT_QUERY` for a PR with a draft of yours (as it answered for a real
    /// one, 2026-10-10, cut down), or none, and the review you last submitted.
    fn draft_answer(draft: bool, latest: &str) -> String {
        let draft = if draft {
            r#"{"id":"PRR_1","body":"Hold it.\n\n<sub>An agent's review (Claude Code) of 322941c, drafted by Codealong.</sub>\n<!-- codealong-review o/r#7 322941c630688648510901d3a5b2e77bfc2c7ae8 -->","viewerDidAuthor":true,"url":"https://github.com/o/r/pull/7#pullrequestreview-5","commit":{"oid":"322941c630688648510901d3a5b2e77bfc2c7ae8"},"comments":{"totalCount":3,"nodes":[{"id":"PRRC_1","path":"src/a.ts","line":218,"outdated":false,"body":"`canUpdate` too."},{"id":"PRRC_2","path":"src/b.ts","line":null,"outdated":true,"body":"Moved."}]}}"#
        } else {
            ""
        };
        format!(r#"{{"data":{{"repository":{{"pullRequest":{{"viewerLatestReview":{latest},"reviews":{{"nodes":[{draft}]}}}}}}}}}}"#)
    }

    #[test]
    fn your_draft_review_is_read_with_its_comments_and_without_codealongs_marks() {
        let y = your_review_of(&draft_answer(true, "null")).unwrap();
        let d = y.draft.unwrap();
        assert_eq!((d.id.as_str(), d.commit.as_deref(), d.count, d.comments.len()), ("PRR_1", Some("322941c630688648510901d3a5b2e77bfc2c7ae8"), 3, 2));
        assert_eq!(d.body, "Hold it.\n\n<sub>An agent's review (Claude Code) of 322941c, drafted by Codealong.</sub>");
        assert!(d.whole.ends_with("322941c630688648510901d3a5b2e77bfc2c7ae8 -->"));
        assert_eq!(d.comments[0], DraftComment { id: "PRRC_1".into(), path: "src/a.ts".into(), line: Some(218), outdated: false, body: "`canUpdate` too.".into() });
        assert_eq!((d.comments[1].line, d.comments[1].outdated), (None, true));
        // What the window gets has no hidden marks to show.
        assert!(!serde_json::to_string(&d).unwrap().contains("codealong-review"));
        assert_eq!(y.submitted, None);

        // Submitted, it's the review you last gave, when that held an agent's.
        let theirs = r#"{"state":"APPROVED","body":"LGTM\n\n---\n\nHold it.\n<!-- codealong-review o/r#7 abc -->","submittedAt":"2026-10-10T18:00:00Z","url":"https://github.com/o/r/pull/7#pullrequestreview-6"}"#;
        let y = your_review_of(&draft_answer(false, theirs)).unwrap();
        assert_eq!(y.draft, None);
        assert_eq!(y.submitted, Some(Submitted { state: "APPROVED".into(), at: parse_rfc3339_ms("2026-10-10T18:00:00Z"), url: Some("https://github.com/o/r/pull/7#pullrequestreview-6".into()) }));
        let mine = r#"{"state":"APPROVED","body":"LGTM","submittedAt":"2026-10-10T18:00:00Z","url":null}"#;
        assert_eq!(your_review_of(&draft_answer(false, mine)).unwrap().submitted, None);
        assert!(your_review_of(r#"{"data":{"repository":{"pullRequest":null}}}"#).is_err());
    }

    #[test]
    fn a_drafts_stamp_changes_with_any_edit_even_one_that_keeps_its_count() {
        let d = your_review_of(&draft_answer(true, "null")).unwrap().draft.unwrap();
        let stamp = d.stamp();
        assert_eq!(stamp.len(), 24);
        assert_eq!(d.for_devices().stamp, stamp);
        assert_eq!(your_review_of(&draft_answer(true, "null")).unwrap().draft.unwrap().stamp(), stamp, "the same draft read again");
        let edited = |f: &dyn Fn(&mut Draft)| {
            let mut e = d.clone();
            f(&mut e);
            e.stamp()
        };
        assert_ne!(edited(&|e| e.whole.push_str(" More.")), stamp, "its text");
        assert_ne!(edited(&|e| e.comments[0].body.push('!')), stamp, "a comment's text, as many comments as before");
        assert_ne!(edited(&|e| e.comments[1].line = Some(3)), stamp, "a comment's line");
        assert_ne!(edited(&|e| e.id = "PRR_2".into()), stamp, "another draft");
        assert_ne!(edited(&|e| e.count = 4), stamp, "a comment past the ones read");
    }

    #[test]
    fn what_you_write_goes_before_your_drafts_text_and_nothing_keeps_it() {
        assert_eq!(submit_body("  ", "Hold it."), Some("Hold it.".into()));
        assert_eq!(submit_body(" LGTM ", "Hold it.\n<!-- m -->"), Some("LGTM\n\n---\n\nHold it.\n<!-- m -->".into()));
        assert_eq!(submit_body("LGTM", " "), Some("LGTM".into()));
        assert_eq!(submit_body(" ", ""), None);
        assert_eq!(unmarked("A\n<!-- codealong-review o/r#7 abc -->\n"), ("A".into(), vec!["<!-- codealong-review o/r#7 abc -->".to_string()]));
        assert_eq!(unmarked("A <!-- codealong-review o/r#7 abc --> B"), ("A <!-- codealong-review o/r#7 abc --> B".into(), vec![]));
    }

    #[test]
    fn a_review_submits_your_draft_when_you_have_one() {
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(Vec<String>, Value)>::new()));
        let with = |draft: bool| {
            let sent = sent.clone();
            procs::stand_in::set(Some(Box::new(move |_, args, input, _| {
                let input: Value = input.map(|i| serde_json::from_str(i).unwrap()).unwrap_or(Value::Null);
                let asked = asks_for_draft(args);
                sent.lock().unwrap().push((args.iter().map(|a| a.to_string()).collect(), input));
                Ok(if asked { draft_answer(draft, "null") } else { "{}".into() })
            })));
        };
        with(true);
        let done = review("o/r", 7, Verdict::Approve, "LGTM");
        procs::stand_in::set(None);
        assert_eq!(done.unwrap(), Reviewed { draft: Some(3), commit: Some("322941c630688648510901d3a5b2e77bfc2c7ae8".into()) });
        let calls = std::mem::take(&mut *sent.lock().unwrap());
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[1].1["query"], SUBMIT_REVIEW);
        assert_eq!(calls[1].1["variables"]["review"], "PRR_1");
        assert_eq!(calls[1].1["variables"]["event"], "APPROVE");
        let body = calls[1].1["variables"]["body"].as_str().unwrap();
        assert!(body.starts_with("LGTM\n\n---\n\nHold it.") && body.ends_with("322941c630688648510901d3a5b2e77bfc2c7ae8 -->"), "{body}");

        // Nothing written sends the draft's own text, marks and all; a comment needs nothing
        // written, since the draft has some.
        with(true);
        let done = review("o/r", 7, Verdict::Comment, "");
        procs::stand_in::set(None);
        done.unwrap();
        let calls = std::mem::take(&mut *sent.lock().unwrap());
        assert_eq!(calls[1].1["variables"]["event"], "COMMENT");
        let body = calls[1].1["variables"]["body"].as_str().unwrap();
        assert!(body.starts_with("Hold it.") && body.ends_with("322941c630688648510901d3a5b2e77bfc2c7ae8 -->"), "{body}");

        // Without a draft it's `gh pr review`.
        with(false);
        let done = review("o/r", 7, Verdict::Comment, "A thought");
        procs::stand_in::set(None);
        assert_eq!(done.unwrap(), Reviewed { draft: None, commit: None });
        let calls = std::mem::take(&mut *sent.lock().unwrap());
        assert_eq!(calls[1].0.join(" "), "pr review 7 --comment -R o/r --body A thought");

        // A draft already looked for (another device's review, checked against the one it
        // showed) is the one submitted: GitHub isn't asked again, where another could turn up.
        let draft = your_review_of(&draft_answer(true, "null")).unwrap().draft.unwrap();
        with(false);
        let done = review_with("o/r", 7, Verdict::Approve, "", Some(&draft));
        procs::stand_in::set(None);
        assert_eq!(done.unwrap(), Reviewed { draft: Some(3), commit: Some("322941c630688648510901d3a5b2e77bfc2c7ae8".into()) });
        let calls = std::mem::take(&mut *sent.lock().unwrap());
        assert_eq!(calls.len(), 1);
        assert_eq!((calls[0].1["query"].as_str(), calls[0].1["variables"]["review"].as_str()), (Some(SUBMIT_REVIEW), Some("PRR_1")));
    }

    #[test]
    fn editing_your_drafts_text_keeps_codealongs_marks() {
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let kept = sent.clone();
        procs::stand_in::set(Some(Box::new(move |_, args, input, _| {
            kept.lock().unwrap().push(input.map(|i| serde_json::from_str(i).unwrap()).unwrap_or(Value::Null));
            Ok(if asks_for_draft(args) { draft_answer(true, "null") } else { "{}".into() })
        })));
        let done = edit_draft("o/r", 7, " Shorter. ");
        procs::stand_in::set(None);
        done.unwrap();
        let calls = sent.lock().unwrap();
        assert_eq!(calls[1]["query"], EDIT_REVIEW);
        assert_eq!(calls[1]["variables"]["body"], "Shorter.\n\n<!-- codealong-review o/r#7 322941c630688648510901d3a5b2e77bfc2c7ae8 -->");
        assert!(edit_draft_comment("PRRC_1", "  ").is_err());
    }

    #[test]
    fn a_draft_review_goes_in_one_request_with_its_comments_on_their_lines() {
        let vars = draft_vars("PR_1", "abc", "Two problems.", &[LineComment { path: "src/a.rs".into(), line: 42, body: "This panics.".into() }]);
        assert_eq!(vars, serde_json::json!({ "pr": "PR_1", "commit": "abc", "body": "Two problems.", "threads": [{ "path": "src/a.rs", "line": 42, "side": "RIGHT", "body": "This panics." }] }));
        // No event: GitHub leaves it pending.
        assert!(!ADD_REVIEW.contains("event"));
        procs::stand_in::set(Some(Box::new(|program, args, input, _| {
            assert_eq!((program, args), ("gh", &["api", "graphql", "--input", "-"][..]));
            let sent: Value = serde_json::from_str(input.unwrap()).unwrap();
            assert_eq!(sent["query"], ADD_REVIEW);
            Ok("{}".into())
        })));
        let done = draft_review("PR_1", "abc", "Two problems.", &[]);
        procs::stand_in::set(None);
        done.unwrap();
    }

    #[test]
    fn a_comment_goes_to_the_prs_conversation_with_its_text_on_stdin() {
        procs::stand_in::set(Some(Box::new(|program, args, input, _| {
            assert_eq!((program, args), ("gh", &["api", "--method", "POST", "repos/o/r/issues/7/comments", "--input", "-", "--jq", ".html_url"][..]));
            assert_eq!(input, Some(r#"{"body":"Two \"problems\".\n<!-- m -->"}"#));
            Ok("https://github.com/o/r/pull/7#issuecomment-9\n".into())
        })));
        let link = comment("o/r", 7, "Two \"problems\".\n<!-- m -->");
        procs::stand_in::set(None);
        assert_eq!(link.unwrap(), "https://github.com/o/r/pull/7#issuecomment-9");
    }

    #[test]
    fn reads_a_repos_name_now() {
        assert_eq!(slug_of("sprucehq/spark\n").as_deref(), Some("sprucehq/spark"));
        assert_eq!(slug_of("Spur-HQ/spur.web").as_deref(), Some("Spur-HQ/spur.web"));
        for bad in ["", "null", "sprucehq", "a/b/c", "gh: Not Found (HTTP 404)"] {
            assert_eq!(slug_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_repo_github_refuses_you_for_good_goes_by_its_own_name_and_one_it_didnt_answer_for_by_none() {
        // As `gh api` fails each way, through procs.rs, which names the program before its words.
        let named = |failure: &'static str| {
            procs::stand_in::set(Some(Box::new(move |_, _, _, _| Err(anyhow::anyhow!("gh {failure}")))));
            let name = current_slug("acme/gone");
            procs::stand_in::set(None);
            name
        };
        assert_eq!(named("gh: Not Found (HTTP 404)").as_deref(), Some("acme/gone"));
        assert_eq!(named("gh: Repository access blocked (HTTP 451)").as_deref(), Some("acme/gone"));
        let saml = "gh: Resource protected by organization SAML enforcement. You must grant your OAuth token access to this organization. (HTTP 403)";
        assert_eq!(named(saml).as_deref(), Some("acme/gone"), "an organization's sign-in, which only you can give");
        assert_eq!(named("timed out after 10s"), None);
        assert_eq!(named("gh: API rate limit exceeded for user ID 1. (HTTP 403)"), None);
        assert_eq!(named("gh: You have exceeded a secondary rate limit. (HTTP 403)"), None);
        assert_eq!(named("gh: Server Error (HTTP 502)"), None);
    }

    /// A repo's PRs as GitHub answers: an open one whose checks are running, and a merged one.
    const PRS: &str = r#"{"data":{"viewer":{"login":"gwen"},"requested":{"nodes":[{"number":1037}]},"repository":{
          "open":{"nodes":[{"number":1037,"title":"Let the agent add and caption project photos","url":"https://github.com/sprucehq/spark/pull/1037","state":"OPEN","isDraft":false,"reviewDecision":"APPROVED","mergeStateStatus":"UNSTABLE","updatedAt":"2026-09-23T20:00:00Z","mergedAt":null,"closedAt":null,"headRefName":"portal","headRefOid":"0ef4ed2","headRepositoryOwner":{"login":"gwen"},"baseRepository":{"viewerPermission":"WRITE"},"isInMergeQueue":false,"autoMergeRequest":{"enabledAt":"2026-09-23T19:00:00Z"},
             "labels":{"nodes":[{"name":"needs-copy","color":"fbca0g","description":""},{"name":"photos","color":"0E8A16","description":"Project photos"},{"name":" ","color":"ffffff","description":null}]},
             "commits":{"nodes":[{"commit":{"statusCheckRollup":{"contexts":{"nodes":[
               {"__typename":"CheckRun","name":"server:test","status":"COMPLETED","conclusion":"SUCCESS"},
               {"__typename":"CheckRun","name":"docker-smoke","status":"COMPLETED","conclusion":"FAILURE"},
               {"__typename":"CheckRun","name":"lint","status":"IN_PROGRESS","conclusion":null},
               {"__typename":"CheckRun","name":"deploy","status":"COMPLETED","conclusion":"SKIPPED"},
               {"__typename":"StatusContext","context":"vercel","state":"SUCCESS"}]}}}}]}}]},
          "done":{"nodes":[{"number":1016,"title":"Prevent page shifts","url":"u","state":"MERGED","isDraft":false,"reviewDecision":"APPROVED","updatedAt":"2026-09-23T18:00:00Z","mergedAt":"2026-09-23T18:00:00Z","closedAt":"2026-09-23T18:00:00Z","headRefName":"app6","headRepositoryOwner":{"login":"gwen"},"commits":{"nodes":[]}}]}}}}"#;

    const GLANCE: &str = r#"{"data":{"viewer":{"login":"gwen"},
      "r0":{"open":{"nodes":[{"number":1037,"updatedAt":"2026-09-23T20:00:00Z","headRefOid":"0ef4ed2","isDraft":false,"reviewDecision":"APPROVED","mergeStateStatus":"CLEAN","statusCheckRollup":{"state":"SUCCESS"}}]},"done":{"nodes":[{"number":1016,"updatedAt":"2026-09-23T18:00:00Z"}]}},
      "r1":{"open":{"nodes":[]},"done":{"nodes":[]}},
      "r2":null,
      "search":{"nodes":[{"number":7,"updatedAt":"2026-09-23T19:00:00Z","repository":{"nameWithOwner":"Spurhq/Spur"}}]}},
      "errors":[{"type":"NOT_FOUND","path":["r2"],"message":"Could not resolve to a Repository with the name 'gone/gone'."}]}"#;

    fn slugs() -> Vec<String> {
        vec!["sprucehq/spark".into(), "spurhq/spur".into(), "gone/gone".into()]
    }

    #[test]
    fn a_glance_marks_each_repo_and_changes_with_its_prs() {
        let seen = parse_glance(GLANCE, &slugs()).unwrap();
        assert_eq!(seen.login.as_deref(), Some("gwen"));
        assert_eq!(seen.repos["gone/gone"], None, "a repo GitHub doesn't show you");
        let mark = |g: &Glance, slug: &str| g.repos[slug].clone().unwrap();
        assert_eq!(parse_glance(GLANCE, &slugs()).unwrap(), seen, "the same answer, the same marks");

        // A PR's checks finish: only its repo's mark moves.
        let checked = parse_glance(&GLANCE.replace(r#"{"state":"SUCCESS"}"#, r#"{"state":"FAILURE"}"#), &slugs()).unwrap();
        assert_ne!(mark(&checked, "sprucehq/spark"), mark(&seen, "sprucehq/spark"));
        assert_eq!(mark(&checked, "spurhq/spur"), mark(&seen, "spurhq/spur"));
        assert_eq!(checked.requested, seen.requested);

        // A closed PR changes: it's the latest updated one.
        let closed = parse_glance(&GLANCE.replace("2026-09-23T18:00:00Z", "2026-09-23T18:30:00Z"), &slugs()).unwrap();
        assert_ne!(mark(&closed, "sprucehq/spark"), mark(&seen, "sprucehq/spark"));

        // The search lists another PR of a repo, as it does when a team you're on is asked:
        // the search's mark moves, and that repo's, whatever case its name is in.
        let asked = parse_glance(&GLANCE.replace(r#""number":7,"#, r#""number":8,"#), &slugs()).unwrap();
        assert_ne!(asked.requested, seen.requested);
        assert_ne!(mark(&asked, "spurhq/spur"), mark(&seen, "spurhq/spur"));
        assert_eq!(mark(&asked, "sprucehq/spark"), mark(&seen, "sprucehq/spark"));

        // You're assigned to another PR: the searches' mark moves, and no repo's, whose own
        // glance sees the assignment move its PR.
        let assigned = parse_glance(&GLANCE.replace(r#""search":{"#, r#""assigned":{"nodes":[{"number":9,"updatedAt":"2026-09-23T19:30:00Z"}]},"search":{"#), &slugs()).unwrap();
        assert_ne!(assigned.requested, seen.requested);
        assert_eq!((mark(&assigned, "spurhq/spur"), mark(&assigned, "sprucehq/spark")), (mark(&seen, "spurhq/spur"), mark(&seen, "sprucehq/spark")));

        // Another sign-in sees other requests.
        let other = parse_glance(&GLANCE.replace("gwen", "someone"), &slugs()).unwrap();
        assert_ne!(mark(&other, "spurhq/spur"), mark(&seen, "spurhq/spur"));
    }

    #[test]
    fn a_glance_needs_github_to_have_answered() {
        // Out of points: errors and no data.
        assert!(parse_glance(r#"{"errors":[{"type":"RATE_LIMITED","message":"API rate limit exceeded for user ID 1."}]}"#, &slugs()).is_err());
        assert!(parse_glance("", &slugs()).is_err());
        let said = failed(&anyhow!("gh gh: API rate limit exceeded for user ID 1."), "PRs");
        assert!(said.rate_limited(), "{said}");
        assert!(failed(&anyhow!("gh gh: You have exceeded a secondary rate limit."), "PRs").rate_limited());
        assert!(!failed(&anyhow!("gh timed out after 30s"), "PRs").rate_limited());
        assert_eq!(said.title(), "GitHub rate limit reached");
        assert_eq!(failed(&anyhow!("couldn't start gh: No such file"), "PRs").title(), "GitHub CLI isn't installed");
        assert_eq!(failed(&anyhow!("gh HTTP 401: Bad credentials"), "PRs").title(), "Signed out of GitHub");
        assert_eq!(failed(&anyhow!("gh timed out after 30s"), "PRs").title(), "GitHub didn't answer");
    }

    /// The board says each failure in the words it always has: a window knows a notice it has
    /// dismissed by them.
    #[test]
    fn a_failure_is_said_in_the_same_words() {
        let said = |message: &str| failed(&anyhow!("{message}"), "PRs for a/b");
        assert_eq!(said("couldn't start gh: No such file"), Failure::NotInstalled);
        assert_eq!(said("couldn't start gh: No such file").to_string(), "GitHub: install the gh CLI and sign in with `gh auth login` to see PRs");
        assert_eq!(said("gh To get started with GitHub CLI, please run:  gh auth login"), Failure::SignedOut);
        assert_eq!(said("gh HTTP 401: Bad credentials").to_string(), "GitHub: sign in again with `gh auth login` to see PRs");
        let refusal = "gh gh: API rate limit exceeded for user ID 1.";
        assert_eq!(said(refusal), Failure::RateLimited { resets: None, said: refusal.into() });
        assert_eq!(
            said(refusal).to_string(),
            "GitHub: your account's rate limit is used up, so PRs wait until it resets. `gh` and your agents draw on the same limit."
        );
        assert_eq!(said("gh timed out after 30s"), Failure::Other("GitHub: couldn't load PRs for a/b".into()));
        assert_eq!(said("gh timed out after 30s").to_string(), "GitHub: couldn't load PRs for a/b");
        // Sign-in is looked at before the rate limit, as it was.
        assert_eq!(said("gh HTTP 401: rate limit"), Failure::SignedOut);
        // By its status, not by three digits of an id a refusal names.
        assert!(said("gh gh: API rate limit exceeded for user ID 14012.").rate_limited());
    }

    /// What `gh api -i` printed for a query GitHub turned down with these headers and words.
    fn turned_down(status: &str, headers: &str, words: &str) -> procs::Output {
        let body = serde_json::json!({ "message": words }).to_string();
        procs::Output { ok: false, out: format!("HTTP/2.0 {status}\n{headers}\r\n{body}"), err: format!("gh: {words}\n") }
    }

    /// GitHub's words for its two limits. A secondary one was said to be the hour's points, all
    /// used up, with thousands left, and GitHub was left alone for ten minutes, or until the hour
    /// ended (2026-12-29).
    #[test]
    fn a_limit_on_a_burst_is_told_from_the_hours_points() {
        const HOUR: &str = "API rate limit exceeded for user ID 1.";
        const BURST: &str = "You have exceeded a secondary rate limit. Please wait a few minutes before you try again. (HTTP 403)";
        let why = |status: &str, headers: &str, words: &str| match failed(&unanswered(&turned_down(status, headers, words)), "PRs") {
            Failure::RateLimited { resets, .. } => ("hour", resets),
            Failure::SecondaryLimit { wait, .. } => ("burst", wait),
            other => panic!("{other:?}"),
        };
        let plenty = "X-Ratelimit-Remaining: 4321\r\nX-Ratelimit-Reset: 1790898270\r\n";
        let none = "X-Ratelimit-Remaining: 0\r\nX-Ratelimit-Reset: 1790898270\r\n";
        let ends = Some(1_790_898_270_000);

        // As long as it says; without a word of that, how long isn't known, and the hour's end,
        // which the same headers tell of, has nothing to do with it.
        assert_eq!(why("403 Forbidden", &format!("Retry-After: 90\r\n{plenty}"), BURST), ("burst", Some(90_000)));
        assert_eq!(why("403 Forbidden", plenty, BURST), ("burst", None));
        assert_eq!(why("200 OK", "", BURST), ("burst", None), "GraphQL can answer 200");
        assert_eq!(why("429 Too Many Requests", &format!("Retry-After: 5\r\n{none}"), BURST), ("burst", Some(5_000)));
        assert_eq!(why("403 Forbidden", none, BURST), ("hour", ends), "no points left either: GitHub has that waited out");
        // Its status alone, as a page of HTML in front of the API would answer.
        assert_eq!(why("429 Too Many Requests", plenty, "HTTP 429"), ("burst", None));
        assert_eq!(why("429 Too Many Requests", none, "HTTP 429"), ("hour", ends));

        // The hour's points, as before.
        assert_eq!(why("200 OK", none, HOUR), ("hour", ends));
        assert_eq!(why("429 Too Many Requests", none, &format!("{HOUR} (HTTP 429)")), ("hour", ends));
        assert_eq!(why("200 OK", "", HOUR), ("hour", None));
        assert_eq!(why("200 OK", plenty, HOUR), ("hour", None), "a counter with plenty left isn't the one that's spent");

        let burst = failed(&unanswered(&turned_down("403 Forbidden", &format!("Retry-After: 90\r\n{plenty}"), BURST)), "PRs");
        assert!(burst.rate_limited(), "nothing else is asked of GitHub meanwhile");
        assert_eq!(burst.title(), "GitHub asked for a pause");
        assert_eq!(
            burst.to_string(),
            "GitHub: your account asked for too much in a short time, so PRs wait a while before Codealong asks again. `gh` and your agents draw on the same limit."
        );
        // For server.log: GitHub's words on one line, and what its headers said.
        let Failure::SecondaryLimit { said, .. } = burst else { unreachable!() };
        assert!(said.starts_with("gh gh: You have exceeded a secondary rate limit.") && said.ends_with("(retry after 90 s) (4321 points left this hour)") && !said.contains('\n'), "{said}");
    }

    /// The reads after a glance are what the four refusals of 2026-12-29 were of. They were asked
    /// without their answers' headers, so how long GitHub said to wait was never seen.
    #[test]
    fn a_page_github_turned_down_says_how_long_to_wait() {
        let page = answer_of(turned_down("403 Forbidden", "Retry-After: 60\r\n", "You have exceeded a secondary rate limit. (HTTP 403)")).unwrap_err();
        assert!(matches!(failed(&page, "PRs"), Failure::SecondaryLimit { wait: Some(60_000), .. }), "{page}");
        // One that failed in part has PRs in it, whose words aren't GitHub's.
        let part = r#"{"data":{"repository":{"open":{"nodes":[{"title":"Raise the rate limit"}]}}}}"#;
        let page = answer_of(procs::Output { ok: false, out: part.into(), err: "gh: Something went wrong while executing your query.".into() }).unwrap_err();
        assert_eq!(failed(&page, "PRs"), Failure::Other("GitHub: couldn't load PRs".into()));

        // Each page is asked for with its headers, and read without them.
        procs::stand_in::set(Some(Box::new(|_, args, _, _| {
            assert!(args.contains(&"-i"), "{args:?}");
            Ok("HTTP/2.0 200 OK\nX-Ratelimit-Remaining: 4321\r\n\r\n{\"data\":{\"repository\":{\"open\":{\"pageInfo\":{\"hasNextPage\":false},\"nodes\":[{\"number\":7}]}}}}".into())
        })));
        let read = gh_paged("q", &[], "/data/repository/open", 10);
        procs::stand_in::set(None);
        assert_eq!(read.unwrap().pointer("/data/repository/open/nodes/0/number"), Some(&serde_json::json!(7)));
    }

    #[test]
    fn a_glance_github_wants_a_pause_after_is_none_however_much_was_answered() {
        let asked = |wait: Option<i64>| Failure::SecondaryLimit { wait, said: "gh".into() };
        let burst = || asked(Some(60_000));
        let seen = || Glance { login: Some("gwen".into()), ..Glance::default() };
        let other = || Failure::Other("GitHub: couldn't load PRs".into());
        // The reads would go right after it.
        assert_eq!(whole(vec![Ok(seen()), Err(other()), Err(burst())]), Some(Err(burst())));
        // The longest of them is the one that holds, whichever comes first; one that doesn't say
        // is for a minute.
        for (short, long) in [(None, Some(300_000)), (Some(5_000), None), (Some(90_000), Some(300_000))] {
            assert_eq!(whole(vec![Err(asked(short)), Err(asked(long))]), Some(Err(asked(long))));
            assert_eq!(whole(vec![Err(asked(long)), Err(asked(short))]), Some(Err(asked(long))));
        }
        // Any other failure leaves what was answered, and is why when nothing was.
        assert_eq!(whole(vec![Err(other()), Ok(seen())]), Some(Ok(seen())));
        assert_eq!(whole(vec![Err(other())]), Some(Err(other())));
        assert_eq!(whole(vec![]), None);
    }

    /// A call that didn't reach GitHub is told from one GitHub turned down: only the first is
    /// worth trying again in a few minutes.
    #[test]
    fn a_call_that_didnt_reach_github_is_told_from_one_it_refused() {
        assert!(unreachable("GitHub: gh error connecting to api.github.com\ncheck your internet connection or https://githubstatus.com"));
        assert!(unreachable("GitHub: gh timed out after 30s"));
        assert!(unreachable("GitHub: gh Post \"https://api.github.com/graphql\": read tcp 10.0.0.2:50000->140.82.112.6:443: read: connection reset by peer"));
        assert!(unreachable("GitHub: gh Post \"https://api.github.com/graphql\": EOF\n"));
        assert!(unreachable("GitHub: gh HTTP 502: Bad Gateway (https://api.github.com/repos/o/r/pulls/7/files?per_page=100)"));
        assert!(!unreachable("GitHub: gh GraphQL: Could not resolve to a PullRequest with the number of 7. (repository.pullRequest)"));
        assert!(!unreachable("GitHub: gh HTTP 404: Not Found (https://api.github.com/repos/o/r/pulls/7/files?per_page=100)"));
        assert!(!unreachable("GitHub: gh HTTP 401: Bad credentials"));
        assert!(!unreachable("its diff couldn't be kept for it to read: No space left on device"));
        // Its own words for them, so a review that couldn't read the PR is still tried again.
        assert!(unreachable(DIDNT_ANSWER));
        assert!(!unreachable("GitHub didn't answer for o/r#7."));
    }

    /// A poll whose connection wasn't made said that GitHub didn't answer until the next one, a
    /// minute later, though asking again at once would have been answered (2026-12-26). `gh`'s
    /// words are its own for a handshake that never finished.
    #[test]
    fn a_read_whose_connection_was_lost_is_asked_once_more() {
        const HANDSHAKE: &str = "Post \"https://api.github.com/graphql\": net/http: TLS handshake timeout\n";
        // How often it's asked, and whether it's answered in the end, by what each try says.
        let asked = |tries: &[Result<procs::Output, &str>]| {
            let n = std::cell::Cell::new(0);
            let ask = || {
                n.set(n.get() + 1);
                match &tries[n.get() - 1] {
                    Ok(o) => Ok(procs::Output { ok: o.ok, out: o.out.clone(), err: o.err.clone() }),
                    Err(e) => Err(anyhow!("{e}")),
                }
            };
            let answered = read(ask, said_failing).is_ok_and(|o| o.ok);
            (n.get(), answered)
        };
        let printed = |ok: bool, err: &str| Ok(procs::Output { ok, out: String::new(), err: err.into() });
        assert_eq!(asked(&[printed(false, HANDSHAKE), printed(true, "")]), (2, true));
        assert_eq!(asked(&[Err("gh error connecting to api.github.com\ncheck your internet connection or https://githubstatus.com"), printed(true, "")]), (2, true));
        assert_eq!(asked(&[printed(false, HANDSHAKE), printed(false, HANDSHAKE)]), (2, false), "twice at most");
        assert_eq!(asked(&[printed(true, HANDSHAKE)]), (1, true), "one that was answered");
        for turned_down in ["gh: Could not resolve to a Repository with the name 'a/b'.", "gh: Bad credentials (HTTP 401)", "gh: API rate limit exceeded for user ID 1.", "gh: Bad Gateway (HTTP 502)"] {
            assert_eq!(asked(&[printed(false, turned_down)]), (1, false), "{turned_down}");
        }
        assert_eq!(asked(&[Err("gh timed out after 30s")]), (1, false), "it has waited long enough");
    }

    /// Twice in a day a poll's pull requests stayed as they were because GitHub's answer was empty
    /// or cut off, which is all that `gh` says of it (by 2027-01-01). As `gh` 2.91.0 printed each of
    /// these for a server made to answer so.
    #[test]
    fn a_read_whose_answer_was_cut_off_is_asked_once_more() {
        const WORDS: &str = "unexpected end of JSON input\n";
        // How often it's asked, when the first try fails having printed `out`.
        let asked = |out: &str| {
            let n = std::cell::Cell::new(0);
            let ask = || {
                n.set(n.get() + 1);
                let first = n.get() == 1;
                Ok(procs::Output { ok: !first, out: if first { out.into() } else { String::new() }, err: if first { WORDS.into() } else { String::new() } })
            };
            let answered = read(ask, said_failing).is_ok_and(|o| o.ok);
            (n.get(), answered)
        };
        let status = |status: &str| format!("HTTP/2.0 {status}\nContent-Type: application/json; charset=utf-8\r\n\r\n");
        assert_eq!(asked(&status("200 OK")), (2, true));
        // A refusal with nothing in it has the same words, and would be a refusal again.
        for turned_down in ["403 Forbidden", "429 Too Many Requests", "502 Bad Gateway"] {
            assert_eq!(asked(&status(turned_down)), (1, false), "{turned_down}");
        }
        // The deployments' read is asked without its headers, and `procs::run` has only the words.
        let n = std::cell::Cell::new(0);
        let cut = || {
            n.set(n.get() + 1);
            Err::<String, _>(anyhow!("gh {}", WORDS.trim()))
        };
        assert!(read(cut, |_| "").is_err());
        assert_eq!(n.get(), 2, "twice at most");
    }

    /// A change may have been made though its answer never came whole, so it's sent once.
    #[test]
    fn a_change_whose_answer_was_cut_off_isnt_sent_again() {
        let sent = |change: &dyn Fn() -> bool| {
            let n = std::rc::Rc::new(std::cell::Cell::new(0));
            let count = n.clone();
            procs::stand_in::set(Some(Box::new(move |_, _, _, _| {
                count.set(count.get() + 1);
                Err(anyhow!("gh unexpected end of JSON input"))
            })));
            let done = change();
            procs::stand_in::set(None);
            (n.get(), done)
        };
        let merge: prmerge::Op = serde_json::from_str(r#"{"op":"merge","method":"squash","head":"abc"}"#).unwrap();
        assert_eq!(sent(&|| prmerge::act(7, "PR_1", &merge).is_ok()), (1, false), "a merge");
        assert_eq!(sent(&|| comment("o/r", 7, "Looks good.").is_ok()), (1, false), "a comment");
        assert_eq!(sent(&|| review_with("o/r", 7, Verdict::Approve, "", None).is_ok()), (1, false), "a review");
        assert_eq!(sent(&|| draft_review("PR_1", "abc", "Two problems.", &[]).is_ok()), (1, false), "a draft review");
        assert_eq!(sent(&|| request_review("o/r", 7, "ana").is_ok()), (1, false), "a review asked for again");
        // One that reads your draft first: only the reading of it is asked for again.
        let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = asked.clone();
        procs::stand_in::set(Some(Box::new(move |_, args, _, _| {
            let reads = asks_for_draft(args);
            log.borrow_mut().push(if reads { "read" } else { "change" });
            if reads && log.borrow().len() > 1 { Ok(draft_answer(true, "null")) } else { Err(anyhow!("gh unexpected end of JSON input")) }
        })));
        let done = [edit_draft("o/r", 7, "Shorter."), review("o/r", 7, Verdict::Approve, "LGTM").map(|_| ())];
        procs::stand_in::set(None);
        assert!(done.iter().all(Result::is_err), "{done:?}");
        assert_eq!(*asked.borrow(), ["read", "read", "change", "read", "change"]);
    }

    /// What a PR's details and an automatic review read of it came back empty or cut off as `gh`'s
    /// raw words, or as a PR with no files and no comments: asked once more, and the second time
    /// it's that GitHub didn't answer (2027-01-01).
    #[test]
    fn a_prs_details_cut_off_are_asked_for_once_more_then_said_as_github_not_answering() {
        // How often GitHub is asked, its first answers `tries` and every one after them the last.
        let asked = |read: &dyn Fn() -> Result<()>, tries: &[std::result::Result<&str, &str>]| {
            let n = std::rc::Rc::new(std::cell::Cell::new(0));
            let (count, tries) = (n.clone(), tries.iter().map(|t| t.map(String::from).map_err(String::from)).collect::<Vec<_>>());
            procs::stand_in::set(Some(Box::new(move |_, _, _, _| {
                count.set(count.get() + 1);
                tries[(count.get() - 1).min(tries.len() - 1)].clone().map_err(|e| anyhow!("gh {e}"))
            })));
            let said = read().err().map(|e| e.to_string());
            procs::stand_in::set(None);
            (n.get(), said)
        };
        let second = Duration::from_secs(1);
        let graph = || query_pr(DETAIL_QUERY, "o/r", 7, second).map(|_| ());
        let yours = || your_review("o/r", 7).map(|_| ());
        let files = || rest(&["repos/o/r/pulls/7/files"], is_json, second).map_err(gh_failed).map(|_| ());
        let changed = || since("o/r", "abc", "def").map(|_| ());
        let between = || changes_since("o/r", "abc", "def").map(|_| ());
        let inline = || inline_discussion("o/r", 7).map(|_| ());
        let draft = draft_answer(true, "null");
        const CUT: std::result::Result<&str, &str> = Err("unexpected end of JSON input");
        type Case<'a> = (&'a str, &'a dyn Fn() -> Result<()>, &'a [std::result::Result<&'a str, &'a str>], &'a str, &'a str);
        let cases: [Case; 6] = [
            ("its details", &graph, &[CUT, Ok(""), Ok("{\"data\":{\"rep")], "{}", "GitHub: gh gh: Not Found (HTTP 404)"),
            ("your review", &yours, &[CUT, Ok("")], &draft, "GitHub: gh gh: Not Found (HTTP 404)"),
            ("its files", &files, &[Ok(""), Ok("[{\"filename\":\"a")], "[]", "GitHub: gh gh: Not Found (HTTP 404)"),
            ("what changed since your review", &changed, &[Ok(""), Ok("{\"status\":\"ah")], "{}", "GitHub: gh gh: Not Found (HTTP 404)"),
            ("what changed since the last round", &between, &[Ok(""), Ok("{\"status\":\"ah")], "{}", "GitHub: gh gh: Not Found (HTTP 404)"),
            // As `--slurp` prints no page, a second that came empty, and one that stopped partway.
            ("its inline discussion", &inline, &[Ok("[]"), Ok("[[{\"id\":1}],]"), Ok("[[{\"id\":1]")], "[[]]", "GitHub inline discussion: gh gh: Not Found (HTTP 404)"),
        ];
        for (what, read, cuts, whole, refused) in cases {
            for cut in cuts {
                assert_eq!(asked(read, &[*cut, Ok(whole)]), (2, None), "{what}: {cut:?}");
                assert_eq!(asked(read, &[*cut]), (2, Some(DIDNT_ANSWER.into())), "{what}: {cut:?}");
            }
            assert_eq!(asked(read, &[Ok(whole)]), (1, None), "{what}");
            assert_eq!(asked(read, &[Err("gh: Not Found (HTTP 404)")]), (1, Some(refused.into())), "{what}");
        }
        assert_eq!(asked(&|| prmerge::merge_box("o/r", 7).map(|_| ()), &[CUT]), (2, Some(DIDNT_ANSWER.into())), "its merge box");
        // Its diff isn't JSON: an empty one is all there is to tell, and a PR can change nothing.
        let diff = || pr_diff("o/r", 7).map(|_| ());
        assert_eq!(asked(&diff, &[Ok(""), Ok("diff --git a/a b/a\n")]), (2, None));
        assert_eq!(asked(&diff, &[Ok("")]), (2, None));
        assert_eq!(asked(&diff, &[Ok("diff --git a/a b/a\n")]), (1, None));
    }

    /// A refusal with nothing in it has the words of an answer cut off: it isn't asked again, and
    /// it's said as it was. As `gh` 2.91.0 printed each for a server made to answer so.
    #[test]
    fn a_refusal_with_nothing_in_it_is_no_answer_cut_off() {
        let asked = |out: &str, said: &dyn Fn(&procs::Output) -> bool| {
            let n = std::cell::Cell::new(0);
            let ask = || {
                n.set(n.get() + 1);
                Ok(procs::Output { ok: false, out: out.into(), err: "unexpected end of JSON input\n".into() })
            };
            let read = read_whole(ask, |o| if said(o) { CUT_OFF } else { "" });
            (n.get(), gh_failed(read.unwrap_err()).to_string())
        };
        let refused = (1, "GitHub: gh unexpected end of JSON input".to_string());
        let graph = |o: &procs::Output| cut_off(said_failing(o));
        assert_eq!(asked("HTTP/2.0 403 Forbidden\nRetry-After: 60\r\n\r\n", &graph), refused);
        assert_eq!(asked("HTTP/2.0 200 OK\nContent-Length: 0\r\n\r\n", &graph), (2, DIDNT_ANSWER.into()));
        assert_eq!(asked("", &|o| cut_off(said_of_rest(o, is_json))), refused, "REST, which `gh` reads only to say why it was refused");
    }

    /// An empty diff isn't handed to a reviewer as the whole of a PR that changes files.
    #[test]
    fn a_diff_that_never_came_is_made_of_the_files_own() {
        let file = file_of(&serde_json::json!({ "filename": "src/a.rs", "patch": "@@ -1 +1 @@\n-a\n+b" }));
        let its_own = ("diff --git a/src/a.rs b/src/a.rs\n@@ -1 +1 @@\n-a\n+b\n".to_string(), false);
        assert_eq!(diff_to_read(Some("diff --git a/x b/x\n".into()), std::slice::from_ref(&file)), ("diff --git a/x b/x\n".into(), true));
        assert_eq!(diff_to_read(Some("\n".into()), std::slice::from_ref(&file)), its_own);
        assert_eq!(diff_to_read(None, &[file]), its_own);
        assert_eq!(diff_to_read(Some(String::new()), &[]), (String::new(), true), "a PR that changes nothing");
    }

    /// GitHub gives up on a query after ten seconds with a web page for an answer, which went into
    /// `server.log` whole, seven lines each time. As `gh` 2.91.0 printed it for a query made too
    /// slow on purpose (2027-01-02). Asked again at once it would take as long, and cost more.
    #[test]
    fn a_query_github_gave_up_on_is_asked_once_and_logged_in_a_line() {
        let answered = |status: &str, title: &str| procs::Output {
            ok: false,
            out: format!("HTTP/2.0 {status}\nContent-Type: text/html\nServer: github.com\r\n\r\n<html>\r\n<head><title>{title}</title></head>\r\n<body>\r\n<center><h1>{title}</h1></center>\r\n<hr><center>nginx</center>\r\n</body>\r\n</html>\r\n"),
            err: format!("gh: HTTP {}\n", &status[..3]),
        };
        for status in ["502 Bad Gateway", "503 Service Unavailable", "504 Gateway Time-out"] {
            let n = std::cell::Cell::new(0);
            let read = read(
                || {
                    n.set(n.get() + 1);
                    Ok(answered(status, status))
                },
                said_failing,
            );
            assert_eq!(n.get(), 1, "{status}");
            let why = unanswered(&read.unwrap());
            assert_eq!(before_page(&why.to_string()), format!("gh gh: HTTP {}", &status[..3]));
            assert_eq!(failed(&why, "PRs"), Failure::Other("GitHub: couldn't load PRs".into()));
        }
        // What a page says still tells a limit, and words that came without one are kept whole.
        let limited = answered("403 Forbidden", "You have exceeded a secondary rate limit");
        assert!(matches!(failed(&unanswered(&limited), "PRs"), Failure::SecondaryLimit { .. }));
        assert_eq!(before_page("gh gh: Bad credentials (HTTP 401) {\"message\":\"a <b>\"}\n"), "gh gh: Bad credentials (HTTP 401) {\"message\":\"a <b>\"}");
        assert_eq!(before_page("gh gh: HTTP 502 <!DOCTYPE html>\n<html>"), "gh gh: HTTP 502");
    }

    /// The pages of a repo's PRs are read so.
    #[test]
    fn a_page_whose_connection_was_lost_is_asked_for_again() {
        let mut asked = 0;
        procs::stand_in::set(Some(Box::new(move |_, _, _, _| {
            asked += 1;
            if asked == 1 {
                return Err(anyhow!("gh Post \"https://api.github.com/graphql\": net/http: TLS handshake timeout"));
            }
            Ok(r#"{"data":{"repository":{"open":{"pageInfo":{"hasNextPage":false},"nodes":[{"number":7}]}}}}"#.into())
        })));
        let read = gh_paged("q", &[], "/data/repository/open", 10);
        procs::stand_in::set(None);
        assert_eq!(read.unwrap().pointer("/data/repository/open/nodes/0/number"), Some(&serde_json::json!(7)));
    }

    /// Every read that couldn't reach GitHub says so in the same words, whatever gh said, so a
    /// PR's details say it once; any other failure keeps gh's.
    #[test]
    fn a_read_that_didnt_reach_github_says_so_in_the_same_words() {
        let said = |gh: &str| gh_failed(anyhow!("{gh}")).to_string();
        assert_eq!(said("gh error connecting to api.github.com\ncheck your internet connection or https://githubstatus.com"), "GitHub didn't answer.");
        assert_eq!(said("error connecting to api.github.com"), "GitHub didn't answer.");
        assert_eq!(said("gh timed out after 30s"), "GitHub didn't answer.");
        assert_eq!(said("gh HTTP 502: Bad Gateway (https://api.github.com/graphql)"), "GitHub didn't answer.");
        assert_eq!(said("gh HTTP 404: Not Found (https://api.github.com/repos/o/r/pulls/7/files?per_page=100)"), "GitHub: gh HTTP 404: Not Found (https://api.github.com/repos/o/r/pulls/7/files?per_page=100)");
    }

    #[test]
    fn a_glance_says_what_it_saw_of_a_repo() {
        let seen = parse_glance(GLANCE, &slugs()).unwrap();
        assert!(matches!(seen.seen("sprucehq/spark"), Seen::Mark(mark) if Some(mark) == seen.repos["sprucehq/spark"].as_deref()));
        assert!(matches!(seen.seen("gone/gone"), Seen::Hidden));
        assert!(matches!(seen.seen("never/asked"), Seen::Unknown), "a repo whose query failed isn't listed");
    }

    #[test]
    fn an_answers_headers_say_what_points_are_left() {
        let out = "HTTP/2.0 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nX-Ratelimit-Remaining: 4944\r\nX-Ratelimit-Reset: 1790898270\r\nX-Ratelimit-Resource: graphql\r\n\r\n{\"data\":{}}";
        let (Limits { points, retry_after }, body) = answer_parts(out);
        assert_eq!(retry_after, None);
        assert_eq!(points, Some(Points { left: 4944, resets: 1_790_898_270_000 }));
        assert_eq!(body, "{\"data\":{}}");
        // A refusal has them too, and says when the hour ends.
        let (Limits { points, .. }, body) = answer_parts("HTTP/2.0 200 OK\nx-ratelimit-remaining: 0\nx-ratelimit-reset: 1790898270\n\n{\"errors\":[]}");
        assert_eq!((points.map(|p| p.left), body), (Some(0), "{\"errors\":[]}"));
        // Without headers (gh couldn't reach GitHub, or printed only an error), all of it is the body.
        assert_eq!(answer_parts("{\"data\":{}}"), (Limits::default(), "{\"data\":{}}"));
        assert_eq!(answer_parts(""), (Limits::default(), ""));
        assert_eq!(answer_parts("HTTP/2.0 502 Bad Gateway\r\n\r\n").0, Limits::default());
        // How long to wait, which a refusal for a burst has with or without the rest.
        let wait = |value: &str| answer_parts(&format!("HTTP/2.0 403 Forbidden\nRetry-After: {value}\r\n\r\n{{}}")).0.retry_after;
        assert_eq!((wait("60"), wait("0"), wait("soon"), wait("-5")), (Some(60_000), Some(0), None, None));
    }

    #[test]
    fn a_pr_is_asked_for_every_label_it_can_have() {
        // GitHub lets a PR have a hundred labels: a smaller page would leave the rest out.
        assert!(PR_FIELDS.contains("labels(first: 100,"), "{PR_FIELDS}");
    }

    #[test]
    fn a_glance_query_names_each_repo() {
        let none = glance_query(0);
        assert!(!none.contains("fragment") && none.contains("search(") && none.contains("query($requested: String!, $assigned: String!)"), "{none}");
        let two = glance_query(2);
        assert!(two.contains("$o1: String!, $n1: String!") && two.contains("r1: repository(owner: $o1, name: $n1) { ...glance }") && two.contains("fragment glance"), "{two}");
    }

    #[test]
    fn an_answer_stands_while_its_glance_does() {
        let now = 1_000_000_000;
        let stamp = Stamp { glance: "a".into(), at: now - 60_000 };
        assert!(stands(&stamp, "a", false, false, now));
        assert!(!stands(&stamp, "b", false, false, now), "the repo's PRs changed");
        assert!(!stands(&stamp, "a", true, false, now), "its checks are running");
        assert!(stands(&Stamp { at: now - 20_000, ..stamp.clone() }, "a", true, false, now), "but it was just read");
        let old = Stamp { glance: "a".into(), at: now - RESYNC_MS };
        assert!(!stands(&old, "a", false, false, now), "read again every so often");
        assert!(stands(&old, "a", true, true, now), "unless points are short");
        assert!(!stands(&old, "b", true, true, now));
        // Read when GitHub gave no glance.
        assert!(!stands(&Stamp { glance: String::new(), at: now }, "a", false, false, now));
    }

    #[test]
    fn checks_keep_a_repo_busy_for_a_while() {
        let now = 1_000_000_000_000;
        let prs = parse(PRS).unwrap().prs;
        let pending = |updated_at: i64, state: PrState| vec![PrRaw { checks: Checks { pending: 1, ..Checks::default() }, updated_at, state, ..prs[0].clone() }];
        assert!(busy(&pending(now - 60_000, PrState::Open), now));
        assert!(!busy(&pending(now - BUSY_FOR_MS, PrState::Open), now), "pending since long ago: stuck, or waiting on someone");
        assert!(!busy(&pending(now - 60_000, PrState::Merged), now));
        assert!(!busy(&[PrRaw { checks: Checks::default(), updated_at: now, ..prs[0].clone() }], now));
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codealong-github-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// `read` for a repo, with GitHub answering `PRS` and counting how often it's asked.
    fn read_repo(dir: &Path, ask: &Ask, mark: Option<&str>, now: i64, asked: &std::cell::Cell<u32>) -> Option<Brought<RepoPrs>> {
        let fetch = || -> std::result::Result<String, Failure> {
            asked.set(asked.get() + 1);
            Ok(PRS.to_string())
        };
        Reading { dir, ask, key: "sprucehq/spark", mark, now, fetch: &fetch, parse: &parse, busy: &|repo: &RepoPrs| busy(&repo.prs, now) }.read()
    }

    #[test]
    fn a_poll_reads_a_repo_only_when_its_glance_changed() {
        let dir = scratch("read");
        let asked = std::cell::Cell::new(0);
        // Long after the PR in `PRS` last changed: its pending check keeps nothing busy.
        let now = 1_795_000_000_000;
        let slug = "sprucehq/spark";
        let mut ask = Ask { slugs: vec![slug.into()], ..Ask::default() };

        // Nothing had, nothing kept: GitHub is asked, and the answer kept with its glance.
        let (result, stamp) = read_repo(&dir, &ask, Some("a"), now, &asked).unwrap();
        assert_eq!((result.unwrap().prs.len(), asked.get()), (2, 1));
        assert_eq!(stamp, Some(Stamp { glance: "a".into(), at: now }));
        ask.have.insert(slug.into(), stamp.unwrap());

        // The same glance a minute later: what's had stands.
        assert!(read_repo(&dir, &ask, Some("a"), now + 60_000, &asked).is_none());
        // Another engine starts with nothing: the kept answer is its answer.
        let fresh = Ask { slugs: vec![slug.into()], ..Ask::default() };
        let (result, stamp) = read_repo(&dir, &fresh, Some("a"), now + 60_000, &asked).unwrap();
        assert_eq!((result.unwrap().prs.len(), stamp.unwrap().at, asked.get()), (2, now, 1));

        // The kept answer has checks running as of `then`: kept a minute, it's read again.
        let then = parse(PRS).unwrap().prs[0].updated_at + 120_000;
        save(&dir, slug, &Stamp { glance: "a".into(), at: then }, PRS);
        assert!(read_repo(&dir, &fresh, Some("a"), then + 20_000, &asked).is_some());
        assert_eq!(asked.get(), 1);
        assert!(read_repo(&dir, &fresh, Some("a"), then + 60_000, &asked).is_some());
        assert_eq!(asked.get(), 2);

        // The glance changed: asked again.
        let (_, stamp) = read_repo(&dir, &ask, Some("b"), now + 120_000, &asked).unwrap();
        assert_eq!((stamp.clone().unwrap().glance.as_str(), asked.get()), ("b", 3));
        ask.have.insert(slug.into(), stamp.unwrap());
        // Its checks are running: asked at each poll.
        ask.busy.insert(slug.into());
        assert!(read_repo(&dir, &ask, Some("b"), now + 180_000, &asked).is_some());
        assert_eq!(asked.get(), 4);
        ask.busy.clear();
        // Read again once it's old, and at once after something you did there.
        assert!(read_repo(&dir, &ask, Some("b"), now + 180_000 + RESYNC_MS, &asked).is_some());
        ask.all = true;
        assert!(read_repo(&dir, &ask, Some("b"), now + 180_000, &asked).is_some());
        assert_eq!(asked.get(), 6);
        ask.all = false;

        // GitHub gave no glance: what's had stands for a while, and an answer read then isn't
        // kept, nor taken for one read at a glance.
        ask.have.insert(slug.into(), Stamp { glance: "b".into(), at: now });
        assert!(read_repo(&dir, &ask, None, now + 60_000, &asked).is_none());
        let (_, stamp) = read_repo(&dir, &ask, None, now + RESYNC_MS, &asked).unwrap();
        assert_eq!((stamp, asked.get()), (Some(Stamp { glance: String::new(), at: now + RESYNC_MS }), 7));
        assert_eq!(saved(&dir, slug).unwrap().stamp.glance, "b");

        // A failure has no stamp, so the next poll asks again.
        let refused = || -> std::result::Result<String, Failure> { Err(Failure::Other("GitHub: couldn't load PRs for a/b".into())) };
        let failing = Reading::<RepoPrs> { dir: &dir, ask: &fresh, key: "a/b", mark: Some("a"), now, fetch: &refused, parse: &parse, busy: &|_| false }.read().unwrap();
        assert_eq!((failing.0.unwrap_err().to_string().as_str(), failing.1), ("GitHub: couldn't load PRs for a/b", None));
        assert!(saved(&dir, "a/b").is_none());
        // An answer that doesn't read is a failure in the reader's words, and isn't kept.
        let garbled = Reading::<RepoPrs> { dir: &dir, ask: &fresh, key: "a/b", mark: Some("a"), now, fetch: &|| Ok("{}".into()), parse: &parse, busy: &|_| false }.read().unwrap();
        assert_eq!(garbled.0.unwrap_err(), Failure::Other("no repository in response".into()));
        assert!(saved(&dir, "a/b").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_snapshot_takes_answers_confirmed_lately() {
        let dir = scratch("fresh");
        let slugs = vec!["sprucehq/spark".to_string()];
        let stamp = Stamp { glance: "a".into(), at: 1 };
        let search = r#"{"data":{"viewer":{"login":"gwen"},"search":{"nodes":[]}}}"#;
        assert!(fresh(&dir, &slugs, &[], SystemTime::now()).is_none(), "nothing kept");
        save(&dir, REQUESTED, &stamp, search);
        assert!(fresh(&dir, &slugs, &[], SystemTime::now()).is_none(), "a repo's answer is missing");
        save(&dir, &slugs[0], &stamp, PRS);
        // Only POSIX has modes: on Windows a file in your profile is yours alone already.
        if cfg!(unix) {
            assert_eq!(codealong_sys::os::files::mode_of(&std::fs::metadata(saved_path(&dir, &slugs[0])).unwrap()) & 0o777, 0o600);
        }
        let answers = fresh(&dir, &slugs, &[], SystemTime::now()).unwrap();
        assert!(matches!(&answers[0], Answer::Requested(Ok(found), _) if found.prs.is_empty()));
        assert!(matches!(&answers[1], Answer::Repo(slug, Ok(repo), Some(at)) if slug == &slugs[0] && repo.prs.len() == 2 && at == &stamp));

        // Nobody has confirmed them for a while: GitHub is asked.
        let later = SystemTime::now() + FRESH;
        assert!(fresh(&dir, &slugs, &[], later).is_none());
        // An engine that polls says they still stand.
        let old = SystemTime::now() - Duration::from_secs(3600);
        for key in [REQUESTED, slugs[0].as_str()] {
            std::fs::File::options().write(true).open(saved_path(&dir, key)).unwrap().set_modified(old).unwrap();
        }
        assert!(fresh(&dir, &slugs, &[], SystemTime::now()).is_none());
        confirm(&dir, REQUESTED);
        confirm(&dir, &slugs[0]);
        assert!(fresh(&dir, &slugs, &[], SystemTime::now()).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn kept_answers_are_files_named_for_their_repos() {
        let dir = Path::new("/c");
        assert_eq!(saved_path(dir, "Sprucehq/spa.rk"), Path::new("/c/sprucehq~spa.rk.json"));
        assert_eq!(saved_path(dir, REQUESTED), Path::new("/c/requested.json"));
        assert_eq!(saved_path(dir, "../x"), Path::new("/c/..~x.json"));
    }

    #[test]
    fn reads_a_list_a_page_at_a_time() {
        // GitHub as it pages a list of five, by number, each page saying where the next starts.
        let asked = std::cell::RefCell::new(Vec::<Vec<String>>::new());
        let github = |args: &[&str]| -> Result<String> {
            asked.borrow_mut().push(args.iter().map(|a| a.to_string()).collect());
            let first: usize = args.iter().find_map(|a| a.strip_prefix("first=")).unwrap().parse().unwrap();
            let from: usize = args.iter().find_map(|a| a.strip_prefix("after=")).map_or(0, |c| c.parse().unwrap());
            let to = (from + first).min(5);
            let nodes: Vec<Value> = (from..to).map(|n| serde_json::json!({ "number": n })).collect();
            Ok(serde_json::json!({ "data": { "viewer": { "login": "gwen" }, "repository": { "open": { "pageInfo": { "hasNextPage": to < 5, "endCursor": to.to_string() }, "nodes": nodes } } } }).to_string())
        };
        let numbers = |answer: &Value| -> Vec<u64> { answer.pointer("/data/repository/open/nodes").unwrap().as_array().unwrap().iter().map(|n| n["number"].as_u64().unwrap()).collect() };
        let read = |most: u64| paged(&github, "q", &["owner=o".into()], "/data/repository/open", most, 2).unwrap();

        // Whole, two to a page, the rest of the answer from the first page and no page's cursor.
        let answer = read(10);
        assert_eq!(numbers(&answer), [0, 1, 2, 3, 4]);
        assert_eq!(answer.pointer("/data/viewer/login").and_then(Value::as_str), Some("gwen"));
        assert!(answer.pointer("/data/repository/open/pageInfo").is_none());
        let cursors: Vec<Option<String>> = asked.borrow().iter().map(|a| a.iter().find_map(|a| a.strip_prefix("after=").map(String::from))).collect();
        assert_eq!(cursors, [None, Some("2".into()), Some("4".into())]);
        assert!(asked.borrow().iter().all(|a| a.contains(&"owner=o".to_string()) && a.contains(&"query=q".to_string())));

        // No more than asked for, the last page asking only for what's left.
        asked.borrow_mut().clear();
        assert_eq!(numbers(&read(3)), [0, 1, 2]);
        assert_eq!(asked.borrow().iter().map(|a| a.iter().find(|a| a.starts_with("first=")).unwrap().clone()).collect::<Vec<_>>(), ["first=2", "first=1"]);

        // A page that fails fails the read: a list cut short would pass for the whole of it.
        let failing = |args: &[&str]| if args.iter().any(|a| a.starts_with("after=")) { Err(anyhow!("HTTP 504")) } else { github(args) };
        assert!(paged(&failing, "q", &[], "/data/repository/open", 10, 2).is_err());

        // A page that brings nothing ends it, though it says there's more.
        let pages = std::cell::Cell::new(0);
        let empty = |_: &[&str]| -> Result<String> {
            pages.set(pages.get() + 1);
            Ok(serde_json::json!({ "data": { "repository": { "open": { "pageInfo": { "hasNextPage": true, "endCursor": "0" }, "nodes": [] } } } }).to_string())
        };
        assert_eq!(numbers(&paged(&empty, "q", &[], "/data/repository/open", 10, 2).unwrap()), Vec::<u64>::new());
        assert_eq!(pages.get(), 1);
    }

    #[test]
    fn a_pr_read_twice_is_listed_once() {
        // Merged between the read of the open PRs and the done ones, it's as it was last updated;
        // and one listed by two pages of the open, once.
        let node = |state: &str, at: &str| format!(r#"{{"number":63,"title":"t","url":"u","state":"{state}","isDraft":false,"reviewDecision":null,"updatedAt":"{at}","headRefName":"b","commits":{{"nodes":[]}},"author":{{"login":"kestrel"}}}}"#);
        let (open, merged) = (node("OPEN", "2026-10-28T07:07:05Z"), node("MERGED", "2026-10-28T07:08:00Z"));
        let read = |open: &[&str], done: &[&str]| parse(&format!(r#"{{"data":{{"viewer":{{"login":"wren"}},"repository":{{"open":{{"nodes":[{}]}},"done":{{"nodes":[{}]}}}}}}}}"#, open.join(","), done.join(","))).unwrap().prs;
        let prs = read(&[&open], &[&merged]);
        assert_eq!(prs.len(), 1);
        assert_eq!(prs[0].state, PrState::Merged);
        assert_eq!(read(&[&merged], &[&open])[0].state, PrState::Merged);
        assert_eq!(read(&[&open, &open], &[]).len(), 1);
        // Updated and merged in the same second, it's merged, whichever came first.
        let merged_then = node("MERGED", "2026-10-28T07:07:05Z");
        assert_eq!(read(&[&open], &[&merged_then])[0].state, PrState::Merged);
        assert_eq!(read(&[&merged_then], &[&open])[0].state, PrState::Merged);
    }

    #[test]
    fn joins_two_reads_into_one_answer() {
        let done = || Ok(serde_json::json!({ "data": { "viewer": { "login": "gwen" }, "repository": { "done": { "nodes": [{ "number": 2 }] } }, "requested": { "nodes": [] } } }));
        let open = || Ok(serde_json::json!({ "data": { "repository": { "open": { "nodes": [{ "number": 1 }] } } } }));
        let text = joined(done, open, "/data/repository", "open").unwrap();
        let answer: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(answer.pointer("/data/repository/open/nodes/0/number"), Some(&serde_json::json!(1)));
        assert_eq!(answer.pointer("/data/repository/done/nodes/0/number"), Some(&serde_json::json!(2)));
        assert_eq!(answer.pointer("/data/viewer/login").and_then(Value::as_str), Some("gwen"));
        // Either failing fails both.
        assert!(joined(done, || Err(anyhow!("HTTP 504")), "/data/repository", "open").is_err());
        assert!(joined(|| Err(anyhow!("HTTP 504")), open, "/data/repository", "open").is_err());
    }

    #[test]
    fn parses_prs_and_checks() {
        let repo = parse(PRS).unwrap();
        let prs = repo.prs;
        assert_eq!(prs.len(), 2);
        assert_eq!(prs[0].state, PrState::Approved);
        assert_eq!(prs[0].head_owner.as_deref(), Some("gwen"));
        assert_eq!((prs[0].writes, prs[1].writes), (Some(true), None), "you may write to it, where GitHub says");
        assert_eq!((prs[0].merging, prs[1].merging), (true, false), "GitHub merges the first itself: auto-merge is on");
        assert_eq!(prs[0].head_oid.as_deref(), Some("0ef4ed2"));
        assert_eq!((prs[0].checks.passed, prs[0].checks.failed, prs[0].checks.pending, prs[0].checks.skipped), (2, 1, 1, 1));
        assert_eq!(prs[0].checks.failing, vec!["docker-smoke".to_string()]);
        assert_eq!(prs[0].merge, Merge::Unstable);
        assert_eq!(prs[1].state, PrState::Merged);
        assert_eq!(prs[1].merge, Merge::Unknown);
        assert!(prs[1].merged_at.is_some());
        assert_eq!(repo.login.as_deref(), Some("gwen"));
        assert!(prs[0].review_requested);
        assert!(!prs[1].review_requested);
        // A color that isn't six hex digits isn't kept, and a label without a name is left out.
        let label = |name: &str, color: &str, description: Option<&str>| PrLabel { name: name.into(), color: color.into(), description: description.map(String::from) };
        assert_eq!(prs[0].labels, vec![label("needs-copy", "", None), label("photos", "0e8a16", Some("Project photos"))]);
        assert!(prs[1].labels.is_empty());
    }

    #[test]
    fn reads_a_request_to_you_from_the_pr() {
        // #1 you've just approved (the search hasn't caught up), #2 was just asked of you (nor
        // has it), #3 waits on a team you're on, #4 on someone else.
        let open = [(1, r#"[{"requestedReviewer":{"__typename":"User","login":"sam-reviewer"}}]"#), (2, r#"[{"requestedReviewer":{"__typename":"User","login":"GWen"}}]"#), (3, r#"[{"requestedReviewer":{"__typename":"Team"}}]"#), (4, r#"[{"requestedReviewer":{"__typename":"User","login":"sam-reviewer"}}]"#)]
            .map(|(n, asked)| format!(r#"{{"number":{n},"title":"t","url":"u","state":"OPEN","isDraft":false,"reviewDecision":null,"updatedAt":"2026-09-30T20:00:00Z","headRefName":"b{n}","commits":{{"nodes":[]}},"reviewRequests":{{"nodes":{asked}}}}}"#))
            .join(",");
        let json = format!(r#"{{"data":{{"viewer":{{"login":"gwen"}},"requested":{{"nodes":[{{"number":1}},{{"number":3}}]}},"repository":{{"open":{{"nodes":[{open}]}},"done":{{"nodes":[]}}}}}}}}"#);
        let asked: Vec<_> = parse(&json).unwrap().prs.iter().map(|p| (p.number, p.review_requested)).collect();
        assert_eq!(asked, vec![(1, false), (2, true), (3, true), (4, false)]);
    }

    #[test]
    fn reads_whose_reviews_an_open_pr_waits_on() {
        // People by login, teams by name, as the requests list them; you're `review_requested`,
        // and one you can't see is left out.
        let asked = r#"[{"requestedReviewer":{"__typename":"User","login":"GWen"}},{"requestedReviewer":{"__typename":"Team","name":"platform"}},{"requestedReviewer":null},{"requestedReviewer":{"__typename":"User","login":"ana"}}]"#;
        let node = |n: u64, state: &str| format!(r#"{{"number":{n},"title":"t","url":"u","state":"{state}","isDraft":false,"reviewDecision":null,"updatedAt":"2026-09-30T20:00:00Z","headRefName":"b{n}","commits":{{"nodes":[]}},"reviewRequests":{{"nodes":{asked}}}}}"#);
        let json = format!(r#"{{"data":{{"viewer":{{"login":"gwen"}},"requested":{{"nodes":[]}},"repository":{{"open":{{"nodes":[{}]}},"done":{{"nodes":[{}]}}}}}}}}"#, node(1, "OPEN"), node(2, "MERGED"));
        let prs = parse(&json).unwrap().prs;
        assert!(prs[0].review_requested);
        assert_eq!(prs[0].reviewers_asked, ["platform", "ana"]);
        // A merged PR waits on nobody.
        assert!(prs[1].reviewers_asked.is_empty());
    }

    #[test]
    fn reads_who_asked_for_your_review() {
        let event = |actor: &str, reviewer: &str| format!(r#"{{"__typename":"ReviewRequestedEvent","actor":{{"login":"{actor}"}},"requestedReviewer":{reviewer}}}"#);
        let (me, other, team) = (r#"{"__typename":"User","login":"GWen"}"#, r#"{"__typename":"User","login":"ana"}"#, r#"{"__typename":"Team"}"#);
        let asker = |events: &[String]| {
            let n: Value = serde_json::from_str(&format!(r#"{{"timelineItems":{{"nodes":[{}]}}}}"#, events.join(","))).unwrap();
            asker_of(&n, Some("gwen"))
        };
        // The latest request to you, whoever else was asked since, and not the author's own.
        assert_eq!(asker(&[event("bot", me), event("ken", me), event("lee", other), event("lee", team)]).as_deref(), Some("ken"));
        // Through a team, or a reviewer you can't see, when none names you.
        assert_eq!(asker(&[event("ken", other), event("lee", team), event("ana", other)]).as_deref(), Some("lee"));
        assert_eq!(asker(&[event("ken", "null")]).as_deref(), Some("ken"));
        assert_eq!(asker(&[event("ken", other)]), None);
        assert_eq!(asker(&[]), None);
        assert_eq!(asker_of(&serde_json::json!({}), Some("gwen")), None);
    }

    #[test]
    fn reads_who_assigned_you() {
        let event = |kind: &str, at: &str, actor: &str, assignee: &str| format!(r#"{{"__typename":"{kind}","createdAt":"{at}","actor":{{"login":"{actor}"}},"assignee":{{"__typename":"User","login":"{assignee}"}}}}"#);
        let assigned = |at: &str, actor: &str, assignee: &str| event("AssignedEvent", at, actor, assignee);
        let unassigned = |at: &str, assignee: &str| event("UnassignedEvent", at, "ana", assignee);
        let asked = r#"{"__typename":"ReviewRequestedEvent","createdAt":"2026-10-21T02:05:24Z","actor":{"login":"ken"},"requestedReviewer":{"__typename":"User","login":"gwen"}}"#.to_string();
        let n = |events: &[String]| serde_json::from_str::<Value>(&format!(r#"{{"timelineItems":{{"nodes":[{}]}}}}"#, events.join(","))).unwrap();
        let of = |events: &[String]| assigned_of(&n(events), Some("gwen"));
        let at = |s: &str| parse_rfc3339_ms(s).unwrap();
        // The latest assignment of you, whoever else was assigned since (as GitHub answered on
        // 2026-10-28).
        let both = [asked.clone(), assigned("2026-10-28T07:07:04Z", "kestrel", "ana"), assigned("2026-10-28T07:07:05Z", "kestrel", "GWen")];
        assert_eq!(of(&both), Some(Assigned { by: "kestrel".into(), at: at("2026-10-28T07:07:05Z") }));
        // Not once you're unassigned, nor one you made yourself, nor someone else's.
        assert_eq!(of(&[assigned("2026-10-28T07:00:00Z", "ken", "gwen"), unassigned("2026-10-28T08:00:00Z", "gwen")]), None);
        assert_eq!(of(&[unassigned("2026-10-28T07:00:00Z", "gwen"), assigned("2026-10-28T08:00:00Z", "ken", "gwen")]).map(|a| a.at), Some(at("2026-10-28T08:00:00Z")));
        assert_eq!(of(&[assigned("2026-10-28T07:00:00Z", "gwen", "gwen")]), None);
        assert_eq!(of(&[assigned("2026-10-28T07:00:00Z", "ken", "ana"), asked.clone()]), None);
        assert_eq!(assigned_of(&n(&both), None), None);
        // The assignments beside them are no review request: the request to you is still the
        // latest, and they're no team's.
        assert_eq!((asker_of(&n(&both), Some("gwen")).as_deref(), asked_at(&n(&both), Some("gwen"))), (Some("ken"), Some(at("2026-10-21T02:05:24Z"))));
        assert_eq!(asker_of(&n(&both[1..]), Some("gwen")), None);
        assert!(ASKED_FIELDS.contains("timelineItems(itemTypes: [REVIEW_REQUESTED_EVENT, ASSIGNED_EVENT, UNASSIGNED_EVENT], last: 20) { nodes { __typename"), "{ASKED_FIELDS}");
    }

    #[test]
    fn an_assignment_asks_for_your_review_until_you_review_after_it() {
        let node = r#"{"number":63,"title":"t","url":"u","state":"OPEN","isDraft":false,"reviewDecision":null,"updatedAt":"2026-10-28T07:07:05Z","headRefName":"b","commits":{"nodes":[]},"author":{"login":"kestrel"},
            "viewerLatestReview":{"state":"COMMENTED","submittedAt":"2026-10-27T19:25:16Z","commit":{"oid":"1b39b00"}},
            "reviewRequests":{"nodes":[]},
            "timelineItems":{"nodes":[{"__typename":"AssignedEvent","createdAt":"2026-10-28T07:07:05Z","actor":{"login":"kestrel"},"assignee":{"__typename":"User","login":"wren"}}]},
            "repository":{"nameWithOwner":"northwind/web"}}"#;
        let answer = |asked: &[&str], assigned: &[&str]| parse_requested(&format!(r#"{{"data":{{"viewer":{{"login":"wren"}},"search":{{"nodes":[{}]}},"assigned":{{"nodes":[{}]}}}}}}"#, asked.join(","), assigned.join(","))).unwrap().prs;
        let found = |node: &str| answer(&[], &[node]);
        // Assigned after your last review: the assignments' search keeps it, though GitHub asks
        // nobody.
        let prs = found(node);
        assert_eq!(prs.len(), 1);
        let pr = &prs[0].1;
        assert!(!pr.review_requested);
        assert_eq!(pr.assigned_review(Some("wren")).map(|a| a.by.as_str()), Some("kestrel"));
        // A review of yours after it answers it; one before doesn't, nor did none.
        let reviewed = node.replace("2026-10-27T19:25:16Z", "2026-10-28T09:00:00Z");
        assert!(found(&reviewed).is_empty());
        assert!(found(&node.replace(r#""viewerLatestReview":{"state":"COMMENTED","submittedAt":"2026-10-27T19:25:16Z","commit":{"oid":"1b39b00"}},"#, "")).len() == 1);
        // Never a draft, a PR of yours, or one that's ended.
        assert!(found(&node.replace(r#""isDraft":false"#, r#""isDraft":true"#)).is_empty());
        assert!(found(&node.replace(r#""author":{"login":"kestrel"}"#, r#""author":{"login":"wren"}"#)).is_empty());
        let merged = PrRaw { state: PrState::Merged, ..pr.clone() };
        assert_eq!(merged.assigned_review(Some("wren")), None);
        // Found only by the assignments' search, a team's request isn't yours: reviewed since, it
        // waits on that team, not on you. The requests' search finding it says it's yours.
        let team = reviewed.replace(r#""reviewRequests":{"nodes":[]}"#, r#""reviewRequests":{"nodes":[{"requestedReviewer":{"__typename":"Team","name":"web"}}]}"#);
        assert!(found(&team).is_empty());
        assert!(answer(&[&team], &[]).iter().all(|(_, p)| p.review_requested));
        // One both list is read once, as the requests' search has it.
        let both = answer(&[&team], &[&team]);
        assert_eq!(both.len(), 1);
        assert!(both[0].1.review_requested);
        // So is one a search read a page at a time lists twice, moved up a page while it was read.
        assert_eq!(answer(&[&team, &team], &[]).len(), 1);
        // A kept answer from before the assignments were searched still reads.
        assert_eq!(parse_requested(r#"{"data":{"viewer":{"login":"wren"},"search":{"nodes":[]}}}"#).unwrap().prs.len(), 0);
        assert!(ASSIGNED_QUERY.contains("assigned: search(query: $assigned, type: ISSUE, first: $first, after: $after)") && ASSIGNED_SEARCH.contains("assignee:@me -author:@me"));
        assert!(glance_query(0).contains("assigned: search(query: $assigned, type: ISSUE, first: 50)"));
    }

    #[test]
    fn reads_when_your_review_was_asked_for() {
        let event = |at: &str, reviewer: &str| format!(r#"{{"__typename":"ReviewRequestedEvent","createdAt":"{at}","actor":{{"login":"ken"}},"requestedReviewer":{reviewer}}}"#);
        let (me, other) = (r#"{"__typename":"User","login":"gwen"}"#, r#"{"__typename":"User","login":"ana"}"#);
        let at = |events: &[String]| {
            let n: Value = serde_json::from_str(&format!(r#"{{"timelineItems":{{"nodes":[{}]}}}}"#, events.join(","))).unwrap();
            asked_at(&n, Some("gwen"))
        };
        // The latest request to you, not a later one to someone else.
        assert_eq!(at(&[event("2026-09-30T20:00:00Z", me), event("2026-10-01T08:00:00Z", me), event("2026-10-02T09:00:00Z", other)]), parse_rfc3339_ms("2026-10-01T08:00:00Z"));
        assert_eq!(at(&[event("2026-09-30T20:00:00Z", other)]), None);
        assert_eq!(at(&[]), None);
    }

    #[test]
    fn a_review_is_run_through_gh_with_its_text() {
        let args = |verdict: Verdict, body: &str| review_args(12, verdict, body, "acme/site").map(|a| a.join(" "));
        assert_eq!(args(Verdict::Approve, "").unwrap(), "pr review 12 --approve -R acme/site");
        assert_eq!(args(Verdict::Approve, " Nice. ").unwrap(), "pr review 12 --approve -R acme/site --body Nice.");
        assert_eq!(args(Verdict::Comment, "A thought").unwrap(), "pr review 12 --comment -R acme/site --body A thought");
        assert_eq!(args(Verdict::RequestChanges, "Fix it").unwrap(), "pr review 12 --request-changes -R acme/site --body Fix it");
        // A comment or a request for changes says something or isn't sent.
        assert!(args(Verdict::Comment, "  ").is_err());
        assert!(args(Verdict::RequestChanges, "").is_err());
        assert_eq!(serde_json::to_string(&Verdict::RequestChanges).unwrap(), "\"request-changes\"");
    }

    #[test]
    fn reads_the_prs_that_wait_on_your_review_anywhere() {
        // #1 in one repo and #7 in another wait on you, #2 you've reviewed (the search hasn't
        // caught up), #3 waits on a team you're on; the last node isn't a PR.
        let pr = |slug: &str, n: u64, asked: &str| {
            format!(r#"{{"number":{n},"title":"t","url":"u","state":"OPEN","isDraft":false,"reviewDecision":null,"updatedAt":"2026-09-30T20:00:00Z","headRefName":"b{n}","commits":{{"nodes":[]}},"reviewRequests":{{"nodes":{asked}}},"repository":{{"nameWithOwner":"{slug}"}}}}"#)
        };
        let me = r#"[{"requestedReviewer":{"__typename":"User","login":"gwen"}}]"#;
        let nodes = [pr("acme/site", 1, me), pr("acme/site", 2, "[]"), pr("acme/tool", 3, r#"[{"requestedReviewer":{"__typename":"Team"}}]"#), pr("acme/tool", 7, me), "{}".to_string()].join(",");
        let json = format!(r#"{{"data":{{"viewer":{{"login":"gwen"}},"search":{{"nodes":[{nodes}]}}}}}}"#);
        let found = parse_requested(&json).unwrap();
        let got: Vec<(&str, u64)> = found.prs.iter().map(|(slug, p)| (slug.as_str(), p.number)).collect();
        assert_eq!(got, vec![("acme/site", 1), ("acme/tool", 3), ("acme/tool", 7)]);
        assert!(found.prs.iter().all(|(_, p)| p.review_requested));
        assert_eq!(found.login.as_deref(), Some("gwen"));
    }

    #[test]
    fn reads_one_pr() {
        let json = r#"{"data":{"viewer":{"login":"me"},"repository":{"pullRequest":{"number":88,"title":"Old work","url":"https://github.com/acme/tool/pull/88","state":"MERGED","isDraft":false,"reviewDecision":null,"mergeStateStatus":"CLEAN","updatedAt":"2026-08-01T10:00:00Z","createdAt":"2026-07-30T10:00:00Z","mergedAt":"2026-08-01T10:00:00Z","closedAt":"2026-08-01T10:00:00Z","headRefName":"old-work","baseRefName":"main","additions":12,"deletions":3,"changedFiles":2,"author":{"login":"me"},"commits":{"nodes":[]}}}}}"#;
        let (pr, login) = parse_one(json).unwrap();
        assert_eq!((pr.number, pr.state, pr.merge), (88, PrState::Merged, Merge::Unknown));
        assert_eq!((pr.head_ref.as_str(), pr.base_ref.as_deref(), pr.changed_files), ("old-work", Some("main"), 2));
        assert_eq!(login.as_deref(), Some("me"));
        assert!(parse_one(r#"{"data":{"viewer":{"login":"me"},"repository":{"pullRequest":null}}}"#).is_err());
        // An open one says whose reviews it waits on, yours among them, as the board's PRs do.
        let open = r#"{"data":{"viewer":{"login":"me"},"repository":{"pullRequest":{"number":89,"title":"New work","url":"u","state":"OPEN","isDraft":false,"reviewDecision":null,"mergeStateStatus":"BLOCKED","updatedAt":"2026-08-01T10:00:00Z","headRefName":"new-work","commits":{"nodes":[]},
          "reviewRequests":{"nodes":[{"requestedReviewer":{"__typename":"User","login":"me"}},{"requestedReviewer":{"__typename":"User","login":"ana"}},{"requestedReviewer":{"__typename":"Team","name":"platform"}}]},
          "timelineItems":{"nodes":[{"__typename":"ReviewRequestedEvent","createdAt":"2026-08-01T09:00:00Z","actor":{"login":"ken"},"requestedReviewer":{"__typename":"User","login":"me"}}]}}}}}"#;
        let (pr, _) = parse_one(open).unwrap();
        assert_eq!((pr.review_requested, pr.requested_by.as_deref()), (true, Some("ken")));
        assert_eq!(pr.reviewers_asked, ["ana", "platform"]);
        let (pr, _) = parse_one(&open.replace(r#"{"requestedReviewer":{"__typename":"User","login":"me"}},"#, "")).unwrap();
        assert!(!pr.review_requested && pr.requested_by.is_none());
    }

    /// One merged upstream, one in a repo GitHub doesn't show, one gone from a repo it does, one
    /// open, and one in a repo renamed since, as `fetch_made_text` puts them together.
    const MADE_PRS: &str = r#"{"asked":["upstream/orm#8580","gone/repo#1","lists/awesome#3","lists/awesome#12","lists/old-name#7"],"data":{"viewer":{"login":"me"},
      "m4":{"pullRequest":{"number":7,"title":"List kestrel","url":"https://github.com/lists/new-name/pull/7","state":"CLOSED","isDraft":false,"reviewDecision":null,"updatedAt":"2026-10-01T10:00:00Z","headRefName":"add-kestrel","commits":{"nodes":[]}}},
      "m0":{"pullRequest":{"number":8580,"title":"Skip a quadratic scan","url":"https://github.com/Upstream/orm/pull/8580","state":"MERGED","isDraft":false,"reviewDecision":"APPROVED","mergeStateStatus":"CLEAN","updatedAt":"2026-11-03T10:00:00Z","createdAt":"2026-11-02T10:00:00Z","mergedAt":"2026-11-03T10:00:00Z","closedAt":"2026-11-03T10:00:00Z","headRefName":"skip-scan","baseRefName":"master","author":{"login":"me"},"headRepositoryOwner":{"login":"me"},"baseRepository":{"viewerPermission":"READ"},"commits":{"nodes":[]}}},
      "m1":null,
      "m2":{"pullRequest":null},
      "m3":{"pullRequest":{"number":12,"title":"List northwind","url":"https://github.com/lists/awesome/pull/12","state":"OPEN","isDraft":false,"reviewDecision":null,"mergeStateStatus":"BLOCKED","updatedAt":"2026-11-01T10:00:00Z","headRefName":"add-northwind","author":{"login":"me"},"commits":{"nodes":[]},
        "reviewRequests":{"nodes":[{"requestedReviewer":{"__typename":"User","login":"ana"}}]}}}}}"#;

    #[test]
    fn reads_the_prs_sessions_made_by_their_numbers() {
        let query = made_query(2);
        assert!(query.starts_with("query($o0: String!, $n0: String!, $k0: Int!, $o1: String!, $n1: String!, $k1: Int!) {\n  viewer { login }\n"), "{query}");
        assert!(query.contains("  m1: repository(owner: $o1, name: $n1) { pullRequest(number: $k1) { ...pr mergeStateStatus ...asked } }\n"));
        assert!(query.contains("fragment pr on PullRequest") && query.contains("fragment asked on PullRequest"));

        let made = parse_made(MADE_PRS).unwrap();
        let got: Vec<(&str, u64, PrState, Merge)> = made.prs.iter().map(|(slug, p)| (slug.as_str(), p.number, p.state, p.merge)).collect();
        // Each under its repo as it was asked for, as its link spells it where that's the same
        // name, and the renamed one by the name its session's records know; the two GitHub
        // doesn't show aren't there.
        assert_eq!(got, vec![("lists/awesome", 12, PrState::Open, Merge::Blocked), ("lists/old-name", 7, PrState::Closed, Merge::Unknown), ("Upstream/orm", 8580, PrState::Merged, Merge::Unknown)]);
        assert_eq!(made.prs[0].1.reviewers_asked, ["ana"], "an open one's reviews are read as a repo's are");
        assert_eq!(made.prs[2].1.writes, Some(false), "an upstream repo you may only read, which you can't merge into");
        assert_eq!(made.login.as_deref(), Some("me"));
        assert_eq!(made.asked.len(), 5, "what was asked for, which a snapshot takes it for");
        assert_ne!(made_mark(&made.asked, "me"), made_mark(&made.asked, "ana"), "another sign-in sees other requests");
        assert!(parse_made(r#"{"data":null}"#).is_err());
    }

    #[test]
    fn a_snapshot_takes_the_made_prs_kept_for_the_same_prs() {
        let dir = scratch("fresh-made");
        save(&dir, REQUESTED, &Stamp { glance: "a".into(), at: 1 }, r#"{"data":{"viewer":{"login":"me"},"search":{"nodes":[]}}}"#);
        let made: Vec<String> = ["upstream/orm#8580", "gone/repo#1", "lists/awesome#3", "lists/awesome#12", "lists/old-name#7"].map(String::from).to_vec();
        assert!(fresh(&dir, &[], &made, SystemTime::now()).is_none(), "nothing kept for them");
        save(&dir, MADE, &Stamp { glance: made_mark(&made, "me"), at: 1 }, MADE_PRS);
        let answers = fresh(&dir, &[], &made, SystemTime::now()).unwrap();
        assert!(matches!(&answers[1], Answer::Made(Ok(found), Some(_)) if found.prs.len() == 3));
        assert!(fresh(&dir, &[], &made[1..], SystemTime::now()).is_none(), "kept for other PRs than are asked for");
        assert_eq!(fresh(&dir, &[], &[], SystemTime::now()).map(|a| a.len()), Some(1), "none asked for");
        // The search was read as someone else since: theirs aren't taken with it.
        save(&dir, REQUESTED, &Stamp { glance: "b".into(), at: 2 }, r#"{"data":{"viewer":{"login":"gwen"},"search":{"nodes":[]}}}"#);
        assert!(fresh(&dir, &[], &made, SystemTime::now()).is_none(), "read as another sign-in");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keeps_each_reviewers_standing_review() {
        let graph = r#"{"data":{"repository":{"pullRequest":{"bodyHTML":"<p>Hi</p>","mergeable":"MERGEABLE","commits":{"totalCount":3},
          "reviews":{"nodes":[
            {"author":{"login":"ken"},"state":"APPROVED","submittedAt":"2026-09-23T10:00:00Z"},
            {"author":{"login":"ken"},"state":"COMMENTED","submittedAt":"2026-09-23T11:00:00Z"},
            {"author":{"login":"ana"},"state":"COMMENTED","submittedAt":"2026-09-23T12:00:00Z"},
            {"author":{"login":"ana"},"state":"CHANGES_REQUESTED","submittedAt":"2026-09-23T13:00:00Z"}]},
          "reviewRequests":{"nodes":[{"requestedReviewer":{"__typename":"User","login":"gwen"}},{"requestedReviewer":{"__typename":"Team","name":"platform"}}]}}}}}"#;
        let files = r#"[{"filename":"src/a.ts","status":"modified","additions":3,"deletions":1,"patch":"@@ -1 +1 @@"},{"filename":"big.lock","status":"modified","additions":900,"deletions":800},{"filename":"src/to.ts","previous_filename":"src/from.ts","status":"renamed","additions":0,"deletions":0}]"#;
        let d = parse_detail(graph, files).unwrap();
        let states: Vec<(&str, &str)> = d.reviews.iter().map(|r| (r.author.as_str(), r.state.as_str())).collect();
        assert_eq!(states, vec![("ken", "APPROVED"), ("ana", "CHANGES_REQUESTED")]);
        assert_eq!(d.requested, vec!["gwen".to_string(), "platform".to_string()]);
        assert_eq!(d.files.len(), 3);
        assert!(d.files[1].patch.is_none());
        assert_eq!(d.files[2].previous.as_deref(), Some("src/from.ts"));
        assert_eq!(d.files[0].previous, None);
        assert_eq!(d.commits, 3);
        assert!(!d.more_files);
        assert!(d.comments.is_empty());
    }

    #[test]
    fn reads_comments_reviews_and_threads_newest_first() {
        let graph = r#"{"data":{"viewer":{"login":"me"},"repository":{"pullRequest":{"bodyHTML":"","mergeable":null,"commits":{"totalCount":1},
          "reviews":{"nodes":[
            {"id":"R1","author":{"login":"ana"},"state":"CHANGES_REQUESTED","submittedAt":"2026-09-23T13:00:00Z","body":"Please add a test.","url":"u1"},
            {"id":"R2","author":{"login":"ken"},"state":"APPROVED","submittedAt":"2026-09-23T14:00:00Z","body":"","url":"u2"},
            {"id":"R3","author":{"login":"me"},"state":"COMMENTED","submittedAt":"2026-09-23T14:30:00Z","body":"","url":"u6"}]},
          "reviewRequests":{"nodes":[]},
          "comments":{"nodes":[{"id":"C1","author":{"login":"me"},"body":"Done, thanks","createdAt":"2026-09-23T15:00:00Z","url":"u3"}]},
          "reviewThreads":{"nodes":[
            {"isResolved":true,"isOutdated":false,"path":"src/a.ts","line":12,"diffSide":"LEFT","comments":{"totalCount":3,"nodes":[{"id":"T1","author":{"login":"ana"},"body":"Why this?","createdAt":"2026-09-23T12:00:00Z","url":"u4","pullRequestReview":{"id":"R1"}}]}},
            {"isResolved":false,"isOutdated":true,"path":"src/b.ts","line":null,"diffSide":"RIGHT","comments":{"totalCount":1,"nodes":[{"id":"T2","author":{"login":"ana"},"body":"Typo.","createdAt":"2026-09-23T11:00:00Z","url":"u5"}]}}]}}}}}"#;
        let d = parse_detail(graph, "[]").unwrap();
        let got: Vec<(&str, bool, bool, Option<&str>)> = d.comments.iter().map(|c| (c.id.as_str(), c.mine, c.resolved, c.path.as_deref())).collect();
        // The approval with nothing written is left out.
        assert_eq!(got, vec![("C1", true, false, None), ("R1", false, false, None), ("T1", false, true, Some("src/a.ts")), ("T2", false, false, Some("src/b.ts"))]);
        // A review's own text says which review it was.
        let reviews: Vec<Option<&str>> = d.comments.iter().map(|c| c.review.as_deref()).collect();
        assert_eq!(reviews, vec![None, Some("CHANGES_REQUESTED"), None, None]);
        // A thread's comment says the review it went in with, when GitHub says.
        let in_review: Vec<Option<&str>> = d.comments.iter().map(|c| c.in_review.as_deref()).collect();
        assert_eq!(in_review, vec![None, None, Some("R1"), None]);
        // A thread says its line, whether the PR moved it since, and how many replies follow.
        // The first is on a line the PR removes, numbered as the file was.
        let threads: Vec<(Option<u64>, bool, bool, u64)> = d.comments[2..].iter().map(|c| (c.line, c.before, c.outdated, c.replies)).collect();
        assert_eq!(threads, vec![(Some(12), true, false, 2), (None, false, true, 0)]);
        assert_eq!((d.comments[0].line, d.comments[0].replies), (None, 0));
        // Each standing review says whether it's yours, a review with nothing written too.
        let mine: Vec<(&str, bool)> = d.reviews.iter().map(|r| (r.author.as_str(), r.mine)).collect();
        assert_eq!(mine, vec![("ana", false), ("ken", false), ("me", true)]);
    }

    /// What a conversation about a PR reads of it: the description as written, where reviews
    /// stand, the comments with the files they're on, and the files.
    #[test]
    fn a_pr_is_written_out_for_a_conversation_to_read() {
        let graph = r#"{"data":{"viewer":{"login":"me"},"repository":{"pullRequest":{"body":"Adds **teams**.","bodyHTML":"<p>Adds <b>teams</b>.</p>","mergeable":null,"commits":{"totalCount":1},
          "reviews":{"nodes":[{"id":"R1","author":{"login":"ana"},"state":"CHANGES_REQUESTED","submittedAt":"2026-09-23T13:00:00Z","body":"Please add a test.","url":"u1"}]},
          "reviewRequests":{"nodes":[{"requestedReviewer":{"__typename":"User","login":"gwen"}}]},
          "comments":{"nodes":[]},
          "reviewThreads":{"nodes":[{"isResolved":true,"path":"src/a.ts","comments":{"nodes":[{"id":"T1","author":{"login":"ana"},"body":"Why this?","createdAt":"2026-09-23T12:00:00Z","url":"u4"}]}}]}}}}}"#;
        let files = r#"[{"filename":"src/a.ts","status":"modified","additions":3,"deletions":1,"patch":"@@ -1 +1 @@"}]"#;
        let d = parse_detail(graph, files).unwrap();
        assert_eq!(d.body, "Adds **teams**.");
        let pr: codealong_model::PrItem = serde_json::from_value(serde_json::json!({
            "key": "o/r#7", "repoSlug": "o/r", "repo": "r", "project": "P", "number": 7, "title": "Add teams", "url": "https://github.com/o/r/pull/7",
            "state": "open", "author": "ken", "mine": false, "reviewRequested": true, "head": "feat", "base": "main",
            "checks": {"passed": 0, "failed": 0, "pending": 0, "skipped": 0, "failing": []}, "merge": "unknown",
            "additions": 3, "deletions": 1, "changedFiles": 1, "createdAt": 0, "updatedAt": 0, "mergedAt": null, "closedAt": null, "lanes": [], "sessions": []
        }))
        .unwrap();
        let md = reading_md(&pr, &d, true, &[]);
        assert_eq!(
            md,
            "# #7 Add teams\n\no/r · by ken · feat into main · https://github.com/o/r/pull/7\n\n## Description\n\nAdds **teams**.\n\n## Reviews\n\n- ana: changes requested\n- gwen: review requested\n\n## Comments, newest first\n\n### ana\n\nPlease add a test.\n\n### ana on `src/a.ts` (resolved)\n\nWhy this?\n\n## Files changed (1)\n\n- modified `src/a.ts` +3 −1\n"
        );
        assert!(reading_md(&pr, &d, false, &[]).ends_with("pr.diff has only the files above that GitHub showed a diff for.\n"));

        // An author can answer only inline, with an empty review summary. The answer on a
        // later REST page reaches the reviewer even though the panel keeps only the root.
        let graph = graph.replace("\"reviews\":{\"nodes\":[", "\"reviews\":{\"nodes\":[{\"id\":\"R2\",\"author\":{\"login\":\"ken\"},\"state\":\"COMMENTED\",\"body\":\"\"},");
        let d = parse_detail(&graph, files).unwrap();
        let inline = serde_json::from_value::<Vec<Vec<Value>>>(serde_json::json!([
            [{"id":1, "node_id":"T1", "body":"Why this?", "user":{"login":"ana"}, "path":"src/a.ts", "created_at":"2026-09-23T12:00:00Z"},
             {"id":2, "node_id":"T2", "body":"This file also needs a test.", "user":{"login":"gwen"}, "path":"src/a.ts", "created_at":"2026-09-23T13:30:00Z"}],
            [{"id":3, "node_id":"T3", "in_reply_to_id":1, "body":"The companion change already fixes this.", "user":{"login":"ken"}, "path":"src/a.ts", "created_at":"2026-09-23T14:00:00Z"},
             {"node_id":"T4", "body":"An older thread outside the panel's page.", "user":{"login":"ana"}, "path":"src/b.ts", "created_at":"2026-09-23T11:00:00Z"}]
        ])).unwrap();
        let md = reading_md(&pr, &d, true, &inline);
        assert!(md.contains("#### ken replied\n\nThe companion change already fixes this."), "{md}");
        let parent = md.find("Why this?").unwrap();
        let reply = md.find("The companion change").unwrap();
        let other = md.find("This file also needs a test.").unwrap();
        assert!(parent < reply && reply < other, "the answer stays with its parent, not the other thread in the same file: {md}");
        assert_eq!(md.matches("Why this?").count(), 1, "the panel's root is not repeated");
        assert!(md.contains("An older thread outside the panel's page."));
        assert_eq!(d.comments.len(), 2, "the panel still shows thread summaries");
    }

    #[test]
    fn authored_by_reads_trailers_and_generated_with_lines() {
        // Case-insensitive Co-Authored-By trailers forward `email_domains = true`.
        assert_eq!(authored_by("Fix bug\n\nCo-Authored-By: Alpha <noreply@example.com>"), Some(Harness::Claude));
        assert_eq!(authored_by("Fix bug\n\nCo-authored-by: Bot <bot@acme.test>"), Some(Harness::Claude));
        assert_eq!(authored_by("Fix bug\n\nCo-Authored-By: Beta <beta@example.com>"), Some(Harness::Codex));

        // `Generated with …` / `Generated by …` lines strip leading punctuation/emoji and forward `email_domains = false`.
        assert_eq!(authored_by("Summary\n\n🤖 Generated with [Alpha](https://acme.test)"), Some(Harness::Claude));
        assert_eq!(authored_by("Summary\n\nGenerated by Beta"), Some(Harness::Codex));
        assert_eq!(authored_by("Summary\n\nGenerated with bot <bot@acme.test>"), None);

        // Co-Authored-By trailers win over `Generated with` lines, and later trailers win over earlier ones.
        assert_eq!(authored_by("Co-Authored-By: Beta <b@example.com>\n\nGenerated with Alpha"), Some(Harness::Codex));
        assert_eq!(authored_by("Co-Authored-By: Alpha <a@example.com>\nCo-Authored-By: Beta <b@example.com>"), Some(Harness::Codex));

        // Plain body prose and unmatched trailers return None.
        assert_eq!(authored_by("Fix Alpha handling of Beta\n\nCo-Authored-By: Gwen <gwen@example.com>"), None);
    }

    #[test]
    fn reads_which_commits_are_a_merged_prs_last() {
        let (a, b, c, d) = ("a".repeat(40), "b".repeat(40), "c".repeat(40), "d".repeat(40));
        let json = format!(
            r#"{{"data":{{"repository":{{
              "c0":{{"associatedPullRequests":{{"nodes":[{{"number":41,"merged":false,"headRefOid":"{a}"}},{{"number":42,"merged":true,"headRefOid":"{a}"}}]}}}},
              "c1":{{"associatedPullRequests":{{"nodes":[{{"number":43,"merged":true,"headRefOid":"{d}"}}]}}}},
              "c2":{{"associatedPullRequests":{{"nodes":[]}}}},
              "c3":null,
              "c4":null}}}},"errors":[{{"path":["repository","c4","associatedPullRequests"]}},{{"path":["repository","c5"]}}]}}"#
        );
        // a ends merged PR #42; b is in a merged PR that went on past it; c is in none; GitHub
        // never had d; e's and f's aliases failed, which says nothing of them.
        let (e, f) = ("e".repeat(40), "f".repeat(40));
        let heads = [a.clone(), b.clone(), c.clone(), d.clone(), e, f];
        assert_eq!(parse_heads(&json, "northwind/app", &heads), Some(vec![(a.clone(), Some("northwind/app#42".into())), (b, None), (c, None), (d, None)]));
        // A repository GitHub didn't answer for says nothing of its commits.
        assert_eq!(parse_heads(r#"{"data":{"repository":null},"errors":[{"type":"NOT_FOUND"}]}"#, "northwind/app", &[a]), None);
        assert!(heads_query(2).contains("$c1: GitObjectID!") && heads_query(2).contains("c1: object(oid: $c1)"));
        let key = head_key("Northwind/App", &"a".repeat(40));
        assert_eq!((key.as_str(), head_of_key(&key)), (format!("northwind/app {}", "a".repeat(40)).as_str(), Some("a".repeat(40).as_str())));
    }

    #[test]
    fn parse_detail_marks_bot_reviews_and_comments() {
        let graph = r#"{"data":{"viewer":{"login":"me"},"repository":{"pullRequest":{"bodyHTML":"","mergeable":"MERGEABLE","commits":{"totalCount":1},
          "reviews":{"nodes":[
            {"id":"R1","author":{"__typename":"Bot","login":"coderabbitai"},"state":"COMMENTED","submittedAt":"2026-11-20T10:00:00Z","body":"Summary","url":"u1"},
            {"id":"R2","author":{"__typename":"User","login":"ana"},"state":"CHANGES_REQUESTED","submittedAt":"2026-11-20T10:05:00Z","body":"Fix this","url":"u2"}]},
          "reviewRequests":{"nodes":[]},
          "comments":{"nodes":[
            {"id":"C1","author":{"__typename":"Bot","login":"vercel"},"body":"Preview ready","createdAt":"2026-11-20T10:01:00Z","url":"u3"},
            {"id":"C2","author":{"login":"dependabot[bot]"},"body":"Rebased","createdAt":"2026-11-20T10:02:00Z","url":"u4"},
            {"id":"C3","author":{"__typename":"User","login":"bo"},"body":"Looks good","createdAt":"2026-11-20T10:03:00Z","url":"u5"}]},
          "reviewThreads":{"nodes":[]}}}}}"#;
        let d = parse_detail(graph, "[]").unwrap();
        assert_eq!(d.reviews.iter().find(|r| r.author == "coderabbitai").unwrap().bot, true);
        assert_eq!(d.reviews.iter().find(|r| r.author == "ana").unwrap().bot, false);
        assert_eq!(d.comments.iter().find(|c| c.id == "C1").unwrap().bot, true);
        assert_eq!(d.comments.iter().find(|c| c.id == "C2").unwrap().bot, true);
        assert_eq!(d.comments.iter().find(|c| c.id == "C3").unwrap().bot, false);
    }

    #[test]
    fn mark_is_deterministic_and_separates_part_boundaries() {
        let a = mark(&["a", "bc"]);
        let b = mark(&["ab", "c"]);
        assert_eq!(a.len(), 16);
        assert_ne!(a, b);
        assert_eq!(a, mark(&["a", "bc"]));
    }
}
