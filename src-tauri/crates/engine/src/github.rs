//! Pull requests and checks through `gh api graphql`, a page of a repo's PRs at a time, and a
//! search for the PRs that wait on your review wherever they are. Uses your existing `gh`
//! sign-in; Codealong never handles a GitHub token itself.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{anyhow, Result};
use serde_json::Value;

use crate::model::{Checks, Harness, LastReview, LastReviewState, Merge, PrLabel, PrState, StaleApproval};
use crate::procs;
use crate::util::{now_ms, parse_rfc3339_ms};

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

/// One repo's PRs, and who `gh` is signed in as.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RepoPrs {
    pub login: Option<String>,
    pub prs: Vec<PrRaw>,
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

/// `paged` through `gh`.
fn gh_paged(query: &str, fields: &[String], at: &str, most: u64) -> Result<Value> {
    paged(&|args| procs::run("gh", args, None, Duration::from_secs(30)), query, fields, at, most, PAGE)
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
  additions deletions changedFiles
  author { login }
  headRepositoryOwner { login }
  baseRepository { viewerPermission }
  isInMergeQueue autoMergeRequest { enabledAt }
  labels(first: 100, orderBy: {field: NAME, direction: ASC}) { nodes { name color description } }
  viewerLatestReview { state submittedAt commit { oid } }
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

/// A repo's PRs as GitHub answers (`OPEN_QUERY` and `DONE_QUERY`, as one answer), for `parse`.
fn fetch_text(owner: &str, name: &str) -> std::result::Result<String, Failure> {
    let repo = [format!("owner={owner}"), format!("name={name}")];
    let done = [repo.clone().as_slice(), &[format!("requested=repo:{owner}/{name} is:pr is:open review-requested:@me")]].concat();
    let open = || gh_paged(&format!("{OPEN_QUERY}{PR_FIELDS}{ASKED_FIELDS}"), &repo, "/data/repository/open", OPEN_PRS);
    let done = || gh_paged(&format!("{DONE_QUERY}{PR_FIELDS}"), &done, "/data/repository/done", DONE_PRS);
    joined(done, open, "/data/repository", "open").map_err(|e| failed(&e, &format!("PRs for {owner}/{name}")))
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
/// which it is: an account out of requests is left alone until its hour ends.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// `gh` couldn't be started: it isn't on this Mac.
    NotInstalled,
    /// `gh` isn't signed in, or GitHub turned its sign-in away.
    SignedOut,
    /// The account has no requests left this hour; when the hour ends, where GitHub said.
    RateLimited { resets: Option<i64> },
    /// Anything else, in the words the board says it in.
    Other(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Failure::NotInstalled => "GitHub: install the gh CLI and sign in with `gh auth login` to see PRs",
            Failure::SignedOut => "GitHub: sign in again with `gh auth login` to see PRs",
            Failure::RateLimited { .. } => "GitHub: your account's rate limit is used up, so PRs wait until it resets. `gh` and your agents draw on the same limit.",
            Failure::Other(text) => text,
        })
    }
}

impl Failure {
    /// In a few words, for a notice's title.
    pub fn title(&self) -> &'static str {
        match self {
            Failure::RateLimited { .. } => "GitHub rate limit reached",
            Failure::NotInstalled => "GitHub CLI isn't installed",
            Failure::SignedOut => "Signed out of GitHub",
            Failure::Other(_) => "GitHub didn't answer",
        }
    }

    /// Whether it's GitHub saying the account has no requests left.
    pub fn rate_limited(&self) -> bool {
        matches!(self, Failure::RateLimited { .. })
    }
}

/// Why a `gh` call for `what` failed, from what `gh` said.
fn failed(e: &anyhow::Error, what: &str) -> Failure {
    let msg = e.to_string();
    if msg.contains("couldn't start") {
        Failure::NotInstalled
    } else if msg.contains("auth login") || msg.contains("401") {
        Failure::SignedOut
    } else if msg.to_lowercase().contains("rate limit") {
        Failure::RateLimited { resets: None }
    } else {
        Failure::Other(format!("GitHub: couldn't load {what}"))
    }
}

/// What a `gh` that couldn't reach GitHub says, which a try a few minutes later may get past: its
/// own words for a name that didn't look up ("error connecting to api.github.com" over "check your
/// internet connection or https://githubstatus.com", seen on 2026-10-17 starting a review just
/// after a wake), `procs::run`'s for one that took too long, and the gateway errors GitHub answers
/// with while it's struggling, in gh's `HTTP <code>: <reason>`.
const UNREACHABLE: &[&str] = &["error connecting to", "timed out after", "HTTP 502", "HTTP 503", "HTTP 504"];

/// Whether a `gh` call failed for want of reaching GitHub, not because of what it asked: gh's
/// words for it (`UNREACHABLE`), or a line ending in Go's for a connection lost or never made
/// (`util::GO_CONNECTION_LOST`). What's tried again later rather than given up on. `said` is the
/// error as `util::words` has it, lines and all.
pub fn unreachable(said: &str) -> bool {
    UNREACHABLE.iter().any(|w| said.contains(w)) || said.lines().any(|l| crate::util::GO_CONNECTION_LOST.iter().any(|w| l.trim_end().ends_with(w)))
}

/// One PR, as the board reads PRs, for a link to one the board doesn't list; and who `gh` is
/// signed in as.
pub fn one(slug: &str, number: u64) -> Result<(PrRaw, Option<String>)> {
    let (owner, name) = slug.split_once('/').ok_or_else(|| anyhow!("bad repo {slug}"))?;
    let args = [format!("query={ONE_QUERY}{PR_FIELDS}{ASKED_FIELDS}"), format!("owner={owner}"), format!("name={name}"), format!("number={number}")];
    // Said where the link is, in a sentence of its own: nothing here is a notice.
    let out = procs::run("gh", &["api", "graphql", "-f", &args[0], "-f", &args[1], "-f", &args[2], "-F", &args[3]], None, Duration::from_secs(20)).map_err(|e| match failed(&e, "the PR") {
        Failure::NotInstalled => anyhow!("Install the gh CLI and sign in with `gh auth login` to see PRs."),
        Failure::SignedOut => anyhow!("Sign in again with `gh auth login` to see PRs."),
        _ if e.to_string().contains("Could not resolve") => anyhow!("GitHub has no PR #{number} in {slug} that you can see."),
        _ => anyhow!("GitHub didn't answer for {slug}#{number}."),
    })?;
    parse_one(&out)
}

const ONE_QUERY: &str = r#"
query($owner: String!, $name: String!, $number: Int!) {
  viewer { login }
  repository(owner: $owner, name: $name) { pullRequest(number: $number) { ...pr mergeStateStatus ...asked } }
}
"#;

pub fn parse_one(json: &str) -> Result<(PrRaw, Option<String>)> {
    let v: Value = serde_json::from_str(json)?;
    let n = v.pointer("/data/repository/pullRequest").filter(|n| !n.is_null()).ok_or_else(|| anyhow!("GitHub didn't return the PR"))?;
    let login = v.pointer("/data/viewer/login").and_then(Value::as_str);
    let pr = parse_alone(n, login).ok_or_else(|| anyhow!("GitHub's answer for the PR didn't read"))?;
    Ok((pr, login.map(String::from)))
}

/// A PR asked for by its number (`...pr mergeStateStatus ...asked`) rather than among its repo's.
fn parse_alone(n: &Value, login: Option<&str>) -> Option<PrRaw> {
    let mut pr = parse_pr(n)?;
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
    let mut args = vec!["api", "graphql"];
    for (flag, field) in &fields {
        args.extend([*flag, field.as_str()]);
    }
    let o = procs::run_output("gh", &args, None, Duration::from_secs(30)).map_err(|e| failed(&e, "the PRs sessions made"))?;
    let data = serde_json::from_str::<Value>(&o.out).ok().and_then(|v| v.get("data").cloned()).filter(|d| d.as_object().is_some_and(|d| d.values().any(|v| !v.is_null())));
    // With nothing answered, why is in what it printed: a refusal for want of points comes as an
    // error in the answer.
    data.ok_or_else(|| failed(&anyhow!("gh {} {}", o.err.trim(), o.out.chars().take(400).collect::<String>()), "the PRs sessions made"))
}

