//! What Claude Code knows of removing a worktree, for Codealong's own removal (cleanup.rs): the
//! repo's `WorktreeRemove` hooks, run as Claude Code runs them, and the background jobs whose
//! records name the worktree, which `claude rm <job>` drops once it's gone. Checked on 2.1.296
//! (2026-10-12) in a scratch repo; see .claude/rules/claude-asks.md. And the jobs that have
//! finished, worktree or none, which the same command drops days later (job_sweep.rs); see
//! .claude/rules/claude-code.md.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

use crate::cleanup::{AccountCommand, Hook};
use crate::config::AccountCfg;
use crate::job_sweep::Finished;
use crate::procs;
use crate::util::mtime_ms;

/// How long a hook that names no `timeout` of its own runs before it's stopped, as Claude Code
/// gives a command hook.
const HOOK_TIMEOUT: Duration = Duration::from_secs(60);

/// The settings files of a project whose hooks Claude Code runs, in the project's folder.
const SETTINGS: [&str; 2] = [".claude/settings.json", ".claude/settings.local.json"];

/// The `WorktreeCreate` hooks a repo's main checkout declares, each run in it as Claude Code runs
/// one when creating a worktree: through a shell, with `CLAUDE_PROJECT_DIR` set to the checkout
/// and the event on stdin.
pub fn create_hooks(main: &Path, name: &str) -> Vec<Hook> {
    let input = json!({ "hook_event_name": "WorktreeCreate", "name": name, "cwd": main }).to_string();
    hooks_for(main, "/hooks/WorktreeCreate", input)
}

/// The `WorktreeRemove` hooks a repo's main checkout declares, each run in it as Claude Code runs
/// one as it removes a worktree its `WorktreeCreate` hook made: through a shell, with
/// `CLAUDE_PROJECT_DIR` set to the checkout and the event on stdin. Both settings files count, and
/// `disableAllHooks` in either turns them all off. Only `command` hooks run outside Claude Code.
pub fn remove_hooks(main: &Path, worktree: &Path) -> Vec<Hook> {
    let input = json!({ "hook_event_name": "WorktreeRemove", "worktree_path": worktree, "cwd": main }).to_string();
    hooks_for(main, "/hooks/WorktreeRemove", input)
}

fn hooks_for(main: &Path, pointer: &str, input: String) -> Vec<Hook> {
    let settings: Vec<Value> = SETTINGS.iter().filter_map(|f| std::fs::read(main.join(f)).ok()).filter_map(|b| serde_json::from_slice(&b).ok()).collect();
    if settings.iter().any(|s| s.get("disableAllHooks").and_then(Value::as_bool) == Some(true)) {
        return Vec::new();
    }
    settings
        .iter()
        .flat_map(|s| s.pointer(pointer).and_then(Value::as_array).cloned().unwrap_or_default())
        .flat_map(|group| group.get("hooks").and_then(Value::as_array).cloned().unwrap_or_default())
        .filter(|h| h.get("type").and_then(Value::as_str).unwrap_or("command") == "command")
        .filter_map(|h| {
            let command = h.get("command").and_then(Value::as_str).filter(|c| !c.trim().is_empty())?.to_string();
            let timeout = h.get("timeout").and_then(Value::as_f64).filter(|t| *t > 0.0).map_or(HOOK_TIMEOUT, Duration::from_secs_f64);
            let env = vec![("CLAUDE_PROJECT_DIR".to_string(), main.to_string_lossy().into_owned())];
            Some(Hook { command, cwd: main.to_path_buf(), env, input: input.clone(), timeout })
        })
        .collect()
}

/// The background jobs whose records (`<home>/jobs/<job>/state.json`, kept after a job ends)
/// say they made or hold the worktree at `path` (`worktreePath`), by their short ids.
pub fn jobs_in(home: &Path, path: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(home.join("jobs")) else { return Vec::new() };
    let real = dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut jobs: Vec<String> = entries
        .flatten()
        .filter(|e| {
            let Ok(bytes) = std::fs::read(e.path().join("state.json")) else { return false };
            let Some(held) = worktree_of(&bytes) else { return false };
            held == path || dunce::canonicalize(&held).is_ok_and(|h| h == real)
        })
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|job| is_job_id(job))
        .collect();
    jobs.sort();
    jobs
}

