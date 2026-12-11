//! Diff line numbering, review prompt construction, and reply/draft formatting.

use super::*;

// ---- What the session is told, and what's posted ----

/// A commit as people read it.
pub(super) fn short(sha: &str) -> &str {
    &sha[..sha.len().min(7)]
}

/// The mark a posted review carries, unseen on GitHub: which PR and commit it's of.
pub fn marker(pr_key_: &str, head: &str) -> String {
    format!("{}{} {head} -->", crate::github::REVIEW_MARK, pr_key(pr_key_))
}

/// What's handed to a review to read, as text refers to kept files (attachments.rs).
pub struct Reading {
    /// The PR as Markdown (`github::reading_md`).
    pub md: String,
    /// Its whole diff.
    pub diff: String,
    /// What changed since the commit its last review was of, where that follows on.
    pub changes: Option<String>,
}

/// How the review's last message is laid out, written to `to`: a summary, then the comments on
/// particular lines in a block Codealong reads (`parse_reply`).
pub(super) fn layout(to: &str) -> String {
    format!("So make that message the review and nothing else, in GitHub Markdown, written to {to}: first a line on what you make of it, then the findings that aren't about particular lines, most serious first. Then put each finding about a particular line in a fenced block tagged `review-comments` holding a JSON array of objects with `path` (the file as the diff names it), `line` (the line's number in the file's new version: the diff's left column) and `body` (the comment, saying what to do about it). Only a line the diff numbers can take a comment. {VERDICT}")
}

/// The line a review ends on, saying what its agent would do with the PR (`verdict_of`).
pub(super) const VERDICT: &str = "Last, on a line of its own, say what you'd do with it: `Verdict: approve` when nothing blocks merge (minor points at most), `Verdict: request changes` ONLY when a concrete, high-impact defect (bug, data loss, security/boundary break, broken requirement, or missing test for changed behavior) must be fixed first — never for speculative micro-races, style nits, or disproportionate hardening — or `Verdict: comment` for non-blocking suggestions or architectural notes.";

/// Where a review goes once it's done: where config.toml posts it, or back to the agent that wrote
/// a PR of yours (`[reviews.own]`), named by its session's harness and model.
#[derive(Debug, Clone, PartialEq)]
pub enum Goes {
    Post(ReviewPost),
    Back(String),
}

/// Where `pr`'s review goes. A manual review of someone else's merged/closed PR is kept locally
/// rather than posted on GitHub, so the reviewer is told so.
pub(super) fn goes(cfg: &ReviewsCfg, lanes: &[Lane], pr: &PrItem) -> Goes {
    if pr.mine {
        Goes::Back(origin(lanes, pr).map(|(_, s)| agent_of(s)).unwrap_or_else(|| "the agent that wrote it".into()))
    } else if !pr.state.is_open() {
        Goes::Post(ReviewPost::None)
    } else {
        Goes::Post(cfg.post)
    }
}

/// Who a session's agent is, as a review names its author: its harness, and its model where
/// that's known.
pub(super) fn agent_of(s: &Session) -> String {
    let harness = crate::harness::adapter(s.harness).harness().word();
    s.model.as_deref().map(|m| format!("{harness}, {m}")).unwrap_or_else(|| harness.to_string())
}

/// Where the review's last message goes, and how to lay it out for that.
pub(super) fn last_message(login: &str, goes: &Goes) -> String {
    match goes {
        Goes::Post(ReviewPost::Draft) => format!("Codealong puts your last message on the PR as a review on {login}'s GitHub account, left as a draft that only {login} sees until they finish it there, with each line comment on its line and a line naming you and the commit you reviewed. {}", layout("the PR's author")),
        Goes::Post(ReviewPost::Comment) => format!("Codealong posts your last message on the PR as a comment from {login}'s GitHub account, with each line comment written in under a link to its line, and a line naming you and the commit you reviewed. {}", layout("the PR's author")),
        Goes::Post(ReviewPost::None) => format!("Your last message is the review, for {login} to read here; nothing is posted. Make it the review and nothing else, in Markdown: a line on what you make of it, then each finding, most serious first, with its file and line and what to do about it. {VERDICT}"),
        Goes::Back(who) => format!("Codealong hands your last message to the agent that wrote the PR ({who}) to act on, unless you'd approve it, and shows it to {login}; nothing goes on GitHub. {}", layout("that agent")),
    }
}