/// The PRs `fetch_made_text` read, each under its repo as it was asked for: the name the session's
/// records and a project's remote know it by, which GitHub's link spells as it is now. The link's
/// spelling is kept where it's the same name in another case.
pub fn parse_made(json: &str) -> Result<Made> {
    let v: Value = serde_json::from_str(json)?;
    let data = v.get("data").and_then(Value::as_object).ok_or_else(|| anyhow!("no data in response"))?;
    let asked: Vec<&str> = v.get("asked").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    let login = data.get("viewer").and_then(|w| w.get("login")).and_then(Value::as_str);
    let mut prs: Vec<(String, PrRaw)> = data
        .iter()
        .filter_map(|(alias, repo)| {
            let i: usize = alias.strip_prefix('m')?.parse().ok()?;
            let pr = parse_alone(repo.get("pullRequest").filter(|n| !n.is_null())?, login)?;
            let linked = crate::prlinks::from_url(&pr.url)?;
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
        let _ = crate::store::write_private(file, text);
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
        let mut args = vec!["api", "graphql"];
        for field in &fields {
            args.extend(["-f", field.as_str()]);
        }
        let o = match procs::run_output("gh", &args, None, Duration::from_secs(30)) {
            Ok(o) => o,
            Err(e) => return (said, Some(failed(&e, "merged PRs"))),
        };
        // With no repository answered, why is in what it printed: a refusal for want of points
        // comes as an error in the answer.
        match parse_heads(&o.out, slug, group) {
            Some(found) => said.extend(found),
            None => return (said, Some(failed(&anyhow!("gh {} {}", o.err.trim(), o.out.chars().take(400).collect::<String>()), "merged PRs"))),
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

pub fn parse(json: &str) -> Result<RepoPrs> {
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
            if let Some(mut pr) = parse_pr(n) {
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
    Ok(RepoPrs { login: login.map(String::from), prs })
}

/// The searches' PRs that still wait on your review: the requests' search can go on listing one
/// you've reviewed, which the PR's own requests settle (`asked_of`), and the assignments' lists
/// every PR of someone else's you're assigned to, of which only those assigned since your latest
/// review wait on it (`assigned_review`). One that both list is the requests'.
pub fn parse_requested(json: &str) -> Result<Requested> {
    let v: Value = serde_json::from_str(json)?;
    let nodes = v.pointer("/data/search/nodes").and_then(Value::as_array).ok_or_else(|| anyhow!("no search in response"))?;
    let assigned = v.pointer("/data/assigned/nodes").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let login = v.pointer("/data/viewer/login").and_then(Value::as_str);
    // `found`: the requests' search lists it, which says a team you're on was asked.
    let read = |n: &Value, found: bool| -> Option<(String, PrRaw)> {
        let slug = n.pointer("/repository/nameWithOwner").and_then(Value::as_str)?;
        let mut pr = parse_pr(n)?;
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

fn parse_pr(n: &Value) -> Option<PrRaw> {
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
    let authored_by = commit_msg.and_then(authored_by).or_else(|| s("body").and_then(authored_by));
    Some(PrRaw {
        number: n.get("number")?.as_u64()?,
        title: s("title")?.to_string(),
        url: s("url")?.to_string(),
        state,
        head_ref: s("headRefName")?.to_string(),
        head_owner: n.pointer("/headRepositoryOwner/login").and_then(Value::as_str).map(String::from),
        writes: n.pointer("/baseRepository/viewerPermission").and_then(Value::as_str).map(|p| crate::prmerge::writes(Some(p))),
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
    Some(LastReview { state, commit: r.pointer("/commit/oid").and_then(Value::as_str).map(String::from), at: r.get("submittedAt").and_then(Value::as_str).and_then(parse_rfc3339_ms) })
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
pub fn authored_by(text: &str) -> Option<Harness> {
    fn match_harness(s: &str, email_domains: bool) -> Option<Harness> {
        let lower = s.to_ascii_lowercase();
        if lower.contains("claude") || (email_domains && lower.contains("@anthropic.com")) {
            Some(Harness::Claude)
        } else if lower.contains("codex") || (email_domains && lower.contains("@openai.com")) {
            Some(Harness::Codex)
        } else if lower.contains("cursor") {
            Some(Harness::Cursor)
        } else if lower.contains("antigravity") || (email_domains && lower.contains("gemini")) {
            Some(Harness::Antigravity)
        } else if lower.contains("opencode") {
            Some(Harness::Opencode)
        } else {
            None
        }
    }
    for line in text.lines().rev() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.get(..15).filter(|p| p.eq_ignore_ascii_case("co-authored-by:")).and_then(|_| trimmed.get(15..)) {
            if let Some(h) = match_harness(rest, true) {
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
            if let Some(h) = match_harness(rest, false) {
                return Some(h);
            }
        }
    }
    None
}

// ---- Asking only for what changed ----
//
// GitHub gives an account 5,000 GraphQL points an hour, and charges a query for the connections
// it could return, not for what comes back: a repo's PRs (then one query) were 6 points whether it has a
// hundred open PRs or none (5 before they carried their labels). Asked of seven repos every
// minute, at 5, that was 2,200 points an hour from the app alone, and 37 more for every
// `--snapshot` (each preview takes one), which left none for `gh` itself (2026-10-01). So a
// poll first takes a glance: one query for every repo,
// a point for each `GLANCE_REPOS` of them, that reads only what tells a change. A repo's PRs
// are read in full when its glance isn't the one they were read at, while its checks run, and
// every `RESYNC_MS`. Each answer is kept on disk with its glance, so the next engine to start
// (the app after a relaunch, a snapshot) reads from GitHub only what changed since.

/// Repos a glance asks about in one query. Their open PRs' merge states are what takes the
/// time (40 ms each; seven repos with 37 open PRs answered in 4 s), and GitHub gives a query 10.
const GLANCE_REPOS: usize = 8;
/// An answer whose glance hasn't changed is still read again this often, for what a glance
/// doesn't tell.
const RESYNC_MS: i64 = 10 * 60 * 1000;
/// While a repo's checks run, its PRs are read at every poll, which come a minute apart: how
/// many have passed changes without the glance saying so.
const BUSY_MS: i64 = 45 * 1000;
/// Checks still pending this long after their PR last changed are waiting on someone, or stuck.
const BUSY_FOR_MS: i64 = 60 * 60 * 1000;
/// With fewer points than this left in the hour, only a changed glance gets anything read: the
/// rest are for `gh`, which you and your agents use too.
pub const RESERVE: u64 = 500;
/// Kept answers that an engine which polls confirmed this lately are a snapshot's answers.
const FRESH: Duration = Duration::from_secs(150);

/// The key the search for PRs that wait on your review goes by, among stamps and kept answers.
/// A repo's is its slug, which has a slash.
pub const REQUESTED: &str = "requested";

/// What an answer was read at: its glance then, and when. The glance is empty for an answer
/// read when GitHub gave none.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stamp {
    pub glance: String,
    pub at: i64,
}

/// What a glance saw.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Glance {
    pub login: Option<String>,
    /// Each repo's mark by slug, which changes when its PRs do. None for a repo GitHub doesn't
    /// show you; a repo whose query failed isn't listed.
    pub repos: HashMap<String, Option<String>>,
    /// The mark of the search for PRs that wait on your review.
    pub requested: String,
    pub points: Option<Points>,
}

/// What a glance says of one repo.
enum Seen<'a> {
    /// Its mark, which changes when its PRs do.
    Mark(&'a str),
    /// GitHub doesn't show you the repo.
    Hidden,
    /// Nothing: its query failed, or GitHub gave no glance at all.
    Unknown,
}

impl Glance {
    fn seen(&self, slug: &str) -> Seen<'_> {
        match self.repos.get(slug) {
            Some(Some(mark)) => Seen::Mark(mark),
            Some(None) => Seen::Hidden,
            None => Seen::Unknown,
        }
    }
}

/// GraphQL points left in an hour of the account's, and when that hour ends, as an answer's
/// `X-RateLimit-*` headers say, a refusal's too. GitHub counts on more than one counter, each
/// with an hour of its own: one query in ten was answered from a second one that had hardly been
/// used (2026-10-01).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Points {
    pub left: u64,
    pub resets: i64,
}

/// What tells that a repo's PRs changed: an open PR's `updatedAt` moves with its commits,
/// comments, reviews, review requests and assignments, its checks' state and merge state move by
/// themselves, and anything that happens to a closed PR makes it the latest updated one.
const GLANCE_FIELDS: &str = r#"
fragment glance on Repository {
  open: pullRequests(states: OPEN, first: 100, orderBy: {field: UPDATED_AT, direction: DESC}) { nodes { number updatedAt headRefOid isDraft reviewDecision mergeStateStatus statusCheckRollup { state } } }
  done: pullRequests(states: [MERGED, CLOSED], first: 1, orderBy: {field: UPDATED_AT, direction: DESC}) { nodes { number updatedAt } }
}
"#;

fn glance_query(repos: usize) -> String {
    let vars: String = (0..repos).map(|i| format!(", $o{i}: String!, $n{i}: String!")).collect();
    let fields: String = (0..repos).map(|i| format!("  r{i}: repository(owner: $o{i}, name: $n{i}) {{ ...glance }}\n")).collect();
    // GitHub refuses a query with a fragment it doesn't use.
    let fragment = if repos > 0 { GLANCE_FIELDS } else { "" };
    format!(
        "query($requested: String!, $assigned: String!{vars}) {{\n  viewer {{ login }}\n{fields}  search(query: $requested, type: ISSUE, first: 50) {{ nodes {{ ... on PullRequest {{ number updatedAt repository {{ nameWithOwner }} }} }} }}\n  assigned: search(query: $assigned, type: ISSUE, first: 50) {{ nodes {{ ... on PullRequest {{ number updatedAt }} }} }}\n}}\n{fragment}"
    )
}

/// A glance at every repo, `GLANCE_REPOS` to a query, asked at once. It fails only when no
/// query was answered.
pub fn glance(slugs: &[String]) -> std::result::Result<Glance, Failure> {
    let groups: Vec<&[String]> = if slugs.is_empty() { vec![slugs] } else { slugs.chunks(GLANCE_REPOS).collect() };
    let unanswered = || Failure::Other("GitHub: couldn't load PRs".into());
    let answers: Vec<std::result::Result<Glance, Failure>> = std::thread::scope(|scope| {
        let asked: Vec<_> = groups.iter().map(|group| scope.spawn(move || glance_some(group))).collect();
        asked.into_iter().map(|a| a.join().unwrap_or_else(|_| Err(unanswered()))).collect()
    });
    let mut seen: Option<Glance> = None;
    let mut failure = None;
    for answer in answers {
        match (answer, &mut seen) {
            (Ok(g), None) => seen = Some(g),
            (Ok(g), Some(all)) => {
                all.repos.extend(g.repos);
                all.points = [all.points, g.points].into_iter().flatten().min_by_key(|p| p.left);
            }
            (Err(e), _) => failure = failure.or(Some(e)),
        }
    }
    seen.ok_or_else(|| failure.unwrap_or_else(unanswered))
}

fn glance_some(slugs: &[String]) -> std::result::Result<Glance, Failure> {
    let mut fields = vec![format!("query={}", glance_query(slugs.len())), format!("requested={REQUESTED_SEARCH}"), format!("assigned={ASSIGNED_SEARCH}")];
    for (i, slug) in slugs.iter().enumerate() {
        let (owner, name) = slug.split_once('/').unwrap_or((slug, ""));
        fields.push(format!("o{i}={owner}"));
        fields.push(format!("n{i}={name}"));
    }
    // With the answer's headers, which say how many points are left and when the hour ends.
    let mut args = vec!["api", "graphql", "-i"];
    for field in &fields {
        args.extend(["-f", field.as_str()]);
    }
    let o = procs::run_output("gh", &args, None, Duration::from_secs(30)).map_err(|e| failed(&e, "PRs"))?;
    let (points, body) = answer_parts(&o.out);
    // A repo GitHub doesn't show you fails the command, with the others answered. With nothing
    // answered, why is in what it printed: a refusal for want of points comes as an error in
    // the answer.
    match parse_glance(body, slugs) {
        Ok(seen) => Ok(Glance { points, ..seen }),
        Err(_) => Err(match failed(&anyhow!("gh {} {}", o.err.trim(), body.chars().take(400).collect::<String>()), "PRs") {
            // The refusal's own headers say when the hour ends.
            Failure::RateLimited { .. } => Failure::RateLimited { resets: points.map(|p| p.resets) },
            other => other,
        }),
    }
}

/// An answer printed with its headers (`gh api -i`): the points its `X-RateLimit-*` headers
/// tell of, and its body.
fn answer_parts(out: &str) -> (Option<Points>, &str) {
    if !out.starts_with("HTTP/") {
        return (None, out);
    }
    let (head, body) = out.split_once("\r\n\r\n").or_else(|| out.split_once("\n\n")).unwrap_or((out, ""));
    let header = |name: &str| {
        head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
        })
    };
    let points = || Some(Points { left: header("x-ratelimit-remaining")?.parse().ok()?, resets: header("x-ratelimit-reset")?.parse::<i64>().ok()? * 1000 });
    (points(), body)
}

pub fn parse_glance(json: &str, slugs: &[String]) -> Result<Glance> {
    let v: Value = serde_json::from_str(json)?;
    let data = v.get("data").filter(|d| d.is_object()).ok_or_else(|| anyhow!("no data in response"))?;
    let search = data.get("search").filter(|s| !s.is_null()).ok_or_else(|| anyhow!("no search in response"))?;
    // The assignments go into the searches' mark alone: an assignment moves its PR's `updatedAt`,
    // which its repo's own glance sees, as a request to a team doesn't.
    let assigned = data.get("assigned").map(Value::to_string).unwrap_or_default();
    let login = data.pointer("/viewer/login").and_then(Value::as_str);
    // Whose glance it is counts: another sign-in sees other requests.
    let who = login.unwrap_or("");
    let waiting: Vec<(String, u64)> = search
        .get("nodes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|n| Some((n.pointer("/repository/nameWithOwner")?.as_str()?.to_lowercase(), n.get("number")?.as_u64()?)))
        .collect();
    let repos = slugs
        .iter()
        .enumerate()
        .filter_map(|(i, slug)| {
            let repo = data.get(format!("r{i}").as_str())?;
            if repo.is_null() {
                return Some((slug.clone(), None));
            }
            // A PR that starts to wait on your review through a team changes only the search.
            let lower = slug.to_lowercase();
            let asked: Vec<String> = waiting.iter().filter(|(s, _)| *s == lower).map(|(_, n)| n.to_string()).collect();
            Some((slug.clone(), Some(mark(&[who, &repo.to_string(), &asked.join(",")]))))
        })
        .collect();
    Ok(Glance {
        login: login.map(String::from),
        repos,
        requested: mark(&[who, &search.to_string(), &assigned]),
        points: None,
    })
}

/// A short deterministic mark of what a glance read, stable across builds and Rust versions.
fn mark(parts: &[&str]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p.as_bytes());
    }
    h.finalize()[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether a repo's checks are running: an open PR with some pending that changed lately.
pub fn busy(prs: &[PrRaw], now: i64) -> bool {
    prs.iter().any(|p| p.state.is_open() && p.checks.pending > 0 && now - p.updated_at < BUSY_FOR_MS)
}

/// Whether an answer read at `stamp` still stands when the glance is `glance`.
fn stands(stamp: &Stamp, glance: &str, busy: bool, thrifty: bool, now: i64) -> bool {
    stamp.glance == glance && (thrifty || now - stamp.at < if busy { BUSY_MS } else { RESYNC_MS })
}

/// What a poll goes by.
#[derive(Debug, Clone, Default)]
pub struct Ask {
    pub slugs: Vec<String>,
    /// The PRs sessions made in repos `slugs` doesn't have, as `owner/name#number`, in one order
    /// for the same PRs: they're read together, again whenever they change (`made_mark`).
    pub made: Vec<String>,
    /// What the asker's answers were read at, by slug, the search's under `REQUESTED` and the
    /// made PRs' under `MADE`.
    pub have: HashMap<String, Stamp>,
    /// The repos whose checks are running (`busy`).
    pub busy: BTreeSet<String>,
    /// Read everything, whatever the glance says: after something you did on GitHub from here.
    pub all: bool,
    /// Few points are left this hour (`RESERVE`), by what the asker has heard: only a changed
    /// glance gets a repo read. The poll's own glance can say so too.
    pub thrifty: bool,
}

/// What a poll brings, as it comes.
pub enum Answer {
    /// First: the glance, or why GitHub gave none.
    Glance(std::result::Result<Glance, Failure>),
    /// A repo's PRs, read from GitHub or as kept, and what they were read at.
    Repo(String, std::result::Result<RepoPrs, Failure>, Option<Stamp>),
    Requested(std::result::Result<Requested, Failure>, Option<Stamp>),
    Made(std::result::Result<Made, Failure>, Option<Stamp>),
}

/// What the made PRs' answer is read at in place of a glance: the PRs asked for, so another
/// set is read at once, and the answer stands for the same set as a repo's does for the same
/// glance; and whose glance it is, as for a repo, since another sign-in sees other requests.
fn made_mark(made: &[String], who: &str) -> String {
    mark(&std::iter::once(who).chain(made.iter().map(String::as_str)).collect::<Vec<_>>())
}

/// One poll: a glance, then the PRs of each repo whose answer no longer stands, and the search
/// likewise, all at once. Nothing comes for an answer that stands.
pub fn poll(ask: &Ask, on: &(dyn Fn(Answer) + Sync)) {
    poll_in(&saved_dir(), ask, on)
}

fn poll_in(dir: &Path, ask: &Ask, on: &(dyn Fn(Answer) + Sync)) {
    let now = now_ms();
    let seen = glance(&ask.slugs);
    // Out of points: the reads would be refused too. An asker with nothing gets what's kept,
    // however old, and then hears why it's no newer.
    if seen.as_ref().is_err_and(Failure::rate_limited) {
        let made = (!ask.made.is_empty()).then_some(MADE);
        for key in ask.slugs.iter().map(String::as_str).chain([REQUESTED]).chain(made).filter(|key| !ask.have.contains_key(*key)) {
            if let Some(answer) = saved(dir, key).and_then(|kept| kept_answer(key, kept)) {
                on(answer);
            }
        }
        return on(Answer::Glance(seen));
    }
    let glance = seen.as_ref().ok().cloned();
    on(Answer::Glance(seen));
    let glance = glance.as_ref();
    let short = glance.and_then(|g| g.points).is_some_and(|p| p.left < RESERVE);
    let ask = &Ask { thrifty: ask.thrifty || short, ..ask.clone() };
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let mark = glance.map(|g| g.requested.as_str());
            let read = Reading { dir, ask, key: REQUESTED, mark, now, fetch: &fetch_requested_text, parse: &parse_requested, busy: &|_| false }.read();
            if let Some((result, stamp)) = read {
                on(Answer::Requested(result, stamp));
            }
        });
        if !ask.made.is_empty() {
            scope.spawn(move || {
                // Without a glance, what's had stands until it would be read again anyway, as a
                // repo's does.
                let mark = glance.map(|g| made_mark(&ask.made, g.login.as_deref().unwrap_or("")));
                let busy = |made: &Made| made.prs.iter().any(|(_, p)| busy(std::slice::from_ref(p), now));
                let read = Reading { dir, ask, key: MADE, mark: mark.as_deref(), now, fetch: &|| fetch_made_text(&ask.made), parse: &parse_made, busy: &busy }.read();
                if let Some((result, stamp)) = read {
                    on(Answer::Made(result, stamp));
                }
            });
        }
        for slug in &ask.slugs {
            scope.spawn(move || {
                let mark = match glance.map_or(Seen::Unknown, |g| g.seen(slug)) {
                    Seen::Hidden => return on(Answer::Repo(slug.clone(), Err(Failure::Other(format!("GitHub: couldn't load PRs for {slug}"))), None)),
                    Seen::Mark(mark) => Some(mark),
                    Seen::Unknown => None,
                };
                let Some((owner, name)) = slug.split_once('/') else { return };
                let read = Reading { dir, ask, key: slug, mark, now, fetch: &|| fetch_text(owner, name), parse: &parse, busy: &|repo: &RepoPrs| busy(&repo.prs, now) }.read();
                if let Some((result, stamp)) = read {
                    on(Answer::Repo(slug.clone(), result, stamp));
                }
            });
        }
    });
}

/// One answer a poll may bring: which it is, what's known of it, and how it's asked for and
/// read.
struct Reading<'a, T> {
    /// Where answers are kept.
    dir: &'a Path,
    ask: &'a Ask,
    /// A repo's slug, or `REQUESTED`.
    key: &'a str,
    /// Its glance, None when GitHub gave none.
    mark: Option<&'a str>,
    now: i64,
    /// Asks GitHub.
    fetch: &'a dyn Fn() -> std::result::Result<String, Failure>,
    parse: &'a dyn Fn(&str) -> Result<T>,
    /// Whether an answer's checks are running (`busy`).
    busy: &'a dyn Fn(&T) -> bool,
}

