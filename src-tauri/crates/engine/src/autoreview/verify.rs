//! Adversarial verification pass over an automatic review's draft findings (`[reviews] verify`).
//!
//! Runs a read-only `Adapter::fresh_side` helper over the PR's diff, surrounding checkout, and the
//! reviewer's draft output to falsify false positives, already-handled edge cases, drive-by
//! complaints outside the diff, duplicates, and pure style nits before the review is drafted on
//! GitHub or handed back to the PR's primary session. Fails open (keeps the original review) if no
//! account supports `fresh_side`, or if the verifier errors, times out, or returns unparseable
//! output.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::config::{AccountCfg, Config, ReviewsCfg};
use crate::engine::Handle;
use crate::model::{Board, PrItem};
use crate::side::RunsOn;

use super::{clean, flags, named_seat, numbered, short, skipped, verdict_of, Seat, AUTO};

/// Maximum number of `(pr_key, head) -> (md, numbered_diff)` readings kept in memory so a
/// verification pass reuses what `execute::review` already fetched instead of hitting GitHub twice.
const READING_CACHE_CAP: usize = 32;

type ReadingKey = (String, String);
type ReadingPair = (String, String);

fn reading_cache() -> &'static Mutex<VecDeque<(ReadingKey, ReadingPair)>> {
    static CACHE: OnceLock<Mutex<VecDeque<(ReadingKey, ReadingPair)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(VecDeque::new()))
}

/// Remembers the Markdown and already-numbered diff fetched for `pr` at `head` so a subsequent
/// verification pass can reuse them without a second `github::for_reading` call.
pub(super) fn cache_reading(pr_key: &str, head: &str, md: &str, numbered_diff: &str) {
    let mut cache = reading_cache().lock().unwrap_or_else(|e| e.into_inner());
    let key = (pr_key.to_string(), head.to_string());
    cache.retain(|(k, _)| *k != key);
    if cache.len() >= READING_CACHE_CAP {
        cache.pop_front();
    }
    cache.push_back((key, (md.to_string(), numbered_diff.to_string())));
}

/// Returns the cached `(md, numbered_diff)` for `(pr_key, head)` if present (removing it once
/// consumed), otherwise falls back to `fetch`.
pub(super) fn take_or_fetch_reading(pr_key: &str, head: &str, fetch: impl FnOnce() -> Option<ReadingPair>) -> Option<ReadingPair> {
    let key = (pr_key.to_string(), head.to_string());
    let cached = {
        let mut cache = reading_cache().lock().unwrap_or_else(|e| e.into_inner());
        cache.iter().position(|(k, _)| *k == key).and_then(|i| cache.remove(i)).map(|(_, v)| v)
    };
    cached.or_else(fetch)
}

/// Maximum time a verification pass may run before failing open and keeping the original review.
pub(super) const TIMEOUT: Duration = Duration::from_secs(180);

/// Picks the account and optional model for the verifier pass: `[reviews] verify_account` (or
/// routing group) when set, else a roomy enabled account whose harness supports `fresh_side`; of
/// another provider than those `without` names, which flagged a review of the PR (flags.rs), or
/// none.
pub(super) fn pick_account<'a>(cfg: &'a Config, board: &Board, reviews: &ReviewsCfg, project: Option<&str>, without: &[String]) -> Option<(&'a AccountCfg, Option<String>)> {
    let can = |a: &AccountCfg| !a.disabled && crate::harness::of(a).is_some_and(|h| h.supports_fresh_side());
    let model = Some(reviews.verify_model.trim()).filter(|m| !m.is_empty()).map(String::from);
    let asked = Some(reviews.verify_account.trim()).filter(|a| !a.is_empty());
    if !without.is_empty() {
        let seat = Seat { without: without.to_vec(), ..named_seat(&reviews.verify_account, &reviews.verify_model, "", None) };
        let p = flags::taker(cfg, board, &seat, None, project, can, crate::util::now_ms())?;
        return Some((cfg.accounts.iter().find(|a| a.name == p.account)?, model.or(p.model)));
    }
    let (name, picked_model) = match asked {
        Some(n) if cfg.routing.groups.iter().any(|g| g.name == n) => {
            let p = crate::start::resolve_group(cfg, Some(board), n, project, &[], model.as_deref(), None, true, crate::util::now_ms(), &can)?.ok()?;
            (p.account, model.or(p.model))
        }
        Some(n) => (n.to_string(), model),
        None => {
            if let Some(Ok(p)) = crate::start::resolve_group(cfg, Some(board), AUTO, project, &[], model.as_deref(), None, true, crate::util::now_ms(), &can) {
                (p.account, model.or(p.model))
            } else {
                let first = cfg.accounts.iter().find(|a| can(a))?;
                (first.name.clone(), model)
            }
        }
    };
    let account = cfg.accounts.iter().find(|a| a.name == name && can(a))?;
    Some((account, picked_model))
}