pub(super) const SKIP: &str = "If you can't review it, make your last message `SKIP: ` and why, and nothing is posted.";
pub(super) const HANDS_OFF: &str = "Don't change any files, commit, push, or post on GitHub.";
/// What the numbered diffs (`numbered`) are, said where they're handed over.
pub(super) const NUMBERED: &str = "Each line of a diff has its number in the file's new version in a column on its left; a removed line has none.";

/// The commit a round of `head` reads what changed since (`first_prompt`, `again_prompt`): the
/// one its PR's last review that got done was of (`Tracked::done_head`). A reply can reconsider
/// that same commit, including one reviewed on another Mac; a failed or skipped round left no
/// review to use as the starting point.
pub(super) fn since_done(t: Option<&Tracked>, head: &str, reply: Option<i64>, key: &str, machines: &Machines) -> Option<String> {
    use codealong_peer::pr::ReviewStage as S;
    // A coordination claim also calls a skipped round Done; only a written review supplies context.
    // Newer peers carry `written` on the claim so the context survives handoff when `peerfeed`
    // omits their `auto_review` card; older peers fall back to `auto_review`.
    let covered = machines.others.iter().filter_map(|m| {
        let pr = m.pr(key)?;
        let claim = pr.shared_review.as_ref()?.round.as_ref()?;
        if claim.head != head || claim.state != ClaimState::Done {
            return None;
        }
        let written = claim.written.unwrap_or_else(|| {
            pr.auto_review.as_ref().is_some_and(|r| r.head == head && matches!(r.stage, S::Posted | S::Drafted | S::Kept))
        });
        written.then_some(claim.reply_at.unwrap_or(claim.at))
    }).max();
    // Drafts can leave Author replied showing after the answer was reviewed. A second opinion
    // then gets the full prompt, even if another peer or this Mac still has an older review.
    let reply = reply.is_some_and(|at| covered.is_none_or(|covered| at > covered));
    if reply && covered.is_some() {
        return Some(head.to_string());
    }
    t.and_then(Tracked::done_head).filter(|h| *h != head || reply).map(String::from)
}

/// The first prompt of a review's own session. `holds`: its folder has the PR's branch checked
/// out. `since`: the commit an earlier review of it was of, by a session that's gone, with
/// `files.changes` saying what changed since where that follows on.
#[allow(clippy::too_many_arguments)]
pub fn first_prompt(pr: &PrItem, head: &str, since: Option<&str>, holds: bool, login: &str, goes: &Goes, instructions: &str, files: &Reading) -> String {
    let base = pr.base.as_deref().unwrap_or("its base branch");
    let by = pr.author.as_deref().map(|a| format!(", by {a}")).unwrap_or_default();
    let why = match goes {
        Goes::Back(who) => format!("Codealong started you to review it for {login}, who opened it with another agent ({who}): your review goes back to that agent, to act on."),
        Goes::Post(_) if pr.review_requested => format!("Codealong started you to review it for {login}, whose review it waits on."),
        Goes::Post(_) => format!("Codealong started you to review it for {login}, who asked for a review of it."),
    };
    let mut out = format!("{} “{}” ({}){by}: it merges {} into {base}, and is at commit {}. {why}\n\n", opening(pr), pr.title.trim(), pr.url, pr.head, short(head));
    out += &format!("Its description, reviews, comments and changed files are in {}, and its whole diff is in {}. {NUMBERED} ", files.md, files.diff);
    out += if holds {
        "This folder has its branch checked out, so the code here is the PR's.\n\n".to_string()
    } else {
        format!("This folder is a checkout of {} without its branch: read the code around the changes here, and the changes themselves in the diff.\n\n", pr.repo_slug)
    }
    .as_str();
    if let Some(s) = since {
        out += &format!("An earlier review of commit {} is among the comments in the Markdown. ", short(s));
        match (s == head, &files.changes) {
            (true, _) => out += "The author replied without new commits. Reconsider the earlier findings against their reply and any evidence it cites. ",
            (false, Some(c)) => out += &format!("What changed since then is in {c}. "),
            (false, None) => out += "Its branch was rewritten since then, so review the whole diff. ",
        }
        out += "Start with which of its findings are fixed and which aren't. Only request changes for an unresolved earlier blocker or a concrete, high-impact regression — don't hunt for rarer variants or deeper corner cases inside a fix that already addresses the finding.\n\n";
    }
    out += &format!("{}\n\n{HANDS_OFF} {} {SKIP}", instructions.trim(), last_message(login, goes));
    out
}