/// What a read brings: the answer or why there's none, and what it was read at.
type Brought<T> = (std::result::Result<T, Failure>, Option<Stamp>);

impl<T> Reading<'_, T> {
    /// None when what the asker has stands; else the kept answer when that stands, else
    /// GitHub's, asked now and kept.
    fn read(&self) -> Option<Brought<T>> {
        let Reading { dir, ask, key, mark, now, .. } = *self;
        if !ask.all {
            match (ask.have.get(key), mark) {
                (Some(have), Some(mark)) if stands(have, mark, ask.busy.contains(key), ask.thrifty, now) => {
                    confirm(dir, key);
                    return None;
                }
                // Without a glance, what's had stands until it would be read again anyway.
                (Some(have), None) if now - have.at < RESYNC_MS => return None,
                _ => {}
            }
            if let (Some(mark), Some(kept)) = (mark, saved(dir, key).filter(Saved::current)) {
                if let Ok(answer) = (self.parse)(&kept.answer) {
                    if stands(&kept.stamp, mark, ask.busy.contains(key) || (self.busy)(&answer), ask.thrifty, now) {
                        confirm(dir, key);
                        return Some((Ok(answer), Some(kept.stamp)));
                    }
                }
            }
        }
        let stamp = Stamp { glance: mark.unwrap_or_default().to_string(), at: now };
        let read = (self.fetch)().and_then(|text| {
            // An answer that doesn't read is said in the reader's own words, as it was.
            let answer = (self.parse)(&text).map_err(|e| Failure::Other(e.to_string()))?;
            if mark.is_some() {
                save(dir, key, &stamp, &text);
            }
            Ok(answer)
        });
        Some(match read {
            Ok(answer) => (Ok(answer), Some(stamp)),
            Err(e) => (Err(e), None),
        })
    }
}

