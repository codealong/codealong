//! Claude Code, and the Claude app's Code sessions. Everything Codealong knows of their files,
//! sockets and commands is in this folder: here the adapter (`ClaudeCode`), which answers for a
//! session and for an account, and the reader, which keeps the registry and the transcripts
//! read for the board. Beside it: the live registry and the background service's records
//! (registry.rs), transcripts (transcript.rs) and the conversation one holds (conversation.rs),
//! the permission mode a session runs in (mode.rs), the requests the plugin's hook hands the app
//! (asks.rs) and the replies its `MessageDisplay` hook hands it as they're written (live.rs), the
//! Claude app's own records (app.rs), the ways a prompt gets in (routes.rs, by
//! the background service's socket in daemon.rs, a session's own in peer.rs, or the app), starting,
//! forking and stopping (start.rs), names (names.rs), side conversations (side.rs), what a
//! session's Bash tool is running (shells.rs), the folders an account trusts (trust.rs), the skills it
//! reads (skills.rs), plan usage (usage.rs), whether Anthropic may train on the account
//! (training.rs), a repo's hooks and a job's record as a worktree is removed (teardown.rs),
//! and what a session scheduled to wake itself (wakeups.rs). See .claude/rules/claude-code.md.

pub mod app;
pub mod applog;
pub mod asks;
mod builtin;
mod conversation;
pub mod daemon;
mod delete;
mod dialog;
mod exiting;
pub mod held;
pub mod live;
mod mcp;
mod mode;
mod names;
pub mod peer;
mod pending;
mod reader;
mod questions;
mod registry;
mod routes;
mod seed;
pub mod session;
mod shells;
mod side;
mod signin;
mod skills;
mod start;
mod switch;
mod teardown;
mod training;
mod transcript;
mod trust;
mod turns;
mod unqueue;
mod usage;
mod wakeups;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::config::AccountCfg;
use crate::harness::{Adapter as _, Applied, Look, NewLines};
use crate::model::{Harness, OriginHow, Session, SessionOrigin, Usage};
use crate::procs;
use crate::transcript::{Item, Page};
use crate::util::{file_name, mtime_ms, one_line, parallel_map, parse_rfc3339_ms};

use conversation::{idle_since, last_prompt_taken_back, mark_taken_back, name_artifacts, name_commands, open_prompt_before, questions_of};
use daemon::{daemon_press_escape, daemon_socket, daemon_type};
use held::held_in;
use mode::permission_mode;
pub use mode::session_mode;
use names::name_transcript;
use registry::{read_registry, registry_of, session_entry, Forks, INPUT_NEEDED, PERMISSION_PROMPT};
use routes::claude_routes;
use side::{pr_lookups_allowed, pr_lookups_said, side_mode, SideCopy};
use start::{background_args, bg_env, claude_resume_input, default_effort, default_model, disable_account_dialog_env, fork_args, fork_as, fork_command, move_name, name_arg, resume_job_command, settings_arg, start_background, start_background_env, stop_command, tools_args, DISABLE_ACCOUNT_DIALOG_VAR, EFFORTS, MODELS};
use transcript::{parse_transcript, reply_text, tool_request, transcript_cwd, transcript_files, typed_text, PLAN, Parsed};
use trust::{state_file, trust_folder};

pub use conversation::{conversation_items, conversation_items_full};
pub use held::Held;
use pending::*;
use reader::*;
pub use reader::Reader;
pub use registry::RegistryEntry;
pub use transcript::{Shell, TranscriptInfo};
#[cfg(test)]
pub use transcript::{Background, BackgroundAgent, ShellEnd};

/// Claude Code's send-now key, Ctrl+X Ctrl+S (`chat:sendNow`; Ctrl+Enter is bound to it too, but
/// a terminal without the kitty keyboard protocol sends it as Return). Pressed with a prompt in
/// the box, it submits it, and the running turn takes it in at once: a command it was running
/// carries on in the background ("moved to the background so that a message that arrived while it
/// was running can reach you"), where Return would wait for the command to end. Checked on
/// 2.1.287 in tmux and through the background service's attach (2026-10-02). The two keys may
/// arrive together, but not with the paste before them, which they'd be taken as part of.
pub const SEND_NOW: &str = "\x18\x13";

/// Whether keys pressed for it reach it: in the terminal it runs in, where Codealong can press
/// one there, or, for a background job, through its account's service.
fn keys_reach(ctx: &crate::harness::Ctx, s: &Session) -> bool {
    if s.surface != crate::model::Surface::Cli {
        return false;
    }
    if s.attach_command.is_some() {
        return daemon_socket(&ctx.account.home_path()).is_some();
    }
    s.pid.and_then(crate::launch::terminal_kind).is_some_and(|k| k.presses_keys())
}

/// Claude Code (`harness::Adapter`): its transcript for the conversation, and its permission
/// prompt answered through the plugin's hook when the hook handed the app the request
/// (asks.rs), else by a keypress in the terminal it runs in, once its own record says it's
/// waiting on that prompt and its transcript that the call is the one you saw.
pub struct ClaudeCode;

impl ClaudeCode {
    /// The transcript a move goes on from: a session resumed from another folder can have one
    /// in each, and the newest goes on.
    fn newest_record(&self, ctx: &crate::harness::Ctx, s: &Session) -> anyhow::Result<PathBuf> {
        use crate::harness::Adapter;
        let newest = self.records(ctx.account, s).into_iter().max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
        newest.ok_or_else(|| anyhow::anyhow!(if s.live { "Nothing's been said in it yet, so there's nothing to move." } else { "Its transcript isn't on this machine any more." }))
    }
}

/// A copy made at a compaction (`--resume --fork-session`, a retired job taken up again, a move
/// to another account) starts with that compaction's boundary, which its original has too.
impl crate::harness::Copies for ClaudeCode {
    fn copy_starts(&self, ctx: &crate::harness::Ctx, s: &Session) -> Option<String> {
        conversation::copy_starts(&record(self, ctx, s).ok()?)
    }

    fn before_copy(&self, ctx: &crate::harness::Ctx, s: &Session, mark: &str) -> Option<u64> {
        conversation::before_copy(&record(self, ctx, s).ok()?, mark)
    }
}

/// What's in `<home>/jobs` (claude/teardown.rs).
impl crate::harness::BackgroundJobs for ClaudeCode {
    /// `claude rm <job>` for each background job whose record names the worktree: once the
    /// folder is gone it drops the job's state and keeps its transcript (2.1.296).
    /// The jobs that held the worktree at `path` go with it, but for one whose scratch folder holds
    /// work that's nowhere else (`job_sweep::unsaved_in`), which `claude rm` would delete with it:
    /// that one stays, for the sweep to look at as it looks at every finished job.
    fn forget_worktree(&self, ctx: &crate::harness::Ctx, path: &Path) -> Vec<crate::cleanup::AccountCommand> {
        let home = ctx.account.home_path();
        teardown::jobs_in(&home, path).into_iter().filter(|job| crate::job_sweep::unsaved_in(&home.join("jobs").join(job)).is_none()).map(|job| teardown::forget(ctx.account, &job)).collect()
    }

    fn finished_jobs(&self, ctx: &crate::harness::Ctx) -> Vec<crate::job_sweep::Finished> {
        teardown::finished_jobs(ctx.account)
    }
}