/// What a review's session is sent when the PR has new commits or an author reply to consider.
pub fn again_prompt(pr: &PrItem, head: &str, since: Option<&str>, login: &str, goes: &Goes, instructions: &str, files: &Reading) -> String {
    let mut out = match since {
        Some(s) if s == head => format!("The author replied on #{} “{}” since your review, without new commits: it's still at {}. Reconsider your earlier findings against their reply and any evidence it cites. ", pr.number, pr.title.trim(), short(head)),
        Some(s) => format!("#{} “{}” has new commits since you reviewed {}: it's at {} now. ", pr.number, pr.title.trim(), short(s), short(head)),
        None => format!("Review #{} “{}” again; it's at {} now. ", pr.number, pr.title.trim(), short(head)),
    };
    out += &format!("{} has it as it is now, with what's been said on it since, and {} its whole diff. {NUMBERED} ", files.md, files.diff);
    match (since, &files.changes) {
        (Some(s), _) if s == head => out += "The updated discussion is in the Markdown; the code has not changed.\n\n",
        (Some(s), Some(c)) => out += &format!("What changed since {} is in {c}.\n\n", short(s)),
        (Some(_), None) => out += "Its branch was rewritten since then (rebased or force-pushed), so review the whole diff again.\n\n",
        (None, _) => out += "\n\n",
    }
    out += &format!(
        "Review it again, starting with which of your earlier findings are fixed and which aren't. Only request changes for an unresolved earlier blocker or a concrete, high-impact regression — don't hunt for rarer variants or deeper corner cases inside a fix that already addresses the finding. Apply these rules:\n\n{}\n\n{HANDS_OFF} {} {SKIP}",
        instructions.trim(),
        last_message(login, goes)
    );
    out
}

/// The review a session's turn ended on: its last run of replies, once that run came after `at`.
/// None while the turn hasn't written one, or ended on something else (a call, a prompt). A reply
/// its record keeps no time of its own for (none, or the prompt's it answers: Cursor's command
/// line dates what came after a prompt by it, cursor.rs `timed`) is as new as that prompt, the
/// session's last (`prompted`); and as that record keeps a prompt's time only to the minute, a
/// prompt from the minute of `at` on will do.
pub fn reply_after(items: &[Item], at: i64, prompted: i64) -> Option<String> {
    let end = items.iter().rposition(|i| i.kind != "note")?;
    let start = items[..=end].iter().rposition(|i| i.kind != "agent").map_or(0, |i| i + 1);
    let run = &items[start..=end];
    let since = |i: &Item| if i.at > 0 && i.at != prompted { i.at >= at } else { prompted >= at - at.rem_euclid(60_000) };
    if run.is_empty() || run.iter().any(|i| i.kind != "agent" || !since(i)) {
        return None;
    }
    let text = run.iter().map(|i| i.text.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
    (!text.is_empty()).then_some(text)
}

/// What a line of a diff is (`walk`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum DiffLine<'a> {
    /// A file's header, or a hunk's.
    Header,
    /// Removed: it's in the old version only.
    Old,
    /// In the new version, added or around a change: the file and its number there.
    New(&'a str, u64),
}

/// Each line of a diff and what it is. A file is named by its `+++ b/` line, else by the part of
/// its `diff --git` line after ` b/` (GitHub's compare files have only that); a hunk's lines are
/// numbered from its `@@ -a,b +c,d @@` header's `c`.
pub(super) fn walk(diff: &str) -> Vec<(&str, DiffLine<'_>)> {
    let mut out = Vec::new();
    let mut path = "";
    let mut next: Option<u64> = None;
    for line in diff.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            path = rest.rsplit_once(" b/").map_or(rest, |(_, b)| b);
            next = None;
            out.push((line, DiffLine::Header));
            continue;
        }
        if line.starts_with("@@") {
            next = line.split_whitespace().find_map(|w| w.strip_prefix('+')).and_then(|w| w.split(',').next()).and_then(|n| n.parse().ok());
            out.push((line, DiffLine::Header));
            continue;
        }
        let Some(n) = next else {
            if let Some(p) = line.strip_prefix("+++ ").filter(|p| *p != "/dev/null") {
                path = p.strip_prefix("b/").unwrap_or(p);
            }
            out.push((line, DiffLine::Header));
            continue;
        };
        match line.as_bytes().first() {
            // An empty line in a hunk is a context line whose space was lost.
            Some(b'+') | Some(b' ') | None => {
                out.push((line, DiffLine::New(path, n)));
                next = Some(n + 1);
            }
            _ => out.push((line, DiffLine::Old)),
        }
    }
    out
}

