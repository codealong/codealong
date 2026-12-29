//! Side conversations: a headless Claude Code on a fork of the session that keeps no record
//! (`Adapter::side`), and its stream-json lines.

use serde_json::Value;

use super::transcript::tool_request;
use std::path::Path;
use super::{headless, resume_from, ClaudeCode};
use super::mode::permission_mode;
use super::registry::session_entry;
use crate::harness::Adapter as _;

/// The mode a side conversation's copy runs in, given the session's (`permission_mode`): the
/// session's own where that lets it act without asking (it skips prompts, takes edits, or
/// leaves the asking to Claude Code's own reviewer), so a copy asked to change something can,
/// as the session could. Any other mode, and a session whose mode isn't written, gets the usual
/// one, where what would ask is refused: a copy in plan mode would plan, and nothing says a
/// session with no mode on record may act unasked.
/// The flag always goes, since without it a copy would start in the account's default mode.
pub(super) fn side_mode(session: Option<&str>) -> &'static str {
    match session {
        Some("bypassPermissions") => "bypassPermissions",
        Some("acceptEdits") => "acceptEdits",
        Some("dontAsk") => "dontAsk",
        Some("auto") => "auto",
        _ => "default",
    }
}

/// What a conversation of its own about a PR (`Adapter::fresh_side`) may run without asking,
/// past what Claude Code lets through by itself in `default` mode with nobody to ask (reading
/// files, `grep`, `git log`, `git diff`): `gh`'s lookups, which change nothing, so it can see the
/// PR, the PRs around it and its base as GitHub has them now, however far the checkout here has
/// fallen behind. Without them `gh pr view` and `gh pr list` were refused ("This command requires
/// approval"), and asked whether a PR had been superseded, the conversation said it couldn't tell
/// (2.1.329, 2026-11-19); with them it found the PR that had. Each is a whole subcommand of `gh`
/// that only reads: not `gh api`, which takes any method, nor anything that checks out,
/// comments, merges or edits. Their flags can't be narrowed: `--web` would open a GitHub page in
/// your browser and `gh run view --log` fills `gh`'s own cache, which are let be. No `git fetch`
/// either: the remote's configured refspecs (`remote.origin.fetch`, pruning) can move or delete
/// local refs whatever the command line says.
pub(super) const PR_LOOKUPS: &[&str] = &["gh pr view *", "gh pr list *", "gh pr diff *", "gh pr checks *", "gh issue view *", "gh issue list *", "gh run view *", "gh run list *", "gh search *", "gh repo view *"];

/// `PR_LOOKUPS` as one `--allowedTools` argument (`=`, since the flag takes several).
pub(super) fn pr_lookups_allowed() -> String {
    let rules: Vec<String> = PR_LOOKUPS.iter().map(|c| format!("Bash({c})")).collect();
    format!("--allowedTools={}", rules.join(","))
}

/// What a PR's conversation is told of `PR_LOOKUPS`, after its rules: the `gh` lookups by name,
/// for what the checkout here may be too old to say, and to run git where it is, since `git -C`
/// is refused. Not that anything else is refused: the account's own settings may allow more.
pub(super) fn pr_lookups_said() -> String {
    let gh: Vec<String> = PR_LOOKUPS.iter().filter_map(|c| c.strip_suffix(" *")).map(|c| format!("`{c}`")).collect();
    format!("You may also run {} to look things up on GitHub (without `--web`), such as where its base branch is now and other PRs on the same code, since the checkout here may be behind. Run git in the folder you're in, without `-C`. Run nothing else that changes something.", gh.join(", "))
}

/// How Codealong talks to a side conversation's copy (side.rs, `Adapter::side`): Claude Code's
/// stream-json, a line a message each way. A question is a `user` line; the answer comes as
/// `stream_event` lines (the API's own events: `content_block_delta` with a `text_delta`), each
/// tool call whole in an `assistant` line, and a `result` line when the turn ends (one that
/// isn't for a task notification). A conversation of its own about a PR (`Adapter::fresh_side`) talks
/// the same way, told other rules.
pub struct SideCopy {
    /// What it's told with its first question: a copy's rules (`side::RULES`), or a PR's.
    rules: String,
    /// It has been told what it is, with its first question.
    told: bool,
    /// Some of this answer is written: what comes after a tool call starts a new paragraph.
    said: bool,
    /// Counter for `control_request` ids (`interrupt`).
    req_id: u64,
}

impl Default for SideCopy {
    fn default() -> SideCopy {
        SideCopy::told(crate::side::RULES)
    }
}