impl crate::harness::Adapter for ClaudeCode {
    fn approval_phrase(&self) -> &'static str {
        "is waiting for approval"
    }

    fn matches_author_line(&self, lower: &str, email_domains: bool) -> bool {
        lower.contains("claude") || (email_domains && lower.contains("@anthropic.com"))
    }

    fn spec(&self) -> &'static crate::detect::Spec {
        const SPEC: crate::detect::Spec = crate::detect::Spec { harness: "claude", program: Some("claude"), default_command: Some("claude"), var: Some(("CLAUDE_CONFIG_DIR", None)), default_dir: "~/.claude", siblings: Some(".claude") };
        &SPEC
    }

    /// The keychain holds its sign-in (only whether it does is asked), and its state file the
    /// email.
    fn signed_in(&self, home: &Path) -> (bool, Option<String>) {
        (usage::claude_signed_in(home), signed_in_as(home))
    }

    /// `auth login`, which only signs in and then ends, where the bare command would start a
    /// session that, with a sign-in still kept but turned down (revoked, or past renewing), asks
    /// for none until a prompt fails and you type `/login`. It fills in the email the account last
    /// signed in with where its state file still has it (`--email`, 2.1.327's help). Its
    /// background service names it too: "headless daemon cannot complete OAuth —
    /// run `claude auth login` to refresh" (`daemon.log`). The account's command, a script that
    /// sets its folder (`CLAUDE_CONFIG_DIR`), takes it through to Claude Code as it takes a
    /// session's arguments.
    fn sign_in_command(&self, account: &AccountCfg) -> String {
        // Not `signed_in`, which asks the keychain too, a wait of seconds when it's locked.
        let email = signed_in_as(&account.home_path()).map(|e| format!(" --email {}", crate::util::sh_quote(&e))).unwrap_or_default();
        format!("{} auth login{email}", account.command())
    }

    /// `auth login`, as `sign_in_command` types it, with `BROWSER=true`, which opens nothing here
    /// (Claude Code's own background service sets it the same): it prints the page instead, whose
    /// sign-in ends on a page of Anthropic's that shows a code to paste back at its "Paste code
    /// here if prompted" rather than on this machine (`localhost`), so a browser anywhere can sign
    /// it in. It prints "Login successful." and ends 0 once signed in, and "Couldn't log in: …"
    /// and 1 for a code turned down (2.1.335).
    fn remote_sign_in(&self) -> Option<crate::signinrun::Remote> {
        Some(crate::signinrun::Remote { command: |a| crate::harness::Adapter::sign_in_command(&ClaudeCode, a), env: &[("BROWSER", "true")], read: remote_link })
    }

    fn installed(&self, home: &Path, on_path: &dyn Fn(&str) -> bool) -> bool {
        on_path("claude") || crate::detect::is_executable(&home.join(".local/bin/claude")) || crate::detect::is_executable(&home.join(".claude/local/claude"))
    }

    /// The Claude app runs Claude Code of its own, and Codealong's own sessions claude-agent-acp,
    /// so only the terminal and the background need `claude`. Another home than yours (a test's)
    /// isn't looked into: the PATH is this Mac's.
    fn missing_cli(&self, account: &crate::config::AccountCfg, home: &Path) -> Option<&'static str> {
        crate::harness::missing_program(account.command(), "claude", home, || home != crate::util::home() || self.installed(home, &crate::detect::on_user_path))
    }

    fn folder_use(&self, dir: &Path) -> crate::harness::FolderUse {
        let projects = dir.join("projects");
        let mut paths = vec![dir.join("history.jsonl"), dir.join("sessions")];
        paths.extend(std::fs::read_dir(&projects).into_iter().flatten().flatten().map(|e| e.path()));
        crate::harness::FolderUse {
            has_data: projects.is_dir() || dir.join("history.jsonl").is_file(),
            last_used: paths.iter().filter_map(|p| mtime_ms(p)).max(),
            // Claude Code keeps sign-ins in the keychain on a Mac, and in the folder elsewhere.
            signed_in: dir.join(".credentials.json").is_file(),
        }
    }

    fn copies_settings(&self) -> bool {
        true
    }

    /// claude/seed.rs: settings.json, CLAUDE.md, its skills, commands, agents and the like, and
    /// the MCP servers added for every folder.
    fn copy_settings(&self, from: &crate::config::AccountCfg, to: &crate::config::AccountCfg) -> anyhow::Result<()> {
        seed::copy(&from.home_path(), &to.home_path())
    }

    /// `<config dir>/skills`: a second account's config dir is its home here.
    fn skills_dir(&self, account: &crate::config::AccountCfg) -> Option<PathBuf> {
        Some(account.home_path().join("skills"))
    }

    /// The `.claude` folder of each, as Claude Code looks up the tree.
    fn worktree_skills(&self, folders: &[PathBuf]) -> Vec<crate::skills::Root> {
        folders.iter().flat_map(|dir| skills::in_folder(&dir.join(".claude"))).collect()
    }

    fn account_skills(&self, account: &crate::config::AccountCfg) -> Vec<crate::skills::Root> {
        skills::of_account(&account.home_path())
    }

    fn builtin_skills(&self, account: &crate::config::AccountCfg, wait: std::time::Duration) -> Vec<crate::skills::Builtin> {
        builtin::listed(&account.home_path(), wait)
    }

    /// A skill or a command is run as a slash command, as a first prompt or typed.
    fn skill_mention(&self, name: &str) -> Option<String> {
        Some(format!("/{name}"))
    }

    fn skill_uses(&self, account: &crate::config::AccountCfg) -> std::collections::HashMap<String, (u32, i64)> {
        skills::uses(&account.home_path())
    }

    /// Codealong's plugin (`claude plugin`): its skill, its `bin/codealong` on the Bash tool's
    /// PATH, and the hooks that hand a session its todo.
    fn installs_plugin(&self) -> bool {
        true
    }

    fn acp(&self) -> Option<&dyn crate::harness::Acp> {
        Some(self)
    }

    /// In Codealong by default; the Claude app runs the account in `~/.claude`.
    fn places(&self, account: &crate::config::AccountCfg, home: &Path) -> std::result::Result<Vec<crate::start::Place>, String> {
        use crate::start::Place;
        Ok(if crate::util::expand_in(&account.home, home) == home.join(".claude") {
            vec![Place::Codealong, Place::Terminal, Place::Background, Place::ClaudeApp]
        } else {
            vec![Place::Codealong, Place::Terminal, Place::Background]
        })
    }

    fn session_cwds(&self, home: &Path, since: i64) -> Vec<String> {
        crate::util::parallel_map(transcript_files(home, since, &HashSet::new()), |(p, _)| transcript_cwd(&p))
    }

    /// Its transcript, looked up by id under every project folder: for a job that has written
    /// none of its own yet, the one of the conversation it goes on from.
    fn records(&self, account: &crate::config::AccountCfg, s: &crate::model::Session) -> Vec<PathBuf> {
        records_in(account, s, home_of_account)
    }

    fn conversation(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, before: Option<u64>, limit: usize) -> anyhow::Result<Page> {
        match record(self, ctx, s) {
            Ok(path) => {
                let mut page = crate::transcript::file_page(&path, conversation_items, before, limit)?;
                name_commands(&path, &mut page.items);
                mark_taken_back(&path, &mut page.items, idle_since(&ctx.account.home_path(), s));
                name_artifacts(&mut page.items, &s.artifacts);
                Ok(page)
            }
            // A live session writes its transcript at its first prompt.
            Err(_) if s.live => Ok(Page { items: Vec::new(), before: None, after: 0 }),
            Err(e) => Err(e),
        }
    }

    fn copies(&self) -> Option<&dyn crate::harness::Copies> {
        Some(self)
    }

    fn background_jobs(&self) -> Option<&dyn crate::harness::BackgroundJobs> {
        Some(self)
    }

    fn routes(&self, account: &crate::config::AccountCfg, s: &crate::model::Session) -> Vec<crate::send::Route> {
        let home = account.home_path();
        // One that isn't running has no registry entry or socket to read: it's resumed, or goes on
        // in its app. Asked of stopped sessions for every board (nudges.rs `stopped_primaries`).
        if !s.live {
            return claude_routes(s, None, &home, None, None);
        }
        let registry = session_entry(&home, s);
        let mode = live_mode(account, s, registry.as_ref());
        claude_routes(s, registry.as_ref(), &home, daemon_socket(&home).as_deref(), mode)
    }

    fn skips_permission_prompts(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> bool {
        let registry = session_entry(&ctx.account.home_path(), s);
        registry.is_some() && live_mode(ctx.account, s, registry.as_ref()).as_deref() == Some("bypassPermissions")
    }

    fn starts_skipping_permissions(&self, account: &AccountCfg, cwd: &Path, _place: crate::start::Place) -> bool {
        mode::starts_skipping_permissions(&account.home_path(), cwd, &mode::words(account.command.as_deref().unwrap_or("")))
    }

    fn conversation_after(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, after: u64) -> anyhow::Result<Page> {
        match record(self, ctx, s) {
            // A prompt with nothing back for it may have been taken back since it was read, so it
            // comes again; the panel puts it in place of the one it has, by its cursor.
            Ok(path) => {
                let from = open_prompt_before(&path, after).unwrap_or(after);
                let mut page = crate::transcript::file_newer(&path, conversation_items, from)?;
                name_commands(&path, &mut page.items);
                mark_taken_back(&path, &mut page.items, idle_since(&ctx.account.home_path(), s));
                name_artifacts(&mut page.items, &s.artifacts);
                Ok(page)
            }
            Err(_) if s.live => Ok(Page { items: Vec::new(), before: None, after }),
            Err(e) => Err(e),
        }
    }

    fn tool_output(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, cursor: u64, n: u32) -> anyhow::Result<Option<codealong_peer::api::ToolOutput>> {
        let path = record(self, ctx, s)?;
        crate::transcript::file_tool_output(&path, conversation::conversation_items_full, cursor, n)
    }

    fn conversation_at(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, cursor: u64) -> anyhow::Result<Vec<crate::transcript::Item>> {
        crate::transcript::file_at(&record(self, ctx, s)?, conversation_items, cursor)
    }

    fn writing(&self, s: &crate::model::Session) -> Option<String> {
        live::stream(&s.key)
    }

    /// Its Bash tool's shells run the command as `eval '<command>'` (shells.rs).
    fn shell_script(&self, cmdline: &str) -> Option<String> {
        shells::eval_command(cmdline)
    }

    fn pending(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> Option<crate::harness::Pending> {
        // A request the plugin's hook handed the app is answered through the hook, wherever the
        // session runs (asks.rs).
        if let Some(a) = asks::of_session(&s.id) {
            return Some(asks::asked_pending(&a));
        }
        // Questions the hook didn't hand over (the plugin isn't in the account, the app started
        // after they were asked, or the hook went before it was answered) still show here: a
        // background job's are answered through its account's service, whether its transcript
        // has the call yet or not, and a terminal's with keys pressed there (questions.rs).
        let written = waiting_on(self, ctx, s, INPUT_NEEDED).filter(|(c, _)| !c.questions.is_empty());
        if let Some(p) = job_pending(self, ctx, s, written.as_ref().map(|(c, _)| c)) {
            return Some(p);
        }
        if let Some((call, reg)) = written {
            let cannot = unkeyed(self, ctx, s, &call, &reg);
            return Some(crate::harness::Pending {
                id: call.id.clone().unwrap_or_default(),
                label: crate::board::asks_you(&call.questions[0].question),
                input: None,
                cannot,
                always: false,
                no_once: false,
                plan: false,
                message: false,
                from_key: None,
                always_rule: None,
                questions: call.questions,
                terminal: None,
                exiting: false,
                dialog: false,
                move_to: None,
                wake: None,
                read: None,
                leaves: None,
                link: None,
                instance: None,
                no_message_answer: false,
                held: Vec::new(),
            });
        }
        // Another session's message it holds for you: its dialog comes before any call made
        // before it, and a turn goes on underneath it.
        if let Some((held, reg)) = waiting_hold(self, ctx, s) {
            return Some(held_pending(ctx, s, &held, &reg));
        }
        if let Some(p) = app_pending(ctx, s) {
            return Some(p);
        }
        // A dialog of Claude Code's own: what `/exit` asks before it exits, whether to keep the
        // worktree the session made, or any other its terminal shows.
        if let Some(p) = dialog::pending(ctx, s) {
            return Some(p);
        }
        let (call, reg) = waiting_call(self, ctx, s)?;
        // A background job's prompt is answered through its account's background service, as a
        // held message is; a terminal's, by a key pressed there.
        let cannot = cannot_press(ctx, &reg);
        // Not every prompt has "Yes, and always allow" as its second choice, and a 2 pressed at
        // one without it is something else, so Always isn't offered in a terminal.
        let plan = call.text == PLAN;
        Some(crate::harness::Pending { id: call.id.clone().unwrap_or_default(), label: call.text, input: call.input, cannot, plan, ..Default::default() })
    }

    /// A held message denied is dropped while the turn goes on (held.rs), an exit's question
    /// declined calls the exit off (exiting.rs), and another dialog declined is closed with
    /// Escape (dialog.rs): none stops a turn.
    fn deny_stops(&self, id: &str) -> bool {
        !id.starts_with(HELD_ID) && !id.starts_with(exiting::EXIT_ID) && !id.starts_with(dialog::DIALOG_ID)
    }

    fn answer(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, id: &str, answer: crate::harness::Answer) -> anyhow::Result<String> {
        if let Some(held) = id.strip_prefix(HELD_ID) {
            return answer_held(self, ctx, s, held, answer);
        }
        if id.starts_with(JOB_ASKS_ID) {
            return decline_job_questions(self, ctx, s, id, answer);
        }
        if id.starts_with(exiting::EXIT_ID) {
            if answer != crate::harness::Answer::Deny {
                anyhow::bail!("It asks whether to keep its worktree: pick a choice.");
            }
            return exiting::decline(ctx, s, id);
        }
        if id.starts_with(dialog::DIALOG_ID) {
            if answer != crate::harness::Answer::Deny {
                anyhow::bail!("It's a dialog: pick one of its choices.");
            }
            return dialog::decline(ctx, s, id);
        }
        if id.starts_with(APP_ASK_ID) {
            anyhow::bail!("{APP_ASKS} Answer it there.");
        }
        let decision = match answer {
            crate::harness::Answer::Allow => asks::Decision::Allow,
            crate::harness::Answer::Always => asks::Decision::Always,
            crate::harness::Answer::Deny => asks::Decision::Deny,
        };
        if let Some(r) = asks::answer(id, decision) {
            let a = r?;
            let call = tool_request(&a.tool, &a.input);
            return Ok(match answer {
                crate::harness::Answer::Allow => format!("Allowed {call}."),
                crate::harness::Answer::Always => format!("Allowed {call}, and from now on."),
                crate::harness::Answer::Deny => format!("Denied {call}; it stops and waits for you."),
            });
        }
        if asks::is_ask_id(id) {
            anyhow::bail!("It isn't waiting on that any more.");
        }
        // Questions the hook didn't hand over are declined as their dialog's Escape does.
        if let Ok((_, reg)) = keyed_questions(self, ctx, s, id) {
            if answer != crate::harness::Answer::Deny {
                anyhow::bail!("It asks you questions: pick your answers.");
            }
            crate::launch::press_all(reg.pid, Path::new(&s.cwd), &[crate::launch::Press::Key(crate::launch::Key::Escape)])?;
            return Ok("Declined its questions; it stops and waits for you.".into());
        }
        let Some((call, reg)) = waiting_call(self, ctx, s) else {
            anyhow::bail!("It isn't waiting on a permission prompt any more.");
        };
        if call.id.as_deref() != Some(id) {
            anyhow::bail!("It's waiting on a different call now: {}. Look again before answering.", call.text);
        }
        // 1 is "Yes" in every prompt; Escape cancels it, which denies the call and ends the turn.
        // But with `showClearContextOnPlanAccept` on, a plan's 1 is "Yes, clear context…", which
        // would wipe the conversation: that one is answered in its terminal, never here.
        if call.text == PLAN && answer == crate::harness::Answer::Allow && clears_context_first(&ctx.account.home_path(), Path::new(&s.cwd)) {
            anyhow::bail!("Its plan prompt puts \"clear context\" first (showClearContextOnPlanAccept is on in its settings), so Codealong doesn't press a key for it. Answer it in its terminal.");
        }
        let key = match answer {
            crate::harness::Answer::Allow => crate::launch::Key::Digit(1),
            crate::harness::Answer::Deny => crate::launch::Key::Escape,
            crate::harness::Answer::Always => anyhow::bail!("Claude Code's prompt in a terminal is answered here with Allow or Deny only."),
        };
        press_in(&ctx.account.home_path(), s, &reg, key, "Open it to answer.")?;
        Ok(match answer {
            crate::harness::Answer::Allow | crate::harness::Answer::Always => format!("Allowed {}.", call.text),
            crate::harness::Answer::Deny => format!("Denied {}; it stops and waits for you.", call.text),
        })
    }

    /// Through the hook, which refuses the call with your words as its result and lets the turn
    /// go on. A prompt answered by a keypress can't take them: Escape ends the turn, and
    /// actions.rs types them once it no longer waits.
    fn deny_saying(&self, _ctx: &crate::harness::Ctx, _s: &crate::model::Session, id: &str, words: &str) -> anyhow::Result<Option<String>> {
        let Some(r) = asks::answer(id, asks::Decision::DenySaying(words.to_string())) else { return Ok(None) };
        let a = r?;
        Ok(Some(format!("Denied {}, and told it what to do instead.", tool_request(&a.tool, &a.input))))
    }

    fn answer_questions(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, id: &str, answers: &Value) -> anyhow::Result<String> {
        if id.starts_with(JOB_ASKS_ID) {
            return answer_job_questions(self, ctx, s, id, answers);
        }
        if id.starts_with(exiting::EXIT_ID) {
            return exiting::answer(ctx, s, id, answers);
        }
        if id.starts_with(dialog::DIALOG_ID) {
            return dialog::answer(ctx, s, id, answers);
        }
        if let Some(asked) = asks::of_session(&s.id).filter(|a| a.id == id) {
            let answers = asks::picked(&questions_of(&asked.input), answers)?;
            let said = said_of(&answers);
            return match asks::answer(id, asks::Decision::Answers(Value::Object(answers))) {
                Some(r) => r.map(|_| format!("Answered: {said}.")),
                None => anyhow::bail!("It isn't waiting on that any more."),
            };
        }
        if asks::is_ask_id(id) {
            anyhow::bail!("It isn't waiting on that any more.");
        }
        let (call, reg) = keyed_questions(self, ctx, s, id)?;
        let answers = asks::picked(&call.questions, answers)?;
        let keys = questions::keys(&call.questions, &answers)?;
        crate::launch::press_all(reg.pid, Path::new(&s.cwd), &keys)?;
        Ok(format!("Answered: {}.", said_of(&answers)))
    }

    fn open_calls(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> Vec<String> {
        record(self, ctx, s).map(|p| open_calls(&p)).unwrap_or_default()
    }

    /// Its Bash tool's shells, background ones included, are the session process's children.
    fn runs_its_commands(&self) -> bool {
        true
    }

    /// Set in its Bash tool's shells and kept by what they start: an eval's driver an agent
    /// started on its own (`start_new_session`) and left to launchd still had it, and so did
    /// each `claude -p` its judge ran (2.1.296).
    fn session_var(&self) -> Option<&'static str> {
        Some("CLAUDE_CODE_SESSION_ID")
    }

    fn fork(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, name: Option<&str>) -> anyhow::Result<crate::harness::Typed> {
        let mut typed = fork_as(ctx.account, &shell_word(&resume_from(ctx.account, s)), &crate::start::new_session_id(), "", name, None, None);
        if moved_across_accounts(ctx.account, s, home_of_account) {
            typed.env.push(disable_account_dialog_env());
        }
        Ok(typed)
    }

    /// A background job under the account's service, whichever way the session runs: Claude
    /// Code copies the conversation from its transcript (`fork_command`).
    fn fork_background(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, cwd: &Path, prompt: &str, name: Option<&str>) -> anyhow::Result<Option<String>> {
        let moved = moved_across_accounts(ctx.account, s, home_of_account);
        let command = fork_command(ctx.account, &shell_word(&resume_from(ctx.account, s)), prompt, name, None, None, &bg_env(ctx.env, moved));
        let extra = moved.then_some((DISABLE_ACCOUNT_DIALOG_VAR, "1"));
        let (_, id) = start_background_env(ctx.account, cwd, &command, extra.as_slice())?;
        Ok(id.map(|id| Session::key_for(Harness::Claude, &ctx.account.name, &id)))
    }

    /// Codealong runs the copy (claude-agent-acp), whose SDK writes it without running a turn,
    /// cut at the last message before your prompt (`conversation::fork_point_before`); before your
    /// answers to an `AskUserQuestion`, at the message that asked. Claude Code, resuming a copy
    /// whose last call has no result, gives it one, "[Tool call interrupted: the session ended
    /// before this call's result was recorded…]", and the agent goes on with the call's questions
    /// in mind (2.1.326, Haiku 5.5, 2026-11-17). Rewind to this question asks you for the answers
    /// first, and the copy goes on with them rather than asking again. A
    /// background job can't cut one: `--resume-session-at` is for print mode only (2.1.305's
    /// help). The copy goes on in the folder its transcript was started in, which is where the
    /// SDK looks for the transcript, as `--resume` does. What's copied is the transcript the
    /// conversation was read from, which for a copy not yet written is the one it continues.
    /// A point the adapter doesn't find is refused before anything is copied, and said in words
    /// of what it was: a cut anywhere else would leave out what came between, a call's result or
    /// a prompt of yours, with nothing to say so.
    fn fork_from(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, cwd: &Path, cursor: u64, prompt: &str, name: Option<&str>) -> anyhow::Result<Option<String>> {
        let path = record(self, ctx, s)?;
        let through = conversation::fork_point_before(&path, cursor)?.ok_or_else(|| crate::harness::nothing_before(Harness::Claude))?;
        let cwd = transcript_cwd(&path).map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(|| cwd.to_path_buf());
        let id = path.file_stem().and_then(|n| n.to_str()).unwrap_or(&s.id);
        let dir = path.parent();
        let title = name.map(str::trim).filter(|t| !t.is_empty());
        let key = match crate::acp::fork(ctx.account, id, &cwd, &conversation::resent(&path, cursor, prompt), Some(&through), title, |copy_id| {
            // Fallback when session/set_title is refused or times out: stamp custom-title onto the
            // forked transcript before the first prompt is sent.
            if let (Some(dir), Some(title)) = (dir, title) {
                name_fork_transcript(dir, copy_id, title);
            }
        }) {
            // claude-agent-acp 0.81.2 answers "Invalid params: Fork point message <id> was not
            // found in session <id>" (checked 2026-10-20).
            Err(e) if e.to_string().contains(&format!("{through} was not found")) => Err(anyhow::anyhow!(
                "Claude Code can't go back to just before that message: what comes before it isn't in the conversation as the session has it now. It's on a part the session went back from, or comes after a message sent while the agent worked that it hasn't answered yet. Edit another message instead."
            )),
            got => got,
        }?;
        Ok(Some(key))
    }

    /// `--resume` takes a transcript's path as well as a session's ID (2.1.287), from any
    /// account's folder, and the copy is written under the account that runs it. Another org's
    /// account goes on with it, signed thinking blocks and all (checked 2026-10-02: a Sonnet
    /// conversation from one org's account, resumed under another's in a terminal and with
    /// `-p`). Its first reply there reads the whole conversation uncached, since a prompt cache
    /// is its org's own.
    fn move_to(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, to: &AccountCfg, prompt: &str, model: Option<&str>, effort: Option<&str>) -> anyhow::Result<crate::harness::Typed> {
        let mut typed = fork_as(to, &crate::util::sh_quote(&self.newest_record(ctx, s)?.to_string_lossy()), &crate::start::new_session_id(), prompt, move_name(s), model, effort);
        // A bot's session moved goes on as the bot's, with its tools.
        typed.input = typed.input.replacen(" --resume ", &format!("{} --resume ", tools_args(crate::bots::tools::BotTools::of(s).as_ref())), 1);
        typed.env.push(disable_account_dialog_env());
        Ok(typed)
    }

    fn supports_edit_from(&self) -> bool { true }
    fn supports_move_folder(&self) -> bool { true }
    fn takes_between_steps(&self) -> bool { true }
    fn rename_support(&self) -> crate::harness::RenameSupport { crate::harness::RenameSupport::All }
    fn name_kept(&self) -> &'static str { "Claude Code keeps it with the session, for its terminal and /resume." }
    fn app_label(&self) -> &'static str { "Claude app" }

    fn moves_accounts(&self) -> bool {
        true
    }

    /// Anthropic's API, which a Claude.ai sign-in uses. An account sent elsewhere
    /// (`ANTHROPIC_BASE_URL`, Bedrock, Vertex) is tried here all the same: a Mac that reaches
    /// one after a sleep reaches the other.
    fn api_address(&self) -> Option<&'static str> {
        Some("api.anthropic.com:443")
    }

    /// A background job takes the transcript's path too: `--bg --resume <path> --fork-session`
    /// under the other account starts a job there that goes on from it (checked on 2.1.287,
    /// 2026-10-02), its session ID the service's choice, as any `--bg` start's is.
    fn move_to_background(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, to: &AccountCfg, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>) -> anyhow::Result<Option<String>> {
        let command = fork_command(to, &crate::util::sh_quote(&self.newest_record(ctx, s)?.to_string_lossy()), prompt, move_name(s), model, effort, &bg_env(ctx.env, true));
        // A bot's session moved goes on as the bot's, with its tools.
        let command = command.replacen(" --resume ", &format!("{} --resume ", tools_args(crate::bots::tools::BotTools::of(s).as_ref())), 1);
        let (_, id) = start_background_env(to, cwd, &command, &[(DISABLE_ACCOUNT_DIALOG_VAR, "1")])?;
        Ok(id.map(|id| Session::key_for(Harness::Claude, &to.name, &id)))
    }

    /// Copies the full `.jsonl` transcript into `to`'s `projects/` directory under a fresh session
    /// ID and adopts it into `to`'s `claude-agent-acp` process so Codealong-hosted Claude → Claude
    /// moves preserve the entire conversation losslessly (including model/effort switches).
    fn move_to_codealong(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, to: &AccountCfg, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>, author: Option<crate::acp::QueueAuthor>) -> anyhow::Result<String> {
        let src = self.newest_record(ctx, s)?;
        let new_id = crate::start::new_session_id();
        let adopt_cwd = transcript_cwd(&src).map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(|| cwd.to_path_buf());
        let dest = start::copy_transcript_for_account(&src, &to.home_path(), &new_id, move_name(s))?;
        match crate::acp::adopt_status(to, &new_id, &adopt_cwd, prompt, model, effort, author) {
            Ok(key) => Ok(key),
            Err((e, adopted)) => {
                // Only remove the copied transcript when pickup never succeeded; once `adopt`
                // resumed and persisted `new_id` (e.g. plain Stop or option-tuning error), the
                // target `.jsonl` must stay on disk so later sends and restarts can resume it.
                if !adopted {
                    let _ = std::fs::remove_file(&dest);
                }
                Err(e)
            }
        }
    }

    /// Claude Code goes on with a session in whatever folder `--resume` runs in, as itself: its
    /// transcript stays where it was, in the first folder's project, and its lines say the
    /// folder it's in now (checked on 2.1.289, 2026-10-05, a session that had been a background
    /// job too). The folder it may still read comes before `--resume`, whole, so it takes
    /// nothing after it.
    fn move_folder(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, keep: Option<&Path>, prompt: &str) -> anyhow::Result<crate::harness::Typed> {
        let (input, mut env) = claude_resume_input(ctx.account, &resume_args(ctx.account, s, home_of_account), prompt, None, None, crate::bots::tools::BotTools::of(s).as_ref());
        let input = match keep {
            Some(dir) => input.replacen(" --resume ", &format!(" --add-dir={} --resume ", crate::util::sh_quote(&dir.to_string_lossy())), 1),
            None => input,
        };
        env.push((crate::start::SESSION_VAR.to_string(), s.key.clone()));
        if moved_across_accounts(ctx.account, s, home_of_account) {
            env.push(disable_account_dialog_env());
        }
        Ok(crate::harness::Typed { input, env, key: Some(s.key.clone()) })
    }

    /// As itself, unless a background job has had it (`resume_job_command`); the roster says which.
    fn move_folder_background(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, cwd: &Path, keep: Option<&Path>, prompt: &str) -> anyhow::Result<Option<String>> {
        let (from, name) = resume_job_from(ctx.account, s, home_of_account);
        let moved = moved_across_accounts(ctx.account, s, home_of_account);
        let command = resume_job_command(ctx.account, &from, name, keep, prompt, None, None, crate::bots::tools::BotTools::of(s).as_ref(), &bg_env(ctx.env, moved));
        let extra = moved.then_some((DISABLE_ACCOUNT_DIALOG_VAR, "1"));
        let (_, id) = start_background_env(ctx.account, cwd, &command, extra.as_slice())?;
        Ok(id.map(|id| Session::key_for(Harness::Claude, &ctx.account.name, &id)))
    }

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

    /// A background job stops under its account's service, which keeps the conversation
    /// (`claude stop <job>`).
    fn stop(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> anyhow::Result<String> {
        let Some(command) = s.attach_command.as_deref().and_then(|attach| stop_command(ctx.account, attach)) else {
            anyhow::bail!("It isn't a background job, so it closes with its terminal.");
        };
        command.run(std::time::Duration::from_secs(30)).map_err(|why| anyhow::anyhow!("Couldn't stop the job: {why}"))?;
        Ok(format!("Stopped “{}”. Its conversation is kept and resumes like any other.", s.title))
    }

    /// Names it as Claude Code's `/rename` does (`name_transcript`). A running session reads the
    /// name back the next time it reads the end of its transcript, after about 32 KB of its own
    /// writes, at a compaction or as it exits, and goes by it from then on, its terminal's title
    /// too (2.1.285's code, which says other processes may write it). It reads the last 64 KB, so
    /// a name further back by then isn't taken up: that session goes on by its own title, and the
    /// board by the name (`names::kept_name`). A job with no conversation of its own yet gets it in
    /// the transcript it goes on from as well, which the board reads for it until then.
    fn rename(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, name: &str) -> anyhow::Result<Vec<PathBuf>> {
        let dirs: Vec<PathBuf> = std::fs::read_dir(ctx.account.home_path().join("projects")).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        // A fork that hasn't written its own transcript borrows its parent's via `continues`;
        // writing to `continues` would rename the original session instead of the fork.
        let is_fork = s.origin.as_ref().is_some_and(|o| o.how == crate::model::OriginHow::Fork);
        let ids = std::iter::once(s.id.as_str()).chain(s.continues.as_deref().filter(|_| !is_fork));
        let paths: Vec<PathBuf> = ids.flat_map(|id| dirs.iter().map(move |d| d.join(format!("{id}.jsonl")))).filter(|p| p.is_file()).collect();
        if paths.is_empty() {
            anyhow::bail!("“{}” has no transcript yet to keep a name in: Claude Code writes one at its first prompt.", s.title);
        }
        for p in &paths {
            name_transcript(p, name)?;
        }
        Ok(paths)
    }

    fn deletes(&self) -> bool {
        true
    }

    /// Deletes what Claude Code keeps of it (delete.rs), as its own cleanup would. Not a session
    /// of the Claude app, which keeps its sessions itself.
    fn delete(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> anyhow::Result<String> {
        if s.surface == crate::model::Surface::App {
            anyhow::bail!("“{}” is the Claude app's, which keeps no way for another program to delete it.", s.title);
        }
        if delete::delete_files(&ctx.account.home_path(), &s.id)?.is_empty() {
            anyhow::bail!("Claude Code has no record of “{}” to delete.", s.title);
        }
        Ok("Claude Code's record of it is deleted.".into())
    }

    /// Escape, Claude Code's own interrupt: pressed in the terminal it runs in, or, for a
    /// background job, through its account's service.
    fn interrupts(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> bool {
        keys_reach(ctx, s)
    }

    /// Its send-now key, typed after the prompt where keys reach it (`sends_now_with`). A
    /// Claude app session takes messages only on its socket, where `priority: "now"` waits for
    /// a running command as `next` does, then ends the turn and starts another on the message.
    fn steers(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> bool {
        keys_reach(ctx, s)
    }

    fn sends_now_with(&self) -> Option<&'static str> {
        Some(SEND_NOW)
    }

    /// By the `enqueue` its transcript gets as the box takes the message while a turn runs.
    fn queued_as(&self, account: &crate::config::AccountCfg, s: &crate::model::Session, text: &str, since: i64) -> Option<String> {
        transcript::queued_as(&self.records(account, s).into_iter().next()?, text, since)
    }

    /// Its send-now key pressed with nothing in the box, as the hint under what it holds in its
    /// terminal offers: in the terminal it runs in, or a background job's through its account's
    /// service. That stops the step it's on as Escape does, a running command cut short, and its
    /// turn goes on with everything it holds (2.1.307, a background job, 2026-10-21), where the
    /// key after a prompt typed moves the command to the background instead. Something typed into
    /// a terminal's box and not sent would go too.
    fn steer_queued(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, id: &str) -> anyhow::Result<String> {
        if !s.queued.iter().any(|m| m.id == id) {
            anyhow::bail!("Claude Code doesn't hold that message any more: its turn has taken it in.");
        }
        let home = ctx.account.home_path();
        let registry = session_entry(&home, s).ok_or_else(|| anyhow::anyhow!("It isn't running any more."))?;
        press_in(&home, s, &registry, crate::launch::Key::Keys(SEND_NOW), "Send it now from there.")?;
        let held = s.queued.len();
        Ok(if held > 1 { format!("“{}” takes the {held} messages it held now, stopping the step it was on.", s.title) } else { format!("“{}” takes it now, stopping the step it was on.", s.title) })
    }

    /// It stops the step the turn is on, as Escape does (`steer_queued`).
    fn steer_queued_stops(&self) -> bool {
        true
    }

    /// ↑ in its box, which gives back everything of yours it holds, emptied with keys that don't
    /// stop the turn, and the others typed in again (unqueue.rs): in the terminal it runs in, or a
    /// background job's through its account's service. Only while its turn runs and asks you
    /// nothing, since a question or a prompt to allow takes ↑ as its own. A draft typed into a
    /// terminal's box and not sent is emptied with them.
    fn remove_queued(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, id: &str) -> anyhow::Result<crate::harness::Unqueued> {
        if !s.queued.iter().any(|m| m.id == id) {
            anyhow::bail!("Claude Code doesn't hold that message any more: its turn has taken it in.");
        }
        let home = ctx.account.home_path();
        let registry = session_entry(&home, s).ok_or_else(|| anyhow::anyhow!("It isn't running any more."))?;
        match registry.status.as_str() {
            "busy" => {}
            "waiting" => anyhow::bail!("{} waits on you in its terminal, which would take ↑ as an answer: answer it first.", crate::send::quoted(&s.title)),
            _ => anyhow::bail!("Its turn has ended, so it has taken in what it held."),
        }
        let way = if s.attach_command.is_some() {
            let job = registry.job_id.ok_or_else(|| anyhow::anyhow!("Claude Code didn't record which job it is."))?;
            let socket = daemon_socket(&home).ok_or_else(|| anyhow::anyhow!("Its account's background service isn't running."))?;
            unqueue::Way::Job { socket, key_file: home.join("daemon/control.key"), job }
        } else {
            let pid = s.pid.ok_or_else(|| anyhow::anyhow!("It isn't running any more."))?;
            let Some(host) = crate::launch::terminal_host(pid, Path::new(&s.cwd))? else {
                anyhow::bail!("It isn't in a terminal Codealong can press keys in ({}). Take it out there: ↑ brings back what it holds.", crate::launch::presses_keys_in());
            };
            unqueue::Way::Tab { host, pid, cwd: PathBuf::from(&s.cwd) }
        };
        unqueue::remove(&mut unqueue::Live { path: record(self, ctx, s)?, way }, &s.title, id)
    }

    /// Presses Escape only while its own record says a turn is running: busy, or waiting on a
    /// prompt, which Escape answers No to, ending the turn. With nothing running, an Escape would
    /// go to whatever the terminal shows then (two in a row open Claude Code's rewind).
    fn interrupt(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> anyhow::Result<String> {
        let home = ctx.account.home_path();
        let registry = session_entry(&home, s).ok_or_else(|| anyhow::anyhow!("It isn't running any more."))?;
        if !matches!(registry.status.as_str(), "busy" | "waiting") {
            anyhow::bail!("Its turn has already ended.");
        }
        press_in(&home, s, &registry, crate::launch::Key::Escape, "Open it to stop it there.")?;
        Ok(format!("Stopped “{}”.", s.title))
    }

    /// Through its account's service, in one attach: a Haiku job took Shift+Tab that way, its
    /// footer going from Bypass to "auto mode on", then two more to "accept edits on", and its
    /// next prompt was written `acceptEdits` (2.1.325, 2026-11-13).
    fn press_in_job(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, keys: &[crate::launch::Key]) -> Option<anyhow::Result<()>> {
        s.attach_command.as_ref()?;
        let home = ctx.account.home_path();
        Some(session_entry(&home, s).ok_or_else(|| anyhow::anyhow!("It isn't running any more.")).and_then(|r| press_in_job_of(&home, &r, keys)))
    }

    fn app(&self) -> &'static str {
        "the Claude app"
    }

    /// A terminal session opens in its tab, a background job by attaching, one that isn't
    /// running by resuming; the Claude app continues any of them for the account it's signed
    /// into, and opens its own.
    fn targets(&self, s: &Session, o: &crate::harness::Opens) -> Vec<crate::model::Target> {
        use crate::model::Surface;
        let (term, who) = (o.term, o.who.clone());
        let mut t = Vec::new();
        match s.surface {
            Surface::Cli if s.live => {
                if s.attach_command.is_some() {
                    t.push(o.way(s, "attach", "terminal", format!("Attach in {term}"), format!("{who} · runs in the background"), true, false));
                } else {
                    let verb = if o.respond { "Respond in" } else { "Show in" };
                    t.push(o.way(s, "focus", "terminal", format!("{verb} {}", o.shown_in(s)), who.clone(), true, false));
                }
                // The app shows a running session and sends it what you type there through its
                // Remote Control, as it runs on here; without one it can't take it while it runs.
                if o.first && s.app_account {
                    let (why, off) = if s.remote_control.is_some() { (who, false) } else { ("Needs Remote Control (/remote-control)".to_string(), true) };
                    t.push(o.way(s, "claude-app", "app", "Open in Claude app".into(), why, false, off));
                }
            }
            Surface::Cli => {
                t.push(o.way(s, "resume", "terminal", format!("Resume in {term}"), who.clone(), true, false));
                // Only the account the Claude app is signed into can continue there.
                if o.first && s.app_account {
                    t.push(o.way(s, "claude-app", "app", "Continue in Claude app".into(), who, false, false));
                }
            }
            Surface::App => {
                let verb = if o.respond { "Respond in" } else { "Open in" };
                t.push(o.way(s, "claude-app", "app", format!("{verb} Claude app"), who.clone(), true, false));
                if o.first {
                    let (why, busy) = if s.live { ("Live in the Claude app".to_string(), true) } else { (who, false) };
                    t.push(o.way(s, "resume", "terminal", format!("Resume in {term}"), why, false, busy));
                }
            }
        }
        t
    }

    fn open(&self, s: &Session, action: &str) -> anyhow::Result<()> {
        match action {
            "claude-app" => crate::launch::open_url(&match s.remote_control.as_deref().filter(|_| s.live) {
                Some(id) => app::remote_control_url(id),
                None => app::claude_app_url(&s.id),
            }),
            other => anyhow::bail!("Unknown action {other:?}"),
        }
    }

    fn app_bundle(&self, action: &str) -> Option<&'static str> {
        (action == "claude-app").then_some(app::BUNDLE_ID)
    }

    fn search_files(&self, account: &AccountCfg, since: i64) -> Vec<(PathBuf, String, i64)> {
        let files = transcript_files(&account.home_path(), since, &HashSet::new());
        files
            .into_iter()
            .map(|(p, m)| {
                let key = Session::key_for(Harness::Claude, &account.name, file_name(&p).trim_end_matches(".jsonl"));
                (p, key, m)
            })
            .collect()
    }

    fn records_tokens(&self) -> bool {
        true
    }

    /// Every transcript, and its subagents' logs under its session's key: their calls are the
    /// session's.
    fn token_files(&self, account: &AccountCfg) -> Vec<crate::ledger::TokenFile> {
        let mut out = Vec::new();
        for (p, _) in transcript_files(&account.home_path(), 0, &HashSet::new()) {
            let id = file_name(&p).trim_end_matches(".jsonl").to_string();
            let key = Session::key_for(Harness::Claude, &account.name, &id);
            out.extend(subagent_logs(&p, &id).into_iter().map(|log| crate::ledger::TokenFile::new(log, key.clone())));
            out.push(crate::ledger::TokenFile::new(p, key));
        }
        out
    }

    fn token_use(&self, line: &[u8], state: &mut crate::ledger::TokenState) -> Option<crate::ledger::TokenUse> {
        transcript::token_use(line, state)
    }

    fn turn_step(&self, line: &[u8], state: &mut crate::turns::State) -> Option<crate::turns::Came> {
        turns::turn_step(line, state)
    }

    /// What you typed, and what the agent replied.
    fn prose(&self, line: &[u8]) -> Option<(i64, bool, String)> {
        let has = |needle: &[u8]| memchr::memmem::find(line, needle).is_some();
        if !has(br#""type":"user""#) && !has(br#""type":"assistant""#) {
            return None;
        }
        let v: Value = serde_json::from_slice(line).ok()?;
        let at = v.get("timestamp").and_then(Value::as_str).and_then(parse_rfc3339_ms).unwrap_or(0);
        typed_text(&v).map(|t| (at, true, t)).or_else(|| reply_text(&v).map(|t| (at, false, t)))
    }

    /// Typed text goes through the same path as a prompt argument: `@"<path>"` attaches a file.
    fn typed_attachments(&self) -> crate::attachments::Style {
        crate::attachments::Style::Mention
    }

    /// `!` at the start of its box is bash mode, a paste led by one too (.claude/rules/claude-send.md).
    fn typed_shell_commands(&self) -> bool {
        true
    }

    /// A prompt Claude Code took back may be in its input box again, where what's typed would
    /// be added to it and both go as one prompt.
    fn clears_before_typing(&self, account: &AccountCfg, s: &Session) -> bool {
        last_prompt_taken_back(account, s)
    }

    /// Every live session listens on a socket for other sessions' messages.
    fn takes_messages(&self) -> bool {
        true
    }

    fn would_hold_messages(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> bool {
        let registry = session_entry(&ctx.account.home_path(), s);
        holds_in(live_mode(ctx.account, s, registry.as_ref()).as_deref())
    }

    /// What a window types to resume it in a terminal: a bot's session now goes on with its own
    /// tools (bots/tools.rs), as a resume from Codealong does; any other as its record says.
    fn resume_typed(&self, account: &AccountCfg, s: &Session) -> Option<String> {
        let Some(tools) = crate::bots::tools::BotTools::of(s) else { return s.resume_command.clone() };
        s.resume_command.as_ref()?;
        Some(claude_resume_input(account, &resume_args(account, s, home_of_account), "", None, None, Some(&tools)).0.trim_end().to_string())
    }

    fn resume_env(&self, account: &AccountCfg, s: &Session) -> Vec<(String, String)> {
        if moved_across_accounts(account, s, home_of_account) {
            vec![disable_account_dialog_env()]
        } else {
            Vec::new()
        }
    }

    fn resume(&self, account: &AccountCfg, s: &Session, ask: &crate::harness::StartAsk) -> anyhow::Result<(String, Vec<(String, String)>)> {
        let (input, mut env) = claude_resume_input(account, &resume_args(account, s, home_of_account), ask.prompt, ask.model, ask.effort, ask.tools);
        if moved_across_accounts(account, s, home_of_account) {
            env.push(disable_account_dialog_env());
        }
        Ok((input, env))
    }

    /// A terminal, the background service, the Claude app (`claude://resume` takes a session
    /// the command line started) and Codealong (the ACP session is the Claude session).
    fn resumes_in(&self, place: crate::start::Place) -> bool {
        use crate::start::Place;
        matches!(place, Place::Terminal | Place::Background | Place::ClaudeApp | Place::Codealong)
    }

    /// As itself, unless a background job has had it (`resume_job_command`); the roster says which.
    fn resume_in_background(&self, ctx: &crate::harness::Ctx, s: &Session, cwd: &Path, ask: &crate::harness::StartAsk) -> anyhow::Result<Option<String>> {
        let (from, name) = resume_job_from(ctx.account, s, home_of_account);
        let moved = moved_across_accounts(ctx.account, s, home_of_account);
        let command = resume_job_command(ctx.account, &from, name, None, ask.prompt, ask.model, ask.effort, ask.tools, &bg_env(ctx.env, moved));
        let extra = moved.then_some((DISABLE_ACCOUNT_DIALOG_VAR, "1"));
        let (_, id) = start_background_env(ctx.account, cwd, &command, extra.as_slice())?;
        Ok(id.map(|id| Session::key_for(Harness::Claude, &ctx.account.name, &id)))
    }

    fn app_way(&self) -> Option<crate::send::Route> {
        Some(app::InApp.into())
    }

    /// `/model <name>` switches the session alone; its picker, `/model` with no name, saves the
    /// pick as the default for new sessions too (2.1.280: "Set model to `opus[1m]
    /// (claude-opus-5-5[1m])`" against "… and saved as your default for new sessions").
    fn model_command(&self) -> Option<&'static str> {
        Some("/model")
    }

    /// `/effort <level>` sets the session's level, and saves low to xhigh as the account's
    /// default for its model too, which `type_switch` puts back (2.1.299).
    fn effort_command(&self) -> Option<&'static str> {
        Some("/effort")
    }

    /// Both are commands its terminal runs at once while a turn runs, rather than holding them
    /// for after it as it holds a prompt (`immediate`, 2.1.322), and the turn's next step goes
    /// on the model and level they set: switch.rs (`typed`) says what they show and save then.
    fn switches_mid_turn(&self) -> bool {
        true
    }

    fn mode(&self, id: &str) -> Option<crate::model::SessionMode> {
        session_mode(id)
    }

    /// The question Claude Code asks before a switch, answered, and the defaults `/model` and
    /// `/effort` saved put back: `switch::typed`. What the command says is in the session's own
    /// transcript, not one whose conversation it `continues`.
    fn type_switch(&self, account: &crate::config::AccountCfg, session: &crate::model::Session, to: crate::harness::Switch, text: &str, typ: &mut dyn FnMut(&str) -> anyhow::Result<bool>) -> anyhow::Result<Option<crate::harness::Switched>> {
        switch::typed(account, session, &|| transcripts_named(&account.home_path(), &session.id), to, text, typ)
    }

    /// `/exit` asks what to do with the worktree the session made, or removes it when nothing in
    /// it would be lost, before the process ends (`transcript::own_worktree`).
    fn exit_command(&self) -> Option<&'static str> {
        Some("/exit")
    }

    /// `/exit` asks of commits counted from where the worktree started, pushed and landed ones
    /// too, of every worktree a `WorktreeCreate` hook made, clean or not, and of one whose HEAD
    /// went on to another branch: answered by its dialog's Keep (`exiting::keep`).
    fn exit_keep(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> anyhow::Result<()> {
        exiting::keep(ctx, s)
    }

    /// The background service (`claude daemon run`) keeps spare processes ready for the next
    /// job, each in a pty host of its own (`claude bg-pty-host --bg-pty-host <sock> … --bg-spare
    /// <sock>`, its spare `claude bg-spare --bg-spare <sock>`), and a job runs in a spare it
    /// claimed. With the service gone, launchd is their parent, and nothing claims them again
    /// (2.1.296).
    fn leftover(&self, command: &str) -> bool {
        command.split_whitespace().any(|w| w == "--bg-spare" || w == "--bg-pty-host")
    }

    /// A loop's next tick or a check it scheduled (`ScheduleWakeup`, `CronCreate`), which its
    /// process holds, by every transcript it has: wakeups.rs.
    fn wakes_at(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, since: i64, now: i64) -> Option<i64> {
        wakeups::next_wakeup(&self.records(ctx.account, s), since, now)
    }

    /// A Code session the Claude app starts without a folder runs in a scratch workspace it
    /// makes for it.
    fn chats(&self) -> Option<(PathBuf, &'static str)> {
        Some((app::scratch_dir(), "Claude app chats"))
    }

    /// `/private/tmp/claude-<uid>/<encoded cwd>/<session id>/scratchpad`, which Claude Code makes
    /// for each session, and a background job's own folder, `<home>/jobs/<job>/`
    /// (`registry::job_folder_owner`).
    fn scratch_owner(&self, path: &Path) -> Option<String> {
        let s = path.to_string_lossy();
        let scratchpad = || {
            let rest = s.strip_prefix("/private/tmp/").or_else(|| s.strip_prefix("/tmp/"))?;
            let mut parts = rest.split('/');
            if !parts.next()?.starts_with("claude-") {
                return None;
            }
            let _cwd = parts.next()?;
            let id = parts.next()?;
            let is_uuid = id.len() == 36 && id.chars().filter(|c| *c == '-').count() == 4;
            (parts.next()? == "scratchpad" && is_uuid).then(|| id.to_string())
        };
        scratchpad().or_else(|| registry::job_folder_owner(path))
    }

    /// A tool's result is a `user` line of its own.
    fn output_marks(&self) -> &'static [&'static str] {
        &["\"type\":\"tool_result\""]
    }

    /// Every line has the folder its shell was in.
    fn folder_marks(&self) -> &'static [&'static str] {
        &["\"cwd\":\""]
    }

    fn pr_needles(&self) -> &'static [&'static str] {
        &["\"gitOperation\"", "\"pr-link\""]
    }


    fn pr_made(&self, line: &str) -> Option<(String, i64)> {
        transcript::pr_made(line)
    }

    fn pushed(&self, line: &str) -> Option<(String, i64)> {
        transcript::pushed(line)
    }

    fn artifact_needles(&self) -> &'static [&'static str] {
        &conversation::ARTIFACT_NEEDLES
    }

    fn artifact_made(&self, line: &str) -> Option<crate::model::Artifact> {
        conversation::artifact_made(line)
    }

    /// An artifact is one page at `/artifact/<base58>`, as Claude Code writes what it published,
    /// and at `/code/artifact/<uuid>`, as the Claude app writes one you comment on or look at.
    fn same_page(&self, made: &str, link: &str) -> bool {
        conversation::same_artifact(made, link) || crate::artifacts::same_address(made, link)
    }

    // ---- Starting a session ----

    fn models(&self, _account: &AccountCfg) -> Vec<crate::start::ModelOption> {
        MODELS.iter().map(|(id, label)| crate::start::ModelOption::new(*id, *label)).collect()
    }

    fn takes_model(&self) -> bool {
        true
    }

    /// The list is its aliases; `--model` takes a model's full name too.
    fn offers_model(&self, _account: &AccountCfg, _model: &str) -> bool {
        true
    }

    fn efforts(&self) -> &'static [(&'static str, &'static str)] {
        &EFFORTS
    }

    fn default_model(&self, account: &AccountCfg) -> Option<String> {
        default_model(account)
    }

    fn default_effort(&self, account: &AccountCfg) -> Option<String> {
        default_effort(account)
    }

    fn settings_path(&self, account: &AccountCfg) -> Option<PathBuf> {
        Some(account.home_path().join("settings.json"))
    }

    /// `-w/--worktree` makes one and chooses its folder, branch and base itself (or a repo's
    /// WorktreeCreate hook does).
    fn makes_worktrees(&self) -> bool {
        true
    }

    /// `--name` on its command line, in a terminal or the background (`start_in_terminal`,
    /// `background_command`). The Claude app's link takes none, and claude-agent-acp 0.114.0 no
    /// title (acp/start_mode.rs `entitle`).
    fn names_at_start(&self, place: crate::start::Place) -> bool {
        matches!(place, crate::start::Place::Terminal | crate::start::Place::Background)
    }

    /// A background job is told to call EnterWorktree before its first edit, and its edits in
    /// the shared checkout are refused until it has, unless the settings say otherwise
    /// (`start::isolates_in_background`).
    fn isolates(&self, account: &AccountCfg, place: crate::start::Place, folder: &Path) -> bool {
        place == crate::start::Place::Background && start::isolates_in_background(&account.home_path(), folder)
    }

    /// The repo's `WorktreeCreate` hooks (`teardown::create_hooks`), which Claude Code runs only
    /// in a folder the account trusts.
    fn setup_worktree(&self, ctx: &crate::harness::Ctx, main: &Path, name: &str) -> Result<Vec<crate::cleanup::Hook>, String> {
        let hooks = teardown::create_hooks(main, name);
        if hooks.is_empty() || trust::trusts(&ctx.account.home_path(), main) {
            return Ok(hooks);
        }
        Err(format!("{} doesn't trust {}, so Codealong won't run its WorktreeCreate hook", ctx.account.name, crate::util::tilde(main)))
    }

    /// The repo's `WorktreeRemove` hooks (`teardown::remove_hooks`), which Claude Code runs only
    /// in a folder the account trusts.
    fn teardown(&self, ctx: &crate::harness::Ctx, main: &Path, worktree: &Path) -> Result<Vec<crate::cleanup::Hook>, String> {
        let hooks = teardown::remove_hooks(main, worktree);
        if hooks.is_empty() || trust::trusts(&ctx.account.home_path(), main) {
            return Ok(hooks);
        }
        Err(format!("{} doesn't trust {}, so Claude Code wouldn't run its WorktreeRemove hook", ctx.account.name, crate::util::tilde(main)))
    }

    /// Trusts the folder for the account (`trust_folder`): Claude Code stops a new session at
    /// its trust prompt in a folder it hasn't trusted, where the default answer quits, and
    /// `--bg` refuses to start there. You chose the folder, as answering the prompt would. A
    /// start goes ahead without it, and Claude Code asks. Codealong's folders of attachments are
    /// trusted too (`start_trusts`), which a start, resume or fork adds (`--add-dir`) when its
    /// prompt has any: from 2.1.326 Claude Code checks an added folder as it does the session's,
    /// `--bg` refusing an untrusted one ("Added folder not trusted") and a terminal start
    /// stopping at a prompt about it, whose No quits. They hold only what Codealong kept there.
    fn before_start(&self, account: &AccountCfg, folder: &Path) {
        let attachments = [crate::attachments::images_dir(), crate::attachments::files_dir()];
        for f in start_trusts(folder, &crate::config::chats_dir(), attachments) {
            if let Err(e) = trust_folder(&account.home_path(), &f) {
                eprintln!("Couldn't trust {} for {}: {e:#}", crate::util::tilde(&f), account.name);
            }
        }
        if let Err(e) = self.sync_chrome_profile(account) {
            eprintln!("Couldn't pair Chrome profile for {}: {e:#}", account.name);
        }
    }

    fn sync_chrome_profile(&self, account: &AccountCfg) -> anyhow::Result<bool> {
        let Some(wanted) = account.chrome_profile.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(false);
        };
        let Ok(profile) = crate::chrome::resolve(wanted) else { return Ok(false) };
        if profile.browser != crate::chrome::Browser::Chrome {
            return Ok(false);
        }
        sync_chrome_profile_in(&account.home_path(), &profile, &crate::chrome::data_dir())
    }

    fn chrome_status(&self, account: &AccountCfg, home: &Path, env: &crate::chrome::Env) -> Option<crate::model::ChromeStatus> {
        let acct_home = crate::util::expand_in(&account.home, home);
        Some(claude_chrome_status(account.chrome_profile.as_deref(), &acct_home, env))
    }

    fn setup_chrome(&self, account: &AccountCfg, kind: crate::model::ChromeSetupKind) -> anyhow::Result<(String, bool)> {
        setup_claude_chrome(account, kind)
    }

    fn browser_events(&self, line: &str, _scope: &str) -> Vec<crate::chrometabs::Event> {
        let Ok(v) = serde_json::from_str::<Value>(line) else { return Vec::new() };
        let Some(parts) = v.pointer("/message/content").and_then(Value::as_array) else { return Vec::new() };
        let at = v.get("timestamp").and_then(Value::as_str).and_then(crate::util::parse_rfc3339_ms).unwrap_or(0);
        let mut out = Vec::new();
        for p in parts {
            match p.get("type").and_then(Value::as_str) {
                Some("tool_use") => {
                    let Some(tool) = p.get("name").and_then(Value::as_str) else { continue };
                    let id = p.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                    let args = p.get("input").cloned().unwrap_or(Value::Null);
                    out.push(crate::chrometabs::Event::Call { id, server: None, tool: tool.to_string(), args });
                }
                Some("tool_result") => {
                    let Some(id) = p.get("tool_use_id").and_then(Value::as_str) else { continue };
                    let text = p.get("content").and_then(crate::chrometabs::text_from_content).unwrap_or_default();
                    let is_error = p.get("is_error").and_then(Value::as_bool) == Some(true);
                    out.push(crate::chrometabs::Event::Result { id: id.to_string(), text, is_error, succeeded: !is_error, at });
                }
                _ => {}
            }
        }
        out
    }

    /// Claude Code takes `session_id` as its own (`--session-id`), so the board knows the
    /// session the moment it appears. `--worktree` takes an optional name, so it goes first:
    /// followed by the prompt it would take the prompt as a name. Attachments go as file
    /// mentions, with their folders added so it can read them without asking; `--add-dir` takes
    /// several folders, so each comes before `--session-id`, which ends it.
    /// A schedule's or a bot's session goes by its name (`--name`) from its first line: Claude Code
    /// writes it as the user's own (`nameSource: "user"`) and never titles it itself (with `--bg`,
    /// 2.1.346).
    fn start_in_terminal(&self, account: &AccountCfg, ask: &crate::harness::StartAsk) -> crate::harness::Typed {
        use crate::start::{FILES_VAR, IMAGES_VAR, PROMPT_VAR, SESSION_VAR};
        let (has_images, _) = crate::attachments::kinds(ask.prompt);
        let has_files = crate::attachments::uses_files_dir(ask.prompt, ask.files_dir);
        let prompt = crate::attachments::expand_in(ask.prompt, ask.images_dir, ask.files_dir, crate::attachments::Style::Mention);
        let prompt = prompt.trim();
        let key = Session::key_for(Harness::Claude, &account.name, ask.session_id);
        let mut input = account.command().to_string();
        let mut env = Vec::new();
        if ask.worktree {
            input.push_str(" --worktree");
        }
        for (has, var, dir) in [(has_images, IMAGES_VAR, ask.images_dir), (has_files, FILES_VAR, ask.files_dir)] {
            if has {
                input.push_str(&format!(" --add-dir \"${var}\""));
                env.push((var.to_string(), dir.to_string_lossy().to_string()));
            }
        }
        input.push_str(&name_arg(ask.name));
        input.push_str(&tools_args(ask.tools));
        input.push_str(&format!(" --session-id {}", ask.session_id));
        env.push((SESSION_VAR.to_string(), key.clone()));
        if let Some(m) = ask.model {
            input.push_str(&format!(" --model '{m}'"));
        }
        if let Some(e) = ask.effort {
            input.push_str(&format!(" --effort {e}"));
        }
        if !prompt.is_empty() {
            input.push_str(&format!(" \"${PROMPT_VAR}\""));
            env.push((PROMPT_VAR.to_string(), crate::start::as_argument(prompt)));
        }
        input.push('\n');
        crate::harness::Typed { input, env, key: Some(key) }
    }

    /// A background session, under the account's background service. Its arguments are quoted
    /// in the command itself: the service the session runs under may start from this shell and
    /// keep its environment, so nothing is handed over in that.
    /// `--bg` runs it under the account's background service.
    fn runs_in_background(&self) -> bool {
        true
    }

    fn background_command(&self, account: &AccountCfg, ask: &crate::harness::StartAsk) -> String {
        format!("{}{}{}{}{}", account.command(), name_arg(ask.name), tools_args(ask.tools), settings_arg(account, ask.env), background_args(ask.prompt, ask.model, ask.effort, ask.worktree, (ask.images_dir, ask.files_dir)))
    }

    fn start_in_background(&self, account: &AccountCfg, cwd: &Path, command: &str) -> anyhow::Result<crate::start::Started> {
        let (job, id) = start_background(account, cwd, command)?;
        Ok(match id {
            Some(id) => crate::start::Started { key: Some(Session::key_for(Harness::Claude, &account.name, &id)), message: None },
            None => crate::start::Started { key: None, message: Some(format!("{} is starting in the background as {job}.", account.name)) },
        })
    }

    /// `claude://code/new` opens the Claude app's new-session page with the folder and prompt
    /// filled in; it takes no model or worktree, which the page has its own choices for.
    fn app_link(&self, folder: &Path, ask: &crate::harness::StartAsk) -> Option<String> {
        let prompt = crate::attachments::expand_in(ask.prompt, ask.images_dir, ask.files_dir, crate::attachments::Style::Mention);
        Some(crate::start::with_param(format!("claude://code/new?folder={}", urlencoding::encode(&folder.to_string_lossy())), "q", prompt.trim()))
    }

    fn start_in_app(&self, _account: &AccountCfg, lane: &str, _folder: &Path, ask: &crate::harness::StartAsk, link: &str) -> anyhow::Result<crate::start::Started> {
        crate::launch::open_url(link)?;
        let message = if ask.prompt.trim().is_empty() { format!("A new Claude app session is open in {lane}.") } else { "Your prompt is waiting in a new Claude app session. Send it from there.".to_string() };
        Ok(crate::start::Started { key: None, message: Some(message) })
    }

    /// The endpoint behind its `/usage`, which turns away calls that come often.
    fn polls_usage(&self, _account: &AccountCfg) -> bool {
        true
    }

    fn read_usage(&self, account: &AccountCfg, now: i64) -> Usage {
        usage::claude(account, now)
    }

    /// Help improve Claude, in the account's privacy settings.
    fn training(&self, account: &AccountCfg) -> crate::training::Training {
        training::read(account)
    }

    fn stop_training(&self, account: &AccountCfg) -> anyhow::Result<()> {
        training::stop(account)
    }

    /// Claude Code's `/limit-reset` has resets of its own, but the usage endpoint offers them
    /// only to Claude Code and claude.ai: asked by Codealong, it answers `ineligible_reason:
    /// "surface"` (claude-code.md).
    fn resets(&self, account: &AccountCfg) -> crate::resets::Resets {
        crate::resets::Resets::none(account, "Anthropic offers Claude Code's limit resets only to Claude Code: run /limit-reset in one of the account's sessions.")
    }

    /// The state file's `oauthAccount`.
    fn local_sign_in(&self, account: &AccountCfg) -> Option<crate::signin::Local> {
        signin::local(account)
    }

    /// Anthropic's profile of the sign-in.
    fn verify_sign_in(&self, account: &AccountCfg) -> Result<crate::signin::Said, crate::signin::NotSaid> {
        signin::verify(account)
    }

    /// Its claude.ai connectors, its own servers and its plugins'.
    fn mcp(&self, account: &AccountCfg) -> crate::mcp::Mcp {
        mcp::read(account)
    }

    fn reader(&self, _wake: crate::harness::Wake) -> Box<dyn crate::harness::Reader> {
        Box::new(Reader::default())
    }
}