/// A diff for an agent to read, each line with its number in the file's new version in a column
/// on its left, so a comment can name its line without counting from a hunk's header.
pub fn numbered(diff: &str) -> String {
    walk(diff)
        .into_iter()
        .map(|(line, kind)| match kind {
            DiffLine::Header => format!("{line}\n"),
            DiffLine::Old => format!("      {line}\n"),
            DiffLine::New(_, n) => format!("{n:>5} {line}\n"),
        })
        .collect()
}

/// The lines a review can comment on, by file: the ones the PR's diff shows in the new version.
/// GitHub refuses a comment on any other.
pub fn commentable(diff: &str) -> HashMap<String, HashSet<u64>> {
    let mut lines: HashMap<String, HashSet<u64>> = HashMap::new();
    for (_, kind) in walk(diff) {
        if let DiffLine::New(path, n) = kind {
            lines.entry(path.to_string()).or_default().insert(n);
        }
    }
    lines
}

/// The review's text and its comments on particular lines, from its last message: the
/// `review-comments` block taken out of it (`LAYOUT`). A block that doesn't read leaves the
/// message whole, so nothing it says is lost.
pub fn parse_reply(reply: &str) -> (String, Vec<LineComment>) {
    const FENCE: &str = "```review-comments";
    let whole = || (without_verdict(reply), Vec::new());
    let Some(start) = reply.find(FENCE) else { return whole() };
    let after = &reply[start + FENCE.len()..];
    let Some(end) = after.find("\n```") else { return whole() };
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(after[..end].trim()) else { return whole() };
    let mut comments = Vec::new();
    for item in &items {
        let text = |k: &str| item.get(k).and_then(serde_json::Value::as_str).map(str::trim).filter(|t| !t.is_empty());
        let line = item.get("line").and_then(|l| l.as_u64().or_else(|| l.as_str()?.trim().parse().ok()));
        let (Some(path), Some(line), Some(body)) = (text("path"), line, text("body")) else { return whole() };
        comments.push(LineComment { path: path.trim_start_matches("b/").to_string(), line, body: body.to_string() });
    }
    let rest = after[end + 4..].trim_start_matches(|c| c != '\n').trim();
    let summary = [reply[..start].trim(), rest].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
    (without_verdict(&summary), comments)
}

/// Why the agent passed on a review, when its reply says `SKIP:`.
pub fn skipped(reply: &str) -> Option<String> {
    let t = reply.trim();
    let rest = t.get(..5).filter(|p| p.eq_ignore_ascii_case("skip:")).map(|_| t[5..].trim())?;
    Some(if rest.is_empty() { "Its agent couldn't review it.".to_string() } else { rest.to_string() })
}

/// A link to a line of a file at a commit, which GitHub shows as the code itself when it's on a
/// line of its own in a comment on the same repo.
pub(super) fn line_link(pr: &PrItem, head: &str, c: &LineComment) -> String {
    let path: Vec<String> = c.path.split('/').map(|p| urlencoding::encode(p).into_owned()).collect();
    format!("https://github.com/{}/blob/{head}/{}#L{}", pr.repo_slug, path.join("/"), c.line)
}

/// Comments on particular lines written into a review's text, each under a link to its line.
pub(super) fn written_in(pr: &PrItem, head: &str, comments: &[LineComment]) -> String {
    comments.iter().map(|c| format!("**`{}` line {}**\n{}\n\n{}", c.path, c.line, line_link(pr, head, c), c.body.trim())).collect::<Vec<_>>().join("\n\n")
}

/// A review's text as it's posted: `text`, cut to what GitHub takes, then a line saying which
/// commit was reviewed with which agent and how it went on GitHub, and the unseen mark (`marker`).
/// The line says what was used, as a tool is named, not that no one but an agent had a hand in
/// it (asked 2026-10-26). nudges.rs `signed_by` and prStatus.ts `SIGNED` read it back.
pub(super) fn signed(text: &str, pr: &PrItem, head: &str, agent: &str, how: &str) -> String {
    signed_with(text, head, agent, how, &marker(&pr.key, head))
}