/// Everything a poll would bring, for an engine that starts with nothing and doesn't stay
/// (`--snapshot`): the kept answers when an engine that polls confirmed them all lately, which
/// asks GitHub nothing, else a poll.
pub fn read_once(slugs: &[String], made: &[String]) -> Vec<Answer> {
    let dir = saved_dir();
    if let Some(kept) = fresh(&dir, slugs, made, SystemTime::now()) {
        return kept;
    }
    let answers = std::sync::Mutex::new(Vec::new());
    let ask = Ask { slugs: slugs.to_vec(), made: made.to_vec(), ..Ask::default() };
    poll_in(&dir, &ask, &|answer| {
        if let Ok(mut all) = answers.lock() {
            all.push(answer);
        }
    });
    answers.into_inner().unwrap_or_default()
}

fn fresh(dir: &Path, slugs: &[String], made: &[String], now: SystemTime) -> Option<Vec<Answer>> {
    let lately = |key: &str| saved(dir, key).filter(|kept| kept.current() && now.duration_since(kept.stood).is_ok_and(|d| d < FRESH)).and_then(|kept| kept_answer(key, kept));
    let mut answers = vec![lately(REQUESTED)?];
    for slug in slugs {
        answers.push(lately(slug)?);
    }
    // Kept for the PRs asked for now, not others, and read as whoever the search was read as:
    // another sign-in sees other requests, and the answer taken last says who's signed in.
    if !made.is_empty() {
        let who = match &answers[0] {
            Answer::Requested(Ok(found), _) => found.login.clone(),
            _ => None,
        };
        let kept = lately(MADE).filter(|a| matches!(a, Answer::Made(Ok(found), _) if found.asked == made && found.login == who))?;
        answers.push(kept);
    }
    Some(answers)
}

/// A kept answer as a poll's.
fn kept_answer(key: &str, kept: Saved) -> Option<Answer> {
    Some(match key {
        REQUESTED => Answer::Requested(Ok(parse_requested(&kept.answer).ok()?), Some(kept.stamp)),
        MADE => Answer::Made(Ok(parse_made(&kept.answer).ok()?), Some(kept.stamp)),
        slug => Answer::Repo(slug.to_string(), Ok(parse(&kept.answer).ok()?), Some(kept.stamp)),
    })
}

/// An answer kept on disk as GitHub gave it, and when it last stood: the file's time, which
/// `confirm` moves.
struct Saved {
    stamp: Stamp,
    answer: String,
    stood: SystemTime,
    /// What it was read with (`kept_as`); none for one kept before that was said.
    fields: Option<String>,
}

impl Saved {
    /// Read with the fields asked now: one read with others is read again rather than kept
    /// without the new ones, though it's still shown while GitHub can't be asked (`poll_in`).
    fn current(&self) -> bool {
        self.fields.as_deref() == Some(kept_as().as_str())
    }
}

/// A cache: macOS may clear it, and a copy of the app with a home of its own has its own.
fn saved_dir() -> PathBuf {
    crate::config::cache_dir().join("github")
}

fn saved_path(dir: &Path, key: &str) -> PathBuf {
    let name: String = key.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '~' }).collect();
    dir.join(format!("{name}.json"))
}

fn saved(dir: &Path, key: &str) -> Option<Saved> {
    let path = saved_path(dir, key);
    let stood = std::fs::metadata(&path).ok()?.modified().ok()?;
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).ok()?).ok()?;
    let stamp = Stamp { glance: v.get("glance")?.as_str()?.to_string(), at: v.get("at")?.as_i64()? };
    let fields = v.get("fields").and_then(Value::as_str).map(String::from);
    Some(Saved { stamp, answer: v.get("answer")?.as_str()?.to_string(), stood, fields })
}

/// What the kept answers were read with: a fingerprint of the fields asked of each PR (FNV-1a,
/// which is the same from one build to the next). A field added to them (whether you may merge a
/// PR, 2026-11-19) has every repo read in full once more, as a cache macOS cleared would, rather
/// than kept without it until the repo next changes.
fn kept_as() -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in PR_FIELDS.bytes().chain(ASKED_FIELDS.bytes()) {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// Keeps an answer, in one step, readable only by you: it has private repos' PRs.
fn save(dir: &Path, key: &str, stamp: &Stamp, answer: &str) {
    let text = serde_json::json!({ "glance": stamp.glance, "at": stamp.at, "fields": kept_as(), "answer": answer }).to_string();
    let _ = crate::store::write_private(&saved_path(dir, key), text);
}

/// Says a kept answer still stands now.
fn confirm(dir: &Path, key: &str) {
    if let Ok(f) = std::fs::File::options().write(true).open(saved_path(dir, key)) {
        let _ = f.set_modified(SystemTime::now());
    }
}

// ---- One PR, for its detail panel ----

const DETAIL_QUERY: &str = r#"
query($owner: String!, $name: String!, $number: Int!) {
  viewer { login }
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      body bodyHTML mergeable
      commits { totalCount }
      reviews(last: 50) { nodes { id author { __typename login } state submittedAt body url } }
      reviewRequests(first: 20) { nodes { requestedReviewer { __typename ... on User { login } ... on Team { name } } } }
      comments(last: 50) { nodes { id author { __typename login } body createdAt url } }
      reviewThreads(last: 50) { nodes { isResolved isOutdated path line diffSide comments(first: 1) { totalCount nodes { id author { __typename login } body createdAt url pullRequestReview { id } } } } }
    }
  }
}
"#;

#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "GhPrReview"))]
#[serde(rename_all = "camelCase")]
pub struct PrReview {
    pub author: String,
    /// `APPROVED`, `CHANGES_REQUESTED`, `COMMENTED` or `DISMISSED`.
    pub state: String,
    pub at: Option<i64>,
    /// Given by whoever `gh` is signed in as.
    pub mine: bool,
    /// Written by a GitHub App bot (`__typename == "Bot"` or `[bot]` login).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bot: bool,
}

