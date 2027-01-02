//! Claude Code's live sessions: the registry (`<home>/sessions/<pid>.json`), and what the
//! account's background service says of its jobs (`<home>/daemon/roster.json`,
//! `<home>/jobs/<job>/state.json`), and which it retired by itself (`<home>/daemon.log`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Deserialize;
use serde_json::Value;

use crate::model::Session;
use crate::procs;
use crate::util::{mtime_ms, parse_rfc3339_ms, read_tail};

/// What a session that says it's `waiting` waits on (`waitingFor`): its permission prompt.
pub const PERMISSION_PROMPT: &str = "permission prompt";
/// Or its questions (`AskUserQuestion`).
pub const INPUT_NEEDED: &str = "input needed";
/// Or a command's dialog: `/exit`'s about its worktree, `/model`'s "Switch model?", `/config`…
/// (2.1.322), which say nothing more of which one is up.
pub const DIALOG_OPEN: &str = "dialog open";

/// A process's entry in the registry, `<home>/sessions/<pid>.json`: what a running Claude Code
/// says of itself. Everything that reads one reads it as this (`registry_of`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RegistryEntry {
    pub pid: u32,
    pub session_id: String,
    pub cwd: String,
    /// `busy`, `idle`, `shell`, `waiting`, `blocked`…
    pub status: String,
    /// What a `waiting` session waits on (`PERMISSION_PROMPT`, `INPUT_NEEDED`).
    pub waiting_for: Option<String>,
    pub kind: Option<String>,
    /// Set on a background job (`kind: "bg"`): what `claude attach` takes.
    pub job_id: Option<String>,
    /// Set on a window whose conversation moved to that background job: until you go back to
    /// it, the window shows Claude Code's list of agents and runs no session.
    pub parked_job: Option<String>,
    /// A background session the account's service started ahead of time, so the next
    /// background start takes it over at once. It has no conversation until then, and loses
    /// the mark when its first turn starts.
    pub spare: bool,
    pub entrypoint: Option<String>,
    pub name: Option<String>,
    pub name_source: Option<String>,
    pub started_at: Option<i64>,
    pub status_updated_at: Option<i64>,
    /// For a background job that goes on from another session's conversation (a fork, or a
    /// window's `/background`), that session's id, from the service's roster.
    pub resumes: Option<String>,
    /// For a background job, the arguments it was started with, from the service's roster
    /// (`launched_with`): its process is a spare's (`claude bg-spare`), whose command line says
    /// nothing of them, so they're what says which modes it offers (mode.rs `cycled_modes`).
    pub launched_with: Option<Vec<String>>,
    /// For a background job waiting on the questions it asks, the first of them, from its record
    /// (`job_questions`), which has them whether or not its transcript or the plugin's hook does.
    pub asks: Option<String>,
    /// The socket it listens on for other sessions' messages, and the protocol it speaks there.
    pub messaging_socket: Option<String>,
    pub peer_protocol: Option<u64>,
    /// The Claude app's own id for a session it runs (`local_…`), which names the app's record
    /// of it.
    pub host_session: Option<String>,
    /// Its Remote Control session (`bridgeSessionId`, `session_…`), while it has one: the Claude
    /// app and claude.ai/code show it by that and send it what you type there. Only in the
    /// shape the app's links take (`remote_control_id`).
    pub remote_control: Option<String>,
}