impl SideCopy {
    /// One told `rules` with its first question.
    pub fn told(rules: &str) -> SideCopy {
        SideCopy { rules: rules.to_string(), told: false, said: false, req_id: 0 }
    }
}

impl crate::side::Dialect for SideCopy {
    fn open(&mut self) -> Vec<Value> {
        Vec::new()
    }

    /// The rules go in the first question, not the system prompt: a resumed conversation sends
    /// the system prompt it recorded whatever a later launch passes, and the session's prompt
    /// cache holds only while that and the tools stay as they were. A PR's conversation has
    /// them in the same place, so the two are told alike.
    fn ask(&mut self, text: &str) -> Vec<Value> {
        let text = if self.told { text.to_string() } else { format!("<system-reminder>\n{}\n</system-reminder>\n\n{text}", self.rules) };
        self.told = true;
        self.said = false;
        vec![serde_json::json!({ "type": "user", "message": { "role": "user", "content": text } })]
    }

    fn hear(&mut self, line: &Value) -> (Vec<crate::side::Event>, Vec<Value>) {
        use crate::side::Event;
        let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(String::from);
        let kind = |v: &Value| v.get("type").and_then(Value::as_str).map(String::from).unwrap_or_default();
        // A subagent's lines aren't the answer.
        if line.get("parent_tool_use_id").is_some_and(|p| !p.is_null()) {
            return (Vec::new(), Vec::new());
        }
        let events = match kind(line).as_str() {
            "stream_event" => {
                let e = line.get("event").unwrap_or(&Value::Null);
                match kind(e).as_str() {
                    "content_block_start" if self.said && e.get("content_block").is_some_and(|b| kind(b) == "text") => vec![Event::Said("\n\n".into())],
                    "content_block_delta" => match e.get("delta").filter(|d| kind(d) == "text_delta").and_then(|d| text(d, "text")) {
                        Some(t) => {
                            self.said = true;
                            vec![Event::Said(t)]
                        }
                        None => Vec::new(),
                    },
                    _ => Vec::new(),
                }
            }
            "assistant" => {
                let blocks = line.pointer("/message/content").and_then(Value::as_array).cloned().unwrap_or_default();
                blocks.iter().filter(|b| kind(b) == "tool_use").map(|b| Event::Tool(tool_request(&text(b, "name").unwrap_or_default(), b.get("input").unwrap_or(&Value::Null)))).collect()
            }
            // A background command the session left running is reported stopped as the copy
            // resumes, and that report is a turn of its own, ended by its own empty `result`
            // ahead of the question's: taken for the answer, it ended the question with nothing
            // said, and the real answer that came after had no question left to go to.
            "result" if line.pointer("/origin/kind").and_then(Value::as_str) == Some("task-notification") => Vec::new(),
            "result" => {
                let failed = line.get("is_error").and_then(Value::as_bool).unwrap_or(false);
                let why = || text(line, "result").filter(|r| !r.trim().is_empty()).unwrap_or_else(|| "It ended without an answer.".into());
                vec![Event::Done(failed.then(why))]
            }
            _ => Vec::new(),
        };
        (events, Vec::new())
    }

    /// Stops the active turn in place via Claude Code's stream-json `control_request` interrupt,
    /// keeping the headless process alive for follow-up questions.
    fn interrupt(&mut self) -> (Vec<crate::side::Event>, Vec<Value>) {
        self.req_id += 1;
        (
            Vec::new(),
            vec![serde_json::json!({
                "type": "control_request",
                "request_id": format!("side-int-{}", self.req_id),
                "request": { "subtype": "interrupt" }
            })],
        )
    }
}

// Its voice calls are the Claude app's own, with no way in for another app (docs read 2026-12-25).
impl crate::harness::Voices for ClaudeCode {}