/// A comment on a PR: on the conversation, a review's own text, or the first comment of a
/// thread on the code.
#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "GhPrComment"))]
#[serde(rename_all = "camelCase")]
pub struct PrComment {
    pub id: String,
    pub author: String,
    /// Written by a GitHub App bot (`__typename == "Bot"` or `[bot]` login).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bot: bool,
    /// As written, in Markdown.
    pub body: String,
    pub at: Option<i64>,
    pub url: Option<String>,
    /// The file a thread on the code is about.
    pub path: Option<String>,
    /// A thread on the code: its line in the file's new version, or the old one's when `before`,
    /// none for one on the whole file or one the PR's changes since moved (`outdated`). The
    /// windows show the lines around it from the PR's diff.
    pub line: Option<u64>,
    /// A thread on the code on the file as it was before the PR (`diffSide: LEFT`): on a line it
    /// removes, or one beside them, numbered as the file was.
    pub before: bool,
    /// A thread on the code whose line the PR's changes since moved or changed.
    pub outdated: bool,
    /// A thread on the code: how many replies follow its first comment.
    pub replies: u64,
    /// A thread on the code that's been resolved.
    pub resolved: bool,
    /// Written by whoever `gh` is signed in as.
    pub mine: bool,
    /// A review's own text: that review's state (`APPROVED`, `CHANGES_REQUESTED`, `COMMENTED`,
    /// `DISMISSED`). `PrDetail::reviews` keeps only each author's latest, and this tells an
    /// earlier approval's words from a comment.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub review: Option<String>,
    /// A thread on the code: the review it was submitted in, by id (a review's own text has that
    /// id as its own). What tells an agent's line comment, which has no mark of its own, as the
    /// agent's (nudges.rs `words`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub in_review: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "GhPrFile"))]
#[serde(rename_all = "camelCase")]
pub struct PrFile {
    pub path: String,
    /// `added`, `modified`, `removed`, `renamed`…
    pub status: String,
    pub additions: u64,
    pub deletions: u64,
    /// The unified diff; GitHub leaves it out for very large files.
    pub patch: Option<String>,
    /// Its path before the PR renamed it, for the side of its diff before (prdiff.rs). Only this
    /// Mac's windows open it, so devices aren't sent it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "GhPrDetail"))]
#[serde(rename_all = "camelCase")]
pub struct PrDetail {
    /// The description as written, in Markdown: for a conversation about the PR to read
    /// (`for_reading`), not the windows, which show `body_html`.
    #[serde(skip)]
    pub body: String,
    /// The description as GitHub renders it, sanitized by GitHub.
    pub body_html: String,
    pub mergeable: Option<String>,
    pub commits: u64,
    /// Each reviewer's standing review: their last approval or change request, else comment.
    pub reviews: Vec<PrReview>,
    pub requested: Vec<String>,
    /// Comments with something written in them, newest first.
    pub comments: Vec<PrComment>,
    pub files: Vec<PrFile>,
    /// More files than the first page holds.
    pub more_files: bool,
}

impl PrDetail {
    /// The detail as another device reads it (codealong-peer's `pr::Detail`): the description
    /// as written, in Markdown, which a phone draws itself, in place of GitHub's HTML.
    pub fn for_devices(self) -> codealong_peer::pr::Detail {
        use codealong_peer::pr;
        pr::Detail {
            body: self.body,
            mergeable: self.mergeable,
            commits: self.commits,
            reviews: self.reviews.into_iter().map(|r| pr::Review { author: r.author, state: r.state, at: r.at, mine: r.mine }).collect(),
            requested: self.requested,
            comments: self
                .comments
                .into_iter()
                .map(|c| pr::Comment { id: c.id, author: c.author, body: c.body, at: c.at, url: c.url, path: c.path, line: c.line, before: c.before, outdated: c.outdated, replies: c.replies, resolved: c.resolved, mine: c.mine, review: c.review })
                .collect(),
            files: self.files.into_iter().map(|f| pr::File { path: f.path, status: f.status, additions: f.additions, deletions: f.deletions, patch: f.patch }).collect(),
            more_files: self.more_files,
            draft: None,
        }
    }
}

/// A PR's description, reviews and changed files, with their diffs. Two requests, in parallel.
pub fn detail(slug: &str, number: u64) -> Result<PrDetail> {
    let (owner, name) = slug.split_once('/').ok_or_else(|| anyhow!("bad repo {slug}"))?;
    let (graph, files) = std::thread::scope(|scope| {
        let graph = scope.spawn(|| {
            let args = [format!("query={DETAIL_QUERY}"), format!("owner={owner}"), format!("name={name}")];
            let number_arg = format!("number={number}");
            procs::run("gh", &["api", "graphql", "-f", &args[0], "-f", &args[1], "-f", &args[2], "-F", &number_arg], None, Duration::from_secs(30))
        });
        let files = scope.spawn(|| procs::run("gh", &["api", &format!("repos/{slug}/pulls/{number}/files?per_page=100")], None, Duration::from_secs(30)));
        (graph.join(), files.join())
    });
    let graph = graph.map_err(|_| anyhow!("GitHub request failed"))?.map_err(|e| anyhow!("GitHub: {e}"))?;
    let files = files.map_err(|_| anyhow!("GitHub request failed"))?.map_err(|e| anyhow!("GitHub: {e}"))?;
    parse_detail(&graph, &files)
}

pub fn parse_detail(graph: &str, files: &str) -> Result<PrDetail> {
    let v: Value = serde_json::from_str(graph)?;
    let pr = v.pointer("/data/repository/pullRequest").ok_or_else(|| anyhow!("GitHub didn't return the PR"))?;
    let viewer = v.pointer("/data/viewer/login").and_then(Value::as_str);
    let mut latest: Vec<PrReview> = Vec::new();
    let author_is_bot = |n: &Value, login: &str| n.get("author").is_some_and(is_bot) || login.ends_with("[bot]");
    for r in pr.pointer("/reviews/nodes").and_then(Value::as_array).into_iter().flatten() {
        let Some(author) = r.pointer("/author/login").and_then(Value::as_str) else { continue };
        let state = r.get("state").and_then(Value::as_str).unwrap_or("COMMENTED").to_string();
        let at = r.get("submittedAt").and_then(Value::as_str).and_then(parse_rfc3339_ms);
        let bot = author_is_bot(r, author);
        match latest.iter_mut().find(|x| x.author == author) {
            // A later comment doesn't undo an approval or a change request.
            Some(x) if state == "COMMENTED" && x.state != "COMMENTED" => {}
            Some(x) => {
                x.state = state;
                x.at = at;
                x.bot |= bot;
            }
            None => latest.push(PrReview { author: author.to_string(), state, at, mine: viewer == Some(author), bot }),
        }
    }
    let requested = pr
        .pointer("/reviewRequests/nodes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|n| {
            let r = n.get("requestedReviewer")?;
            r.get("login").or_else(|| r.get("name")).and_then(Value::as_str).map(String::from)
        })
        .collect();
    let comment = |n: &Value| -> Option<PrComment> {
        let body = n.get("body").and_then(Value::as_str)?.trim().to_string();
        if body.is_empty() {
            return None;
        }
        let author = n.pointer("/author/login").and_then(Value::as_str).unwrap_or("ghost").to_string();
        let bot = author_is_bot(n, &author);
        Some(PrComment {
            id: n.get("id").and_then(Value::as_str)?.to_string(),
            mine: viewer == Some(author.as_str()),
            bot,
            author,
            body,
            at: n.get("createdAt").or_else(|| n.get("submittedAt")).and_then(Value::as_str).and_then(parse_rfc3339_ms),
            url: n.get("url").and_then(Value::as_str).map(String::from),
            path: None,
            line: None,
            before: false,
            outdated: false,
            replies: 0,
            resolved: false,
            review: None,
            in_review: n.pointer("/pullRequestReview/id").and_then(Value::as_str).map(String::from),
        })
    };
    let nodes = |at: &str| pr.pointer(at).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut comments: Vec<PrComment> = nodes("/comments/nodes").iter().filter_map(comment).collect();
    let review_state = |n: &Value| Some(n.get("state").and_then(Value::as_str).unwrap_or("COMMENTED").to_string());
    comments.extend(nodes("/reviews/nodes").iter().filter_map(|n| Some(PrComment { review: review_state(n), ..comment(n)? })));
    for t in nodes("/reviewThreads/nodes") {
        let Some(first) = t.pointer("/comments/nodes/0").and_then(comment) else { continue };
        let total = t.pointer("/comments/totalCount").and_then(Value::as_u64).unwrap_or(1);
        comments.push(PrComment {
            path: t.get("path").and_then(Value::as_str).map(String::from),
            line: t.get("line").and_then(Value::as_u64),
            before: t.get("diffSide").and_then(Value::as_str) == Some("LEFT"),
            outdated: t.get("isOutdated").and_then(Value::as_bool).unwrap_or(false),
            replies: total.saturating_sub(1),
            resolved: t.get("isResolved").and_then(Value::as_bool).unwrap_or(false),
            ..first
        });
    }
    comments.sort_by(|a, b| b.at.cmp(&a.at).then(a.id.cmp(&b.id)));

    let list: Vec<Value> = serde_json::from_str(files).unwrap_or_default();
    let files: Vec<PrFile> = list.iter().map(file_of).collect();
    Ok(PrDetail {
        body: pr.get("body").and_then(Value::as_str).unwrap_or_default().to_string(),
        body_html: pr.get("bodyHTML").and_then(Value::as_str).unwrap_or_default().to_string(),
        mergeable: pr.get("mergeable").and_then(Value::as_str).map(String::from),
        commits: pr.pointer("/commits/totalCount").and_then(Value::as_u64).unwrap_or(0),
        reviews: latest,
        requested,
        comments,
        more_files: files.len() >= 100,
        files,
    })
}

/// A changed file as REST lists it: a PR's files (`pulls/<n>/files`) and a comparison's
/// (`compare/<a>...<b>`) alike.
fn file_of(f: &Value) -> PrFile {
    PrFile {
        path: f.get("filename").and_then(Value::as_str).unwrap_or_default().to_string(),
        status: f.get("status").and_then(Value::as_str).unwrap_or("modified").to_string(),
        additions: f.get("additions").and_then(Value::as_u64).unwrap_or(0),
        deletions: f.get("deletions").and_then(Value::as_u64).unwrap_or(0),
        patch: f.get("patch").and_then(Value::as_str).map(String::from),
        previous: f.get("previous_filename").and_then(Value::as_str).map(String::from),
    }
}

/// What a conversation about a PR reads of it (side.rs `ask_pr`), which may run little or
/// nothing of `gh` to ask with, and an automatic review too (autoreview.rs): what it is, its description, reviews
/// and comments as Markdown (`reading_md`), and its whole diff as `gh pr diff` gives it, with the
/// detail they were made from. `detail`'s requests and the diff go in parallel. A diff GitHub
/// won't give whole (it refuses very large ones) is made of the files' own diffs, which leave out
/// the largest files, and the Markdown says so.
pub fn for_reading(pr: &crate::model::PrItem) -> Result<(String, String, PrDetail)> {
    let (detail, diff) = std::thread::scope(|scope| {
        let diff = scope.spawn(|| pr_diff(&pr.repo_slug, pr.number));
        (detail(&pr.repo_slug, pr.number), diff.join())
    });
    let d = detail?;
    let (diff, whole) = match diff {
        Ok(Ok(diff)) => (diff, true),
        _ => (d.files.iter().filter_map(|f| f.patch.as_ref().map(|p| format!("diff --git a/{0} b/{0}\n{p}\n", f.path))).collect::<String>(), false),
    };
    Ok((reading_md(pr, &d, whole), diff, d))
}

/// What changed on a PR's branch from commit `since` to `head`, as a diff of each file GitHub
/// shows a diff for (REST, no GraphQL points). None when `head` doesn't follow from `since`: the
/// branch was rebased or force-pushed, so a diff between them would hold the base's changes too.
pub fn changes_since(slug: &str, since: &str, head: &str) -> Result<Option<String>> {
    let out = procs::run("gh", &["api", &format!("repos/{slug}/compare/{since}...{head}")], None, Duration::from_secs(60)).map_err(|e| anyhow!("GitHub: {e}"))?;
    changes_of(&out)
}

/// `changes_since` from GitHub's answer.
fn changes_of(out: &str) -> Result<Option<String>> {
    let v: Value = serde_json::from_str(out)?;
    if v.get("status").and_then(Value::as_str) != Some("ahead") {
        return Ok(None);
    }
    let mut diff = String::new();
    for f in v.get("files").and_then(Value::as_array).into_iter().flatten() {
        let path = f.get("filename").and_then(Value::as_str).unwrap_or("?");
        match f.get("patch").and_then(Value::as_str) {
            Some(p) => diff += &format!("diff --git a/{path} b/{path}\n{p}\n"),
            None => diff += &format!("diff --git a/{path} b/{path}\n(GitHub shows no diff for this file: it's binary, too big, or only renamed.)\n"),
        }
    }
    Ok(Some(diff))
}

/// What changed on a PR's branch from commit `from` to `to`, for its Changes tab since the review
/// you last gave it: the files with their diffs, as `detail` has a PR's, and how many commits came
/// after `from`.
#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Since {
    /// `to` follows from `from`. It doesn't once the branch was rebased or force-pushed, which
    /// leaves nothing to compare: the files would hold the base's changes too, so none are given.
    pub follows: bool,
    pub commits: u64,
    pub files: Vec<PrFile>,
    /// A comparison gives its first 300 files.
    pub more_files: bool,
}

