//! GitHub PR reviews, pending drafts, inline comments, and review requests.

use super::*;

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
pub(super) const ADD_REVIEW: &str = "mutation($pr: ID!, $commit: GitObjectID!, $body: String!, $threads: [DraftPullRequestReviewThread]) { addPullRequestReview(input: {pullRequestId: $pr, commitOID: $commit, body: $body, threads: $threads}) { pullRequestReview { id state } } }";
const ADD_THREAD: &str = "mutation($review: ID!, $path: String!, $line: Int!, $body: String!) { addPullRequestReviewThread(input: {pullRequestReviewId: $review, path: $path, line: $line, side: RIGHT, body: $body}) { thread { id } } }";
pub(super) const EDIT_REVIEW: &str = "mutation($review: ID!, $body: String!) { updatePullRequestReview(input: {pullRequestReviewId: $review, body: $body}) { pullRequestReview { id } } }";

/// A GraphQL request through `gh`, with its variables as JSON on stdin: a list of objects, as a
/// review's comments are, can't be given with `-f`.
pub(super) fn graphql(query: &str, variables: Value) -> Result<String> {
    let input = serde_json::json!({ "query": query, "variables": variables }).to_string();
    procs::run_stdin("gh", &["api", "graphql", "--input", "-"], &input, Duration::from_secs(60)).map_err(|e| anyhow!("GitHub: {e}"))
}

/// A PR's node id, and your review of it that you haven't submitted, if you have one.
pub fn pending_review(slug: &str, number: u64) -> Result<(String, Option<PendingReview>)> {
    let (owner, name) = slug.split_once('/').ok_or_else(|| anyhow!("bad repo {slug}"))?;
    pending_of(&graphql(PENDING_QUERY, serde_json::json!({ "owner": owner, "name": name, "number": number }))?)
}

/// `pending_review` from GitHub's answer.
pub(super) fn pending_of(out: &str) -> Result<(String, Option<PendingReview>)> {
    let v: Value = serde_json::from_str(out)?;
    let pr = v.pointer("/data/repository/pullRequest").ok_or_else(|| anyhow!("GitHub didn't return the PR"))?;
    let id = pr.get("id").and_then(Value::as_str).ok_or_else(|| anyhow!("GitHub didn't say the PR's id"))?;
    let pending = pr.pointer("/reviews/nodes").and_then(Value::as_array).into_iter().flatten().find(|r| r.get("viewerDidAuthor").and_then(Value::as_bool) == Some(true)).and_then(|r| {
        Some(PendingReview { id: r.get("id")?.as_str()?.to_string(), body: r.get("body").and_then(Value::as_str).unwrap_or_default().to_string(), commit: r.pointer("/commit/oid").and_then(Value::as_str).map(String::from) })
    });
    Ok((id.to_string(), pending))
}

/// The variables `draft_review` sends.
pub(super) fn draft_vars(pr: &str, head: &str, body: &str, comments: &[LineComment]) -> Value {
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
pub(super) fn unmarked(body: &str) -> (String, Vec<String>) {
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
pub(super) const DRAFT_QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) { repository(owner: $owner, name: $name) { pullRequest(number: $number) { viewerLatestReview { state body submittedAt url } reviews(states: PENDING, first: 5) { nodes { id body viewerDidAuthor url commit { oid } comments(first: 100) { totalCount nodes { id path line outdated body } } } } } } }";
pub(super) const SUBMIT_REVIEW: &str = "mutation($review: ID!, $event: PullRequestReviewEvent!, $body: String) { submitPullRequestReview(input: {pullRequestReviewId: $review, event: $event, body: $body}) { pullRequestReview { id state } } }";
const EDIT_COMMENT: &str = "mutation($id: ID!, $body: String!) { updatePullRequestReviewComment(input: {pullRequestReviewCommentId: $id, body: $body}) { pullRequestReviewComment { id } } }";
const DROP_COMMENT: &str = "mutation($id: ID!) { deletePullRequestReviewComment(input: {id: $id}) { pullRequestReview { id } } }";

/// Your review of PR `number` on GitHub (one query, a point).
pub fn your_review(slug: &str, number: u64) -> Result<YourReview> {
    let (owner, name) = slug.split_once('/').ok_or_else(|| anyhow!("bad repo {slug}"))?;
    your_review_of(&graphql(DRAFT_QUERY, serde_json::json!({ "owner": owner, "name": name, "number": number }))?)
}

/// `your_review` from GitHub's answer.
pub(super) fn your_review_of(out: &str) -> Result<YourReview> {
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
pub(super) fn submit_body(written: &str, draft: &str) -> Option<String> {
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