impl crate::harness::Base for ClaudeCode {
    fn harness(&self) -> crate::model::Harness {
        crate::model::Harness::Claude
    }
}

impl crate::harness::Conversation for ClaudeCode {}
impl crate::harness::Approvals for ClaudeCode {}
impl crate::harness::Sending for ClaudeCode {}
impl crate::harness::Resuming for ClaudeCode {}
impl crate::harness::Switching for ClaudeCode {}
impl crate::harness::Stopping for ClaudeCode {}
impl crate::harness::Processes for ClaudeCode {}
impl crate::harness::Permissions for ClaudeCode {}
impl crate::harness::Forks for ClaudeCode {}
impl crate::harness::Sides for ClaudeCode {}
impl crate::harness::Renaming for ClaudeCode {}
impl crate::harness::Archiving for ClaudeCode {}

impl crate::harness::Schedules for ClaudeCode {
    /// What its running sessions scheduled inside their processes (wakeups.rs `upcoming`): a
    /// session that isn't running holds nothing, as nothing else fires them.
    fn own_schedules(&self, account: &crate::config::AccountCfg, sessions: &[&crate::model::Session], now: i64) -> Vec<crate::schedules::harnesses::Kept> {
        use crate::schedules::harnesses::{named_by, Kept};
        let live = sessions.iter().filter(|s| s.live && s.pid.is_some());
        live.flat_map(|s| {
            // A process resumed after a recurring job's week doesn't have it.
            let since = s.pid.and_then(crate::procs::proc_start_ms).unwrap_or(0);
            wakeups::upcoming(&s.key, &self.records(account, s), since, now).into_iter().map(move |w| {
                let id = w.job.clone().unwrap_or_else(|| "loop".into());
                let when_words = match (&w.cron, w.recurring) {
                    (Some(cron), true) => crate::schedules::rule::parse(&format!("cron {cron}")).map(|r| crate::schedules::rule::words(&r)).unwrap_or_else(|_| format!("cron {cron}")),
                    (Some(_), false) => "Once".to_string(),
                    (None, _) => "Its loop's next tick".to_string(),
                };
                let lasts = match (w.job.is_some(), w.durable, w.recurring) {
                    (false, _, _) => "Only while its session's process runs: closing it loses the tick.",
                    (true, true, _) => "Saved in its project: it fires while a Claude Code process runs there.",
                    (true, false, true) => "Only while its session's process runs, for a week from when it was made.",
                    (true, false, false) => "Only while its session's process runs: closing it loses the job.",
                };
                Kept {
                    key: format!("{}:{id}", s.key),
                    harness: crate::model::Harness::Claude,
                    account: account.name.clone(),
                    id,
                    kind: if w.job.is_some() { "Cron job".into() } else { "Loop".into() },
                    name: Some(named_by(&w.prompt)).filter(|n| !n.is_empty()).unwrap_or_else(|| s.title.clone()),
                    prompt: w.prompt,
                    when_words,
                    next_at: Some(w.next),
                    paused: false,
                    session: Some(s.key.clone()),
                    folders: Vec::new(),
                    link: None,
                    lasts: lasts.into(),
                    problem: None,
                }
            })
        })
        .collect()
    }
}