/// `Since` from GitHub's comparison (REST, no GraphQL points). A page of one commit is asked for:
/// the files and the count of commits come whole on the first page all the same (checked
/// 2026-10-20: 105 files and 74 commits, with one commit listed).
pub fn since(slug: &str, from: &str, to: &str) -> Result<Since> {
    let out = procs::run("gh", &["api", &format!("repos/{slug}/compare/{from}...{to}?per_page=1")], None, Duration::from_secs(60)).map_err(|e| anyhow!("GitHub: {e}"))?;
    since_of(&out)
}

/// `since` from GitHub's answer: `ahead` where `to` follows from `from`, `identical` where they're
/// one commit; `behind` and `diverged` where it doesn't.
fn since_of(out: &str) -> Result<Since> {
    let v: Value = serde_json::from_str(out)?;
    if !matches!(v.get("status").and_then(Value::as_str), Some("ahead" | "identical")) {
        return Ok(Since { follows: false, commits: 0, files: Vec::new(), more_files: false });
    }
    let files: Vec<PrFile> = v.get("files").and_then(Value::as_array).into_iter().flatten().map(file_of).collect();
    let commits = v.get("total_commits").or_else(|| v.get("ahead_by")).and_then(Value::as_u64).unwrap_or(0);
    Ok(Since { follows: true, commits, more_files: files.len() >= 300, files })
}

/// A PR's whole diff as `gh pr diff` gives it (REST, no GraphQL points).
pub fn pr_diff(slug: &str, number: u64) -> Result<String> {
    procs::run("gh", &["pr", "diff", &number.to_string(), "-R", slug], None, Duration::from_secs(60)).map_err(|e| anyhow!("GitHub: {e}"))
}

/// A comment on one line of a PR's code, as a review takes it: the file as the PR's diff names
/// it, and the line's number in the file's new version.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct LineComment {
    pub path: String,
    pub line: u64,
    pub body: String,
}

/// A review of yours on a PR that you haven't submitted. GitHub keeps one at most for each
/// person and PR, and only its author sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingReview {
    pub id: String,
    pub body: String,
    /// The commit it was begun on, which the lines of its comments are numbered by.
    pub commit: Option<String>,
}

const PENDING_QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) { repository(owner: $owner, name: $name) { pullRequest(number: $number) { id reviews(states: PENDING, first: 5) { nodes { id body viewerDidAuthor commit { oid } } } } } }";
/// A review left with no event is left pending: a draft only its author sees.
const ADD_REVIEW: &str = "mutation($pr: ID!, $commit: GitObjectID!, $body: String!, $threads: [DraftPullRequestReviewThread]) { addPullRequestReview(input: {pullRequestId: $pr, commitOID: $commit, body: $body, threads: $threads}) { pullRequestReview { id state } } }";
const ADD_THREAD: &str = "mutation($review: ID!, $path: String!, $line: Int!, $body: String!) { addPullRequestReviewThread(input: {pullRequestReviewId: $review, path: $path, line: $line, side: RIGHT, body: $body}) { thread { id } } }";
const EDIT_REVIEW: &str = "mutation($review: ID!, $body: String!) { updatePullRequestReview(input: {pullRequestReviewId: $review, body: $body}) { pullRequestReview { id } } }";

/// A GraphQL request through `gh`, with its variables as JSON on stdin: a list of objects, as a
/// review's comments are, can't be given with `-f`.
fn graphql(query: &str, variables: Value) -> Result<String> {
    let input = serde_json::json!({ "query": query, "variables": variables }).to_string();
    procs::run_stdin("gh", &["api", "graphql", "--input", "-"], &input, Duration::from_secs(60)).map_err(|e| anyhow!("GitHub: {e}"))
}

/// A PR's node id, and your review of it that you haven't submitted, if you have one.
pub fn pending_review(slug: &str, number: u64) -> Result<(String, Option<PendingReview>)> {
    let (owner, name) = slug.split_once('/').ok_or_else(|| anyhow!("bad repo {slug}"))?;
    pending_of(&graphql(PENDING_QUERY, serde_json::json!({ "owner": owner, "name": name, "number": number }))?)
}

/// `pending_review` from GitHub's answer.
fn pending_of(out: &str) -> Result<(String, Option<PendingReview>)> {
    let v: Value = serde_json::from_str(out)?;
    let pr = v.pointer("/data/repository/pullRequest").ok_or_else(|| anyhow!("GitHub didn't return the PR"))?;
    let id = pr.get("id").and_then(Value::as_str).ok_or_else(|| anyhow!("GitHub didn't say the PR's id"))?;
    let pending = pr.pointer("/reviews/nodes").and_then(Value::as_array).into_iter().flatten().find(|r| r.get("viewerDidAuthor").and_then(Value::as_bool) == Some(true)).and_then(|r| {
        Some(PendingReview { id: r.get("id")?.as_str()?.to_string(), body: r.get("body").and_then(Value::as_str).unwrap_or_default().to_string(), commit: r.pointer("/commit/oid").and_then(Value::as_str).map(String::from) })
    });
    Ok((id.to_string(), pending))
}

/// The variables `draft_review` sends.
fn draft_vars(pr: &str, head: &str, body: &str, comments: &[LineComment]) -> Value {
    let threads: Vec<Value> = comments.iter().map(|c| serde_json::json!({ "path": c.path, "line": c.line, "side": "RIGHT", "body": c.body })).collect();
    serde_json::json!({ "pr": pr, "commit": head, "body": body, "threads": threads })
}

/// Begins a review of yours on the PR whose node id is `pr`, at commit `head`, and leaves it a
/// draft: `body`, with each comment on its line. One request, so it's all there or none of it.
pub fn draft_review(pr: &str, head: &str, body: &str, comments: &[LineComment]) -> Result<()> {
    graphql(ADD_REVIEW, draft_vars(pr, head, body, comments)).map(|_| ())
}

/// Adds comments to a draft review of yours, each on its line, then gives it `body`.
pub fn add_to_draft(review: &str, body: &str, comments: &[LineComment]) -> Result<()> {
    for c in comments {
        graphql(ADD_THREAD, serde_json::json!({ "review": review, "path": c.path, "line": c.line, "body": c.body }))?;
    }
    graphql(EDIT_REVIEW, serde_json::json!({ "review": review, "body": body })).map(|_| ())
}

/// How the hidden mark that names the PR and commit an agent's review was of begins
/// (`autoreview::marker`). GitHub doesn't show it; Codealong keeps it through edits.
pub const REVIEW_MARK: &str = "<!-- codealong-review ";

/// A review's text without Codealong's hidden marks, and the marks.
fn unmarked(body: &str) -> (String, Vec<String>) {
    let (marks, text): (Vec<&str>, Vec<&str>) = body.lines().partition(|l| l.trim_start().starts_with(REVIEW_MARK) && l.trim_end().ends_with("-->"));
    (text.join("\n").trim_end().to_string(), marks.into_iter().map(|m| m.trim().to_string()).collect())
}

/// Your draft review of a PR as GitHub has it, for the PR's Review tab to show, trim and submit:
/// its text, without Codealong's hidden marks, and its comments on lines.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "GhDraft"))]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub id: String,
    pub body: String,
    /// The commit it was begun on, which its comments' lines are numbered by.
    pub commit: Option<String>,
    pub url: Option<String>,
    pub comments: Vec<DraftComment>,
    /// How many comments it has, of which `comments` are the first hundred (`DRAFT_QUERY`).
    pub count: usize,
    /// Its text whole, marks and all, which submitting it with words of yours goes after.
    #[serde(skip)]
    pub whole: String,
}

impl Draft {
    /// The draft as another device reads it (codealong-peer's `pr::Draft`).
    pub fn for_devices(&self) -> codealong_peer::pr::Draft {
        use codealong_peer::pr;
        pr::Draft {
            body: self.body.clone(),
            url: self.url.clone(),
            comments: self.comments.iter().map(|c| pr::DraftComment { path: c.path.clone(), line: c.line, outdated: c.outdated, body: c.body.clone() }).collect(),
            count: self.count as u64,
            stamp: self.stamp(),
        }
    }

    /// The draft as it is now, in a word: which draft it is, its whole text and every comment
    /// read, so an edit that leaves as many comments as before changes it too. Only comments
    /// past the first hundred (`DRAFT_QUERY`) can change without changing it.
    pub fn stamp(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        let mut put = |s: &str| {
            h.update((s.len() as u64).to_le_bytes());
            h.update(s.as_bytes());
        };
        put(&self.id);
        put(&self.whole);
        put(&self.count.to_string());
        for c in &self.comments {
            put(&c.id);
            put(&c.path);
            put(&c.line.map(|l| l.to_string()).unwrap_or_default());
            put(&c.body);
        }
        h.finalize().iter().take(12).map(|b| format!("{b:02x}")).collect()
    }
}

