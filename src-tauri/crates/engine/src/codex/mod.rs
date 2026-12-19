//! Codex, in its app and in its terminal UI. Everything Codealong knows of its files, sockets
//! and commands is in this folder: here the adapter (`Codex`), which answers for a thread and
//! for an account, and the reader, which keeps the thread names and the rollouts read for the
//! board. Beside it: rollouts and the thread index (rollout.rs), the conversation a rollout
//! holds (conversation.rs), its app-server, for what Codex does itself (appserver.rs), the
//! socket the app's windows talk on (ipc.rs), the app's logs (applog.rs), its follow-up queue
//! (queue.rs), its terminal UIs (terminals.rs), side conversations (side.rs), pictures drawn
//! for Codealong (draw.rs), the models an account offers (models.rs), plan usage (usage.rs) and
//! whether OpenAI may train on the account (training.rs). See .claude/rules/codex.md.

mod applog;
mod appserver;
mod aside;
mod asks;
mod automations;
mod background;
#[cfg(test)]
pub use background::{LeftRunning, Terminals};
mod conversation;
mod draw;
mod mcp;
pub mod ipc;
mod models;
mod queue;
mod resets;
mod rollout;
mod screen;
pub mod session;
mod side;
mod terminals;
mod hook;
mod signin;
mod training;
mod trust;
mod turns;
mod usage;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::config::AccountCfg;
use crate::harness::{Applied, Base as _, DatabaseMarks, Look, NewLines};
use crate::model::{Harness, QueuedMessage, Session, Usage};
use crate::transcript::Page;
use crate::util::{mtime_ms, parse_rfc3339_ms, read_first_line};

use conversation::open_calls;
use ipc::{codex_interrupt_turn, codex_start_turn};
use rollout::{app_project_roots, archived_rollout_files, chats_dir, never_shown, parse_meta, parse_rollout, prose_of, read_index, rollout_files, thread_id_of};
use side::{last_turn, SideThread};
use terminals::{codex_cli, held_rollouts, TERMINAL_UI, latest_day, pair_terminals, terminals, Terminal};

pub use appserver::trust_hook;
pub use conversation::{conversation_items, with_images_before};
#[cfg(test)]
pub use aside::Aside;
#[cfg(test)]
pub use rollout::{PendingCall, SleepCall};
pub use rollout::ThreadInfo;

/// What the hook Codealong puts in a Codex account (hook.rs) does with the approval Codex hands
/// it: notes it for the reader (asks.rs). Nothing is said of a note that couldn't be written: the
/// hook prints nothing whatever happens, and Codex's own prompt comes up either way.
pub fn note_permission_request(hook: &Value) {
    if let Some(note) = asks::from_hook(hook, crate::util::now_ms()) {
        let _ = asks::write(&asks::dir(), &note);
    }
}

/// The Codex app's bundle ID. The ChatGPT chat app has the same name, so the app is known by this.
pub const APP_BUNDLE_ID: &str = "com.openai.codex";

/// The Codex CLI inside the Codex app, which ships as ChatGPT.app now (an older Codex.app may
/// be there too). The ChatGPT chat app has the same name, so the app is known by its bundle id.
/// From 26.924 the CLI is a package under `codex-cli`; before, a single `codex` binary.
pub(crate) fn codex_app_cli() -> Option<PathBuf> {
    let apps = ["ChatGPT.app", "Codex.app"].iter().filter_map(|b| crate::detect::app(b)).filter(|a| crate::detect::bundle_id_is(a, APP_BUNDLE_ID));
    apps.flat_map(|a| ["Contents/Resources/codex-cli/bin/codex", "Contents/Resources/codex"].map(|p| a.join(p))).find(|p| p.is_file())
}

/// Codex (`harness::Adapter`): its rollout for the conversation. Approvals aren't recorded
/// anywhere Codealong can read, so they're answered in Codex.
/// How many folders down from a skills folder Codex looks for a `SKILL.md`.
const SKILL_DEPTH: usize = 6;

pub struct Codex;

