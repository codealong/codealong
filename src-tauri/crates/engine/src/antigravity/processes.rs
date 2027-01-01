//! The command line's processes: which conversations each `agy` has open (terminal UIs and print
//! runs by their presence locks, external `agy acp` processes by their open `brain/<id>` or
//! `conversations/<id>.db` files) and the logs they keep, whether the hub app's agent runs, and
//! the commands a conversation's turn left running in the background, which `agy` runs in shells
//! under its process.

use std::path::{Path, PathBuf};

use super::{file_name, log_begun, Conversation, Reader, APP_DIR, CLI, CLI_DIR};
use crate::harness::Look;
use crate::procs;
use super::Antigravity;

/// An `agy` process on this Mac.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Process {
    pub pid: u32,
    /// The conversations it has open: from the presence lock it holds (terminal UI / print run),
    /// or from open `brain/<id>` directories / `conversations/<id>.db` files for an external
    /// `agy acp` process (sorted and deduped).
    pub conversations: Vec<String>,
    /// It's the interactive UI in a terminal, rather than a print run or external ACP process.
    pub terminal: bool,
    /// It's an external `agy acp` process (not Codealong's own hosted or side ACP process).
    pub acp: bool,
    /// The logs it has open: its own among them (`own_log`). Empty for ACP processes.
    pub logs: Vec<PathBuf>,
    /// When it began, as the kernel has it: the only time a conversation it opened and never
    /// prompted has, its row's being gorm's zero.
    pub started: Option<i64>,
}

impl Process {
    pub fn holds(&self, id: &str) -> bool {
        self.conversations.iter().any(|c| c == id)
    }

    pub fn primary_conversation(&self) -> Option<&str> {
        self.conversations.first().map(String::as_str)
    }

    pub fn is_print(&self) -> bool {
        !self.terminal && !self.acp
    }
}

/// For a process's command line that's `agy` running a conversation: whether it's the
/// interactive UI rather than a print run. None for its other commands (`models`, `update`…)
/// and for anything else. `ps` joins the arguments with spaces, so a prompt reads as words;
/// only the words before it matter.
pub fn cli_args(command: &str) -> Option<bool> {
    let (program, rest) = crate::util::program_and_rest(command)?;
    let mut words = rest.split_whitespace();
    if crate::util::program_name(program) != CLI {
        return None;
    }
    while let Some(w) = words.next() {
        match w.split('=').next().unwrap_or(w) {
            "-p" | "--print" | "--prompt" | "--input-format" => return Some(false),
            "-i" | "--prompt-interactive" => return Some(true),
            "--add-dir" | "--agent" | "--conversation" | "--effort" | "--json-schema" | "--log-file" | "--mode" | "--model" | "--output-format" | "--print-timeout" | "--project" if !w.contains('=') => {
                words.next();
            }
            _ if w.starts_with('-') => {}
            "acp" | "agent" | "agents" | "changelog" | "help" | "install" | "mcp" | "mic-serve" | "models" | "plugin" | "plugins" | "remote-control" | "update" => return None,
            // A prompt.
            _ => return Some(true),
        }
    }
    Some(true)
}

/// Whether a process's command line is an `agy acp` process that runs conversations directly:
/// either a `--worker` spawned under `--process-per-session` or a single-process `agy acp`
/// without `--process-per-session` (the `--process-per-session` router front holds no
/// conversations of its own).
pub fn acp_args(command: &str) -> bool {
    let Some((program, rest)) = crate::util::program_and_rest(command) else { return false };
    if crate::util::program_name(program) != CLI {
        return false;
    }
    let mut words = rest.split_whitespace();
    let mut is_acp = false;
    while let Some(w) = words.next() {
        match w.split('=').next().unwrap_or(w) {
            "-p" | "--print" | "--prompt" | "--input-format" | "-i" | "--prompt-interactive" => return false,
            "--add-dir" | "--agent" | "--conversation" | "--effort" | "--json-schema" | "--log-file" | "--mode" | "--model" | "--output-format" | "--print-timeout" | "--project" if !w.contains('=') => {
                words.next();
            }
            _ if w.starts_with('-') => {}
            "acp" => {
                is_acp = true;
                break;
            }
            _ => return false,
        }
    }
    if !is_acp {
        return false;
    }
    let mut worker = false;
    let mut per_session = false;
    for w in words {
        match w.split('=').next().unwrap_or(w) {
            "--worker" => worker = true,
            "--process-per-session" => per_session = true,
            _ => {}
        }
    }
    worker || !per_session
}