/// System rules for the read-only verifier helper: inspect the diff and surrounding code, try to
/// disprove each finding, drop false positives, low-value over-hardening, and style nits, enforce
/// any repo team review rules, and preserve Codealong's exact review format.
pub(super) fn verifier_rules(pr: &PrItem, holds: bool, reads: &Path, team_instructions: &str, is_rereview: bool) -> String {
    let reads = reads.display();
    let base = pr.base.as_deref().unwrap_or("its base branch");
    let checkout = if holds {
        "The folder you're in has the PR's branch checked out.".to_string()
    } else {
        format!("The folder you're in is a checkout of {} without the PR's branch; the PR's changes are in {reads}/pr.diff.", pr.repo_slug)
    };
    let rereview = if is_rereview {
        "\n\nThis is a follow-up review after an earlier review. Verify whether earlier findings are resolved by the current code and discussion, including evidence in the author's replies, and ONLY keep `Verdict: request changes` for an unresolved earlier blocker or a concrete, high-impact regression introduced since that review. DROP or downgrade to `Verdict: comment` rarer variants of already-handled cases and deeper corner cases inside defensive fixes."
    } else {
        ""
    };
    let team = match team_instructions.trim() {
        "" => String::new(),
        rules => format!("\n\n{}'s team review rules ({}) — enforce these when deciding what to keep or drop:\n\n{rules}", pr.repo_slug, crate::teamfile::FILE),
    };
    format!(
        "You are a strict, adversarial code review verifier for pull request #{} in {}, “{}” ({}), merging {} into {base}. \
         Its description, discussion and changed files are in {reads}/pr.md, and its numbered diff is in {reads}/pr.diff (left column = new-file line number). {checkout}\n\n\
         Your job is to eliminate review noise, false positives, and low-value over-hardening before the review is delivered. For EVERY finding in the draft review:\n\
         1. Verify it directly against the diff, surrounding code, callers, tests, and any repo rules (AGENTS.md, CLAUDE.md, lint configs).\n\
         2. DROP the finding (or downgrade to `Verdict: comment` if genuinely informative) if it is: a false positive; already handled elsewhere in the file/callers; about unchanged legacy code outside the diff; speculative without a realistic user-facing or data-loss failure path; a minor inaccuracy that requires chaining 3+ unusual user actions or states to reproduce; a non-production surface (eval harness, benchmark/replay script, local dev/clone tool, or internal docs) with no security, credential, data-leak, or data-loss/corruption risk and a working primary path; a theoretical micro-race or rare edge case (not a security hole or data-loss/corruption defect) whose fix adds disproportionate machinery (new persistent state, encoding control metadata in user-visible prose, per-event database/network polling out of step with neighboring code, extra locks/flags, or heavy mock/ORM-internals scaffolding); redundant with another finding; or a subjective style/taste nitpick not backed by a repo rule.\n\
         3. KEEP at most the 5 highest-impact, concrete merge blockers: real bugs, security/data risks, broken requirements, missing critical tests for changed behavior, or clear violations of written repo rules. Merge duplicates.{rereview}{team}\n\n\
         Don't edit files, commit, push, or comment on GitHub. Don't start subagents.\n\
         Output ONLY the final verified review in the exact format Codealong expects:\n\
         - A concise Markdown summary of surviving findings (or a single sentence saying nothing holds up if all findings were dropped).\n\
         - If any surviving findings target specific numbered lines in the diff, a fenced ```review-comments JSON array of objects with `path`, `line`, and `body`.\n\
         - End on a line of its own with `Verdict: approve` (if nothing blocks merge), `Verdict: request changes` (ONLY if a concrete, high-impact verified blocker must be fixed before merging), or `Verdict: comment` (for non-blocking suggestions, trade-offs, or architectural notes — never `request changes` for those).",
        pr.number, pr.repo_slug, pr.title.trim(), pr.url, pr.head
    )
}