impl crate::harness::Sides for ClaudeCode {
    /// Claude Code run headless on a fork of the session that keeps no record (checked on
    /// 2.1.286, 2026-09-30): `--resume <id> --fork-session --no-session-persistence` reads the
    /// conversation as far as it's written and writes no transcript. It runs in the session's
    /// own permission mode (`side_mode`), so it may do what the session may without asking, and
    /// with nobody to ask, whatever would ask is refused: in the usual mode an edit or a command
    /// that changes things, while reads and commands that only look go ahead. Nothing else
    /// about the run is changed (its tools, its system prompt, the account's usual model), so
    /// its first question reads the session's prompt cache rather than paying for the whole
    /// conversation again: a 35,000-token haiku session's copy read 35,120 tokens from the cache
    /// and wrote 594. A session on another model than the account's usual one gets its answers
    /// from the usual one: a transcript names the model without its context size, so the
    /// session's own can't be asked for by name. The one command it may run whatever the mode is
    /// the one that tells the session something (`side::rules`), which it's told to run only when
    /// asked to: with nobody to ask, the usual mode would refuse it as a command that changes
    /// things.
    fn side(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, _cwd: &Path) -> anyhow::Result<crate::side::Recipe> {
        let id = resume_from(ctx.account, s);
        let home = ctx.account.home_path();
        let registry = session_entry(&home, s);
        let mode = side_mode(permission_mode(registry.as_ref(), &self.records(ctx.account, s)).as_deref());
        let tells = format!("--allowedTools=Bash(codealong session send {} *)", s.key);
        let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--resume", &id, "--fork-session", "--no-session-persistence", "--permission-mode", mode, &tells];
        Ok(headless(&home, &args, SideCopy::told(&crate::side::rules(&s.key))))
    }

    /// The same headless Claude Code with nothing to resume: a conversation of its own that
    /// keeps no record, in the usual mode, where with nobody to ask whatever would ask is
    /// refused: edits and commands that change things, and commands it doesn't know only look
    /// (a fresh run asked to `gh pr diff` was refused, 2.1.292). So Codealong hands it what it
    /// reads in `reads`, which `--add-dir` lets it read without asking (`=`, since the flag takes
    /// several folders), and lets it look further on GitHub (`PR_LOOKUPS`), which it's told after
    /// its rules. It runs on the model and effort picked for it (`--model`,
    /// `--effort`), else the account's usual ones, and has its rules with its first question as a
    /// copy does.
    fn supports_fresh_side(&self) -> bool {
        true
    }

    fn fresh_side(&self, ctx: &crate::harness::Ctx, _cwd: &Path, rules: &str, reads: &Path, on: crate::side::RunsOn) -> anyhow::Result<crate::side::Recipe> {
        let reads = format!("--add-dir={}", reads.display());
        let looks = pr_lookups_allowed();
        let mut args = vec!["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--no-session-persistence", "--permission-mode", "default", &reads, &looks];
        if let Some(m) = on.model {
            args.extend(["--model", m]);
        }
        if let Some(e) = on.effort {
            args.extend(["--effort", e]);
        }
        Ok(headless(&ctx.account.home_path(), &args, SideCopy::told(&format!("{rules} {}", pr_lookups_said()))))
    }

