//! Single-PR detail, diffs, compare-since, and Markdown rendering for reading.

use super::*;
use std::collections::HashSet;

// ---- One PR, for its detail panel ----

pub(super) const DETAIL_QUERY: &str = r#"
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
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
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
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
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
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub line: Option<u64>,
    /// A thread on the code on the file as it was before the PR (`diffSide: LEFT`): on a line it
    /// removes, or one beside them, numbered as the file was.
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub before: bool,
    /// A thread on the code whose line the PR's changes since moved or changed.
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub outdated: bool,
    /// A thread on the code: how many replies follow its first comment.
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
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
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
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
    /// Comments with something written in them, newest first (absent on older engines).
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub comments: Vec<PrComment>,
    pub files: Vec<PrFile>,
    /// More files than the first page holds.
    pub more_files: bool,
}

impl PrDetail {
    /// The detail as another device reads it (codealong-peer's `pr::Detail`): the description
    /// as written, in Markdown, which a phone draws itself, in place of GitHub's HTML.
    pub fn for_devices(self) -> codealong_peer_types::pr::Detail {
        use codealong_peer_types::pr;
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
    let (graph, files) = std::thread::scope(|scope| {
        let graph = scope.spawn(|| crate::query_pr(DETAIL_QUERY, slug, number, Duration::from_secs(30)));
        let files = scope.spawn(|| crate::rest(&[&format!("repos/{slug}/pulls/{number}/files?per_page=100")], crate::is_json, Duration::from_secs(30)));
        (graph.join(), files.join())
    });
    let graph = graph.map_err(|_| anyhow!("GitHub request failed"))??;
    let files = files.map_err(|_| anyhow!("GitHub request failed"))?.map_err(crate::gh_failed)?;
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
pub(super) fn file_of(f: &Value) -> PrFile {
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
/// detail they were made from. Inline discussion is read in full through REST: the panel's
/// GraphQL query keeps only each thread's first comment and reply count. These requests and the
/// diff go in parallel. A diff GitHub
/// won't give whole (it refuses very large ones) is made of the files' own diffs, which leave out
/// the largest files, and the Markdown says so.
pub fn for_reading(pr: &codealong_model::PrItem) -> Result<(String, String, PrDetail)> {
    let (detail, diff, inline) = std::thread::scope(|scope| {
        let diff = scope.spawn(|| pr_diff(&pr.repo_slug, pr.number));
        let inline = scope.spawn(|| inline_discussion(&pr.repo_slug, pr.number));
        (detail(&pr.repo_slug, pr.number), diff.join(), inline.join())
    });
    let d = detail?;
    // An unread page must fail the review, not mark an author's missing reply as considered.
    let inline = inline.map_err(|_| anyhow!("GitHub inline discussion request failed"))??;
    let (diff, whole) = diff_to_read(diff.ok().and_then(Result::ok), &d.files);
    Ok((reading_md(pr, &d, whole, &inline), diff, d))
}

/// A PR's diff, and whether it's the whole of it: one made of the `files`' own diffs isn't. An
/// empty one of a PR that changes files never came.
pub(super) fn diff_to_read(diff: Option<String>, files: &[PrFile]) -> (String, bool) {
    match diff.filter(|d| !d.trim().is_empty() || files.is_empty()) {
        Some(diff) => (diff, true),
        None => (files.iter().filter_map(|f| f.patch.as_ref().map(|p| format!("diff --git a/{0} b/{0}\n{p}\n", f.path))).collect::<String>(), false),
    }
}

/// A PR's inline discussion, every page of it, as `--slurp` lists them. A page that came back empty
/// leaves a gap in the list, or no pages at all, where a PR nobody commented on has one with nothing
/// in it.
pub(super) fn inline_discussion(slug: &str, number: u64) -> Result<Vec<Vec<Value>>> {
    let pages = |out: &str| serde_json::from_str::<Vec<Vec<serde::de::IgnoredAny>>>(out).is_ok_and(|pages| !pages.is_empty());
    let out = crate::rest(&[&format!("repos/{slug}/pulls/{number}/comments?per_page=100"), "--paginate", "--slurp"], pages, Duration::from_secs(60))
        .map_err(|e| if e.to_string() == crate::DIDNT_ANSWER { e } else { anyhow!("GitHub inline discussion: {e}") })?;
    Ok(serde_json::from_str(&out)?)
}

/// What changed on a PR's branch from commit `since` to `head`, as a diff of each file GitHub
/// shows a diff for (REST, no GraphQL points). None when `head` doesn't follow from `since`: the
/// branch was rebased or force-pushed, so a diff between them would hold the base's changes too.
pub fn changes_since(slug: &str, since: &str, head: &str) -> Result<Option<String>> {
    let out = crate::rest(&[&format!("repos/{slug}/compare/{since}...{head}")], crate::is_json, Duration::from_secs(60)).map_err(crate::gh_failed)?;
    changes_of(&out)
}

/// `changes_since` from GitHub's answer.
pub(super) fn changes_of(out: &str) -> Result<Option<String>> {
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
    let out = crate::rest(&[&format!("repos/{slug}/compare/{from}...{to}?per_page=1")], crate::is_json, Duration::from_secs(60)).map_err(crate::gh_failed)?;
    since_of(&out)
}

/// `since` from GitHub's answer: `ahead` where `to` follows from `from`, `identical` where they're
/// one commit; `behind` and `diverged` where it doesn't.
pub(super) fn since_of(out: &str) -> Result<Since> {
    let v: Value = serde_json::from_str(out)?;
    if !matches!(v.get("status").and_then(Value::as_str), Some("ahead" | "identical")) {
        return Ok(Since { follows: false, commits: 0, files: Vec::new(), more_files: false });
    }
    let files: Vec<PrFile> = v.get("files").and_then(Value::as_array).into_iter().flatten().map(file_of).collect();
    let commits = v.get("total_commits").or_else(|| v.get("ahead_by")).and_then(Value::as_u64).unwrap_or(0);
    Ok(Since { follows: true, commits, more_files: files.len() >= 300, files })
}

/// A PR's whole diff as `gh pr diff` gives it (REST, no GraphQL points). `gh` exits well with an
/// empty one, so that's asked for once more, and believed the second time: a PR can change nothing.
pub fn pr_diff(slug: &str, number: u64) -> Result<String> {
    let number = number.to_string();
    let ask = || procs::run("gh", &["pr", "diff", &number, "-R", slug], None, Duration::from_secs(60));
    crate::read(ask, |diff| if diff.trim().is_empty() { crate::UNSAID } else { "" }).map_err(crate::gh_failed)
}


/// A PR as Markdown, for a conversation about it to read (`for_reading`). `whole`: its diff is
/// all there, not only the files GitHub showed a diff for. `inline` holds every page of REST's
/// review comments, including replies whose submitted review has no summary of its own. Replies
/// stay under their parent finding; threads are ordered by their latest comment.
pub fn reading_md(pr: &codealong_model::PrItem, d: &PrDetail, whole: bool, inline: &[Vec<Value>]) -> String {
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
    let inline: Vec<_> = inline.iter().flatten().collect();
    let ids: HashMap<_, _> = inline.iter().filter_map(|c| Some((c.get("node_id")?.as_str()?, c.get("id")?.as_u64()?))).collect();
    let parents: HashSet<_> = ids.values().copied().collect();
    let mut replies: HashMap<u64, Vec<&Value>> = HashMap::new();
    let at = |c: &Value| c.get("created_at").and_then(Value::as_str).and_then(parse_rfc3339_ms);
    let mut comments: Vec<_> = d.comments.iter().map(|c| (c.at, c.author.as_str(), c.path.as_deref(), c.resolved, c.body.as_str(), ids.get(c.id.as_str()).copied())).collect();
    for c in inline {
        if let Some(parent) = c.get("in_reply_to_id").and_then(Value::as_u64).filter(|id| parents.contains(id)) {
            replies.entry(parent).or_default().push(c);
            continue;
        }
        if d.comments.iter().any(|known| c.get("node_id").and_then(Value::as_str) == Some(known.id.as_str())) { continue; }
        let Some(body) = c.get("body").and_then(Value::as_str).filter(|body| !body.trim().is_empty()) else { continue };
        let author = c.pointer("/user/login").and_then(Value::as_str).unwrap_or("ghost");
        comments.push((at(c), author, c.get("path").and_then(Value::as_str), false, body, c.get("id").and_then(Value::as_u64)));
    }
    for thread in replies.values_mut() { thread.sort_by_key(|c| at(c)); }
    comments.sort_by_key(|(time, _, _, _, _, id)| std::cmp::Reverse((*time).max(id.and_then(|id| replies.get(&id)?.last().and_then(|c| at(c))))));
    if !comments.is_empty() {
        md += "\n## Comments, newest first\n";
        for (_, author, path, resolved, body, id) in comments {
            let on = path.map(|p| format!(" on `{p}`")).unwrap_or_default();
            let resolved = if resolved { " (resolved)" } else { "" };
            md += &format!("\n### {author}{on}{resolved}\n\n{}\n", body.trim());
            for reply in id.and_then(|id| replies.get(&id)).into_iter().flatten() {
                let author = reply.pointer("/user/login").and_then(Value::as_str).unwrap_or("ghost");
                let body = reply.get("body").and_then(Value::as_str).unwrap_or_default();
                md += &format!("\n#### {author} replied\n\n{}\n", body.trim());
            }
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