/// Whether a process's command line is the hub app's agent, which runs the app's conversations.
pub(super) fn is_app_agent(command: &str) -> bool {
    let program = command.split(" --").next().unwrap_or(command);
    program.ends_with("/language_server") && program.contains("Antigravity")
}

/// The conversation a command line process has open: the presence lock among its open files.
pub(super) fn held_conversation(open_files: &[PathBuf]) -> Option<String> {
    open_files.iter().find_map(|p| {
        (p.parent().map(file_name).as_deref() == Some("presence") && p.extension().and_then(|x| x.to_str()) == Some("lock")).then(|| p.file_stem().map(|s| s.to_string_lossy().into_owned())).flatten()
    })
}

/// The conversations an `agy acp` process has open: ACP workers hold no `presence/<id>.lock`,
/// but watch each conversation's `brain/<id>` directory for the worker's lifetime and open
/// `conversations/<id>.db` while active. Requires an Antigravity app-data folder (`antigravity-cli`
/// or `antigravity`) above `brain` / `conversations` so a workspace folder of the same name never
/// matches. Sorted and deduped for stable process comparisons across ticks.
pub(super) fn acp_conversations(open_files: &[PathBuf]) -> Vec<String> {
    let is_app_data = |p: &Path| matches!(file_name(p).as_str(), CLI_DIR | APP_DIR);
    let mut ids = Vec::new();
    for path in open_files {
        for ancestor in path.ancestors() {
            let Some(parent) = ancestor.parent() else { break };
            if file_name(parent) == "brain" && parent.parent().is_some_and(is_app_data) {
                let id = file_name(ancestor);
                if !id.is_empty() && !id.starts_with('.') {
                    ids.push(id);
                }
                break;
            }
        }
        if let Some(parent) = path.parent() {
            if file_name(parent) == "conversations" && parent.parent().is_some_and(is_app_data) {
                let name = file_name(path);
                if let Some(id) = name.strip_suffix(".db").or_else(|| name.strip_suffix(".db-wal")).or_else(|| name.strip_suffix(".db-shm")) {
                    if !id.is_empty() && !id.starts_with('.') {
                        ids.push(id.to_string());
                    }
                }
            }
        }
    }
    ids.sort();
    ids.dedup();
    ids
}

/// The command line's logs a process has open (`log/cli-<time>.log`), from the same list.
pub(super) fn open_logs(open_files: &[PathBuf]) -> Vec<PathBuf> {
    let mut logs: Vec<PathBuf> = open_files.iter().filter(|p| p.parent().map(file_name).as_deref() == Some("log") && log_begun(p).is_some()).cloned().collect();
    logs.sort();
    logs.dedup();
    logs
}

/// The command line's processes, each with the conversations and the logs it has open, and
/// whether the hub app's agent is running. From the list of every process, and each `agy`'s
/// open files as the kernel lists them: an `lsof` for each took half a second at a high load,
/// on the engine's thread. Skips Codealong's own side copies and hosted ACP processes.
pub fn processes(listed: &[procs::PsLine]) -> (Vec<Process>, bool) {
    processes_excluding(listed, |pid| crate::side::runs(pid) || crate::acp::owns_process(pid))
}

pub(super) fn processes_excluding(listed: &[procs::PsLine], skip: impl Fn(u32) -> bool) -> (Vec<Process>, bool) {
    processes_with(listed, skip, |pid| procs::open_files(pid).unwrap_or_default())
}

pub(super) fn processes_with(listed: &[procs::PsLine], skip: impl Fn(u32) -> bool, open_files: impl Fn(u32) -> Vec<PathBuf>) -> (Vec<Process>, bool) {
    let mut app = false;
    let mut found = Vec::new();
    for p in listed {
        app |= is_app_agent(&p.command);
        if let Some(interactive) = cli_args(&p.command) {
            if skip(p.pid) {
                continue;
            }
            // One gone since the list was made, or not yours, has nothing open that's known.
            let files = open_files(p.pid);
            let conversations = held_conversation(&files).into_iter().collect();
            found.push(Process { pid: p.pid, conversations, terminal: interactive && !p.tty.starts_with('?'), acp: false, logs: open_logs(&files), started: procs::proc_start_ms(p.pid) });
        } else if acp_args(&p.command) {
            if skip(p.pid) {
                continue;
            }
            let files = open_files(p.pid);
            let conversations = acp_conversations(&files);
            if !conversations.is_empty() {
                found.push(Process { pid: p.pid, conversations, terminal: false, acp: true, logs: Vec::new(), started: procs::proc_start_ms(p.pid) });
            }
        }
    }
    (found, app)
}