/// What a job's record says of one that isn't at work. One `blocked` waits on you, for an answer
/// that a session archived won't get. Any other word, `working` or one Codealong doesn't know,
/// leaves the job alone.
const FINISHED: [&str; 4] = ["done", "stopped", "failed", "blocked"];

/// Why a `blocked` job stays while its account's background service isn't running: `claude rm`
/// refuses it at once then ("the background service may be restarting"), every time, and drops it
/// while the service runs. The other finished ones go either way (2.1.358, 2026-12-27). The service
/// runs only while it has a job or a client, so a refusal a day could go on finding it stopped.
const NEEDS_SERVICE: &str = "it ended waiting on you, and Claude Code drops such a job only while its account's background service runs";

/// The account's background jobs that aren't at work, by their records. A `done` job's process
/// waits an hour for its next message before the service retires it, so the record alone doesn't
/// say nothing runs it (`running`).
pub fn finished_jobs(account: &AccountCfg) -> Vec<Finished> {
    let home = account.home_path();
    let own = std::env::var_os("CLAUDE_JOB_DIR").map(PathBuf::from);
    // Where the service's socket is on Windows isn't known, so there it's asked whatever it says.
    let service = crate::os::is_windows() || super::daemon::daemon_socket(&home).is_some();
    finished_in(account, &running(&home), own.as_deref(), service)
}

/// `finished_jobs`, with `running` what says a process runs a job, its id or its session's, `own`
/// the folder of the job this process runs in, and `service` whether the account's background
/// service runs.
fn finished_in(account: &AccountCfg, running: &HashSet<String>, own: Option<&Path>, service: bool) -> Vec<Finished> {
    let Ok(entries) = std::fs::read_dir(account.home_path().join("jobs")) else { return Vec::new() };
    let real = |p: &Path| dunce::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let own = own.map(real);
    entries
        .flatten()
        .filter_map(|e| {
            let job = e.file_name().to_string_lossy().into_owned();
            let record = e.path().join("state.json");
            let v: Value = serde_json::from_slice(&std::fs::read(&record).ok()?).ok()?;
            let says = |key: &str| v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty());
            let state = says("state")?;
            if !is_job_id(&job) || !FINISHED.contains(&state) {
                return None;
            }
            let (folder, session) = (real(&e.path()), says("sessionId")?.to_string());
            Some(Finished {
                changed: mtime_ms(&record)?,
                worktree: says("worktreePath").map(PathBuf::from),
                running: running.contains(&job) || running.contains(&session) || own.as_ref() == Some(&folder),
                held: (state == "blocked" && !service).then(|| NEEDS_SERVICE.to_string()),
                forget: forget(account, &job),
                job,
                folder,
                session,
            })
        })
        .collect()
}