/// `signed`, with `mark` as its unseen mark.
pub(super) fn signed_with(text: &str, head: &str, agent: &str, how: &str, mark: &str) -> String {
    let mut text = text.trim().to_string();
    if text.chars().count() > COMMENT_MAX {
        let cut = crate::util::truncate(&text, COMMENT_MAX);
        text = format!("{}\n\n…(cut short: the whole review is longer than GitHub takes)", cut.trim_end());
    }
    format!("{text}\n\n<sub>Reviewed {} with {agent} · {how} via Codealong</sub>\n{mark}", short(head))
}

/// The comment posted for a review: its text, then its comments on particular lines, each under a
/// link to its line, then the discussion mark when it answers an author's reply.
pub fn comment_body(summary: &str, comments: &[LineComment], pr: &PrItem, head: &str, agent: &str, reply: Option<i64>) -> String {
    let mut body = review_text(summary, comments, pr, head, agent, "posted");
    if reply.is_some() { body += &format!("\n{}", discussion_mark(&pr.key, head, reply)); }
    body
}

/// A review's text with its comments on particular lines written in, signed as `how` it went.
pub(super) fn review_text(summary: &str, comments: &[LineComment], pr: &PrItem, head: &str, agent: &str, how: &str) -> String {
    let lines = written_in(pr, head, comments);
    let text = [summary.trim(), lines.as_str()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
    signed(&text, pr, head, agent, how)
}

/// What a draft review does on GitHub: begins one, or adds to the draft you have (`add_to`), with
/// `body` as its text and `threads` on their lines.
#[derive(Debug, Clone, PartialEq)]
pub struct DraftPlan {
    pub add_to: Option<String>,
    pub body: String,
    pub threads: Vec<LineComment>,
}

/// How a review goes into a draft on your account. A comment goes on its line when the PR's diff
/// shows that line (`lines`, `commentable`) and the draft is at the reviewed commit; GitHub takes
/// no other, so the rest are written into its text under links to their lines. A draft you have
/// already keeps what you wrote, the review's text going after it, and one begun on another
/// commit takes every comment in its text, since its lines are numbered by that commit.
pub fn draft_plan(summary: &str, comments: Vec<LineComment>, lines: &HashMap<String, HashSet<u64>>, pending: Option<&PendingReview>, pr: &PrItem, head: &str, agent: &str, round: i64) -> DraftPlan {
    let same = pending.is_none_or(|p| p.commit.as_deref() == Some(head));
    let (threads, rest): (Vec<LineComment>, Vec<LineComment>) = comments.into_iter().partition(|c| same && lines.get(&c.path).is_some_and(|l| l.contains(&c.line)));
    let others = written_in(pr, head, &rest);
    let others = if others.is_empty() { others } else { format!("**On other lines**\n\n{others}") };
    let text = [summary.trim(), others.as_str()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
    let ours = signed_with(&text, head, agent, "drafted", &draft_mark(&pr.key, head, round));
    let body = match pending.map(|p| p.body.trim()).filter(|b| !b.is_empty()) {
        Some(mine) => format!("{mine}\n\n---\n\n{ours}"),
        None => ours,
    };
    DraftPlan { add_to: pending.map(|p| p.id.clone()), body, threads }
}

/// The mark a review drafted for round `round` carries: the PR's and commit's (`marker`), which
/// tells another Mac it's reviewed, then the round's, which tells a draft that has this round's
/// review from one that has another of the same commit.
pub fn draft_mark(pr_key_: &str, head: &str, round: i64) -> String {
    format!("{} <!-- round {round} -->", marker(pr_key_, head))
}

/// A review of the same commit may answer a later author reply. Keep the commit's mark for older
/// clients, and identify the discussion too so an earlier review cannot stand in for its answer.
pub(super) fn discussion_mark(pr_key_: &str, head: &str, reply: Option<i64>) -> String {
    let mark = marker(pr_key_, head);
    reply.map_or_else(|| mark.clone(), |at| format!("{mark} <!-- author-reply {at} -->"))
}

/// Where a PR's draft review is seen: its files, beside the lines it comments on.
pub(super) fn draft_link(pr: &PrItem) -> String {
    format!("{}/files", pr.url)
}

/// Puts a review into a draft on your account (`draft_plan`), reading the PR's diff and your draft
/// as they are now. A draft that has this round's review already (its mark, `draft_mark`) is left
/// as it is: a post tried again after adding part of it doesn't add it twice. Another round's
/// review of the same commit, asked for by hand, goes in after it.
/// A review of a commit your draft review has already.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Drafted {
    /// This round's, put there before a restart.
    This,
    /// Another machine's, written while this one wrote its own (`reviewer_of`): this one's isn't
    /// added, and only that one is submitted for you.
    Another,
}

/// Which review of commit `head` your draft review, with text `body`, has already, for round
/// `round`. A round asked for by hand goes beside another's.
pub(super) fn in_draft(body: &str, pr_key_: &str, head: &str, round: i64, by_hand: bool, reply: Option<i64>) -> Option<Drafted> {
    if body.contains(&draft_mark(pr_key_, head, round)) {
        Some(Drafted::This)
    } else {
        (!by_hand && body.contains(&discussion_mark(pr_key_, head, reply))).then_some(Drafted::Another)
    }
}

/// Stable SHA-256 fingerprint of a complete text PR diff, ignoring only rebase-volatile metadata
/// (`index` blob hashes and the numeric line ranges inside `@@ ... @@` hunk headers) while
/// keeping hunk function context, surrounding context lines, and all added/removed lines.
/// Returns `None` when the diff is empty or contains binary changes so callers never skip a
/// review on an ambiguous or partial diff.
pub fn diff_fingerprint(diff: &str) -> Option<String> {
    use sha2::{Digest, Sha256};
    if diff.trim().is_empty() {
        return None;
    }
    let mut hasher = Sha256::new();
    for line in diff.lines() {
        if line.starts_with("Binary files ") || line == "GIT binary patch" {
            return None;
        }
        if line.starts_with("index ") {
            continue;
        }
        if let Some(rest) = line.strip_prefix("@@") {
            let ctx = rest.split_once("@@").map_or("", |(_, tail)| tail);
            hasher.update(b"@@");
            hasher.update(ctx.as_bytes());
            hasher.update(b"\n");
            continue;
        }
        hasher.update(line.as_bytes());
        hasher.update(b"\n");
    }
    Some(hasher.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_fingerprint_ignores_pure_rebase_line_shifts_and_catches_real_edits() {
        let before = "\
diff --git a/src/foo.rs b/src/foo.rs
index 1111111..2222222 100644
--- a/src/foo.rs
+++ a/src/foo.rs
@@ -10,4 +10,5 @@ fn work() {
     let a = 1;
+    let b = 2;
     let c = 3;
 }
";
        let rebased = "\
diff --git a/src/foo.rs b/src/foo.rs
index 3333333..4444444 100644
--- a/src/foo.rs
+++ a/src/foo.rs
@@ -42,4 +42,5 @@ fn work() {
     let a = 1;
+    let b = 2;
     let c = 3;
 }
";
        let edited = "\
diff --git a/src/foo.rs b/src/foo.rs
index 3333333..5555555 100644
--- a/src/foo.rs
+++ a/src/foo.rs
@@ -42,4 +42,5 @@ fn work() {
     let a = 1;
+    let b = 3;
     let c = 3;
 }
";
        let relocated = "\
diff --git a/src/foo.rs b/src/foo.rs
index 3333333..6666666 100644
--- a/src/foo.rs
+++ a/src/foo.rs
@@ -80,4 +80,5 @@ fn other_work() {
     let a = 1;
+    let b = 2;
     let c = 3;
 }
";
        let binary = "\
diff --git a/img.png b/img.png
index 1111111..2222222 100644
Binary files a/img.png and b/img.png differ
";
        assert_eq!(diff_fingerprint(before), diff_fingerprint(rebased), "pure rebase line shift must match");
        assert!(diff_fingerprint(before).is_some());
        assert_ne!(diff_fingerprint(before), diff_fingerprint(edited), "real line change must differ");
        assert_ne!(diff_fingerprint(before), diff_fingerprint(relocated), "relocated edit into another function must differ");
        assert_eq!(diff_fingerprint(binary), None, "binary diffs must not be fingerprinted");
        assert_eq!(diff_fingerprint("   \n"), None, "empty diffs must not be fingerprinted");
    }
}