/// A comment of your draft review.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "GhDraftComment"))]
#[serde(rename_all = "camelCase")]
pub struct DraftComment {
    pub id: String,
    pub path: String,
    /// Its line in the file's new version; none for one on the file as a whole.
    pub line: Option<u64>,
    /// The PR's changes since have moved or changed its line.
    pub outdated: bool,
    pub body: String,
}

/// The review you last submitted, when it held an agent's review (its mark): it was submitted.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "GhSubmitted"))]
#[serde(rename_all = "camelCase")]
pub struct Submitted {
    /// GitHub's word: `APPROVED`, `COMMENTED`, `CHANGES_REQUESTED`.
    pub state: String,
    pub at: Option<i64>,
    pub url: Option<String>,
}

/// Your review of a PR on GitHub: the draft you haven't submitted, and the agent's you did.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct YourReview {
    pub draft: Option<Draft>,
    pub submitted: Option<Submitted>,
}

/// Reads the first hundred comments of a draft: GitHub keeps the rest, and submits them too.
const DRAFT_QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) { repository(owner: $owner, name: $name) { pullRequest(number: $number) { viewerLatestReview { state body submittedAt url } reviews(states: PENDING, first: 5) { nodes { id body viewerDidAuthor url commit { oid } comments(first: 100) { totalCount nodes { id path line outdated body } } } } } } }";
const SUBMIT_REVIEW: &str = "mutation($review: ID!, $event: PullRequestReviewEvent!, $body: String) { submitPullRequestReview(input: {pullRequestReviewId: $review, event: $event, body: $body}) { pullRequestReview { id state } } }";
const EDIT_COMMENT: &str = "mutation($id: ID!, $body: String!) { updatePullRequestReviewComment(input: {pullRequestReviewCommentId: $id, body: $body}) { pullRequestReviewComment { id } } }";
const DROP_COMMENT: &str = "mutation($id: ID!) { deletePullRequestReviewComment(input: {id: $id}) { pullRequestReview { id } } }";

/// Your review of PR `number` on GitHub (one query, a point).
pub fn your_review(slug: &str, number: u64) -> Result<YourReview> {
    let (owner, name) = slug.split_once('/').ok_or_else(|| anyhow!("bad repo {slug}"))?;
    your_review_of(&graphql(DRAFT_QUERY, serde_json::json!({ "owner": owner, "name": name, "number": number }))?)
}

/// `your_review` from GitHub's answer.
fn your_review_of(out: &str) -> Result<YourReview> {
    let v: Value = serde_json::from_str(out)?;
    let pr = v.pointer("/data/repository/pullRequest").filter(|p| !p.is_null()).ok_or_else(|| anyhow!("GitHub didn't return the PR"))?;
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(String::from);
    let draft = pr.pointer("/reviews/nodes").and_then(Value::as_array).into_iter().flatten().find(|r| r.get("viewerDidAuthor").and_then(Value::as_bool) == Some(true)).and_then(|r| {
        let whole = s(r, "body").unwrap_or_default();
        let comments: Vec<DraftComment> = r
            .pointer("/comments/nodes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|c| Some(DraftComment { id: s(c, "id")?, path: s(c, "path")?, line: c.get("line").and_then(Value::as_u64), outdated: c.get("outdated").and_then(Value::as_bool).unwrap_or(false), body: s(c, "body").unwrap_or_default() }))
            .collect();
        let count = r.pointer("/comments/totalCount").and_then(Value::as_u64).map_or(comments.len(), |n| n as usize);
        Some(Draft { id: s(r, "id")?, body: unmarked(&whole).0, commit: r.pointer("/commit/oid").and_then(Value::as_str).map(String::from), url: s(r, "url"), comments, count, whole })
    });
    let submitted = pr.get("viewerLatestReview").filter(|r| s(r, "body").is_some_and(|b| b.contains(REVIEW_MARK))).and_then(|r| Some(Submitted { state: s(r, "state")?, at: r.get("submittedAt").and_then(Value::as_str).and_then(parse_rfc3339_ms), url: s(r, "url") }));
    Ok(YourReview { draft, submitted })
}

/// Gives your draft review of PR `number` the text `text`, keeping Codealong's hidden marks.
pub fn edit_draft(slug: &str, number: u64, text: &str) -> Result<()> {
    let draft = your_review(slug, number)?.draft.ok_or_else(|| anyhow!("You have no draft review of #{number} on GitHub any more."))?;
    let marks = unmarked(&draft.whole).1;
    let body = [text.trim().to_string(), marks.join("\n")].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
    graphql(EDIT_REVIEW, serde_json::json!({ "review": draft.id, "body": body })).map(|_| ())
}

/// Gives a comment of your draft review the text `body`.
pub fn edit_draft_comment(id: &str, body: &str) -> Result<()> {
    if body.trim().is_empty() {
        return Err(anyhow!("A comment needs text: remove it instead."));
    }
    graphql(EDIT_COMMENT, serde_json::json!({ "id": id, "body": body.trim() })).map(|_| ())
}

/// Takes a comment out of your draft review.
pub fn drop_draft_comment(id: &str) -> Result<()> {
    graphql(DROP_COMMENT, serde_json::json!({ "id": id })).map(|_| ())
}

/// What submitting a draft review is told its text is: what you wrote, then the draft's own
/// text, which goes alone when you wrote nothing. Given always, so whether GitHub would keep the
/// draft's text without one doesn't matter; none when there's nothing at all.
fn submit_body(written: &str, draft: &str) -> Option<String> {
    let (written, draft) = (written.trim(), draft.trim());
    match (written.is_empty(), draft.is_empty()) {
        (true, true) => None,
        (true, false) => Some(draft.to_string()),
        (false, true) => Some(written.to_string()),
        (false, false) => Some(format!("{written}\n\n---\n\n{draft}")),
    }
}

/// Posts `body` as a comment on PR `number`'s conversation, as you, through `gh`; its link.
pub fn comment(slug: &str, number: u64, body: &str) -> Result<String> {
    let input = serde_json::json!({ "body": body }).to_string();
    let out = procs::run_stdin("gh", &["api", "--method", "POST", &format!("repos/{slug}/issues/{number}/comments"), "--input", "-", "--jq", ".html_url"], &input, Duration::from_secs(30))
        .map_err(|e| anyhow!("Couldn't comment on #{number}: {e}"))?;
    Ok(out.trim().to_string())
}

/// Asks `reviewer` to review PR `number` again, as you, as GitHub's Re-request review does: REST
/// `POST pulls/<n>/requested_reviewers`, which costs no GraphQL points and lists them among the
/// PR's review requests again, so their review search finds it.
pub fn request_review(slug: &str, number: u64, reviewer: &str) -> Result<()> {
    let input = serde_json::json!({ "reviewers": [reviewer] }).to_string();
    procs::run_stdin("gh", &["api", "--method", "POST", &format!("repos/{slug}/pulls/{number}/requested_reviewers"), "--input", "-", "--silent"], &input, Duration::from_secs(30))
        .map(|_| ())
        .map_err(|e| anyhow!("Couldn't ask {reviewer} to review #{number} again: {e}"))
}

/// A PR as Markdown, for a conversation about it to read (`for_reading`). `whole`: its diff is
/// all there, not only the files GitHub showed a diff for.
pub fn reading_md(pr: &crate::model::PrItem, d: &PrDetail, whole: bool) -> String {
    let mut md = format!("# #{} {}\n\n{} · by {} · {} into {} · {}\n", pr.number, pr.title, pr.repo_slug, pr.author.as_deref().unwrap_or("someone"), pr.head, pr.base.as_deref().unwrap_or("its base"), pr.url);
    md += &format!("\n## Description\n\n{}\n", if d.body.trim().is_empty() { "None." } else { d.body.trim() });
    if !d.reviews.is_empty() || !d.requested.is_empty() {
        md += "\n## Reviews\n\n";
        for r in &d.reviews {
            md += &format!("- {}: {}\n", r.author, r.state.to_lowercase().replace('_', " "));
        }
        for who in &d.requested {
            md += &format!("- {who}: review requested\n");
        }
    }
    if !d.comments.is_empty() {
        md += "\n## Comments, newest first\n";
        for c in &d.comments {
            let on = c.path.as_ref().map(|p| format!(" on `{p}`")).unwrap_or_default();
            let resolved = if c.resolved { " (resolved)" } else { "" };
            md += &format!("\n### {}{on}{resolved}\n\n{}\n", c.author, c.body.trim());
        }
    }
    md += &format!("\n## Files changed ({})\n\n", pr.changed_files);
    for f in &d.files {
        md += &format!("- {} `{}` +{} −{}\n", f.status, f.path, f.additions, f.deletions);
    }
    if d.more_files {
        md += "- …and more, which GitHub lists past the first hundred.\n";
    }
    if !whole {
        md += "\nGitHub wouldn't give the whole diff, so pr.diff has only the files above that GitHub showed a diff for.\n";
    }
    md
}

/// What a review of a PR says: approved, a comment, or changes asked for. A comment or a request
/// for changes needs something written; an approval's text is optional.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    Approve,
    Comment,
    RequestChanges,
}

/// A verdict as other devices are told it (codealong-peer's `pr::Verdict`), and back.
impl From<Verdict> for codealong_peer::pr::Verdict {
    fn from(v: Verdict) -> Self {
        match v {
            Verdict::Approve => codealong_peer::pr::Verdict::Approve,
            Verdict::Comment => codealong_peer::pr::Verdict::Comment,
            Verdict::RequestChanges => codealong_peer::pr::Verdict::RequestChanges,
        }
    }
}