impl RegistryEntry {
    /// Whether the session has a prompt of this kind up (`requires_action`): it says it waits,
    /// and on that.
    pub fn waits_on(&self, what: &str) -> bool {
        self.status == "waiting" && self.waiting_for.as_deref() == Some(what)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRegistry {
    pid: u32,
    session_id: Option<String>,
    cwd: Option<String>,
    status: Option<String>,
    kind: Option<String>,
    job_id: Option<String>,
    parked_job_id: Option<String>,
    #[serde(default)]
    spare: bool,
    entrypoint: Option<String>,
    name: Option<String>,
    name_source: Option<String>,
    started_at: Option<i64>,
    status_updated_at: Option<i64>,
    // Read as they come: one of these in a shape Codealong doesn't know mustn't cost the
    // board the session.
    waiting_for: Option<Value>,
    messaging_socket_path: Option<Value>,
    peer_protocol: Option<Value>,
    host_session_id: Option<Value>,
    bridge_session_id: Option<Value>,
}

pub fn parse_registry(text: &str) -> Option<RegistryEntry> {
    let raw: RawRegistry = serde_json::from_str(text).ok()?;
    let text_of = |v: Option<Value>| v.as_ref().and_then(Value::as_str).map(String::from);
    Some(RegistryEntry {
        pid: raw.pid,
        session_id: raw.session_id?,
        cwd: raw.cwd?,
        status: raw.status.unwrap_or_else(|| "idle".into()),
        waiting_for: text_of(raw.waiting_for),
        kind: raw.kind,
        job_id: raw.job_id,
        parked_job: raw.parked_job_id,
        spare: raw.spare,
        entrypoint: raw.entrypoint,
        name: raw.name,
        name_source: raw.name_source,
        started_at: raw.started_at,
        status_updated_at: raw.status_updated_at,
        resumes: None,
        launched_with: None,
        asks: None,
        messaging_socket: text_of(raw.messaging_socket_path),
        peer_protocol: raw.peer_protocol.as_ref().and_then(Value::as_u64),
        host_session: text_of(raw.host_session_id),
        remote_control: text_of(raw.bridge_session_id).filter(|id| remote_control_id(id)),
    })
}

/// Whether `id` is a Remote Control session's id as the Claude app's `claude://code/<id>` takes
/// one (2.42304's `^(cse|session)_[A-Za-z0-9_-]+$`): it goes into a link, so nothing else does.
fn remote_control_id(id: &str) -> bool {
    let rest = id.strip_prefix("session_").or_else(|| id.strip_prefix("cse_"));
    rest.is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
}

/// The entry of the process `pid`, whatever it says of itself: a window whose conversation
/// moved away, a spare and a side conversation's copy have one too, and only `read_registry`
/// leaves them out.
pub fn registry_of(home: &Path, pid: u32) -> Option<RegistryEntry> {
    match entry_of(home, pid) {
        Entry::Is(r) => Some(r),
        Entry::Gone | Entry::Unread => None,
    }
}

/// What the registry says of the process `pid` now.
pub enum Entry {
    Is(RegistryEntry),
    /// Its file isn't there: the process ended.
    Gone,
    /// Its file is there but didn't read whole, which says nothing of the process: one caught
    /// halfway through a write, or a reader short of open files.
    Unread,
}

/// `registry_of`, telling an entry that's gone from one that didn't read.
pub fn entry_of(home: &Path, pid: u32) -> Entry {
    match std::fs::read_to_string(home.join("sessions").join(format!("{pid}.json"))) {
        Ok(text) => parse_registry(&text).map_or(Entry::Unread, Entry::Is),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Entry::Gone,
        Err(_) => Entry::Unread,
    }
}

/// A live session's entry, while its process is still that session's.
pub fn session_entry(home: &Path, session: &Session) -> Option<RegistryEntry> {
    registry_of(home, session.pid?).filter(|r| r.session_id == session.id)
}

/// The conversation a background job goes on from, from the service's roster
/// (`<home>/daemon/roster.json`): `workers.<job>.dispatch.launch` says `mode: "resume"` and
/// names the session, by its id (`claude --bg --resume <id>`, with `--fork-session` for a copy)
/// or by its transcript's path (`/background`). None for a job that started afresh, and for
/// one that goes on as the session itself.
pub fn resumed_from(roster: &Value, job: &str) -> Option<String> {
    let worker = roster.get("workers")?.get(job)?;
    let launch = worker.pointer("/dispatch/launch")?;
    if launch.get("mode")?.as_str()? != "resume" {
        return None;
    }
    let from = Path::new(launch.get("sessionId")?.as_str()?).file_stem()?.to_str()?.to_string();
    let own = worker.get("sessionId").and_then(Value::as_str);
    (!from.is_empty() && own != Some(from.as_str())).then_some(from)
}

/// The arguments a background job was started with, from the service's roster, each whole, up
/// to the `--` its prompt comes after: `workers.<job>.dispatch.launch.args` for one started
/// afresh (`--session-id <id>`, then what `claude --bg` was given besides `--bg`), `flagArgs` for
/// one the service resumed (`mode: "resume"`, its options without the resume's own: `--model
/// opus -- <prompt>`, 2.1.325). None for a job the roster doesn't give them for.
pub fn launched_with(roster: &Value, job: &str) -> Option<Vec<String>> {
    let launch = roster.get("workers")?.get(job)?.pointer("/dispatch/launch")?;
    let args = launch.get("args").or_else(|| launch.get("flagArgs"))?.as_array()?;
    Some(args.iter().filter_map(Value::as_str).take_while(|a| *a != "--").map(String::from).collect())
}

/// A record newer than this may not name what it forked from yet, so it's read again.
const JOB_SETTLES_MS: i64 = 60_000;

/// What background jobs were forked from, from their records (`<home>/jobs/<job>/state.json`):
/// `forkParentSessionId` names the session whose conversation a job copied, for `/fork`,
/// `/background` and `claude --bg --resume <id> --fork-session`. A record names it as the job
/// starts and never changes it, and the records stay after a job ends, so each is read once.
#[derive(Default, Debug)]
pub struct Forks {
    /// Job folders read, so they aren't read again.
    read: HashSet<String>,
    /// By the job's session id, the one it was forked from.
    parents: HashMap<String, String>,
}

impl Forks {
    /// Reads the records of jobs not read yet. Returns whether it learned of a fork.
    pub fn refresh(&mut self, home: &Path, now: i64) -> bool {
        let Ok(entries) = std::fs::read_dir(home.join("jobs")) else { return false };
        let mut changed = false;
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if self.read.contains(&name) {
                continue;
            }
            let path = e.path().join("state.json");
            let Ok(bytes) = std::fs::read(&path) else { continue };
            let Some((id, parent)) = parse_job_state(&bytes) else { continue };
            match parent {
                Some(parent) => {
                    self.parents.insert(id, parent);
                    changed = true;
                }
                None if now - mtime_ms(&path).unwrap_or(0) < JOB_SETTLES_MS => continue,
                None => {}
            }
            self.read.insert(name);
        }
        changed
    }

    /// The session a job's session was forked from.
    pub fn parent_of(&self, id: &str) -> Option<&str> {
        self.parents.get(id).map(String::as_str)
    }
}

/// How much of the end of the service's log is read the first time. It grows by a few KB a day
/// (576 KB in five months on one Mac), and only a stop of the last day is carried on from.
const LOG_TAIL: u64 = 1024 * 1024;

/// The background jobs an account's service retired by itself for sitting idle, and that haven't
/// run since, from its log. Only the log tells one from a job you ended (2.1.358, 2026-12-30):
/// stopping a job whose `state.json` says `failed` or `done` leaves that as it was, as retiring
/// it does. The log has a retirement as
/// `bg retire <job>: idle-prompt, idle 61m`, before the process ends, then `bg settled <job>
/// (done)`; `claude stop` is `bg settled <job> (killed)` alone, and `/stop` `bg settled <job>
/// (done)` alone. All 622 retirements in five months of one account's log read so, and none of its
/// 659 kills came after one.
#[derive(Default, Debug)]
pub struct Retired {
    /// How far the log has been read.
    read: u64,
    /// By job, when it was retired, and when its process had ended, once the log says so.
    jobs: HashMap<String, (i64, Option<i64>)>,
}

impl Retired {
    /// Reads what the log says since it was last read. Returns whether that changed which jobs
    /// are retired.
    pub fn refresh(&mut self, home: &Path) -> bool {
        let log = home.join("daemon.log");
        let Ok(len) = std::fs::metadata(&log).map(|m| m.len()) else { return false };
        if len == self.read {
            return false;
        }
        let before = self.jobs.clone();
        // Read for the first time, or begun anew, its earlier lines in `daemon.log.1`.
        if self.read == 0 || len < self.read {
            self.read_from(&home.join("daemon.log.1"), None);
            self.read = self.read_from(&log, None).unwrap_or(0);
        } else if let Some(end) = self.read_from(&log, Some(self.read)) {
            self.read = end;
        }
        self.jobs != before
    }