    /// With none of its own tools (`--tools ""`) and none of the account's MCP servers
    /// (`--strict-mcp-config`), so it has nothing to do but answer, and starts sooner (2.1.358).
    fn words_only(&self, ctx: &crate::harness::Ctx, _cwd: &Path, rules: &str, on: crate::side::RunsOn) -> anyhow::Result<crate::side::Recipe> {
        let mut args = vec!["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--no-session-persistence", "--permission-mode", "default", "--tools", "", "--strict-mcp-config"];
        if let Some(m) = on.model {
            args.extend(["--model", m]);
        }
        if let Some(e) = on.effort {
            args.extend(["--effort", e]);
        }
        Ok(headless(&ctx.account.home_path(), &args, SideCopy::told(rules)))
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    use crate::claude::ClaudeCode;
    use crate::model::{Harness, Session};

    #[test]
    fn a_side_copy_is_told_what_it_is_once_and_heard() {
        use crate::side::{Dialect, Event};
        use serde_json::json;
        let mut copy = SideCopy::default();
        assert!(copy.open().is_empty());
        let first = copy.ask("What changed?");
        let said = first[0].pointer("/message/content").and_then(Value::as_str).unwrap();
        assert!(said.starts_with("<system-reminder>\nThis is a side conversation.") && said.ends_with("</system-reminder>\n\nWhat changed?"), "{said}");
        let lines = [
            // A command the session left running in the background, ended as the copy resumes
            // (2.1.289): its turn's end isn't the answer's.
            json!({"type": "system", "subtype": "task_notification", "status": "stopped", "summary": "Background shell command didn't finish before the previous session ended"}),
            json!({"type": "system", "subtype": "init", "tools": ["Bash"]}),
            json!({"type": "result", "subtype": "success", "is_error": false, "num_turns": 0, "result": "", "origin": {"kind": "task-notification"}}),
            json!({"type": "system", "subtype": "init", "tools": ["Bash"]}),
            json!({"type": "stream_event", "parent_tool_use_id": null, "event": {"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": ""}}}),
            json!({"type": "stream_event", "parent_tool_use_id": null, "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "hm"}}}),
            json!({"type": "stream_event", "parent_tool_use_id": null, "event": {"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": ""}}}),
            json!({"type": "stream_event", "parent_tool_use_id": null, "event": {"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "Let me look."}}}),
            // The text again, whole, and the call.
            json!({"type": "assistant", "parent_tool_use_id": null, "message": {"content": [{"type": "text", "text": "Let me look."}, {"type": "tool_use", "id": "toolu_1", "name": "Bash", "input": {"command": "git status"}}]}}),
            // A subagent's words aren't the answer.
            json!({"type": "stream_event", "parent_tool_use_id": "toolu_2", "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Searching"}}}),
            json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "M a.rs"}]}}),
            json!({"type": "stream_event", "parent_tool_use_id": null, "event": {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}}),
            json!({"type": "stream_event", "parent_tool_use_id": null, "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "One file."}}}),
            json!({"type": "result", "subtype": "success", "is_error": false, "result": "One file."}),
        ];
        let heard: Vec<Event> = lines.iter().flat_map(|l| copy.hear(l).0).collect();
        assert_eq!(heard, [Event::Said("Let me look.".into()), Event::Tool("Bash · `git status`".into()), Event::Said("\n\n".into()), Event::Said("One file.".into()), Event::Done(None)]);
        // A follow-up is only itself.
        assert_eq!(copy.ask("And then?")[0].pointer("/message/content"), Some(&json!("And then?")));
        let failed = copy.hear(&json!({"type": "result", "subtype": "success", "is_error": true, "result": "API Error: overloaded"})).0;
        assert_eq!(failed, [Event::Done(Some("API Error: overloaded".into()))]);
        let failed = copy.hear(&json!({"type": "result", "subtype": "error_during_execution", "is_error": true})).0;
        assert_eq!(failed, [Event::Done(Some("It ended without an answer.".into()))]);
        // Interrupt sends a stream-json control_request without ending the process.
        let (ev, lines) = copy.interrupt();
        assert!(ev.is_empty());
        assert_eq!(lines, [json!({"type": "control_request", "request_id": "side-int-1", "request": {"subtype": "interrupt"}})]);
        assert_eq!(
            copy.steer("Redirect"),
            crate::side::Steer::InterruptFirst(Vec::new(), vec![json!({"type": "control_request", "request_id": "side-int-2", "request": {"subtype": "interrupt"}})])
        );
    }

    #[test]
    fn a_side_copy_runs_on_its_account_and_keeps_no_record() {
        use crate::harness::Sides;
        let account = |home: &str| crate::config::AccountCfg { name: "c".into(), harness: "claude".into(), home: home.into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let mut s = Session { live: true, title: "t".into(), cwd: "/w".into(), ..Session::new(Harness::Claude, "c", "abc") };
        let usual = account("~/.claude");
        let r = ClaudeCode.side(&crate::harness::Ctx::of(&usual), &s, Path::new("/w")).unwrap();
        assert_eq!(r.program, PathBuf::from("claude"));
        // A session whose mode isn't written anywhere gets the usual one, where what would ask is refused.
        assert_eq!(r.args.join(" "), "-p --input-format stream-json --output-format stream-json --verbose --include-partial-messages --resume abc --fork-session --no-session-persistence --permission-mode default --allowedTools=Bash(codealong session send claude:c:abc *)");
        assert_eq!(side_mode(Some("bypassPermissions")), "bypassPermissions");
        assert_eq!((side_mode(Some("acceptEdits")), side_mode(Some("auto"))), ("acceptEdits", "auto"));
        assert_eq!((side_mode(Some("plan")), side_mode(Some("default")), side_mode(Some("manual")), side_mode(None)), ("default", "default", "default", "default"));
        assert!(r.env.is_empty() && r.unset.contains(&"CLAUDE_CONFIG_DIR"));
        // Another account's folder is named, and a job with no transcript yet copies the one it goes on from.
        s.continues = Some("before".into());
        let other = account("/Users/me/.claude2");
        let r = ClaudeCode.side(&crate::harness::Ctx::of(&other), &s, Path::new("/w")).unwrap();
        assert_eq!(r.env, [("CLAUDE_CONFIG_DIR".to_string(), "/Users/me/.claude2".to_string())]);
        assert!(!r.unset.contains(&"CLAUDE_CONFIG_DIR") && r.unset.contains(&"CODEALONG_SESSION"));
        assert!(r.args.join(" ").contains("--resume before --fork-session"));
    }

    /// A PR's conversation resumes nothing and keeps no record, in the usual mode, able to read
    /// what it's handed, and is told its own rules with its first question.
    #[test]
    fn a_conversation_of_its_own_resumes_nothing() {
        use crate::harness::Sides;
        let other = crate::config::AccountCfg { name: "c2".into(), harness: "claude".into(), home: "/Users/me/.claude2".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let mut r = ClaudeCode.fresh_side(&crate::harness::Ctx::of(&other), Path::new("/w"), "About PR #7.", Path::new("/support/pr/7"), crate::side::RunsOn::default()).unwrap();
        let looks = pr_lookups_allowed();
        assert_eq!(r.args.join(" "), format!("-p --input-format stream-json --output-format stream-json --verbose --include-partial-messages --no-session-persistence --permission-mode default --add-dir=/support/pr/7 {looks}"));
        // The rules have spaces in them, so they go as one argument, which Claude Code splits at the commas.
        assert!(r.args.contains(&looks), "{:?}", r.args);
        assert_eq!(r.env, [("CLAUDE_CONFIG_DIR".to_string(), "/Users/me/.claude2".to_string())]);
        let first = r.dialect.ask("Why?");
        assert_eq!(first[0].pointer("/message/content").and_then(Value::as_str), Some(format!("<system-reminder>\nAbout PR #7. {}\n</system-reminder>\n\nWhy?", pr_lookups_said()).as_str()));
        // On the model and effort picked with the account, where they were.
        let on = crate::side::RunsOn { model: Some("opus[1m]"), effort: Some("xhigh") };
        let r = ClaudeCode.fresh_side(&crate::harness::Ctx::of(&other), Path::new("/w"), "About PR #7.", Path::new("/support/pr/7"), on).unwrap();
        assert!(r.args.join(" ").ends_with(&format!("--add-dir=/support/pr/7 {looks} --model opus[1m] --effort xhigh")), "{:?}", r.args);
    }

    /// One that only answers has nothing to act with: none of Claude Code's tools (the empty one
    /// is an argument of its own), none of the account's MCP servers, and nothing allowed unasked.
    #[test]
    fn one_that_only_answers_has_no_tools() {
        use crate::harness::Sides;
        let other = crate::config::AccountCfg { name: "c2".into(), harness: "claude".into(), home: "/Users/me/.claude2".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let on = crate::side::RunsOn { model: None, effort: Some("low") };
        let mut r = ClaudeCode.words_only(&crate::harness::Ctx::of(&other), Path::new("/w"), "Answer in JSON.", on).unwrap();
        assert_eq!(r.args, ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--no-session-persistence", "--permission-mode", "default", "--tools", "", "--strict-mcp-config", "--effort", "low"]);
        assert_eq!(r.env, [("CLAUDE_CONFIG_DIR".to_string(), "/Users/me/.claude2".to_string())]);
        assert_eq!(r.dialect.ask("Why?")[0].pointer("/message/content").and_then(Value::as_str), Some("<system-reminder>\nAnswer in JSON.\n</system-reminder>\n\nWhy?"));
    }

    /// A PR's conversation may look things up on GitHub, which it's told, and nothing it may run
    /// unasked writes: each rule is a `gh` subcommand that only reads, and the flag is one
    /// argument of `Bash(…)` rules.
    #[test]
    fn a_prs_conversation_may_only_look_things_up() {
        for rule in PR_LOOKUPS {
            let gh_read = rule.strip_prefix("gh ").and_then(|c| c.strip_suffix(" *")).is_some_and(|c| c == "search" || ["view", "list", "diff", "checks"].iter().any(|v| c.ends_with(&format!(" {v}")) && c.split(' ').count() == 2));
            assert!(gh_read, "{rule:?} may change something");
        }
        assert_eq!(pr_lookups_allowed(), "--allowedTools=Bash(gh pr view *),Bash(gh pr list *),Bash(gh pr diff *),Bash(gh pr checks *),Bash(gh issue view *),Bash(gh issue list *),Bash(gh run view *),Bash(gh run list *),Bash(gh search *),Bash(gh repo view *)");
        let said = pr_lookups_said();
        assert!(said.contains("`gh pr view`, `gh pr list`") && said.contains("without `--web`") && said.contains("without `-C`"), "{said}");
    }
}
