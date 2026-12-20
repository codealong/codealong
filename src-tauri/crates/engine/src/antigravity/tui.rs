//! Antigravity terminal UI log parsing and CLI model discovery.

use super::*;
use super::{acp, cli_command, Antigravity};
use crate::config::AccountCfg;

/* ---- A terminal UI's log ---- */

/// Its log's line as it sends a prompt into the conversation it names: one you typed, the
/// queue sent at a turn's end, or the one it started with (`-i`). A turn starts.
const LOG_PROMPTED: &str = "Forwarding user message to conversation ";
/// Escape while a reply is on its way, in the conversation it names: the turn ends, and no
/// step says so when the model was thinking.
const LOG_STOPPED: &str = "Cancelling in-progress response for conversation ";
/// A message you typed and sent with Return, Codealong's typing too. It goes in at once, a
/// `LOG_PROMPTED` line within milliseconds of it, or, while a turn runs, waits in the UI's
/// queue until the turn ends (`Queued Messages` in `/config`, `Queue` by default). Nothing but
/// this line says it came until then: on 2026-10-14 one waited 31 minutes.
const LOG_TYPED: &str = "HandleUserInput called with text: ";
/// The queue is dropped (`Pending inputs cancelled (N regular + M shell dropped)`).
const LOG_DROPPED: &str = "Pending inputs cancelled (";
/// Its agent mode is set (`AGENT_MODES`), the default written as nothing: as it starts, to the
/// settings' `agentMode`, and at each Shift+Tab and `/config` change after (1.4.5, 2026-10-22).
const LOG_MODE: &str = "SetCycleMode called:";
/// The switch just logged wasn't taken (`SetCycleMode("plan") ignored: agent mode is overridden
/// by remote agent`, from the binary's strings; unseen).
const LOG_MODE_IGNORED: &str = "SetCycleMode(";
/// Its settings as it starts, the tool permission last (`CLI settings initialized:
/// permissions=&{…}, toolPermission=request-review`, every log on this Mac to 1.4.5).
const LOG_SETTINGS: &str = "CLI settings initialized: ";
const LOG_PERMISSION: &str = ", toolPermission=";
/// The queue sent at a turn's end didn't go, and is held again.
const LOG_RESTORED: &str = "Auto-flush SendUserMessage failed, restoring ";

/// What a terminal UI's log says of the conversation it has open, as far as it's been read
/// (`LogRead`). Each `agy` writes its own (`log/cli-<time>.log`, its local time to the second
/// in the name) and keeps it open, its first lines naming the process (`own_log`). Lines are
/// glog's, `I1014 17:45:37.928030 <thread> <file>:<line>] <text>`, the time this Mac's
/// without the year. Read on agy 1.3.4 and 1.3.5's logs on this Mac, 2026-10-14.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Said {
    /// The conversation it last sent a prompt into, and when.
    pub prompted: Option<(String, i64)>,
    /// When it last stopped a reply on its way.
    pub stopped: Option<i64>,
    /// When each message it holds until its turn ends came, oldest first.
    pub queued: Vec<i64>,
    /// What it held when it last sent the queue, should the send fail.
    pub(super) flushed: Vec<i64>,
    /// Its agent mode (`AGENT_MODES`), from its latest switch; the default from a log with
    /// none. None where no log was read.
    pub agent_mode: Option<String>,
    /// The one before that, should the switch not be taken.
    pub(super) mode_before: Option<String>,
    /// The tool permission it started with (`permission_mode`), which decides what it asks in
    /// the default agent mode.
    pub tool_permission: Option<String>,
    /// The agent mode it was in as it sent its latest prompt (`prompted`).
    pub(super) prompted_in: Option<String>,
    /// The permissions the latest turn it sent in the default agent mode ran with, which its
    /// reader notes (`Reader::reread`): what its tool permission asks, a `/config` change since
    /// it started included, through turns in other modes after.
    pub default_turn: Option<SessionMode>,
}