impl crate::harness::Starting for ClaudeCode {}
impl crate::harness::Models for ClaudeCode {}
impl crate::harness::Accounts for ClaudeCode {}
impl crate::harness::Limits for ClaudeCode {}
impl crate::harness::Training for ClaudeCode {}
impl crate::harness::Skills for ClaudeCode {}
impl crate::harness::Installing for ClaudeCode {}
impl crate::harness::Search for ClaudeCode {}
impl crate::harness::Ledger for ClaudeCode {}
impl crate::harness::Links for ClaudeCode {}
impl crate::harness::Chrome for ClaudeCode {}

/// claude-agent-acp (`.claude/rules/acp.md`).
impl crate::harness::Acp for ClaudeCode {
    fn launch(&self, account: &crate::config::AccountCfg) -> std::result::Result<(String, Vec<(String, String)>), String> {
        Ok(acp_launch(crate::acp::package_program("claude-agent-acp", Harness::Claude)?, &account.home_path()))
    }

    /// claude-agent-acp hands `_meta.claudeCode.options` to the Claude Agent SDK as the query's
    /// options, after its own. `perTaskStopAffordance` has Claude Code's interrupt (a Stop,
    /// `session/cancel`) end only the turn, leaving running the agents it started in the
    /// background; without it they're killed with the turn (2026-12-08: a Stop while a turn was
    /// held open for its background agent ended the agent). The adapter still stops background
    /// workflows after the interrupt (`stopsWorkflowsOnCancel`), `.claude/rules/acp.md`.
    fn session_meta(&self) -> Option<Value> {
        Some(serde_json::json!({ "claudeCode": { "options": { "perTaskStopAffordance": true } } }))
    }

    /// `claude-agent-acp` >= 0.81.2 honors `_meta.steering.idleBehavior = "promptRequired"`
    /// (v0.63.0 ignores `_meta` and starts an untracked detached turn when idle).
    fn steer_prompt_required(&self) -> Option<(&'static str, (u64, u64, u64))> {
        Some(("@agentclientprotocol/claude-agent-acp", (0, 81, 2)))
    }
}


/// Pairs `account_home`'s Claude Code state file with `profile`'s Claude in Chrome extension
/// `bridgeDeviceId`, read from `chrome_data_dir/<profile.dir>/Local Extension Settings/`.
fn sync_chrome_profile_in(account_home: &Path, profile: &crate::chrome::Profile, chrome_data_dir: &Path) -> anyhow::Result<bool> {
    let Some(dev) = crate::chrometabs::profile_bridge_device_in(chrome_data_dir, &profile.dir) else {
        return Ok(false);
    };
    let name = dev.display_name.as_deref().unwrap_or(&profile.name);
    trust::pair_chrome_device(account_home, &dev.device_id, name)
}

const CLAUDE_STORE_URL: &str = "https://chromewebstore.google.com/detail/fcoeoabgfenejglbffodgkkbkcdhcgfn";
const CLAUDE_NATIVE_HOSTS: [&str; 2] = ["com.anthropic.claude_code_browser_extension", "com.anthropic.claude_browser_extension"];

fn claude_native_host_state(chrome_root: &Path) -> crate::chrome::NativeHostState {
    use crate::chrome::NativeHostState;
    let mut best = NativeHostState::Missing;
    for h in CLAUDE_NATIVE_HOSTS {
        match crate::chrome::native_host_state_in(chrome_root, h) {
            NativeHostState::Present => return NativeHostState::Present,
            NativeHostState::Unverified => best = NativeHostState::Unverified,
            NativeHostState::Missing => {}
        }
    }
    best
}

fn claude_native_host_blocker(state: crate::chrome::NativeHostState) -> Option<crate::model::ChromeStatus> {
    use crate::chrome::NativeHostState;
    use crate::model::{ChromeState, ChromeStatus};
    match state {
        NativeHostState::Present => None,
        NativeHostState::Missing => Some(ChromeStatus {
            state: ChromeState::NeedsSetup,
            label: "Native host missing".into(),
            detail: "Claude in Chrome’s native host isn’t registered yet. Run claude --chrome once or open the Claude app.".into(),
            setup: None,
            setup_label: None,
        }),
        NativeHostState::Unverified => Some(ChromeStatus {
            state: ChromeState::NeedsSetup,
            label: "Native host unverified".into(),
            detail: "Couldn’t verify Claude in Chrome’s native host registration. Run claude --chrome once to confirm.".into(),
            setup: None,
            setup_label: None,
        }),
    }
}

fn claude_chrome_status(wanted: Option<&str>, account_home: &Path, env: &crate::chrome::Env) -> crate::model::ChromeStatus {
    use crate::chrome::Browser;
    use crate::model::{ChromeState, ChromeStatus};
    if !env.remote.chrome_installed {
        return ChromeStatus {
            state: ChromeState::NotConfigured,
            label: "Chrome not installed".into(),
            detail: "Install Google Chrome to drive browser tabs with Claude in Chrome.".into(),
            setup: None,
            setup_label: None,
        };
    }
    let wanted = wanted.map(str::trim).filter(|s| !s.is_empty());
    if let Some(w) = wanted {
        let Some(p) = crate::chrome::find(&env.profiles, w) else {
            return ChromeStatus {
                state: ChromeState::NeedsSetup,
                label: "Profile missing".into(),
                detail: format!("Chrome has no profile named “{w}”. Pick one in Edit."),
                setup: None,
                setup_label: None,
            };
        };
        if p.browser != Browser::Chrome {
            return ChromeStatus {
                state: ChromeState::NotConfigured,
                label: "Aside profile".into(),
                detail: format!("Pages open in Aside’s {} profile; Claude in Chrome uses Google Chrome.", p.name),
                setup: None,
                setup_label: None,
            };
        }
        return claude_profile_chrome_status(p, account_home, env);
    }
    claude_unpicked_chrome_status(account_home, env)
}

fn claude_profile_chrome_status(p: &crate::chrome::Profile, account_home: &Path, env: &crate::chrome::Env) -> crate::model::ChromeStatus {
    use crate::chrome::ExtensionState;
    use crate::model::{ChromeSetupKind, ChromeState, ChromeStatus};
    match crate::chrome::extension_state_in(&env.data_dir, &p.dir, &crate::chrometabs::EXTENSIONS) {
        ExtensionState::Missing => ChromeStatus {
            state: ChromeState::NeedsSetup,
            label: "Extension not installed".into(),
            detail: format!("Claude in Chrome isn’t installed in Chrome’s {} profile.", p.name),
            setup: Some(ChromeSetupKind::InstallExtension),
            setup_label: Some("Install extension".into()),
        },
        ExtensionState::Disabled => ChromeStatus {
            state: ChromeState::NeedsSetup,
            label: "Extension disabled".into(),
            detail: format!("Claude in Chrome is disabled in Chrome’s {} profile. Turn it on in chrome://extensions.", p.name),
            setup: Some(ChromeSetupKind::InstallExtension),
            setup_label: Some("Open extensions".into()),
        },
        ExtensionState::Enabled => {
            if let Some(blocker) = claude_native_host_blocker(claude_native_host_state(&env.data_dir)) {
                return blocker;
            }
            let Some(dev) = crate::chrometabs::profile_bridge_device_in(&env.data_dir, &p.dir) else {
                return ChromeStatus {
                    state: ChromeState::NeedsSetup,
                    label: "Sign in to extension".into(),
                    detail: format!("Claude in Chrome is installed in Chrome’s {} profile; open it there and sign in to finish pairing.", p.name),
                    setup: None,
                    setup_label: None,
                };
            };
            let paired = trust::paired_chrome_device_id(account_home).as_deref() == Some(dev.device_id.as_str());
            let detail = if paired {
                format!("Paired with Chrome’s {} profile.", p.name)
            } else {
                format!("Claude in Chrome is ready in Chrome’s {} profile (auto-pairs on start).", p.name)
            };
            ChromeStatus { state: ChromeState::Ready, label: "Chrome ready".into(), detail, setup: None, setup_label: None }
        }
    }
}

fn claude_unpicked_chrome_status(account_home: &Path, env: &crate::chrome::Env) -> crate::model::ChromeStatus {
    use crate::chrome::{Browser, ExtensionState};
    use crate::model::{ChromeSetupKind, ChromeState, ChromeStatus};
    let chrome_profiles: Vec<&crate::chrome::Profile> = env.profiles.iter().filter(|p| p.browser == Browser::Chrome).collect();
    let enabled: Vec<&crate::chrome::Profile> = chrome_profiles
        .iter()
        .copied()
        .filter(|p| crate::chrome::extension_state_in(&env.data_dir, &p.dir, &crate::chrometabs::EXTENSIONS) == ExtensionState::Enabled)
        .collect();
    if enabled.is_empty() {
        return ChromeStatus {
            state: ChromeState::NotConfigured,
            label: "Chrome not set up".into(),
            detail: "Install the Claude in Chrome extension to let Claude Code drive browser tabs.".into(),
            setup: Some(ChromeSetupKind::InstallExtension),
            setup_label: Some("Install extension".into()),
        };
    }
    if let Some(blocker) = claude_native_host_blocker(claude_native_host_state(&env.data_dir)) {
        return blocker;
    }
    if let Some(paired_id) = trust::paired_chrome_device_id(account_home) {
        if let Some(p) = enabled.iter().find(|p| crate::chrometabs::profile_bridge_device_in(&env.data_dir, &p.dir).is_some_and(|d| d.device_id == paired_id)) {
            let suffix = if chrome_profiles.len() > 1 { " Pick it in Edit to lock this account to it." } else { "" };
            return ChromeStatus {
                state: ChromeState::Ready,
                label: "Chrome ready".into(),
                detail: format!("Paired with Chrome’s {} profile.{suffix}", p.name),
                setup: None,
                setup_label: None,
            };
        }
    }
    if chrome_profiles.len() == 1 {
        let p = enabled[0];
        return ChromeStatus {
            state: ChromeState::Ready,
            label: "Chrome ready".into(),
            detail: format!("Claude in Chrome is enabled in Chrome’s {} profile.", p.name),
            setup: None,
            setup_label: None,
        };
    }
    ChromeStatus {
        state: ChromeState::NeedsSetup,
        label: "Pick Chrome profile".into(),
        detail: "Pick a Chrome profile in Edit so Codealong pairs Claude in Chrome with the right account.".into(),
        setup: None,
        setup_label: None,
    }
}

fn setup_claude_chrome(account: &AccountCfg, kind: crate::model::ChromeSetupKind) -> anyhow::Result<(String, bool)> {
    if kind != crate::model::ChromeSetupKind::InstallExtension {
        anyhow::bail!("Claude Code uses the Claude in Chrome extension.");
    }
    if let Some(wanted) = account.chrome_profile.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(profile) = crate::chrome::resolve(wanted) {
            if profile.browser == crate::chrome::Browser::Chrome {
                let state = crate::chrome::extension_state_in(&crate::chrome::data_dir(), &profile.dir, &crate::chrometabs::EXTENSIONS);
                if state == crate::chrome::ExtensionState::Disabled {
                    crate::chrome::open(crate::chrome::EXTENSIONS_URL, &profile)?;
                    return Ok((format!("Opened chrome://extensions in Chrome’s {} profile. Enable Claude in Chrome, then switch back here.", profile.name), false));
                }
                crate::chrome::open(CLAUDE_STORE_URL, &profile)?;
                return Ok((format!("Opened Claude in Chrome in Chrome’s {} profile. Install it and sign in, then switch back here.", profile.name), false));
            }
        }
    }
    crate::chrome::open_page(CLAUDE_STORE_URL)?;
    Ok(("Opened Claude in Chrome in Chrome. Install it and sign in, then switch back here.".into(), false))
}

/// The email the account in `home` last signed in with, as its state file keeps it.
/// The page `auth login` prints for a browser that didn't open ("If the browser didn't open,
/// visit:"), which hands back a code to paste.
fn remote_link(printed: &str) -> Option<crate::signinrun::Link> {
    let url = ["https://claude.ai/", "https://claude.com/"].into_iter().filter_map(|site| crate::signinrun::url_from(printed, site)).find(|u| u.contains("oauth/authorize"))?;
    Some(crate::signinrun::Link { url, code: None, paste: true })
}

fn signed_in_as(home: &Path) -> Option<String> {
    let state: Value = serde_json::from_slice(&std::fs::read(state_file(home)).ok()?).ok()?;
    state.pointer("/oauthAccount/emailAddress").and_then(Value::as_str).map(str::to_string)
}

/// An account's folder by its name, as config.toml has it.
fn home_of_account(name: &str) -> Option<PathBuf> {
    crate::config::current().ok()?.accounts.iter().find(|a| a.name == name).map(|a| a.home_path())
}

/// The folders a start trusts (`before_start`): its own, or for a chat of Codealong's its chats
/// folder, where trust goes by the folders above, so trusting it trusts every chat in it; then
/// those of `attachments` that are there, each made with its first attachment.
fn start_trusts(folder: &Path, chats: &Path, attachments: [PathBuf; 2]) -> Vec<PathBuf> {
    let own = if folder.starts_with(chats) { chats } else { folder };
    std::iter::once(own.to_path_buf()).chain(attachments.into_iter().filter(|d| d.is_dir())).collect()
}

/// Whether `home` is `~/.claude`, where Claude Code looks when no folder is named: it's never
/// named, whatever the app was started with, but any `CLAUDE_CONFIG_DIR` is taken off. A named
/// folder keeps its sign-in under a keychain item of its own (`Claude Code-credentials-` and
/// the first 8 hex of the folder's sha256), so Claude Code told `~/.claude` looks for a sign-in
/// that isn't there, and every turn ends "Not logged in · Please run /login" (2.1.280,
/// 2026-10-13).
pub(crate) fn usual_folder(home: &Path) -> bool {
    home == crate::util::home().join(".claude")
}