/// Prompt handed to the verifier helper containing the draft review of commit `head`.
pub(super) fn verifier_prompt(pr: &PrItem, head: &str, raw_review: &str) -> String {
    format!(
        "Verify the following draft review of PR #{} at commit {}. Check every finding against the code and diff, drop false positives and nits, and return the cleaned review:\n\n<draft-review>\n{}\n</draft-review>",
        pr.number,
        short(head),
        raw_review.trim()
    )
}

/// Validates a verifier's reply against the original review. Returns `Some(cleaned)` only when the
/// reply is non-empty, not `SKIP:`, and ends with a valid `Verdict:` line; otherwise returns
/// `None` so callers fail open and keep the original review.
pub(super) fn parse_verified(candidate: &str) -> Option<String> {
    let trimmed = candidate.trim();
    if trimmed.is_empty() || skipped(trimmed).is_some() {
        return None;
    }
    verdict_of(trimmed)?;
    Some(trimmed.to_string())
}

fn verify_dir(pr: &PrItem, head: &str) -> PathBuf {
    crate::config::support_dir().join("pr-verify").join(format!("{}+{}+{}", pr.repo_slug.replace('/', "+"), pr.number, short(head)))
}

/// Runs the verification pass on `raw_review` for `pr` at `head`. Returns `Some(verified_review)`
/// when verification succeeds and produces a valid review, or `None` to fail open and keep
/// `raw_review` untouched.
pub(super) fn run_verify(engine: &Handle, pr: &PrItem, head: &str, raw_review: &str, is_rereview: bool, without: &[String]) -> Option<String> {
    if clean(raw_review) || skipped(raw_review).is_some() {
        return None;
    }
    let board = engine.board();
    let cfg = crate::config::current().ok()?;
    let pr = board.prs.iter().find(|p| p.key == pr.key).unwrap_or(pr);
    let reviews = board.repo_settings.reviews(&cfg.reviews, pr);
    if !reviews.verify {
        return None;
    }
    let lane = crate::side::pr_lane(&board, pr);
    let project = lane.as_ref().map(|(l, _)| l.project.as_str()).filter(|p| !p.is_empty());
    let (account, model) = pick_account(&cfg, &board, &reviews, project, without)?;
    let (md, numbered_diff) = take_or_fetch_reading(&pr.key, head, || {
        let (md, diff, _) = crate::github::for_reading(pr).ok()?;
        Some((md, numbered(&diff)))
    })?;
    let reads = verify_dir(pr, head);
    std::fs::create_dir_all(&reads).ok()?;
    std::fs::write(reads.join("pr.md"), md).ok()?;
    std::fs::write(reads.join("pr.diff"), numbered_diff).ok()?;
    let (cwd, holds) = match lane {
        Some((l, holds)) => (PathBuf::from(&l.path), holds),
        None => (reads.clone(), false),
    };
    let team = if pr.mine { &reviews.own.team_instructions } else { &reviews.team_instructions };
    let rules = verifier_rules(pr, holds, &reads, team, is_rereview);
    let prompt = verifier_prompt(pr, head, raw_review);
    let on = RunsOn { model: model.as_deref(), effort: None };
    let out = crate::side::run_fresh_once(account, &cwd, &rules, &reads, on, &prompt, TIMEOUT).ok();
    let _ = std::fs::remove_dir_all(&reads);
    out.and_then(|reply| parse_verified(&reply))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::Verdict;
    use crate::model::PrState;

    fn sample_pr() -> PrItem {
        PrItem {
            key: "acme/web#42".into(),
            repo_slug: "acme/web".into(),
            repo: "web".into(),
            project: "Acme".into(),
            number: 42,
            title: "Fix cache invalidation".into(),
            url: "https://github.com/acme/web/pull/42".into(),
            state: PrState::Open,
            author: Some("gwen".into()),
            mine: true,
            review_requested: false,
            requested_by: None,
            requested_at: None,
            reviewers_asked: Vec::new(),
            team_asks: Vec::new(),
            asked: None,
            snoozed_until: None, snoozed_wake: None,
            nudge: false,
            nudge_by_default: false,
            watched: false,
            review_first: false,
            waits_to_merge: false,
            taken_over: false,
            primary: None,
            primary_by: None,
            head: "fix-cache".into(),
            base: Some("main".into()),
            checks: Default::default(),
            merge: crate::model::Merge::Unknown,
            additions: 10,
            deletions: 2,
            changed_files: 1,
            created_at: 0,
            updated_at: 0,
            merged_at: None,
            closed_at: None,
            lanes: Vec::new(),
            sessions: Vec::new(),
            head_oid: Some("abcdef1234567".into()),
            authored_by: None,
            labels: Vec::new(),
            auto_review: None,
            last_review: None,
            stale_approval: None,
            turn: None,
            deploy: None,
            shared_review: Default::default(),
        }
    }

    #[test]
    fn parse_verified_accepts_valid_review_and_fails_open_on_garbage_or_skip() {
        assert_eq!(parse_verified(""), None);
        assert_eq!(parse_verified("SKIP: couldn't read diff"), None);
        assert_eq!(parse_verified("Looks fine without a verdict line."), None);

        let cleaned = "All candidate findings were false positives; nothing needs fixing.\n\nVerdict: approve";
        let ok = parse_verified(cleaned).unwrap();
        assert_eq!(verdict_of(&ok), Some(Verdict::Approve));
        assert!(clean(&ok));

        let with_comment = "One real bug survives.\n\n```review-comments\n[{\"path\":\"src/cache.rs\",\"line\":12,\"body\":\"Missing lock.\"}]\n```\n\nVerdict: request changes";
        let ok = parse_verified(with_comment).unwrap();
        assert_eq!(verdict_of(&ok), Some(Verdict::RequestChanges));
        assert_eq!(super::super::parse_reply(&ok).1.len(), 1);
    }

    #[test]
    fn verifier_prompt_and_rules_include_pr_context_and_draft_review() {
        let pr = sample_pr();
        let rules = verifier_rules(&pr, true, Path::new("/tmp/reads"), "", false);
        assert!(rules.contains("/tmp/reads/pr.diff"));
        assert!(rules.contains("DROP the finding"));
        assert!(rules.contains("non-production surface"));
        assert!(rules.contains("data-loss/corruption"));
        assert!(!rules.contains("internal admin helper"));
        assert!(rules.contains("Verdict: approve"));
        assert!(!rules.contains("follow-up review"));
        assert!(!rules.contains("team review rules"));

        let rereview_rules = verifier_rules(&pr, true, Path::new("/tmp/reads"), "Check migrations.", true);
        assert!(rereview_rules.contains("follow-up review"));
        assert!(rereview_rules.contains("current code and discussion, including evidence in the author's replies"));
        assert!(!rereview_rules.contains("of new commits"), "a reply can be reconsidered without a push");
        assert!(rereview_rules.contains("acme/web's team review rules (.codealong/config.toml)"));
        assert!(rereview_rules.contains("Check migrations."));

        let prompt = verifier_prompt(&pr, "abcdef1234567", "Draft finding\nVerdict: comment");
        assert!(prompt.contains("abcdef1"));
        assert!(prompt.contains("<draft-review>"));
        assert!(prompt.contains("Draft finding"));
    }

    #[test]
    fn take_or_fetch_reading_reuses_cached_pr_reading_without_refetching() {
        cache_reading("acme/web#99", "deadbeef123", "# PR 99", "1 +line");
        let mut fetched = false;
        let hit = take_or_fetch_reading("acme/web#99", "deadbeef123", || {
            fetched = true;
            Some(("fresh".into(), "fresh-diff".into()))
        });
        assert!(!fetched, "cache hit must avoid a redundant GitHub fetch");
        assert_eq!(hit, Some(("# PR 99".to_string(), "1 +line".to_string())));

        // Once consumed, a second call falls back to fetching.
        let miss = take_or_fetch_reading("acme/web#99", "deadbeef123", || {
            fetched = true;
            Some(("fresh".into(), "fresh-diff".into()))
        });
        assert!(fetched);
        assert_eq!(miss, Some(("fresh".to_string(), "fresh-diff".to_string())));
    }
}