impl Said {
    /// Takes in a line of a log begun in `begun` (`log_time`).
    pub(super) fn on_line(&mut self, line: &str, begun: (i64, i64)) {
        // glog's own lines only, and an event only at the start of the text after the header: a
        // message typed can quote a line of the log.
        let Some(at) = log_time(line, begun) else { return };
        let Some((_, text)) = line.split_once("] ") else { return };
        if let Some(rest) = text.strip_prefix(LOG_PROMPTED) {
            let id = rest.split_whitespace().next().unwrap_or_default();
            self.prompted = Some((id.to_string(), at));
            self.prompted_in = self.agent_mode.clone();
            self.flushed = std::mem::take(&mut self.queued);
        } else if let Some(typed) = text.strip_prefix(LOG_TYPED) {
            // Text led by `/` may be a command the UI runs itself and never sends in (no log here
            // had one); taken for a message held, it would keep the session working for good.
            if !typed.starts_with("\"/") {
                self.queued.push(at);
            }
        } else if text.starts_with(LOG_STOPPED) {
            self.stopped = Some(at);
        } else if let Some(settings) = text.strip_prefix(LOG_SETTINGS) {
            // Last, after the permissions, which can hold any words.
            self.tool_permission = settings.rsplit_once(LOG_PERMISSION).map(|(_, p)| p.trim().to_string());
        } else if let Some(mode) = text.strip_prefix(LOG_MODE) {
            let mode = if mode.trim().is_empty() { "default" } else { mode.trim() };
            self.mode_before = self.agent_mode.replace(mode.to_string());
        } else if text.starts_with(LOG_MODE_IGNORED) && text.contains(") ignored") {
            if let Some(before) = self.mode_before.take() {
                self.agent_mode = Some(before);
            }
        } else if text.starts_with(LOG_DROPPED) {
            self.queued.clear();
        } else if text.starts_with(LOG_RESTORED) {
            let held = std::mem::take(&mut self.queued);
            self.queued = std::mem::take(&mut self.flushed).into_iter().chain(held).collect();
        }
    }

    /// It started a turn in conversation `id` and hasn't stopped it.
    pub fn started(&self, id: &str) -> bool {
        self.prompted.as_ref().is_some_and(|(to, at)| to == id && self.stopped.map_or(true, |s| s < *at))
    }

    /// Its latest prompt into conversation `id` went in the default agent mode: that turn ran
    /// with what the tool permission asked then, a change made in `/config` since it started
    /// included.
    pub fn prompted_in_default(&self, id: &str) -> bool {
        self.prompted.as_ref().is_some_and(|(to, _)| to == id) && self.prompted_in.as_deref() == Some(AGENT_MODES[0])
    }

    /// It stopped the reply its latest prompt started.
    pub fn stopped_last(&self) -> bool {
        self.stopped.is_some_and(|s| self.prompted.as_ref().map_or(true, |(_, at)| s >= *at))
    }
}

/// The year and month a log was begun in, from its name (`cli-20261014_172324.log`).
pub(super) fn log_begun(path: &Path) -> Option<(i64, i64)> {
    let name = file_name(path);
    let stamp = name.strip_prefix("cli-")?.strip_suffix(".log")?;
    if stamp.len() != 15 || stamp.as_bytes()[8] != b'_' {
        return None;
    }
    Some((stamp.get(..4)?.parse().ok()?, stamp.get(4..6)?.parse().ok()?))
}

/// When a glog line was written, from its prefix (`I1014 17:45:37.928030`), in a log begun in
/// `begun` (year, month): a month before that one is the next year's.
pub(super) fn log_time(line: &str, begun: (i64, i64)) -> Option<i64> {
    let b = line.as_bytes();
    if b.len() < 21 || !matches!(b[0], b'I' | b'W' | b'E' | b'F') || b[5] != b' ' || b[8] != b':' || b[11] != b':' || b[14] != b'.' {
        return None;
    }
    let num = |from: usize, to: usize| line.get(from..to)?.parse::<i64>().ok();
    let (month, day) = (num(1, 3)?, num(3, 5)?);
    let year = if month < begun.1 { begun.0 + 1 } else { begun.0 };
    crate::util::local_ms(year, month, day, num(6, 8)?, num(9, 11)?, num(12, 14)?, num(15, 18)?)
}

/// A process's own log among those it has open: the one whose first lines name it
/// (`Starting language server process with pid N`). A UI was seen holding another `agy`'s
/// log open beside its own.
pub(super) fn own_log(logs: &[PathBuf], pid: u32) -> Option<PathBuf> {
    let names = format!("Starting language server process with pid {pid}\n");
    logs.iter().find(|p| crate::util::read_head(p, 8 * 1024).is_some_and(|head| head.contains(&names))).cloned()
}

/// A terminal UI's log, read as it grows.
#[derive(Debug, Clone)]
pub(super) struct LogRead {
    pub(super) path: PathBuf,
    pub(super) begun: (i64, i64),
    /// How far it's been read: always the start of a line.
    pub(super) read_to: u64,
    pub(super) said: Said,
}

impl LogRead {
    pub(super) fn new(path: PathBuf) -> Option<LogRead> {
        // In the default mode until a line says another.
        let said = Said { agent_mode: Some(AGENT_MODES[0].to_string()), ..Said::default() };
        Some(LogRead { begun: log_begun(&path)?, path, read_to: 0, said })
    }

    /// Reads what was written since the last read, whole lines only. True when what it says
    /// changed.
    pub(super) fn read_on(&mut self) -> bool {
        let Ok(tail) = crate::util::read_tail(&self.path, self.read_to) else { return false };
        let before = self.said.clone();
        for line in tail.text().lines() {
            self.said.on_line(line, self.begun);
        }
        self.read_to = tail.end;
        self.said != before
    }
}

/* ---- Starting a conversation ---- */