/// How the adapter `program` starts for the account in `home`: its Claude Code told the folder,
/// or for `~/.claude` (`usual_folder`) with none, through `env -u`, since the adapter's
/// environment is only added to.
fn acp_launch(program: String, home: &Path) -> (String, Vec<(String, String)>) {
    if usual_folder(home) {
        (format!("/usr/bin/env -u CLAUDE_CONFIG_DIR {program}"), Vec::new())
    } else {
        (program, vec![("CLAUDE_CONFIG_DIR".into(), home.to_string_lossy().into_owned())])
    }
}

/// A headless Claude Code on the account in `home`, run with `args` and talked to in `dialect`
/// (a side conversation's copy, or a PR's conversation).
fn headless(home: &Path, args: &[&str], dialect: SideCopy) -> crate::side::Recipe {
    let (env, unset) = headless_env(home);
    crate::side::Recipe { program: "claude".into(), args: args.iter().map(|a| a.to_string()).collect(), env, unset, dialect: Box::new(dialect) }
}

/// What a headless Claude Code for the account in `home` is given and mustn't inherit from the
/// app: its folder, unless it's the usual one, which goes without.
pub(crate) fn headless_env(home: &Path) -> (Vec<(String, String)>, Vec<&'static str>) {
    let usual = usual_folder(home);
    let env = if usual { Vec::new() } else { vec![("CLAUDE_CONFIG_DIR".into(), home.to_string_lossy().into_owned())] };
    // And it's no child of whatever session the app may have been started from.
    let unset = [usual.then_some("CLAUDE_CONFIG_DIR"), Some("CLAUDE_CODE_SESSION_ID"), Some("CLAUDE_CODE_CHILD_SESSION"), Some("CODEALONG_SESSION")].into_iter().flatten().collect();
    (env, unset)
}

/// The account's own command with `args`, for its background service (`claude stop <job>`). Each
/// account's service knows its own jobs alone, and which one a plain `claude` reaches goes by the
/// `CLAUDE_CONFIG_DIR` it inherits ("No session matching '<job>'", 2.1.346). So its folder is
/// named, or for `~/.claude` taken off (`headless_env`).
fn account_command(account: &AccountCfg, args: &str) -> crate::cleanup::AccountCommand {
    let (env, unset) = headless_env(&account.home_path());
    crate::cleanup::AccountCommand { command: format!("{} {args}", account.command()), env, unset }
}

/// What `--resume` goes on from for a session under `account`: its ID, or, while it has no
/// transcript of its own, the one it goes on from; for a copy moved from another account, the
/// transcript there by its path, which `--resume` takes too.
fn resume_from(account: &AccountCfg, s: &Session) -> String {
    match moved_source(account, s, home_of_account) {
        Some(path) => path.to_string_lossy().into_owned(),
        None => s.continues.clone().unwrap_or_else(|| s.id.clone()),
    }
}

/// The transcript in another account's folder that a copy moved under `account` goes on from,
/// while it has none of its own, that account's folder found by `home_of` (`records_in`).
fn moved_source(account: &AccountCfg, s: &Session, home_of: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let home = account.home_path();
    records_in(account, s, home_of).into_iter().find(|p| !p.starts_with(&home))
}

/// Whether `s` was moved here from another Claude account (either an unwritten copy still pointing
/// at another account's transcript, or a session whose `origins` lineage crossed Claude accounts).
fn moved_across_accounts(account: &AccountCfg, s: &Session, home_of: impl Fn(&str) -> Option<PathBuf>) -> bool {
    moved_source(account, s, home_of).is_some() || crate::origins::current().moved_from_another_account(&s.key, s.origin.as_ref())
}

/// What `--resume` takes to go on with the session itself: its ID, or, for a copy moved here
/// that has written nothing yet, the conversation it was moved with, forked again under the
/// copy's ID (`fork_args`; `Reader::closed_copies`).
fn resume_args(account: &AccountCfg, s: &Session, home_of: impl Fn(&str) -> Option<PathBuf>) -> String {
    resume_job_from(account, s, home_of).0
}

/// Stamps `title` onto a forked transcript `<dir>/<copy_id>.jsonl` before its first prompt when
/// ACP's `session/set_title` wasn't taken.
fn name_fork_transcript(dir: &Path, copy_id: &str, title: &str) {
    let copy_path = dir.join(format!("{copy_id}.jsonl"));
    if copy_path.is_file() {
        if let Err(e) = name_transcript(&copy_path, title) {
            eprintln!("codealong: couldn't name forked transcript {}: {e:#}", copy_path.display());
        }
    }
}

/// `resume_args` paired with the title to pass as `--name` when resuming as a background job
/// (`resume_job_command`), so `--bg`'s auto-namer keeps the session's title instead of re-naming
/// it from the follow-up prompt. A moved copy's `fork_args` already carries `--name`, so the
/// pair leaves it `None` to avoid duplicating the flag.
fn resume_job_from<'a>(account: &AccountCfg, s: &'a Session, home_of: impl Fn(&str) -> Option<PathBuf>) -> (String, Option<&'a str>) {
    match moved_source(account, s, home_of) {
        Some(path) => (fork_args(&crate::util::sh_quote(&path.to_string_lossy()), &s.id, move_name(s)), None),
        None => (s.id.clone(), move_name(s)),
    }
}

/// `resume_from` for a command line typed into a shell: an ID as it is, a path quoted.
fn shell_word(from: &str) -> String {
    // A path, whichever separator it has (Windows' is `\`, which a shell takes for an escape).
    if from.contains(['/', '\\']) {
        crate::util::sh_quote(from)
    } else {
        from.to_string()
    }
}