/// A command a conversation's turn left running in the background. `agy` puts a command there
/// once it has run for as long as its call said to wait (`WaitMsBeforeAsync`, 10 seconds as the
/// agent writes it): the call's result says it's a task (`Tool is running as a background task
/// with task id: …`), the agent ends its turn saying it waits, and the command's step runs on
/// (`Conversation::step_under_way`) under the process, in a shell (`zsh -c <command>`) or in the
/// shell's place, until its result comes back as a message that starts the agent again (1.5,
/// 2026-11-24). A command that can never end (one waiting on its input, which nothing gives it)
/// holds the conversation's row "not fully idle" for as long as the process lives: a commit
/// message in double quotes ran `agy acp` from its backquotes, which sat for a day (2026-11-23).
#[derive(Debug, Clone, PartialEq)]
pub struct Background {
    /// The command, as the process table has it (`procs::shell_script`).
    pub command: String,
    /// When its processes were last seen doing something (`procs::LeftRunning`); None until
    /// they've been looked at.
    pub active_at: Option<i64>,
}

/// The command `agy` process `pid` runs for its agent: the newest process under it, as
/// `procs::shell_script` reads it. A process holds nothing else under it while it waits at its
/// box (1.5, 2026-11-24).
fn command_under(listed: &[procs::PsLine], pid: u32) -> Option<String> {
    listed.iter().filter(|p| p.ppid == pid).last().map(|p| procs::shell_script(&p.command)).filter(|c| !c.trim().is_empty())
}

/// When a conversation's turn ended, by its latest step, which the next turn's steps move on:
/// for telling the command one turn left running from the next's.
fn left_at(c: &Conversation) -> i64 {
    c.latest_step_at.unwrap_or(c.last_modified)
}

impl Reader {
    /// Looks at what the commands conversations' turns left running in the background are
    /// doing, once a minute (`procs::LeftRunning`).
    pub(super) fn watch_background(&mut self, look: &Look) {
        if !self.background.due() {
            return;
        }
        let left: Vec<(u32, i64)> = self.conversations.values().flatten().filter_map(|c| self.left_in(c, look).map(|(pid, _)| (pid, left_at(c)))).collect();
        self.background.look(&look.ps, &left, |listed, pids| procs::command_trees(listed, pids, |_| true), look.now, crate::board::BACKGROUND_QUIET_MS);
    }

    /// What `c`'s turn left running in the background, if anything, and when it was last seen
    /// doing something.
    pub(super) fn background_of(&self, c: &Conversation, look: &Look) -> Option<Background> {
        let (pid, command) = self.left_in(c, look)?;
        Some(Background { command, active_at: self.background.active_at(pid, left_at(c)) })
    }

    /// The process that has `c` and the command it runs in the background for it: its turn is
    /// over by its database's word, though a step of it runs on, and a process runs under it.
    /// External ACP processes aren't watched for background commands (matching Codealong's own
    /// `agy acp` sessions).
    fn left_in(&self, c: &Conversation, look: &Look) -> Option<(u32, String)> {
        if !c.cli || !c.turn_ended || !c.step_under_way || c.waiting {
            return None;
        }
        let p = self.processes.iter().find(|p| !p.acp && p.holds(&c.id))?;
        Some((p.pid, command_under(look.ps.all(), p.pid)?))
    }
}

impl crate::harness::Processes for Antigravity {
    /// Commands `agy` runs carry the conversation's ID here (`caller.rs` `hosted_above`).
    fn session_var(&self) -> Option<&'static str> {
        Some("ANTIGRAVITY_CONVERSATION_ID")
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Status;
    use crate::procs::{Listed, Listing, PsLine};