    /// Takes in the whole lines of `log` after `from`, or of its last `LOG_TAIL`, and says how far
    /// that goes.
    fn read_from(&mut self, log: &Path, from: Option<u64>) -> Option<u64> {
        let from = from.or_else(|| Some(std::fs::metadata(log).ok()?.len().saturating_sub(LOG_TAIL)))?;
        let tail = read_tail(log, from).ok()?;
        String::from_utf8_lossy(&tail.bytes).lines().for_each(|l| self.line(l));
        Some(tail.end)
    }

    fn line(&mut self, line: &str) {
        let Some((at, said)) = line.strip_prefix('[').and_then(|l| l.split_once("] [bg] bg ")) else { return };
        let Some(at) = parse_rfc3339_ms(at) else { return };
        let mut words = said.split_whitespace();
        let (Some(what), Some(job)) = (words.next(), words.next().map(|j| j.trim_end_matches(':'))) else { return };
        if !is_job_id(job) {
            return;
        }
        match (what, words.next()) {
            ("retire", _) => {
                self.jobs.insert(job.to_string(), (at, None));
            }
            ("settled", Some("(done)")) if self.jobs.get(job).is_some_and(|(_, ended)| ended.is_none()) => {
                self.jobs.entry(job.to_string()).and_modify(|(_, ended)| *ended = Some(at));
            }
            // Started again (`claimed-spare`, `spawned`), or ended another way.
            _ => {
                self.jobs.remove(job);
            }
        }
    }