/// How long a list of models is good for, and how soon a read that got none is tried again: one
/// that failed (an `agy` that didn't answer in its 30 seconds, under load) used to leave the
/// menus without Antigravity's models for the hour.
const MODELS_FOR: Duration = Duration::from_secs(60 * 60);
const MODELS_AGAIN: Duration = Duration::from_secs(60);

/// The list of models last read, kept for the next launch: without it the menus had none of
/// Antigravity's models from a launch until its first read answered, seconds and, under load,
/// longer. A cache, which macOS may clear; a copy of the app with a home of its own has its own.
pub(super) fn kept_models_path() -> PathBuf {
    crate::config::cache_dir().join("agy-models.json")
}

/// The command line's list of models, and when to ask for it again.
#[derive(Debug, Default)]
pub(super) struct KeptModels {
    pub(super) list: Vec<crate::start::ModelOption>,
    pub(super) ask_at: Option<Instant>,
}

impl KeptModels {
    /// Whether to ask now. Once asked, not again for the hour, so a slow answer isn't asked
    /// for twice; `on_answer` says when.
    pub(super) fn on_wanted(&mut self, now: Instant) -> bool {
        let due = self.ask_at.map_or(true, |at| now >= at);
        if due {
            self.ask_at = Some(now + MODELS_FOR);
        }
        due
    }

    /// What the command line answered: a list, kept for the hour; or none, asked for again in a
    /// minute, the list before it kept meanwhile. True for a list.
    pub(super) fn on_answer(&mut self, now: Instant, listed: Vec<crate::start::ModelOption>) -> bool {
        if listed.is_empty() {
            self.ask_at = Some(now + MODELS_AGAIN);
            return false;
        }
        self.list = listed;
        self.ask_at = Some(now + MODELS_FOR);
        true
    }
}

/// The models the command line offers (`agy models`), which asks Google for them and takes a
/// second or two: asked off the caller's thread, kept for an hour (`KeptModels`), and on disk
/// for the next launch (`kept_models_path`), which starts with the last list while it asks again.
/// The reader asks as the app starts, so the list is fresh by the time a panel wants it.
pub(super) fn models(command: &str, home: &Path) -> Vec<crate::start::ModelOption> {
    // A test lists what it was given (`list_models_in_tests`), never this Mac's kept list, nor
    // an `agy` run, which writes over that list.
    if crate::os::in_tests() {
        return TEST_MODELS.with(|m| m.borrow().clone());
    }
    static KEPT: std::sync::Mutex<Option<KeptModels>> = std::sync::Mutex::new(None);
    let mut lock = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let kept = lock.get_or_insert_with(|| KeptModels { list: crate::store::read_or_default(&kept_models_path()), ask_at: None });
    if kept.on_wanted(Instant::now()) {
        let command = format!("{command} models");
        let home = home.to_path_buf();
        std::thread::spawn(move || {
            kept_mode::keep(&home);
            // Through a shell: an account's command may set variables first.
            let listed = procs::sh().and_then(|sh| procs::run_background(&sh, &["-c", &command], None, Duration::from_secs(30))).map(|out| listed_models(&out)).unwrap_or_default();
            let mut lock = KEPT.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(kept) = lock.as_mut() {
                if kept.on_answer(Instant::now(), listed) {
                    // Not worth a notice: the next launch asks again.
                    let _ = crate::store::save(&kept_models_path(), &kept.list);
                }
            }
        });
    }
    kept.list.clone()
}

thread_local! {
    /// What `models` lists in a test, on the test's own thread.
    static TEST_MODELS: std::cell::RefCell<Vec<crate::start::ModelOption>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Has `models` list `list` for the rest of the calling test.
#[cfg(test)]
pub(super) fn list_models_in_tests(list: Vec<crate::start::ModelOption>) {
    TEST_MODELS.with(|m| *m.borrow_mut() = list);
}

/// `agy models` prints a line a model: what `--model` takes, a tab, and its name.
pub(super) fn listed_models(out: &str) -> Vec<crate::start::ModelOption> {
    out.lines().filter_map(|l| l.split_once('\t')).map(|(id, label)| (id.trim(), label.trim())).filter(|(id, label)| crate::start::valid_model(id) && !label.is_empty()).map(|(id, label)| crate::start::ModelOption::new(id, label)).collect()
}

impl crate::harness::Models for Antigravity {
    /// The models `agy models` lists, which its `--model` takes.
    fn models(&self, account: &AccountCfg) -> Vec<crate::start::ModelOption> {
        models(cli_command(account), &account.home_path())
    }

    fn takes_model(&self) -> bool {
        true
    }

    /// The one `/model` saved in the command line's settings (`acp::settings_model`), which
    /// says which of its limits a start with no model named spends.
    fn default_model(&self, account: &AccountCfg) -> Option<String> {
        acp::settings_model(&account.home_path(), || self.models(account))
    }
}