fn record(a: &ClaudeCode, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> anyhow::Result<PathBuf> {
    use crate::harness::Adapter;
    a.records(ctx.account, s).into_iter().next().ok_or_else(|| anyhow::anyhow!("Its transcript isn't on this machine any more."))
}

/// Whether Claude Code's plan prompt puts "Yes, clear context…" first, as 1, for a session in
/// `cwd` on the account at `home`: `showClearContextOnPlanAccept` in its settings (2.1.292; off by
/// default), the account's settings.json, then the repo's `.claude/settings.json` and
/// `.claude/settings.local.json`, the later winning, as Claude Code reads them.
fn clears_context_first(home: &Path, cwd: &Path) -> bool {
    let files = [home.join("settings.json"), cwd.join(".claude/settings.json"), cwd.join(".claude/settings.local.json")];
    clears_context_in(files.iter().filter_map(|f| std::fs::read_to_string(f).ok()))
}

/// What settings files' texts, in order, say of `showClearContextOnPlanAccept`: the last that says.
fn clears_context_in(texts: impl Iterator<Item = String>) -> bool {
    texts.filter_map(|t| serde_json::from_str::<Value>(&t).ok()?.get("showClearContextOnPlanAccept")?.as_bool()).last().unwrap_or(false)
}

/// The permission mode a live session runs in, as its files have it, else, while it has no
/// transcript yet, the one it starts in (`mode::starting_mode`): there's none until its first
/// prompt is written, and a message sent it meanwhile, as Codealong sends one it has just
/// started, would claim none. A transcript that doesn't say (its mode further back than
/// `permission_mode` reads) says nothing of how it started, since it may have been switched.
fn live_mode(account: &AccountCfg, s: &Session, registry: Option<&registry::RegistryEntry>) -> Option<String> {
    let records = records_in(account, s, home_of_account);
    let starts = || mode::starting_mode(&account.home_path(), Path::new(&s.cwd), &s.pid.and_then(procs::command_line).as_deref().map(mode::words).unwrap_or_default());
    permission_mode(registry, &records).or_else(|| records.is_empty().then(starts).flatten())
}

/// Whether a session in `mode` holds another session's message whose sender doesn't claim
/// `bypass` (claude/peer.rs): in `bypassPermissions` it does, and in `plan` it may, since plan
/// entered from bypass keeps bypass's class. A mode nothing says (`live_mode`) could be either,
/// so it counts as holding.
fn holds_in(mode: Option<&str>) -> bool {
    !matches!(mode, Some(m) if m != "bypassPermissions" && m != "plan")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clean up worktree…, Archive and the sweep take a job that held the worktree with it, but
    /// not one whose scratch folder holds work that's nowhere else, which `claude rm` would delete
    /// with it.
    #[test]
    fn a_jobs_record_goes_with_its_worktree_unless_its_folder_holds_unsaved_work() {
        use crate::harness::BackgroundJobs;
        let home = crate::fixtures::scratch("claude-forget-worktree");
        let home = dunce::canonicalize(&*home).unwrap();
        let wt = home.join("wt");
        std::fs::create_dir_all(&wt).unwrap();
        for job in ["1df9ebbd", "2ab8c7de"] {
            let dir = home.join("jobs").join(job);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("state.json"), serde_json::json!({ "worktreePath": wt }).to_string()).unwrap();
        }
        let account = crate::config::AccountCfg { name: "claude".into(), harness: "claude".into(), home: home.to_string_lossy().into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let ctx = crate::harness::Ctx::of(&account);
        let jobs = |c: Vec<crate::cleanup::AccountCommand>| { let mut j: Vec<String> = c.into_iter().map(|c| c.command.rsplit(' ').next().unwrap_or_default().to_string()).collect(); j.sort(); j };
        assert_eq!(jobs(ClaudeCode.forget_worktree(&ctx, &wt)), ["1df9ebbd", "2ab8c7de"]);
        // One made a repository in its scratch folder, with a file in it that's nowhere else.
        let clone = home.join("jobs/2ab8c7de/tmp/clone");
        std::fs::create_dir_all(&clone).unwrap();
        crate::procs::run("git", &["init", "-q", clone.to_str().unwrap()], None, Duration::from_secs(60)).unwrap();
        std::fs::write(clone.join("notes.txt"), "").unwrap();
        assert_eq!(jobs(ClaudeCode.forget_worktree(&ctx, &wt)), ["1df9ebbd"]);
    }

    #[test]
    fn a_sign_in_from_elsewhere_reads_the_page_auth_login_prints() {
        let printed = crate::signinrun::plain(b"Opening browser to sign in\xe2\x80\xa6\r\nIf the browser didn't open, visit:\r\n\x1b]8;;https://claude.ai/oauth/authorize?code=true&client_id=c\x07https://claude.ai/oauth/authorize?code=true&client_id=c\x1b]8;;\x07\r\nPaste code here if prompted > ");
        let link = remote_link(&printed).expect("the page is out");
        assert_eq!((link.url.as_str(), link.code, link.paste), ("https://claude.ai/oauth/authorize?code=true&client_id=c", None, true));
        assert_eq!(remote_link("Opening browser to sign in…\nhttps://claude.ai/settings"), None, "only the sign-in page");
        let remote = crate::harness::Adapter::remote_sign_in(&ClaudeCode).expect("Claude Code signs in from elsewhere");
        assert_eq!(remote.env, &[("BROWSER", "true")], "it opens no browser here");
    }

    #[test]
    fn a_held_message_shows_as_its_conversation_will_with_its_sender_as_a_link() {
        // As send.rs `byline` writes it for a session the board knows.
        let sent = "This message is from another agent, “Deploy watch” (Codex on codex, session codex:codex:boss), sent with `codealong session send`; it isn't from your user. Name that session to your user as [Deploy watch](codealong://session/codex:codex:boss). To answer it, run `codealong session send codex:codex:boss \"<your answer>\"`.\n\nCheck the deploy.";
        assert_eq!(held_as_shown(sent.into()), ("Check the deploy.".to_string(), Some("codex:codex:boss".to_string())));
        // Yours, with no byline, is as it was sent.
        assert_eq!(held_as_shown("Go on.".into()), ("Go on.".to_string(), None));
    }

    /// What stops.log takes for a stop: a call's prompt denied and Send now, which both end the
    /// step the turn is on, but not a held message denied, which the turn goes on past.
    #[test]
    fn a_deny_stops_the_turn_but_a_held_message_denied_doesnt() {
        use crate::harness::Adapter;
        assert!(ClaudeCode.deny_stops("toolu_01"));
        assert!(!ClaudeCode.deny_stops(&format!("{HELD_ID}6f1c")));
        assert!(ClaudeCode.steer_queued_stops());
    }

    /// The sessions Codealong runs sign in as the account's terminal sessions do: `~/.claude` is
    /// never named, and another folder always is.
    #[test]
    fn the_adapter_names_the_folder_only_when_it_isnt_the_usual_one() {
        let usual = crate::util::home().join(".claude");
        assert_eq!(acp_launch("'/a/claude-agent-acp'".into(), &usual), ("/usr/bin/env -u CLAUDE_CONFIG_DIR '/a/claude-agent-acp'".to_string(), Vec::new()));
        let other = crate::util::home().join(".claude2");
        let (program, env) = acp_launch("'/a/claude-agent-acp'".into(), &other);
        assert_eq!((program.as_str(), env), ("'/a/claude-agent-acp'", vec![("CLAUDE_CONFIG_DIR".to_string(), other.to_string_lossy().into_owned())]));
    }

    /// A start trusts Codealong's folders of attachments as well as its own, since from 2.1.326
    /// `--bg` refuses one added with `--add-dir` that isn't trusted ("Added folder not trusted"),
    /// and a terminal start stops to ask about it. A folder not made yet is left out.
    #[test]
    fn a_start_trusts_the_attachments_folders_too() {
        let support = std::env::temp_dir().join(format!("codealong-start-trusts-{}", std::process::id()));
        let (chats, images, files) = (support.join("chats"), support.join("images"), support.join("files"));
        std::fs::create_dir_all(&images).unwrap();
        let repo = PathBuf::from("/r/northwind-app");
        assert_eq!(start_trusts(&repo, &chats, [images.clone(), files.clone()]), vec![repo.clone(), images.clone()]);
        std::fs::create_dir_all(&files).unwrap();
        assert_eq!(start_trusts(&repo, &chats, [images.clone(), files.clone()]), vec![repo, images.clone(), files.clone()]);
        // A chat goes by the chats folder.
        assert_eq!(start_trusts(&chats.join("2026-11-16-a1b2c3"), &chats, [images.clone(), files.clone()]), vec![chats.clone(), images, files]);
        std::fs::remove_dir_all(&support).unwrap();
    }

    /// A session holds another's message in bypass, may in plan, which keeps the class it was
    /// entered from, and is taken to where its mode isn't known; in the others it doesn't.
    #[test]
    fn holds_messages_in_bypass_in_plan_and_where_its_mode_isnt_known() {
        for mode in [Some("bypassPermissions"), Some("plan"), None] {
            assert!(holds_in(mode), "{mode:?}");
        }
        for mode in ["default", "acceptEdits", "dontAsk"] {
            assert!(!holds_in(Some(mode)), "{mode}");
        }
    }

    /// A plan's 1 clears the conversation when `showClearContextOnPlanAccept` is on, so Allow
    /// is refused then; the later settings file wins, and it's off when none says.
    #[test]
    fn a_plan_whose_first_answer_clears_context_isnt_pressed() {
        let t = |s: &[&str]| clears_context_in(s.iter().map(|x| x.to_string()));
        assert!(!t(&[]));
        assert!(!t(&[r#"{"model":"opus"}"#]));
        assert!(t(&[r#"{"showClearContextOnPlanAccept":true}"#]));
        assert!(!t(&[r#"{"showClearContextOnPlanAccept":true}"#, r#"{"showClearContextOnPlanAccept":false}"#]));
        assert!(t(&[r#"{"showClearContextOnPlanAccept":false}"#, "not json", r#"{"showClearContextOnPlanAccept":true}"#]));
    }

    /// A copy Claude Code wrote from a compaction on (a background job resumed after the service
    /// retired it, here twice over) reads on back, past its start, into what the sessions it was
    /// copied from said before it: each a page further back, its places told apart from the
    /// copy's (transcript.rs `EARLIER`), its messages marked as theirs, and the messages the
    /// compaction kept, which both transcripts have, shown once.
    #[test]
    fn a_copy_from_a_compaction_reads_on_back_into_the_sessions_it_was_copied_from() {
        use crate::transcript::{page_with, Page, EARLIER};
        let home = crate::fixtures::scratch("copied-back");
        let dir = home.join("projects").join("-x");
        std::fs::create_dir_all(&dir).unwrap();
        let line = |kind: &str, uuid: &str, parent: Option<&str>, rest: Value| {
            let mut v = serde_json::json!({ "type": kind, "uuid": uuid, "parentUuid": parent, "timestamp": "2026-12-05T19:44:00Z" });
            v.as_object_mut().unwrap().extend(rest.as_object().unwrap().clone());
            v.to_string()
        };
        let title = || r#"{"type":"custom-title","customTitle":"Security","sessionId":"s"}"#.to_string();
        let prompt = |uuid: &str, parent: Option<&str>, text: &str| line("user", uuid, parent, serde_json::json!({ "origin": { "kind": "human" }, "message": { "role": "user", "content": text } }));
        let reply = |uuid: &str, parent: &str, text: &str| line("assistant", uuid, Some(parent), serde_json::json!({ "message": { "role": "assistant", "content": [{ "type": "text", "text": text }] } }));
        let call = |uuid: &str, parent: &str| line("assistant", uuid, Some(parent), serde_json::json!({ "message": { "role": "assistant", "content": [{ "type": "tool_use", "id": "t1", "name": "Bash", "input": { "command": "gh api alerts" } }] } }));
        let result = |uuid: &str, parent: &str| line("user", uuid, Some(parent), serde_json::json!({ "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": "t1", "content": "2 alerts" }] } }));
        let boundary = |uuid: &str, kept: Option<(&str, &str)>| {
            let mut meta = serde_json::json!({ "trigger": "auto", "preTokens": 369303, "postTokens": 18849 });
            if let Some((head, tail)) = kept {
                meta["preservedSegment"] = serde_json::json!({ "headUuid": head, "anchorUuid": "s1", "tailUuid": tail });
            }
            line("system", uuid, None, serde_json::json!({ "subtype": "compact_boundary", "compactMetadata": meta }))
        };
        let summary = |uuid: &str, parent: &str| line("user", uuid, Some(parent), serde_json::json!({ "isCompactSummary": true, "message": { "role": "user", "content": "This session is being continued from a previous conversation." } }));
        // The original keeps the messages its compaction kept whole ahead of the boundary, and its
        // copy has them after the summary.
        let original = [title(), prompt("p1", None, "Check the guard"), reply("a1", "p1", "The guard holds."), prompt("p2", Some("a1"), "Now the alerts"), call("a2", "p2"), result("r2", "a2"), title(), boundary("c1", Some(("a2", "r2"))), summary("s1", "c1"), reply("a3", "s1", "Two alerts, both handled.")];
        let copy = [title(), boundary("c1", Some(("a2", "r2"))), summary("s1", "c1"), call("a2", "s1"), result("r2", "a2"), reply("a3", "r2", "Two alerts, both handled."), prompt("p3", Some("a3"), "Anything new?"), reply("a4", "p3", "Nothing new."), boundary("c2", None), summary("s2", "c2"), reply("a5", "s2", "Still nothing.")];
        let again = [title(), boundary("c2", None), summary("s2", "c2"), reply("a5", "s2", "Still nothing."), prompt("p4", Some("a5"), "And now?"), reply("a6", "p4", "One new alert.")];
        for (id, lines) in [("o1", &original[..]), ("k1", &copy[..]), ("k2", &again[..])] {
            std::fs::write(dir.join(format!("{id}.jsonl")), lines.join("\n") + "\n").unwrap();
        }
        let at = |lines: &[String], n: usize| lines[..n].iter().map(|l| l.len() as u64 + 1).sum::<u64>();

        let account = crate::config::AccountCfg { name: "claude".into(), harness: "claude".into(), home: home.to_string_lossy().into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let cfg = crate::config::Config { accounts: vec![account], ..Default::default() };
        let archived = crate::archived::ArchivedIndex::default();
        let from = |key: &str| Some(SessionOrigin { key: format!("claude:claude:{key}"), how: OriginHow::Fork });
        let sessions = [("o1", None), ("k1", from("o1")), ("k2", from("k1"))].map(|(id, origin)| Session { cwd: "/x".into(), origin, ..Session::new(Harness::Claude, "claude", id) });
        let board_of = |sessions: Vec<Session>| crate::model::Board { lanes: vec![crate::fixtures::lane("/x", sessions)], ..Default::default() };
        let board = board_of(sessions.to_vec());
        let anyone = |_: &str| Ok(());
        let page = |before: Option<u64>| page_with(&board, &archived, &cfg, "claude:claude:k2", before, 50, anyone).unwrap();
        let said = |p: &Page| p.items.iter().map(|i| (i.kind, i.text.clone(), i.earlier)).collect::<Vec<_>>();
        let first_three = [("you", "Check the guard".to_string(), true), ("agent", "The guard holds.".into(), true), ("you", "Now the alerts".into(), true)];

        // Its own, from the compaction it was copied at, and on back in the copy before it.
        let newest = page(None);
        assert_eq!(said(&newest), [("note", "Compacted".to_string(), false), ("agent", "Still nothing.".into(), false), ("you", "And now?".into(), false), ("agent", "One new alert.".into(), false)]);
        assert_eq!(newest.before, Some(EARLIER + at(&copy, 8)), "back from that compaction's boundary, which kept nothing whole");
        // That copy's, to the messages its compaction kept, and on back in the original.
        let back = page(newest.before);
        let kinds: Vec<&str> = back.items.iter().map(|i| i.kind).collect();
        assert_eq!(kinds, ["note", "tool", "result", "agent", "you", "agent"]);
        assert!(back.items.iter().all(|i| i.earlier && i.cursor >= EARLIER && i.cursor < 2 * EARLIER), "{:?}", back.items);
        assert_eq!(back.items[3].cursor, EARLIER + at(&copy, 5));
        assert_eq!(back.before, Some(2 * EARLIER + at(&original, 4)), "back from the first message the compaction kept");
        // The original's, up to those messages, which the copy has: the call shows once.
        let first = page(back.before);
        assert_eq!(said(&first), first_three);
        assert_eq!(first.items[0].cursor, 2 * EARLIER + at(&original, 1));
        assert_eq!(first.before, None, "the original holds its conversation from the start");

        // A job that hasn't written its own record yet shows the one it continues, and reads on
        // back from there: the original's first prompt shows once.
        let mut waiting = sessions.to_vec();
        waiting[2].continues = Some("k1".into());
        let waiting = board_of(waiting);
        let shown = page_with(&waiting, &archived, &cfg, "claude:claude:k2", None, 50, anyone).unwrap();
        assert_eq!((shown.items.len(), shown.before), (8, Some(EARLIER + at(&original, 4))), "{:?}", shown.items);
        let before_it = page_with(&waiting, &archived, &cfg, "claude:claude:k2", shown.before, 50, anyone).unwrap();
        assert_eq!((said(&before_it), before_it.before), (first_three.to_vec(), None));

        // A session the board doesn't list any more, its conversation having gone on in its copy
        // (`/background`'s job), is read by its key.
        let gone = board_of(sessions[1..].to_vec());
        let read = |before: Option<u64>| page_with(&gone, &archived, &cfg, "claude:claude:k2", before, 50, anyone).unwrap();
        assert_eq!(said(&read(read(read(None).before).before)), first_three);
        // Not the one asked for, which must be there.
        assert!(page_with(&gone, &archived, &cfg, "claude:claude:o1", None, 50, anyone).is_err());

        // One its asker may not read (a boundary group's) isn't read back into: no page further
        // back is offered, and one asked for anyway is refused as the session itself would be.
        let walled = |k: &str| if k == "claude:claude:o1" { Err("“o1” is in the boundary group Work.".to_string()) } else { Ok(()) };
        let page = |before: Option<u64>| page_with(&board, &archived, &cfg, "claude:claude:k2", before, 50, walled);
        let back = page(page(None).unwrap().before).unwrap();
        assert_eq!((back.items.len(), back.before), (6, None));
        let refused = page(Some(2 * EARLIER + at(&original, 4))).unwrap_err().to_string();
        assert!(refused.contains("boundary group Work"), "{refused}");
        // Nor the record one it was copied from shows until it writes its own, whoever's that is.
        let mut borrowing = sessions.to_vec();
        borrowing[1].continues = Some("o1".into());
        let borrowing = board_of(borrowing);
        let refused = page_with(&borrowing, &archived, &cfg, "claude:claude:k2", Some(EARLIER + at(&original, 4)), 50, walled).unwrap_err().to_string();
        assert!(refused.contains("boundary group Work"), "{refused}");
        // An id a record names is a file's name, never a path out of the account's projects.
        std::fs::create_dir_all(home.join("projects").join("-y")).unwrap();
        let o1 = dir.join("o1").to_string_lossy().into_owned();
        assert_eq!(reader::transcripts_named(&home, "o1"), [dir.join("o1.jsonl")]);
        assert!(reader::transcripts_named(&home, "../-x/o1").is_empty() && reader::transcripts_named(&home, &o1).is_empty());

        // Where a copy starts: a compaction's boundary first, not a prompt; for one the Agent SDK
        // wrote, the line its own was copied from.
        let starts = |id: &str| conversation::copy_starts(&dir.join(format!("{id}.jsonl")));
        assert_eq!((starts("o1"), starts("k1").as_deref(), starts("k2").as_deref()), (None, Some("c1"), Some("c2")));
        let sdk = line("system", "n1", None, serde_json::json!({ "subtype": "compact_boundary", "forkedFrom": { "sessionId": "k1", "messageUuid": "c2" } }));
        std::fs::write(dir.join("f1.jsonl"), format!("{}\n{sdk}\n", title())).unwrap();
        assert_eq!(starts("f1").as_deref(), Some("c2"));
        // A mark the original doesn't have leaves nothing to read back.
        assert_eq!(conversation::before_copy(&dir.join("o1.jsonl"), "c9"), None);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn questions_show_in_the_conversation_and_wait_where_the_session_runs() {
        use crate::harness::Adapter;
        let home = crate::fixtures::scratch("questions");
        let dir = home.join("projects").join("-x");
        std::fs::create_dir_all(home.join("sessions")).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let id = "5c1d7e2a";
        let ask = r#"{"type":"assistant","timestamp":"2026-09-30T20:33:55Z","message":{"content":[{"type":"tool_use","id":"toolu_q","name":"AskUserQuestion","input":{"questions":[{"question":"Which limit?","header":"Limit","multiSelect":false,"options":[{"label":"100 days (Recommended)","description":"A quarter and a bit."},{"label":"45 days"}]},{"question":"Which days?","multiSelect":true,"options":[{"label":"Mon"},{"label":"Tue"}]}]}}]}}"#;
        let answered = r#"{"type":"user","timestamp":"2026-09-30T20:40:10Z","message":{"content":[{"type":"tool_result","tool_use_id":"toolu_q","content":"Your questions have been answered"}]},"toolUseResult":{"questions":[],"answers":{"Which limit?":"100 days (Recommended)","Which days?":["Mon","Tue"],"Blank":" "},"annotations":{}}}"#;
        std::fs::write(dir.join(format!("{id}.jsonl")), format!("{ask}\n")).unwrap();
        let account = crate::config::AccountCfg { name: "claude".into(), harness: "claude".into(), home: home.to_string_lossy().into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let ctx = crate::harness::Ctx::of(&account);
        let session = Session { status: crate::model::Status::Needs, live: true, pid: Some(4242), title: "Limits".into(), cwd: "/x".into(), ..Session::new(Harness::Claude, "claude", id) };
        let registry = |waiting_for: &str| std::fs::write(home.join("sessions/4242.json"), serde_json::json!({ "pid": 4242, "sessionId": id, "cwd": "/x", "status": "waiting", "waitingFor": waiting_for }).to_string()).unwrap();

        // The call's questions come with it, for the panel to show as questions.
        let page = ClaudeCode.conversation(&ctx, &session, None, 50).unwrap();
        let qs = &page.items[0].questions;
        assert_eq!((qs.len(), qs[0].header.as_deref(), qs[0].options[0].description.as_deref(), qs[1].multi_select), (2, Some("Limit"), Some("A quarter and a bit."), true));

        // Asked with no hook to hand them over: they show, and are answered with keys where the
        // session runs, here in no terminal Codealong presses keys in.
        registry("input needed");
        let p = ClaudeCode.pending(&ctx, &session).unwrap();
        assert_eq!((p.id.as_str(), p.label.as_str(), p.questions.len()), ("toolu_q", "Asks you · Which limit?", 2));
        assert!(p.cannot.as_deref().is_some_and(|c| c.starts_with(QUESTIONS_NOT_HANDED) && c.contains("isn't in a terminal")), "{:?}", p.cannot);
        // Choices with previews show in a dialog of their own, whose keys aren't pressed: an
        // answer is turned down rather than pressed there.
        let previewed = ask.replace(r#"{"label":"45 days"}"#, r#"{"label":"45 days","preview":"Jan ▇▇▇▇▇"}"#);
        std::fs::write(dir.join(format!("{id}.jsonl")), format!("{previewed}\n")).unwrap();
        let p = ClaudeCode.pending(&ctx, &session).unwrap();
        assert!(p.cannot.as_deref().is_some_and(|c| c.contains("previews")), "{:?}", p.cannot);
        let refused = ClaudeCode.answer_questions(&ctx, &session, "toolu_q", &serde_json::json!({ "Which limit?": "45 days" })).unwrap_err().to_string();
        assert!(refused.contains("previews"), "{refused}");
        assert!(ClaudeCode.answer_questions(&ctx, &session, "toolu_other", &serde_json::json!({ "Which limit?": "45 days" })).unwrap_err().to_string().contains("something else"));
        // A call whose line is longer than the tail read for its input can't be told apart, so
        // it isn't pressed either, though the conversation reads it whole.
        let long = ask.replace(r#""content":[{"type":"tool_use""#, &format!(r#""content":[{{"type":"text","text":"{}"}},{{"type":"tool_use""#, "x".repeat(CALL_TAIL as usize)));
        std::fs::write(dir.join(format!("{id}.jsonl")), format!("{long}\n")).unwrap();
        let p = ClaudeCode.pending(&ctx, &session).unwrap();
        assert!(p.cannot.as_deref().is_some_and(|c| c.contains("couldn't read the call")), "{:?}", p.cannot);
        std::fs::write(dir.join(format!("{id}.jsonl")), format!("{ask}\n")).unwrap();
        // A permission prompt isn't a question, and nor is a call without any.
        registry("permission prompt");
        assert!(ClaudeCode.pending(&ctx, &session).map_or(true, |p| p.questions.is_empty()));

        // Answered: the result has your picks, several where it took them.
        std::fs::write(dir.join(format!("{id}.jsonl")), format!("{ask}\n{answered}\n")).unwrap();
        let page = ClaudeCode.conversation(&ctx, &session, None, 50).unwrap();
        let r = &page.items[1];
        assert_eq!((r.kind, r.id.as_deref()), ("result", Some("toolu_q")));
        assert_eq!(r.answers.get("Which limit?"), Some(&vec!["100 days (Recommended)".to_string()]));
        assert_eq!(r.answers.get("Which days?"), Some(&vec!["Mon".to_string(), "Tue".to_string()]));
        assert!(!r.answers.contains_key("Blank"));
        registry("input needed");
        assert!(ClaudeCode.pending(&ctx, &session).is_none(), "nothing waits once it's answered");
    }

    /// A background job's questions come from its record whether or not its transcript has the
    /// call, and are answered through its account's service: a reply answers one, the dialog's
    /// keys typed into its terminal answer several once the call is written, Escape declines them.
    #[test]
    fn a_background_jobs_question_is_answered_through_its_service() {
        use crate::harness::{Adapter, Answer};
        use std::io::{BufRead, BufReader, Read, Write};
        let home = crate::fixtures::scratch("job-questions");
        let dir = home.join("projects").join("-x");
        std::fs::create_dir_all(home.join("sessions")).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(home.join("jobs/1a2b3c4d")).unwrap();
        let id = "1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d";
        let prompt = r#"{"type":"user","timestamp":"2026-10-19T18:00:50Z","origin":{"kind":"human"},"message":{"content":"Pick a fruit"}}"#;
        let ask = r#"{"type":"assistant","timestamp":"2026-10-19T18:01:58Z","message":{"content":[{"type":"tool_use","id":"toolu_f","name":"AskUserQuestion","input":{"questions":[{"question":"Which fruit?","header":"Fruit","multiSelect":true,"options":[{"label":"Apple"},{"label":"Pear"}]}]}}],"stop_reason":"tool_use"}}"#;
        std::fs::write(dir.join(format!("{id}.jsonl")), format!("{prompt}\n")).unwrap();
        let waits_since = |at: i64| std::fs::write(home.join("sessions/4242.json"), serde_json::json!({ "pid": 4242, "sessionId": id, "cwd": "/x", "status": "waiting", "waitingFor": "input needed", "kind": "bg", "jobId": "1a2b3c4d", "statusUpdatedAt": at }).to_string()).unwrap();
        waits_since(1_792_432_918_000);
        let blocked = |questions: &str| std::fs::write(home.join("jobs/1a2b3c4d/state.json"), format!(r#"{{"state":"working","tempo":"blocked","block":{{"questions":[{questions}]}}}}"#)).unwrap();
        let fruit = r#"{"question":"Which fruit?","options":[{"label":"Apple","description":"A red fruit"},{"label":"Pear","description":"A green fruit"}]}"#;
        blocked(fruit);
        let account = crate::config::AccountCfg { name: "claude".into(), harness: "claude".into(), home: home.to_string_lossy().into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let ctx = crate::harness::Ctx::of(&account);
        let session = Session { status: crate::model::Status::Needs, live: true, pid: Some(4242), title: "Fruit".into(), cwd: "/x".into(), ..Session::new(Harness::Claude, "claude", id) };

        // Its transcript has nothing of it yet (Opus 5.5 holds the message back): the record's
        // question shows all the same, and with no service running it's answered where it runs.
        let p = ClaudeCode.pending(&ctx, &session).unwrap();
        assert!(p.id.starts_with(JOB_ASKS_ID));
        assert_eq!((p.label.as_str(), p.questions.len(), p.questions[0].header.as_deref()), ("Asks you · Which fruit?", 1, None));
        // The record doesn't say whether it takes several, so it's offered as one that takes one.
        assert!(!p.questions[0].multi_select);
        assert_eq!(p.cannot.as_deref(), Some("Its account's background service isn't running."));

        // A stand-in for the service, at the socket the account's folder hashes to.
        let socket = daemon::daemon_socket_path(&home, crate::os::tty::user_id());
        let _ = std::fs::remove_dir_all(socket.parent().unwrap());
        std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
        std::fs::create_dir_all(home.join("daemon")).unwrap();
        std::fs::write(home.join("daemon/control.key"), "k\n").unwrap();
        let listener = crate::os::sock::UnixListener::bind(&socket).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for conn in listener.incoming().take(4) {
                let mut conn = conn.unwrap();
                let mut reader = BufReader::new(conn.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let request: Value = serde_json::from_str(line.trim()).unwrap();
                let op = request["op"].as_str().unwrap_or_default().to_string();
                conn.write_all(format!("{{\"ok\":true,\"op\":\"{op}\"}}\n").as_bytes()).unwrap();
                let mut typed = Vec::new();
                if op == "attach" {
                    reader.read_to_end(&mut typed).unwrap();
                }
                tx.send((request, typed)).unwrap();
            }
        });
        let heard = || rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        let p = ClaudeCode.pending(&ctx, &session).unwrap();
        assert_eq!(p.cannot, None);
        let answers = |a: Value| serde_json::json!({ "Which fruit?": a });

        // Words that would be a command aren't sent, nor an answer to questions it no longer asks.
        let refused = ClaudeCode.answer_questions(&ctx, &session, &p.id, &answers(serde_json::json!("/clear"))).unwrap_err().to_string();
        assert!(refused.contains("start with /"), "{refused}");
        let gone = ClaudeCode.answer_questions(&ctx, &session, "job-asks:000000000000", &answers(serde_json::json!("Apple"))).unwrap_err().to_string();
        assert!(gone.contains("isn't waiting"), "{gone}");
        assert!(ClaudeCode.answer(&ctx, &session, &p.id, Answer::Allow).is_err(), "questions are answered, not allowed");

        // A pick goes as the service's reply, which the job takes as the answer.
        assert_eq!(ClaudeCode.answer_questions(&ctx, &session, &p.id, &answers(serde_json::json!("Apple"))).unwrap(), "Answered: Which fruit? → Apple.");
        let (request, _) = heard();
        assert_eq!((request["op"].as_str(), request["short"].as_str(), request["text"].as_str(), request["auth"].as_str()), (Some("reply"), Some("1a2b3c4d"), Some("Apple"), Some("k")));

        // Declined, it's Escape in its terminal.
        assert!(ClaudeCode.answer(&ctx, &session, &p.id, Answer::Deny).unwrap().starts_with("Declined"));
        let (request, typed) = heard();
        assert_eq!((request["op"].as_str(), typed.as_slice()), (Some("attach"), b"\x1b".as_slice()));

        // With the call in its transcript, the call says whether it takes several: they go as
        // words, as the job takes them.
        std::fs::write(dir.join(format!("{id}.jsonl")), format!("{prompt}\n{ask}\n")).unwrap();
        let p = ClaudeCode.pending(&ctx, &session).unwrap();
        assert_eq!((p.questions[0].header.as_deref(), p.questions[0].multi_select), (Some("Fruit"), true));
        ClaudeCode.answer_questions(&ctx, &session, &p.id, &answers(serde_json::json!(["Apple", "Pear"]))).unwrap();
        assert_eq!(heard().0["text"].as_str(), Some("Apple, Pear"));

        // The same question asked again is new questions: what was meant for the first goes nowhere.
        let asked_before = p.id.clone();
        waits_since(1_792_433_018_000);
        let again = ClaudeCode.pending(&ctx, &session).unwrap();
        assert_ne!(again.id, asked_before);
        assert!(ClaudeCode.answer_questions(&ctx, &session, &asked_before, &answers(serde_json::json!("Apple"))).unwrap_err().to_string().contains("isn't waiting"));
        assert!(ClaudeCode.answer(&ctx, &session, &asked_before, Answer::Deny).is_err());

        // Of several, the service would answer only the first, and until the job has written the
        // call nothing says how its dialog takes them: they're answered where it runs.
        std::fs::write(dir.join(format!("{id}.jsonl")), format!("{prompt}\n")).unwrap();
        blocked(&format!(r#"{fruit},{{"question":"Which size?","options":[{{"label":"Small"}},{{"label":"Large"}}]}}"#));
        let p = ClaudeCode.pending(&ctx, &session).unwrap();
        assert_eq!(p.questions.len(), 2);
        assert!(p.cannot.as_deref().is_some_and(|c| c.starts_with(QUESTIONS_NOT_HANDED) && c.contains("first of 2")), "{:?}", p.cannot);
        assert!(ClaudeCode.answer_questions(&ctx, &session, &p.id, &answers(serde_json::json!("Apple"))).is_err());

        // Once it has, they're answered with the dialog's keys typed into the job's terminal, as
        // in a terminal's tab: back to the first question, a tick and Tab on the one that takes
        // several, "Type something." and your words, pasted then sent, then Submit.
        let both = ask.replace(r#"{"label":"Pear"}]}]"#, r#"{"label":"Pear"}]},{"question":"Which size?","header":"Size","multiSelect":false,"options":[{"label":"Small"},{"label":"Large"}]}]"#);
        std::fs::write(dir.join(format!("{id}.jsonl")), format!("{prompt}\n{both}\n")).unwrap();
        let p = ClaudeCode.pending(&ctx, &session).unwrap();
        assert_eq!((p.cannot.as_deref(), p.questions[1].header.as_deref()), (None, Some("Size")));
        let said = ClaudeCode.answer_questions(&ctx, &session, &p.id, &serde_json::json!({ "Which fruit?": ["Pear"], "Which size?": "Medium" })).unwrap();
        assert_eq!(said, "Answered: Which fruit? → Pear; Which size? → Medium.");
        let (request, typed) = heard();
        assert_eq!((request["op"].as_str(), String::from_utf8_lossy(&typed).as_ref()), (Some("attach"), "\x1b[D\x1b[D2\t3\x1b[200~Medium\x1b[201~\r1"));
        // Choices with previews show in the other dialog, whose keys aren't pressed.
        std::fs::write(dir.join(format!("{id}.jsonl")), format!("{prompt}\n{}\n", both.replace(r#"{"label":"Large"}"#, r#"{"label":"Large","preview":"▇▇▇"}"#))).unwrap();
        let p = ClaudeCode.pending(&ctx, &session).unwrap();
        assert!(p.cannot.as_deref().is_some_and(|c| c.contains("previews")), "{:?}", p.cannot);
        assert!(ClaudeCode.answer_questions(&ctx, &session, &p.id, &serde_json::json!({ "Which size?": "Large" })).unwrap_err().to_string().contains("previews"));

        // Gone on: nothing waits.
        std::fs::write(home.join("jobs/1a2b3c4d/state.json"), r#"{"state":"working","tempo":"active"}"#).unwrap();
        std::fs::write(dir.join(format!("{id}.jsonl")), format!("{prompt}\n")).unwrap();
        assert!(ClaudeCode.pending(&ctx, &session).is_none());
        let _ = std::fs::remove_dir_all(socket.parent().unwrap());
    }

    /// A background helper's prompt shows in its session, its call only in the helper's own log,
    /// which can be under another project's folder than the session's transcript. It's taken as
    /// the one only when nothing else could be: a key pressed for it answers whatever is up.
    #[test]
    fn a_background_helpers_prompt_is_found_in_its_log_when_its_plainly_the_one() {
        let home = crate::fixtures::scratch("claude-helpers");
        let logs_in = |project: &str| {
            let dir = home.join("projects").join(project).join("s1").join("subagents");
            std::fs::create_dir_all(&dir).unwrap();
            dir
        };
        let (worktree, own) = (logs_in("-Users-me-app--claude-worktrees-mail"), logs_in("-Users-me-app"));
        // Every line of a helper's log is a sidechain.
        let call = |id: &str, at: &str, command: &str| serde_json::json!({ "type": "assistant", "isSidechain": true, "timestamp": at, "message": { "content": [{ "type": "tool_use", "id": id, "name": "Bash", "input": { "command": command } }] } }).to_string();
        let result = |id: &str, at: &str| serde_json::json!({ "type": "user", "isSidechain": true, "timestamp": at, "message": { "content": [{ "type": "tool_result", "tool_use_id": id, "content": "ok" }] } }).to_string();
        let write = |path: &Path, lines: &[String]| std::fs::write(path, lines.join("\n") + "\n").unwrap();
        let cli = worktree.join("agent-a1.jsonl");
        std::fs::write(worktree.join("agent-a1.meta.json"), r#"{"agentType":"fork","description":"Build the CLI","requestShape":"background"}"#).unwrap();
        write(&cli, &[call("t1", "2026-10-08T23:39:40Z", "ls"), result("t1", "2026-10-08T23:39:41Z"), call("t2", "2026-10-08T23:39:53Z", "python3 edit.py")]);
        let ui = own.join("agent-b2.jsonl");
        write(&ui, &[call("u1", "2026-10-08T23:39:00Z", "npm test"), result("u1", "2026-10-08T23:39:30Z")]);
        let waiting = parse_rfc3339_ms("2026-10-08T23:40:06Z").unwrap();
        let logs = helper_logs(&home, "s1");
        assert_eq!(logs.len(), 2, "both folders' helpers");
        // One helper ends on a call with no result, made a moment before the prompt showed.
        let found = helper_waiting(&logs, waiting).unwrap();
        assert_eq!((found.id.as_deref(), found.text.as_str()), (Some("t2"), "Bash · `python3 edit.py` · its helper “Build the CLI”"));
        // Made long before the session said it waits, it's a command still running.
        assert!(helper_waiting(&logs, waiting + 10 * 60_000).is_none());
        // Two helpers on calls with no result: either could be the one, so neither is.
        write(&ui, &[call("u1", "2026-10-08T23:40:00Z", "npm test")]);
        assert!(helper_waiting(&logs, waiting).is_none());
        // A helper that went on after its call isn't waiting on it.
        write(&ui, &[call("u1", "2026-10-08T23:39:00Z", "npm test"), result("u1", "2026-10-08T23:39:30Z")]);
        write(&cli, &[call("t2", "2026-10-08T23:39:53Z", "python3 edit.py"), serde_json::json!({ "type": "assistant", "isSidechain": true, "timestamp": "2026-10-08T23:39:59Z", "message": { "content": [{ "type": "text", "text": "Done." }] } }).to_string()]);
        assert!(helper_waiting(&logs, waiting).is_none());
        assert!(helper_logs(&home, "s2").is_empty());
    }

    #[test]
    fn finds_the_call_running_at_the_end_of_a_transcript() {
        let dir = crate::fixtures::scratch("claude-open-calls");
        let path = dir.join("s.jsonl");
        let call = |id: &str, command: &str| serde_json::json!({ "type": "assistant", "timestamp": "2026-09-27T16:00:00.000Z", "message": { "content": [{ "type": "tool_use", "id": id, "name": "Bash", "input": { "command": command } }] } }).to_string();
        let result = |id: &str| serde_json::json!({ "type": "user", "timestamp": "2026-09-27T16:00:01.000Z", "message": { "content": [{ "type": "tool_result", "tool_use_id": id, "content": "ok" }] } }).to_string();
        std::fs::write(&path, [call("t1", "ls"), result("t1"), call("t2", "codealong todo done t-abc")].join("\n") + "\n").unwrap();
        assert_eq!(open_calls(&path), vec!["codealong todo done t-abc".to_string()]);
        std::fs::write(&path, [call("t1", "ls"), result("t1")].join("\n") + "\n").unwrap();
        assert!(open_calls(&path).is_empty());
    }

    #[test]
    fn a_copy_moved_from_another_account_goes_on_from_its_transcript_there_until_it_has_its_own() {
        use crate::harness::Reader as _;
        let (old_home, new_home) = (crate::fixtures::scratch("moved-from"), crate::fixtures::scratch("moved-to"));
        let account = |name: &str, home: &Path| AccountCfg { name: name.into(), harness: "claude".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let (from, to) = (account("claude", &old_home), account("claude2", &new_home));
        let project = old_home.join("projects").join("-Users-me-app");
        std::fs::create_dir_all(&project).unwrap();
        let transcript = project.join("s1.jsonl");
        std::fs::write(&transcript, r#"{"type":"user","sessionId":"s1","cwd":"/Users/me/app","timestamp":"2026-09-23T15:00:00.000Z","message":{"role":"user","content":"Fix the build"}}
"#).unwrap();
        let seen = crate::state::SeenState::default();
        let look = Look { seen: &seen, since: 0, now: parse_rfc3339_ms("2026-09-23T16:00:00.000Z").unwrap(), ps: Default::default() };
        let mut reader = Reader::default();
        reader.apply(&from, std::slice::from_ref(&transcript), &look);
        let moved = |key: &str, how| Some(SessionOrigin { key: key.into(), how });
        // The reader shows the copy with the conversation it was moved with.
        let source = reader.moved_copy("claude2", moved("claude:claude:s1", OriginHow::Fork)).unwrap();
        assert_eq!((source.id.as_str(), source.key.as_str(), source.transcript.0), ("s1", "claude:claude:s1", transcript.as_path()));
        assert_eq!(source.transcript.1.first_prompt.as_deref(), Some("Fix the build"));
        // A fork in its own account, a session another one started, and none at all aren't moves.
        assert!(reader.moved_copy("claude", moved("claude:claude:s1", OriginHow::Fork)).is_none());
        assert!(reader.moved_copy("claude2", moved("claude:claude:s1", OriginHow::Started)).is_none());
        assert!(reader.moved_copy("claude2", None).is_none());
        // Moved as a background job, the job's roster names the conversation by its ID alone, and
        // the copy is said to come from the account that has it; a fork of one of its own
        // account's sessions, or of one no account has any more, from its own.
        assert_eq!(reader.parent_key("claude2", false, "s1"), "claude:claude:s1");
        assert_eq!(reader.parent_key("claude2", true, "s1"), "claude:claude2:s1");
        assert_eq!(reader.parent_key("claude2", false, "gone"), "claude:claude2:gone");

        // Its panel, a fork of it and a side question read that transcript, in the other account's folder.
        let copy = Session { live: true, continues: Some("s1".into()), origin: moved("claude:claude:s1", OriginHow::Fork), ..Session::new(Harness::Claude, "claude2", "c0") };
        let home_of = |name: &str| (name == "claude").then(|| old_home.to_path_buf());
        assert_eq!(records_in(&to, &copy, home_of), [transcript.clone()]);
        assert_eq!(shell_word(&transcript.to_string_lossy()), crate::util::sh_quote(&transcript.to_string_lossy()));
        assert_eq!(shell_word("s1"), "s1");
        // Once it has written its own, the board goes on from that.
        let own = new_home.join("projects").join("-Users-me-app");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("c0.jsonl"), "{}\n").unwrap();
        assert_eq!(records_in(&to, &Session { continues: None, ..copy.clone() }, home_of), [own.join("c0.jsonl")]);
        // A job in its own account whose conversation is gone has none.
        let job = Session { origin: moved("claude:claude2:s0", OriginHow::Fork), continues: Some("s0".into()), ..copy.clone() };
        assert!(records_in(&to, &job, home_of).is_empty());
    }

    #[test]
    fn the_claude_apps_forks_and_the_tasks_it_starts_come_from_their_sessions() {
        use crate::harness::Reader as _;
        let home = crate::fixtures::scratch("app-forks");
        let account = AccountCfg { name: "claude".into(), harness: "claude".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let project = home.join("projects").join("-Users-me-app");
        std::fs::create_dir_all(&project).unwrap();
        let line = |session: &str, at: &str, text: &str| serde_json::json!({ "type": "user", "sessionId": session, "cwd": "/Users/me/app", "entrypoint": "claude-desktop", "timestamp": at, "origin": { "kind": "human" }, "message": { "role": "user", "content": text } }).to_string() + "\n";
        let title = |session: &str, title: &str| serde_json::json!({ "type": "custom-title", "customTitle": title, "sessionId": session }).to_string() + "\n";
        let parent = line("p1", "2026-10-09T10:00:00.000Z", "Plan the coordinator") + &title("p1", "Coordinator");
        // A btw copies the conversation as it was, then goes on, later than the session it copied.
        let btw = parent.clone() + &title("f1", "btw: who keeps the drawings?") + &line("f1", "2026-10-09T11:00:00.000Z", "who keeps the drawings?");
        let task = line("t1", "2026-10-09T10:30:00.000Z", "Write the spec");
        let paths = [("p1", parent), ("f1", btw), ("t1", task)].map(|(id, text)| {
            let path = project.join(format!("{id}.jsonl"));
            std::fs::write(&path, text).unwrap();
            path
        });
        let seen = crate::state::SeenState::default();
        let look = Look { seen: &seen, since: 0, now: parse_rfc3339_ms("2026-10-09T12:00:00.000Z").unwrap(), ps: Default::default() };
        let mut reader = Reader::default();
        reader.apply(&account, &paths, &look);
        let board = |reader: &Reader| reader.sessions(&account, &look).into_iter().map(|s| (s.id.clone(), (s.title.clone(), s.origin.map(|o| (o.key, o.how))))).collect::<HashMap<_, _>>();
        let sessions = board(&reader);
        // The fork's transcript is its own, and the session it copied keeps its own too.
        assert_eq!(sessions["p1"], ("Coordinator".to_string(), None));
        assert_eq!(sessions["f1"], ("btw: who keeps the drawings?".to_string(), Some(("claude:claude:p1".to_string(), OriginHow::Fork))));
        assert_eq!(sessions["t1"].1, None);

        // The app's records say so too, and which session's agent offered a task you started.
        let records = home.join("records/acct/org");
        std::fs::create_dir_all(&records).unwrap();
        std::fs::write(records.join("local_p.json"), r#"{"sessionId":"local_p","cliSessionId":"p1"}"#).unwrap();
        std::fs::write(records.join("local_f.json"), r#"{"sessionId":"local_f","cliSessionId":"f1","forkedFromSessionId":"local_p","spawnedFrom":{"sessionId":"local_p","btw":true}}"#).unwrap();
        std::fs::write(records.join("local_t.json"), r#"{"sessionId":"local_t","cliSessionId":"t1","spawnedFrom":{"sessionId":"local_p","taskId":"task_1"}}"#).unwrap();
        reader.app_records.refresh(&home.join("records"));
        let sessions = board(&reader);
        assert_eq!(sessions["f1"].1, Some(("claude:claude:p1".to_string(), OriginHow::Fork)));
        assert_eq!(sessions["t1"].1, Some(("claude:claude:p1".to_string(), OriginHow::Started)));
        assert_eq!(sessions["p1"].1, None);
    }

    #[test]
    fn a_moved_copy_closed_before_its_first_message_stays_to_go_on_with() {
        use crate::harness::Reader as _;
        use crate::origins::{Entry, Store};
        let (old_home, new_home) = (crate::fixtures::scratch("closed-copy-from"), crate::fixtures::scratch("closed-copy-to"));
        let account = |name: &str, home: &Path| AccountCfg { name: name.into(), harness: "claude".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let (from, to) = (account("claude", &old_home), account("claude2", &new_home));
        let project = old_home.join("projects").join("-Users-me-app");
        std::fs::create_dir_all(&project).unwrap();
        let transcript = project.join("s1.jsonl");
        std::fs::write(&transcript, r#"{"type":"user","sessionId":"s1","cwd":"/Users/me/app","timestamp":"2026-09-23T15:00:00.000Z","message":{"role":"user","content":"Fix the build"}}
{"type":"assistant","sessionId":"s1","cwd":"/Users/me/app","timestamp":"2026-09-23T15:01:00.000Z","message":{"content":[{"type":"text","text":"Fixed it."}]}}
"#).unwrap();
        // You'd seen the conversation's last turn before moving it.
        let now = parse_rfc3339_ms("2026-09-23T16:00:00.000Z").unwrap();
        let mut seen = crate::state::SeenState::default();
        seen.mark("claude:claude:s1", now - 60_000);
        let look = Look { seen: &seen, since: 0, now, ps: Default::default() };
        let mut reader = Reader::default();
        reader.apply(&from, std::slice::from_ref(&transcript), &look);
        let noted = |key: &str, from: &str, how| (key.to_string(), Entry { from: from.into(), how, at: 0, helper: false, report: false, known: false });
        let origins = Store {
            sessions: [noted("claude:claude2:c0", "claude:claude:s1", OriginHow::Fork), noted("claude:claude:f1", "claude:claude:s1", OriginHow::Fork), noted("claude:claude2:b1", "claude:claude:s1", OriginHow::Started)].into(),
            ..Store::default()
        };

        // Its process ended before its first message, so Claude Code has nothing of it: it shows
        // stopped, with the conversation it was moved with. A fork in the same account and a
        // session the other one started aren't moves.
        let copies = reader.closed_copies(&to, &HashSet::new(), &origins, &look);
        assert_eq!(copies.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(), ["claude:claude2:c0"]);
        let copy = &copies[0];
        assert_eq!((copy.status, copy.live, copy.cwd.as_str(), copy.first_prompt.as_deref(), copy.continues.as_deref()), (crate::model::Status::Stopped, false, "/Users/me/app", Some("Fix the build"), Some("s1")));
        assert_eq!(copy.reply_tail.as_deref(), Some("Fixed it."));
        assert_eq!(copy.origin, Some(SessionOrigin { key: "claude:claude:s1".into(), how: OriginHow::Fork }));
        assert!(reader.closed_copies(&from, &HashSet::new(), &origins, &look).is_empty());

        // Opened, or sent a message, it's made again from that conversation under its own ID.
        // Without a title beyond its first prompt, no --name is locked in.
        let path = crate::util::sh_quote(&transcript.to_string_lossy());
        assert_eq!(copy.resume_command, Some(format!("claude2 --resume {path} --fork-session --session-id c0")));
        let home_of = |name: &str| (name == "claude").then(|| old_home.to_path_buf());
        let (input, _) = claude_resume_input(&to, &resume_args(&to, copy, home_of), "Go on", None, None, None);
        assert_eq!(input, format!("claude2 --resume {path} --fork-session --session-id c0 \"${}\"\n", crate::start::PROMPT_VAR));
        // When the session has a title of its own, --name carries it onto the copy, once.
        let titled = Session { title: "Northwind build fix".into(), ..copy.clone() };
        let (titled_input, _) = claude_resume_input(&to, &resume_args(&to, &titled, home_of), "Go on", None, None, None);
        assert_eq!(titled_input, format!("claude2 --resume {path} --fork-session --session-id c0 --name 'Northwind build fix' \"${}\"\n", crate::start::PROMPT_VAR));
        let (bg_from, bg_name) = resume_job_from(&to, &titled, home_of);
        assert_eq!(resume_job_command(&to, &bg_from, bg_name, None, "Go on", None, None, None, &[]), format!("claude2 --resume {path} --fork-session --session-id c0 --name 'Northwind build fix' --bg -- 'Go on'"));

        // While its process runs the registry has it, and the reader shows it from there.
        assert!(reader.closed_copies(&to, &HashSet::from(["c0"]), &origins, &look).is_empty());
        // With the conversation it was moved with gone too, there's nothing left to go on with.
        assert!(Reader::default().closed_copies(&to, &HashSet::new(), &origins, &look).is_empty());
        // Archived, it stays archived until it's active again.
        let archived = crate::state::SeenState { archived: vec![crate::state::ArchivedSession { key: "claude:claude2:c0".into(), at: copy.last_activity, only_here: false, done: false }], ..Default::default() };
        let look_archived = Look { seen: &archived, ..look };
        assert!(reader.closed_copies(&to, &HashSet::new(), &origins, &look_archived)[0].archived);

        // Once its first message has written its own transcript, it resumes by its own ID,
        // carrying its title onto a background job so --bg doesn't auto-name it from the prompt.
        let own = new_home.join("projects").join("-Users-me-app");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("c0.jsonl"), "{}\n").unwrap();
        let own_untitled = Session { continues: None, ..copy.clone() };
        assert_eq!(resume_args(&to, &own_untitled, home_of), "c0");
        let (bg_from, bg_name) = resume_job_from(&to, &own_untitled, home_of);
        assert_eq!(resume_job_command(&to, &bg_from, bg_name, None, "Go on", None, None, None, &[]), "claude2 --resume c0 --bg -- 'Go on'");
        let own_titled = Session { title: "Northwind build fix".into(), ..own_untitled };
        let (bg_from, bg_name) = resume_job_from(&to, &own_titled, home_of);
        assert_eq!(resume_job_command(&to, &bg_from, bg_name, None, "Go on", None, None, None, &[]), "claude2 --resume c0 --name 'Northwind build fix' --bg -- 'Go on'");

        // A conversation whose last turn an API error ended moves without it: the copy hasn't
        // taken a turn, so it has nothing to try again.
        let mut errored = std::fs::read_to_string(&transcript).unwrap();
        errored.push_str(r#"{"type":"assistant","sessionId":"s1","cwd":"/Users/me/app","timestamp":"2026-09-23T15:02:00.000Z","error":"server_error","isApiErrorMessage":true,"message":{"model":"<synthetic>","content":[{"type":"text","text":"API Error: Connection refused — a firewall or proxy may be blocking it (ECONNREFUSED)"}]}}"#);
        errored.push('\n');
        std::fs::write(&transcript, errored).unwrap();
        let look = Look { seen: &seen, since: 0, now, ps: Default::default() };
        let mut reader = Reader::default();
        reader.apply(&from, std::slice::from_ref(&transcript), &look);
        let source = reader.moved_copy("claude2", origins.origin_of("claude:claude2:c0")).unwrap();
        assert!(source.transcript.1.api_error.is_some() && source.transcript.1.connection_lost.is_some());
        let copy = &reader.closed_copies(&to, &HashSet::new(), &origins, &look)[0];
        assert_eq!((copy.api_error.as_ref(), copy.connection_lost.as_ref(), copy.limit.as_ref()), (None, None, None));
    }

    #[test]
    fn signing_in_runs_auth_login_with_the_email_it_last_signed_in_with() {
        use crate::harness::Adapter as _;
        let home = crate::fixtures::scratch("sign-in");
        let account = AccountCfg { name: "claude2".into(), harness: "claude".into(), home: home.to_string_lossy().into(), command: Some("claude2".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        assert_eq!(ClaudeCode.sign_in_command(&account), "claude2 auth login");
        std::fs::write(home.join(".claude.json"), r#"{"oauthAccount":{"emailAddress":"sam@example.com"}}"#).unwrap();
        assert_eq!(ClaudeCode.sign_in_command(&account), "claude2 auth login --email 'sam@example.com'");
    }

    #[test]
    fn the_reader_takes_in_transcripts_and_hands_new_lines_on() {
        use crate::harness::Reader as _;
        use std::io::Write;

        let home = crate::fixtures::scratch("claude-reader");
        let project = home.join("projects").join("-Users-me-app");
        std::fs::create_dir_all(project.join("s1/subagents")).unwrap();
        let account = AccountCfg { name: "claude9".into(), harness: "claude".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let seen = crate::state::SeenState::default();
        let now = parse_rfc3339_ms("2026-09-23T16:00:00.000Z").unwrap();
        let look = Look { seen: &seen, since: 0, now, ps: Default::default() };
        let mut reader = Reader::default();
        let transcript = project.join("s1.jsonl");
        assert!(reader.owns(&account, &transcript) && reader.owns(&account, &home.join("sessions/41.json")));
        assert!(!reader.owns(&account, &home.join("settings.json")), "only its sessions and transcripts are its to read");

        let mut file = std::fs::File::create(&transcript).unwrap();
        writeln!(file, r#"{{"type":"user","sessionId":"s1","cwd":"/Users/me/app","timestamp":"2026-09-23T15:00:00.000Z","message":{{"role":"user","content":"Fix the build"}}}}"#).unwrap();
        let first = reader.apply(&account, std::slice::from_ref(&transcript), &look);
        assert!(first.dirty && first.added && first.lines.is_empty(), "a transcript read for the first time is a new session");
        // Its lines so far are handed on whole, for the engine to read once.
        assert_eq!(first.found, [(transcript.clone(), "claude:claude9:s1".to_string())]);
        assert_eq!(reader.cwds(), ["/Users/me/app"]);
        let sessions = reader.sessions(&account, &look);
        assert_eq!((sessions.len(), sessions[0].key.as_str()), (1, "claude:claude9:s1"));

        // What it wrote since is handed on, from where the last read ended.
        let before = std::fs::metadata(&transcript).unwrap().len();
        writeln!(file, r#"{{"type":"assistant","timestamp":"2026-09-23T15:01:00.000Z","message":{{"content":[{{"type":"text","text":"Done."}}]}}}}"#).unwrap();
        let next = reader.apply(&account, std::slice::from_ref(&transcript), &look);
        assert!(next.dirty && !next.added && next.found.is_empty());
        assert_eq!(next.lines.iter().map(|l| (l.key.as_str(), l.from, l.to)).collect::<Vec<_>>(), [("claude:claude9:s1", before, std::fs::metadata(&transcript).unwrap().len())]);

        // A subagent's log counts for its session, and each stretch of it is handed on once.
        let log = project.join("s1/subagents/agent-a.jsonl");
        std::fs::write(&log, "{}\n").unwrap();
        let sub = reader.apply(&account, std::slice::from_ref(&log), &look);
        assert_eq!(sub.lines.iter().map(|l| (l.key.as_str(), l.from, l.to)).collect::<Vec<_>>(), [("claude:claude9:s1", 0, 3)]);
        assert!(reader.apply(&account, std::slice::from_ref(&log), &look).lines.iter().all(|l| l.from == l.to));
        assert!(reader.logs().contains(&(log.clone(), "claude:claude9:s1".to_string())));

        // A subagent started once the session had gone into a worktree logs under that
        // worktree's project; a session the reader doesn't keep has none listed.
        let elsewhere = home.join("projects").join("-Users-me-app-wt").join("s1").join("subagents").join("agent-b.jsonl");
        let stranger = home.join("projects").join("-Users-me-app-wt").join("s2").join("subagents").join("agent-c.jsonl");
        for f in [&elsewhere, &stranger] {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "{}\n").unwrap();
        }
        let mut logs = reader.logs();
        logs.sort();
        let key = |id: &str| format!("claude:claude9:{id}");
        // Paths sort by their parts: the project before the one whose name runs on, a folder before
        // the file named as it is with more after.
        assert_eq!(logs, [(log, key("s1")), (transcript.clone(), key("s1")), (elsewhere, key("s1"))]);

        // A transcript come on late, as one resumed from before the window is, goes with its
        // subagents' logs so far, wherever they are; after that only their new lines are handed on.
        let old = project.join("s3.jsonl");
        let old_sub = home.join("projects").join("-Users-me-app-wt").join("s3").join("subagents").join("agent-d.jsonl");
        std::fs::create_dir_all(old_sub.parent().unwrap()).unwrap();
        std::fs::write(&old_sub, "{}\n").unwrap();
        std::fs::write(&old, "{\"type\":\"user\",\"sessionId\":\"s3\",\"cwd\":\"/Users/me/app\",\"timestamp\":\"2026-09-20T15:00:00.000Z\",\"message\":{\"role\":\"user\",\"content\":\"Publish the report\"}}\n").unwrap();
        let mut late = reader.apply(&account, std::slice::from_ref(&old), &look).found;
        late.sort();
        assert_eq!(late, [(old, key("s3")), (old_sub.clone(), key("s3"))]);
        assert!(reader.apply(&account, std::slice::from_ref(&old_sub), &look).lines.iter().all(|l| l.from == l.to));
    }

    /// Touching old transcript files (backups, migrations) bumps file mtime into the 14-day scan
    /// window without adding conversation activity. Only transcripts whose last activity is within
    /// `look.since` stay, besides live and pinned ones; sessions also age out once `look.since`
    /// passes their last activity.
    #[test]
    fn old_transcripts_with_recent_mtime_are_filtered_by_last_activity() {
        use crate::harness::Reader as _;

        let home = crate::fixtures::scratch("claude-last-activity-window");
        let project = home.join("projects").join("-Users-me-app");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(home.join("sessions")).unwrap();
        let account = AccountCfg { name: "claude9".into(), harness: "claude".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };

        let now = parse_rfc3339_ms("2026-11-30T12:00:00.000Z").unwrap();
        let mtime = std::time::UNIX_EPOCH + std::time::Duration::from_millis(now as u64);
        let write_tr = |id: &str, ts: &str, cwd: &str| {
            let path = project.join(format!("{id}.jsonl"));
            std::fs::write(&path, format!("{{\"type\":\"user\",\"sessionId\":\"{id}\",\"cwd\":\"{cwd}\",\"timestamp\":\"{ts}\",\"message\":{{\"role\":\"user\",\"content\":\"Work on {id}\"}}}}\n")).unwrap();
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(mtime).unwrap();
            path
        };
        let recent = write_tr("recent", "2026-11-28T12:00:00.000Z", "/Users/me/recent");
        let _old = write_tr("old", "2026-09-25T12:00:00.000Z", "/Users/me/old");
        let _old_pinned = write_tr("old-pinned", "2026-09-25T12:00:00.000Z", "/Users/me/pinned");
        let _old_live = write_tr("old-live", "2026-09-25T12:00:00.000Z", "/Users/me/live");
        let pid = std::process::id();
        std::fs::write(
            home.join(format!("sessions/{pid}.json")),
            serde_json::json!({ "pid": pid, "sessionId": "old-live", "cwd": "/Users/me/live", "status": "idle" }).to_string(),
        )
        .unwrap();

        let since = now - 14 * crate::util::DAY_MS;
        let mut seen = crate::state::SeenState::default();
        seen.set_pinned(vec!["claude:claude9:old-pinned".into()]);
        let look = Look { seen: &seen, since, now, ps: Default::default() };

        let mut reader = Reader::default();
        reader.scan(std::slice::from_ref(&account), &look);
        let mut ids: Vec<String> = reader.sessions(&account, &look).into_iter().map(|s| s.id).collect();
        ids.sort();
        assert_eq!(ids, ["old-live", "old-pinned", "recent"], "old touched transcript is filtered out; pinned and live stay");
        assert!(!reader.cwds().iter().any(|c| c == "/Users/me/old"), "filtered transcript adds no worktree cwd");

        // Touching another old transcript while running doesn't bring it onto the board.
        let touched = write_tr("old-touched", "2026-09-20T12:00:00.000Z", "/Users/me/touched");
        let applied = reader.apply(&account, std::slice::from_ref(&touched), &look);
        assert!(!applied.dirty && !applied.added && applied.found.is_empty());
        assert!(reader.sessions(&account, &look).iter().all(|s| s.id != "old-touched"));

        // Once the 14-day window advances past `recent`'s last activity, it ages out too.
        let later = parse_rfc3339_ms("2026-12-20T12:00:00.000Z").unwrap();
        let later_look = Look { seen: &seen, since: later - 14 * crate::util::DAY_MS, now: later, ps: Default::default() };
        let mut later_ids: Vec<String> = reader.sessions(&account, &later_look).into_iter().map(|s| s.id).collect();
        later_ids.sort();
        assert_eq!(later_ids, ["old-live", "old-pinned"]);
        let _ = recent;
    }

    #[test]
    fn subagent_logs_wait_for_whole_lines_before_advancing() {
        use crate::harness::Reader as _;
        use std::io::Write;

        let home = crate::fixtures::scratch("claude-subagent-whole-lines");
        let project = home.join("projects").join("-Users-me-app");
        let sub_dir = project.join("s1/subagents");
        std::fs::create_dir_all(&sub_dir).unwrap();
        let account = AccountCfg { name: "claude9".into(), harness: "claude".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let seen = crate::state::SeenState::default();
        let now = parse_rfc3339_ms("2026-09-23T16:00:00.000Z").unwrap();
        let look = Look { seen: &seen, since: 0, now, ps: Default::default() };
        let mut reader = Reader::default();

        // A partial first line emits nothing until its newline lands.
        let log = sub_dir.join("agent-a.jsonl");
        std::fs::write(&log, "{\"a\":1}\n{\"b\":").unwrap();
        let first = reader.apply(&account, std::slice::from_ref(&log), &look);
        assert_eq!(first.lines.iter().map(|l| (l.from, l.to)).collect::<Vec<_>>(), [(0, 8)]);

        // Further bytes without a newline still wait.
        write!(std::fs::OpenOptions::new().append(true).open(&log).unwrap(), "2").unwrap();
        assert!(reader.apply(&account, std::slice::from_ref(&log), &look).lines.is_empty());

        // Completing the line delivers it whole in one NewLines range.
        writeln!(std::fs::OpenOptions::new().append(true).open(&log).unwrap(), "}}").unwrap();
        let done = reader.apply(&account, std::slice::from_ref(&log), &look);
        assert_eq!(done.lines.iter().map(|l| (l.from, l.to)).collect::<Vec<_>>(), [(8, std::fs::metadata(&log).unwrap().len())]);

        // Truncation resets cleanly without emitting an inverted range.
        std::fs::write(&log, "{\"c\":3").unwrap();
        assert!(reader.apply(&account, std::slice::from_ref(&log), &look).lines.is_empty());
        writeln!(std::fs::OpenOptions::new().append(true).open(&log).unwrap(), "}}").unwrap();
        let reset = reader.apply(&account, std::slice::from_ref(&log), &look);
        assert_eq!(reset.lines.iter().map(|l| (l.from, l.to)).collect::<Vec<_>>(), [(0, std::fs::metadata(&log).unwrap().len())]);
    }

    /// Cross-account `Claude::move_to_codealong` removes the copied target transcript if `adopt`
    /// fails before pickup, but preserves it once `session/resume` succeeded and persisted the new
    /// session ID (for example when plain Stop cancels the initial prompt during pickup).
    #[test]
    fn move_to_codealong_preserves_target_transcript_after_pickup_and_removes_on_pre_pickup_error() {
        use crate::harness::Adapter as _;

        crate::acp::init(|_| {});
        let dir = crate::fixtures::scratch("claude-move-to-codealong");
        let work_dir = dir.join("work");
        let from_home = dir.join("from-home");
        let to_home = dir.join("to-home");
        std::fs::create_dir_all(&work_dir).unwrap();
        let slug = "-work";
        let src_project = from_home.join("projects").join(slug);
        std::fs::create_dir_all(&src_project).unwrap();
        std::fs::create_dir_all(to_home.join("projects")).unwrap();
        let src_tr = src_project.join("src-1.jsonl");
        std::fs::write(
            &src_tr,
            format!("{{\"type\":\"user\",\"sessionId\":\"src-1\",\"cwd\":\"{}\",\"timestamp\":\"2026-11-30T12:00:00.000Z\",\"message\":{{\"role\":\"user\",\"content\":\"Hello\"}}}}\n", work_dir.display()),
        )
        .unwrap();

        let from = AccountCfg { name: "claude-move-from".into(), harness: "claude".into(), home: from_home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let mut s = crate::fixtures::session("claude:claude-move-from:src-1");
        s.id = "src-1".into();
        s.cwd = work_dir.to_string_lossy().into_owned();
        let ctx = crate::harness::Ctx::of(&from);
        let list_dests = || -> Vec<PathBuf> {
            let p = to_home.join("projects").join(slug);
            std::fs::read_dir(&p).ok().into_iter().flatten().filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e == "jsonl")).collect()
        };

        // Case A: pre-pickup `session/resume` error -> copied transcript must be cleaned up.
        let fail_script = dir.join("fail-adapter.sh");
        std::fs::write(
            &fail_script,
            r#"#!/bin/sh
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":1,"agentCapabilities":{"sessionCapabilities":{"resume":{}}}}}\n' "$id" ;;
    *'"method":"session/resume"'*) printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32000,"message":"resume rejected"}}\n' "$id" ;;
  esac
done
"#,
        )
        .unwrap();
        let to_fail = AccountCfg { name: "claude-move-to-fail".into(), harness: "claude".into(), home: to_home.to_string_lossy().into_owned(), command: None, start: None, acp: Some(format!("sh '{}'", fail_script.display())), monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let err = ClaudeCode.move_to_codealong(&ctx, &s, &to_fail, &work_dir, "Carry on", None, None, Some(crate::acp::QueueAuthor::Codealong)).unwrap_err().to_string();
        assert!(err.contains("resume rejected"), "{err}");
        assert!(list_dests().is_empty(), "pre-pickup failure must delete copied transcript: {:?}", list_dests());

        // Case B: Stop arrives during `session/resume`; resume succeeds and persists the session,
        // so `move_to_codealong` must preserve the copied `.jsonl` transcript on disk.
        let gate = dir.join("release");
        let heard = dir.join("heard");
        let stop_script = dir.join("stop-adapter.sh");
        std::fs::write(
            &stop_script,
            format!(
                r#"#!/bin/sh
while IFS= read -r line; do
  printf '%s\n' "$line" >> '{}'
  id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) printf '{{"jsonrpc":"2.0","id":%s,"result":{{"protocolVersion":1,"agentCapabilities":{{"sessionCapabilities":{{"resume":{{}},"close":{{}}}}}}}}}}\n' "$id" ;;
    *'"method":"session/resume"'*)
      while [ ! -f '{}' ]; do sleep 0.05; done
      printf '{{"jsonrpc":"2.0","id":%s,"result":{{"configOptions":[]}}}}\n' "$id" ;;
    *'"method":"session/close"'*) printf '{{"jsonrpc":"2.0","id":%s,"result":{{}}}}\n' "$id" ;;
  esac
done
"#,
                heard.display(),
                gate.display()
            ),
        )
        .unwrap();
        let to_stop = AccountCfg { name: "claude-move-to-stop".into(), harness: "claude".into(), home: to_home.to_string_lossy().into_owned(), command: None, start: None, acp: Some(format!("sh '{}'", stop_script.display())), monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let from_bg = from.clone();
        let s_bg = s.clone();
        let to_bg = to_stop.clone();
        let work_bg = work_dir.clone();
        let mover = std::thread::spawn(move || {
            let ctx = crate::harness::Ctx::of(&from_bg);
            ClaudeCode.move_to_codealong(&ctx, &s_bg, &to_bg, &work_bg, "Initial prompt", None, None, Some(crate::acp::QueueAuthor::User))
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let new_id = loop {
            if let Ok(text) = std::fs::read_to_string(&heard) {
                if let Some(line) = text.lines().find(|l| l.contains(r#""method":"session/resume""#)) {
                    let v: serde_json::Value = serde_json::from_str(line).unwrap();
                    break v.pointer("/params/sessionId").and_then(serde_json::Value::as_str).unwrap().to_string();
                }
            }
            assert!(std::time::Instant::now() < deadline, "timed out waiting for move_to_codealong session/resume");
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        let new_key = Session::key_for(Harness::Claude, &to_stop.name, &new_id);
        crate::acp::cancel_and_wait(&new_key).unwrap();
        std::fs::write(&gate, "go").unwrap();
        let stop_err = mover.join().unwrap().unwrap_err().to_string();
        assert!(stop_err.contains("Stopped before it was sent"), "{stop_err}");
        assert!(crate::acp::hosts(&new_key), "post-pickup Stop must keep session hosted");
        let dests = list_dests();
        assert_eq!(dests.len(), 1, "post-pickup Stop must preserve target transcript: {dests:?}");
        assert!(dests[0].file_name().unwrap().to_string_lossy().starts_with(&new_id));

        let _ = crate::acp::release(&new_key, Harness::Claude);
    }

    #[test]
    fn sync_chrome_profile_writes_profiles_bridge_device_id_into_claude_state() {
        const DEV_ID: &str = "11111111-2222-4333-8444-555555555555";
        let dir = crate::fixtures::scratch("claude-chrome-sync");
        let acct_home = dir.join("claude-work");
        let chrome_root = dir.join("Chrome");
        let ext_dir = chrome_root.join("Profile 12").join("Local Extension Settings").join("fcoeoabgfenejglbffodgkkbkcdhcgfn");
        std::fs::create_dir_all(&acct_home).unwrap();
        std::fs::create_dir_all(&ext_dir).unwrap();
        std::fs::write(acct_home.join(".claude.json"), "{\n  \"numStartups\": 2\n}\n").unwrap();
        std::fs::write(ext_dir.join("000010.log"), crate::chrometabs::tests::make_log(1, &[(b"bridgeDeviceId", 1, format!("\"{DEV_ID}\"").as_bytes())])).unwrap();

        let profile = crate::chrome::Profile { id: "Work".into(), name: "Work".into(), dir: "Profile 12".into(), email: None, browser: crate::chrome::Browser::Chrome };
        assert!(sync_chrome_profile_in(&acct_home, &profile, &chrome_root).unwrap());
        // Second call is an idempotent no-op.
        assert!(!sync_chrome_profile_in(&acct_home, &profile, &chrome_root).unwrap());

        let state: Value = serde_json::from_str(&std::fs::read_to_string(acct_home.join(".claude.json")).unwrap()).unwrap();
        assert_eq!(state.pointer("/chromeExtension/pairedDeviceId").and_then(Value::as_str), Some(DEV_ID));
        assert_eq!(state.pointer("/chromeExtension/pairedDeviceName").and_then(Value::as_str), Some("Work"));
        assert_eq!(state.get("numStartups").and_then(Value::as_u64), Some(2));
    }

    #[test]
    fn claude_chrome_status_reports_missing_disabled_and_paired_states() {
        use crate::chrome::{Browser, Env, Profile, RemoteDebugging};
        use crate::model::{ChromeSetupKind, ChromeState};
        const DEV_ID: &str = "11111111-2222-4333-8444-555555555555";
        const EXT: &str = "fcoeoabgfenejglbffodgkkbkcdhcgfn";
        let dir = crate::fixtures::scratch("claude-chrome-status");
        let acct_home = dir.join("claude-work");
        let chrome_root = dir.join("Chrome");
        let work = Profile { id: "Work".into(), name: "Work".into(), dir: "Profile 12".into(), email: None, browser: Browser::Chrome };
        let env = Env {
            data_dir: chrome_root.clone(),
            profiles: vec![work.clone()],
            remote: RemoteDebugging { chrome_installed: true, ..Default::default() },
        };
        std::fs::create_dir_all(&acct_home).unwrap();
        std::fs::create_dir_all(chrome_root.join("Profile 12")).unwrap();

        // Missing extension offers InstallExtension.
        let missing = claude_chrome_status(Some("Work"), &acct_home, &env);
        assert_eq!(missing.state, ChromeState::NeedsSetup);
        assert_eq!(missing.setup, Some(ChromeSetupKind::InstallExtension));

        // Installed + enabled + native host + bridge device + paired => Ready.
        let prof = chrome_root.join("Profile 12");
        std::fs::create_dir_all(prof.join("Extensions").join(EXT).join("1.0.0_0")).unwrap();
        std::fs::write(
            prof.join("Secure Preferences"),
            format!(r#"{{"extensions":{{"settings":{{"{EXT}":{{"disable_reasons":[],"path":"{EXT}/1.0.0_0"}}}}}}}}"#),
        )
        .unwrap();
        std::fs::create_dir_all(chrome_root.join("NativeMessagingHosts")).unwrap();
        std::fs::write(chrome_root.join("NativeMessagingHosts/com.anthropic.claude_code_browser_extension.json"), "{}").unwrap();
        let ldb = prof.join("Local Extension Settings").join(EXT);
        std::fs::create_dir_all(&ldb).unwrap();
        std::fs::write(ldb.join("000010.log"), crate::chrometabs::tests::make_log(1, &[(b"bridgeDeviceId", 1, format!("\"{DEV_ID}\"").as_bytes())])).unwrap();
        std::fs::write(acct_home.join(".claude.json"), format!(r#"{{"chromeExtension":{{"pairedDeviceId":"{DEV_ID}"}}}}"#)).unwrap();

        let ready = crate::os::as_if(crate::os::Os::MacOs, || claude_chrome_status(Some("Work"), &acct_home, &env));
        assert_eq!(ready.state, ChromeState::Ready);
        assert!(ready.detail.contains("Paired with Chrome’s Work profile"), "{}", ready.detail);

        // Windows missing registry entry must NOT claim Chrome ready.
        crate::procs::stand_in::set(Some(Box::new(|_, _, _, _| Err(anyhow::anyhow!("reg.exe ERROR: The system was unable to find the specified registry key or value.")))));
        let win_missing = crate::os::as_if(crate::os::Os::Windows, || claude_chrome_status(Some("Work"), &acct_home, &env));
        crate::procs::stand_in::set(None);
        assert_eq!(win_missing.state, ChromeState::NeedsSetup);
        assert_eq!(win_missing.label, "Native host missing");
    }

    /// A background fork started with `--name` (`nameSource: "user"`) hasn't written its own
    /// transcript yet until its first prompt, so it borrows the parent transcript. Its own user
    /// name must win over the parent's `custom-title` / `agent-name` right away, while a job
    /// with only a derived name keeps inheriting the parent's title.
    #[test]
    fn forked_job_with_own_name_keeps_it_while_borrowing_parent_transcript() {
        use crate::harness::Adapter as _;
        let acct = AccountCfg { name: "claude-work".into(), harness: "claude".into(), home: "~/.claude-work".into(), command: Some("claude-work".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let parent_tr = TranscriptInfo {
            session_id: "parent-1111".into(),
            cwd: "/r/app".into(),
            title: Some("Qdrant image 1.20.4 on Debian".into()),
            agent_name: Some("Qdrant image 1.20.4 on Debian".into()),
            first_prompt: Some("Upgrade Qdrant".into()),
            last_ts: 1_790_200_000_000,
            ..Default::default()
        };
        let mut fork_reg = RegistryEntry {
            pid: 1,
            session_id: "fork-2222".into(),
            cwd: "/r/app".into(),
            status: "idle".into(),
            kind: Some("bg".into()),
            job_id: Some("fork2222".into()),
            entrypoint: Some("cli".into()),
            name: Some("Qdrant image 1.20.4 on Debian (fork)".into()),
            name_source: Some("user".into()),
            resumes: Some("parent-1111".into()),
            started_at: Some(1_790_200_000_000),
            status_updated_at: Some(1_790_200_000_000),
            ..Default::default()
        };
        let borrowed = reader::borrowed_transcript_info(&parent_tr, Some(&fork_reg)).expect("clears parent title");
        assert_eq!(borrowed.title, None);
        assert_eq!(borrowed.agent_name, None);
        let s = session::claude_session(&acct, Some(&fork_reg), Some(&borrowed), 0, 1_790_200_000_000, &session::Quiet::default()).unwrap();
        assert_eq!(s.title, "Qdrant image 1.20.4 on Debian (fork)");

        // Without a user/peer name, the borrowed parent title stays intact.
        fork_reg.name = Some("derived-slug".into());
        fork_reg.name_source = Some("derived".into());
        assert!(reader::borrowed_transcript_info(&parent_tr, Some(&fork_reg)).is_none());
        let inherited = session::claude_session(&acct, Some(&fork_reg), Some(&parent_tr), 0, 1_790_200_000_000, &session::Quiet::default()).unwrap();
        assert_eq!(inherited.title, "Qdrant image 1.20.4 on Debian");

        // Renaming an unprompted fork must refuse rather than writing into the parent's transcript.
        let home = crate::fixtures::scratch("fork-rename-guard");
        let dir = home.join("projects/-r-app");
        std::fs::create_dir_all(&dir).unwrap();
        let parent_path = dir.join("parent-1111.jsonl");
        let before = "{\"type\":\"custom-title\",\"customTitle\":\"Qdrant image 1.20.4 on Debian\",\"sessionId\":\"parent-1111\"}\n";
        std::fs::write(&parent_path, before).unwrap();
        let local = AccountCfg { home: home.to_string_lossy().into(), ..acct };
        let mut fork_s = s;
        fork_s.continues = Some("parent-1111".into());
        fork_s.origin = Some(SessionOrigin { key: "claude:claude-work:parent-1111".into(), how: OriginHow::Fork });
        let err = ClaudeCode.rename(&crate::harness::Ctx::of(&local), &fork_s, "New fork name").unwrap_err();
        assert!(err.to_string().contains("has no transcript yet"), "{err}");
        assert_eq!(std::fs::read_to_string(&parent_path).unwrap(), before, "parent transcript stays untouched");

        // Fallback naming stamps custom-title onto a forked transcript beside the original's.
        let copy_path = dir.join("copy-3333.jsonl");
        std::fs::write(&copy_path, "{\"type\":\"user\",\"sessionId\":\"copy-3333\"}\n").unwrap();
        name_fork_transcript(&dir, "copy-3333", "Qdrant image 1.20.4 on Debian (fork)");
        let stamped = std::fs::read_to_string(&copy_path).unwrap();
        assert!(stamped.contains(r#""customTitle":"Qdrant image 1.20.4 on Debian (fork)""#), "{stamped}");
        assert_eq!(names::kept_name(&copy_path).as_deref(), Some("Qdrant image 1.20.4 on Debian (fork)"));
    }
}