/// The jobs of the account at `home` that a process runs, by their ids and their sessions': the
/// live registry's, and the service's own roster's, so that one that doesn't read leaves the other.
fn running(home: &Path) -> HashSet<String> {
    let mut out: HashSet<String> = super::read_registry(home).into_iter().flat_map(|r| [r.job_id, Some(r.session_id)]).flatten().collect();
    let roster: Value = std::fs::read(home.join("daemon/roster.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let workers = roster.get("workers").and_then(Value::as_object).into_iter().flatten();
    let alive = |w: &Value| w.get("pid").and_then(Value::as_u64).and_then(|pid| u32::try_from(pid).ok()).is_some_and(procs::pid_alive);
    out.extend(workers.filter(|(_, w)| alive(w)).map(|(job, _)| job.clone()));
    out
}

/// `claude rm <job>` on `account`, whose service has to be the one asked (`account_command`).
pub fn forget(account: &AccountCfg, job: &str) -> AccountCommand {
    super::account_command(account, &format!("rm {job}"))
}

/// The worktree a job's record says it holds.
fn worktree_of(bytes: &[u8]) -> Option<PathBuf> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    v.get("worktreePath").and_then(Value::as_str).filter(|p| !p.is_empty()).map(PathBuf::from)
}

/// A job's short id as Claude Code makes them, safe to put in a command line unquoted.
fn is_job_id(job: &str) -> bool {
    !job.is_empty() && job.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codealong-teardown-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".claude")).unwrap();
        dunce::canonicalize(&dir).unwrap()
    }

    fn account(home: &Path, command: Option<String>) -> AccountCfg {
        AccountCfg { name: "claude".into(), harness: "claude".into(), home: home.to_string_lossy().into_owned(), command, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    #[test]
    fn reads_a_repos_worktree_remove_hooks_as_claude_code_runs_them() {
        let main = scratch("hooks");
        let wt = main.join(".claude/worktrees/brave-otter");
        assert!(remove_hooks(&main, &wt).is_empty());
        std::fs::write(
            main.join(".claude/settings.json"),
            r#"{"hooks":{"WorktreeCreate":[{"hooks":[{"type":"command","command":"make-it"}]}],"WorktreeRemove":[{"hooks":[{"type":"command","command":"\"$CLAUDE_PROJECT_DIR\"/scripts/remove.sh","timeout":120},{"type":"prompt","prompt":"say bye"}]}]}}"#,
        )
        .unwrap();
        std::fs::write(main.join(".claude/settings.local.json"), r#"{"hooks":{"WorktreeRemove":[{"matcher":"","hooks":[{"command":"echo local"}]}]}}"#).unwrap();
        let hooks = remove_hooks(&main, &wt);
        let commands: Vec<(&str, u64)> = hooks.iter().map(|h| (h.command.as_str(), h.timeout.as_secs())).collect();
        assert_eq!(commands, [("\"$CLAUDE_PROJECT_DIR\"/scripts/remove.sh", 120), ("echo local", 60)]);
        let h = &hooks[0];
        assert_eq!(h.cwd, main);
        assert_eq!(h.env, [("CLAUDE_PROJECT_DIR".to_string(), main.to_string_lossy().into_owned())]);
        let input: Value = serde_json::from_str(&h.input).unwrap();
        assert_eq!(input, json!({ "hook_event_name": "WorktreeRemove", "worktree_path": wt, "cwd": main }));
        // Turned off in either file, none run.
        std::fs::write(main.join(".claude/settings.local.json"), r#"{"disableAllHooks":true}"#).unwrap();
        assert!(remove_hooks(&main, &wt).is_empty());
        let _ = std::fs::remove_dir_all(&main);
    }

    /// Run from a session of one account, as an agent's `codealong worktree remove` is when no
    /// server answers, `claude rm` still reaches the account whose job it is. In a process of its
    /// own, started as that session's shell would.
    #[test]
    fn a_job_is_removed_on_its_own_account_whatever_session_asks() {
        let Some(home) = std::env::var_os("CODEALONG_TEST_HOME").map(PathBuf::from) else {
            let home = scratch("forget");
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["claude::teardown::tests::a_job_is_removed_on_its_own_account_whatever_session_asks", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .env("CLAUDE_CONFIG_DIR", home.join(".claude-kestrel"))
                .env_remove("XDG_CONFIG_HOME")
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), home, "never the real home folder");
        // Stands in for `claude`: says which account's folder it was told, and what to do.
        let claude = format!("{} {}", crate::util::sh_quote(&procs::posix_tool("sh")), crate::util::sh_quote(&home.join("claude.sh").to_string_lossy()));
        std::fs::write(home.join("claude.sh"), "printf '%s: %s' \"${CLAUDE_CONFIG_DIR-none}\" \"$*\"\n").unwrap();
        // A shell that finds no startup file of yours may offer to write one.
        std::fs::write(home.join(".zshrc"), "").unwrap();
        let on = |folder: &str| {
            forget(&account(&home.join(folder), Some(claude.clone())), "1df9ebbd").run(Duration::from_secs(30))
        };
        assert_eq!(on(".claude"), Ok("none: rm 1df9ebbd".into()));
        assert_eq!(on(".claude-atlas"), Ok(format!("{}: rm 1df9ebbd", home.join(".claude-atlas").display())));
        std::fs::write(home.join("ran"), "").unwrap();
    }

    /// A job that isn't at work is told by its record, and one whose process still waits for its
    /// next message, or that this process runs in, is said to run.
    #[test]
    fn lists_the_jobs_that_have_finished() {
        let home = scratch("finished");
        let record = |id: &str, state: Value| {
            std::fs::create_dir_all(home.join("jobs").join(id)).unwrap();
            std::fs::write(home.join("jobs").join(id).join("state.json"), state.to_string()).unwrap();
        };
        record("1df9ebbd", json!({ "state": "done", "tempo": "idle", "sessionId": "s1", "cwd": "/Users/me/projects/northwind-app" }));
        record("0e342c51", json!({ "state": "blocked", "tempo": "blocked", "sessionId": "s2", "worktreePath": "/Users/me/projects/atlas/.claude/worktrees/brave-otter" }));
        record("2b1c0d9e", json!({ "state": "stopped", "sessionId": "s3" }));
        record("3c2d1e0f", json!({ "state": "failed", "sessionId": "s4" }));
        // At work, a word of a later version's, no word at all, no session, no record: left alone.
        record("4d3e2f1a", json!({ "state": "working", "tempo": "active", "sessionId": "s5" }));
        record("5e4f3a2b", json!({ "state": "parked", "sessionId": "s6" }));
        record("6f5a4b3c", json!({ "sessionId": "s7" }));
        record("7a6b5c4d", json!({ "state": "done" }));
        std::fs::create_dir_all(home.join("jobs/8b7c6d5e/tmp")).unwrap();
        std::fs::write(home.join("jobs/pins.json"), "[]").unwrap();
        // The roster names a job by its id with its worker's process: this one's is alive.
        std::fs::create_dir_all(home.join("daemon")).unwrap();
        std::fs::write(home.join("daemon/roster.json"), json!({ "workers": { "1df9ebbd": { "pid": std::process::id() }, "2b1c0d9e": { "pid": 0x7fff_fff0 } } }).to_string()).unwrap();
        assert_eq!(running(&home), HashSet::from(["1df9ebbd".to_string()]));

        let account = account(&home, None);
        let listed_with = |running: &[&str], own: Option<&Path>, service: bool| {
            let mut jobs = finished_in(&account, &running.iter().map(|s| s.to_string()).collect(), own, service);
            jobs.sort_by(|a, b| a.session.cmp(&b.session));
            jobs
        };
        let listed = |running: &[&str], own: Option<&Path>| listed_with(running, own, true);
        let jobs = listed(&["1df9ebbd"], Some(&home.join("jobs/3c2d1e0f")));
        let seen: Vec<(&str, &str, bool)> = jobs.iter().map(|j| (j.job.as_str(), j.session.as_str(), j.running)).collect();
        assert_eq!(seen, [("1df9ebbd", "s1", true), ("0e342c51", "s2", false), ("2b1c0d9e", "s3", false), ("3c2d1e0f", "s4", true)]);
        assert!(listed(&["s3"], None)[2].running, "known by its session too");
        assert_eq!(jobs[0].folder, home.join("jobs/1df9ebbd"));
        assert_eq!(Some(jobs[0].changed), mtime_ms(&home.join("jobs/1df9ebbd/state.json")));
        assert_eq!((jobs[0].worktree.as_deref(), jobs[1].worktree.as_deref()), (None, Some(Path::new("/Users/me/projects/atlas/.claude/worktrees/brave-otter"))));
        assert_eq!(jobs[0].forget.command, "claude rm 1df9ebbd");
        // `claude rm` refuses a blocked one, and only that, while the service isn't running.
        let held = |service: bool| -> Vec<String> { listed_with(&[], None, service).into_iter().filter(|j| j.held.is_some()).map(|j| j.session).collect() };
        assert_eq!((held(true), held(false)), (vec![], vec!["s2".to_string()]));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn finds_the_jobs_that_held_a_worktree() {
        let home = scratch("jobs");
        let wt = home.join("repo/.claude/worktrees/brave-otter");
        std::fs::create_dir_all(&wt).unwrap();
        let job = |id: &str, state: &str| {
            std::fs::create_dir_all(home.join("jobs").join(id)).unwrap();
            std::fs::write(home.join("jobs").join(id).join("state.json"), state).unwrap();
        };
        job("1df9ebbd", &json!({ "sessionId": "s1", "worktreePath": wt, "worktreeBranch": "worktree-brave-otter" }).to_string());
        job("0e342c51", &json!({ "sessionId": "s2", "worktreePath": home.join("repo/.claude/worktrees/other") }).to_string());
        job("0b82f9df", r#"{"sessionId":"s3","cwd":"/r"}"#);
        job("bad id", &json!({ "worktreePath": wt }).to_string());
        assert_eq!(jobs_in(&home, &wt), ["1df9ebbd"]);
        assert!(jobs_in(&home.join("nowhere"), &wt).is_empty());
        let _ = std::fs::remove_dir_all(&home);
    }
}