    /// Whether the service retired the job of the session `id` after its turn stopped at
    /// `stopped`, and the job is as that left it: its record is there (`claude rm` deletes it),
    /// and nothing has written to its `transcript` since its process ended, as a terminal it's
    /// resumed in does whether or not you type there. The job's own process writes its last lines
    /// before the log says it ended.
    pub fn since(&self, home: &Path, id: &str, stopped: i64, transcript: &Path) -> bool {
        let Some((job, &(at, ended))) = id.get(..8).and_then(|job| self.jobs.get_key_value(job)) else { return false };
        let record = || std::fs::read(home.join("jobs").join(job).join("state.json")).ok().and_then(|b| parse_job_state(&b));
        at >= stopped && ended.is_none_or(|ended| mtime_ms(transcript).is_some_and(|m| m <= ended)) && record().is_some_and(|(session, _)| session == id)
    }
}

/// The session whose background job's own folder `path` is in, by its ID: `<home>/jobs/<job>/`,
/// where the job's agent keeps its temporary files (`CLAUDE_JOB_DIR`), named for its session by
/// the job's record. Known by the folder's shape rather than the accounts' homes, so it needs no
/// settings; a job's record names its session as it starts and never changes it, so each is read
/// once.
pub fn job_folder_owner(path: &Path) -> Option<String> {
    static KNOWN: Mutex<Option<HashMap<PathBuf, String>>> = Mutex::new(None);
    let folder = job_folder(path)?;
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let known = known.get_or_insert_with(HashMap::new);
    if let Some(id) = known.get(&folder) {
        return Some(id.clone());
    }
    let (id, _) = parse_job_state(&std::fs::read(folder.join("state.json")).ok()?)?;
    known.insert(folder, id.clone());
    Some(id)
}

/// The background job's own folder `path` is in, by its shape alone, there or not.
fn job_folder(path: &Path) -> Option<PathBuf> {
    // Asked of every session's folder as the board is composed: most have no jobs folder. Its
    // components say for sure below, whichever separator the path has.
    if !path.to_string_lossy().contains("jobs") {
        return None;
    }
    let parts: Vec<_> = path.components().collect();
    let at = parts.windows(2).position(|w| w[0].as_os_str() == "jobs" && is_job_id(&w[1].as_os_str().to_string_lossy()))?;
    Some(parts[..at + 2].iter().collect())
}

/// Whether `path` is in the own folder of the background job that runs the session `id`: by the
/// job's record, or once `claude rm` has deleted that with the folder, by the job's ID, which the
/// session's starts with (so in all 367 records on one Mac, 2027-01-02).
pub fn in_job_folder(path: &Path, id: &str) -> bool {
    match job_folder_owner(path) {
        Some(owner) => owner == id,
        None => job_folder(path).and_then(|f| Some(id.starts_with(f.file_name()?.to_str()?))).unwrap_or(false),
    }
}

/// A background job's ID, as Claude Code names its folder: the first eight hex digits of the
/// session it started with.
fn is_job_id(name: &str) -> bool {
    name.len() == 8 && name.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

/// The questions a background job waits on you to answer, from its record, as the service's
/// list of agents shows them: while a job's prompt is up its record says `tempo: "blocked"`, and
/// for an `AskUserQuestion` it has `block: {questions: [{question, options: [{label,
/// description}]}]}`, each question's header and whether it takes several left out (2.1.303's
/// code, and a Haiku job's record, 2026-10-19). It's written whether or not the plugin's hook has
/// the questions, and while the transcript doesn't have the call yet: an Opus 5.5 session holds
/// the message a question comes in back until it's answered (`.claude/rules/claude-asks.md`).
/// None when the job isn't waiting on questions.
pub fn job_questions(home: &Path, job: &str) -> Option<Value> {
    if !is_job_id(job) {
        return None;
    }
    let state: Value = serde_json::from_slice(&std::fs::read(home.join("jobs").join(job).join("state.json")).ok()?).ok()?;
    if state.get("tempo").and_then(Value::as_str) != Some("blocked") {
        return None;
    }
    let block = state.get("block")?;
    block.get("questions")?.as_array().filter(|qs| !qs.is_empty())?;
    Some(block.clone())
}

/// A job's session and the session it was forked from, from its record.
pub fn parse_job_state(bytes: &[u8]) -> Option<(String, Option<String>)> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Raw {
        session_id: Option<String>,
        fork_parent_session_id: Option<String>,
    }
    let raw: Raw = serde_json::from_slice(bytes).ok()?;
    let id = raw.session_id.filter(|id| !id.is_empty())?;
    let parent = raw.fork_parent_session_id.filter(|p| !p.is_empty() && p != &id);
    Some((id, parent))
}

/// Live sessions for one account. Entries whose process is gone, or whose pid now belongs
/// to a newer process, are dropped, and so are windows whose conversation moved to the
/// background: the job it moved to runs it now (`board::claude_moves`). So are spares, which
/// Claude Code's own lookups skip too: nothing has happened in one yet. And so are the copies
/// side conversations run (side.rs): a headless fork that keeps no record still lists itself
/// here while it runs (`kind` interactive, `entrypoint` sdk-cli), and it's no session; nor is
/// the run that lists an account's built-in skills (claude/builtin.rs), known by its folder.
pub fn read_registry(home: &Path) -> Vec<RegistryEntry> {
    let Ok(entries) = std::fs::read_dir(home.join("sessions")) else { return vec![] };
    let mut out = Vec::new();
    // Read once, and only when there's a job to look up.
    let mut roster: Option<Value> = None;
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let Some(mut entry) = parse_registry(&text) else { continue };
        if entry.parked_job.is_some() || entry.spare || !procs::pid_alive(entry.pid) || crate::side::runs(entry.pid) || super::builtin::runs_in(&entry.cwd) {
            continue;
        }
        if let (Some(proc_start), Some(started)) = (procs::proc_start_ms(entry.pid), entry.started_at) {
            if proc_start > started + 60_000 {
                continue;
            }
        }
        if let Some(job) = entry.job_id.as_deref() {
            let roster = roster.get_or_insert_with(|| std::fs::read(home.join("daemon/roster.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null));
            entry.resumes = resumed_from(roster, job);
            entry.launched_with = launched_with(roster, job);
            if entry.waits_on(INPUT_NEEDED) {
                entry.asks = job_questions(home, job).and_then(|b| b.pointer("/questions/0/question")?.as_str().map(str::trim).filter(|q| !q.is_empty()).map(String::from));
            }
        }
        out.push(entry);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_registry_entries() {
        let e = parse_registry(r#"{"pid":22303,"sessionId":"9f62","cwd":"/x","status":"busy","kind":"interactive","entrypoint":"cli","name":"spark-app4-4b","nameSource":"derived","startedAt":1,"statusUpdatedAt":2}"#).unwrap();
        assert_eq!(e.status, "busy");
        assert_eq!(e.name.as_deref(), Some("spark-app4-4b"));
        assert_eq!(e.parked_job, None);
        assert!(!e.spare);
        assert_eq!(e.remote_control, None);
        assert!(parse_registry(r#"{"pid":1}"#).is_none());
    }

    /// Remote Control's session, which the Claude app opens a running session by, only in the
    /// shape its links take, since it goes into one.
    #[test]
    fn reads_its_remote_control_session() {
        let with = |id: &str| parse_registry(&format!(r#"{{"pid":2,"sessionId":"9f62","cwd":"/x","bridgeSessionId":{id}}}"#)).unwrap().remote_control;
        assert_eq!(with(r#""session_014qjYYnNbycKT9F3gWV""#).as_deref(), Some("session_014qjYYnNbycKT9F3gWV"));
        assert_eq!(with(r#""cse_01ab-c_d""#).as_deref(), Some("cse_01ab-c_d"));
        for odd in [r#""session_""#, r#""session_a/../b""#, r#""local_abc""#, r#""session_a?x=1""#, "null", "7"] {
            assert_eq!(with(odd), None, "{odd}");
        }
    }

    #[test]
    fn reads_the_conversation_a_background_job_goes_on_from() {
        let roster = serde_json::json!({"workers": {
            "37620e2b": {"sessionId": "37620e2b-35d0-47b2-8e04-9a55468b75fe", "dispatch": {"launch": {"mode": "resume", "sessionId": "3628c9e6-0309-4a30-aed9-3e68d0e66b7e", "fork": true}}},
            "5a1b2c3d": {"sessionId": "5a1b2c3d-0000-4000-8000-000000000000", "dispatch": {"source": "slash", "launch": {"mode": "resume", "fork": true, "sessionId": "/Users/me/.claude/projects/-r-x/9f62aa00-0000-4000-8000-000000000000.jsonl"}}},
            "77777777": {"sessionId": "77777777-0000-4000-8000-000000000000", "dispatch": {"launch": {"mode": "resume", "sessionId": "77777777-0000-4000-8000-000000000000"}}},
            "d3d3cd21": {"sessionId": "d3d3cd21-0478-4ac5-a902-a215a327e140", "dispatch": {"launch": {"mode": "prompt"}}}
        }});
        // A fork names the session it copies; a window's /background, its transcript.
        assert_eq!(resumed_from(&roster, "37620e2b").as_deref(), Some("3628c9e6-0309-4a30-aed9-3e68d0e66b7e"));
        assert_eq!(resumed_from(&roster, "5a1b2c3d").as_deref(), Some("9f62aa00-0000-4000-8000-000000000000"));
        // Going on as the session itself, started afresh, or not in the roster.
        assert_eq!(resumed_from(&roster, "77777777"), None);
        assert_eq!(resumed_from(&roster, "d3d3cd21"), None);
        assert_eq!(resumed_from(&roster, "00000000"), None);
    }

    /// What a job's mode list reads in place of its spare's command line: the roster's arguments
    /// up to its prompt (2.1.325's roster, a Haiku job started with `--bg --model haiku --`).
    #[test]
    fn a_jobs_launch_arguments_come_from_the_roster_without_its_prompt() {
        let roster = serde_json::json!({"workers": {
            "4f5bdab8": {"dispatch": {"source": "shell", "launch": {"mode": "prompt", "args": ["--session-id", "4f5bdab8-7858-40ea-b6b6-842aad5cc9d5", "--model", "haiku", "--dangerously-skip-permissions", "--", "--permission-mode plan, it said"]}}},
            "3615f788": {"dispatch": {"source": "fleet", "launch": {"mode": "resume", "sessionId": "3615f788-0000-4000-8000-000000000000", "fork": false, "flagArgs": ["--model", "opus", "--allow-dangerously-skip-permissions", "--", "Lets merge this"]}}},
            "8563dfe9": {"dispatch": {"source": "spare", "launch": {"mode": "resume", "sessionId": "8563dfe9-0000-4000-8000-000000000000"}}},
            "c0237a91": {"dispatch": {"source": "shell", "launch": {"mode": "prompt", "args": ["--session-id", "c0237a91-208f-42ce-982c-e7482f8c1859", "--add-dir", "/Users/me/Library/Application Support/Codealong/images", "Why --permission-mode plan here?"]}}}
        }});
        let args = |job: &str| launched_with(&roster, job);
        assert_eq!(args("4f5bdab8"), Some(["--session-id", "4f5bdab8-7858-40ea-b6b6-842aad5cc9d5", "--model", "haiku", "--dangerously-skip-permissions"].map(String::from).to_vec()));
        // Resumed by the service: its options are the resume's.
        assert_eq!(args("3615f788"), Some(["--model", "opus", "--allow-dangerously-skip-permissions"].map(String::from).to_vec()));
        // A path and a prompt given without `--` stay whole.
        assert_eq!(args("c0237a91").map(|a| a[3..].to_vec()), Some(["/Users/me/Library/Application Support/Codealong/images", "Why --permission-mode plan here?"].map(String::from).to_vec()));
        // None in its launch, and not in the roster.
        assert_eq!(args("8563dfe9"), None);
        assert_eq!(args("00000000"), None);
    }

    #[test]
    fn reads_what_each_job_was_forked_from_once() {
        let home = crate::fixtures::scratch("job-forks");
        let job = |name: &str, state: &str| {
            std::fs::create_dir_all(home.join("jobs").join(name)).unwrap();
            std::fs::write(home.join("jobs").join(name).join("state.json"), state).unwrap();
        };
        job("fdfea444", r#"{"state":"done","sessionId":"fdfea444-5c75","forkSessionId":"fdfea444-5c75","forkParentSessionId":"b887d77f-c07e","intent":"x"}"#);
        job("f905c97d", r#"{"state":"stopped","sessionId":"f905c97d-d6fc","intent":""}"#);
        job("starting", r#"{"state":"starting"}"#);
        std::fs::write(home.join("jobs").join("pins.json"), "{}").unwrap();
        let later = crate::util::now_ms() + JOB_SETTLES_MS + 1;
        let mut forks = Forks::default();
        assert!(forks.refresh(&home, later));
        assert_eq!(forks.parent_of("fdfea444-5c75"), Some("b887d77f-c07e"));
        assert_eq!(forks.parent_of("f905c97d-d6fc"), None);
        assert_eq!(forks.parent_of("b887d77f-c07e"), None);
        // Read once: a record that changes afterwards isn't read again.
        job("fdfea444", r#"{"sessionId":"fdfea444-5c75","forkParentSessionId":"someone-else"}"#);
        assert!(!forks.refresh(&home, later));
        assert_eq!(forks.parent_of("fdfea444-5c75"), Some("b887d77f-c07e"));
        // One without a session yet, or just written without a parent, is read again later.
        job("starting", r#"{"sessionId":"aaaa","forkParentSessionId":"bbbb"}"#);
        job("fresh", r#"{"sessionId":"cccc"}"#);
        assert!(forks.refresh(&home, crate::util::now_ms()));
        assert_eq!(forks.parent_of("aaaa"), Some("bbbb"));
        job("fresh", r#"{"sessionId":"cccc","forkParentSessionId":"dddd"}"#);
        assert!(forks.refresh(&home, crate::util::now_ms()));
        assert_eq!(forks.parent_of("cccc"), Some("dddd"));
    }

    /// The lines the service wrote as jobs were retired, stopped with `claude stop`, stopped with
    /// `/stop` in the job and started again (2.1.358, 2026-12-30), their ids made up.
    #[test]
    fn only_a_job_its_service_retired_is_open_where_it_stopped() {
        let home = crate::fixtures::scratch("job-retired");
        let (job, id) = ("1a2b3c4d", "1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d");
        std::fs::create_dir_all(home.join("jobs").join(job)).unwrap();
        let record = home.join("jobs").join(job).join("state.json");
        std::fs::write(&record, serde_json::json!({ "state": "blocked", "tempo": "blocked", "sessionId": id }).to_string()).unwrap();
        let at = |time: &str| parse_rfc3339_ms(&format!("2026-12-30T{time}Z")).unwrap();
        let transcript = home.join("said.jsonl");
        std::fs::write(&transcript, "{}\n").unwrap();
        let written = |time: &str| {
            let when = std::time::UNIX_EPOCH + std::time::Duration::from_millis(at(time) as u64);
            std::fs::File::options().write(true).open(&transcript).unwrap().set_modified(when).unwrap();
        };
        written("12:47:12.300");
        let line = |time: &str, said: &str| format!("[2026-12-30T{time}Z] [bg] bg {said}\n");
        let started = line("11:40:00.000", "claimed-spare 1a2b3c4d (shell)");
        let retired = line("12:47:12.000", "retire 1a2b3c4d: idle-prompt, idle 61m");
        let ended = line("12:47:12.500", "settled 1a2b3c4d (done)");
        let stopped = at("11:46:00.000");
        // What a log says of the job whose turn stopped at `stopped`, read in one go.
        let open = |log: &[&str]| {
            std::fs::write(home.join("daemon.log"), log.concat()).unwrap();
            let mut jobs = Retired::default();
            jobs.refresh(&home);
            jobs.since(&home, id, stopped, &transcript)
        };
        assert!(open(&[&started, &retired]), "being retired, its process about to leave the registry");
        assert!(open(&[&started, &retired, &ended]));
        assert!(!open(&[&started]), "nothing says why it isn't running: the Mac restarted, say");
        assert!(!open(&[&started, &line("12:47:12.500", "settled 1a2b3c4d (killed)")]), "`claude stop`");
        assert!(!open(&[&started, &ended]), "`/stop` in the job");
        assert!(!open(&[&started, &retired, &ended, &line("13:00:00.000", "claimed-spare 1a2b3c4d (fleet)"), &line("13:05:00.000", "settled 1a2b3c4d (killed)")]), "resumed since, then stopped");
        assert!(!open(&[&started, &line("12:47:12.000", "retire 5e6f7a8b: settled, idle 8h"), &line("12:47:12.500", "settled 5e6f7a8b (done)")]), "another job's");

        // Retired after an earlier turn, then resumed in a terminal, which the log says nothing of,
        // where the turn that stopped ran: closing that was you.
        std::fs::write(home.join("daemon.log"), [&*started, &retired, &ended].concat()).unwrap();
        let mut jobs = Retired::default();
        assert!(jobs.refresh(&home));
        assert!(!jobs.since(&home, id, at("14:00:00.000"), &transcript));
        // Opened in a terminal since, and closed there without a word.
        written("13:10:00.000");
        assert!(!jobs.since(&home, id, stopped, &transcript));
        written("12:47:12.300");
        assert!(jobs.since(&home, id, stopped, &transcript));
        // Removed (`claude rm`), its record goes.
        std::fs::remove_file(&record).unwrap();
        assert!(!jobs.since(&home, id, stopped, &transcript));
    }

    /// The log is read on from where it was read to, as it grows and once it's begun anew.
    #[test]
    fn the_services_log_is_read_as_it_grows_and_begins_anew() {
        let home = crate::fixtures::scratch("job-log");
        let log = home.join("daemon.log");
        let line = |job: &str, said: &str| format!("[2026-12-30T12:47:12.000Z] [bg] bg {said} {job}\n");
        let mut jobs = Retired::default();
        assert!(!jobs.refresh(&home), "no log: the account never ran a job");
        std::fs::write(home.join("daemon.log.1"), line("0a0a0a0a:", "retire")).unwrap();
        std::fs::write(&log, format!("[2026-12-30T11:00:00.000Z] [supervisor] workers=0\n{}", line("1b1b1b1b:", "retire"))).unwrap();
        assert!(jobs.refresh(&home));
        let known = |jobs: &Retired| {
            let mut known: Vec<String> = jobs.jobs.keys().cloned().collect();
            known.sort();
            known
        };
        assert_eq!(known(&jobs), ["0a0a0a0a", "1b1b1b1b"], "with what it said before it was begun anew");
        assert!(!jobs.refresh(&home), "nothing new");
        let append = |text: &str| std::io::Write::write_all(&mut std::fs::OpenOptions::new().append(true).open(&log).unwrap(), text.as_bytes()).unwrap();
        // A line still being written is taken once it's whole.
        let (half, rest) = ("[2026-12-30T12:50:00.000Z] [bg] bg retire 2c2c", "2c2c: settled, idle 8h\n");
        append(half);
        assert!(!jobs.refresh(&home));
        append(rest);
        assert!(jobs.refresh(&home));
        append(&line("1b1b1b1b", "claimed-spare"));
        assert!(jobs.refresh(&home));
        assert_eq!(known(&jobs), ["0a0a0a0a", "2c2c2c2c"]);
        std::fs::rename(&log, home.join("daemon.log.1")).unwrap();
        std::fs::write(&log, line("3d3d3d3d:", "retire")).unwrap();
        assert!(jobs.refresh(&home));
        assert_eq!(known(&jobs), ["0a0a0a0a", "2c2c2c2c", "3d3d3d3d"]);
    }

    /// A background job's agent ran test chats in tmux in its own folder, which nothing tied to
    /// it (2026-10-14).
    #[test]
    fn a_folder_in_a_jobs_own_is_its_sessions() {
        let home = crate::fixtures::scratch("job-folders");
        let job = home.join("jobs").join("54a9a7a0");
        std::fs::create_dir_all(job.join("tmp/efftest")).unwrap();
        std::fs::write(job.join("state.json"), r#"{"state":"running","sessionId":"54a9a7a0-b633-489f-bc58-c57360fb877f"}"#).unwrap();
        assert_eq!(job_folder_owner(&job.join("tmp/efftest")).as_deref(), Some("54a9a7a0-b633-489f-bc58-c57360fb877f"));
        assert_eq!(job_folder_owner(&job).as_deref(), Some("54a9a7a0-b633-489f-bc58-c57360fb877f"));
        // Not a job's folder: the jobs folder itself, a name that isn't a job's, or no record.
        assert_eq!(job_folder_owner(&home.join("jobs")), None);
        std::fs::create_dir_all(home.join("jobs/pins")).unwrap();
        assert_eq!(job_folder_owner(&home.join("jobs/pins")), None);
        assert_eq!(job_folder_owner(&home.join("jobs/0badcafe/tmp")), None);
        assert_eq!(job_folder_owner(Path::new("/Users/me/projects/ci/jobs/build")), None);
    }

    /// A job's folder goes with its record (`claude rm`), and a script of it can run on (2027-01-02).
    #[test]
    fn a_path_in_a_jobs_folder_is_its_sessions_with_its_record_and_without() {
        use crate::harness::Processes as _;
        let in_scratch = |path: &Path, id: &str| super::super::ClaudeCode.in_scratch(path, id);
        let home = crate::fixtures::scratch("job-scratch");
        let (ours, other) = ("1a2b3c4d-0000-4000-8000-000000000001", "5e6f7a8b-0000-4000-8000-000000000002");
        let script = home.join("jobs/1a2b3c4d/tmp/churn.py");
        assert!(in_scratch(&script, ours), "deleted, with its record");
        assert!(!in_scratch(&script, other));
        // The record says whose it is over the folder's name.
        let kept = home.join("jobs/9c0d1e2f");
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::write(kept.join("state.json"), format!(r#"{{"state":"stopped","sessionId":"{other}"}}"#)).unwrap();
        assert!(in_scratch(&kept.join("tmp/churn.py"), other));
        assert!(!in_scratch(&kept.join("tmp/churn.py"), "9c0d1e2f-0000-4000-8000-000000000003"));
        // Nor a folder that isn't a job's, and a scratchpad only its own session's.
        assert!(!in_scratch(&home.join("jobs/build/run.py"), "build"));
        let pad = PathBuf::from(format!("/private/tmp/claude-501/-r/{ours}/scratchpad/poll.mjs"));
        assert!(in_scratch(&pad, ours) && !in_scratch(&pad, other));
    }

    /// The engine's thread reads the registry, and every change waits on it: it doesn't wait for a
    /// side conversation's copy to start, which holds their lock as long as the Mac takes over it.
    #[test]
    fn the_registry_is_read_while_a_side_conversation_starts() {
        let home = crate::fixtures::scratch("registry-side-start");
        std::fs::create_dir_all(home.join("sessions")).unwrap();
        let (pid, now) = (std::process::id(), crate::util::now_ms());
        std::fs::write(home.join("sessions/1.json"), format!(r#"{{"pid":{pid},"sessionId":"c1456f74","cwd":"/x","status":"idle","kind":"interactive","startedAt":{now}}}"#)).unwrap();
        let (tx, read) = std::sync::mpsc::channel();
        let sessions = home.to_path_buf();
        let live = crate::side::while_starting(|| {
            std::thread::spawn(move || tx.send(read_registry(&sessions).len()));
            // Not a time limit: only how long a broken test hangs before it fails.
            read.recv_timeout(std::time::Duration::from_secs(60))
        });
        assert_eq!(live, Ok(1), "it waited for the start");
    }

    #[test]
    fn parked_windows_and_spares_run_no_session() {
        let home = crate::fixtures::scratch("parked");
        std::fs::create_dir_all(home.join("sessions")).unwrap();
        let (pid, now) = (std::process::id(), crate::util::now_ms());
        let entry = |id: &str, extra: &str| format!(r#"{{"pid":{pid},"sessionId":"{id}","cwd":"/x","status":"idle","kind":"interactive","startedAt":{now}{extra}}}"#);
        std::fs::write(home.join("sessions/1.json"), entry("b664dd38", r#","parkedJobId":"398f3533""#)).unwrap();
        std::fs::write(home.join("sessions/2.json"), entry("c1456f74", "")).unwrap();
        // A spare, as 2.1.286 registers one: named its job, idle, no transcript.
        let spare = r#","jobId":"acdfc0fb","name":"acdfc0fb","spare":true"#;
        std::fs::write(home.join("sessions/3.json"), entry("acdfc0fb-8aa7-4e09-b822-056b058f5ca5", spare)).unwrap();
        assert_eq!(parse_registry(&entry("b664dd38", r#","parkedJobId":"398f3533""#)).unwrap().parked_job.as_deref(), Some("398f3533"));
        assert!(parse_registry(&entry("acdfc0fb-8aa7-4e09-b822-056b058f5ca5", spare)).unwrap().spare);
        let live: Vec<String> = read_registry(&home).into_iter().map(|e| e.session_id).collect();
        assert_eq!(live, vec!["c1456f74"]);
    }

    /// A job waiting on an `AskUserQuestion` has its questions in its record, as 2.1.303's
    /// service wrote them for a Haiku job, while an Opus 5.5 one's transcript doesn't have the
    /// call yet (2026-10-19).
    #[test]
    fn a_job_waiting_on_questions_names_the_first() {
        let home = crate::fixtures::scratch("job-asks");
        std::fs::create_dir_all(home.join("sessions")).unwrap();
        let (pid, now) = (std::process::id(), crate::util::now_ms());
        let record = |job: &str, state: &str| {
            std::fs::create_dir_all(home.join("jobs").join(job)).unwrap();
            std::fs::write(home.join("jobs").join(job).join("state.json"), state).unwrap();
        };
        let blocked = r#"{"state":"working","tempo":"blocked","needs":"answer: Which fruit? (Apple · Pear)","block":{"questions":[{"question":"Which fruit?","options":[{"label":"Apple","description":"A red fruit"},{"label":"Pear","description":"A green fruit"}]},{"question":"Which colors?","options":[{"label":"Red","description":"Red"}]}]}}"#;
        record("1a2b3c4d", blocked);
        assert_eq!(job_questions(&home, "1a2b3c4d").and_then(|b| b.pointer("/questions/1/question").cloned()), Some(serde_json::json!("Which colors?")));
        // Not while it works, and not for a permission prompt, which has no block.
        record("5e6f7a8b", r#"{"state":"working","tempo":"active","block":{"questions":[{"question":"Stale?","options":[]}]}}"#);
        record("9c0d1e2f", r#"{"state":"working","tempo":"blocked","needs":"approve Bash: npm test"}"#);
        assert_eq!(job_questions(&home, "5e6f7a8b"), None);
        assert_eq!(job_questions(&home, "9c0d1e2f"), None);
        assert_eq!(job_questions(&home, "../1a2b3c4d"), None);

        let entry = |n: u32, id: &str, job: &str, waiting: &str| {
            let e = format!(r#"{{"pid":{pid},"sessionId":"{id}","cwd":"/x","status":"waiting","waitingFor":"{waiting}","kind":"bg","jobId":"{job}","startedAt":{now}}}"#);
            std::fs::write(home.join(format!("sessions/{n}.json")), e).unwrap();
        };
        entry(1, "1a2b3c4d-0000", "1a2b3c4d", "input needed");
        entry(2, "9c0d1e2f-1111", "9c0d1e2f", "permission prompt");
        let asks: Vec<(String, Option<String>)> = read_registry(&home).into_iter().map(|e| (e.session_id, e.asks)).collect();
        assert!(asks.contains(&("1a2b3c4d-0000".into(), Some("Which fruit?".into()))));
        assert!(asks.contains(&("9c0d1e2f-1111".into(), None)));
    }
}