impl From<codealong_peer::pr::Verdict> for Verdict {
    fn from(v: codealong_peer::pr::Verdict) -> Self {
        match v {
            codealong_peer::pr::Verdict::Approve => Verdict::Approve,
            codealong_peer::pr::Verdict::Comment => Verdict::Comment,
            codealong_peer::pr::Verdict::RequestChanges => Verdict::RequestChanges,
        }
    }
}

impl Verdict {
    /// `gh pr review`'s flag for it.
    fn flag(self) -> &'static str {
        match self {
            Verdict::Approve => "--approve",
            Verdict::Comment => "--comment",
            Verdict::RequestChanges => "--request-changes",
        }
    }

    /// What was done, for a message: "approve" in "Couldn't approve #12".
    pub fn verb(self) -> &'static str {
        match self {
            Verdict::Approve => "approve",
            Verdict::Comment => "comment on",
            Verdict::RequestChanges => "request changes on",
        }
    }

    /// GraphQL's `PullRequestReviewEvent` for it.
    fn event(self) -> &'static str {
        match self {
            Verdict::Approve => "APPROVE",
            Verdict::Comment => "COMMENT",
            Verdict::RequestChanges => "REQUEST_CHANGES",
        }
    }
}

/// What a review did: submitted your draft review, with this many comments, or a review of its
/// own. `commit` is the draft's, which the review is of: it can be older than the PR's head, where
/// a review of its own is of the head.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "GhReviewed"))]
#[serde(rename_all = "camelCase")]
pub struct Reviewed {
    pub draft: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub commit: Option<String>,
}

/// The arguments `gh pr review` is given for a verdict with its text, as `review` runs it.
pub fn review_args(number: u64, verdict: Verdict, body: &str, slug: &str) -> Result<Vec<String>> {
    let body = body.trim();
    if body.is_empty() && verdict != Verdict::Approve {
        return Err(anyhow!("Write what to say first: a {} needs text.", if verdict == Verdict::Comment { "comment" } else { "request for changes" }));
    }
    let mut args: Vec<String> = vec!["pr".into(), "review".into(), number.to_string(), verdict.flag().into(), "-R".into(), slug.into()];
    if !body.is_empty() {
        args.push("--body".into());
        args.push(body.into());
    }
    Ok(args)
}

/// Reviews a PR as you: approves it, comments on it or asks for changes, with what you wrote as
/// the review's text. With a draft review of yours on it (an agent's, or one you began on
/// GitHub), that's what's submitted, its comments and all, as GitHub's own Finish your review
/// does, rather than a review beside it that would leave the draft behind: what you wrote goes
/// before the draft's text, and nothing written keeps it as it is. Without one it's `gh pr
/// review`, and so it is when your draft can't be looked for.
pub fn review(slug: &str, number: u64, verdict: Verdict, body: &str) -> Result<Reviewed> {
    review_with(slug, number, verdict, body, your_review(slug, number).ok().and_then(|y| y.draft).as_ref())
}

/// `review` with your draft already looked for (`draft`, none for none found): submitted as it
/// was read, so what's checked before is what goes, without a second look that could find
/// another.
pub fn review_with(slug: &str, number: u64, verdict: Verdict, body: &str, draft: Option<&Draft>) -> Result<Reviewed> {
    let failed = |e: anyhow::Error| anyhow!("Couldn't {} #{number}: {e:#}", verdict.verb());
    if let Some(draft) = draft {
        if verdict != Verdict::Approve && body.trim().is_empty() && draft.body.trim().is_empty() && draft.count == 0 {
            return Err(anyhow!("Write what to say first: your draft review of #{number} has nothing in it."));
        }
        let mut sent = serde_json::json!({ "review": draft.id, "event": verdict.event() });
        if let Some(text) = submit_body(body, &draft.whole) {
            sent["body"] = text.into();
        }
        graphql(SUBMIT_REVIEW, sent).map_err(failed)?;
        return Ok(Reviewed { draft: Some(draft.count), commit: draft.commit.clone() });
    }
    let args = review_args(number, verdict, body, slug)?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    procs::run("gh", &args, None, Duration::from_secs(30)).map_err(|e| anyhow!("Couldn't {} #{number}: {e}", verdict.verb()))?;
    Ok(Reviewed::default())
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
        assert_eq!(last_review_of(&approved), Some(LastReview { state: LastReviewState::Approved, commit: Some("abc1234".into()), at: parse_rfc3339_ms("2026-10-12T09:30:00Z") }));
        let dismissed = pr(r#"{"state":"DISMISSED","submittedAt":"2026-10-11T08:00:00Z","commit":null}"#);
        assert_eq!(last_review_of(&dismissed).map(|r| (r.state, r.commit)), Some((LastReviewState::Dismissed, None)));
        // None before any review of yours, and a draft isn't one.
        assert_eq!(last_review_of(&pr("null")), None);
        assert_eq!(last_review_of(&pr(r#"{"state":"PENDING","submittedAt":null,"commit":{"oid":"abc1234"}}"#)), None);
        assert!(PR_FIELDS.contains("viewerLatestReview { state submittedAt commit { oid } }"), "{PR_FIELDS}");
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
                let asked = input["query"] == DRAFT_QUERY;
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
        procs::stand_in::set(Some(Box::new(move |_, _, input, _| {
            let input: Value = serde_json::from_str(input.unwrap()).unwrap();
            let asked = input["query"] == DRAFT_QUERY;
            kept.lock().unwrap().push(input);
            Ok(if asked { draft_answer(true, "null") } else { "{}".into() })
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
        assert_eq!(said("gh gh: API rate limit exceeded for user ID 1."), Failure::RateLimited { resets: None });
        assert_eq!(
            Failure::RateLimited { resets: Some(1) }.to_string(),
            "GitHub: your account's rate limit is used up, so PRs wait until it resets. `gh` and your agents draw on the same limit."
        );
        assert_eq!(said("gh timed out after 30s"), Failure::Other("GitHub: couldn't load PRs for a/b".into()));
        assert_eq!(said("gh timed out after 30s").to_string(), "GitHub: couldn't load PRs for a/b");
        // Sign-in is looked at before the rate limit, as it was.
        assert_eq!(said("gh HTTP 401: rate limit"), Failure::SignedOut);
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
        let (points, body) = answer_parts(out);
        assert_eq!(points, Some(Points { left: 4944, resets: 1_790_898_270_000 }));
        assert_eq!(body, "{\"data\":{}}");
        // A refusal has them too, and says when the hour ends.
        let (points, body) = answer_parts("HTTP/2.0 200 OK\nx-ratelimit-remaining: 0\nx-ratelimit-reset: 1790898270\n\n{\"errors\":[]}");
        assert_eq!((points.map(|p| p.left), body), (Some(0), "{\"errors\":[]}"));
        // Without headers (gh couldn't reach GitHub, or printed only an error), all of it is the body.
        assert_eq!(answer_parts("{\"data\":{}}"), (None, "{\"data\":{}}"));
        assert_eq!(answer_parts(""), (None, ""));
        assert_eq!(answer_parts("HTTP/2.0 502 Bad Gateway\r\n\r\n").0, None);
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
            assert_eq!(crate::os::files::mode_of(&std::fs::metadata(saved_path(&dir, &slugs[0])).unwrap()) & 0o777, 0o600);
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
        let pr: crate::model::PrItem = serde_json::from_value(serde_json::json!({
            "key": "o/r#7", "repoSlug": "o/r", "repo": "r", "project": "P", "number": 7, "title": "Add teams", "url": "https://github.com/o/r/pull/7",
            "state": "open", "author": "ken", "mine": false, "reviewRequested": true, "head": "feat", "base": "main",
            "checks": {"passed": 0, "failed": 0, "pending": 0, "skipped": 0, "failing": []}, "merge": "unknown",
            "additions": 3, "deletions": 1, "changedFiles": 1, "createdAt": 0, "updatedAt": 0, "mergedAt": null, "closedAt": null, "lanes": [], "sessions": []
        }))
        .unwrap();
        let md = reading_md(&pr, &d, true);
        assert_eq!(
            md,
            "# #7 Add teams\n\no/r · by ken · feat into main · https://github.com/o/r/pull/7\n\n## Description\n\nAdds **teams**.\n\n## Reviews\n\n- ana: changes requested\n- gwen: review requested\n\n## Comments, newest first\n\n### ana\n\nPlease add a test.\n\n### ana on `src/a.ts` (resolved)\n\nWhy this?\n\n## Files changed (1)\n\n- modified `src/a.ts` +3 −1\n"
        );
        assert!(reading_md(&pr, &d, false).ends_with("pr.diff has only the files above that GitHub showed a diff for.\n"));
    }

    #[test]
    fn authored_by_reads_trailers_and_generated_with_lines() {
        assert_eq!(authored_by("Fix bug\n\nCo-Authored-By: Claude Opus 4.6 <noreply@anthropic.com>"), Some(Harness::Claude));
        assert_eq!(authored_by("Fix bug\n\nCo-authored-by: Codex <codex@openai.com>"), Some(Harness::Codex));
        assert_eq!(authored_by("Fix bug\n\nCo-Authored-By: Cursor <cursoragent@cursor.com>"), Some(Harness::Cursor));
        assert_eq!(authored_by("Fix bug\n\nCo-Authored-By: Antigravity <noreply@google.com>"), Some(Harness::Antigravity));
        assert_eq!(authored_by("Fix bug\n\nCo-Authored-By: OpenCode <noreply@opencode.ai>"), Some(Harness::Opencode));
        assert_eq!(authored_by("Summary\n\n🤖 Generated with [Claude Code](https://claude.com/claude-code)"), Some(Harness::Claude));
        assert_eq!(authored_by("Summary\n\nGenerated with Codex"), Some(Harness::Codex));
        assert_eq!(authored_by("Fix Claude's handling of Codex sessions\n\nCo-Authored-By: Gwen <gwen@example.com>"), None);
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