impl crate::harness::Adapter for Codex {
    fn spec(&self) -> &'static crate::detect::Spec {
        const SPEC: crate::detect::Spec = crate::detect::Spec { harness: "codex", program: Some("codex"), default_command: None, var: Some(("CODEX_HOME", None)), default_dir: "~/.codex", siblings: Some(".codex") };
        &SPEC
    }

    fn matches_author_line(&self, lower: &str, email_domains: bool) -> bool {
        lower.contains("codex") || (email_domains && lower.contains("@openai.com"))
    }

    /// Its sign-in is `auth.json` in its folder.
    fn signed_in(&self, home: &Path) -> (bool, Option<String>) {
        (has_sign_in(home), None)
    }

    /// Codex wants its folder to exist before it will use it.
    fn sign_in_command(&self, account: &crate::config::AccountCfg) -> String {
        format!("mkdir -p {} && {} login", account.home, codex_cli(account.command()))
    }

    /// Device-code sign-in (`login --device-auth`): it prints a page of OpenAI's and a one-time
    /// code to enter there, and signs in by itself once you have, printing "Successfully logged
    /// in" and ending 0 (0.173.0). Plain `login` waits for a browser on this machine
    /// (`localhost`). The code lasts 15 minutes (signinrun.rs `LASTS_MS`).
    fn remote_sign_in(&self) -> Option<crate::signinrun::Remote> {
        Some(crate::signinrun::Remote { command: |a| format!("{} --device-auth", crate::harness::Adapter::sign_in_command(&Codex, a)), env: &[], read: device_code })
    }

    /// Improve the model for everyone, in ChatGPT's data controls.
    fn training(&self, account: &crate::config::AccountCfg) -> crate::training::Training {
        training::read(account)
    }

    fn stop_training(&self, account: &crate::config::AccountCfg) -> anyhow::Result<()> {
        training::stop(account)
    }

    /// Codex's reset credits, through an app-server.
    fn resets(&self, account: &crate::config::AccountCfg) -> crate::resets::Resets {
        resets::read(account)
    }

    fn use_reset(&self, account: &crate::config::AccountCfg, credit: Option<&str>) -> anyhow::Result<crate::resets::Outcome> {
        resets::use_one(account, credit)
    }

    /// `auth.json`'s token's claims.
    fn local_sign_in(&self, account: &crate::config::AccountCfg) -> Option<crate::signin::Local> {
        signin::local(account)
    }

    /// The account OpenAI lists for the token.
    fn verify_sign_in(&self, account: &crate::config::AccountCfg) -> std::result::Result<crate::signin::Said, crate::signin::NotSaid> {
        signin::verify(account)
    }

    /// Its ChatGPT apps, its config.toml's servers and its plugins'.
    fn mcp(&self, account: &crate::config::AccountCfg) -> crate::mcp::Mcp {
        mcp::read(account)
    }

    fn chrome_status(&self, account: &crate::config::AccountCfg, home: &Path, env: &crate::chrome::Env) -> Option<crate::model::ChromeStatus> {
        Some(mcp::chrome_status(account, home, env))
    }

    fn setup_chrome(&self, account: &crate::config::AccountCfg, kind: crate::model::ChromeSetupKind) -> anyhow::Result<(String, bool)> {
        mcp::setup_chrome(account, kind)
    }

    fn browser_events(&self, line: &str, _scope: &str) -> Vec<crate::chrometabs::Event> {
        let Ok(v) = serde_json::from_str::<Value>(line) else { return Vec::new() };
        let Some(p) = v.get("payload") else { return Vec::new() };
        let at = v.get("timestamp").and_then(Value::as_str).and_then(crate::util::parse_rfc3339_ms).unwrap_or(0);
        match (v.get("type").and_then(Value::as_str), p.get("type").and_then(Value::as_str)) {
            (Some("event_msg"), Some("item_completed")) => {
                let Some(it) = p.get("item").filter(|i| i.get("type").and_then(Value::as_str) == Some("McpToolCall")) else {
                    return Vec::new();
                };
                let server = it.get("server").and_then(Value::as_str).map(String::from);
                let tool = it.get("tool").and_then(Value::as_str).unwrap_or("").to_string();
                let args = it.get("arguments").cloned().unwrap_or(Value::Null);
                let Some(res) = it.get("result") else { return Vec::new() };
                let is_error = res.get("isError").and_then(Value::as_bool) == Some(true);
                let text = res.get("content").and_then(crate::chrometabs::text_from_content).unwrap_or_default();
                let id = it.get("call_id").or_else(|| it.get("id")).and_then(Value::as_str).map(String::from);
                let done_at = p.get("completed_at_ms").and_then(Value::as_i64).unwrap_or(at);
                vec![crate::chrometabs::Event::Complete { id, server, tool, args, text, is_error, succeeded: !is_error, at: done_at }]
            }
            (Some("response_item"), Some("function_call" | "custom_tool_call")) => {
                let Some(call_id) = p.get("call_id").and_then(Value::as_str) else { return Vec::new() };
                let tool = p.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                let server = p.get("namespace").and_then(Value::as_str).map(String::from);
                let raw_args = p.get("arguments").or_else(|| p.get("input")).unwrap_or(&Value::Null);
                let args = match raw_args {
                    Value::String(s) => serde_json::from_str::<Value>(s).unwrap_or_else(|_| Value::String(s.clone())),
                    other => other.clone(),
                };
                vec![crate::chrometabs::Event::Call { id: call_id.to_string(), server, tool, args }]
            }
            (Some("response_item"), Some("function_call_output" | "custom_tool_call_output")) => {
                let Some(call_id) = p.get("call_id").and_then(Value::as_str) else { return Vec::new() };
                let text = p.get("output").and_then(crate::chrometabs::text_from_content).unwrap_or_default();
                // `function_call_output` carries no structured `isError` boolean; `chrometabs`
                // checks error patterns and requires positive confirmation before fallback URLs.
                vec![crate::chrometabs::Event::Result { id: call_id.to_string(), text, is_error: false, succeeded: false, at }]
            }
            _ => Vec::new(),
        }
    }

    fn installed(&self, _home: &Path, on_path: &dyn Fn(&str) -> bool) -> bool {
        on_path("codex") || codex_app_cli().is_some()
    }

    /// The CLI inside the Codex app counts (`codex_cli`). Another home than yours (a test's)
    /// isn't looked into: the PATH and the app are this Mac's.
    fn missing_cli(&self, account: &crate::config::AccountCfg, home: &Path) -> Option<&'static str> {
        crate::harness::missing_program(account.command(), "codex", home, || home != crate::util::home() || self.installed(home, &crate::detect::on_user_path))
    }

    fn folder_use(&self, dir: &Path) -> crate::harness::FolderUse {
        let sessions = dir.join("sessions");
        crate::harness::FolderUse {
            has_data: sessions.is_dir() || dir.join("auth.json").is_file(),
            last_used: [dir.join("session_index.jsonl"), latest_day(&sessions).unwrap_or_default()].iter().filter_map(|p| mtime_ms(p)).max(),
            signed_in: false,
        }
    }

    fn skills_dir(&self, account: &crate::config::AccountCfg) -> Option<PathBuf> {
        Some(account.home_path().join("skills"))
    }

    /// `.agents/skills` in each folder from the project's root to the session's, and the
    /// project's `.codex/skills` (its core-skills loader, which looks six folders down).
    fn worktree_skills(&self, folders: &[PathBuf]) -> Vec<crate::skills::Root> {
        folders.iter().flat_map(|dir| [crate::skills::Root::skills(dir.join(".agents/skills"), SKILL_DEPTH), crate::skills::Root::skills(dir.join(".codex/skills"), SKILL_DEPTH)]).collect()
    }

    /// Its home's `skills` (the ones Codex ships are in `.system` there) and `~/.agents/skills`.
    fn account_skills(&self, account: &crate::config::AccountCfg) -> Vec<crate::skills::Root> {
        let own = account.home_path().join("skills");
        vec![crate::skills::Root::skills(own.clone(), SKILL_DEPTH), crate::skills::Root::skills(own.join(".system"), SKILL_DEPTH), crate::skills::Root::skills(crate::util::home().join(".agents/skills"), SKILL_DEPTH)]
    }

    /// `$name` anywhere in a prompt's text loads the skill, however the prompt gets there: its
    /// core scans every text input for them. (Two skills of one name are both passed over; the
    /// TUI writes a link to the file then, which needs the path as the session sees it.)
    fn skill_mention(&self, name: &str) -> Option<String> {
        Some(format!("${name}"))
    }

    fn acp(&self) -> Option<&dyn crate::harness::Acp> {
        Some(self)
    }

    /// Where an account signed in with ChatGPT asks. One with an API key or a provider of its own
    /// asks elsewhere, and goes by this too, as a sign that the machine is online. Not
    /// `api.openai.com`, which answered on 2026-12-18 while this one still didn't resolve.
    fn api_address(&self) -> Option<&'static str> {
        Some("chatgpt.com:443")
    }

    /// In Codealong by default; the Codex app also runs the account in `~/.codex`.
    fn places(&self, account: &crate::config::AccountCfg, home: &Path) -> std::result::Result<Vec<crate::start::Place>, String> {
        use crate::start::Place;
        Ok(if crate::util::expand_in(&account.home, home) == home.join(".codex") { vec![Place::Codealong, Place::CodexApp, Place::Terminal, Place::Background] } else { vec![Place::Codealong, Place::Terminal, Place::Background] })
    }

    fn session_cwds(&self, home: &Path, since: i64) -> Vec<String> {
        crate::util::parallel_map(rollout_files(home, since, &HashSet::new()), |(p, _)| read_first_line(&p, 4 * 1024 * 1024).and_then(|l| parse_meta(&l)).map(|m| m.cwd))
    }

    /// Its rollout, by the id in the file name, archived or not.
    fn records(&self, account: &crate::config::AccountCfg, s: &crate::model::Session) -> Vec<PathBuf> {
        let suffix = format!("-{}.jsonl", s.id);
        let mut out = Vec::new();
        for root in ["sessions", "archived_sessions"] {
            walk_files(&account.home_path().join(root), 4, &mut |p| {
                if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("rollout-") && n.ends_with(&suffix)) {
                    out.push(p.to_path_buf());
                }
            });
        }
        out
    }

    fn conversation(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, before: Option<u64>, limit: usize) -> anyhow::Result<Page> {
        let rollout = record(self, ctx, s)?;
        Ok(with_images_before(&rollout, crate::transcript::file_page(&rollout, conversation_items, before, limit)?))
    }

    /// Its terminal UI runs a prompt led by `!` as a shell command of yours, typed or pasted
    /// (0.162.1, in tmux, 2026-11-03): "You ran …" with what it printed, recorded as a turn with
    /// no reply (`conversation::user_shell`). The app has no such way in from outside.
    fn typed_shell_commands(&self) -> bool {
        true
    }

    /// A thread in a terminal is typed into; any other goes through the app.
    fn routes(&self, _account: &crate::config::AccountCfg, s: &crate::model::Session) -> Vec<crate::send::Route> {
        // A thread open in a terminal gets it typed there; one made in the CLI and closed
        // resumes in a new terminal; the app's own go to the app.
        match (s.surface, s.pid) {
            (crate::model::Surface::Cli, Some(pid)) => vec![crate::send::Route::Type { pid }],
            (crate::model::Surface::Cli, None) => vec![crate::send::Route::Resume],
            _ => vec![ipc::InApp.into()],
        }
    }

    fn conversation_after(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, after: u64) -> anyhow::Result<Page> {
        let rollout = record(self, ctx, s)?;
        Ok(with_images_before(&rollout, crate::transcript::file_newer(&rollout, conversation_items, after)?))
    }

    fn tool_output(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, cursor: u64, n: u32) -> anyhow::Result<Option<codealong_peer::api::ToolOutput>> {
        let rollout = record(self, ctx, s)?;
        crate::transcript::file_tool_output(&rollout, conversation::conversation_items_full, cursor, n)
    }

    fn conversation_at(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, cursor: u64) -> anyhow::Result<Vec<crate::transcript::Item>> {
        crate::transcript::file_at(&record(self, ctx, s)?, conversation_items, cursor)
    }

    fn open_calls(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> Vec<String> {
        record(self, ctx, s).map(|p| open_calls(&p)).unwrap_or_default()
    }

    fn turn_calls(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> Vec<String> {
        record(self, ctx, s).map(|p| conversation::turn_calls(&p)).unwrap_or_default()
    }

    /// A terminal's thread runs its commands under that terminal's `codex`; the app's threads
    /// have no process of their own.
    fn runs_its_commands(&self) -> bool {
        true
    }

    /// Set to the thread's ID in the environment of every command a thread runs, beside
    /// `CODEX_SESSION_ID` with the same value, with whatever its app-server was started with
    /// (0.156.1, the build codex-acp runs, 2026-10-27). It's how the `codealong` command finds
    /// a thread Codealong runs that ran it through a wrapper (a script, `python3 -` calling
    /// `subprocess.run`), whose call in the rollout isn't the `codealong` command.
    fn session_var(&self) -> Option<&'static str> {
        Some("CODEX_THREAD_ID")
    }

    /// `codex fork <id>` opens its terminal UI on a copy of the thread, an app's thread too.
    /// Codex picks the copy's id, so it shows on the board once it's written.
    fn fork(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, _name: Option<&str>) -> anyhow::Result<crate::harness::Typed> {
        Ok(fork_of(ctx.account, &s.id))
    }

    /// Codex has no background of its own: Codealong runs the copy over the account's ACP
    /// adapter, which forks the thread through its app-server (`acp::fork`).
    fn fork_background(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, cwd: &Path, prompt: &str, name: Option<&str>) -> anyhow::Result<Option<String>> {
        crate::acp::fork(ctx.account, &s.id, cwd, prompt, None, name, |copy_id| name_fork(ctx.account, copy_id, name)).map(Some)
    }

    /// The copy goes through the turn before your prompt's, so through the last of its items the
    /// rollout recorded (`rollout::item_before_turn`), and Codealong runs it as it runs a
    /// background fork. A prompt sent into a turn already running goes back to that turn's start.
    fn fork_from(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, cwd: &Path, cursor: u64, prompt: &str, name: Option<&str>) -> anyhow::Result<Option<String>> {
        let through = rollout::item_before_turn(&record(self, ctx, s)?, cursor)?.ok_or_else(|| crate::harness::nothing_before(Harness::Codex))?;
        crate::acp::fork(ctx.account, &s.id, cwd, prompt, Some(&through), name, |copy_id| name_fork(ctx.account, copy_id, name)).map(Some)
    }

    /// An ephemeral fork of the thread on an app-server of Codealong's own, as Codex's `/side`
    /// makes one (`SideThread`), on the model the thread last ran on and with its sandbox and
    /// approval policy, so the copy may do what the thread may.
    fn side(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, cwd: &Path) -> anyhow::Result<crate::side::Recipe> {
        let turn = self.records(ctx.account, s).first().map(|p| last_turn(p)).unwrap_or_default();
        Ok(crate::side::Recipe {
            program: appserver::newest_codex_binary(),
            args: ["app-server", "--listen", "stdio://"].iter().map(|a| a.to_string()).collect(),
            env: vec![("CODEX_HOME".into(), ctx.account.home_path().to_string_lossy().into_owned())],
            unset: Vec::new(),
            dialect: Box::new(SideThread::new(&s.id, cwd, turn).told(&crate::side::rules(&s.key))),
        })
    }

    /// An ephemeral thread of its own on the same app-server, read-only, which reads anywhere,
    /// so what it's handed needs no more than its path; on the model and effort picked for it.
    fn supports_fresh_side(&self) -> bool {
        true
    }

    fn fresh_side(&self, ctx: &crate::harness::Ctx, cwd: &Path, rules: &str, _reads: &Path, on: crate::side::RunsOn) -> anyhow::Result<crate::side::Recipe> {
        Ok(crate::side::Recipe {
            program: appserver::newest_codex_binary(),
            args: ["app-server", "--listen", "stdio://"].iter().map(|a| a.to_string()).collect(),
            env: vec![("CODEX_HOME".into(), ctx.account.home_path().to_string_lossy().into_owned())],
            unset: Vec::new(),
            dialect: Box::new(SideThread::fresh(cwd, rules, on)),
        })
    }

    fn supports_edit_from(&self) -> bool { true }
    fn rename_support(&self) -> crate::harness::RenameSupport { crate::harness::RenameSupport::LiveOnly }
    fn name_kept(&self) -> &'static str { "Codex keeps it with the thread, for the Codex app." }

    fn pictures(&self) -> Option<&dyn crate::harness::Pictures> {
        Some(self)
    }

    /// Names the thread through Codex's app-server, as the Codex app does (`appserver::set_name`).
    /// The board reads names from the thread index; the app shows the name the next time it
    /// reads its threads.
    fn rename(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, name: &str) -> anyhow::Result<Vec<PathBuf>> {
        if s.archived {
            anyhow::bail!("Codex can't rename an archived thread. Unarchive it first.");
        }
        let home = ctx.account.home_path();
        appserver::set_name(&home, &s.id, name)?;
        Ok(vec![home.join("session_index.jsonl")])
    }

    /// Its terminal UI sends what's typed into the running turn on Return, and queues it for
    /// after the turn only on Tab ("Press {key:composer.queue} to queue a message when a task is
    /// running; otherwise it sends immediately", 0.157.1), so a prompt typed there goes in now
    /// whichever terminal it's in. The app's own threads take a steer through the window that
    /// runs them (`ipc::codex_steer_turn`).
    fn steers(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> bool {
        match (s.surface, s.pid) {
            (crate::model::Surface::Cli, Some(pid)) => crate::launch::terminal_kind(pid).is_some(),
            (crate::model::Surface::Cli, None) => false,
            _ => ctx.account.home_path().join("ipc/ipc.sock").exists(),
        }
    }

    /// A command runs in its own shell, `/bin/zsh -c <command>` (`-lc` for a login shell), or in
    /// the shell's place where it's one plain command (procs.rs `shell_script`).
    fn shell_script(&self, cmdline: &str) -> Option<String> {
        Some(crate::procs::shell_script(cmdline))
    }

    /// The last of what a command left running in a background terminal printed, as the agent
    /// read it: its record keeps each result's output, and the whole of it once it ended
    /// (background.rs `output_of`).
    fn task_output(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, task: &crate::model::BackgroundTask) -> anyhow::Result<String> {
        let text = background::output_of(&record(self, ctx, s)?, &task.id);
        let tail = text.char_indices().rev().nth(crate::harness::TASK_OUTPUT_BYTES as usize).map_or(text.as_str(), |(i, _)| &text[i..]);
        Ok(crate::util::terminal_text(tail))
    }

    /// The approval Codex's hook handed over that the thread's turn waits on (asks.rs), which its
    /// terminal UI asks with `y` for Yes and Escape for No (`answer`); where the hook didn't
    /// give an answerable prompt (Approve for me escalations, multiple asks in one turn, MCP or
    /// permissions prompts, custom keymaps, or a session started without the hook), falls back to
    /// reading the active approval overlay off the terminal screen (`screen.rs`). The app asks in
    /// its own window, which Codealong can't answer in.
    fn pending(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> Option<crate::harness::Pending> {
        let from_hook = self.waiting_note(ctx, s).map(|(note, answerable, cwd)| {
            let cannot = match (s.surface, s.pid) {
                _ if !answerable => Some("Codex has asked more than once in this turn, and its terminal shows one at a time: answer it there.".to_string()),
                _ if s.pid.is_some_and(|pid| keys_of_its_own(&ctx.account.home_path(), &cwd, pid)) => Some("Codex's keys may be set up its own way (tui.keymap), so Codealong doesn't press them: answer it in its terminal.".to_string()),
                (crate::model::Surface::Cli, Some(pid)) if note.keyed() && crate::launch::terminal_kind(pid).is_some_and(|t| t.presses_keys()) => None,
                (crate::model::Surface::Cli, Some(_)) if note.keyed() => Some(format!("Codex asks in its terminal, which Codealong can't press keys in ({}); answer it there.", crate::launch::presses_keys_in())),
                (crate::model::Surface::Cli, _) => Some("Codex asks this in its terminal; answer it there.".to_string()),
                _ => Some("Codex asks in its own window; answer it there.".to_string()),
            };
            crate::harness::Pending { id: note.id(), label: note.label(), input: Some(note.whole()), cannot, ..Default::default() }
        });
        if from_hook.as_ref().is_some_and(|p| p.cannot.is_none()) {
            return from_hook;
        }
        let turn_open = record(self, ctx, s).ok().and_then(|p| parse_rollout(&p, 0, None)).is_some_and(|(th, _)| th.turn_open);
        if turn_open {
            if let Some(p) = screen::pending(s) {
                return Some(p);
            }
        }
        from_hook.or_else(|| self.asked_aside(ctx, s))
    }

    fn asks_aside(&self) -> bool {
        true
    }

    /// From its rollout (aside.rs). Its terminal UI and the app show them too, and answer them
    /// there.
    fn asked_aside(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> Option<crate::harness::Pending> {
        self.asked_aside_checked(ctx, s).ok().flatten()
    }

    fn asked_aside_checked(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> anyhow::Result<Option<crate::harness::Pending>> {
        let path = record(self, ctx, s).map_err(|_| anyhow::Error::new(crate::harness::AsideRecordUnavailable))?;
        let Some((th, _)) = parse_rollout(&path, 0, None) else {
            return Err(anyhow::Error::new(crate::harness::AsideRecordUnavailable));
        };
        let cannot = match s.surface {
            _ if s.hosted => None,
            crate::model::Surface::Cli => Some("Codex asks in its terminal; answer it there.".to_string()),
            _ => Some("Codex asks in its own window; answer it there.".to_string()),
        };
        Ok(aside::open(th.asked_aside.as_ref(), crate::acp::answered_aside(&s.key).as_deref()).map(|a| aside::pending(a, cannot)))
    }

    fn recognizes_aside_id(&self, id: &str) -> bool {
        id.starts_with(aside::ASIDE_ID)
    }

    fn aside_reply(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, id: &str, answers: Option<&Value>) -> Option<anyhow::Result<String>> {
        let id = id.strip_prefix(aside::ASIDE_ID)?;
        let Ok(path) = record(self, ctx, s) else {
            return Some(Err(anyhow::Error::new(crate::harness::AsideRecordUnavailable)));
        };
        let Some((th, _)) = parse_rollout(&path, 0, None) else {
            return Some(Err(anyhow::Error::new(crate::harness::AsideRecordUnavailable)));
        };
        // One already answered in the turn it's taking isn't answered again.
        let asked = aside::open(th.asked_aside.as_ref(), crate::acp::answered_aside(&s.key).as_deref()).filter(|a| a.id == id);
        Some(asked.ok_or_else(|| anyhow::anyhow!("It isn't asking that any more.")).and_then(|a| aside::reply(a, answers)))
    }

    fn aside_record_path(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> Option<PathBuf> {
        record(self, ctx, s).ok()
    }

    /// Its terminal UI's approval prompt, with a key (0.162.1, in tmux, 2026-10-24): `y` is
    /// "Yes, proceed", and Escape "No, and tell Codex what to do differently", which stops the
    /// turn. Its other choices (for this command from now on, for the session) aren't offered
    /// for every request, so they're left to its terminal. Pressed only while the note is still
    /// the one its turn waits on, as read again after the checks that take time. Screen-read
    /// prompts (`screen:`) are answered with arrows and Return (`screen::answer`).
    fn answer(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, id: &str, answer: crate::harness::Answer) -> anyhow::Result<String> {
        if id.starts_with(screen::SCREEN_ID) {
            return screen::answer(s, id, answer);
        }
        use crate::harness::Answer;
        let (note, answerable, cwd) = self.waiting_note(ctx, s).filter(|(n, ..)| n.id() == id).ok_or_else(|| anyhow::anyhow!("Codex isn't asking that any more."))?;
        if !answerable {
            anyhow::bail!("Answer it in Codex's terminal: it has asked more than once in this turn, and Codealong can't tell which a key would answer there.");
        }
        let key = match answer {
            Answer::Allow => crate::launch::Key::Keys("y"),
            Answer::Deny => crate::launch::Key::Escape,
            Answer::Always => anyhow::bail!("Codex's prompt is answered here with Allow or Deny only; its other choices are in its terminal."),
        };
        let pid = s.pid.filter(|_| s.surface == crate::model::Surface::Cli && note.keyed()).ok_or_else(|| anyhow::anyhow!("Answer it where Codex asks it: Codealong can't from here."))?;
        if keys_of_its_own(&ctx.account.home_path(), &cwd, pid) || crate::procs::command_line(pid).is_none_or(|c| c.contains("keymap")) {
            anyhow::bail!("Answer it in Codex's terminal: its keys may be set up its own way (tui.keymap).");
        }
        // Codex shows its prompt only once every hook it runs for it has finished.
        if appserver::other_prompt_hooks(&ctx.account.home_path(), &cwd, hook::MARK).unwrap_or(true) {
            anyhow::bail!("Answer it in Codex's terminal: another hook runs as Codex asks, and its prompt may not be up yet.");
        }
        let Some(host) = crate::launch::terminal_host(pid, Path::new(&s.cwd))? else {
            anyhow::bail!("Codex's terminal isn't one Codealong can press keys in ({}): answer it there.", crate::launch::presses_keys_in());
        };
        // What's above can take seconds, in which the terminal may have moved on: read again
        // just before the key, which goes only for the one note still up.
        let still = self.waiting_note(ctx, s).filter(|(n, answerable, _)| n.id() == id && *answerable);
        let Some((note, ..)) = still else {
            anyhow::bail!("Codex has moved on since: look at what it asks now.");
        };
        // Allowed in its terminal already: its command runs under it, and the key would land in
        // the box, or answer another prompt. Not so for a command that's running already and
        // asks to reach a host.
        if note.network().is_none() && note.command().is_some_and(|c| runs_under(pid, c)) {
            asks::done(&note);
            anyhow::bail!("Codex isn't asking that any more: it was allowed in its terminal.");
        }
        crate::launch::press_key(&host, key)?;
        asks::done(&note);
        Ok(match answer {
            Answer::Deny => format!("Denied {}; it stops and waits for you.", note.what()),
            _ => format!("Allowed {}.", note.what()),
        })
    }

    /// Codex's `PermissionRequest` and `SessionStart` hooks (hook.rs), trusted as Codex trusts one it
    /// was asked about.
    fn install_prompt_hook(&self, account: &crate::config::AccountCfg, codealong: &mut dyn FnMut() -> anyhow::Result<PathBuf>) -> anyhow::Result<bool> {
        hook::install(&account.home_path(), &codealong()?)
    }

    /// `[mcp_servers.<name>]` in its config.toml (mcp.rs `put_own`).
    fn install_mcp_server(&self, account: &crate::config::AccountCfg, server: &crate::mcp::Own, on: bool) -> anyhow::Result<bool> {
        mcp::put_own(&account.home_path(), server, on)
    }

    /// Its terminal UI lists the permissions under `/permissions`, numbered, and a number picks
    /// one at once, with no question after (0.162.1 in tmux, 2026-10-24). The session's modes are
    /// that list as the reader can vouch the terminal UI read it as it started
    /// (`Reader::vouched`), Approve for me at 2 or not there, since a wrong guess would pick Full
    /// Access in its place. Not where Codex has managed requirements, which can take entries out
    /// of the list.
    fn mode_picker(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> Option<anyhow::Result<crate::harness::ModePicker>> {
        let listed = appserver::has_requirements(&ctx.account.home_path()).and_then(|required| match required {
            false => Ok(rollout::PICKED.iter().map(|(id, ..)| *id).filter(|id| s.modes.iter().any(|m| m.id == *id)).collect()),
            true => anyhow::bail!("Codex has managed requirements for this account, which can take permissions out of its /permissions list, so Codealong doesn't pick from it by number: switch them in its terminal."),
        });
        Some(listed.map(|listed| crate::harness::ModePicker { command: "/permissions", listed }))
    }

    /// A pick is written to the rollout as it takes (`thread_settings_applied`), so a switch
    /// sees it there within moments.
    fn mode_said(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> Option<Box<dyn FnMut() -> Option<String>>> {
        let path = record(self, ctx, s).ok()?;
        Some(Box::new(move || rollout::mode_at_end(&path, MODE_TAIL)))
    }

    /// Only the app keeps a queue a thread's session lists (queue.rs); its Steer, through the
    /// window that runs the thread (`ipc::steer_queued`).
    fn steer_queued(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, id: &str) -> anyhow::Result<String> {
        if s.surface == crate::model::Surface::Cli {
            anyhow::bail!("Codex's terminal holds nothing Codealong can send sooner.");
        }
        ipc::steer_queued(&ctx.account.home_path(), s, id)
    }

    /// Only the app keeps a queue a thread's session lists (queue.rs); its trash, through an
    /// app-server of Codealong's own, as Send now's delete goes (`appserver::Queue::take_out`).
    /// The app's windows list the queue again as it changes.
    fn remove_queued(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, id: &str) -> anyhow::Result<crate::harness::Unqueued> {
        if s.surface == crate::model::Surface::Cli {
            anyhow::bail!("Codex's terminal holds nothing Codealong can take back.");
        }
        let title = crate::send::quoted(&s.title);
        if !appserver::Queue::open(&ctx.account.home_path())?.take_out(&s.id, id)? {
            anyhow::bail!("Codex doesn't hold that message for {title} any more: it went, or was taken out.");
        }
        Ok(crate::harness::Unqueued { message: format!("Took it out of what Codex holds for {title}: it won't be sent."), requeued: Vec::new() })
    }

    /// The app's own Stop, through its windows' socket; Escape in a terminal, the key its
    /// terminal UI stops a turn with.
    fn interrupts(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> bool {
        match (s.surface, s.pid) {
            (crate::model::Surface::Cli, Some(pid)) => crate::launch::terminal_kind(pid).is_some_and(|k| k.presses_keys()),
            (crate::model::Surface::Cli, None) => false,
            _ => ctx.account.home_path().join("ipc/ipc.sock").exists(),
        }
    }

    fn interrupt(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> anyhow::Result<String> {
        match (s.surface, s.pid) {
            (crate::model::Surface::Cli, Some(pid)) => {
                let Some(host) = crate::launch::terminal_host(pid, Path::new(&s.cwd))? else {
                    anyhow::bail!("It isn't in a terminal Codealong can press keys in ({}). Open it to stop it there.", crate::launch::presses_keys_in());
                };
                crate::launch::press_key(&host, crate::launch::Key::Escape)?;
            }
            (crate::model::Surface::Cli, None) => anyhow::bail!("It isn't running any more."),
            _ => codex_interrupt_turn(&ctx.account.home_path(), &s.id)?,
        }
        Ok(format!("Stopped “{}”.", s.title))
    }

    /// `codex resume -i <image>… -- <id> <prompt>`; its other files go as paths, and `--` keeps a
    /// prompt that starts with a dash from reading as an option. On the model and effort asked
    /// for, as a start is (`tuned`), and without a prompt it opens on the thread and waits for one.
    fn resume(&self, account: &AccountCfg, s: &Session, ask: &crate::harness::StartAsk) -> anyhow::Result<(String, Vec<(String, String)>)> {
        let (prompt, images) = crate::attachments::take_images_in(ask.prompt, ask.images_dir, ask.files_dir, crate::attachments::Style::Path);
        let prompt = prompt.trim();
        let mut input = format!("{} resume{}", terminal_ui(account), tuned(ask));
        for p in &images {
            input.push_str(&format!(" -i {}", crate::util::sh_quote(&p.to_string_lossy())));
        }
        if prompt.is_empty() {
            return Ok((format!("{input} -- {}\n", s.id), Vec::new()));
        }
        let input = format!("{input} -- {} \"${}\"\n", s.id, crate::start::PROMPT_VAR);
        Ok((input, vec![(crate::start::PROMPT_VAR.to_string(), prompt.to_string())]))
    }

    /// Its resume command without the update offer, as every terminal UI Codealong opens
    /// (`terminal_ui`); the one its header shows and its menu copies is plain, for Codex you run
    /// yourself.
    fn resume_typed(&self, account: &AccountCfg, s: &Session) -> Option<String> {
        s.resume_command.as_ref().map(|_| format!("{} resume {}", terminal_ui(account), s.id))
    }

    /// A terminal (Background one behind your windows), the Codex app, which reads the same
    /// threads for the account it runs, and Codealong (codex-acp loads a thread by its ID).
    fn resumes_in(&self, place: crate::start::Place) -> bool {
        use crate::start::Place;
        matches!(place, Place::Terminal | Place::Background | Place::CodexApp | Place::Codealong)
    }

    fn app_way(&self) -> Option<crate::send::Route> {
        Some(ipc::InApp.into())
    }

    fn app(&self) -> &'static str {
        "the Codex app"
    }

    /// A terminal's thread opens in its tab, else `codex resume` opens a new one; the Codex app
    /// reads the same threads, for the account it runs.
    fn targets(&self, s: &Session, o: &crate::harness::Opens) -> Vec<crate::model::Target> {
        let (term, who) = (o.term, o.who.clone());
        let mut t = Vec::new();
        match s.surface {
            crate::model::Surface::Cli => {
                t.push(o.terminal(s, who.clone(), false));
                if o.first && s.app_account {
                    let (why, busy) = if s.pid.is_some() { (format!("Open in {term}, finish there first"), true) } else { (who, false) };
                    t.push(o.way(s, "codex", "app", "Open in Codex".into(), why, false, busy));
                }
            }
            crate::model::Surface::App => {
                let verb = if o.respond { "Respond in" } else { "Open in" };
                t.push(o.way(s, "codex", "app", format!("{verb} Codex"), who.clone(), true, false));
                if o.first {
                    let (why, busy) = if s.live { ("Working in the Codex app".to_string(), true) } else { (who, false) };
                    t.push(o.way(s, "resume", "terminal", format!("Resume in {term}"), why, false, busy));
                }
            }
        }
        t
    }

    fn open(&self, s: &Session, action: &str) -> anyhow::Result<()> {
        match action {
            "codex" => crate::launch::open_codex(&crate::launch::codex_thread_url(&s.id)),
            other => anyhow::bail!("Unknown action {other:?}"),
        }
    }

    fn app_bundle(&self, action: &str) -> Option<&'static str> {
        (action == "codex").then_some(APP_BUNDLE_ID)
    }

    fn search_files(&self, account: &AccountCfg, since: i64) -> Vec<(PathBuf, String, i64)> {
        let files = rollout_files(&account.home_path(), since, &HashSet::new());
        files.into_iter().filter_map(|(p, m)| thread_id_of(&p).map(|id| (p, Session::key_for(Harness::Codex, &account.name, &id), m))).collect()
    }

    fn records_tokens(&self) -> bool {
        true
    }

    fn token_files(&self, account: &AccountCfg) -> Vec<crate::ledger::TokenFile> {
        rollout::all_rollouts(&account.home_path())
            .into_iter()
            .filter_map(|p| thread_id_of(&p).map(|id| crate::ledger::TokenFile { reading: rollout::TOKEN_READING, ..crate::ledger::TokenFile::new(p, Session::key_for(Harness::Codex, &account.name, &id)) }))
            .collect()
    }

    fn token_use(&self, line: &[u8], state: &mut crate::ledger::TokenState) -> Option<crate::ledger::TokenUse> {
        rollout::token_use(line, state)
    }

    /// Archived threads' rollouts too, as the ledger reads their calls: a review or a helper is
    /// archived once it's done, and its turns are as much the work's as any.
    fn turn_files(&self, account: &AccountCfg, since: i64) -> Vec<(PathBuf, String)> {
        let written = |p: &PathBuf| since <= 0 || crate::util::mtime_ms(p).is_some_and(|m| m >= since);
        rollout::all_rollouts(&account.home_path()).into_iter().filter(written).filter_map(|p| thread_id_of(&p).map(|id| (p, Session::key_for(Harness::Codex, &account.name, &id)))).collect()
    }

    fn turn_step(&self, line: &[u8], state: &mut crate::turns::State) -> Option<crate::turns::Came> {
        turns::turn_step(line, state)
    }

    fn prose(&self, line: &[u8]) -> Option<(i64, bool, String)> {
        let has = |needle: &[u8]| memchr::memmem::find(line, needle).is_some();
        if !has(b"agent_message") && !has(b"user_message") && !has(b"AgentMessage") && !has(b"UserMessage") {
            return None;
        }
        let v: Value = serde_json::from_slice(line).ok()?;
        let at = v.get("timestamp").and_then(Value::as_str).and_then(parse_rfc3339_ms).unwrap_or(0);
        prose_of(&v).map(|(you, t)| (at, you, t))
    }

    // ---- Starting a thread ----

    /// Trusts the folder for the account (`trust::trust_folder`): in a folder it has no answer
    /// for, its terminal UI asks first whether to trust it, and a repo it hasn't been run in, or
    /// any of Codealong's chats (each a folder of its own, in no repo), would stop there. You
    /// chose the folder, as answering would. A start goes ahead without it, and Codex asks.
    fn before_start(&self, account: &AccountCfg, folder: &Path) {
        if let Err(e) = trust::trust_folder(&account.home_path().join("config.toml"), folder, &crate::util::home()) {
            eprintln!("Couldn't trust {} for {}: {e:#}", crate::util::tilde(folder), account.name);
        }
    }

    /// The models its own `/model` picker offers the account (models.rs).
    fn models(&self, account: &AccountCfg) -> Vec<crate::start::ModelOption> {
        models::listed(&account.home_path())
    }

    fn starts_skipping_permissions(&self, account: &AccountCfg, cwd: &Path, _place: crate::start::Place) -> bool {
        let mut cmd_profile: Option<String> = None;
        let mut cmd_sandbox: Option<String> = None;
        if let Some(cmd) = account.command.as_deref() {
            let mut words = cmd.split_whitespace().peekable();
            while let Some(w) = words.next() {
                if matches!(w, "--dangerously-bypass-approvals-and-sandbox" | "--yolo") {
                    return true;
                }
                if let Some(s) = w.strip_prefix("--sandbox=").or_else(|| w.strip_prefix("-s=")) {
                    cmd_sandbox = Some(s.to_string());
                } else if matches!(w, "--sandbox" | "-s") {
                    let Some(val) = words.next() else { return true };
                    cmd_sandbox = Some(val.to_string());
                } else if let Some(s) = w.strip_prefix("-s").filter(|s| !s.is_empty()) {
                    cmd_sandbox = Some(s.to_string());
                } else if let Some(p) = w.strip_prefix("--profile=").or_else(|| w.strip_prefix("-p=")) {
                    cmd_profile = Some(p.to_string());
                } else if matches!(w, "-p" | "--profile") {
                    let Some(val) = words.next() else { return true };
                    cmd_profile = Some(val.to_string());
                } else if let Some(p) = w.strip_prefix("-p").filter(|p| !p.is_empty()) {
                    cmd_profile = Some(p.to_string());
                } else {
                    let kv = w
                        .strip_prefix("--config=")
                        .or_else(|| w.strip_prefix("-c="))
                        .map(str::to_string)
                        .or_else(|| matches!(w, "-c" | "--config").then(|| words.next().unwrap_or("").to_string()))
                        .or_else(|| w.strip_prefix("-c").filter(|s| !s.is_empty()).map(str::to_string));
                    if let Some(kv) = kv {
                        let Some((k, v)) = kv.split_once('=') else { return true };
                        let k = k.trim();
                        let v = v.trim().trim_matches('"').trim_matches('\'');
                        if k == "profile" {
                            if v.is_empty() { return true; }
                            cmd_profile = Some(v.to_string());
                        } else if k == "sandbox_mode" {
                            if v.is_empty() { return true; }
                            cmd_sandbox = Some(v.to_string());
                        } else if k.contains("sandbox") || k.contains("profile") {
                            return true;
                        }
                    }
                }
            }
        }
        if cmd_sandbox.as_deref() == Some("danger-full-access") {
            return true;
        }
        // Parse account config, then project `.codex/config.toml` overriding it.
        let mut configs = Vec::new();
        for path in [account.home_path().join("config.toml"), cwd.join(".codex/config.toml")] {
            if !path.is_file() {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { return true };
            if text.trim().is_empty() {
                continue;
            }
            let Ok(config) = toml::from_str::<toml::Table>(&text) else { return true };
            configs.push(config);
        }
        let effective_profile = cmd_profile.or_else(|| {
            configs.iter().rev().find_map(|c| c.get("profile").and_then(|p| p.as_str()).map(String::from))
        });
        let effective_sandbox = cmd_sandbox
            .or_else(|| {
                let p = effective_profile.as_deref()?;
                configs.iter().rev().find_map(|c| c.get("profiles")?.get(p)?.get("sandbox_mode")?.as_str().map(String::from))
            })
            .or_else(|| configs.iter().rev().find_map(|c| c.get("sandbox_mode")?.as_str().map(String::from)));
        effective_sandbox.as_deref() == Some("danger-full-access")
    }

    fn unconditionally_skips_permissions(&self, account: &AccountCfg, place: crate::start::Place) -> bool {
        // Hosted `codex-acp` (`Place::Codealong`) launches `codex-acp` directly without passing
        // terminal `account.command` flags, so terminal flags never establish hosted bypass.
        if place == crate::start::Place::Codealong {
            return false;
        }
        let Some(cmd) = account.command.as_deref() else { return false };
        let mut words = cmd.split_whitespace();
        while let Some(w) = words.next() {
            if matches!(w, "--dangerously-bypass-approvals-and-sandbox" | "--yolo") {
                return true;
            }
            if let Some(s) = w.strip_prefix("--sandbox=").or_else(|| w.strip_prefix("-s=")) {
                if s == "danger-full-access" {
                    return true;
                }
            } else if matches!(w, "--sandbox" | "-s") {
                if words.next() == Some("danger-full-access") {
                    return true;
                }
            } else if let Some(kv) = w
                .strip_prefix("--config=")
                .or_else(|| w.strip_prefix("-c="))
                .map(str::to_string)
                .or_else(|| matches!(w, "-c" | "--config").then(|| words.next().unwrap_or("").to_string()))
            {
                if let Some((k, v)) = kv.split_once('=') {
                    let v = v.trim().trim_matches('"').trim_matches('\'');
                    if k.trim() == "sandbox_mode" && v == "danger-full-access" {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// A thread whose latest turn ran with full access, as its rollout says
    /// (`effective_skips_permissions`), whatever its approval policy, as Codealong takes full
    /// access everywhere: a message it sends claims that, as a Claude Code session's in Bypass
    /// does (send.rs `Message`). Full access that still asks before untrusted commands
    /// (`untrusted`) claims it too; Codex's own Full Access asks for nothing (`never`).
    fn skips_permission_prompts(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> bool {
        self.effective_skips_permissions(ctx, s) == Some(true)
    }

    fn effective_skips_permissions(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> Option<bool> {
        if let Ok(path) = record(self, ctx, s) {
            match rollout::effective_skips_permissions(&path, MODE_TAIL) {
                rollout::PermissionVerdict::Known(verdict) => return Some(verdict),
                rollout::PermissionVerdict::Unknown => return None,
                rollout::PermissionVerdict::Missing => {}
            }
        }
        self.effective_skips_permissions_without_account(s)
    }

    fn effective_skips_permissions_without_account(&self, s: &crate::model::Session) -> Option<bool> {
        // Without rollout evidence, never assume Codex `Plan` is non-skipping because `named_mode`
        // displays `Plan` even over `danger-full-access`.
        let mode = s.mode.as_ref().filter(|m| !m.expected)?;
        match mode.kind {
            crate::model::ModeKind::Skips => Some(true),
            crate::model::ModeKind::ReadOnly
            | crate::model::ModeKind::Asks
            | crate::model::ModeKind::Edits
            | crate::model::ModeKind::Auto => Some(false),
            crate::model::ModeKind::Plan | crate::model::ModeKind::Other => None,
        }
    }

    fn takes_model(&self) -> bool {
        true
    }

    /// `-m` takes the models its picker hides too.
    fn offers_model(&self, account: &AccountCfg, model: &str) -> bool {
        models::known(&account.home_path(), model)
    }

    fn efforts(&self) -> &'static [(&'static str, &'static str)] {
        &models::EFFORTS
    }

    /// The nearest level the model takes, by the account's list (`models::nearest_effort`).
    fn effort_for<'a>(&self, account: &AccountCfg, model: Option<&str>, effort: &'a str) -> &'a str {
        let home = account.home_path();
        match model.map(str::to_string).or_else(|| models::default_model(&home)) {
            Some(m) => models::nearest_effort(&home, &m, effort),
            None => effort,
        }
    }

    fn default_model(&self, account: &AccountCfg) -> Option<String> {
        models::default_model(&account.home_path())
    }

    fn default_effort(&self, account: &AccountCfg) -> Option<String> {
        models::default_effort(&account.home_path())
    }

    fn settings_path(&self, account: &AccountCfg) -> Option<PathBuf> {
        Some(account.home_path().join("config.toml"))
    }

    /// Codex picks its own thread id. Its images go with `-i`, which takes several, so `--`
    /// ends them before the prompt; other files are paths it can read.
    fn start_in_terminal(&self, account: &AccountCfg, ask: &crate::harness::StartAsk) -> crate::harness::Typed {
        use crate::attachments::{self, Style};
        let (prompt, images) = attachments::take_images_in(ask.prompt, ask.images_dir, ask.files_dir, Style::Path);
        let prompt = prompt.trim();
        let mut input = format!("{}{}", terminal_ui(account), tuned(ask));
        let mut env = Vec::new();
        for img in &images {
            input.push_str(&format!(" -i {}", crate::util::sh_quote(&img.to_string_lossy())));
        }
        if !prompt.is_empty() {
            input.push_str(&format!(" -- \"${}\"", crate::start::PROMPT_VAR));
            env.push((crate::start::PROMPT_VAR.to_string(), prompt.to_string()));
        }
        input.push('\n');
        crate::harness::Typed { input, env, key: None }
    }

    /// `codex://threads/new` opens the app's new-thread page with the folder and prompt filled
    /// in; a folder the app has no project for becomes one.
    fn app_link(&self, folder: &Path, ask: &crate::harness::StartAsk) -> Option<String> {
        let prompt = crate::attachments::expand_in(ask.prompt, ask.images_dir, ask.files_dir, crate::attachments::Style::Path);
        Some(crate::start::with_param(format!("codex://threads/new?path={}", urlencoding::encode(&folder.to_string_lossy())), "prompt", prompt.trim()))
    }

    /// The app's new-thread link only fills a prompt in, so on a prompt Codealong makes the
    /// thread itself, on the model asked for, and the app, once it has the thread open, runs the
    /// first turn as if you'd sent it there, at the effort asked for. When that fails the link
    /// still fills the prompt in: in the thread just made if there is one (`first_turn`, not
    /// when the turn may have started), else on the new-thread page, where the app's own model is
    /// picked, as it is for a start with no prompt.
    fn start_in_app(&self, account: &AccountCfg, lane: &str, folder: &Path, ask: &crate::harness::StartAsk, link: &str) -> anyhow::Result<crate::start::Started> {
        use crate::start::Started;
        // What the app picks for itself, said where something else was asked for: the new-thread
        // page's link carries neither.
        let unasked = || {
            let what = match (ask.model.map(|m| crate::start::model_label(self, account, m)), ask.effort) {
                (Some(m), Some("persistent")) => format!("{m} in persistent mode"),
                (Some(m), Some(e)) => format!("{m} at {e} effort"),
                (Some(m), None) => m,
                (None, Some("persistent")) => "persistent mode".to_string(),
                (None, Some(e)) => format!("{e} effort"),
                (None, None) => return String::new(),
            };
            format!(" Pick {what} there: the app chooses for a thread it starts.")
        };
        if ask.prompt.trim().is_empty() {
            crate::launch::open_codex(link)?;
            return Ok(Started { key: None, message: Some(format!("A new Codex thread is open in {lane}.{}", unasked())) });
        }
        let home = account.home_path();
        let text = crate::attachments::expand(ask.prompt.trim(), crate::attachments::Style::Path);
        let thread = match appserver::new_thread(&home, folder, ask.model) {
            Ok(t) => t,
            Err(_) => {
                crate::launch::open_codex(link)?;
                return Ok(Started { key: None, message: waiting(&unasked()) });
            }
        };
        // The model the thread was made on (the one asked for, else the account's), which its
        // first turn names, or the window sends an empty one.
        let model = thread.model.as_deref().map(|m| (m, ask.effort.or(thread.effort.as_deref())));
        let went = codex_start_turn(&home, &thread.id, &text, model);
        first_turn(went, &Session::key_for(Harness::Codex, &account.name, &thread.id), &thread.id, &text, ask.effort)
    }

    /// Codealong makes the thread a start in the app runs (`start_in_app`), on the model asked
    /// for, and starts its first turn at the effort asked for.
    fn app_takes_model(&self) -> bool {
        true
    }

    fn app_projects(&self, account: &AccountCfg) -> Vec<String> {
        app_project_roots(&account.home_path())
    }

    /// A thread the app starts outside a project runs in a folder it makes for it.
    fn chats(&self) -> Option<(PathBuf, &'static str)> {
        Some((chats_dir(), "Codex chats"))
    }

    /// A call's output is a line of its own, with the call's id.
    fn output_marks(&self) -> &'static [&'static str] {
        &["\"type\":\"function_call_output\"", "\"type\":\"custom_tool_call_output\""]
    }

    /// A command's `workdir` (in a call's arguments, which are JSON in a string), and the `cwd`
    /// of a `CommandExecution` or of a turn.
    fn folder_marks(&self) -> &'static [&'static str] {
        &["\"workdir\":\"", "\\\"workdir\\\":\\\"", "\"cwd\":\"", "\\\"cwd\\\":\\\""]
    }

    fn pr_needles(&self) -> &'static [&'static str] {
        &["gh pr create", "\"attach_artifact\""]
    }

    fn pr_made(&self, line: &str) -> Option<(String, i64)> {
        rollout::pr_made(line)
    }

    /// Codex archives a thread itself, so the Codex app shows it too. A thread Codealong runs is
    /// held by codex-acp's own app-server, which answers another's `thread/archive` with "thread
    /// … already has an active writer", even after the session's `session/close` (codex-acp
    /// 1.13.1, checked 2026-10-11); its `session/delete` archives the thread through that server
    /// and lets go of it. One the Codex app or a terminal has loaded is refused the same way, and
    /// can't be reached: it's archived in Codealong only (`archived_in_codex`).
    fn archive(&self, account: &AccountCfg, id: &str, archived: bool) -> anyhow::Result<Option<String>> {
        if archived && crate::acp::delete_held(&account.name, self.harness(), id)? {
            return Ok(None);
        }
        // Codex refuses to archive a thread it has archived already ("no rollout found for thread
        // id"), as a second Mark as done would ask: there's nothing left to do. Nor is there in
        // taking out of its archive a thread that was archived in Codealong only.
        if archived == already_archived(&account.home_path(), id)? {
            return Ok(None);
        }
        archived_in_codex(appserver::set_archived(&account.home_path(), id, archived))
    }

    fn has_own_archive(&self) -> bool {
        true
    }

    fn deletes(&self) -> bool {
        true
    }

    /// Deletes the thread in Codex (`appserver::delete_thread`), the Codex app's list with it. One
    /// Codealong runs is let go of by codex-acp's own app-server first, as `archive` does; one the
    /// Codex app or a terminal has loaded is refused, as its archive is.
    fn delete(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> anyhow::Result<String> {
        crate::acp::delete_held(&ctx.account.name, self.harness(), &s.id)?;
        appserver::delete_thread(&ctx.account.home_path(), &s.id)?;
        Ok("Codex's thread is deleted.".into())
    }

    fn reader(&self, _wake: crate::harness::Wake) -> Box<dyn crate::harness::Reader> {
        Box::new(Reader::default())
    }
}

impl crate::harness::Base for Codex {
    fn harness(&self) -> crate::model::Harness {
        crate::model::Harness::Codex
    }
}

impl crate::harness::Conversation for Codex {}
impl crate::harness::Approvals for Codex {}
impl crate::harness::Sending for Codex {}
impl crate::harness::Resuming for Codex {}
impl crate::harness::Switching for Codex {}
impl crate::harness::Stopping for Codex {}
impl crate::harness::Processes for Codex {}
impl crate::harness::Permissions for Codex {}
impl crate::harness::Forks for Codex {}
impl crate::harness::Sides for Codex {}
impl crate::harness::Renaming for Codex {}
impl crate::harness::Archiving for Codex {}

impl crate::harness::Schedules for Codex {
    /// The Codex app's automations (automations.rs).
    fn own_schedules(&self, account: &crate::config::AccountCfg, sessions: &[&Session], _now: i64) -> Vec<crate::schedules::harnesses::Kept> {
        automations::kept(account, sessions)
    }

    fn open_link(&self, url: &str) -> anyhow::Result<()> {
        if !url.starts_with("codex://") {
            anyhow::bail!("Only Codex app links open here.");
        }
        crate::launch::open_codex(url)
    }
}

impl crate::harness::Starting for Codex {}
impl crate::harness::Models for Codex {}
impl crate::harness::Accounts for Codex {}
impl crate::harness::Limits for Codex {}
impl crate::harness::Training for Codex {}
impl crate::harness::Skills for Codex {}
impl crate::harness::Installing for Codex {}
impl crate::harness::Search for Codex {}
impl crate::harness::Ledger for Codex {}
impl crate::harness::Links for Codex {}
impl crate::harness::Chrome for Codex {}

impl crate::harness::Pictures for Codex {
    fn draws_on(&self) -> crate::harness::DrawsOn {
        crate::harness::DrawsOn::All
    }

    /// Codex's image tool, in a `codex exec` run that keeps no record and may only look
    /// (draw.rs).
    fn draw(&self, ctx: &crate::harness::Ctx, cwd: &Path, prompt: &str) -> anyhow::Result<crate::harness::Drawn> {
        draw::draw(&ctx.account.home_path(), cwd, prompt)
    }
}

/// codex-acp (`.claude/rules/acp.md`).
impl crate::harness::Acp for Codex {
    fn launch(&self, account: &crate::config::AccountCfg) -> std::result::Result<(String, Vec<(String, String)>), String> {
        let program = crate::acp::package_program("codex-acp", crate::model::Harness::Codex)?;
        Ok((program, vec![("CODEX_HOME".into(), account.home_path().to_string_lossy().into_owned())]))
    }

    /// codex-acp's own app-server keeps the thread's writer lock even after `session/close`
    /// (1.13.1, checked 2026-10-11), so another terminal or the Codex app can't write to a thread
    /// it loaded while that adapter runs.
    fn holds_lock_after_close(&self) -> bool {
        true
    }

    /// codex-acp's app-server keeps every thread it loaded until it exits, each with the MCP
    /// servers the account's config.toml lists (`codealong browser mcp` among them, ~75 MB with
    /// its chrome-devtools-mcp), and some threads nobody can close: after a new session's first
    /// turn, codex-acp starts an ephemeral thread in its folder to write its title and never
    /// unsubscribes it (`TitleGenerator`, 1.13.1 and 2.13.0, checked 2026-12-08). Retired when
    /// idle, it lets go of them all; the next use starts it again and loads the session back.
    fn retire_idle_after(&self) -> Option<std::time::Duration> {
        Some(std::time::Duration::from_secs(15 * 60))
    }

    /// `codex-acp` >= 2.14.1 honors `_meta.steering.idleBehavior = "promptRequired"`
    /// (v1.13.1 drops `_meta` and starts an untracked detached turn when idle).
    fn steer_prompt_required(&self) -> Option<(&'static str, (u64, u64, u64))> {
        Some(("@agentclientprotocol/codex-acp", (2, 14, 1)))
    }
}

/// What a start in the app says when its prompt was only filled in, with `then` after it.
fn waiting(then: &str) -> Option<String> {
    Some(format!("Your prompt is waiting in a new Codex thread. Send it from there.{then}"))
}

/// What a start in the app (`start_in_app`) comes to once the first turn of the thread it made,
/// `thread` with session key `key`, was asked for with `text` (`went`). When the window may have
/// started it, it says so and leaves the box alone: filled in as well, the prompt sat in the box
/// of the thread that was running it (2026-11-17). When the turn didn't start, the thread opens
/// with the prompt filled in, to send from there.
fn first_turn(went: anyhow::Result<()>, key: &str, thread: &str, text: &str, effort: Option<&str>) -> anyhow::Result<crate::start::Started> {
    use crate::start::Started;
    let key = Some(key.to_string());
    match went {
        Ok(()) => Ok(Started { key, message: None }),
        Err(e) if e.is::<crate::send::MayHaveArrived>() => Ok(Started { key, message: Some(e.to_string()) }),
        Err(_) => {
            crate::launch::open_codex(&format!("{}?prompt={}", crate::launch::codex_thread_url(thread), urlencoding::encode(text)))?;
            // The thread was made on the model; the effort goes with a turn, which the app's box
            // sends at its own.
            let effort = match effort {
                Some("persistent") => " Turn on persistent mode there first.".to_string(),
                Some(e) => format!(" Set its effort to {e} there first."),
                None => String::new(),
            };
            Ok(Started { key, message: waiting(&effort) })
        }
    }
}

/* ---- Reading threads for the board ---- */

/// Codex's threads for the board (`harness::Reader`): each account's thread names, the rollouts
/// read so far, the messages the app holds for them, and the terminals that show threads.
#[derive(Default)]
pub struct Reader {
    /// Thread names by account (`session_index.jsonl`).
    index: HashMap<String, HashMap<String, (String, i64)>>,
    /// The messages the app holds for each thread until its turn ends, by account
    /// (`queue::read`), and how each account's queue stood when it was read.
    queues: HashMap<String, HashMap<String, Vec<QueuedMessage>>>,
    queue_marks: DatabaseMarks,
    /// Each rollout with its account, what it said, and how far it's been read. `None` marks a
    /// thread that's never shown (a guardian review, a subagent), so its constant writes are
    /// ignored.
    rollouts: HashMap<PathBuf, (String, Option<(ThreadInfo, u64)>)>,
    /// Codex's terminal UIs: which threads are open in a terminal, and which one.
    terminals: Vec<Terminal>,
    /// When Codex's processes were last looked at, and the rollouts of open turns none of them
    /// held then, by file name (`let_go_now`); None when that couldn't be told.
    let_go: Option<(i64, HashSet<OsString>)>,
    /// The processes holding each rollout looked at (`held_rollouts`), each with when it
    /// started, and when that look was, the last at that rollout that could say (a quiet thread
    /// isn't looked at); and when each rollout was last let go of or handed from a process that's
    /// gone to another (`note_holders`): a background terminal that started before either was a
    /// process's gone by (`terminals_since`).
    holders: HashMap<OsString, (Vec<(u32, i64)>, i64)>,
    taken_up: HashMap<OsString, i64>,
    /// How long each open turn's rollout was at that look.
    open_lens: HashMap<PathBuf, u64>,
    /// When the app's processes ended, for the turns stopped (`applog`).
    quits: applog::Quits,
    /// The rollouts whose last turn was stopped as the app quit rather than by you, as of the
    /// last look at the processes (`stopped_by_quit_now`).
    stopped_by_quit: HashSet<PathBuf>,
    /// Whether each account's terminal UIs list Approve for me under `/permissions` by its
    /// config.toml (`approve_for_me_offered`), read again as that changes, and since when that's
    /// held for sure: the file's last change as it was first read (when it was read, where there
    /// was none: when it went can't be told), else when a change was seen to turn it.
    approve_for_me: HashMap<String, (bool, i64)>,
    /// The approvals Codex's hook handed over (asks.rs), and when their folder last changed.
    notes: Vec<asks::Note>,
    notes_mark: Option<std::time::SystemTime>,
    /// Whether each account has `auth.json` (`has_sign_in`), so sign-in and sign-out refresh the
    /// bar's usage chip immediately.
    signed_in: HashMap<String, bool>,
}

fn has_sign_in(home: &Path) -> bool {
    home.join("auth.json").is_file()
}

impl Reader {
    /// Whether a terminal UI's `/permissions` lists Approve for me, where Codealong can vouch for
    /// what it read as it started, and None where it can't: its command line sets a profile or
    /// the feature (`Terminal::own_features`), the account's config.toml has said otherwise
    /// since it started (or may have: its last change before Codealong read it came after), or
    /// a project's or the system's config may say (`others_may_say`) in the folder it read
    /// config for. That's the folder the thread's rollout says it ran in since the terminal UI
    /// started (`ThreadInfo::said_cwd`), which only it writes then: neither its process's folder
    /// nor its `-C` is, for a resume, whose prompt can pick the thread's own (0.162.1's
    /// `resolve_cwd_for_resume_or_fork`). A resume writes its settings as it starts, and a new
    /// thread has no rollout before its first turn (0.162.1, 2026-10-24), so a terminal UI gets
    /// its list as soon as the board has it.
    fn vouched(&self, account: &AccountCfg, t: &Terminal, th: &ThreadInfo) -> Option<bool> {
        let &(offered, since) = self.approve_for_me.get(&account.name)?;
        let (cwd, _) = th.said_cwd.as_ref().filter(|(_, at)| *at >= t.started_at)?;
        (!t.own_features && t.started_at >= since && !others_may_say(Path::new(cwd), &account.home_path(), t.started_at, &["guardian_approval", "profile"])).then_some(offered)
    }

    /// Reads the approvals Codex's hook handed over again when their folder changed (a note
    /// written, or taken away). Whether they're other than before.
    fn read_notes(&mut self, now: i64) -> bool {
        let dir = asks::dir();
        let mark = std::fs::metadata(&dir).and_then(|m| m.modified()).ok();
        if mark.is_some() && mark == self.notes_mark {
            return false;
        }
        self.notes_mark = mark;
        let before: Vec<PathBuf> = self.notes.iter().map(|n| n.file.clone()).collect();
        self.notes = asks::read(&dir, now, std::mem::take(&mut self.notes));
        !self.notes.iter().map(|n| &n.file).eq(&before)
    }

    /// The rollouts of turns left open, or of threads whose rollouts say they left commands running
    /// in background terminals, that no Codex process holds now (`held_rollouts`), as of this
    /// look, and keeps how long each one's rollout is for the next. Codex's processes are looked
    /// at only while some turn is open or some command runs. A thread nothing holds runs no
    /// terminals: they went with the process that ran it, which may have written no end for them
    /// (`board::codex_tasks`).
    fn let_go_now(&mut self, look: &Look) -> Option<(i64, HashSet<OsString>)> {
        // Each as long as it was at the last look, else as far as it's been read.
        let open: Vec<(&Path, u64)> = self
            .rollouts
            .iter()
            .filter_map(|(path, (_, parsed))| parsed.as_ref().filter(|(th, _)| th.turn_open || !th.terminals.running.is_empty()).map(|(_, read)| (path.as_path(), self.open_lens.get(path).copied().unwrap_or(*read))))
            .collect();
        let len_now = |p: &Path| std::fs::metadata(p).ok().map(|m| m.len());
        let lens: HashMap<PathBuf, u64> = open.iter().filter_map(|(p, _)| Some((p.to_path_buf(), len_now(p)?))).collect();
        let held = if open.is_empty() { Some(HashMap::new()) } else { held_rollouts(look.ps.all()) };
        let gone = held.as_ref().map(|held| let_go(&open, held, |p| lens.get(p).copied()));
        // As of the processes' listing, which can be older than the look (the engine lists them
        // off its thread): a rollout written since may be a process it didn't list (`held`).
        let at = look.ps.at().unwrap_or(look.now);
        if let Some(held) = held {
            let names: Vec<OsString> = open.iter().filter_map(|(p, _)| p.file_name()).map(OsString::from).collect();
            self.note_holders(&names, held, at);
        }
        self.open_lens = lens;
        Some((at, gone?))
    }

    /// Takes in which processes hold the rollouts looked at (`names`) as of `at`, once for each
    /// change: the background terminals a process ran go with it, whether or not it wrote their
    /// end, and one that takes the thread up after it doesn't have them, even one that was running
    /// already (the app's app-server taking up a thread a terminal UI ran). One let go of is taken
    /// up afresh as of this look, since nothing starts a terminal in a thread nothing holds. One
    /// handed from a process that's gone to another between two looks is as of the last look at
    /// it that saw the one before: the handover came some time after it, and a terminal the new
    /// one started before this look is its own.
    fn note_holders(&mut self, names: &[OsString], held: HashMap<OsString, Vec<(u32, i64)>>, at: i64) {
        for name in names {
            let now: Vec<u32> = held.get(name).map(|h| h.iter().map(|(pid, _)| *pid).collect()).unwrap_or_default();
            let taken = match self.holders.get(name) {
                Some((before, _)) if now.is_empty() && !before.is_empty() => Some(at),
                Some((before, seen)) if !now.is_empty() && before.iter().any(|(pid, _)| !now.contains(pid)) => Some(*seen),
                Some(_) => None,
                // The first look at it finds it held by none.
                None => now.is_empty().then_some(at),
            };
            if let Some(taken) = taken {
                self.taken_up.insert(name.clone(), taken);
            }
        }
        for name in names {
            self.holders.insert(name.clone(), (held.get(name).cloned().unwrap_or_default(), at));
        }
    }

    /// The earliest a background terminal of the thread whose rollout is `path` can have started
    /// and still run (`board::codex_tasks`): after the earliest process holding it started, and
    /// after it was last let go of or handed on (`note_holders`). None where nothing says. Not
    /// known across a relaunch of Codealong: an older process taking a thread up while Codealong
    /// wasn't running isn't told.
    fn terminals_since(&self, path: &Path) -> Option<i64> {
        let name = path.file_name()?;
        let started = self.holders.get(name).and_then(|(h, _)| h.iter().map(|(_, at)| *at).min());
        started.max(self.taken_up.get(name).copied())
    }

    /// The background terminals the board lists running for each thread whose rollout says a
    /// command still runs (`board::codex_tasks`), for whether a look changed them.
    fn terminals_shown(&self, now: i64) -> Vec<(PathBuf, Vec<String>)> {
        let mut all: Vec<(PathBuf, Vec<String>)> = self
            .rollouts
            .iter()
            .filter_map(|(path, (_, parsed))| Some((path, &parsed.as_ref()?.0)))
            .filter(|(_, th)| !th.terminals.running.is_empty())
            .map(|(path, th)| (path.clone(), session::codex_tasks(th, self.held(path, th), self.terminals_since(path), now).into_iter().filter(|t| t.ended_at.is_none()).map(|t| t.id).collect()))
            .collect();
        all.sort();
        all
    }

    /// The rollouts whose last turn was stopped as the app quit (`applog::Quits`), as of this look.
    fn stopped_by_quit_now(&mut self, look: &Look) -> HashSet<PathBuf> {
        self.quits.look(look.ps.all());
        let dir = applog::dir();
        let stopped: Vec<(PathBuf, i64)> = self.rollouts.iter().filter_map(|(path, (_, parsed))| Some((path.clone(), parsed.as_ref()?.0.interrupted_at?))).collect();
        stopped.into_iter().filter(|(_, at)| self.quits.quit_at(&dir, *at)).map(|(path, _)| path).collect()
    }

    /// Whether a Codex process held a thread's rollout when last looked, None when that isn't
    /// known. One written since the look is taken as held: something is running it.
    fn held(&self, path: &Path, th: &ThreadInfo) -> Option<bool> {
        held_by(self.let_go.as_ref(), path, th.last_ts)
    }

    /// Whether a new look at the processes says otherwise than the last of any thread
    /// (`held`): it let go of other rollouts, or it's of another time, and a rollout was
    /// written between the two.
    fn let_go_differs(&self, next: &Option<(i64, HashSet<OsString>)>) -> bool {
        self.rollouts.iter().filter_map(|(path, (_, parsed))| Some((path, parsed.as_ref()?.0.last_ts))).any(|(path, ts)| held_by(self.let_go.as_ref(), path, ts) != held_by(next.as_ref(), path, ts))
    }

    /// Loads the threads archived from Codealong from `archived_sessions`, so its Archived list
    /// can show them, and drops ones that were unarchived or are no longer listed. One unarchived
    /// is read where Codex put it back, under `sessions`, at once: the watcher may not have said
    /// so yet, and a thread quiet since before the look isn't read there by itself
    /// (`rollout_files`), so it would leave the board, and a message sent as it's unarchived
    /// (actions.rs `unarchive_to_send`) wouldn't find it. One archived leaves `sessions`, where
    /// Codex moved it from, at once too: the board the engine publishes as it archives one is
    /// the board a window waits for before it stops hiding the session (`Handle::archive`), and
    /// with its old rollout still read there, the session came back to the lists until the
    /// watcher or the next tick said it had gone.
    fn refresh_archived(&mut self, accounts: &[AccountCfg], look: &Look) {
        for a in accounts {
            let home = a.home_path();
            let dir = home.join("archived_sessions");
            let ids = look.seen.archived_ids("codex", &a.name);
            let back: HashSet<String> = self.rollouts.iter().filter(|(path, (acct, _))| acct == &a.name && path.starts_with(&dir)).filter_map(|(path, _)| thread_id_of(path)).filter(|id| !ids.contains(id)).collect();
            self.rollouts.retain(|path, (acct, _)| acct != &a.name || !path.starts_with(&dir) || (path.exists() && thread_id_of(path).map(|id| ids.contains(&id)).unwrap_or(false)));
            // One Codex wouldn't archive stays where it was, read as archived in Codealong only.
            self.rollouts.retain(|path, (acct, _)| acct != &a.name || path.starts_with(&dir) || path.exists() || !thread_id_of(path).is_some_and(|id| ids.contains(&id)));
            let back = if back.is_empty() { Vec::new() } else { rollout_files(&home, i64::MAX, &back) };
            for (path, m) in archived_rollout_files(&home, &ids).into_iter().chain(back) {
                if !self.rollouts.contains_key(&path) {
                    let parsed = parse_rollout(&path, m, None);
                    self.rollouts.insert(path, (a.name.clone(), parsed));
                }
            }
        }
    }

    /// FSEvents can hold back appends until a writer closes its file. Codex keeps rollouts open
    /// across turns, so their lengths are checked too, and only bytes not yet read are read.
    fn poll_rollouts(&mut self, accounts: &[AccountCfg], look: &Look) -> Applied {
        let mut out = Applied::default();
        for a in accounts {
            let home = a.home_path();
            let sessions = home.join("sessions");
            let mut paths: BTreeSet<PathBuf> = read_now(&home, look, &a.name).into_iter().map(|(p, _)| p).collect();
            // Include known files so a removal or truncation is noticed as well.
            paths.extend(self.rollouts.iter().filter(|(p, (acct, _))| acct == &a.name && p.starts_with(&sessions)).map(|(p, _)| p.clone()));
            for p in paths {
                let unread = match self.rollouts.get(&p) {
                    Some((_, Some((_, offset)))) => std::fs::metadata(&p).map(|m| m.len() != *offset).unwrap_or(true),
                    // Guardian reviews and subagents still don't need to be parsed.
                    Some((_, None)) => false,
                    None => true,
                };
                if unread {
                    self.read_rollout(&a.name, &p, &mut out);
                }
            }
            let index = read_index(&home);
            if self.index.get(&a.name) != Some(&index) {
                self.index.insert(a.name.clone(), index);
                out.dirty = true;
            }
        }
        out
    }

    /// Reads on in a rollout that changed, or for the first time in a new one.
    fn read_rollout(&mut self, account: &str, p: &Path, out: &mut Applied) {
        let prev = match self.rollouts.get(p) {
            // A thread that's never shown: skip its writes.
            Some((_, None)) => return,
            Some((_, Some(parsed))) => Some(parsed.clone()),
            None => None,
        };
        let is_new = prev.is_none();
        let from = prev.as_ref().map(|(_, off)| *off);
        match mtime_ms(p) {
            Some(m) => {
                let parsed = parse_rollout(p, m, prev);
                // A new rollout without its session meta yet says nothing of its thread, nor does
                // one whose meta was written since the parse: it's read again as it's written to,
                // and by the poll, not taken for one that never shows.
                if is_new && parsed.is_none() && !never_shown(p) {
                    return;
                }
                out.added |= is_new && parsed.is_some();
                if let (Some(from), Some((th, to))) = (from, parsed.as_ref()) {
                    out.lines.push(NewLines { path: p.to_path_buf(), from, to: *to, key: Session::key_for(Harness::Codex, account, &th.id) });
                }
                self.rollouts.insert(p.to_path_buf(), (account.to_string(), parsed));
            }
            None => {
                self.rollouts.remove(p);
            }
        }
        out.dirty = true;
    }
    fn scan_in_hook(
        &mut self,
        accounts: &[AccountCfg],
        look: &Look,
        pool: &crate::harness::ScanPool<'_, '_>,
        after_queue_read: impl Fn(&AccountCfg) + Send + Sync + 'static,
    ) -> Vec<String> {
        self.index.clear();
        self.rollouts.clear();
        self.queues.clear();
        self.signed_in.clear();
        let mut failed = Vec::new();
        if !accounts.is_empty() {
            // Stamp each account's queue DB before reading it on a worker so a write that lands
            // between `queue::read` and folding results is still noticed by the next `glance`.
            for a in accounts {
                self.queue_marks.changed(&a.name, &a.home_path().join(queue::DB));
            }
            struct AccountPrep {
                idx: usize,
                signed_in: bool,
                index: HashMap<String, (String, i64)>,
                approve_for_me: (bool, i64),
                queues: HashMap<String, Vec<QueuedMessage>>,
                active_files: Vec<(PathBuf, i64, u64)>,
                archived_files: Vec<(PathBuf, i64, u64)>,
            }
            let jobs: Vec<_> = accounts
                .iter()
                .enumerate()
                .map(|(idx, a)| {
                    (
                        idx,
                        a.clone(),
                        look.since,
                        look.now,
                        look.seen.pinned_ids("codex", &a.name),
                        look.seen.archived_only_here_at("codex", &a.name),
                        look.seen.archived_ids("codex", &a.name),
                    )
                })
                .collect();
            let prepped = pool.map(jobs, move |(idx, a, since, now, pinned, shelved, archived_ids)| {
                let home = a.home_path();
                let signed_in = has_sign_in(&home);
                let index = read_index(&home);
                let approve_for_me = (approve_for_me_offered(&home), mtime_ms(&home.join("config.toml")).unwrap_or(now));
                let queues = queue::read(&home);
                after_queue_read(&a);
                let sized = |files: Vec<(PathBuf, i64)>| -> Vec<(PathBuf, i64, u64)> {
                    files.into_iter().map(|(p, m)| {
                        let len = std::fs::metadata(&p).map(|meta| meta.len()).unwrap_or(0);
                        (p, m, len)
                    }).collect()
                };
                let active_files = sized(read_now_with(&home, since, &pinned, &shelved));
                let archived_files = sized(archived_rollout_files(&home, &archived_ids));
                AccountPrep { idx, signed_in, index, approve_for_me, queues, active_files, archived_files }
            });
            let mut all_files: Vec<(usize, bool, PathBuf, i64, u64)> = Vec::new();
            for (slot, result) in prepped.into_iter().enumerate() {
                let Some(prep) = result else {
                    failed.push(format!("codex account {}", accounts[slot].name));
                    continue;
                };
                let a = &accounts[prep.idx];
                self.signed_in.insert(a.name.clone(), prep.signed_in);
                self.index.insert(a.name.clone(), prep.index);
                self.approve_for_me.insert(a.name.clone(), prep.approve_for_me);
                self.queues.insert(a.name.clone(), prep.queues);
                all_files.extend(prep.active_files.into_iter().map(|(p, m, len)| (prep.idx, false, p, m, len)));
                all_files.extend(prep.archived_files.into_iter().map(|(p, m, len)| (prep.idx, true, p, m, len)));
            }
            // Schedule largest rollouts first across the shared worker pool so multi-hundred-MB
            // active or archived rollouts start immediately alongside the rest.
            all_files.sort_by(|a, b| b.4.cmp(&a.4));
            let file_accounts: Vec<usize> = all_files.iter().map(|(idx, _, _, _, _)| *idx).collect();
            let parsed = pool.map(all_files, |(idx, archived, path, mtime, _)| {
                let parsed = parse_rollout(&path, mtime, None);
                // Active rollouts made a moment ago may have no session meta yet: the poll reads
                // them once they do. Archived rollouts keep their entry even when unshown.
                (archived || parsed.is_some() || never_shown(&path)).then_some((idx, archived, path, parsed))
            });
            let mut active_by_acct: Vec<Vec<(PathBuf, Option<(ThreadInfo, u64)>)>> = vec![Vec::new(); accounts.len()];
            let mut archived_by_acct: Vec<Vec<(PathBuf, Option<(ThreadInfo, u64)>)>> = vec![Vec::new(); accounts.len()];
            for (acct_idx, result) in file_accounts.into_iter().zip(parsed) {
                let Some(maybe_parsed) = result else {
                    let label = format!("codex account {}", accounts[acct_idx].name);
                    if !failed.contains(&label) {
                        failed.push(label);
                    }
                    continue;
                };
                let Some((idx, archived, path, parsed)) = maybe_parsed else {
                    continue;
                };
                if archived {
                    archived_by_acct[idx].push((path, parsed));
                } else {
                    active_by_acct[idx].push((path, parsed));
                }
            }
            for (idx, list) in active_by_acct.into_iter().enumerate() {
                let name = &accounts[idx].name;
                for (path, parsed) in list {
                    self.rollouts.insert(path, (name.clone(), parsed));
                }
            }
            self.terminals = terminals(look.ps.all());
            self.let_go = self.let_go_now(look);
            self.stopped_by_quit = self.stopped_by_quit_now(look);
            for (idx, list) in archived_by_acct.into_iter().enumerate() {
                let a = &accounts[idx];
                let dir = a.home_path().join("archived_sessions");
                let ids = look.seen.archived_ids("codex", &a.name);
                self.rollouts.retain(|path, (acct, _)| acct != &a.name || path.starts_with(&dir) || path.exists() || !thread_id_of(path).is_some_and(|id| ids.contains(&id)));
                for (path, parsed) in list {
                    if !self.rollouts.contains_key(&path) {
                        self.rollouts.insert(path, (a.name.clone(), parsed));
                    }
                }
            }
        }
        self.notes_mark = None;
        self.read_notes(look.now);
        failed
    }
}

impl crate::harness::Reader for Reader {
    fn harness(&self) -> Harness {
        Harness::Codex
    }

    fn scan(&mut self, accounts: &[AccountCfg], look: &Look) {
        crate::harness::ScanPool::run(crate::harness::scan_threads(), |pool| {
            let _ = self.scan_in(accounts, look, pool);
        });
        crate::providerflags::flush();
    }

    fn scan_in(&mut self, accounts: &[AccountCfg], look: &Look, pool: &crate::harness::ScanPool<'_, '_>) -> Vec<String> {
        self.scan_in_hook(accounts, look, pool, |_| {})
    }

    fn needs_processes(&self) -> bool {
        true
    }

    fn watch(&self, account: &AccountCfg) -> Vec<(PathBuf, bool)> {
        let home = account.home_path();
        vec![(home.clone(), false), (home.join("sessions"), true)]
    }

    fn owns(&self, account: &AccountCfg, path: &Path) -> bool {
        path.starts_with(account.home_path())
    }

    fn apply(&mut self, account: &AccountCfg, paths: &[PathBuf], look: &Look) -> Applied {
        let home = account.home_path();
        let (index, sessions) = (home.join("session_index.jsonl"), home.join("sessions"));
        let mut out = Applied::default();
        if paths.contains(&index) {
            self.index.insert(account.name.clone(), read_index(&home));
            out.dirty = true;
        }
        if paths.contains(&home.join("auth.json")) {
            let now_in = has_sign_in(&home);
            if self.signed_in.insert(account.name.clone(), now_in) != Some(now_in) {
                out.dirty = true;
            }
        }
        if paths.contains(&home.join("config.toml")) {
            let offered = approve_for_me_offered(&home);
            if self.approve_for_me.get(&account.name).is_none_or(|(before, _)| *before != offered) {
                self.approve_for_me.insert(account.name.clone(), (offered, look.now));
                out.dirty = true;
            }
        }
        for p in paths.iter().filter(|p| p.starts_with(&sessions) && p.extension().and_then(|x| x.to_str()) == Some("jsonl")) {
            self.read_rollout(&account.name, p, &mut out);
        }
        out
    }

    fn tick(&mut self, accounts: &[AccountCfg], look: &Look) -> Applied {
        self.poll_rollouts(accounts, look)
    }

    /// The app's follow-up queue changes without a line in any rollout, and the watcher drops a
    /// database's writes: it's looked at here, and read again when it changed. So is the folder
    /// of approvals Codex's hook hands over, which is Codealong's, not an account's.
    fn glance(&mut self, accounts: &[AccountCfg], look: &Look) -> Applied {
        let mut out = Applied::default();
        if !accounts.is_empty() {
            out.dirty |= self.read_notes(look.now);
        }
        for a in accounts {
            let home = a.home_path();
            let now_in = has_sign_in(&home);
            if self.signed_in.insert(a.name.clone(), now_in) != Some(now_in) {
                out.dirty = true;
            }
            if !self.queue_marks.changed(&a.name, &home.join(queue::DB)) && self.queues.contains_key(&a.name) {
                continue;
            }
            let queued = queue::read(&home);
            out.dirty |= self.queues.get(&a.name).map_or(!queued.is_empty(), |before| *before != queued);
            self.queues.insert(a.name.clone(), queued);
        }
        out
    }

    fn processes(&mut self, accounts: &[AccountCfg], look: &Look) -> Applied {
        let mut out = Applied::default();
        if !accounts.is_empty() {
            let fresh = terminals(look.ps.all());
            out.dirty |= fresh != self.terminals;
            self.terminals = fresh;
            let shown = self.terminals_shown(look.now);
            let let_go = self.let_go_now(look);
            out.dirty |= self.let_go_differs(&let_go);
            self.let_go = let_go;
            // A thread taken up by another process lists none of the background terminals the one
            // before ran, whatever else changed.
            out.dirty |= self.terminals_shown(look.now) != shown;
            // The app writes the turns it stops as it quits before it's gone, so they're told from
            // yours once a look finds it gone.
            let stopped = self.stopped_by_quit_now(look);
            out.dirty |= stopped != self.stopped_by_quit;
            self.stopped_by_quit = stopped;
        }
        out
    }

    fn archives_changed(&mut self, accounts: &[AccountCfg], look: &Look) {
        self.refresh_archived(accounts, look);
    }

    fn sessions(&self, account: &AccountCfg, look: &Look) -> Vec<Session> {
        let index = self.index.get(&account.name);
        // Codex decides what's archived: its archived threads live in `archived_sessions`. Where
        // it wouldn't archive one, open elsewhere (`archived_in_codex`), Codealong's archive
        // holds it until it's active again.
        let archived_dir = account.home_path().join("archived_sessions");
        let archived = look.seen.archived_only_here_lookup(Harness::Codex.config(), &account.name);
        let mine = || self.rollouts.iter().filter_map(|(path, (acct, info))| info.as_ref().filter(|_| acct == &account.name).map(|(th, _)| (path, th)));
        let threads: Vec<(&str, &str, i64, i64, bool)> = mine().map(|(_, th)| (th.id.as_str(), th.cwd.as_str(), th.started_at.unwrap_or(0), th.last_ts, th.cli)).collect();
        let terminals = pair_terminals(&self.terminals, &threads);
        mine()
            .filter_map(|(path, th)| {
                let key = Session::key_for(Harness::Codex, &account.name, &th.id);
                let name = index.and_then(|i| i.get(&th.id)).map(|(n, _)| n.as_str());
                let asked = asks::waiting(th, &self.notes).map(|n| (n.what(), n.at));
                let held = self.held(path, th);
                // A question asked aside whose answer Codealong put into the turn it's taking no
                // longer waits on you, though its record asks it until the agent takes the answer.
                let answered;
                let th = match &th.asked_aside {
                    Some(a) if aside::open(Some(a), crate::acp::answered_aside(&key).as_deref()).is_none() => {
                        answered = ThreadInfo { asked_aside: None, ..th.clone() };
                        &answered
                    }
                    _ => th,
                };
                let mut s = session::codex_session_for(account, th, name, terminals.get(&th.id).copied(), held, self.stopped_by_quit.contains(path), look.seen.seen_at(&key), look.now, asked, crate::acp::has_turn(&key))?;
                s.tasks = session::codex_tasks(th, held, self.terminals_since(path), look.now);
                s.archived = path.starts_with(&archived_dir) || archived.archived_only_here(&key, s.last_activity);
                // What its terminal UI's `/permissions` lists, which Codealong picks from there
                // (cycle.rs), where that can be told; `cycle::overlay` keeps them where that tab
                // takes keys.
                if let Some(offered) = s.pid.and_then(|pid| self.terminals.iter().find(|t| t.pid == pid)).and_then(|t| self.vouched(account, t, th)) {
                    s.modes = rollout::picked_modes(offered);
                }
                if let Some(queued) = self.queues.get(&account.name).and_then(|q| q.get(&th.id)) {
                    s.queued_at = queued.iter().map(|m| m.at).max();
                    s.queued = queued.clone();
                }
                Some(s)
            })
            .collect()
    }

    fn live_unlisted(&self, account: &AccountCfg, look: &Look) -> Vec<(String, Option<u32>)> {
        let index = self.index.get(&account.name);
        let mine = || self.rollouts.iter().filter_map(|(path, (acct, info))| info.as_ref().filter(|_| acct == &account.name).map(|(th, _)| (path, th)));
        let threads: Vec<(&str, &str, i64, i64, bool)> = mine().map(|(_, th)| (th.id.as_str(), th.cwd.as_str(), th.started_at.unwrap_or(0), th.last_ts, th.cli)).collect();
        let terminals = pair_terminals(&self.terminals, &threads);
        mine()
            .filter_map(|(path, th)| {
                let &pid = terminals.get(&th.id)?;
                let key = Session::key_for(Harness::Codex, &account.name, &th.id);
                let name = index.and_then(|i| i.get(&th.id)).map(|(n, _)| n.as_str());
                let asked = asks::waiting(th, &self.notes).map(|n| (n.what(), n.at));
                let held = self.held(path, th);
                if session::codex_session_for(account, th, name, Some(pid), held, self.stopped_by_quit.contains(path), look.seen.seen_at(&key), look.now, asked, crate::acp::has_turn(&key)).is_some() {
                    return None;
                }
                (!th.cwd.is_empty()).then(|| (th.cwd.clone(), Some(pid)))
            })
            .collect()
    }

    fn cwds(&self) -> Vec<String> {
        self.rollouts.values().filter_map(|(_, t)| t.as_ref().map(|(t, _)| t.cwd.clone())).collect()
    }

    fn logs(&self) -> Vec<(PathBuf, String)> {
        self.rollouts.iter().filter_map(|(p, (a, parsed))| parsed.as_ref().map(|(th, _)| (p.clone(), Session::key_for(Harness::Codex, a, &th.id)))).collect()
    }

    /// Codex's limits come with each turn, in the rollouts read anyway, and with each read of
    /// the account's resets (resets.rs `report`), the newest of them winning.
    fn usage(&self, account: &AccountCfg, now: i64) -> Option<Usage> {
        let signed_in = self.signed_in.get(&account.name).copied().unwrap_or_else(|| has_sign_in(&account.home_path()));
        let read = resets::report(account);
        let reports = self.rollouts.values().filter(|(acct, _)| acct == &account.name).filter_map(|(_, p)| p.as_ref().map(|(th, _)| &th.rate_limits));
        Some(usage::codex(account, signed_in, reports.chain(read.as_ref()), now))
    }
}

/// The rollouts of open turns, of `open` (each with how long it was when last looked at, else as
/// far as it's been read), that no Codex process holds (`held`), by file name. One that has grown
/// since is left out: a turn that ends writes `task_complete` and may let go of its rollout
/// between the read and the look at the processes, and it's read again next. A writer killed
/// partway through a line leaves a rollout longer than the lines read for good, which the next
/// look finds the same length.
/// Whether a thread's rollout, last written then, was held as of a look at the processes
/// (`Reader::held`).
fn held_by(let_go: Option<&(i64, HashSet<OsString>)>, path: &Path, last_ts: i64) -> Option<bool> {
    let (at, gone) = let_go?;
    Some(last_ts > *at || !path.file_name().is_some_and(|n| gone.contains(n)))
}

fn let_go<V>(open: &[(&Path, u64)], held: &HashMap<OsString, V>, len_now: impl Fn(&Path) -> Option<u64>) -> HashSet<OsString> {
    open.iter()
        .filter(|(path, read)| len_now(path) == Some(*read))
        .filter_map(|(path, _)| path.file_name())
        .filter(|n| !held.contains_key(*n))
        .map(OsString::from)
        .collect()
}

fn fork_of(account: &crate::config::AccountCfg, id: &str) -> crate::harness::Typed {
    crate::harness::Typed { input: format!("{} fork {id}\n", terminal_ui(account)), env: Vec::new(), key: None }
}

/// Names a Codex thread forked over ACP before its first prompt when `session/set_title` wasn't
/// taken (e.g. an older `codex-acp` that drops the thread right after `session/fork`).
fn name_fork(account: &crate::config::AccountCfg, id: &str, name: Option<&str>) {
    name_fork_with(id, name, |id, title| appserver::set_name(&account.home_path(), id, title));
}

fn name_fork_with(id: &str, name: Option<&str>, set: impl FnOnce(&str, &str) -> anyhow::Result<()>) {
    let Some(title) = name.map(str::trim).filter(|t| !t.is_empty()) else { return };
    if let Err(e) = set(id, title) {
        eprintln!("codealong: couldn't name forked Codex thread {id}: {e:#}");
    }
}

/// The account's command as Codealong types it to open Codex's terminal UI (a start, a resume, a
/// fork), without the update offer the UI can stop on before it makes its session: in a terminal
/// behind your windows nobody answers it, and a review sat 66 minutes on a screen of its own
/// (2026-10-14). Codex you run yourself still offers updates. `-c` goes before a subcommand
/// (0.162.1); a key Codex doesn't know is ignored, so an older one starts as before. With no
/// `codex` on the PATH it's the CLI inside the Codex app (`codex_cli`), which `missing_cli`
/// counts: a bare `codex` there was "command not found", and a review waited on it (2026-10-23).
fn terminal_ui(account: &AccountCfg) -> String {
    format!("{} {TERMINAL_UI}", codex_cli(account.command()))
}

/// The model and effort a start or a resume asks for, as its terminal UI takes them: `-m`, and
/// the effort as config.toml's `model_reasoning_effort`, a TOML string. Both are names start.rs
/// let through (`valid_model`, `EFFORTS`), so nothing in them leaves the quotes.
fn tuned(ask: &crate::harness::StartAsk) -> String {
    let mut out = String::new();
    if let Some(m) = ask.model.filter(|m| crate::start::valid_model(m)) {
        out.push_str(&format!(" -m '{m}'"));
    }
    if let Some(e) = ask.effort.filter(|e| models::EFFORTS.iter().any(|(id, _)| id == e)) {
        out.push_str(&format!(" -c 'model_reasoning_effort=\"{e}\"'"));
    }
    out
}

/// Whether a thread's rollout is in `archived_sessions`, where Codex moves it as it archives it.
/// Whether Codex has archived the thread: a rollout of it in `archived_sessions`, kept as it was
/// written or compressed (`.jsonl.zst`, as Codex keeps older ones: most of this Mac's archive).
/// An account with no archive has archived none; one that can't be read is an error, so taking a
/// thread out of the archive isn't taken for done when it isn't.
fn already_archived(codex_home: &Path, id: &str) -> anyhow::Result<bool> {
    let (plain, compressed) = (format!("{id}.jsonl"), format!("{id}.jsonl.zst"));
    let entries = match std::fs::read_dir(codex_home.join("archived_sessions")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        entries => entries?,
    };
    for e in entries {
        let name = e?.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("rollout-") && (name.ends_with(&plain) || name.ends_with(&compressed)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The rollouts under `sessions` a look at an account reads: the ones written since `look.since`,
/// the pinned ones whenever, and the ones archived in Codealong only and not written since, which
/// Archived lists as it lists the ones in Codex's archive (`archived_rollout_files`), whatever
/// their age. One that's been active since its archive is any other thread again.
fn read_now(home: &Path, look: &Look, account: &str) -> Vec<(PathBuf, i64)> {
    let pinned = look.seen.pinned_ids("codex", account);
    let shelved = look.seen.archived_only_here_at("codex", account);
    read_now_with(home, look.since, &pinned, &shelved)
}

fn read_now_with(home: &Path, since: i64, pinned: &HashSet<String>, shelved: &HashMap<String, i64>) -> Vec<(PathBuf, i64)> {
    let keep: HashSet<String> = pinned.iter().chain(shelved.keys()).cloned().collect();
    let kept = |path: &Path, m: i64| thread_id_of(path).is_some_and(|id| pinned.contains(&id) || shelved.get(&id).is_some_and(|at| m <= *at));
    rollout_files(home, since, &keep).into_iter().filter(|(p, m)| *m >= since || kept(p, *m)).collect()
}

/// What archiving a thread in Codex came to, as `Adapter::archive` says it. One that another
/// process has loaded, the Codex app (every thread it has opened, for as long as it runs) or a
/// terminal, is refused to Codealong's own app-server ("thread … already has an active writer"),
/// and only that process could archive it; the app's is reached only through its own windows,
/// whose socket has no archive. So it's archived in Codealong only, saying so (2026-11-18: Mark as
/// done on a thread open in the app had left it as it was, pinned and listed).
fn archived_in_codex(asked: anyhow::Result<()>) -> anyhow::Result<Option<String>> {
    match asked {
        Ok(()) => Ok(None),
        Err(e) if e.to_string().contains("already has an active writer") => Ok(Some("Codex still lists it: the Codex app or a terminal has the thread open, and Codex archives it only from there.".into())),
        Err(e) => Err(e),
    }
}

fn record(a: &Codex, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> anyhow::Result<PathBuf> {
    use crate::harness::Adapter;
    a.records(ctx.account, s).into_iter().next().ok_or_else(|| anyhow::anyhow!("Its rollout isn't on this machine any more."))
}

impl Codex {
    /// The approval a thread's turn waits on, read afresh (its rollout as it ends now, and the
    /// notes Codex's hook wrote, asks.rs), whether a key can be pressed for it there
    /// (`asks::answerable`), and the folder the thread says it runs in, whose config its
    /// terminal UI read.
    fn waiting_note(&self, ctx: &crate::harness::Ctx, s: &Session) -> Option<(asks::Note, bool, PathBuf)> {
        let (th, _) = parse_rollout(&record(self, ctx, s).ok()?, 0, None)?;
        let notes = asks::read(&asks::dir(), crate::util::now_ms(), Vec::new());
        let note = asks::waiting(&th, &notes)?;
        let cwd = PathBuf::from(th.said_cwd.as_ref().map_or(th.cwd.as_str(), |(c, _)| c.as_str()));
        Some((note.clone(), asks::answerable(&th, &notes) == Some(note), cwd))
    }
}

/// Whether a terminal UI's keys may be set its own way (`[tui.keymap]`), whose approval keys
/// Codealong would then be pressing blind: in the account's config.toml, or in config Codex
/// read beside it in `cwd` (`others_may_say`), or where that can't be told.
fn keys_of_its_own(codex_home: &Path, cwd: &Path, pid: u32) -> bool {
    let Some(started_at) = crate::procs::proc_start_ms(pid) else { return true };
    std::fs::read_to_string(codex_home.join("config.toml")).is_ok_and(|text| text.contains("keymap")) || others_may_say(cwd, codex_home, started_at, &["keymap"])
}

/// Whether `command` runs in a process under `pid`: a terminal UI runs what it was allowed as
/// `<shell> -lc <command>` among its own processes.
fn runs_under(pid: u32, command: &str) -> bool {
    let listed = crate::procs::list(std::time::Duration::from_secs(3)).lines;
    let mut under = vec![pid];
    let mut i = 0;
    while let Some(&parent) = under.get(i) {
        under.extend(listed.iter().filter(|p| p.ppid == parent).map(|p| p.pid));
        i += 1;
    }
    listed.iter().any(|p| p.pid != pid && under.contains(&p.pid) && p.command.contains(command))
}

/// How far back from a rollout's end a switch looks for the mode it's in: `turn_context` lines
/// were 4 to 7 KB here (2026-10-24), and a pick's line is written at the end, but a long turn's
/// output can put the last one further back than this.
const MODE_TAIL: u64 = 256 * 1024;

/// Whether `/permissions` lists Approve for me in a terminal UI started without settings of its
/// own (`Terminal::own_features`): its feature (`guardian_approval`) is on unless the account's
/// config.toml turns it off, in the profile it picks or at its top.
fn approve_for_me_offered(codex_home: &Path) -> bool {
    let Some(t) = std::fs::read_to_string(codex_home.join("config.toml")).ok().and_then(|s| toml::from_str::<toml::Table>(&s).ok()) else { return true };
    let feature = |at: Option<&toml::Value>| at?.get("features")?.get("guardian_approval")?.as_bool();
    let profile = t.get("profile").and_then(|p| p.as_str()).and_then(|p| t.get("profiles")?.get(p));
    feature(profile).or_else(|| feature(Some(&toml::Value::Table(t.clone())))).unwrap_or(true)
}

/// Whether config Codex reads beside the account's own may set what a terminal UI started at
/// `started_at` in `cwd` read of what `words` name (a profile or Approve for me's feature, which
/// `/permissions` lists by; its keys): the system's (`/etc/codex/config.toml`), or a project's, a
/// `.codex/config.toml` in its folder or any above it (Codex's project layers go up to the
/// project's root, which its `project_root_markers` setting moves, and are read only in a
/// trusted project; neither is asked), that names one of them, or changed, or whose folder did,
/// after it started, when what it read can't be told. The account's own folder
/// (`codex_home`) is its user config, which Codex skips as a project's (0.162.1's
/// `load_project_layers`), by its path as given or resolved; another account's folder isn't
/// skipped. A project's `.codex` folder taken away since leaves nothing to look at.
fn others_may_say(cwd: &Path, codex_home: &Path, started_at: i64, words: &[&str]) -> bool {
    let since = |p: &Path| mtime_ms(p).is_some_and(|m| m > started_at);
    let says = |file: &Path| std::fs::read_to_string(file).is_ok_and(|text| words.iter().any(|w| text.contains(w)) || since(file));
    let system = Path::new("/etc/codex");
    if since(system) || says(&system.join("config.toml")) {
        return true;
    }
    let own = dunce::canonicalize(codex_home).ok();
    let is_own = |dot: &Path| dot == codex_home || own.is_some() && dunce::canonicalize(dot).ok() == own;
    cwd.ancestors().map(|dir| dir.join(".codex")).filter(|dot| !is_own(dot)).any(|dot| since(&dot) || says(&dot.join("config.toml")))
}

/// The model and level a thread's next turn runs on, as its rollout says now (`ipc::InApp`'s
/// switch): the board's copy can be a switch behind, read before the last one was written.
fn settings_now(account: &AccountCfg, s: &Session) -> (Option<String>, Option<String>) {
    use crate::harness::Adapter;
    Codex.records(account, s).first().and_then(|p| parse_rollout(p, 0, None)).map_or_else(|| (s.model.clone(), s.effort.clone()), |(info, _)| (info.model, info.effort))
}

fn walk_files(dir: &Path, depth: usize, visit: &mut dyn FnMut(&Path)) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth > 0 {
                walk_files(&p, depth - 1, visit);
            }
        } else {
            visit(&p);
        }
    }
}


/// The page and the one-time code `login --device-auth` prints ("1. Open this link…",
/// "2. Enter this one-time code…", `JB0K-TOE3M`).
fn device_code(printed: &str) -> Option<crate::signinrun::Link> {
    let url = crate::signinrun::url_from(printed, "https://auth.openai.com/")?;
    let is_code = |l: &str| l.split_once('-').is_some_and(|(a, b)| a.len() == 4 && (4..=6).contains(&b.len()) && (a.chars().chain(b.chars())).all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()));
    let code = printed.lines().map(str::trim).find(|l| is_code(l))?;
    Some(crate::signinrun::Link { url, code: Some(code.to_string()), paste: false })
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_code_sign_in_says_its_page_and_code() {
        let printed = "Welcome to Codex\n\n1. Open this link in your browser and sign in to your account\n   https://auth.openai.com/codex/device\n\n2. Enter this one-time code (expires in 15 minutes)\n   JB0K-TOE3M\n";
        let link = device_code(printed).expect("both are out");
        assert_eq!((link.url.as_str(), link.code.as_deref(), link.paste), ("https://auth.openai.com/codex/device", Some("JB0K-TOE3M"), false));
        assert_eq!(device_code("1. Open this link in your browser\n   https://auth.openai.com/codex/device\n"), None, "not before the code is out");
        let remote = crate::harness::Adapter::remote_sign_in(&Codex).expect("Codex signs in from elsewhere");
        let account = crate::config::AccountCfg { name: "codex2".into(), harness: "codex".into(), home: "~/.codex2".into(), command: Some("CODEX_HOME=~/.codex2 codex".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        assert!((remote.command)(&account).ends_with("login --device-auth"), "{}", (remote.command)(&account));
    }
    use crate::codex::terminals::terminal_args;

    /// A start whose first turn the window may have started leaves the app's box alone, and one
    /// whose turn didn't start opens the thread with the prompt filled in: the links it opened,
    /// kept by a stand-in for `open`, as the Codex app isn't running here.
    #[test]
    #[cfg(target_os = "macos")]
    fn a_start_fills_the_prompt_in_only_when_its_turn_didnt_start() {
        let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let kept = opened.clone();
        crate::procs::stand_in::set(Some(Box::new(move |program, args, _, _| match program {
            "/usr/bin/open" => {
                kept.borrow_mut().push(args.last().unwrap().to_string());
                Ok(String::new())
            }
            _ => Err(anyhow::anyhow!("{program} isn't here")),
        })));
        let start = |went: anyhow::Result<()>| first_turn(went, "codex:codex:t1", "t1", "hi there", Some("high")).unwrap();
        let unheard = start(Err(crate::send::MayHaveArrived("Codealong asked Codex to start a turn with this and didn't hear how it went.".into()).into()));
        let refused = start(Err(anyhow::anyhow!("No Codex window took this thread.")));
        let refused_persistent = first_turn(Err(anyhow::anyhow!("No Codex window took this thread.")), "codex:codex:t1", "t1", "hi there", Some("persistent")).unwrap();
        let went = start(Ok(()));
        crate::procs::stand_in::set(None);
        assert_eq!(*opened.borrow(), ["codex://threads/t1?prompt=hi%20there", "codex://threads/t1?prompt=hi%20there"]);
        assert_eq!((unheard.key.as_deref(), unheard.message.as_deref()), (Some("codex:codex:t1"), Some("Codealong asked Codex to start a turn with this and didn't hear how it went.")));
        assert_eq!(refused.message.as_deref(), Some("Your prompt is waiting in a new Codex thread. Send it from there. Set its effort to high there first."));
        assert_eq!(refused_persistent.message.as_deref(), Some("Your prompt is waiting in a new Codex thread. Send it from there. Turn on persistent mode there first."));
        assert_eq!((went.key.as_deref(), went.message), (Some("codex:codex:t1"), None));
    }

    /// `/permissions` numbers what it lists, so a switch presses a mode's place there: Approve
    /// for me is left out where config.toml turns its feature off, at its top or in the profile
    /// it picks, and a terminal UI whose command line sets them itself isn't switched here.
    #[test]
    fn approve_for_me_is_listed_where_its_feature_is_on() {
        let home = crate::fixtures::scratch("codex-picker");
        assert!(approve_for_me_offered(&home), "on with no config.toml");
        let config = |text: &str| std::fs::write(home.join("config.toml"), text).unwrap();
        config("[features]\nguardian_approval = false\n");
        assert!(!approve_for_me_offered(&home));
        config("profile = \"strict\"\n\n[features]\nguardian_approval = true\n\n[profiles.strict.features]\nguardian_approval = false\n");
        assert!(!approve_for_me_offered(&home), "the profile's own");
        config("profile = \"plain\"\n\n[features]\nguardian_approval = false\n\n[profiles.plain]\nmodel = \"gpt-6-luna\"\n");
        assert!(!approve_for_me_offered(&home), "a profile that doesn't say keeps the top's");
        assert!(terminals::own_features("codex --disable guardian_approval"));
        assert!(terminals::own_features("codex -p strict resume 01a16e99-a812-7591-9707-1f6a541c1e15"));
        assert!(terminals::own_features("codex -pstrict"));
        assert!(terminals::own_features("codex -p=strict"));
        assert!(terminals::own_features("codex --profile=strict"));
        assert!(terminals::own_features(r#"codex -c profile="strict""#));
        assert!(terminals::own_features("codex -c features.guardian_approval=false"));
        assert!(!terminals::own_features("codex -c check_for_update_on_startup=false -m gpt-6-luna -c model_reasoning_effort=\"high\""));
    }

    /// A project's own config, in the terminal UI's folder or any above it, may change the list;
    /// one that doesn't name the feature or a profile, and hasn't changed since the terminal UI
    /// started, doesn't, nor does an account's own folder.
    #[test]
    fn a_projects_config_may_say_what_permissions_lists() {
        let root = crate::fixtures::scratch("codex-layers");
        let (repo, home) = (root.join("northwind"), root.join("me/.codex"));
        let deep = repo.join("web/src");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(repo.join(".codex")).unwrap();
        let later = crate::util::now_ms() + 60_000;
        let says = |cwd: &Path, at: i64| others_may_say(cwd, &home, at, &["guardian_approval", "profile"]);
        assert!(!says(&deep, later), "nothing says");
        std::fs::write(repo.join(".codex/config.toml"), "model = \"gpt-6-luna\"\n").unwrap();
        assert!(!says(&deep, later), "it says nothing of the list");
        assert!(says(&deep, 0), "it changed after the terminal UI started");
        std::fs::write(repo.join(".codex/config.toml"), "[features]\nguardian_approval = false\n").unwrap();
        assert!(says(&deep, later));
        // Above a nested repo's root too: project_root_markers can put the project's root there.
        let inside = root.join("outer/northwind");
        std::fs::create_dir_all(inside.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("outer/.codex")).unwrap();
        std::fs::write(root.join("outer/.codex/config.toml"), "profile = \"strict\"\n").unwrap();
        assert!(says(&inside, later));
        // The account's own folder is its user config; another account's is a project's.
        std::fs::create_dir_all(root.join("me/.codex")).unwrap();
        std::fs::write(root.join("me/.codex/config.toml"), "profile = \"strict\"\n").unwrap();
        std::fs::create_dir_all(root.join("me/atlas")).unwrap();
        assert!(!says(&root.join("me/atlas"), later));
        assert!(others_may_say(&root.join("me/atlas"), &root.join("me/.codex-b"), later, &["profile"]));
        // Keys set up in a project's config are its own too.
        std::fs::write(repo.join(".codex/config.toml"), "[tui.keymap.approval]\napprove = \"ctrl-y\"\n").unwrap();
        assert!(others_may_say(&deep, &home, later, &["keymap"]));
    }

    #[test]
    fn an_open_turn_no_process_holds_is_let_go_unless_its_rollout_grew_or_ps_failed() {
        let (a, b, c) = (Path::new("/c/sessions/rollout-a.jsonl"), Path::new("/c/sessions/rollout-b.jsonl"), Path::new("/c/sessions/rollout-c.jsonl"));
        let held: HashMap<OsString, Vec<(u32, i64)>> = [(OsString::from("rollout-b.jsonl"), vec![(1, 0)])].into();
        // c wrote its end since it was read.
        let lens = |p: &Path| Some(if p == c { 350 } else if p == a { 100 } else { 200 });
        assert_eq!(let_go(&[(a, 100), (b, 200), (c, 300)], &held, lens), [OsString::from("rollout-a.jsonl")].into());
        // Gone since it was read: nothing to say.
        assert!(let_go(&[(a, 100)], &held, |_| None).is_empty());
        // A half-written last line that hasn't grown since the last look (a writer killed partway).
        assert_eq!(let_go(&[(c, 350)], &held, lens), [OsString::from("rollout-c.jsonl")].into());
        // A ps that failed lists nothing, which says nothing about who holds what.
        assert_eq!(held_rollouts(&[]), None);
    }

    /// A thread whose turn is over but whose rollout says a command still runs in a background
    /// terminal is looked at too: once no Codex process holds it, its terminals are gone with what
    /// ran them, which may have written no end for them.
    #[test]
    fn a_thread_with_a_terminal_running_is_let_go_once_nothing_holds_it() {
        use crate::procs::{Listed, Listing, PsLine};
        let home = crate::fixtures::scratch("codex-terminal-let-go");
        let path = home.join("rollout-2026-11-12T12-00-00-a.jsonl");
        std::fs::write(&path, "{}\n").unwrap();
        let listed_at = 1_794_000_000_000;
        let left = background::LeftRunning { id: "19957".into(), at: listed_at - 60_000, command: "npm run dev".into(), ended: None };
        let th = ThreadInfo { last_ts: listed_at - 60_000, terminals: background::Terminals { running: vec![left], ..Default::default() }, ..Default::default() };
        let mut reader = Reader::default();
        reader.rollouts.insert(path.clone(), ("codex".into(), Some((th.clone(), 3))));
        let seen = crate::state::SeenState::default();
        let ps = Listing::of(std::sync::Arc::new(Listed { at: listed_at, lines: vec![PsLine { pid: 1, ppid: 0, tty: "??".into(), cpu: None, command: "launchd".into() }] }));
        reader.let_go = reader.let_go_now(&Look { seen: &seen, since: 0, now: listed_at + 5_000, ps });
        assert_eq!(reader.held(&path, &th), Some(false));
        assert!(session::codex_tasks(&th, reader.held(&path, &th), None, listed_at + 5_000).is_empty());
        // Loaded again by a process that started since, it runs none of the earlier one's, as
        // its own `/ps` lists none of them; one that process starts is listed.
        let name = path.file_name().unwrap().to_os_string();
        let reloaded: HashMap<OsString, i64> = [(name.clone(), listed_at + 20_000)].into();
        let again = ThreadInfo { last_ts: listed_at + 30_000, ..th.clone() };
        assert!(session::codex_tasks(&again, Some(true), reloaded.get(&name).copied(), listed_at + 40_000).is_empty());
        let mut later = again.clone();
        later.terminals.running.push(background::LeftRunning { id: "55001".into(), at: listed_at + 30_000, command: "npm test -- --watch".into(), ended: None });
        let shown: Vec<String> = session::codex_tasks(&later, Some(true), reloaded.get(&name).copied(), listed_at + 40_000).into_iter().map(|t| t.id).collect();
        assert_eq!(shown, ["55001"]);
        // Held all along by the process that ran it, it runs.
        assert_eq!(session::codex_tasks(&th, Some(true), Some(listed_at - 3_600_000), listed_at).len(), 1);
        // Taken up after that by a process already running before it started (the app's
        // app-server taking up a thread a terminal UI ran): the look that found it held by none
        // says the terminal wasn't that process's.
        reader.note_holders(std::slice::from_ref(&name), [(name.clone(), vec![(700, listed_at - 3_600_000)])].into(), listed_at + 30_000);
        assert_eq!(reader.terminals_since(&path), Some(listed_at));
        assert!(session::codex_tasks(&th, Some(true), reader.terminals_since(&path), listed_at + 40_000).is_empty());
        let shown: Vec<String> = session::codex_tasks(&later, Some(true), reader.terminals_since(&path), listed_at + 40_000).into_iter().map(|t| t.id).collect();
        assert_eq!(shown, ["55001"]);
        // One with neither an open turn nor a terminal isn't looked at, and stands as held.
        let quiet = ThreadInfo { terminals: background::Terminals::default(), ..th.clone() };
        reader.rollouts.insert(path.clone(), ("codex".into(), Some((quiet.clone(), 3))));
        let ps = Listing::of(std::sync::Arc::new(Listed { at: listed_at, lines: vec![PsLine { pid: 1, ppid: 0, tty: "??".into(), cpu: None, command: "launchd".into() }] }));
        reader.let_go = reader.let_go_now(&Look { seen: &seen, since: 0, now: listed_at + 5_000, ps });
        assert_eq!(reader.held(&path, &quiet), Some(true));
        std::fs::remove_dir_all(home).unwrap();
    }

    /// A look that changes when a thread's terminals can have started from redraws the board,
    /// whatever else it changed: the published board would list a terminal another process's
    /// thread no longer runs until something else moved.
    #[test]
    fn a_look_that_changes_which_terminals_run_redraws_the_board() {
        use crate::harness::Reader as _;
        use crate::procs::{Listed, Listing, PsLine};
        let home = crate::fixtures::scratch("codex-terminal-dirty");
        let path = home.join("rollout-2026-11-12T13-00-00-a.jsonl");
        std::fs::write(&path, "{}\n").unwrap();
        let listed_at = 1_794_000_000_000;
        let left = background::LeftRunning { id: "19957".into(), at: listed_at - 60_000, command: "npm run dev".into(), ended: None };
        let th = ThreadInfo { last_ts: listed_at - 60_000, terminals: background::Terminals { running: vec![left], ..Default::default() }, ..Default::default() };
        let mut reader = Reader::default();
        reader.rollouts.insert(path.clone(), ("codex".into(), Some((th, 3))));
        let seen = crate::state::SeenState::default();
        let account: AccountCfg = serde_json::from_value(serde_json::json!({ "name": "codex", "harness": "codex", "home": home.to_string_lossy() })).unwrap();
        let look = |at: i64| Look { seen: &seen, since: 0, now: at + 5_000, ps: Listing::of(std::sync::Arc::new(Listed { at, lines: vec![PsLine { pid: 1, ppid: 0, tty: "??".into(), cpu: None, command: "launchd".into() }] })) };
        assert!(reader.processes(std::slice::from_ref(&account), &look(listed_at)).dirty, "found held by none, it lists the terminal no more");
        assert_eq!(reader.terminals_since(&path), Some(listed_at));
        // Found so again later, nothing it lists has changed: the board isn't redrawn for it.
        assert!(!reader.processes(std::slice::from_ref(&account), &look(listed_at + 10_000)).dirty);
        assert_eq!(reader.terminals_since(&path), Some(listed_at), "taken up as of the first look");
        std::fs::remove_dir_all(home).unwrap();
    }

    /// A thread handed from one process to another between two looks (its terminal UI quit and
    /// the app's app-server, running since before, took it up) is taken up as of the last look
    /// that saw the one before, though no look found it held by none; one held by the same process
    /// stays as it was.
    #[test]
    fn a_thread_handed_to_an_older_process_between_looks_has_none_of_the_terminals_before() {
        let path = PathBuf::from("/c/sessions/rollout-2026-11-12T14-00-00-a.jsonl");
        let name = path.file_name().unwrap().to_os_string();
        let names = [name.clone()];
        let mut reader = Reader::default();
        // Held by its terminal UI (pid 10, started at 5_000); the app-server (20) started at 1_000.
        reader.note_holders(&names, [(name.clone(), vec![(10, 5_000)])].into(), 10_000);
        assert_eq!(reader.terminals_since(&path), Some(5_000));
        reader.note_holders(&names, [(name.clone(), vec![(10, 5_000)])].into(), 20_000);
        assert_eq!(reader.terminals_since(&path), Some(5_000), "the same holder");
        // Taken up by the app-server at 21_000, which started a terminal at 25_000: the look at
        // 30_000 finds it, as of the look before, the last that saw the terminal UI.
        reader.note_holders(&names, [(name.clone(), vec![(20, 1_000)])].into(), 30_000);
        assert_eq!(reader.terminals_since(&path), Some(20_000));
        let left = |id: &str, at: i64| background::LeftRunning { id: id.into(), at, command: "npm run dev".into(), ended: None };
        let th = ThreadInfo { terminals: background::Terminals { running: vec![left("19957", 8_000), left("55001", 25_000)], ..Default::default() }, ..Default::default() };
        let shown: Vec<String> = session::codex_tasks(&th, Some(true), reader.terminals_since(&path), 40_000).into_iter().map(|t| t.id).collect();
        assert_eq!(shown, ["55001"], "the terminal UI's is gone, the app-server's own runs");
        // The same app-server still holding it later moves nothing on.
        reader.note_holders(&names, [(name.clone(), vec![(20, 1_000)])].into(), 40_000);
        assert_eq!(reader.terminals_since(&path), Some(20_000));
        // A look that leaves a quiet thread out says nothing of when it was last seen: handed on
        // after that, it's as of the last look at it.
        let quiet = PathBuf::from("/c/sessions/rollout-2026-11-12T15-00-00-b.jsonl");
        let x = [quiet.file_name().unwrap().to_os_string()];
        reader.note_holders(&x, [(x[0].clone(), vec![(30, 2_000)])].into(), 10_000);
        reader.note_holders(&[], HashMap::new(), 30_000);
        reader.note_holders(&x, [(x[0].clone(), vec![(40, 3_000)])].into(), 40_000);
        assert_eq!(reader.terminals_since(&quiet), Some(10_000));
        let resumed = ThreadInfo { terminals: background::Terminals { running: vec![left("77001", 25_000)], ..Default::default() }, ..Default::default() };
        assert_eq!(session::codex_tasks(&resumed, Some(true), reader.terminals_since(&quiet), 50_000).len(), 1);
        // Let go of, it's as of the look that finds it so: nothing started one since.
        reader.note_holders(&names, HashMap::new(), 50_000);
        assert_eq!(reader.terminals_since(&path), Some(50_000));
    }

    /// The engine lists the processes off its thread, so a look's listing can be older than the
    /// look. A rollout written after the listing may be a Codex that started since, which the
    /// listing can't show holding it: its turn isn't let go.
    #[test]
    fn a_rollout_written_after_the_processes_were_listed_is_held() {
        use crate::procs::{Listed, Listing, PsLine};
        let home = crate::fixtures::scratch("codex-listed-before");
        let path = home.join("rollout-2026-10-16T12-00-00-a.jsonl");
        std::fs::write(&path, "{}\n").unwrap();
        let listed_at = 1_792_000_000_000;
        let mut reader = Reader::default();
        let th = ThreadInfo { turn_open: true, last_ts: listed_at + 2_000, ..Default::default() };
        reader.rollouts.insert(path.clone(), ("codex".into(), Some((th.clone(), 3))));
        let seen = crate::state::SeenState::default();
        // Something runs, so the listing worked; no Codex among it.
        let ps = Listing::of(std::sync::Arc::new(Listed { at: listed_at, lines: vec![PsLine { pid: 1, ppid: 0, tty: "??".into(), cpu: None, command: "launchd".into() }] }));
        let look = Look { seen: &seen, since: 0, now: listed_at + 5_000, ps };
        reader.let_go = reader.let_go_now(&look);
        assert_eq!(reader.held(&path, &th), Some(true));
        // A later listing still without it lets the same rollout go, now as of a time after its
        // last write: that changes what the board shows, and says so.
        let later = Look { seen: &seen, since: 0, now: listed_at + 15_000, ps: Listing::of(std::sync::Arc::new(Listed { at: listed_at + 10_000, lines: vec![PsLine { pid: 1, ppid: 0, tty: "??".into(), cpu: None, command: "launchd".into() }] })) };
        let next = reader.let_go_now(&later);
        assert_eq!(next.as_ref().map(|(_, gone)| gone), reader.let_go.as_ref().map(|(_, gone)| gone));
        assert!(reader.let_go_differs(&next));
        reader.let_go = next;
        assert_eq!(reader.held(&path, &th), Some(false));
        // The same look again changes nothing.
        let again = reader.let_go_now(&later);
        assert!(!reader.let_go_differs(&again));
    }

    #[test]
    fn forks_a_thread_in_its_accounts_terminal_ui() {
        let a = crate::config::AccountCfg { name: "codex2".into(), harness: "codex".into(), home: "~/.codex2".into(), command: Some("CODEX_HOME=~/.codex2 codex".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let f = fork_of(&a, "01a0e375-1c2d-7e3f-8a9b-0c1d2e3f4a5b");
        assert_eq!(f.input, "CODEX_HOME=~/.codex2 codex -c check_for_update_on_startup=false fork 01a0e375-1c2d-7e3f-8a9b-0c1d2e3f4a5b\n");
        assert_eq!(f.key, None);
        // The terminal it opens is paired with its folder's newest thread, not the one it forked.
        assert_eq!(terminal_args("codex -c check_for_update_on_startup=false fork 01a0e375-1c2d-7e3f-8a9b-0c1d2e3f4a5b"), Some((None, None)));
    }

    /// A Codex review started in a terminal behind your windows sat 66 minutes on a screen of its
    /// own before it made its session (2026-10-14).
    #[test]
    fn its_terminal_ui_opens_without_the_update_offer_and_is_still_known() {
        let a = crate::config::AccountCfg { name: "codex".into(), harness: "codex".into(), home: "~/.codex".into(), command: Some("codex".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        use crate::harness::Adapter;
        let ask = crate::harness::StartAsk { prompt: "Review the branch", session_id: "unused", model: None, effort: None, worktree: false, images_dir: Path::new("/i"), files_dir: Path::new("/f"), tools: None, name: None, env: &[] };
        let start = Codex.start_in_terminal(&a, &ask);
        assert_eq!(start.input, "codex -c check_for_update_on_startup=false -- \"$CODEALONG_PROMPT\"\n");
        let s = Session::new(Harness::Codex, "codex", "01a0e375-1c2d-7e3f-8a9b-0c1d2e3f4a5b");
        let (resume, _) = Codex.resume(&a, &s, &ask).unwrap();
        assert_eq!(resume, "codex -c check_for_update_on_startup=false resume -- 01a0e375-1c2d-7e3f-8a9b-0c1d2e3f4a5b \"$CODEALONG_PROMPT\"\n");
        // A click on one that isn't running types it so too; the command shown and copied for you
        // to run yourself stays plain.
        let s = Session { resume_command: Some("codex resume 01a0e375-1c2d-7e3f-8a9b-0c1d2e3f4a5b".into()), ..s };
        assert_eq!(Codex.resume_typed(&a, &s).as_deref(), Some("codex -c check_for_update_on_startup=false resume 01a0e375-1c2d-7e3f-8a9b-0c1d2e3f4a5b"));
        assert_eq!(Codex.resume_typed(&a, &Session { resume_command: None, ..s.clone() }), None);
        let other = Session { resume_command: Some("claude --resume x".into()), ..Session::new(Harness::Claude, "claude", "x") };
        assert_eq!(crate::harness::adapter(Harness::Claude).resume_typed(&a, &other).as_deref(), Some("claude --resume x"));
        // Its process is still Codex's terminal UI, on the thread it resumed.
        assert_eq!(terminal_args("codex -c check_for_update_on_startup=false Review the branch"), Some((None, None)));
        assert_eq!(terminal_args("codex -c check_for_update_on_startup=false resume 01a0e375-1c2d-7e3f-8a9b-0c1d2e3f4a5b"), Some((Some("01a0e375-1c2d-7e3f-8a9b-0c1d2e3f4a5b".into()), None)));
    }

    /// `-m` and the effort as config.toml's setting, which its terminal UI takes after `resume`
    /// too (0.162.1's `codex resume --help`).
    #[test]
    fn starts_and_resumes_on_the_model_and_effort_asked_for() {
        let a = crate::config::AccountCfg { name: "codex".into(), harness: "codex".into(), home: "~/.codex".into(), command: Some("codex".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        use crate::harness::Adapter;
        let ask = crate::harness::StartAsk { prompt: "Review the branch", session_id: "unused", model: Some("gpt-6-sol"), effort: Some("xhigh"), worktree: false, images_dir: Path::new("/i"), files_dir: Path::new("/f"), tools: None, name: None, env: &[] };
        let start = Codex.start_in_terminal(&a, &ask);
        assert_eq!(start.input, "codex -c check_for_update_on_startup=false -m 'gpt-6-sol' -c 'model_reasoning_effort=\"xhigh\"' -- \"$CODEALONG_PROMPT\"\n");
        let s = Session::new(Harness::Codex, "codex", "01a0e375-1c2d-7e3f-8a9b-0c1d2e3f4a5b");
        let (resume, _) = Codex.resume(&a, &s, &crate::harness::StartAsk { prompt: "", ..ask }).unwrap();
        assert_eq!(resume, "codex -c check_for_update_on_startup=false resume -m 'gpt-6-sol' -c 'model_reasoning_effort=\"xhigh\"' -- 01a0e375-1c2d-7e3f-8a9b-0c1d2e3f4a5b\n");
        // Its process, as `ps` shows it without the quotes, is still Codex's terminal UI, on the
        // thread it resumed.
        assert_eq!(terminal_args("codex -c check_for_update_on_startup=false -m gpt-6-sol -c model_reasoning_effort=\"xhigh\" Review the branch"), Some((None, None)));
        assert_eq!(terminal_args("codex -c check_for_update_on_startup=false resume -m gpt-6-sol -c model_reasoning_effort=\"xhigh\" -- 01a0e375-1c2d-7e3f-8a9b-0c1d2e3f4a5b"), Some((Some("01a0e375-1c2d-7e3f-8a9b-0c1d2e3f4a5b".into()), None)));
        // Persistent mode goes through `-c model_reasoning_effort="persistent"` too.
        let persistent = crate::harness::StartAsk { effort: Some("persistent"), ..ask };
        assert_eq!(Codex.start_in_terminal(&a, &persistent).input, "codex -c check_for_update_on_startup=false -m 'gpt-6-sol' -c 'model_reasoning_effort=\"persistent\"' -- \"$CODEALONG_PROMPT\"\n");
        let (resume_p, _) = Codex.resume(&a, &s, &crate::harness::StartAsk { prompt: "", ..persistent }).unwrap();
        assert_eq!(resume_p, "codex -c check_for_update_on_startup=false resume -m 'gpt-6-sol' -c 'model_reasoning_effort=\"persistent\"' -- 01a0e375-1c2d-7e3f-8a9b-0c1d2e3f4a5b\n");
        // Nothing that could leave the quotes is typed.
        let odd = crate::harness::StartAsk { model: Some("x'; rm -rf ~; '"), effort: Some("high\"; x"), ..ask };
        assert_eq!(Codex.start_in_terminal(&a, &odd).input, "codex -c check_for_update_on_startup=false -- \"$CODEALONG_PROMPT\"\n");
    }

    #[test]
    fn polls_turns_while_the_rollout_stays_open() {
        use crate::harness::Reader as _;
        use crate::model::Status;
        use std::io::Write;

        let home = crate::fixtures::scratch("codex-poll");
        let dir = home.join("sessions/2026/09/24");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rollout-2026-09-24T18-00-00-01a0d54c-7f02-7623-95b3-a3110c0f9672.jsonl");
        let mut file = std::fs::File::create(&path).unwrap();
        writeln!(file, r#"{{"type":"session_meta","payload":{{"id":"thread","cwd":"/codealong-test-missing-repo","thread_source":"user"}}}}"#).unwrap();
        writeln!(file, r#"{{"timestamp":"2026-09-24T18:00:00.000Z","type":"event_msg","payload":{{"type":"task_complete","last_agent_message":"Earlier result"}}}}"#).unwrap();
        let account = AccountCfg { name: "studio".into(), harness: "codex".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let accounts = std::slice::from_ref(&account);
        let seen = crate::state::SeenState::default();
        let now = parse_rfc3339_ms("2026-09-24T18:35:00.000Z").unwrap();
        let look = Look { seen: &seen, since: now - 14 * crate::util::DAY_MS, now, ps: Default::default() };
        // A startup scan has the previous completed turn. No filesystem events follow.
        let mut reader = Reader::default();
        reader.rollouts.insert(path.clone(), ("studio".into(), parse_rollout(&path, 0, None)));
        reader.index.insert("studio".into(), HashMap::new());
        assert_eq!(reader.sessions(&account, &look)[0].status, Status::Unread);

        writeln!(file, r#"{{"timestamp":"2026-09-24T18:34:00.000Z","type":"event_msg","payload":{{"type":"task_started"}}}}"#).unwrap();
        writeln!(file, r#"{{"timestamp":"2026-09-24T18:34:01.000Z","type":"event_msg","payload":{{"type":"user_message","message":"Continue the work"}}}}"#).unwrap();
        let read = reader.poll_rollouts(accounts, &look);
        let session = &reader.sessions(&account, &look)[0];
        assert_eq!(session.status, Status::Working);
        assert!(session.live);
        assert_eq!(session.excerpt.as_deref(), Some("Continue the work"));
        // The board is published again, and the engine gets the new lines to check.
        assert!(read.dirty && !read.added);
        assert_eq!(read.lines.iter().map(|l| l.key.as_str()).collect::<Vec<_>>(), ["codex:studio:thread"]);

        assert!(!reader.poll_rollouts(accounts, &look).dirty, "unchanged files don't need another update");

        // A poll between writes must leave the incomplete line for the next one.
        write!(file, r#"{{"timestamp":"2026-09-24T18:34:59.000Z","type":"event_msg","payload":{{"type":"task_complete","last_agent_message":"Done"}}}}"#).unwrap();
        reader.poll_rollouts(accounts, &look);
        assert_eq!(reader.sessions(&account, &look)[0].status, Status::Working);
        writeln!(file).unwrap();
        reader.poll_rollouts(accounts, &look);
        let session = &reader.sessions(&account, &look)[0];
        assert_eq!(session.status, Status::Unread);
        assert!(!session.live);
        assert_eq!(session.excerpt.as_deref(), Some("Done"));

        drop(file);
        std::fs::remove_file(&path).unwrap();
        reader.poll_rollouts(accounts, &look);
        assert!(reader.sessions(&account, &look).is_empty());

        // Discovery also works without a create event, including files from older day folders.
        std::fs::write(&path, "{\"type\":\"session_meta\",\"payload\":{\"id\":\"new-thread\",\"cwd\":\"/codealong-test-missing-repo\"}}\n{\"timestamp\":\"2026-09-24T18:35:00.000Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"message\":\"Start new work\"}}\n").unwrap();
        std::fs::write(home.join("session_index.jsonl"), "{\"id\":\"new-thread\",\"thread_name\":\"New work\"}\n").unwrap();
        assert!(reader.poll_rollouts(accounts, &look).added, "a thread that's new may need a lane");
        assert_eq!(reader.sessions(&account, &look)[0].title, "New work");

        // Hidden subagent logs stay ignored even if they grow.
        reader.rollouts.insert(path.clone(), ("studio".into(), None));
        let mut hidden = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(hidden, "not a user thread").unwrap();
        assert!(!reader.poll_rollouts(accounts, &look).dirty);
        assert!(reader.sessions(&account, &look).is_empty());
        drop(hidden);
    }

    /// A second Mark as done archives a thread Codex archived with the first, which its app-server
    /// refuses: nothing is asked of it.
    #[test]
    fn archiving_a_thread_codex_has_archived_already_asks_nothing_of_it() {
        use crate::harness::Adapter as _;

        let home = crate::fixtures::scratch("codex-archived-again");
        let id = "01a1654e-b202-7d20-8f43-1e676c07126b";
        std::fs::create_dir_all(home.join("archived_sessions")).unwrap();
        std::fs::write(home.join(format!("archived_sessions/rollout-2026-10-22T13-30-18-{id}.jsonl")), "{\"type\":\"session_meta\",\"payload\":{\"id\":\"x\",\"cwd\":\"/codealong-test-missing-repo\"}}\n").unwrap();
        let account = AccountCfg { name: "studio".into(), harness: "codex".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        assert!(already_archived(&home, id).unwrap());
        assert!(!already_archived(&home, "01a1654e-b202-7d20-8f43-1e676c07126c").unwrap());
        assert!(Codex.archive(&account, id, true).is_ok());
    }

    /// A thread another process has loaded (the Codex app keeps every thread it opened) is refused
    /// to Codealong's app-server, as Codex 0.169 refused one open in the app: it's archived in
    /// Codealong only, saying why. Taking one out of the archive that Codex never archived asks
    /// nothing of Codex; one it keeps compressed is archived all the same.
    #[test]
    fn a_thread_open_elsewhere_is_archived_in_codealong_only() {
        use crate::harness::Adapter as _;

        let held = archived_in_codex(Err(anyhow::anyhow!("Codex: thread 00000000-0000-7000-8000-000000000001 already has an active writer"))).unwrap();
        assert!(held.is_some_and(|why| why.starts_with("Codex still lists it")));
        assert_eq!(archived_in_codex(Ok(())).unwrap(), None);
        assert_eq!(archived_in_codex(Err(anyhow::anyhow!("Codex didn't answer in time."))).unwrap_err().to_string(), "Codex didn't answer in time.");

        let home = crate::fixtures::scratch("codex-archived-here");
        let account = AccountCfg { name: "studio".into(), harness: "codex".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        assert_eq!(Codex.archive(&account, "00000000-0000-7000-8000-000000000001", false).unwrap(), None);
        std::fs::create_dir_all(home.join("archived_sessions")).unwrap();
        std::fs::write(home.join("archived_sessions/rollout-2026-09-30T10-00-00-00000000-0000-7000-8000-000000000002.jsonl.zst"), "").unwrap();
        assert!(already_archived(&home, "00000000-0000-7000-8000-000000000002").unwrap(), "compressed");
        assert!(!already_archived(&home, "00000000-0000-7000-8000-000000000001").unwrap());
        // An archive that can't be read isn't taken for none: Codex is asked, or it's said.
        let unreadable = crate::fixtures::scratch("codex-archive-unreadable");
        std::fs::write(unreadable.join("archived_sessions"), "not a folder").unwrap();
        assert!(already_archived(&unreadable, "00000000-0000-7000-8000-000000000001").is_err());
    }

    /// One archived in Codealong only, as Codex kept it, is archived on the board though its
    /// rollout is where any thread's is, until it's active again, and read however long it's been
    /// quiet, as Codex's archived ones are. One Codex archived and then took out of its archive
    /// (in its app) isn't, though Codealong archived it.
    #[test]
    fn a_thread_archived_in_codealong_only_shows_archived_until_it_does_something() {
        use crate::harness::Reader as _;

        let home = crate::fixtures::scratch("codex-archived-in-codealong");
        let dir = home.join("sessions/2026/11/18");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("rollout-2026-11-18T15-00-00-00000000-0000-7000-8000-000000000001.jsonl"), "{\"type\":\"session_meta\",\"payload\":{\"id\":\"00000000-0000-7000-8000-000000000001\",\"cwd\":\"/codealong-test-missing-repo\",\"thread_source\":\"user\"}}\n{\"timestamp\":\"2026-11-18T23:00:00.000Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n{\"timestamp\":\"2026-11-18T23:05:00.000Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"task_complete\"}}\n").unwrap();
        let account = AccountCfg { name: "studio".into(), harness: "codex".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let accounts = std::slice::from_ref(&account);
        let now = parse_rfc3339_ms("2026-11-19T01:00:00.000Z").unwrap();
        let ended = parse_rfc3339_ms("2026-11-18T23:05:00.000Z").unwrap();
        // Each read is a fresh scan; `since` after the rollout was written makes it an old one.
        let archived = |seen: &crate::state::SeenState, since: i64| {
            let look = Look { seen, since, now, ps: Default::default() };
            let mut reader = Reader::default();
            reader.scan(accounts, &look);
            reader.sessions(&account, &look).into_iter().map(|s| s.archived).collect::<Vec<_>>()
        };
        let recent = now - 14 * crate::util::DAY_MS;
        let quiet = crate::util::now_ms() + crate::util::DAY_MS;
        let key = "codex:studio:00000000-0000-7000-8000-000000000001";
        let mut seen = crate::state::SeenState::default();
        assert_eq!(archived(&seen, recent), [false]);
        // Archived after its rollout was last written, as Mark as done archives it.
        let after = crate::util::now_ms() + 60_000;
        seen.set_archived(key, true, after, true);
        assert_eq!(archived(&seen, recent), [true]);
        assert_eq!(archived(&seen, quiet), [true], "read however long it's been quiet");
        seen.set_archived(key, true, after, false);
        assert_eq!(archived(&seen, recent), [false], "Codex archived it, and took it out again");
        assert!(archived(&seen, quiet).is_empty(), "an old thread Codex has out of its archive isn't read");
        seen.set_archived(key, true, ended - 60_000, true);
        assert_eq!(archived(&seen, recent), [false], "it did something after it was archived");
        assert!(archived(&seen, quiet).is_empty(), "and is any other quiet thread again");
    }

    /// Codex makes a rollout before it writes the session meta that opens it. A look in between
    /// leaves it to be read again, where a whole first line that isn't a thread of yours is noted
    /// and never read again.
    #[test]
    fn a_rollout_without_its_session_meta_yet_is_read_once_it_has_it() {
        use crate::harness::Reader as _;

        let home = crate::fixtures::scratch("codex-early");
        let dir = home.join("sessions/2026/10/22");
        std::fs::create_dir_all(&dir).unwrap();
        let account = AccountCfg { name: "studio".into(), harness: "codex".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let accounts = std::slice::from_ref(&account);
        let seen = crate::state::SeenState::default();
        let now = parse_rfc3339_ms("2026-10-22T20:31:00.000Z").unwrap();
        let look = Look { seen: &seen, since: now - 14 * crate::util::DAY_MS, now, ps: Default::default() };
        let mut reader = Reader::default();
        reader.index.insert("studio".into(), HashMap::new());
        let meta = r#"{"type":"session_meta","payload":{"id":"helper","cwd":"/codealong-test-missing-repo","originator":"codealong"}}"#;

        let path = dir.join("rollout-2026-10-22T13-30-18-01a1654e-b202-7d20-8f43-1e676c07126b.jsonl");
        std::fs::write(&path, "").unwrap();
        let mut read = Applied::default();
        reader.read_rollout("studio", &path, &mut read);
        assert!(!reader.rollouts.contains_key(&path) && !read.dirty, "an empty rollout isn't noted");
        std::fs::write(&path, &meta[..meta.len() / 2]).unwrap();
        reader.poll_rollouts(accounts, &look);
        assert!(!reader.rollouts.contains_key(&path), "nor one halfway through its first line");
        std::fs::write(&path, format!("{meta}\n")).unwrap();
        assert!(reader.poll_rollouts(accounts, &look).added, "it's read once its first line is whole");
        assert!(reader.sessions(&account, &look).is_empty(), "a zero-turn rollout stays off the board until its first turn");
        std::fs::write(&path, format!("{meta}\n{{\"timestamp\":\"2026-10-22T20:30:20.000Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_started\"}}}}\n")).unwrap();
        reader.poll_rollouts(accounts, &look);
        assert_eq!(reader.sessions(&account, &look).iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["helper"]);

        // A startup scan that comes on one as it's made leaves it for the poll too.
        let early = dir.join("rollout-2026-10-22T13-31-00-01a1654e-b202-7d20-8f43-1e676c07126c.jsonl");
        std::fs::write(&early, "").unwrap();
        reader.scan(accounts, &look);
        assert!(!reader.rollouts.contains_key(&early));
        std::fs::write(&early, format!("{}\n{{\"timestamp\":\"2026-10-22T20:31:05.000Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_started\"}}}}\n", meta.replace("\"helper\"", "\"second\""))).unwrap();
        reader.poll_rollouts(accounts, &look);
        assert!(reader.sessions(&account, &look).iter().any(|s| s.id == "second"));

        let guardian = dir.join("rollout-2026-10-22T13-32-00-01a1654e-b202-7d20-8f43-1e676c07126d.jsonl");
        std::fs::write(&guardian, "{\"type\":\"session_meta\",\"payload\":{\"id\":\"guardian\",\"cwd\":\"/codealong-test-missing-repo\",\"source\":{\"subagent\":{\"other\":\"guardian\"}}}}\n").unwrap();
        reader.poll_rollouts(accounts, &look);
        assert!(matches!(reader.rollouts.get(&guardian), Some((_, None))), "a guardian review is noted as never shown");
    }

    /// The queue DB mark must be recorded before `queue::read` runs on a worker so a follow-up
    /// written between the read and folding the scan is still noticed by the next `glance`.
    #[test]
    fn scan_marks_queue_before_reading_so_concurrent_write_is_noticed_by_glance() {
        use crate::harness::Reader as _;

        let home = crate::fixtures::scratch("codex-queue-mark-order");
        let account = AccountCfg { name: "studio".into(), harness: "codex".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let accounts = std::slice::from_ref(&account);
        let seen = crate::state::SeenState::default();
        let now = parse_rfc3339_ms("2026-10-22T20:31:00.000Z").unwrap();
        let look = Look { seen: &seen, since: now - 14 * crate::util::DAY_MS, now, ps: Default::default() };

        // Start with an empty queue DB, then insert a row right after `queue::read` finishes and
        // before `scan_in_hook` folds results.
        queue::queue_at(&home, &[]);
        let mut reader = Reader::default();
        crate::harness::ScanPool::run(2, |pool| {
            reader.scan_in_hook(accounts, &look, pool, |a| {
                queue::queue_at(
                    &a.home_path(),
                    &[("t1", 0, 2_000, r#"{"UserInput":{"content":[{"type":"text","text":"queued mid-scan"}],"client_id":"u1"}}"#)],
                );
            });
        });
        assert!(reader.queues.get("studio").is_some_and(HashMap::is_empty), "initial read saw the empty queue");
        let glanced = reader.glance(accounts, &look);
        assert!(glanced.dirty, "glance must notice the queue write that landed after queue::read");
        let texts: Vec<&str> = reader.queues["studio"]["t1"].iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, vec!["queued mid-scan"]);
    }

    /// A guardian review whose rollout names the thread it reviews for counts for that thread in
    /// the token ledger, read fresh or read again once from a ledger that had it as its own; one
    /// from an older CLI, which names none, stays its own.
    #[test]
    fn a_guardian_reviews_calls_count_for_the_thread_it_reviews_for() {
        let home = crate::fixtures::scratch("codex-guardian-ledger");
        let dir = home.join("sessions/2026/12/12");
        std::fs::create_dir_all(&dir).unwrap();
        let account = AccountCfg { name: "kestrel".into(), harness: "codex".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let accounts = std::slice::from_ref(&account);
        let (thread, older, review, later) = ("01a27000-0000-7000-8000-0000000000a1", "01a27000-0000-7000-8000-0000000000b2", "01a27000-0000-7000-8000-0000000000c3", "01a27000-0000-7000-8000-0000000000d4");
        let meta = |id: &str, then: &str| format!(r#"{{"type":"session_meta","payload":{{"id":"{id}","cwd":"/Users/me/projects/northwind-app",{then}}}}}"#);
        let guardian = r#""source":{"subagent":{"other":"guardian"}},"thread_source":"guardian_review""#;
        let names = format!(r#""parent_thread_id":"{thread}","cli_version":"0.177.3",{guardian}"#);
        let call = |at: &str, n: u64| format!(r#"{{"timestamp":"2026-12-12T21:{at}.000Z","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"total_tokens":{n}}},"last_token_usage":{{"input_tokens":{n},"output_tokens":0}}}}}}}}"#);
        let write = |id: &str, first: String, call: String| std::fs::write(dir.join(format!("rollout-2026-12-12T13-26-00-{id}.jsonl")), format!("{first}\n{call}\n")).unwrap();
        let db = crate::ledger::in_memory();
        let read = || {
            assert!(crate::ledger::catch_up(&db, accounts).failed.is_empty());
            db.prepare("SELECT s.key, sum(c.input), max(c.sub) FROM calls c JOIN sessions s ON s.id = c.session GROUP BY s.key ORDER BY sum(c.input)")
                .unwrap()
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))
                .unwrap()
                .flatten()
                .collect::<Vec<_>>()
        };
        let key = |id: &str| format!("codex:kestrel:{id}");
        write(thread, meta(thread, r#""source":"vscode""#), call("26:10", 5000));
        write(older, meta(older, guardian), call("26:20", 700));
        // A review as a reading from before named no thread had it, its own: its rollout without
        // the thread stands for that reading.
        write(review, meta(review, guardian), call("26:40", 900));
        assert_eq!(read(), [(key(older), 700, 0), (key(review), 900, 0), (key(thread), 5000, 0)]);
        // Read by this reading, once, from its start, as each rollout a ledger from before it
        // read is: the review's calls are its thread's.
        write(review, meta(review, &names), call("26:40", 900));
        db.execute("UPDATE file_cursors SET state = json_remove(state, '$.reading')", []).unwrap();
        assert_eq!(read(), [(key(older), 700, 0), (key(thread), 5900, 1)]);
        // And a review read for the first time goes straight there.
        write(later, meta(later, &names), call("27:00", 300));
        assert_eq!(read(), [(key(older), 700, 0), (key(thread), 6200, 1)]);
    }

    /// What the app holds for a thread until its turn ends is on its session as the queue
    /// changes, whoever queued it, and goes as the app takes it out to send it in.
    #[test]
    fn a_threads_queued_messages_are_on_its_session_while_the_app_holds_them() {
        use crate::harness::Reader as _;
        let home = crate::fixtures::scratch("codex-queued");
        let dir = home.join("sessions/2026/10/17");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rollout-2026-10-17T15-00-00-01a146ca-bab1-7a31-b58d-61410c87a9ad.jsonl");
        std::fs::write(&path, "{\"type\":\"session_meta\",\"payload\":{\"id\":\"thread\",\"cwd\":\"/codealong-test-missing-repo\",\"thread_source\":\"user\"}}\n{\"timestamp\":\"2026-10-17T22:03:55.000Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n").unwrap();
        let account = AccountCfg { name: "studio".into(), harness: "codex".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let accounts = std::slice::from_ref(&account);
        let seen = crate::state::SeenState::default();
        let now = parse_rfc3339_ms("2026-10-17T22:30:00.000Z").unwrap();
        let look = Look { seen: &seen, since: now - 14 * crate::util::DAY_MS, now, ps: Default::default() };
        let mut reader = Reader::default();
        reader.scan(accounts, &look);
        let session = |r: &Reader| r.sessions(&account, &look).into_iter().next().unwrap();
        assert_eq!((session(&reader).queued_at, session(&reader).queued.len()), (None, 0));
        assert!(!reader.glance(accounts, &look).dirty, "no queue, nothing new");

        let at = now - 60_000;
        queue::queue_at(&home, &[("thread", 0, at, r#"{"UserInput":{"content":[{"type":"text","text":"Also the docs\n","text_elements":[]}],"client_id":"u1"}}"#)]);
        assert!(reader.glance(accounts, &look).dirty);
        let s = session(&reader);
        assert_eq!(s.queued_at, Some(at));
        assert_eq!(s.queued, [QueuedMessage::new("u1", at, "Also the docs")]);
        assert!(!reader.glance(accounts, &look).dirty, "an unchanged queue is the same board");

        rusqlite::Connection::open(home.join(queue::DB)).unwrap().execute("DELETE FROM queued_items", []).unwrap();
        assert!(reader.glance(accounts, &look).dirty);
        assert_eq!((session(&reader).queued_at, session(&reader).queued.len()), (None, 0));
    }

    /// A thread deleted from the archive (Delete, `thread/delete`) leaves the board as the reader
    /// reads the archive again (`Msg::Deleted`), though its rollout was read before.
    #[test]
    fn a_thread_deleted_from_the_archive_leaves_the_board() {
        use crate::harness::Reader as _;
        let home = crate::fixtures::scratch("codex-delete");
        let id = "01a0d54c-7f02-7623-95b3-a3110c0f9673";
        let archived = home.join("archived_sessions");
        std::fs::create_dir_all(&archived).unwrap();
        let path = archived.join(format!("rollout-2026-09-01T18-00-00-{id}.jsonl"));
        std::fs::write(&path, format!("{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":\"/codealong-test-missing-repo\",\"thread_source\":\"user\"}}}}\n{{\"timestamp\":\"2026-09-01T18:01:00.000Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_complete\",\"last_agent_message\":\"Finished.\"}}}}\n")).unwrap();
        let account = AccountCfg { name: "studio".into(), harness: "codex".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let accounts = std::slice::from_ref(&account);
        let key = Session::key_for(Harness::Codex, "studio", id);
        let now = crate::util::now_ms();
        let seen = crate::state::SeenState { archived: vec![crate::state::ArchivedSession { key: key.clone(), at: now, only_here: false, done: false }], ..Default::default() };
        let look = Look { seen: &seen, since: 0, now, ps: Default::default() };
        let mut reader = Reader::default();
        reader.scan(accounts, &look);
        reader.archives_changed(accounts, &look);
        assert!(reader.sessions(&account, &look).iter().any(|s| s.key == key && s.archived), "listed, archived");
        std::fs::remove_file(&path).unwrap();
        reader.archives_changed(accounts, &look);
        assert!(reader.sessions(&account, &look).iter().all(|s| s.key != key), "deleted, it's gone");
    }

    /// A thread unarchived from Codealong stays on the board as Codex moves it back under
    /// `sessions`, though it's quiet since before the look and nothing on disk said so yet: a
    /// message sent as it's unarchived goes by the board.
    #[test]
    fn a_thread_taken_out_of_the_archive_stays_on_the_board() {
        use crate::harness::Reader as _;
        let home = crate::fixtures::scratch("codex-unarchive");
        let id = "01a0d54c-7f02-7623-95b3-a3110c0f9672";
        let name = format!("rollout-2026-09-01T18-00-00-{id}.jsonl");
        let archived = home.join("archived_sessions");
        std::fs::create_dir_all(&archived).unwrap();
        std::fs::write(archived.join(&name), format!("{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":\"/codealong-test-missing-repo\",\"thread_source\":\"user\"}}}}\n{{\"timestamp\":\"2026-09-01T18:01:00.000Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_complete\",\"last_agent_message\":\"Finished.\"}}}}\n")).unwrap();
        let account = AccountCfg { name: "studio".into(), harness: "codex".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let accounts = std::slice::from_ref(&account);
        let key = Session::key_for(Harness::Codex, "studio", id);
        let now = crate::util::now_ms();
        let shelved = crate::state::SeenState { archived: vec![crate::state::ArchivedSession { key: key.clone(), at: now, only_here: false, done: false }], ..Default::default() };
        // Every file here is older than the look reads by itself.
        let look = Look { seen: &shelved, since: now + crate::util::DAY_MS, now, ps: Default::default() };
        let mut reader = Reader::default();
        reader.archives_changed(accounts, &look);
        let listed = |r: &Reader, look: &Look| r.sessions(&account, look).iter().map(|s| (s.key.clone(), s.archived)).collect::<Vec<_>>();
        assert_eq!(listed(&reader, &look), [(key.clone(), true)]);

        let back = home.join("sessions/2026/09/01");
        std::fs::create_dir_all(&back).unwrap();
        std::fs::rename(archived.join(&name), back.join(&name)).unwrap();
        let seen = crate::state::SeenState::default();
        let look = Look { seen: &seen, ..look };
        reader.archives_changed(accounts, &look);
        assert_eq!(listed(&reader, &look), [(key, false)]);
    }

    /// A thread archived from Codealong is listed only as archived on the board the engine
    /// publishes as it archives it, though nothing on disk has said yet that its rollout left
    /// `sessions`: a window waits for that board before it stops hiding the session. One Codex
    /// wouldn't archive stays where it is, archived in Codealong only.
    #[test]
    fn a_thread_archived_leaves_the_board_at_once() {
        use crate::harness::Reader as _;
        let home = crate::fixtures::scratch("codex-archive");
        let rollout = |id: &str| format!("{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":\"/codealong-test-missing-repo\",\"thread_source\":\"user\"}}}}\n{{\"timestamp\":\"2026-09-01T18:01:00.000Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_complete\",\"last_agent_message\":\"Finished.\"}}}}\n");
        let (moved, kept) = ("01a0d54c-7f02-7623-95b3-a3110c0f9673", "01a0d54c-7f02-7623-95b3-a3110c0f9674");
        let (live, archived) = (home.join("sessions/2026/09/01"), home.join("archived_sessions"));
        std::fs::create_dir_all(&live).unwrap();
        std::fs::create_dir_all(&archived).unwrap();
        let name = |id: &str| format!("rollout-2026-09-01T18-00-00-{id}.jsonl");
        for id in [moved, kept] {
            std::fs::write(live.join(name(id)), rollout(id)).unwrap();
        }
        let account = AccountCfg { name: "studio".into(), harness: "codex".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let accounts = std::slice::from_ref(&account);
        let key = |id: &str| Session::key_for(Harness::Codex, "studio", id);
        let now = crate::util::now_ms();
        let seen = crate::state::SeenState::default();
        let look = Look { seen: &seen, since: 0, now, ps: Default::default() };
        let mut reader = Reader::default();
        reader.scan(accounts, &look);
        let listed = |r: &Reader, look: &Look| {
            let mut l = r.sessions(&account, look).iter().map(|s| (s.key.clone(), s.archived)).collect::<Vec<_>>();
            l.sort();
            l
        };
        assert_eq!(listed(&reader, &look), [(key(moved), false), (key(kept), false)]);

        // Codex moved one; the other it kept, open elsewhere (`archived_in_codex`).
        std::fs::rename(live.join(name(moved)), archived.join(name(moved))).unwrap();
        let shelved = crate::state::SeenState { archived: vec![crate::state::ArchivedSession { key: key(moved), at: now, only_here: false, done: false }, crate::state::ArchivedSession { key: key(kept), at: now, only_here: true, done: false }], ..Default::default() };
        let look = Look { seen: &shelved, ..look };
        reader.archives_changed(accounts, &look);
        assert_eq!(listed(&reader, &look), [(key(moved), true), (key(kept), true)]);
    }

    #[test]
    fn a_prompt_for_an_app_thread_goes_to_the_app() {
        use crate::harness::Adapter as _;
        let account = AccountCfg { name: "codex".into(), harness: "codex".into(), home: "/h".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let s = Session { surface: crate::model::Surface::App, status: crate::model::Status::Working, live: true, ..Session::new(Harness::Codex, "codex", "abc") };
        assert_eq!(Codex.routes(&account, &s), vec![ipc::InApp.into()]);
    }

    #[test]
    fn reader_usage_tracks_codex_sign_in_state() {
        use crate::harness::Reader as _;
        let home = crate::fixtures::scratch("codex-sign-in-usage");
        let account = AccountCfg { name: "codex2".into(), harness: "codex".into(), home: home.to_string_lossy().into_owned(), command: Some("codex2".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let accounts = std::slice::from_ref(&account);
        let seen = crate::state::SeenState::default();
        let now = crate::util::now_ms();
        let look = Look { seen: &seen, since: now - crate::util::DAY_MS, now, ps: Default::default() };
        let mut reader = Reader::default();
        reader.scan(accounts, &look);

        let u = reader.usage(&account, now).unwrap();
        assert!(u.needs_sign_in);
        assert_eq!(u.error.as_deref(), Some("Not signed in: run `codex2 login` to sign in"));

        std::fs::write(home.join("auth.json"), "{}").unwrap();
        assert!(reader.apply(&account, &[home.join("auth.json")], &look).dirty);
        let u = reader.usage(&account, now).unwrap();
        assert!(!u.needs_sign_in);
        assert!(!reader.glance(accounts, &look).dirty, "steady sign-in is the same board");

        std::fs::remove_file(home.join("auth.json")).unwrap();
        assert!(reader.glance(accounts, &look).dirty);
        assert!(reader.usage(&account, now).unwrap().needs_sign_in);
    }

    #[test]
    fn fork_fallback_names_codex_thread_via_appserver() {
        let dir = crate::store::test_dir("codex-fork-fallback-name");
        let heard = dir.join("heard");
        let ok = r#"echo "{\"id\":$id,\"result\":{}}""#;
        name_fork_with("thr-copy-1", Some("  Qdrant (fork)  "), |id, title| appserver::set_name_through(appserver::stand_in(&heard, ok), id, title));
        let wrote = std::fs::read_to_string(&heard).unwrap();
        assert!(wrote.contains(r#""method":"thread/name/set""#), "{wrote}");
        assert!(wrote.contains(r#""threadId":"thr-copy-1""#) && wrote.contains(r#""name":"Qdrant (fork)""#), "{wrote}");

        // Blank or None names skip calling app-server.
        let mut called = false;
        name_fork_with("thr-copy-1", Some("   "), |_, _| {
            called = true;
            Ok(())
        });
        name_fork_with("thr-copy-1", None, |_, _| {
            called = true;
            Ok(())
        });
        assert!(!called);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