    #[test]
    fn a_turn_that_ended_with_a_command_running_under_agy_left_it_running() {
        let now = 1_800_000_000_000;
        let ended = now - 120_000;
        let account = crate::config::AccountCfg { name: "antigravity".into(), harness: "antigravity".into(), home: "/Users/me/.gemini/antigravity".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        // Past any pid a system gives, so nothing here is asked what files it has open.
        let (agy, other) = (4_200_041, 4_200_050);
        let c = Conversation { id: "c1".into(), cli: true, status: "cascade_run_status_idle".into(), not_fully_idle: true, turn_ended: true, step_under_way: true, latest_step_at: Some(ended), last_modified: ended, last_input: Some(ended - 60_000), ..Default::default() };
        let mut reader = Reader { processes: vec![Process { pid: agy, conversations: vec!["c1".into()], terminal: true, ..Process::default() }], ..Reader::default() };
        reader.conversations.insert("antigravity".into(), vec![c.clone()]);
        let row = |pid: u32, ppid: u32, command: &str| PsLine { pid, ppid, tty: "??".into(), cpu: Some(10), command: command.into() };
        let seen = crate::state::SeenState::default();
        let look_at = |lines: Vec<PsLine>| Look { seen: &seen, since: 0, now, ps: Listing::of(std::sync::Arc::new(Listed { at: now, lines })), keep: None };
        // The newest process under the one that has it, and what its shell runs; nobody else's.
        let shell = vec![row(agy, 1, "agy -i Land the fix"), row(agy + 1, agy, "sleep 600"), row(agy + 2, agy, "/bin/zsh -c npm test && scripts/land.sh"), row(other + 1, other, "zsh -c gh run watch")];
        let look = look_at(shell);
        assert_eq!(reader.background_of(&c, &look), Some(Background { command: "npm test && scripts/land.sh".into(), active_at: None }));
        // A plain command, which the shell runs in its own place.
        let plain = look_at(vec![row(agy, 1, "agy -i Land the fix"), row(agy + 3, agy, "gh run watch 42")]);
        assert_eq!(reader.background_of(&c, &plain).map(|b| b.command), Some("gh run watch 42".into()));
        let s = &reader.sessions(&account, &look)[0];
        assert_eq!((s.status, s.excerpt.as_deref()), (Status::Working, Some("Waiting on `npm test && scripts/land.sh`")));
        // Once looked at, it's watched from when the turn ended.
        reader.watch_background(&look);
        assert_eq!(reader.background_of(&c, &look).and_then(|b| b.active_at), Some(ended));
        // Not while the turn goes on or a step waits on you, for a conversation no process has, nor
        // with nothing under the process that has it.
        assert_eq!(reader.background_of(&Conversation { turn_ended: false, ..c.clone() }, &look), None);
        assert_eq!(reader.background_of(&Conversation { waiting: true, ..c.clone() }, &look), None);
        assert_eq!(reader.background_of(&Conversation { id: "c2".into(), ..c.clone() }, &look), None);
        assert_eq!(reader.background_of(&c, &look_at(vec![row(agy, 1, "agy -i Land the fix")])), None);
    }

    #[test]
    fn recognizes_external_acp_worker_and_single_process_commands() {
        assert!(acp_args("agy acp"));
        assert!(acp_args("/Users/me/.local/bin/agy acp --sandbox"));
        assert!(acp_args("/Users/me/.local/bin/agy acp --worker --gemini_dir=.gemini --app_data_dir=antigravity-cli --sandbox"));
        assert!(acp_args("/Users/me/.local/bin/agy acp --worker --log-file=/tmp/agy-acp.log"));
        // The `--process-per-session` router front holds no conversations of its own.
        assert!(!acp_args("/Users/me/.local/bin/agy acp --process-per-session --sandbox"));
        assert!(!acp_args("agy acp --process-per-session --log-file /tmp/agy-acp.log"));
        // Prompts mentioning `acp` or other subcommands are never ACP processes.
        assert!(!acp_args("agy -i fix agy acp"));
        assert!(!acp_args("agy -p explain acp"));
        assert!(!acp_args("agy explain acp"));
        assert!(!acp_args("agy models"));
        assert!(!acp_args("/usr/bin/magyar acp"));
    }

    #[test]
    fn finds_conversations_held_by_external_acp_processes() {
        let files = [
            "/Users/me/.gemini/antigravity-cli/brain",
            "/Users/me/.gemini/antigravity-cli/brain/.DS_Store",
            "/Users/me/.gemini/antigravity-cli/brain/4cd3f3af-ef7d-48df-be8e-01264d2d5aee",
            "/Users/me/.gemini/antigravity-cli/brain/4cd3f3af-ef7d-48df-be8e-01264d2d5aee/.system_generated",
            "/Users/me/.gemini/antigravity-cli/brain/4cd3f3af-ef7d-48df-be8e-01264d2d5aee/scratch",
            "/Users/me/.gemini/antigravity-cli/conversations",
            "/Users/me/.gemini/antigravity-cli/conversation_summaries.db",
            "/Users/me/.gemini/antigravity-cli/conversations/3e2b4086-b4a2-4988-be7f-a3d142bf546b.db-wal",
            // A workspace directory named `brain` or `conversations` must not match.
            "/Users/me/projects/app/brain/agent.ts",
            "/Users/me/projects/app/conversations/thread.db",
        ]
        .map(PathBuf::from);
        assert_eq!(
            acp_conversations(&files),
            vec!["3e2b4086-b4a2-4988-be7f-a3d142bf546b".to_string(), "4cd3f3af-ef7d-48df-be8e-01264d2d5aee".to_string()]
        );
        assert!(acp_conversations(&[PathBuf::from("/Users/me/.gemini/antigravity-cli/brain")]).is_empty());
    }

    #[test]
    fn tracks_external_acp_processes_skipping_owned_and_front_processes() {
        let row = |pid: u32, ppid: u32, command: &str| PsLine { pid, ppid, tty: "??".into(), cpu: None, command: command.into() };
        let listed = vec![
            // Router front: ignored even though not skipped.
            row(80_482, 96_405, "/Users/me/.local/bin/agy acp --process-per-session --sandbox"),
            // External worker holding a conversation (and an unrelated cli log, which must be ignored).
            row(80_485, 80_482, "/Users/me/.local/bin/agy acp --worker --gemini_dir=.gemini --app_data_dir=antigravity-cli --sandbox"),
            // Codealong's own worker: skipped by `skip`.
            row(20_364, 44_546, "/Users/me/.local/bin/agy acp --worker --gemini_dir=.gemini --app_data_dir=antigravity-cli --log-file=/tmp/agy-acp.log"),
            // Single-process external ACP server holding two conversations.
            row(90_001, 1, "agy acp"),
            // External ACP worker with no open conversation yet: omitted.
            row(90_002, 1, "agy acp --worker"),
        ];
        let files = |pid: u32| match pid {
            80_485 => vec![
                PathBuf::from("/Users/me/.gemini/antigravity-cli/brain/c-ext-1"),
                PathBuf::from("/Users/me/.gemini/antigravity-cli/log/cli-20261221_104456.log"),
            ],
            20_364 => vec![PathBuf::from("/Users/me/.gemini/antigravity-cli/brain/c-own")],
            90_001 => vec![
                PathBuf::from("/Users/me/.gemini/antigravity-cli/brain/c-b"),
                PathBuf::from("/Users/me/.gemini/antigravity-cli/brain/c-a"),
            ],
            _ => Vec::new(),
        };
        let (found, app) = processes_with(&listed, |pid| pid == 20_364, files);
        assert!(!app);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].pid, found[0].acp, found[0].terminal, found[0].logs.is_empty()), (80_485, true, false, true));
        assert_eq!(found[0].conversations, vec!["c-ext-1"]);
        assert_eq!((found[1].pid, found[1].acp, found[1].terminal), (90_001, true, false));
        assert_eq!(found[1].conversations, vec!["c-a", "c-b"]);
    }

    /// End-to-end: a conversation held by an external `agy acp --worker` (no presence lock) shows
    /// as Needs when `conversations/<id>.db` has a `STEP_WAITING` step, returns a read-only
    /// `Pending` with the waiting command, and stays Needs even if another `agy` reconciles its
    /// summary row back to IDLE.
    #[test]
    fn external_acp_waiting_step_shows_as_read_only_pending() {
        use crate::antigravity::{STEP_DONE, STEP_USER_INPUT, STEP_WAITING, SUMMARIES};
        use crate::harness::{Approvals as _, Ctx};
        use rusqlite::Connection;

        let root = crate::fixtures::scratch("agy-external-acp-approval");
        let dir = root.join(CLI_DIR);
        let logs = dir.join("brain/c-ext/.system_generated/logs");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::create_dir_all(dir.join("conversations")).unwrap();
        let transcript = [
            r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","created_at":"2026-12-21T18:51:07Z","content":"<USER_REQUEST>\nInspect agent thread tools\n</USER_REQUEST>"}"#,
            r#"{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-21T18:51:07Z","tool_calls":[{"name":"run_command","args":{"CommandLine":"find apps/app/src -iname '*agent*'"}},{"name":"run_command","args":{"CommandLine":"find apps/server/src -iname '*agent*'"}}]}"#,
            r#"{"step_index":3,"source":"MODEL","type":"GENERIC","status":"DONE","created_at":"2026-12-21T18:51:12Z","content":"Command exited with code 0\nCommand output:\nok"}"#,
        ]
        .join("\n")
            + "\n";
        std::fs::write(logs.join("transcript_full.jsonl"), transcript).unwrap();
        let summaries = Connection::open(dir.join(SUMMARIES)).unwrap();
        summaries
            .execute_batch(
                "CREATE TABLE conversation_summaries (conversation_id TEXT, title TEXT, preview TEXT, step_count INTEGER, last_modified_time TEXT, workspace_uris TEXT, status TEXT, source TEXT, parent_conversation_id TEXT, nesting_depth INTEGER, not_fully_idle INTEGER, killed INTEGER, last_user_input_time TEXT, app_data_dir TEXT);
                 INSERT INTO conversation_summaries VALUES ('c-ext', 'Agent Thread Tools Layout', 'Agent Thread Tools Layout', 5, '2026-12-21 18:51:13+00:00', '[\"file:///Users/me/projects/app\"]', 'CASCADE_RUN_STATUS_RUNNING', '', '', 0, 1, 0, '2026-12-21 18:51:07+00:00', 'antigravity-cli');",
            )
            .unwrap();
        let steps = Connection::open(dir.join("conversations/c-ext.db")).unwrap();
        steps
            .execute_batch("CREATE TABLE steps (idx INTEGER PRIMARY KEY, step_type INTEGER NOT NULL DEFAULT 0, status INTEGER NOT NULL DEFAULT 0);")
            .unwrap();
        steps.execute("INSERT INTO steps VALUES (0, ?1, ?2)", [STEP_USER_INPUT, STEP_DONE]).unwrap();
        steps.execute("INSERT INTO steps VALUES (2, 15, ?1)", [STEP_DONE]).unwrap();
        steps.execute("INSERT INTO steps VALUES (3, 132, ?1)", [STEP_DONE]).unwrap();
        steps.execute("INSERT INTO steps VALUES (4, 132, ?1)", [STEP_WAITING]).unwrap();

        let account = crate::config::AccountCfg { name: "antigravity".into(), harness: "antigravity".into(), home: root.join(APP_DIR).to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let seen = crate::state::SeenState::default();
        let now = crate::util::parse_rfc3339_ms("2026-12-21T18:52:00Z").unwrap();
        let look = Look { seen: &seen, since: 0, now, ps: Default::default(), keep: None };
        let mut reader = Reader {
            processes: vec![Process { pid: 80_485, conversations: vec!["c-ext".into()], terminal: false, acp: true, logs: Vec::new(), started: None }],
            looked_at: Some(std::time::Instant::now()),
            ..Reader::default()
        };
        reader.reread(&account, &look);
        let sessions = reader.sessions(&account, &look);
        assert_eq!(sessions.len(), 1);
        let s = &sessions[0];
        assert_eq!((s.status, s.live, s.pid), (Status::Needs, true, None));
        assert_eq!(s.excerpt.as_deref(), Some("Run command · `find apps/server/src -iname '*agent*'`"));
        assert_eq!(s.open_target, "s|antigravity:antigravity:c-ext|resume");

        let ctx = Ctx::of(&account);
        let pending = Antigravity.pending(&ctx, s).expect("pending approval");
        assert_eq!(pending.id, "4");
        assert_eq!(pending.label, "Run command · `find apps/server/src -iname '*agent*'`");
        assert_eq!(pending.input.as_deref(), Some("find apps/server/src -iname '*agent*'"));
        assert_eq!(pending.cannot.as_deref(), Some("Antigravity is running in another app; answer it there."));
        assert!(Antigravity.answer(&ctx, s, "4", crate::harness::Answer::Allow).unwrap_err().to_string().contains("answer it there"));

        // Another `agy` reconciling the summary row back to IDLE leaves the session in Needs.
        summaries.execute("UPDATE conversation_summaries SET status = 'CASCADE_RUN_STATUS_IDLE', not_fully_idle = 0", []).unwrap();
        reader.reread(&account, &look);
        let s = &reader.sessions(&account, &look)[0];
        assert_eq!((s.status, s.live), (Status::Needs, true));
    }
}
