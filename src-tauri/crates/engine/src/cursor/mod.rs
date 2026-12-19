//! Cursor (3.x): the app's agent chats and its command line's, `cursor-agent`, as one account
//! kept in `~/.cursor`. The app keeps every chat in its global state database
//! (`~/Library/Application Support/Cursor/User/globalStorage/state.vscdb`, SQLite in WAL mode):
//! `composerHeaders` lists them, and its key-value table, `cursorDiskKV`, holds each one's
//! `composerData:<id>` (its status, and the order of its messages) and its messages,
//! `bubbleId:<chat>:<message>`. The command line keeps a chat in
//! `chats/<md5 of its folder>/<id>/store.db` (its messages as protobufs) and writes the same
//! transcript of JSON lines the app does,
//! `projects/<folder as a slug>/agent-transcripts/<id>/<id>.jsonl`, which is what one of its
//! chats' panel reads. Neither lists the other's chats. See .claude/rules/cursor.md.

mod auth;
mod located;
mod app;
mod asks;
mod cli_chats;
pub mod session;
mod usage;

pub use app::{chat_mode, read_app_chats, AutoRun, Call};
pub use asks::{asked_on, Asked};
pub use cli_chats::{read_cli_chats, slug, Meta, Sidecar};
use app::*;
use asks::*;
use cli_chats::*;
use usage::*;

pub use located::Metas;
use located::locate;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::Connection;
use serde_json::Value;

use crate::config::AccountCfg;
use crate::harness::{Applied, Ctx, Look};
use crate::model::{Harness, ModeKind, Session, SessionMode, Status, Surface};
use crate::procs;
use crate::transcript::{clip_input, clip_output_to, item, kept_whole, placed, Item, Page, FULL_OUTPUT_MAX, OUTPUT_MAX};
use crate::util::{code, command_dir, file_name, note_work, one_line, only_looks, parse_rfc3339_ms};

/// The command line as its installer names it (it also installs it as `agent`).
pub const CLI: &str = "cursor-agent";
/// The app's bundle ID.
pub const APP_BUNDLE_ID: &str = "com.todesktop.230313mzl4w4u92";
/// The app's global state database, under its data folder.
const STATE_DB: &str = "state.vscdb";
/// A command line chat's own database.
const STORE_DB: &str = "store.db";
/// How many of a chat's latest messages are read for what it's on.
const TAIL_MESSAGES: usize = 60;
/// How much of a transcript's end is read for what a command line chat is on.
const TAIL_BYTES: u64 = 256 * 1024;
/// The folders of a workspace, and of your home, that Cursor's command line reads skills from,
/// which is where Codealong runs a skill by name (`skill_mention`). Claude Code's and Codex's
/// are its "third-party" ones, which it always reads and the app reads unless its setting is
/// turned off; the app reads Grok's `.grok/skills` too. A skill two of them have at the same
/// place is one skill (3.22.7's agent, 2026.08.11's command line).
const SKILL_FOLDERS: [&str; 4] = [".cursor/skills", ".claude/skills", ".codex/skills", ".agents/skills"];
/// The skills Cursor ships, which it keeps in your home.
const OWN_SKILLS: &str = ".cursor/skills-cursor";
/// How many folders down a skills folder Cursor looks for a `SKILL.md`.
const SKILL_DEPTH: usize = 10;

/// A folder of skills as the command line reads it (its `CustomCommands`): a skill is a command
/// named by its folder (`getSkillIdForPath`), and one kept off the menu or whose
/// `metadata.surfaces` doesn't list `cli` is left out (`parseSkillMarkdown`). It follows a link
/// out of a folder only among your personal skills (`findSkillMarkdownFiles`), not a
/// workspace's or the ones it ships.
fn skill_root(dir: PathBuf, personal: bool) -> crate::skills::Root {
    crate::skills::Root::skills(dir, SKILL_DEPTH).as_commands(crate::skills::AsCommands { surface: "cli", contained: !personal })
}

/// The app's global state database for the account kept in `home`. Only the account in
/// `~/.cursor` has the app's chats: one in a folder of its own (`CURSOR_CONFIG_DIR`) is the
/// command line's alone. The app's data folder is in the Library of the home `~/.cursor` is in.
pub fn app_db(home: &Path) -> Option<PathBuf> {
    if file_name(home) != ".cursor" {
        return None;
    }
    Some(crate::os::dirs::app_data(home.parent()?, "Cursor", "Cursor", "Roaming/Cursor").join("User/globalStorage").join(STATE_DB))
}

/// The command that runs an account's command line: its own, when config.toml gives one.
pub fn cli_command(account: &AccountCfg) -> &str {
    account.command.as_deref().unwrap_or(CLI)
}

/// Whether `cursor-agent` is installed for the user whose home is `home`: where its installer
/// puts it, or, for you, anywhere on your PATH.
pub fn cli_installed(home: &Path) -> bool {
    crate::detect::in_dirs(std::iter::once(home.join(".local").join("bin")), CLI) || (home == crate::util::home() && crate::detect::on_user_path(CLI))
}

/// The file in a folder's records (`projects/<slug>`) that says the command line trusts the
/// folder. Without it there, or in the records of a folder above that isn't your home or one of
/// the two at the top, the command line stops at "Workspace Trust Required" before it writes its
/// chat, for each folder it works in, one `--add-dir` adds too (2026.07.09 to 2026.10.16).
const TRUSTED: &str = ".workspace-trusted";

/// The folder the command line keeps its records of folders in (`projects`), whatever account
/// it runs as: `CURSOR_DATA_DIR`, else `~/.cursor` in `home`, where an account of its own sets
/// only `CURSOR_CONFIG_DIR` (`config_dir_of`). `env` is the environment it starts with
/// (`launch_var`).
fn data_dir(env: impl Fn(&str) -> Option<String>, home: &Path) -> PathBuf {
    env("CURSOR_DATA_DIR").map(|d| d.trim().to_string()).filter(|d| !d.is_empty()).map(PathBuf::from).unwrap_or_else(|| home.join(".cursor"))
}

/// A variable as a start of an account's command line has it: set at the start of the
/// account's own command (`CURSOR_DATA_DIR=~/data cursor-agent`), else by your login shell,
/// whose environment the terminal's command gets and Codealong, opened from the Dock, doesn't.
/// The login shell is asked once a name.
fn launch_var(command: &str, name: &str) -> Option<String> {
    static ASKED: std::sync::Mutex<Vec<(String, Option<String>)>> = std::sync::Mutex::new(Vec::new());
    if let Some(v) = assigned(command, name) {
        return Some(v);
    }
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, v)) = asked.iter().find(|(n, _)| n == name) {
        return v.clone();
    }
    let v = procs::login_var(name);
    asked.push((name.to_string(), v.clone()));
    v
}

/// The value `command` gives `name` in the assignments it starts with, its `~` or `$HOME`
/// expanded, as detect.rs writes an account's folder there.
fn assigned(command: &str, name: &str) -> Option<String> {
    let v = command.split_whitespace().take_while(|w| w.contains('=')).find_map(|w| w.strip_prefix(name)?.strip_prefix('='))?;
    let v = v.trim_matches(['"', '\'']);
    let v = v.strip_prefix("$HOME").map(|rest| format!("~{rest}")).unwrap_or_else(|| v.to_string());
    Some(crate::util::expand(&v).to_string_lossy().into_owned())
}

/// Trusts `folder` for the command line whose records are in `data` (`data_dir`), as Trust at
/// its prompt does: `{trustedAt, workspacePath}` in the folder's `.workspace-trusted`. By the
/// path it's given and by its real path, which the command line goes by when it starts there
/// (the shell's folder as the kernel has it). False when it trusts both already, and then
/// nothing is written. Not the home folder or one above it.
pub fn trust_folder(data: &Path, folder: &Path, user_home: &Path) -> anyhow::Result<bool> {
    if user_home.starts_with(folder) {
        anyhow::bail!("{} holds the home folder", folder.display());
    }
    let given = folder.to_string_lossy().trim_end_matches('/').to_string();
    let real = dunce::canonicalize(folder).ok().map(|p| p.to_string_lossy().into_owned());
    let mut wrote = false;
    for path in std::iter::once(given.clone()).chain(real.filter(|r| *r != given)) {
        let records = data.join("projects").join(slug(&path));
        if records.join(TRUSTED).exists() {
            continue;
        }
        std::fs::create_dir_all(&records)?;
        let marker = serde_json::json!({ "trustedAt": crate::util::iso_utc(crate::util::now_ms()), "workspacePath": path });
        crate::util::write_whole(&records.join(TRUSTED), &serde_json::to_string_pretty(&marker)?)?;
        wrote = true;
    }
    Ok(wrote)
}

/// A chat, the app's or the command line's.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chat {
    pub id: String,
    pub title: Option<String>,
    /// The folder it works in: a worktree the app made for it, else its window's folder.
    pub cwd: Option<String>,
    pub created_at: i64,
    pub last_updated: i64,
    /// Archived in Cursor.
    pub archived: bool,
    /// The app's word for where it stands (`composerData.status`): `none`, `generating`,
    /// `completed` or `aborted`. Empty for the command line's.
    pub status: String,
    /// Something in it waits on you: a call to allow, a question (`hasBlockingPendingActions`).
    pub blocking: bool,
    pub branch: Option<String>,
    /// The model it's set to, by Cursor's id for it (`grok-4.7`, `default` for Auto); the
    /// session says it by the name Cursor's picker does (`Reader::names`).
    pub model: Option<String>,
    /// The effort that model is set to, as Cursor writes the level (`high`, `xhigh`).
    pub effort: Option<String>,
    /// The mode it's in, as Cursor names it: the app's `unifiedMode` (`agent`, `chat` for Ask,
    /// `plan`…), the command line's `mode` (`default`, `plan`, `debug`, `search` for Ask).
    pub mode: Option<String>,
    /// Its own auto-run setting, where it has one: the app's `agentApprovalModeOverride`
    /// (`unrestricted` once you pick Run Everything in it), the command line's `approvalMode`
    /// (`allowlist`, `unrestricted`, `auto-review`).
    pub approval: Option<String>,
    /// The mode its header says (`composerHeaders.value.unifiedMode`), written up to a minute
    /// after composerData's: a switch between two modes of one length leaves composerData as long
    /// as it was, so it isn't read again, and this is how the switch shows.
    pub header_mode: Option<String>,
    /// How many messages it has.
    pub messages: i64,
    /// How long its composerData is: the app rewrites it with every message, so a change says
    /// to read it again, which a length says without parsing it.
    pub written: i64,
    /// It's the command line's: a `cursor-agent` process runs it, in a terminal or on its own.
    pub cli: bool,
    /// A command line process runs it but hasn't written it yet: the command line asks what it
    /// must (whether to trust the folder, to allow a workspace's MCP servers) before it does,
    /// and writes none of that down.
    pub unwritten: bool,
    /// `hasConversation` from the CLI chat's `meta.json` sidecar (2026.08.11 on), distinguishing
    /// empty chats with a zero-byte transcript from completed chats whose transcript lives under
    /// a separate `CURSOR_DATA_DIR`.
    pub has_conversation: Option<bool>,
    /// The command line's chat folder (`chats/<hash>/<id>`), and its transcript, with when that
    /// was last written.
    pub dir: Option<PathBuf>,
    pub transcript: Option<PathBuf>,
    pub transcript_at: Option<i64>,
    /// What its latest messages say.
    pub tail: Tail,
}

impl Chat {
    /// When its conversation last changed, which a chat at rest has stood still since: for the
    /// command line's, its transcript's last write or its newest prompt, since its database is
    /// written for a mode switched too, which says nothing new; for the app's, its last write.
    pub fn said_at(&self) -> i64 {
        match self.transcript_at {
            Some(at) if self.cli => at.max(self.tail.last_at.unwrap_or(0)),
            _ => self.last_updated,
        }
    }

    /// The app says a turn of it is under way.
    pub fn generating(&self) -> bool {
        self.status == "generating"
    }

    /// Whether the chat has any recorded turn, message, prompt, or active generation.
    pub fn has_turns(&self) -> bool {
        self.messages > 0
            || self.generating()
            || self.has_conversation == Some(true)
            || self.tail.turn_open
            || self.tail.first_prompt.is_some()
            || self.tail.last_prompt_at.is_some()
            || self.tail.last_text.is_some()
            || self.tail.last_tool.is_some()
            || self.tail.error.is_some()
            || !self.tail.open.is_empty()
            || !self.tail.work.is_empty()
    }
}

/// What a chat's latest messages say.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tail {
    /// The latest reply's start, and its end, for Jev.
    pub last_text: Option<String>,
    pub last_text_tail: Option<String>,
    /// The latest tool call, as a line.
    pub last_tool: Option<String>,
    /// The calls since your last prompt that haven't finished: what runs now, or waits on you.
    pub open: Vec<Call>,
    /// Where its latest calls worked, oldest first.
    pub work: Vec<String>,
    /// What you first asked it, and when you last did.
    pub first_prompt: Option<String>,
    pub last_prompt_at: Option<i64>,
    /// When its latest message was written: a reply goes on long after the prompt the app's
    /// `lastUpdatedAt` is the time of.
    pub last_at: Option<i64>,
    /// Its latest message says the turn ended on an error: what it said.
    pub error: Option<String>,
    /// Its latest turn hasn't ended: for the command line's, whose record says when one does.
    pub turn_open: bool,
}

/* ---- The processes ---- */

/// A `cursor-agent` process on this Mac.
#[derive(Debug, Clone, PartialEq)]
pub struct Process {
    pub pid: u32,
    /// The chat it has open: from its arguments, else the chat database it holds open.
    pub chat: Option<String>,
    /// It's the interactive UI in a terminal, rather than a print run.
    pub terminal: bool,
    /// The prompt it was started with, as `ps` joins its words.
    pub prompt: Option<String>,
    /// When it began, as the kernel has it: a turn its chat's transcript left open before then
    /// isn't one it's taking (`board::cursor_turn_under_way`).
    pub started: Option<i64>,
}

/// What a `cursor-agent` process's arguments say (`cli_args`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Args {
    /// It's the interactive UI rather than a print run.
    pub interactive: bool,
    /// The chat it names.
    pub chat: Option<String>,
    /// The prompt, from its first word on.
    pub prompt: Option<String>,
}

/// What a process's command line says when it's `cursor-agent` working on a chat (`Args`). None
/// for its other commands (`login`, `models`…) and for anything else. Its launcher runs its
/// bundled node as the name it was run by (`exec -a`), so `ps` shows that name, node's options,
/// the bundle's `index.js` and the arguments, joined with spaces: a prompt reads as words, and
/// only the words before it are options.
pub fn cli_args(command: &str) -> Option<Args> {
    let (program, rest) = crate::util::program_and_rest(command)?;
    let mut words = rest.split_whitespace().peekable();
    if !matches!(crate::util::program_name(program), "cursor-agent" | "agent") {
        return None;
    }
    words.by_ref().find(|w| w.ends_with("/index.js") && w.contains("/cursor-agent/"))?;
    let mut interactive = true;
    let mut chat = None;
    let mut prompt = None;
    while let Some(w) = words.next() {
        let (flag, value) = match w.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
            _ => (w, None),
        };
        match flag {
            "-p" | "--print" => interactive = false,
            // `--resume` alone picks a chat from a list.
            "--resume" | "--new-session-id" => {
                let id = match value {
                    Some(v) => Some(v),
                    None => words.next_if(|n| !n.starts_with('-')).map(str::to_string),
                };
                chat = id.filter(|id| id.len() >= 8 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')).or(chat);
            }
            "--api-key" | "-H" | "--header" | "-e" | "--endpoint" | "--output-format" | "--mode" | "--model" | "--sandbox" if value.is_none() => {
                words.next();
            }
            // A folder with a space in its path (`Application Support`) goes on in the words
            // after it that carry on a path.
            "--workspace" | "--add-dir" | "--plugin-dir" | "--worktree-base" if value.is_none() => {
                words.next();
                while words.next_if(|n| n.contains('/') && !n.starts_with(['/', '-'])).is_some() {}
            }
            // Its name is optional, and takes the word after it: a start puts it after the prompt.
            "-w" | "--worktree" if value.is_none() => {
                words.next_if(|n| !n.starts_with('-'));
            }
            _ if flag.starts_with('-') => {}
            "acp" | "install-shell-integration" | "uninstall-shell-integration" | "login" | "logout" | "mcp" | "plugin" | "worker" | "status" | "whoami" | "models" | "bedrock" | "about" | "update" | "create-chat" | "generate-rule" | "rule" | "ls" | "help" => return None,
            // `resume` goes on with the folder's latest chat.
            "resume" | "agent" => {}
            // A prompt.
            _ => {
                let mut said: Vec<&str> = std::iter::once(w).chain(words.by_ref()).collect();
                if matches!(said.last(), Some(&"--worktree" | &"-w")) {
                    said.pop();
                }
                prompt = Some(said.join(" "));
                break;
            }
        }
    }
    Some(Args { interactive, chat, prompt })
}

/// The folder a command line process keeps its chats in, from the environment it started with:
/// `CURSOR_CONFIG_DIR`, else `$XDG_CONFIG_HOME/cursor`, else `~/.cursor` (2026.08.11's code).
/// Its transcripts and the folders it trusts go by another, `CURSOR_DATA_DIR`, else `~/.cursor`.
fn config_dir_of(pid: u32) -> PathBuf {
    let env = procs::environment(pid).unwrap_or_default();
    let set = |k: &str| env.get(k).map(|v| v.trim()).filter(|v| !v.is_empty()).map(PathBuf::from);
    set("CURSOR_CONFIG_DIR").or_else(|| set("XDG_CONFIG_HOME").map(|x| x.join("cursor"))).unwrap_or_else(|| crate::util::home().join(".cursor"))
}

/// Whether a process's command line is the Cursor app's own.
fn is_app(command: &str) -> bool {
    let program = command.split(" --").next().unwrap_or(command).trim_end();
    program.ends_with("/Contents/MacOS/Cursor") && program.contains("Cursor.app")
}

/// The chat a command line process holds open: its `chats/<hash>/<id>/store.db` among its open
/// files.
fn held_chat(open_files: &[PathBuf]) -> Option<String> {
    open_files.iter().find_map(|p| {
        let p = p.to_str()?;
        let p = Path::new(p.strip_suffix("-wal").unwrap_or(p));
        let dir = p.parent()?;
        (file_name(p) == STORE_DB && dir.parent()?.parent().map(file_name).as_deref() == Some("chats")).then(|| file_name(dir))
    })
}

/// The command line's processes, each with the chat it has open, and whether the app is
/// running. From the list of every process, and the open files of a `cursor-agent` whose
/// arguments don't name its chat, as the kernel lists them (no `lsof`, which takes half a second
/// at a high load, on the engine's thread).
pub fn processes(listed: &[procs::PsLine]) -> (Vec<Process>, bool) {
    let mut app = false;
    let mut found = Vec::new();
    for p in listed {
        app |= is_app(&p.command);
        if let Some(args) = cli_args(&p.command) {
            let chat = args.chat.or_else(|| procs::open_files(p.pid).and_then(|files| held_chat(&files)));
            found.push(Process { pid: p.pid, chat, terminal: args.interactive && !p.tty.starts_with('?'), prompt: args.prompt, started: procs::proc_start_ms(p.pid) });
        }
    }
    (found, app)
}

/* ---- Reading chats for the board ---- */

/// How long a command line chat at work in a terminal goes without writing before its terminal is
/// read for a permission prompt (`Reader::poll`): the command line writes the call it asks about
/// before its prompt goes up, then nothing until it's answered.
const PROMPT_QUIET_MS: i64 = 5_000;

/// The permission prompts the command line's chats have up, read off their terminals on each
/// tick (`Reader::poll`): by chat, the prompt and when the screen was read. A chat that wrote
/// after its screen was read has moved on from it.
#[derive(Default)]
struct Prompts {
    asked: HashMap<String, (Asked, i64)>,
    reading: bool,
}

/// Cursor's chats for the board (`harness::Reader`): each account's chats as last read, newest
/// first, the command line's processes, and whether the app is running.
#[derive(Default)]
pub struct Reader {
    chats: HashMap<String, Vec<Chat>>,
    marks: crate::harness::DatabaseMarks,
    processes: Vec<Process>,
    app_running: bool,
    prompts: std::sync::Arc<std::sync::Mutex<Prompts>>,
    wake: Option<crate::harness::Wake>,
    /// The app's auto-run setting, by account, as last read.
    auto_run: HashMap<String, AutoRun>,
    /// Cursor's names for its models (`model_names`), and when they were read: again only for
    /// a model they lack, and not more than once a minute.
    names: HashMap<String, String>,
    names_at: Option<Instant>,
    /// What the command line's chats' databases said, by account (`Metas`).
    metas: HashMap<String, Metas>,
    looked_at: Option<Instant>,
    read_at: Option<Instant>,
}

impl Reader {
    /// Reads an account's chats again: the app's list, the composerData of each that was written
    /// since and the end of its messages, and the command line's chats, with the end of each that
    /// changed or that a process has open. True when a chat is there that wasn't.
    fn reread(&mut self, a: &AccountCfg, look: &Look) -> bool {
        self.read_at = Some(Instant::now());
        let home = a.home_path();
        // In the processes the engine last listed (`Look::ps`: as of its last tick).
        if self.looked_at.map_or(true, |t| t.elapsed() >= Duration::from_secs(2)) {
            self.look_at_processes(look);
        }
        let keep = look.seen.pinned_ids("cursor", &a.name);
        let before: HashMap<String, Chat> = self.chats.remove(&a.name).unwrap_or_default().into_iter().map(|c| (c.id.clone(), c)).collect();
        let mut rows = Vec::new();
        if let Some(db) = app_db(&home).and_then(|p| crate::harness::open_database(&p)) {
            self.auto_run.insert(a.name.clone(), AutoRun { enforced: enforced_approval(&home), ..read_auto_run(&db) });
            let mut app = read_app_chats(&db, look.since, &keep).unwrap_or_default();
            let now = written(&db, &app.iter().map(|c| c.id.as_str()).collect::<Vec<_>>());
            for c in &mut app {
                let w = now.get(&c.id).cloned().unwrap_or_default();
                match before.get(&c.id) {
                    // Nothing written since: what was read stands, as the header may lag.
                    Some(old) if old.written == w.length && w.length > 0 => {
                        // A mode the header changed to since is one composerData's length hid.
                        let mode = if c.header_mode != old.header_mode { c.header_mode.clone().or(old.mode.clone()) } else { old.mode.clone() };
                        *c = Chat { archived: c.archived, header_mode: c.header_mode.clone(), mode, ..old.clone() };
                    }
                    _ => refresh(&db, c),
                }
                (c.model, c.effort) = (w.model, w.effort);
            }
            app.retain(|c| c.messages > 0 || c.generating());
            let unnamed = app.iter().filter_map(|c| c.model.as_deref()).any(|m| !self.names.contains_key(m));
            if self.names_at.map_or(true, |t| unnamed && t.elapsed() >= Duration::from_secs(60)) {
                self.names = model_names(&db);
                self.names_at = Some(Instant::now());
            }
            rows.extend(app);
        }
        for mut c in read_cli_chats(&home, look.since, &keep, self.metas.entry(a.name.clone()).or_default()) {
            let process = self.held(&c.id);
            // Walking the disk for its folder is done once a chat.
            let cwd = c.cwd.clone().or_else(|| before.get(&c.id).and_then(|old| old.cwd.clone())).or_else(|| cli_cwd(&c));
            c.cwd = cwd.or_else(|| process.and_then(|p| procs::cwd_of(p.pid)).map(|d| d.to_string_lossy().into_owned()));
            match before.get(&c.id) {
                Some(old) if process.is_none() && old.last_updated == c.last_updated => c.tail = old.tail.clone(),
                _ => c.tail = c.transcript.as_deref().map(|t| transcript_tail(t, c.cwd.as_deref())).unwrap_or_default(),
            }
            rows.push(c);
        }
        // A process of the account's whose chat isn't written yet: the board knows it from the
        // start, and shows it waiting on what the command line asks first.
        let unwritten: Vec<Chat> = self
            .processes
            .iter()
            .filter(|p| p.chat.as_deref().is_some_and(|id| !rows.iter().any(|c| c.id == id) && cli_chat_dir(&home, id).is_none()) && config_dir_of(p.pid) == home)
            .map(|p| {
                let started = p.started.unwrap_or(look.now);
                let first_prompt = p.prompt.as_deref().map(|t| one_line(t, 140)).filter(|t| !t.is_empty());
                // Where it is now: it goes into a folder `--workspace` or `--worktree` names as it starts.
                let cwd = procs::cwd_of(p.pid).map(|d| d.to_string_lossy().into_owned()).or_else(|| before.get(p.chat.as_deref().unwrap_or_default()).and_then(|old| old.cwd.clone()));
                Chat { id: p.chat.clone().unwrap_or_default(), cwd, created_at: started, last_updated: started, cli: true, unwritten: true, tail: Tail { first_prompt, ..Tail::default() }, ..Chat::default() }
            })
            .collect();
        rows.extend(unwritten);
        rows.sort_by(|x, y| y.last_updated.cmp(&x.last_updated));
        let added = rows.iter().any(|c| placed_anew(before.get(&c.id), c));
        self.chats.insert(a.name.clone(), rows);
        added
    }

    /// Looks at the processes again. True when they changed.
    fn look_at_processes(&mut self, look: &Look) -> bool {
        self.looked_at = Some(Instant::now());
        let (processes, app_running) = processes(look.ps.all());
        let changed = processes != self.processes || app_running != self.app_running;
        self.processes = processes;
        self.app_running = app_running;
        changed
    }

    fn held(&self, id: &str) -> Option<&Process> {
        self.processes.iter().find(|p| p.chat.as_deref() == Some(id))
    }

    /// The prompt chat `c` has up, as its terminal was last read, unless it wrote since.
    fn prompt_of(&self, c: &Chat) -> Option<Asked> {
        let prompts = self.prompts.lock().unwrap_or_else(|e| e.into_inner());
        prompts.asked.get(&c.id).filter(|(_, read_at)| c.last_updated <= *read_at).map(|(a, _)| a.clone())
    }
}

/// The command line chats at work in a terminal that have written nothing for
/// `PROMPT_QUIET_MS`, each with its session key, its terminal's process and its folder: those whose
/// terminal may show a permission prompt. `held`: the process in a terminal that has a chat. One
/// resumed after its turn was cut off is at its box, not at work (`board::cursor_turn_under_way`).
fn quiet_in_terminals<'a>(chats: &[Chat], account: &str, held: impl Fn(&str) -> Option<&'a Process>, now: i64) -> Vec<(String, String, u32, PathBuf)> {
    chats
        .iter()
        .filter(|c| c.cli && now - c.last_updated >= PROMPT_QUIET_MS)
        .filter_map(|c| {
            let p = held(&c.id).filter(|p| session::cursor_turn_under_way(c, p, now))?;
            Some((c.id.clone(), Session::key_for(Harness::Cursor, account, &c.id), p.pid, PathBuf::from(c.cwd.as_deref()?)))
        })
        .collect()
}

/// Whether a chat as read now may need a lane made for it (`Applied::added`): it's new, or it's
/// in a folder it wasn't in when last read, as one known only from its process is once its own
/// record says where it works.
fn placed_anew(before: Option<&Chat>, now: &Chat) -> bool {
    before.map_or(true, |old| now.cwd.is_some() && old.cwd != now.cwd)
}

impl crate::harness::Reader for Reader {
    fn harness(&self) -> Harness {
        Harness::Cursor
    }

    fn scan(&mut self, accounts: &[AccountCfg], look: &Look) {
        crate::harness::ScanPool::run(crate::harness::scan_threads(), |pool| {
            let _ = self.scan_in(accounts, look, pool);
        });
    }

    fn scan_in(&mut self, accounts: &[AccountCfg], look: &Look, pool: &crate::harness::ScanPool<'_, '_>) -> Vec<String> {
        self.chats.clear();
        if accounts.is_empty() {
            return Vec::new();
        }
        self.look_at_processes(look);
        self.read_at = Some(Instant::now());
        let names_stale = self.names_at.map_or(true, |t| t.elapsed() >= Duration::from_secs(60));
        let names_missing = self.names_at.is_none();
        let known_names: HashSet<String> = self.names.keys().cloned().collect();
        let processes = self.processes.clone();
        struct AccountOut {
            name: String,
            rows: Vec<Chat>,
            auto_run: Option<AutoRun>,
            fresh_names: Option<HashMap<String, String>>,
            metas: Metas,
        }
        let jobs: Vec<_> = accounts
            .iter()
            .map(|a| {
                let metas = self.metas.remove(&a.name).unwrap_or_default();
                (a.clone(), look.since, look.now, look.seen.pinned_ids("cursor", &a.name), processes.clone(), metas, known_names.clone(), names_stale, names_missing)
            })
            .collect();
        let results = pool.map(jobs, |(a, since, now_ms, keep, processes, mut metas, known_names, names_stale, names_missing)| {
            let home = a.home_path();
            let mut rows = Vec::new();
            let mut auto_run = None;
            let mut fresh_names = None;
            if let Some(db) = app_db(&home).and_then(|p| crate::harness::open_database(&p)) {
                auto_run = Some(AutoRun { enforced: enforced_approval(&home), ..read_auto_run(&db) });
                let mut app = read_app_chats(&db, since, &keep).unwrap_or_default();
                let now = written(&db, &app.iter().map(|c| c.id.as_str()).collect::<Vec<_>>());
                for c in &mut app {
                    let w = now.get(&c.id).cloned().unwrap_or_default();
                    refresh(&db, c);
                    (c.model, c.effort) = (w.model, w.effort);
                }
                app.retain(|c| c.messages > 0 || c.generating());
                let unnamed = app.iter().filter_map(|c| c.model.as_deref()).any(|m| !known_names.contains(m));
                if names_missing || (unnamed && names_stale) {
                    fresh_names = Some(model_names(&db));
                }
                rows.extend(app);
            }
            for mut c in read_cli_chats(&home, since, &keep, &mut metas) {
                let process = processes.iter().find(|p| p.chat.as_deref() == Some(c.id.as_str()));
                let cwd = c.cwd.clone().or_else(|| cli_cwd(&c));
                c.cwd = cwd.or_else(|| process.and_then(|p| procs::cwd_of(p.pid)).map(|d| d.to_string_lossy().into_owned()));
                c.tail = c.transcript.as_deref().map(|t| transcript_tail(t, c.cwd.as_deref())).unwrap_or_default();
                rows.push(c);
            }
            let unwritten: Vec<Chat> = processes
                .iter()
                .filter(|p| p.chat.as_deref().is_some_and(|id| !rows.iter().any(|c| c.id == id) && cli_chat_dir(&home, id).is_none()) && config_dir_of(p.pid) == home)
                .map(|p| {
                    let started = p.started.unwrap_or(now_ms);
                    let first_prompt = p.prompt.as_deref().map(|t| one_line(t, 140)).filter(|t| !t.is_empty());
                    let cwd = procs::cwd_of(p.pid).map(|d| d.to_string_lossy().into_owned());
                    Chat { id: p.chat.clone().unwrap_or_default(), cwd, created_at: started, last_updated: started, cli: true, unwritten: true, tail: Tail { first_prompt, ..Tail::default() }, ..Chat::default() }
                })
                .collect();
            rows.extend(unwritten);
            rows.sort_by(|x, y| y.last_updated.cmp(&x.last_updated));
            AccountOut { name: a.name, rows, auto_run, fresh_names, metas }
        });
        let mut failed = Vec::new();
        for (slot, result) in results.into_iter().enumerate() {
            let Some(out) = result else {
                failed.push(format!("cursor account {}", accounts[slot].name));
                continue;
            };
            if let Some(ar) = out.auto_run {
                self.auto_run.insert(out.name.clone(), ar);
            }
            if let Some(names) = out.fresh_names {
                if self.names_at.map_or(true, |t| t.elapsed() >= Duration::from_secs(60)) {
                    self.names = names;
                    self.names_at = Some(Instant::now());
                }
            }
            self.metas.insert(out.name.clone(), out.metas);
            self.chats.insert(out.name, out.rows);
        }
        failed
    }

    fn needs_processes(&self) -> bool {
        true
    }

    /// The command line's chats, the transcripts both write, and the app's database's folder.
    fn watch(&self, account: &AccountCfg) -> Vec<(PathBuf, bool)> {
        let home = account.home_path();
        let mut out = vec![(home.join("chats"), true), (home.join("projects"), true)];
        out.extend(app_db(&home).and_then(|p| Some((p.parent()?.to_path_buf(), false))));
        out
    }

    fn owns(&self, account: &AccountCfg, path: &Path) -> bool {
        let home = account.home_path();
        path.starts_with(home.join("chats")) || path.starts_with(home.join("projects")) || app_db(&home).and_then(|p| Some(path.starts_with(p.parent()?))).unwrap_or(false)
    }

    fn apply(&mut self, account: &AccountCfg, paths: &[PathBuf], look: &Look) -> Applied {
        let counts = |p: &PathBuf| {
            let name = file_name(p);
            name.starts_with(STATE_DB) || name.starts_with(STORE_DB) || (name.ends_with(".jsonl") && p.components().any(|c| c.as_os_str() == "agent-transcripts"))
        };
        if !paths.iter().any(counts) {
            return Applied::default();
        }
        Applied { dirty: true, added: self.reread(account, look), ..Applied::default() }
    }

    /// A process that came may have a chat that wasn't listed, and one that went leaves its chat
    /// as it was; and a chat the app was generating when it quit says so until the app opens it
    /// again, which only the app's processes tell.
    fn processes(&mut self, accounts: &[AccountCfg], look: &Look) -> Applied {
        let mut out = Applied::default();
        if !accounts.is_empty() && self.look_at_processes(look) {
            out.dirty = true;
            for a in accounts {
                out.added |= self.reread(a, look);
            }
        }
        out
    }

    /// The app's database, which it writes all the time while it's open (its windows' state
    /// too) through a file it holds open, and the databases of the command line's chats a
    /// process has open. Read again at most every two seconds.
    fn glance(&mut self, accounts: &[AccountCfg], look: &Look) -> Applied {
        let mut out = Applied::default();
        for a in accounts {
            let home = a.home_path();
            let mut changed = app_db(&home).is_some_and(|db| self.marks.changed(&format!("{}|app", a.name), &db));
            let held: Vec<PathBuf> = self.chats.get(&a.name).into_iter().flatten().filter(|c| self.held(&c.id).is_some()).filter_map(|c| Some(c.dir.as_ref()?.join(STORE_DB))).collect();
            for db in held {
                changed |= self.marks.changed(&db.to_string_lossy(), &db);
            }
            if changed && self.read_at.map_or(true, |t| t.elapsed() >= Duration::from_secs(2)) {
                out.added |= self.reread(a, look);
                out.dirty = true;
            }
        }
        out
    }

    /// The terminals of the command line's chats that have gone quiet at work, read on a thread
    /// of its own for a permission prompt (`Asked`), which the command line writes nothing about.
    /// The engine is woken when what's up changed.
    fn poll(&mut self, _accounts: &[AccountCfg]) {
        let now = crate::util::now_ms();
        let held = |id: &str| self.held(id).filter(|p| p.terminal);
        let quiet: Vec<(String, String, u32, PathBuf)> = self.chats.iter().flat_map(|(account, rows)| quiet_in_terminals(rows, account, &held, now)).collect();
        {
            let mut prompts = self.prompts.lock().unwrap_or_else(|e| e.into_inner());
            if prompts.reading || (quiet.is_empty() && prompts.asked.is_empty()) {
                return;
            }
            prompts.reading = true;
        }
        let (prompts, wake) = (self.prompts.clone(), self.wake.clone());
        crate::throttle::background(
            "cursor prompts",
            move || {
                crate::os::system::utility_thread();
                quiet
                    .into_iter()
                    .filter_map(|(id, key, pid, cwd)| {
                        let read_at = Instant::now();
                        let text = screen_in(pid, &cwd)?;
                        seen(&key, &text, read_at);
                        Some((id, (asked_on(&text)?, crate::util::now_ms())))
                    })
                    .collect::<HashMap<_, _>>()
            },
            move |read| {
                let mut prompts = prompts.lock().unwrap_or_else(|e| e.into_inner());
                prompts.reading = false;
                let read = read.unwrap_or_default();
                let changed = read.len() != prompts.asked.len() || read.iter().any(|(id, (a, _))| prompts.asked.get(id).map(|(was, _)| was) != Some(a));
                prompts.asked = read;
                drop(prompts);
                if let Some(wake) = wake.filter(|_| changed) {
                    wake();
                }
            },
        );
    }

    fn sessions(&self, account: &AccountCfg, look: &Look) -> Vec<Session> {
        let rows = self.chats.get(&account.name).map(|v| v.as_slice()).unwrap_or(&[]);
        if rows.is_empty() {
            return Vec::new();
        }
        let archived = look.seen.archived_lookup(Harness::Cursor.config(), &account.name);
        rows.iter()
            .filter_map(|c| {
                let key = Session::key_for(Harness::Cursor, &account.name, &c.id);
                let mut s = session::cursor_session(account, c, self.held(&c.id), self.prompt_of(c).as_ref(), self.app_running, look.seen.seen_at(&key), look.now)?;
                s.archived |= archived.archived_here(&key, s.last_activity);
                s.mode = chat_mode(c, self.auto_run.get(&account.name).unwrap_or(&AutoRun::default()));
                s.model = c.model.as_deref().map(|m| model_name(m, &self.names));
                Some(s)
            })
            .collect()
    }

    fn live_unlisted(&self, account: &AccountCfg, look: &Look) -> Vec<(String, Option<u32>)> {
        let rows = self.chats.get(&account.name).map(|v| v.as_slice()).unwrap_or(&[]);
        rows.iter()
            .filter_map(|c| {
                let p = self.held(&c.id)?;
                let key = Session::key_for(Harness::Cursor, &account.name, &c.id);
                if session::cursor_session(account, c, Some(p), self.prompt_of(c).as_ref(), self.app_running, look.seen.seen_at(&key), look.now).is_some() {
                    return None;
                }
                let cwd = c.cwd.as_deref().filter(|s| !s.is_empty())?;
                Some((cwd.to_string(), Some(p.pid)))
            })
            .collect()
    }

    fn cwds(&self) -> Vec<String> {
        self.chats.values().flatten().filter_map(|c| c.cwd.clone()).collect()
    }
}

/* ---- The adapter ---- */

/// The only way in for an app chat: nothing there takes a prompt from outside (a `/prompt` link
/// makes a new chat), so the app comes forward on the chat with the prompt on the clipboard to
/// paste.
#[derive(Debug, Clone, PartialEq)]
pub struct OnClipboard {
    pub chat: String,
}

impl crate::send::Own for OnClipboard {
    fn way(&self) -> crate::send::Way {
        crate::send::Way::Cursor
    }

    fn takes_agents(&self) -> bool {
        false
    }

    fn leaves_it_to_paste(&self) -> bool {
        true
    }

    fn deliver(&self, d: &crate::send::Delivery) -> anyhow::Result<crate::send::Sent> {
        crate::send::copy(&crate::attachments::expand(d.text, crate::attachments::Style::Path))?;
        open_chat(&self.chat)?;
        Ok(crate::send::opened(format!("Cursor is open on {} and the prompt is on the clipboard. Paste it to send it.", d.title())))
    }
}

/// The link that opens an app chat: the Agents window comes forward on it. The window looks the
/// id up among the chats it lists, local ones included, and says it can't find it when it isn't
/// one of them (3.22.7's `GlassDeeplinkHandler.handleAgentOpen`, tried 2026-10-14).
fn chat_link(id: &str) -> String {
    format!("cursor://anysphere.cursor-deeplink/agent?id={id}")
}

/// Brings Cursor forward on an app chat, in its Agents window (`chat_link`); the link opens
/// Cursor when it isn't running.
pub fn open_chat(id: &str) -> anyhow::Result<()> {
    let app = crate::detect::app("Cursor.app").ok_or_else(|| anyhow::anyhow!("Cursor isn't installed in Applications."))?;
    let app = app.to_string_lossy().into_owned();
    let link = chat_link(id);
    crate::os::open::in_app(crate::os::open::App::Named(&app), Some(&link), Duration::from_secs(10)).map_err(|e| anyhow::anyhow!("Couldn't open Cursor: {e}"))
}

/// Cursor (`harness::Adapter`): the app's chats, read from its database, and the command line's,
/// which starts and resumes chats in a terminal. The app takes nothing from outside.
pub struct Cursor;

impl Cursor {
    fn chat_dir(&self, account: &AccountCfg, s: &Session) -> Option<PathBuf> {
        cli_chat_dir(&account.home_path(), &s.id)
    }

    fn transcript(&self, account: &AccountCfg, s: &Session) -> anyhow::Result<PathBuf> {
        let side = self.chat_dir(account, s).map(|d| read_sidecar(&d)).unwrap_or_default();
        cli_transcript(&account.home_path(), &s.id, &side).ok_or_else(|| anyhow::anyhow!("Cursor hasn't written this chat's transcript yet."))
    }

    fn app_database(&self, account: &AccountCfg) -> anyhow::Result<Connection> {
        app_db(&account.home_path()).and_then(|p| crate::harness::open_database(&p)).ok_or_else(|| anyhow::anyhow!("Couldn't read Cursor's database."))
    }

    /// An app chat's calls that haven't finished, from its latest messages.
    fn app_open(&self, account: &AccountCfg, s: &Session) -> Vec<Call> {
        let Ok(db) = self.app_database(account) else { return Vec::new() };
        app_tail(&db, &Chat { id: s.id.clone(), cwd: Some(s.cwd.clone()), ..Chat::default() }).open
    }
}

/// Whether a session's turn is under way, so its last message may still be written.
fn under_way(s: &Session) -> bool {
    matches!(s.status, Status::Working | Status::Needs) && s.live
}

/// How the prompt opens that Cursor writes into a chat's record, as a prompt of yours is
/// written, when a background task its agent started ends (seen in this machine's transcripts,
/// 2026-11-11): nobody typed it.
const TASK_ENDED: &str = "Briefly inform the user about the task result";

impl crate::harness::Adapter for Cursor {
    fn peer_capability(&self) -> Option<&'static str> {
        Some(codealong_peer::proto::CURSOR)
    }

    /// Trusts the folder for the command line (`trust_folder`), and Codealong's folders of
    /// attachments, which a start adds (`--add-dir`): in a folder it doesn't trust, an added one
    /// too, `cursor-agent` asks first and writes no chat until it's answered, so a review
    /// started behind your windows waited there unseen (2026-10-18). You chose the folder, as
    /// answering the prompt would. A start goes ahead without it, and Cursor asks.
    fn before_start(&self, account: &AccountCfg, folder: &Path) {
        for f in [folder.to_path_buf(), crate::attachments::images_dir(), crate::attachments::files_dir()] {
            if let Err(e) = trust_folder(&data_dir(|k| launch_var(cli_command(account), k), &crate::util::home()), &f, &crate::util::home()) {
                eprintln!("Couldn't trust {} for {}: {e:#}", crate::util::tilde(&f), account.name);
            }
        }
    }

    /// One account in `~/.cursor`, which the app's chats go with (`app_db`); `CURSOR_CONFIG_DIR`
    /// moves the command line's folder.
    fn spec(&self) -> &'static crate::detect::Spec {
        const SPEC: crate::detect::Spec = crate::detect::Spec { harness: "cursor", program: Some(CLI), default_command: Some(CLI), var: Some(("CURSOR_CONFIG_DIR", None)), default_dir: "~/.cursor", siblings: None };
        &SPEC
    }

    fn matches_author_line(&self, lower: &str, _email_domains: bool) -> bool {
        lower.contains("cursor")
    }

    fn app(&self) -> &'static str {
        "Cursor"
    }

    /// The app's sign-in (by the email beside its tokens), the command line's file, or its macOS
    /// keychain item. Reads no secret.
    fn signed_in(&self, home: &Path) -> (bool, Option<String>) {
        let email = app_email(home);
        (email.is_some() || auth::file_signed_in(home) || auth::cli_store_has(home), email)
    }

    /// The command line signs in with `login`; without it, the app does from its own window.
    fn sign_in_command(&self, account: &AccountCfg) -> String {
        if self.missing_cli(account, &crate::util::home()).is_none() {
            format!("{} login", cli_command(account))
        } else {
            "open -a Cursor".to_string()
        }
    }

    fn installed(&self, home: &Path, on_path: &dyn Fn(&str) -> bool) -> bool {
        crate::detect::app("Cursor.app").is_some() || on_path(CLI) || crate::detect::is_executable(&home.join(".local/bin").join(CLI))
    }

    /// The app needs none: only its command line starts chats from Codealong.
    fn missing_cli(&self, account: &AccountCfg, home: &Path) -> Option<&'static str> {
        crate::harness::missing_program(cli_command(account), CLI, home, || cli_installed(home))
    }

    fn cli_unavailable(&self, account: &AccountCfg, home: &Path) -> Option<String> {
        auth::cli_unavailable(account, home)
    }

    fn folder_use(&self, dir: &Path) -> crate::harness::FolderUse {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir.join("chats")).into_iter().flatten().flatten().map(|e| e.path()).collect();
        if let Some(db) = app_db(dir) {
            files.push(PathBuf::from(format!("{}-wal", db.display())));
            files.push(db);
        }
        let has_data = files.iter().any(|p| p.is_dir() || (p.is_file() && !file_name(p).ends_with("-wal")));
        crate::harness::FolderUse { has_data, last_used: files.iter().filter_map(|p| crate::util::mtime_ms(p)).max(), signed_in: auth::file_signed_in(dir) }
    }

    /// `~/.cursor/skills`, in your home whatever folder the account is kept in: the app and the
    /// command line read personal skills from there, not from `CURSOR_CONFIG_DIR`.
    fn skills_dir(&self, _account: &AccountCfg) -> Option<PathBuf> {
        Some(crate::util::home().join(SKILL_FOLDERS[0]))
    }

    /// The session's own folder's, its workspace: Cursor reads none above it.
    fn worktree_skills(&self, folders: &[PathBuf]) -> Vec<crate::skills::Root> {
        folders.first().map(|dir| SKILL_FOLDERS.iter().map(|f| skill_root(dir.join(f), false)).collect()).unwrap_or_default()
    }

    /// The skills Cursor ships, and the same folders in your home.
    fn account_skills(&self, _account: &AccountCfg) -> Vec<crate::skills::Root> {
        let home = crate::util::home();
        std::iter::once(skill_root(home.join(OWN_SKILLS), false)).chain(SKILL_FOLDERS.iter().map(|f| skill_root(home.join(f), true))).collect()
    }

    /// The command line runs a skill a prompt names as `/name` (its `findSkillReferences`), as a
    /// first prompt too, and finds only names of letters, digits, `-` and `_` that way. The app
    /// makes a skill of a `/name` picked from its box's menu, and nothing reaches its chats but
    /// what you paste there.
    fn skill_mention(&self, name: &str) -> Option<String> {
        let found = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        found.then(|| format!("/{name}"))
    }

    /// The command line starts a chat in a terminal; the app only in its own window, so without
    /// the command line (`missing_cli`) there's nowhere (start.rs `places_of`).
    fn places(&self, _account: &AccountCfg, _home: &Path) -> std::result::Result<Vec<crate::start::Place>, String> {
        Ok(vec![crate::start::Place::Terminal, crate::start::Place::Background])
    }

    /// The command line's chat opens in its terminal, or a new one that resumes it
    /// (`cursor-agent --resume`); a print run has it until it ends. The app's opens in Cursor's
    /// Agents window (`chat_link`).
    fn targets(&self, s: &Session, o: &crate::harness::Opens) -> Vec<crate::model::Target> {
        let who = o.who.clone();
        match s.surface {
            Surface::Cli => {
                let busy = s.live && s.pid.is_none();
                vec![o.terminal(s, if busy { format!("{who} · a run without a terminal has it open") } else { who }, busy)]
            }
            Surface::App => vec![o.way(s, "cursor", "app", "Open in Cursor".into(), format!("{who} · the chat, in Cursor's Agents window"), true, false)],
        }
    }

    fn open(&self, s: &Session, action: &str) -> anyhow::Result<()> {
        match action {
            "cursor" => open_chat(&s.id),
            other => anyhow::bail!("Unknown action {other:?}"),
        }
    }

    fn app_bundle(&self, action: &str) -> Option<&'static str> {
        (action == "cursor").then_some(APP_BUNDLE_ID)
    }

    /// Every chat's transcript, the app's and the command line's alike.
    fn search_files(&self, account: &AccountCfg, since: i64) -> Vec<(PathBuf, String, i64)> {
        let Ok(projects) = std::fs::read_dir(account.home_path().join("projects")) else { return Vec::new() };
        let mut out = Vec::new();
        for p in projects.flatten() {
            let Ok(chats) = std::fs::read_dir(p.path().join("agent-transcripts")) else { continue };
            for chat in chats.flatten() {
                let id = file_name(&chat.path());
                let path = chat.path().join(format!("{id}.jsonl"));
                if let Some(at) = crate::util::mtime_ms(&path).filter(|at| *at >= since) {
                    out.push((path, Session::key_for(Harness::Cursor, &account.name, &id), at));
                }
            }
        }
        out
    }

    /// As any harness read through its prose, but for what Cursor itself puts to its agent as a
    /// background task of its ends (`TASK_ENDED`), which is the session's own doing.
    fn turn_step(&self, line: &[u8], state: &mut crate::turns::State) -> Option<crate::turns::Came> {
        let (at, you, text) = self.prose(line)?;
        let came = crate::turns::from_prose(state, at, you, &text)?;
        Some(if text.trim_start().starts_with(TASK_ENDED) { crate::turns::Came { source: crate::turns::Source::Itself, kind: "task", text: String::new(), ..came } } else { came })
    }

    /// What you asked, and what the agent said.
    fn prose(&self, raw: &[u8]) -> Option<(i64, bool, String)> {
        if memchr::memmem::find(raw, br#""type":"text""#).is_none() {
            return None;
        }
        let v: Value = serde_json::from_slice(raw).ok()?;
        let said = match line(&v)? {
            Line::You { text, at } => (at.unwrap_or(0), true, text),
            Line::Agent { text, .. } => (0, false, text),
            Line::TurnEnded { .. } => return None,
        };
        (!said.2.is_empty()).then_some(said)
    }

    /// Codealong picks a new chat's id (`--new-session-id`, which takes a v4 UUID, as Codealong's
    /// are); the prompt goes as an argument, its attachments as paths whose folders are added
    /// (`--add-dir`, once each) so it reads them without asking. `--worktree` takes an optional
    /// name, so it goes after the prompt.
    fn start_in_terminal(&self, account: &AccountCfg, ask: &crate::harness::StartAsk) -> crate::harness::Typed {
        use crate::start::{FILES_VAR, IMAGES_VAR, PROMPT_VAR};
        let (has_images, _) = crate::attachments::kinds(ask.prompt);
        let has_files = crate::attachments::uses_files_dir(ask.prompt, ask.files_dir);
        let prompt = crate::attachments::expand_in(ask.prompt, ask.images_dir, ask.files_dir, crate::attachments::Style::Path);
        let prompt = prompt.trim();
        let mut input = format!("{} --new-session-id {}", cli_command(account), ask.session_id);
        let mut env = Vec::new();
        for (has, var, dir) in [(has_images, IMAGES_VAR, ask.images_dir), (has_files, FILES_VAR, ask.files_dir)] {
            if has {
                input.push_str(&format!(" --add-dir \"${var}\""));
                env.push((var.to_string(), dir.to_string_lossy().to_string()));
            }
        }
        if let Some(m) = ask.model {
            input.push_str(&format!(" --model '{m}'"));
        }
        if !prompt.is_empty() {
            input.push_str(&format!(" \"${PROMPT_VAR}\""));
            env.push((PROMPT_VAR.to_string(), crate::start::as_argument(prompt)));
        }
        if ask.worktree {
            input.push_str(" --worktree");
        }
        input.push('\n');
        crate::harness::Typed { input, env, key: Some(Session::key_for(Harness::Cursor, &account.name, ask.session_id)) }
    }

    fn makes_worktrees(&self) -> bool {
        true
    }

    fn models(&self, account: &AccountCfg) -> Vec<crate::start::ModelOption> {
        start_models(&account.home_path())
    }

    /// No `model_command`: the command line's `/model <id>` saves the pick as its default for
    /// every later start (`cli-config.json`), where a switch is for its session alone.
    fn takes_model(&self) -> bool {
        true
    }

    fn settings_path(&self, account: &AccountCfg) -> Option<PathBuf> {
        let home = account.home_path();
        let cli = home.join("cli-config.json");
        Some(if cli.is_file() { cli } else { home })
    }

    fn session_cwds(&self, home: &Path, since: i64) -> Vec<String> {
        let app = app_db(home).and_then(|p| crate::harness::open_database(&p)).and_then(|db| read_app_chats(&db, since, &HashSet::new()).ok()).unwrap_or_default();
        let cli = read_cli_chats(home, since, &HashSet::new(), &mut Metas::new()).into_iter().map(|c| Chat { cwd: cli_cwd(&c), ..c });
        app.into_iter().chain(cli).filter_map(|c| c.cwd).collect()
    }

    /// Usage is asked of Cursor's servers with the app's sign-in or the command line's (`auth.json`
    /// or the OS secret store).
    fn no_limits(&self, account: &AccountCfg) -> Option<&'static str> {
        (!self.polls_usage(account)).then_some("Codealong reads Cursor's usage with Cursor's sign-in, which this account doesn't have.")
    }

    fn polls_usage(&self, account: &AccountCfg) -> bool {
        let home = account.home_path();
        app_db(&home).is_some_and(|db| db.is_file())
            || auth::auth_file_paths(&home).iter().any(|p| p.is_file())
            || (file_name(&home) == ".cursor" && self.missing_cli(account, &crate::util::home()).is_none())
    }

    fn read_usage(&self, account: &AccountCfg, now: i64) -> crate::model::Usage {
        read_usage(account, now)
    }

    /// Privacy Mode, in the account's settings on Cursor's servers.
    fn training(&self, account: &AccountCfg) -> crate::training::Training {
        read_privacy(account)
    }

    /// Turns Privacy Mode on, as Cursor's Settings does.
    fn stop_training(&self, account: &AccountCfg) -> anyhow::Result<()> {
        stop_privacy(account)
    }

    /// The servers in its folder's `mcp.json` (`mcpServers`), which the app and its command line
    /// share. A server turned off in the app's settings is kept in its state database, not there,
    /// so it's listed still.
    fn mcp(&self, account: &AccountCfg) -> crate::mcp::Mcp {
        let file = account.home_path().join("mcp.json");
        match crate::mcp::json_file(&file) {
            Ok(v) => crate::mcp::Mcp::new(account, v.map(|v| crate::mcp::servers_in(&v["mcpServers"], &crate::util::tilde(&file))).unwrap_or_default(), None),
            Err(why) => crate::mcp::Mcp::new(account, Vec::new(), Some(why)),
        }
    }

    /// In the same `mcp.json`, as `{command, args}` under `mcpServers`.
    fn install_mcp_server(&self, account: &AccountCfg, server: &crate::mcp::Own, on: bool) -> anyhow::Result<bool> {
        crate::mcp::put_own_in(&account.home_path().join("mcp.json"), &["mcpServers"], server, on.then(|| server.entry()).as_ref())
    }

    fn records(&self, account: &AccountCfg, s: &Session) -> Vec<PathBuf> {
        match s.surface {
            Surface::App => app_db(&account.home_path()).into_iter().collect(),
            Surface::Cli => self.transcript(account, s).ok().into_iter().chain(self.chat_dir(account, s).map(|d| d.join(STORE_DB))).collect(),
        }
    }

    fn conversation(&self, ctx: &Ctx, s: &Session, before: Option<u64>, limit: usize) -> anyhow::Result<Page> {
        match s.surface {
            Surface::App => Ok(app_page(&self.app_database(ctx.account)?, &s.id, under_way(s), before, limit)),
            Surface::Cli => {
                let path = self.transcript(ctx.account, s)?;
                let page = crate::transcript::file_page(&path, transcript_items, before, limit)?;
                Ok(timed(page, s, before.is_none(), crate::util::mtime_ms(&path)))
            }
        }
    }

    fn conversation_after(&self, ctx: &Ctx, s: &Session, after: u64) -> anyhow::Result<Page> {
        match s.surface {
            Surface::App => Ok(app_newer(&self.app_database(ctx.account)?, &s.id, under_way(s), after)),
            Surface::Cli => {
                let path = self.transcript(ctx.account, s)?;
                Ok(timed(crate::transcript::file_newer(&path, transcript_items, after)?, s, true, crate::util::mtime_ms(&path)))
            }
        }
    }

    fn tool_output(&self, ctx: &Ctx, s: &Session, cursor: u64, n: u32) -> anyhow::Result<Option<codealong_peer::api::ToolOutput>> {
        match s.surface {
            Surface::App => Ok(app_tool_output(&self.app_database(ctx.account)?, &s.id, cursor, n)),
            Surface::Cli => Ok(None),
        }
    }

    fn conversation_at(&self, ctx: &Ctx, s: &Session, cursor: u64) -> anyhow::Result<Vec<crate::transcript::Item>> {
        match s.surface {
            Surface::App => Ok(app_items_at(&self.app_database(ctx.account)?, &s.id, cursor)),
            Surface::Cli => crate::transcript::file_at(&self.transcript(ctx.account, s)?, transcript_items, cursor),
        }
    }

    /// The command line's chat takes a prompt typed into its terminal, or a new terminal that
    /// resumes it; one a print run has open takes nothing until that ends, nor one whose chat
    /// isn't written yet (`Chat::unwritten`), whose terminal shows what the command line asks
    /// first, which a prompt typed there would answer. Nothing reaches the app's from outside:
    /// the app comes forward with the prompt on the clipboard.
    fn routes(&self, account: &AccountCfg, s: &Session) -> Vec<crate::send::Route> {
        match (s.surface, s.pid, s.live) {
            (Surface::Cli, Some(_), _) if self.chat_dir(account, s).is_none() => Vec::new(),
            (Surface::Cli, Some(pid), _) => vec![crate::send::Route::Type { pid }],
            (Surface::Cli, None, false) => vec![crate::send::Route::Resume],
            (Surface::Cli, None, true) => Vec::new(),
            _ => vec![OnClipboard { chat: s.id.clone() }.into()],
        }
    }

    /// `cursor-agent --resume <id> <prompt>` goes on with a chat in its terminal UI, on the
    /// model asked for, as a start is; without a prompt it opens on the chat and waits for one.
    fn resume(&self, account: &AccountCfg, s: &Session, ask: &crate::harness::StartAsk) -> anyhow::Result<(String, Vec<(String, String)>)> {
        use crate::start::{FILES_VAR, IMAGES_VAR, PROMPT_VAR};
        let (has_images, _) = crate::attachments::kinds(ask.prompt);
        let has_files = crate::attachments::uses_files_dir(ask.prompt, ask.files_dir);
        let prompt = crate::attachments::expand_in(ask.prompt, ask.images_dir, ask.files_dir, crate::attachments::Style::Path).trim().to_string();
        let mut input = format!("{} --resume {}", cli_command(account), s.id);
        let mut env = Vec::new();
        for (has, var, dir) in [(has_images, IMAGES_VAR, ask.images_dir), (has_files, FILES_VAR, ask.files_dir)] {
            if has {
                input.push_str(&format!(" --add-dir \"${var}\""));
                env.push((var.to_string(), dir.to_string_lossy().to_string()));
            }
        }
        if let Some(m) = ask.model {
            input.push_str(&format!(" --model '{m}'"));
        }
        if !prompt.is_empty() {
            input.push_str(&format!(" \"${PROMPT_VAR}\""));
            env.push((PROMPT_VAR.to_string(), crate::start::as_argument(&prompt)));
        }
        input.push('\n');
        Ok((input, env))
    }

    /// A command line chat goes on in a terminal, or one behind your windows; the command line
    /// can't go on with the app's.
    fn resumes_in(&self, place: crate::start::Place) -> bool {
        use crate::start::Place;
        matches!(place, Place::Terminal | Place::Background)
    }

    fn unconditionally_skips_permissions(&self, account: &AccountCfg, _place: crate::start::Place) -> bool {
        account.command.as_deref().is_some_and(|cmd| cmd.split_whitespace().any(|w| matches!(w, "--force" | "-f" | "--yolo")))
    }

    fn starts_skipping_permissions(&self, account: &AccountCfg, _cwd: &Path, _place: crate::start::Place) -> bool {
        if self.unconditionally_skips_permissions(account, _place) {
            return true;
        }
        let home = account.home_path();
        let perms = home.join("permissions.json");
        if perms.is_file() {
            let Ok(text) = std::fs::read_to_string(&perms) else { return true };
            if !text.trim().is_empty() && serde_json::from_str::<Value>(&text).is_err() {
                return true;
            }
        }
        if let Some(mode) = enforced_approval(&home) {
            return mode == "unrestricted";
        }
        let cli_cfg = home.join("cli-config.json");
        if cli_cfg.is_file() {
            let Ok(text) = std::fs::read_to_string(&cli_cfg) else { return true };
            if !text.trim().is_empty() {
                let Ok(v) = serde_json::from_str::<Value>(&text) else { return true };
                let unrestricted = v.get("approvalMode").and_then(Value::as_str) == Some("unrestricted")
                    || v.get("mode").and_then(Value::as_str) == Some("auto-run")
                    || (v.get("autoRun").and_then(Value::as_bool) == Some(true) && v.get("fullAutoRun").and_then(Value::as_bool) == Some(true))
                    || v.pointer("/permissions/allow").and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| matches!(x.as_str(), Some("*" | "Shell(*)"))));
                if unrestricted {
                    return true;
                }
            }
        }
        app_db(&home).and_then(|p| crate::harness::open_database(&p)).is_some_and(|db| read_auto_run(&db).agent == Some("unrestricted"))
    }

    /// What a chat waits on you to allow or answer. An app chat's is answered in the app:
    /// nothing outside takes an answer. The command line writes nothing down while its prompt is
    /// up, so a command line chat's is read off its terminal (`Asked`), and answered there with
    /// its keys (`answer`).
    fn pending(&self, ctx: &Ctx, s: &Session) -> Option<crate::harness::Pending> {
        if s.surface == Surface::Cli {
            let read_at = Instant::now();
            let text = screen_in(s.pid?, Path::new(&s.cwd))?;
            seen(&s.key, &text, read_at);
            return asked_on(&text).map(|a| a.pending());
        }
        let open = self.app_open(ctx.account, s);
        let c = open.iter().find(|c| c.waits).or(open.first())?.clone();
        Some(crate::harness::Pending { id: c.id, label: c.label, input: Some(clip_input(&c.input)).filter(|i| !i.is_empty()), cannot: Some("Cursor asks in its own window; answer it there.".into()), ..Default::default() })
    }

    /// The command line's prompt, with its keys, once it's still the one up: `y` runs it once,
    /// Tab adds it to the allowlist where the prompt offers that, and `n` skips it
    /// (`skip`). The turn goes on after a skip, the agent told the call was rejected.
    fn answer(&self, _ctx: &Ctx, s: &Session, id: &str, answer: crate::harness::Answer) -> anyhow::Result<String> {
        use crate::harness::Answer;
        use crate::launch::{press_all, Key, Press};
        let mut answered = ANSWERING.lock().unwrap_or_else(|e| e.into_inner());
        let (pid, asked) = asked_now(s, id)?;
        if !answered.open(&s.key, &asked) {
            anyhow::bail!("It's still taking the answer it was just given: look again in a moment.");
        }
        let cwd = Path::new(&s.cwd);
        match answer {
            Answer::Allow => press_all(pid, cwd, &[Press::Key(Key::Keys("y"))])?,
            Answer::Always if asked.always.is_some() => press_all(pid, cwd, &[Press::Key(Key::Tab)])?,
            Answer::Always => anyhow::bail!("Cursor's prompt offers no allowing from now on for this: allow it once."),
            Answer::Deny => skip(pid, cwd, &asked, None)?,
        }
        answered.answered(&s.key, &asked, || screen_in(pid, cwd), SETTLE_WAIT);
        Ok(match answer {
            Answer::Deny => format!("Skipped {}; it goes on without it.", asked.label()),
            Answer::Always => format!("Allowed {}, and calls like it from now on.", asked.label()),
            Answer::Allow => format!("Allowed {}.", asked.label()),
        })
    }

    /// A skip goes on with its turn, the agent told the call was rejected.
    fn deny_stops(&self, _id: &str) -> bool {
        false
    }

    /// A command's prompt takes words with its skip; a web search's skips at once, so words for
    /// it are sent after.
    fn deny_saying(&self, _ctx: &Ctx, s: &Session, id: &str, words: &str) -> anyhow::Result<Option<String>> {
        let mut answered = ANSWERING.lock().unwrap_or_else(|e| e.into_inner());
        let (pid, asked) = asked_now(s, id)?;
        if !asked.tells {
            return Ok(None);
        }
        if !answered.open(&s.key, &asked) {
            anyhow::bail!("It's still taking the answer it was just given: look again in a moment.");
        }
        let cwd = Path::new(&s.cwd);
        skip(pid, cwd, &asked, Some(words))?;
        answered.answered(&s.key, &asked, || screen_in(pid, cwd), SETTLE_WAIT);
        Ok(Some(format!("Skipped {} and told it what to do instead.", asked.label())))
    }

    /// A web search, which reviews look things up with: the command line asks before each,
    /// whatever its approval mode short of Run Everything.
    fn allow_for_review(&self, _ctx: &Ctx, s: &Session) -> anyhow::Result<Option<String>> {
        let mut answered = ANSWERING.lock().unwrap_or_else(|e| e.into_inner());
        let Some(pid) = s.pid.filter(|_| s.surface == Surface::Cli) else { return Ok(None) };
        let cwd = Path::new(&s.cwd);
        let Some(asked) = asked_in(pid, cwd).filter(|a| a.searches() && answered.open(&s.key, a)) else { return Ok(None) };
        crate::launch::press_all(pid, cwd, &[crate::launch::Press::Key(crate::launch::Key::Keys("y"))])?;
        answered.answered(&s.key, &asked, || screen_in(pid, cwd), SETTLE_WAIT);
        Ok(Some(format!("Allowed {}.", asked.label())))
    }

    fn open_calls(&self, ctx: &Ctx, s: &Session) -> Vec<String> {
        match s.surface {
            Surface::App => self.app_open(ctx.account, s).into_iter().map(|c| c.input).collect(),
            Surface::Cli => Vec::new(),
        }
    }

    /// The app's database, and each command line chat's.
    fn databases(&self) -> &'static [&'static str] {
        &[STATE_DB, STORE_DB]
    }

    fn reader(&self, wake: crate::harness::Wake) -> Box<dyn crate::harness::Reader> {
        Box::new(Reader { wake: Some(wake), ..Reader::default() })
    }
}

impl crate::harness::Base for Cursor {
    fn harness(&self) -> Harness {
        Harness::Cursor
    }
}

impl crate::harness::Conversation for Cursor {}
impl crate::harness::Approvals for Cursor {}
impl crate::harness::Sending for Cursor {}
impl crate::harness::Resuming for Cursor {}
impl crate::harness::Switching for Cursor {}
impl crate::harness::Stopping for Cursor {}
impl crate::harness::Processes for Cursor {}
impl crate::harness::Permissions for Cursor {}
impl crate::harness::Forks for Cursor {}
impl crate::harness::Sides for Cursor {}
impl crate::harness::Renaming for Cursor {}
impl crate::harness::Archiving for Cursor {}
impl crate::harness::Schedules for Cursor {}
impl crate::harness::Starting for Cursor {}
impl crate::harness::Models for Cursor {}
impl crate::harness::Accounts for Cursor {}
impl crate::harness::Limits for Cursor {}
impl crate::harness::Training for Cursor {}
impl crate::harness::Skills for Cursor {}
impl crate::harness::Installing for Cursor {}
impl crate::harness::Search for Cursor {}
impl crate::harness::Ledger for Cursor {}
impl crate::harness::Links for Cursor {}
impl crate::harness::Chrome for Cursor {}

/// The desktop app's `cursorAuth/cachedEmail` from `state.vscdb`, when present and plausible.
pub(super) fn app_email(home: &Path) -> Option<String> {
    let db = app_db(home).and_then(|p| crate::harness::open_database(&p))?;
    let email = db.query_row("SELECT CAST(value AS TEXT) FROM ItemTable WHERE key = 'cursorAuth/cachedEmail'", [], |r| r.get::<_, String>(0)).ok()?;
    let email = email.trim().to_string();
    email.contains('@').then_some(email)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::Adapter as _;
    use serde_json::json;

    /// The app's tables as 3.22 makes them, with a chat in each state: one generating with a
    /// call waiting to be allowed, one done in a worktree the app made, an empty one a new
    /// window made, a draft, a subagent's, and an old one.
    fn app_fixture() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);
             CREATE TABLE cursorDiskKV (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);
             CREATE TABLE composerHeaders (composerId TEXT PRIMARY KEY, workspaceId TEXT, createdAt INTEGER, lastUpdatedAt INTEGER, isArchived INTEGER, isSubagent INTEGER, recency INTEGER, checkpointAt INTEGER, value TEXT, subagentTypeName TEXT);",
        )
        .unwrap();
        let header = |id: &str, created: i64, updated: Option<i64>, subagent: i64, value: Value| {
            db.execute("INSERT INTO composerHeaders (composerId, workspaceId, createdAt, lastUpdatedAt, isArchived, isSubagent, value) VALUES (?1, 'w', ?2, ?3, 0, ?4, ?5)", rusqlite::params![id, created, updated, subagent, value.to_string()]).unwrap();
        };
        let folder = |p: &str| json!({ "id": "w", "uri": { "fsPath": p } });
        let repos = json!([{ "repoPath": "/Users/me/app", "branches": [{ "branchName": "old", "lastInteractionAt": 1 }, { "branchName": "fix-build", "lastInteractionAt": 9 }] }]);
        header("c1", 1_000, Some(5_000), 0, json!({ "type": "head", "name": "Fix the build", "hasBlockingPendingActions": true, "workspaceIdentifier": folder("/Users/me/app/"), "trackedGitRepos": repos }));
        header("c2", 1_000, Some(4_000), 0, json!({ "type": "head", "name": "Explain auth", "workspaceIdentifier": folder("/Users/me/api") }));
        header("empty", 3_000, None, 0, json!({ "type": "head", "workspaceIdentifier": folder("/Users/me/app") }));
        header("draft", 3_000, Some(3_500), 0, json!({ "type": "head", "name": "Half typed", "isDraft": true }));
        header("task-1", 3_000, None, 1, json!({ "type": "head", "name": "Subagent" }));
        header("old", 10, Some(20), 0, json!({ "type": "head", "name": "Old", "workspaceIdentifier": folder("/Users/me/app") }));
        let kv = |key: String, value: Value| {
            db.execute("INSERT INTO cursorDiskKV (key, value) VALUES (?1, ?2)", rusqlite::params![key, value.to_string()]).unwrap();
        };
        // Cursor's list of the models it offers, as its settings keep it.
        let models = json!({
            "availableDefaultModels2": [
                { "name": "default", "clientDisplayName": "Auto", "defaultOn": true },
                { "name": "grok-4.7", "clientDisplayName": "Grok 4.7", "defaultOn": true },
                { "name": "gpt-5.5", "clientDisplayName": "" },
                { "name": "kimi-k3", "clientDisplayName": "Kimi K3", "defaultOn": false },
                { "name": "glm-5.2", "clientDisplayName": "GLM 5.2", "defaultOn": false },
                { "name": "muse-spark-1.3", "clientDisplayName": "Muse Spark 1.3", "defaultOn": true }
            ],
            "aiSettings": { "modelOverrideEnabled": ["kimi-k3"], "modelOverrideDisabled": ["muse-spark-1.3"] }
        });
        db.execute("INSERT INTO ItemTable (key, value) VALUES ('src.vs.platform.reactivestorage.browser.reactiveStorageServiceImpl.persistentStorage.applicationUser', ?1)", [models.to_string()]).unwrap();
        let order = |ids: &[(&str, i64)]| ids.iter().map(|(id, t)| json!({ "bubbleId": id, "type": t })).collect::<Vec<_>>();
        kv("composerData:c1".into(), json!({ "status": "generating", "lastUpdatedAt": 6_000, "name": "Fix the build", "hasBlockingPendingActions": true, "modelConfig": { "modelName": "claude-4.5-sonnet", "selectedModels": [{ "modelId": "grok-4.7", "parameters": [{ "id": "context", "value": "256k" }, { "id": "reasoning_effort", "value": "high" }, { "id": "fast", "value": "true" }] }] }, "fullConversationHeadersOnly": order(&[("u1", 1), ("a1", 2), ("t1", 2), ("t2", 2)]) }));
        kv("composerData:c2".into(), json!({ "status": "completed", "lastUpdatedAt": 4_000, "modelConfig": { "modelName": "default" }, "gitWorktree": { "worktreePath": "/Users/me/.cursor/worktrees/api/sky", "branchName": "sky" }, "fullConversationHeadersOnly": order(&[("u1", 1), ("a1", 2)]) }));
        let bubble = |chat: &str, id: &str, v: Value| kv(format!("bubbleId:{chat}:{id}"), v);
        bubble("c1", "u1", json!({ "type": 1, "bubbleId": "u1", "text": "Fix the build", "createdAt": "2026-09-02T23:21:44.459Z" }));
        bubble("c1", "a1", json!({ "type": 2, "bubbleId": "a1", "text": "I'll run the tests first.", "createdAt": "2026-09-02T23:21:50.000Z" }));
        let ran = json!({ "name": "run_terminal_command_v2", "toolCallId": "tool_1", "status": "completed", "params": json!({ "command": "cd /Users/me/app && cargo test", "cwd": "/Users/me/app" }).to_string(), "result": json!({ "output": "2 failed\n", "rejected": false }).to_string(), "additionalData": { "status": "success" } });
        bubble("c1", "t1", json!({ "type": 2, "bubbleId": "t1", "createdAt": "2026-09-02T23:22:00.000Z", "toolFormerData": ran }));
        let asks = json!({ "name": "run_terminal_command_v2", "toolCallId": "tool_2", "status": "loading", "params": json!({ "command": "rm -rf target", "cwd": "/Users/me/app" }).to_string(), "additionalData": { "blockReason": "Not in allowlist: rm", "reviewData": { "status": "Requested" } } });
        bubble("c1", "t2", json!({ "type": 2, "bubbleId": "t2", "createdAt": "2026-09-02T23:23:00.000Z", "toolFormerData": asks }));
        bubble("c2", "u1", json!({ "type": 1, "bubbleId": "u1", "text": "How does auth work?", "createdAt": "2026-09-01T10:00:00.000Z" }));
        bubble("c2", "a1", json!({ "type": 2, "bubbleId": "a1", "text": "Sessions are cookies.\n\nThat's all.", "createdAt": "2026-09-01T10:00:05.000Z" }));
        db
    }

    fn read(db: &Connection) -> Vec<Chat> {
        let mut rows = read_app_chats(db, 1_000, &HashSet::new()).unwrap();
        let now = written(db, &rows.iter().map(|c| c.id.as_str()).collect::<Vec<_>>());
        for c in &mut rows {
            refresh(db, c);
            let w = &now[&c.id];
            (c.model, c.effort) = (w.model.clone(), w.effort.clone());
        }
        rows
    }

    #[test]
    fn lists_the_apps_chats_but_not_empty_ones_drafts_or_subagents() {
        let db = app_fixture();
        let rows = read_app_chats(&db, 1_000, &HashSet::new()).unwrap();
        assert_eq!(rows.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["c1", "c2"]);
        let c = &rows[0];
        assert_eq!((c.title.as_deref(), c.cwd.as_deref(), c.branch.as_deref(), c.blocking), (Some("Fix the build"), Some("/Users/me/app"), Some("fix-build"), true));
        // A pinned one comes however old it is.
        let kept = read_app_chats(&db, 1_000, &HashSet::from(["old".to_string()])).unwrap();
        assert!(kept.iter().any(|c| c.id == "old"));
    }

    #[test]
    fn reads_where_a_chat_stands_from_its_composer_data() {
        let db = app_fixture();
        let rows = read(&db);
        let (c1, c2) = (&rows[0], &rows[1]);
        assert!(c1.generating() && c1.blocking);
        // Its latest message, not `lastUpdatedAt`, which is when the last prompt was sent.
        assert_eq!((c1.last_updated, c1.messages), (parse_rfc3339_ms("2026-09-02T23:23:00.000Z").unwrap(), 4));
        // The model it's on is the one its picker selected, as the app reads it, over the name an
        // older Cursor left beside it, and its effort is that model's.
        assert_eq!((c1.model.as_deref(), c1.effort.as_deref()), (Some("grok-4.7"), Some("high")));
        assert!(c1.written > 0);
        assert_eq!(written(&db, &["c1", "c2", "nope"]).get("c1").map(|w| w.length), Some(c1.written));
        assert_eq!(c1.tail.first_prompt.as_deref(), Some("Fix the build"));
        assert_eq!(c1.tail.last_text.as_deref(), Some("I'll run the tests first."));
        assert_eq!(c1.tail.last_tool.as_deref(), Some("Run · `rm -rf target`"));
        assert_eq!(c1.tail.open.len(), 1);
        assert!(c1.tail.open[0].waits && c1.tail.open[0].id == "tool_2");
        // Each command a vote for where it works.
        assert_eq!(c1.tail.work, ["/Users/me/app", "/Users/me/app"]);
        // A worktree the app made for the chat is where it works; one on Auto has no effort.
        assert_eq!((c2.status.as_str(), c2.cwd.as_deref(), c2.branch.as_deref()), ("completed", Some("/Users/me/.cursor/worktrees/api/sky"), Some("sky")));
        assert_eq!((c2.model.as_deref(), c2.effort.as_deref()), (Some("default"), None));
        assert_eq!(c2.tail.last_prompt_at, parse_rfc3339_ms("2026-09-01T10:00:00.000Z"));
        assert!(c2.tail.open.is_empty() && c2.tail.error.is_none());
    }

    #[test]
    fn says_a_model_and_its_effort_as_cursors_picker_does() {
        let db = app_fixture();
        let names = model_names(&db);
        assert_eq!(names.get("grok-4.7").map(String::as_str), Some("Grok 4.7"));
        // A model the list doesn't name, or names with nothing, goes by its id; Auto by its name.
        assert_eq!(["grok-4.7", "default", "gpt-5.5", "composer-9"].map(|m| model_name(m, &names)), ["Grok 4.7", "Auto", "gpt-5.5", "composer-9"]);
        assert_eq!(model_name("default", &HashMap::new()), "Auto");
        // Each model calls its effort by a name of its own; a thinking switch isn't one.
        let selected = |parameters: Value| json!({ "modelId": "m", "parameters": parameters });
        assert_eq!(effort_of(&selected(json!([{ "id": "thinking", "value": "true" }, { "id": "effort", "value": "max" }]))).as_deref(), Some("max"));
        assert_eq!(effort_of(&selected(json!([{ "id": "context", "value": "272k" }, { "id": "reasoning", "value": "extra-high" }]))).as_deref(), Some("extra-high"));
        assert_eq!(effort_of(&selected(json!([{ "id": "thinking", "value": "true" }, { "id": "fast", "value": "false" }]))), None);
        assert_eq!(effort_of(&selected(json!([]))), None);
        assert_eq!(effort_of(&Value::Null), None);
    }

    /// A switch between two models, or two levels, of one length leaves composerData as long as
    /// it was, so the reader's shortcut keeps what it read; what `written` says changes all the same.
    #[test]
    fn a_switch_of_model_or_effort_of_one_length_shows() {
        let db = app_fixture();
        let before = written(&db, &["c1"])["c1"].clone();
        let data: String = db.query_row("SELECT CAST(value AS TEXT) FROM cursorDiskKV WHERE key = 'composerData:c1'", [], |r| r.get(0)).unwrap();
        let switched = data.replace("\"grok-4.7\"", "\"grok-4.6\"").replace("\"high\"", "\"xlow\"");
        db.execute("UPDATE cursorDiskKV SET value = ?1 WHERE key = 'composerData:c1'", [&switched]).unwrap();
        let after = written(&db, &["c1"])["c1"].clone();
        assert_eq!(after.length, before.length);
        assert_eq!((after.model.as_deref(), after.effort.as_deref()), (Some("grok-4.6"), Some("xlow")));
    }

    /// A start offers what Cursor's picker shows, in its order: on by default or turned on, not
    /// turned off, Auto by the command line's name for it.
    #[test]
    fn a_start_offers_the_models_cursors_picker_shows() {
        let db = app_fixture();
        let offered: Vec<(String, bool)> = offered_models(&db).into_iter().map(|m| (m.id, m.shown)).collect();
        assert_eq!(offered, [("default".into(), true), ("grok-4.7".into(), true), ("kimi-k3".into(), true), ("glm-5.2".into(), false), ("muse-spark-1.3".into(), false)]);
        // The ones it hides are still named.
        assert_eq!(model_names(&db).get("glm-5.2").map(String::as_str), Some("GLM 5.2"));
        let dir = std::env::temp_dir().join(format!("codealong-cursor-models-{}", std::process::id()));
        let db_path = crate::os::dirs::app_data(&dir, "Cursor", "Cursor", "Roaming/Cursor").join("User/globalStorage").join(STATE_DB);
        std::fs::create_dir_all(db_path.parent().unwrap()).unwrap();
        db.execute("VACUUM INTO ?1", [db_path.to_string_lossy()]).unwrap();
        let listed: Vec<(String, String)> = start_models(&dir.join(".cursor")).into_iter().map(|m| (m.id, m.label)).collect();
        assert_eq!(listed, [("auto".into(), "Auto".into()), ("grok-4.7".into(), "Grok 4.7".into()), ("kimi-k3".into(), "Kimi K3".into())]);
        assert!(Cursor.takes_model() && Cursor.model_command().is_none(), "a running chat isn't switched: /model saves a default");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_app_chat_opens_by_its_link() {
        assert_eq!(chat_link("f39bf436-feba-4354-8eeb-904485dac943"), "cursor://anysphere.cursor-deeplink/agent?id=f39bf436-feba-4354-8eeb-904485dac943");
    }

    #[test]
    fn pages_an_app_chats_conversation() {
        let db = app_fixture();
        let page = app_page(&db, "c1", true, None, 50);
        let kinds: Vec<&str> = page.items.iter().map(|i| i.kind).collect();
        assert_eq!(kinds, ["you", "agent", "tool", "tool"]);
        let run = &page.items[2];
        assert_eq!(run.text, "Run · `cd /Users/me/app && cargo test`");
        assert_eq!((run.input.as_deref(), run.output.as_deref(), run.shell, run.cwd.as_deref()), (Some("cd /Users/me/app && cargo test"), Some("2 failed"), true, Some("/Users/me/app")));
        assert_eq!(page.items[0].at, parse_rfc3339_ms("2026-09-02T23:21:44.459Z").unwrap());
        assert_eq!(page.items.iter().map(|i| i.cursor).collect::<Vec<_>>(), [1, 2, 3, 4]);
        // Still generating: its last message is read again by the next read on.
        assert_eq!((page.before, page.after), (None, 3));
        let newer = app_newer(&db, "c1", true, page.after);
        assert_eq!((newer.items.len(), newer.items[0].cursor, newer.after), (1, 4, 3));
        assert_eq!(app_newer(&db, "c1", false, 3).after, 4);
        // Back from the fourth message, two items at a time: the newest two before it.
        let back = app_page(&db, "c1", false, Some(3), 2);
        assert_eq!(back.items.iter().map(|i| i.kind).collect::<Vec<_>>(), ["agent", "tool"]);
        assert_eq!(back.before, Some(1));
        let first = app_page(&db, "c1", false, back.before, 2);
        assert_eq!((first.items[0].kind, first.before), ("you", None));
        let last = app_page(&db, "c1", false, None, 1);
        assert_eq!((last.items.len(), last.before, last.after), (1, Some(3), 4));
    }

    #[test]
    fn says_each_call_as_a_line() {
        let label = |t: Value| call(&t).label;
        assert_eq!(label(json!({ "name": "read_file_v2", "params": "{\"targetFile\":\"/a/src/main.rs\"}" })), "Read · `main.rs`");
        assert_eq!(label(json!({ "name": "edit_file_v2", "params": "{\"relativeWorkspacePath\":\"/a/src/lib.rs\"}" })), "Edit · `lib.rs`");
        assert_eq!(label(json!({ "name": "ripgrep_raw_search", "params": "{\"pattern\":\"fn main\",\"path\":\"/a\"}" })), "Search · fn main");
        assert_eq!(label(json!({ "name": "web_search", "params": "{\"searchTerm\":\"tauri panels\"}" })), "Search the web · tauri panels");
        let navigate = json!({ "name": "mcp-cursor-ide-browser-browser_navigate", "rawArgs": { "providerIdentifier": "cursor-ide-browser", "toolName": "browser_navigate", "args": { "url": "https://example.com" } } });
        assert_eq!(label(navigate), "cursor-ide-browser · browser_navigate");
        assert_eq!(label(json!({ "name": "mcp--", "rawArgs": {} })), "MCP tool");
        assert_eq!(label(json!({ "name": "set_active_branch" })), "Set active branch");
        assert_eq!(label(json!({ "name": "ask_question", "params": "{\"title\":\"Which database?\"}" })), "Ask · Which database?");
        // An edit is work where it writes; a read isn't.
        assert_eq!(call(&json!({ "name": "edit_file_v2", "params": "{\"relativeWorkspacePath\":\"/a/src/lib.rs\"}" })).work.as_deref(), Some("/a/src/lib.rs"));
        assert_eq!(call(&json!({ "name": "read_file_v2", "params": "{\"targetFile\":\"/b/x.rs\"}" })).work, None);
        // A read and an edit name their file for their line to open; a search and a delete don't.
        assert_eq!(call(&json!({ "name": "read_file_v2", "params": "{\"targetFile\":\"/b/x.rs\"}" })).file.as_deref(), Some("/b/x.rs"));
        assert_eq!(call(&json!({ "name": "edit_file_v2", "params": "{\"relativeWorkspacePath\":\"/a/src/lib.rs\"}" })).file.as_deref(), Some("/a/src/lib.rs"));
        assert_eq!(call(&json!({ "name": "ripgrep_raw_search", "params": "{\"pattern\":\"fn main\",\"path\":\"/a\"}" })).file, None);
        assert_eq!(call(&json!({ "name": "delete_file", "params": "{\"targetFile\":\"/a/old.rs\"}" })).file, None);
        // A name that ends in a space is the same file in the label and the link.
        let spaced = call(&json!({ "name": "read_file_v2", "params": "{\"targetFile\":\"/tmp/notes \"}" }));
        assert_eq!((spaced.label.as_str(), spaced.file.as_deref()), ("Read · `notes `", Some("/tmp/notes ")));
        // Turned down at its prompt.
        assert!(call(&json!({ "name": "switch_mode", "status": "cancelled", "userDecision": "rejected" })).failed);
        let asked = call(&json!({ "name": "ask_question", "status": "loading", "additionalData": { "status": "pending" } }));
        assert!(asked.open && asked.waits);
    }

    #[test]
    fn reads_the_transcript_both_write() {
        let dir = crate::fixtures::scratch("cursor-transcript");
        let path = dir.join("c.jsonl");
        let lines = [
            json!({ "role": "user", "message": { "content": [{ "type": "text", "text": "<timestamp>Wednesday, Sep 2, 2026, 4:21 PM (UTC-7)</timestamp>\n<user_query>\nFix the build\n</user_query>" }] } }),
            json!({ "role": "assistant", "message": { "content": [{ "type": "text", "text": "Running the tests." }, { "type": "tool_use", "name": "Shell", "input": { "command": "cargo test", "cwd": "/Users/me/app" } }, { "type": "tool_use", "name": "Read", "input": { "path": "/Users/me/app/src/lib.rs" } }] } }),
            json!({ "type": "turn_ended", "status": "success" }),
            json!({ "role": "user", "message": { "content": [{ "type": "text", "text": "<user_query>\nAnd the docs\n</user_query>" }] } }),
        ];
        std::fs::write(&path, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        let tail = transcript_tail(&path, Some("/Users/me/app"));
        assert_eq!(tail.first_prompt.as_deref(), Some("Fix the build"));
        assert_eq!(tail.last_tool.as_deref(), Some("Read · `lib.rs`"));
        assert!(tail.turn_open, "a prompt after the last turn ended");
        assert_eq!(tail.work, ["/Users/me/app"]);
        let page = crate::transcript::file_page(&path, transcript_items, None, 50).unwrap();
        let kinds: Vec<&str> = page.items.iter().map(|i| i.kind).collect();
        assert_eq!(kinds, ["you", "agent", "tool", "tool", "you"]);
        assert_eq!(page.items[0].text, "Fix the build");
        assert_eq!(page.items[0].at, parse_rfc3339_ms("2026-09-02T16:21:00-07:00").unwrap());
        assert_eq!(page.items[2].text, "Run · `cargo test`");
        assert!(page.items[2].shell);
        assert_eq!(Cursor.prose(lines[0].to_string().as_bytes()).map(|(_, you, t)| (you, t)), Some((true, "Fix the build".to_string())));
        assert_eq!(Cursor.prose(lines[2].to_string().as_bytes()), None);
    }

    /// Cursor writes lines of its own as prompts of yours: its list of subagents and tools before a
    /// prompt, and a time alone before it tells its agent a background task ended. They aren't
    /// shown as yours, counted as yours, or taken for a prompt that opens a turn.
    #[test]
    fn leaves_out_the_lines_cursor_writes_as_yours() {
        let dir = crate::fixtures::scratch("cursor-own-lines");
        let path = dir.join("c.jsonl");
        let user = |text: &str| json!({ "role": "user", "message": { "content": [{ "type": "text", "text": text }] } });
        let said = |text: &str| json!({ "role": "assistant", "message": { "content": [{ "type": "text", "text": text }] } });
        let tools = user("<available_subagent_types>\nAvailable subagent_types and a quick description of what they do:\n- generalPurpose: General-purpose agent\n</available_subagent_types>\n\n<dynamic_tools>\n</dynamic_tools>");
        let time = user("<timestamp>Saturday, Nov 28, 2026, 3:07 PM (UTC-8)</timestamp>");
        let lines = [
            user("<timestamp>Saturday, Nov 28, 2026, 2:57 PM (UTC-8)</timestamp>\n<user_query>\nReview pull request #7 in kestrel/atlas\n</user_query>"),
            said("Reading the diff."),
            tools.clone(),
            user("<timestamp>Saturday, Nov 28, 2026, 3:01 PM (UTC-8)</timestamp>\n<user_query>\nAnd the tests\n</user_query>"),
            said("Nothing worth raising."),
            time.clone(),
            time.clone(),
            user("<timestamp>Saturday, Nov 28, 2026, 3:07 PM (UTC-8)</timestamp>\n\n<user_query>Briefly inform the user about the task result and perform any follow-up actions (if needed).</user_query>"),
            said("Verdict: approve"),
            json!({ "type": "turn_ended", "status": "success" }),
        ];
        std::fs::write(&path, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        let page = crate::transcript::file_page(&path, transcript_items, None, 50).unwrap();
        let shown: Vec<(&str, &str)> = page.items.iter().map(|i| (i.kind, i.text.as_str())).collect();
        assert_eq!(shown, [
            ("you", "Review pull request #7 in kestrel/atlas"),
            ("agent", "Reading the diff."),
            ("you", "And the tests"),
            ("agent", "Nothing worth raising."),
            ("you", "Briefly inform the user about the task result and perform any follow-up actions (if needed)."),
            ("agent", "Verdict: approve"),
        ]);
        for own in [&tools, &time] {
            assert_eq!(Cursor.prose(own.to_string().as_bytes()), None, "{own}");
        }
        // Written after its turn ended, a line of Cursor's own opens no turn.
        std::fs::write(&path, [&lines[0], &lines[1], &lines[9], &tools, &time].iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        assert!(!transcript_tail(&path, None).turn_open);
        // A prompt without a time, and one of only an image, are still yours.
        assert_eq!(Cursor.prose(user("<user_query>\nAnd the docs\n</user_query>").to_string().as_bytes()).map(|(_, you, t)| (you, t)), Some((true, "And the docs".to_string())));
        assert!(!cursors_own(""));
    }

    /// The command line's transcript keeps a time only for each prompt, the minute it was written
    /// in: what came after it is dated by its prompt, never 0, so a review is read as written after
    /// it was asked for whatever second that was, and the turn before's reply isn't taken for an
    /// answer to a prompt sent later in its minute (`session wait`); the record's last line, when
    /// it was last written, as a turn that gave up hours later ended.
    #[test]
    fn dates_what_the_transcript_keeps_no_time_for() {
        let dir = crate::fixtures::scratch("cursor-times");
        let path = dir.join("c.jsonl");
        let minute = parse_rfc3339_ms("2026-10-28T19:26:00-07:00").unwrap();
        let prompt = json!({ "role": "user", "message": { "content": [{ "type": "text", "text": "<timestamp>Wednesday, Oct 28, 2026, 7:26 PM (UTC-7)</timestamp>\n<user_query>\nReview pull request #7 in kestrel/atlas\n</user_query>" }] } });
        let calls = json!({ "role": "assistant", "message": { "content": [{ "type": "text", "text": "Reading the diff." }, { "type": "tool_use", "name": "Read", "input": { "path": "/Users/me/atlas/pr-7.diff" } }] } });
        let said = |text: &str| json!({ "role": "assistant", "message": { "content": [{ "type": "text", "text": text }] } });
        let write = |lines: &[&Value]| std::fs::write(&path, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        let s = Session { last_prompt_at: minute, started_at: Some(minute - 3_600_000), ..crate::fixtures::session("cursor:cursor:atlas") };
        let times = |page: &Page| page.items.iter().map(|i| (i.kind, i.at)).collect::<Vec<_>>();
        let read = || crate::transcript::file_page(&path, transcript_items, None, 50).unwrap();
        let reply_after = crate::autoreview::reply_after;

        write(&[&prompt, &calls, &said("Two problems."), &said("Both in `a.rs`."), &json!({ "type": "turn_ended", "status": "success" })]);
        let page = timed(read(), &s, true, Some(minute + 50_000));
        assert_eq!(times(&page), [("you", minute), ("agent", minute), ("tool", minute), ("agent", minute), ("agent", minute + 50_000)]);
        let asked = minute + 36_166;
        assert_eq!(reply_after(&page.items, asked, s.last_prompt_at).as_deref(), Some("Two problems.\n\nBoth in `a.rs`."));
        assert_eq!(reply_after(&page.items, minute + 60_005, s.last_prompt_at), None, "an earlier turn's");
        // The turn before's, written at 19:26:20, while a prompt sent at 19:26:30 hasn't reached
        // the record: nothing of it is dated after that prompt, as `session wait` asks of a reply.
        let before = timed(read(), &s, true, Some(minute + 20_000));
        assert!(before.items.iter().all(|i| i.at < minute + 30_000), "{:?}", times(&before));
        assert_eq!(reply_after(&before.items, minute + 30_000, s.last_prompt_at), None);

        // An error hours after anything else was written.
        let five_hours = minute + 5 * 3_600_000;
        write(&[&prompt, &calls, &json!({ "type": "turn_ended", "status": "error", "error": "Agent turn stopped after repeated resume attempts made no progress" })]);
        assert_eq!(times(&timed(read(), &s, true, Some(five_hours))), [("you", minute), ("agent", minute), ("tool", minute), ("note", five_hours)]);
        assert_eq!(times(&timed(read(), &s, false, Some(five_hours))).last(), Some(&("note", minute)), "a page that doesn't end the record");

        // A page without the prompt: the session's last, where the page ends the record; else what
        // the page before its first prompt can only say, the session's start.
        let tail = crate::transcript::file_page(&path, transcript_items, None, 1).unwrap();
        assert_eq!(times(&timed(tail, &s, true, Some(five_hours))), [("note", five_hours)]);
        let calls_only = crate::transcript::file_page(&path, transcript_items, None, 3).unwrap();
        assert_eq!(times(&timed(calls_only.clone(), &s, true, Some(five_hours)))[..2], [("agent", minute), ("tool", minute)]);
        assert_eq!(times(&timed(calls_only, &s, false, None))[..2], [("agent", minute - 3_600_000), ("tool", minute - 3_600_000)]);
    }

    #[test]
    fn says_why_a_turn_stopped_in_cursors_words() {
        let dir = crate::fixtures::scratch("cursor-turn-error");
        let path = dir.join("c.jsonl");
        let prompt = json!({ "role": "user", "message": { "content": [{ "type": "text", "text": "<user_query>\nReview the PR\n</user_query>" }] } });
        let reply = json!({ "role": "assistant", "message": { "content": [{ "type": "text", "text": "Reading the diff." }] } });
        let write = |lines: &[Value]| std::fs::write(&path, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        write(&[prompt.clone(), reply.clone(), json!({ "type": "turn_ended", "status": "error", "error": "[resource_exhausted] Error" })]);
        let said = "The turn stopped with an error: [resource_exhausted] Error";
        assert_eq!(transcript_tail(&path, None).error.as_deref(), Some(said));
        let page = crate::transcript::file_page(&path, transcript_items, None, 50).unwrap();
        assert_eq!(page.items.last().map(|i| (i.kind, i.text.as_str())), Some(("note", said)));
        // One that says nothing more is still an error; a prompt after it is a new turn.
        write(&[prompt.clone(), reply.clone(), json!({ "type": "turn_ended", "status": "error" })]);
        assert_eq!(transcript_tail(&path, None).error.as_deref(), Some("The turn stopped with an error"));
        write(&[prompt.clone(), json!({ "type": "turn_ended", "status": "error", "error": "x" }), prompt.clone()]);
        assert_eq!(transcript_tail(&path, None).error, None);
        // An aborted turn isn't one.
        write(&[prompt, reply, json!({ "type": "turn_ended", "status": "aborted", "error": "x" })]);
        assert_eq!(transcript_tail(&path, None).error, None);
    }

    #[test]
    fn reads_a_prompts_time_as_the_transcript_says_it() {
        assert_eq!(prompt_time("Wednesday, Sep 2, 2026, 4:21 PM (UTC-7)"), parse_rfc3339_ms("2026-09-02T16:21:00-07:00"));
        assert_eq!(prompt_time("Friday, Oct 9, 2026, 12:05 AM (UTC+5:30)"), parse_rfc3339_ms("2026-10-09T00:05:00+05:30"));
        assert_eq!(prompt_time("Oct 9, 2026, 12:05 PM (UTC)"), parse_rfc3339_ms("2026-10-09T12:05:00Z"));
        assert_eq!(prompt_time("soon"), None);
    }

    #[test]
    fn reads_a_command_line_chats_meta() {
        let text = r#"{"agentId":"a","name":"Fix the build","createdAt":1790000000000,"lastUsedModel":"gpt-5.5"}"#;
        let hex: String = text.bytes().map(|b| format!("{b:02x}")).collect();
        assert_eq!(parse_meta(&hex), Meta { name: Some("Fix the build".into()), created_at: Some(1_790_000_000_000), model: Some("gpt-5.5".into()), ..Meta::default() });
        assert_eq!(parse_meta(text).name.as_deref(), Some("Fix the build"));
        let planned = parse_meta(r#"{"name":"n","mode":"plan","isRunEverything":true}"#);
        assert_eq!((planned.mode.as_deref(), planned.approval.as_deref()), (Some("plan"), Some("unrestricted")));
        assert_eq!(parse_meta(r#"{"approvalMode":"auto-review","isRunEverything":true}"#).approval.as_deref(), Some("auto-review"));
        // A subagent's, as 2026.10.16 writes one under the chat that started it.
        assert!(parse_meta(r#"{"name":"New Agent","subagentInfo":{"parentAgentId":"d1414899","rootParentAgentId":"d1414899"}}"#).subagent);
        assert!(!planned.subagent);
    }

    /// A chat as 2026.08.11 leaves one: its database, the `meta.json` beside it, and its
    /// transcript, here under a folder no lane walks to.
    #[test]
    fn a_command_line_chat_is_in_the_folder_its_meta_json_says() {
        let dir = crate::fixtures::scratch("cursor-sidecar");
        let home = dir.join(".cursor");
        let chat = |hash: &str, id: &str, side: Value| {
            let dir = home.join("chats").join(hash).join(id);
            std::fs::create_dir_all(&dir).unwrap();
            Connection::open(dir.join(STORE_DB)).unwrap().execute_batch("CREATE TABLE meta (key TEXT, value TEXT); INSERT INTO meta VALUES ('0', '{\"name\":\"Hi There\"}');").unwrap();
            std::fs::write(dir.join("meta.json"), side.to_string()).unwrap();
        };
        chat("d16e", "c1", json!({ "schemaVersion": 1, "createdAtMs": 1, "hasConversation": true, "title": "Hi There", "cwd": "/Users/me/projects/atlas-agent-restart-deferral" }));
        chat("d16e", "c-empty", json!({ "schemaVersion": 1, "createdAtMs": 1, "hasConversation": false, "title": "Meadow scratch", "cwd": "/Users/me/projects/meadow" }));
        // Zero-byte transcript beside a `hasConversation: false` chat must not make it Unread.
        let empty_tx = home.join("projects/Users-me-projects-meadow/agent-transcripts/c-empty");
        std::fs::create_dir_all(&empty_tx).unwrap();
        std::fs::write(empty_tx.join("c-empty.jsonl"), "").unwrap();
        chat("d16e", "sub", json!({ "schemaVersion": 1, "createdAtMs": 1, "hasConversation": true, "isSubagent": true, "cwd": "/Users/me/app" }));
        // A subagent's chat with no meta.json, its database saying whose it is (2026.10.16).
        let sub = home.join("chats/d16e/sub2");
        std::fs::create_dir_all(&sub).unwrap();
        Connection::open(sub.join(STORE_DB)).unwrap().execute_batch(r#"CREATE TABLE meta (key TEXT, value TEXT); INSERT INTO meta VALUES ('0', '{"name":"New Agent","subagentInfo":{"parentAgentId":"c1"}}');"#).unwrap();
        let rows = read_cli_chats(&home, 0, &HashSet::new(), &mut Metas::new());
        let mut by_id: Vec<(&str, Option<&str>, Option<bool>, bool)> = rows.iter().map(|c| (c.id.as_str(), c.cwd.as_deref(), c.has_conversation, c.transcript.is_some())).collect();
        by_id.sort_by_key(|x| x.0);
        assert_eq!(
            by_id,
            [
                ("c-empty", Some("/Users/me/projects/meadow"), Some(false), true),
                ("c1", Some("/Users/me/projects/atlas-agent-restart-deferral"), Some(true), false),
            ]
        );
        let acct = AccountCfg { name: "cursor".into(), harness: "cursor".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let c1 = rows.iter().find(|c| c.id == "c1").unwrap();
        let c_empty = rows.iter().find(|c| c.id == "c-empty").unwrap();
        assert!(session::cursor_session(&acct, c1, None, None, false, 0, crate::util::now_ms()).is_some(), "completed chat with hasConversation: true stays listed even without a local transcript");
        assert!(session::cursor_session(&acct, c_empty, None, None, false, 0, crate::util::now_ms()).is_none(), "zero-byte transcript with hasConversation: false stays off the board");
        assert_eq!(cli_chat_dir(&home, "c1"), Some(home.join("chats/d16e/c1")));
        assert_eq!(cli_chat_dir(&home, "unwritten"), None);
        assert_eq!(parse_sidecar("{}"), Sidecar::default());
    }

    /// A chat's database is opened again only once it has been written since it was read
    /// (`Metas`), but a read that failed is tried again; a chat that's gone is forgotten.
    #[test]
    fn a_command_line_chats_database_is_read_again_only_once_written() {
        let dir = crate::fixtures::scratch("cursor-metas");
        let home = dir.join(".cursor");
        let chat = home.join("chats/d16e/c1");
        std::fs::create_dir_all(&chat).unwrap();
        let store = chat.join(STORE_DB);
        let aged = |secs: u64| std::fs::File::options().write(true).open(&store).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_790_000_000 + secs)).unwrap();
        let named = |name: &str, secs: u64| {
            Connection::open(&store).unwrap().execute_batch(&format!("CREATE TABLE IF NOT EXISTS meta (key TEXT, value TEXT); DELETE FROM meta; INSERT INTO meta VALUES ('0', '{{\"name\":\"{name}\"}}');")).unwrap();
            aged(secs);
        };
        let titles = |metas: &mut Metas| read_cli_chats(&home, 0, &HashSet::new(), metas).into_iter().map(|c| c.title.unwrap_or_default()).collect::<Vec<_>>();
        let mut metas = Metas::new();
        // No meta row yet: nothing is kept of the read, so it's read again at the same time.
        Connection::open(&store).unwrap().execute_batch("CREATE TABLE blobs (id TEXT, data BLOB);").unwrap();
        aged(100);
        assert_eq!(titles(&mut metas), [""]);
        assert!(metas.read.is_empty());
        named("First", 100);
        assert_eq!(titles(&mut metas), ["First"]);
        // Its time as before: what was read stands, unopened.
        named("Second", 100);
        assert_eq!(titles(&mut metas), ["First"]);
        named("Second", 200);
        assert_eq!(titles(&mut metas), ["Second"]);
        std::fs::remove_dir_all(&chat).unwrap();
        assert_eq!(titles(&mut metas), Vec::<String>::new());
        assert!(metas.read.is_empty() && metas.located.is_empty());
    }

    /// Where a chat's records are is looked for again only once its database or its `meta.json`
    /// was written since (`Located`): a chat without a folder in a `meta.json` isn't searched for
    /// under every project's folder at each read. One with a folder has its transcript from it,
    /// as soon as it's there.
    #[test]
    fn a_command_line_chats_records_are_looked_for_again_only_once_written() {
        let dir = crate::fixtures::scratch("cursor-located");
        let home = dir.join(".cursor");
        let aged = |p: &Path, secs: u64| std::fs::File::options().write(true).open(p).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_790_000_000 + secs)).unwrap();
        let old = home.join("chats/d16e/old");
        std::fs::create_dir_all(&old).unwrap();
        Connection::open(old.join(STORE_DB)).unwrap().execute_batch(r#"CREATE TABLE meta (key TEXT, value TEXT); INSERT INTO meta VALUES ('0', '{"name":"Old"}');"#).unwrap();
        aged(&old.join(STORE_DB), 100);
        let transcript = |project: &str| {
            let path = home.join("projects").join(project).join("agent-transcripts/old/old.jsonl");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            aged(&path, 100);
            path
        };
        let mut metas = Metas::new();
        let mut read = || read_cli_chats(&home, 0, &HashSet::new(), &mut metas).into_iter().find(|c| c.id == "old").and_then(|c| c.transcript);
        // From before 2026.08.11: no meta.json, so its transcript is searched for.
        assert_eq!(read(), None);
        let found = transcript("Users-me-projects-atlas");
        assert_eq!(read(), None, "searched for again with nothing written");
        aged(&old.join(STORE_DB), 200);
        assert_eq!(read(), Some(found));
        // A meta.json written since is read, and its folder's transcript is the one, once it's there.
        std::fs::write(old.join("meta.json"), json!({ "cwd": "/Users/me/projects/kestrel" }).to_string()).unwrap();
        assert_eq!(read(), None);
        let own = transcript(&slug("/Users/me/projects/kestrel"));
        assert_eq!(read(), Some(own));
    }

    /// `--resume <id>` in another folder than the chat's makes a new chat there under the same id,
    /// with a database and a transcript of its own: it's one session, the copy written last.
    #[test]
    fn a_chat_resumed_in_another_folder_is_the_copy_written_last() {
        let dir = crate::fixtures::scratch("cursor-copies");
        let home = dir.join(".cursor");
        let at = |secs: u64| std::time::UNIX_EPOCH + Duration::from_secs(1_790_000_000 + secs);
        let aged = |p: &Path, secs: u64| std::fs::File::options().write(true).open(p).unwrap().set_modified(at(secs)).unwrap();
        let copy = |hash: &str, name: &str, cwd: &str, secs: u64| {
            let dir = home.join("chats").join(hash).join("c1");
            std::fs::create_dir_all(&dir).unwrap();
            Connection::open(dir.join(STORE_DB)).unwrap().execute_batch(&format!("CREATE TABLE meta (key TEXT, value TEXT); INSERT INTO meta VALUES ('0', '{{\"name\":\"{name}\"}}');")).unwrap();
            std::fs::write(dir.join("meta.json"), json!({ "cwd": cwd }).to_string()).unwrap();
            aged(&dir.join(STORE_DB), secs);
        };
        let transcript = |cwd: &str, secs: u64| {
            let path = home.join("projects").join(slug(cwd)).join("agent-transcripts/c1/c1.jsonl");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            aged(&path, secs);
            path
        };
        let read = || read_cli_chats(&home, 0, &HashSet::new(), &mut Metas::new()).into_iter().map(|c| (c.title, c.cwd, c.transcript)).collect::<Vec<_>>();
        let row = |title: &str, cwd: &str, transcript: Option<&PathBuf>| (Some(title.to_string()), Some(cwd.to_string()), transcript.cloned());
        // Started in a worktree, then resumed in its main checkout once the worktree had gone.
        let (worktree, checkout) = ("/Users/me/projects/atlas/wt/release", "/Users/me/projects/atlas");
        copy("a1", "Review Atlas PR", worktree, 100);
        transcript(worktree, 100);
        copy("b2", "Review Request", checkout, 200);
        // The new copy's database comes before its transcript, and the old copy's isn't its.
        assert_eq!(read(), [row("Review Request", checkout, None)]);
        let resumed = transcript(checkout, 200);
        assert_eq!(read(), [row("Review Request", checkout, Some(&resumed))]);
        assert_eq!(cli_chat_dir(&home, "c1"), Some(home.join("chats/b2/c1")));
        assert_eq!(cli_transcript(&home, "c1", &read_sidecar(&home.join("chats/b2/c1"))), Some(resumed));
    }

    /// The command line asks about each folder it works in that it doesn't trust before it
    /// writes its chat, and goes by its records' `.workspace-trusted`.
    #[test]
    fn trusts_a_folder_as_its_prompt_does_and_not_the_home_folder() {
        let dir = crate::fixtures::scratch("cursor-trust");
        let root = dunce::canonicalize(&*dir).unwrap();
        let (home, user) = (root.join("me/.cursor"), root.join("me"));
        let folder = root.join("me/projects/app two");
        std::fs::create_dir_all(&folder).unwrap();
        assert!(trust_folder(&home, &folder, &user).unwrap());
        let marker = home.join("projects").join(slug(&folder.to_string_lossy())).join(TRUSTED);
        let written: Value = serde_json::from_str(&std::fs::read_to_string(&marker).unwrap()).unwrap();
        assert_eq!(written["workspacePath"], folder.to_string_lossy().as_ref());
        assert!(written["trustedAt"].as_str().is_some_and(|t| t.ends_with('Z') && parse_rfc3339_ms(t).is_some()));
        // Once is enough.
        assert!(!trust_folder(&home, &folder, &user).unwrap());
        // By a link too, which the command line, started there, takes for the folder it leads to.
        let link = root.join("me/linked");
        crate::os::files::symlink(&folder, &link).unwrap();
        assert!(trust_folder(&home, &link, &user).unwrap());
        assert!(home.join("projects").join(slug(&link.to_string_lossy())).join(TRUSTED).is_file());
        assert!(trust_folder(&home, &user, &user).is_err());
        assert!(trust_folder(&home, &root, &user).is_err());
        // An account of its own (`CURSOR_CONFIG_DIR=~/.cursor-work cursor-agent`) keeps its
        // records of folders where every other does, unless CURSOR_DATA_DIR says otherwise.
        let env = |set: Option<&'static str>| move |k: &str| (k == "CURSOR_DATA_DIR").then_some(set).flatten().map(String::from);
        assert_eq!(data_dir(env(None), &user), user.join(".cursor"));
        assert_eq!(data_dir(env(Some(" ")), &user), user.join(".cursor"));
        assert_eq!(data_dir(env(Some("/data/cursor")), &user), PathBuf::from("/data/cursor"));
        // Set by the account's own command, as its terminal runs it.
        let you = crate::util::home();
        assert_eq!(assigned("CURSOR_CONFIG_DIR=~/.cursor-work CURSOR_DATA_DIR=\"$HOME/data\" cursor-agent", "CURSOR_DATA_DIR"), Some(you.join("data").to_string_lossy().into_owned()));
        assert_eq!(assigned("CURSOR_CONFIG_DIR=~/.cursor-work cursor-agent", "CURSOR_DATA_DIR"), None);
        assert_eq!(assigned("cursor-agent CURSOR_DATA_DIR=/x", "CURSOR_DATA_DIR"), None);
    }

    /// The board makes a lane for a chat in a folder it hasn't one for only when a reader says a
    /// chat is new or has moved: one known from its process at first, then from its own record.
    #[test]
    fn a_chat_that_moved_folder_needs_placing() {
        let at = |cwd: Option<&str>| Chat { id: "c".into(), cwd: cwd.map(String::from), ..Chat::default() };
        assert!(placed_anew(None, &at(None)));
        assert!(placed_anew(Some(&at(None)), &at(Some("/r/app"))));
        assert!(placed_anew(Some(&at(Some("/r/app"))), &at(Some("/r/app/.cursor/worktrees/sky"))));
        assert!(!placed_anew(Some(&at(Some("/r/app"))), &at(Some("/r/app"))));
        assert!(!placed_anew(Some(&at(Some("/r/app"))), &at(None)));
    }

    #[test]
    fn a_switch_between_modes_of_one_length_shows_once_the_header_says_it() {
        let root = crate::fixtures::scratch("cursor-mode-switch");
        let home = root.join(".cursor");
        std::fs::create_dir_all(&home).unwrap();
        let path = app_db(&home).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let fixture = app_fixture();
        fixture.execute_batch("UPDATE cursorDiskKV SET value = json_set(CAST(value AS TEXT), '$.unifiedMode', 'chat') WHERE key = 'composerData:c2'; UPDATE composerHeaders SET value = json_set(value, '$.unifiedMode', 'chat') WHERE composerId = 'c2';").unwrap();
        fixture.execute("VACUUM INTO ?1", [path.to_string_lossy()]).unwrap();
        let account = AccountCfg { name: "cursor".into(), harness: "cursor".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let seen = crate::state::SeenState::default();
        let look = Look { seen: &seen, since: 0, now: 10_000, ps: Default::default() };
        let mut reader = Reader::default();
        let mode = |reader: &Reader| reader.chats["cursor"].iter().find(|c| c.id == "c2").and_then(|c| c.mode.clone());
        reader.reread(&account, &look);
        assert_eq!(mode(&reader).as_deref(), Some("chat"));
        // Ask to Plan leaves composerData as long as it was, so it isn't read again; the header
        // says it a minute later.
        let db = Connection::open(&path).unwrap();
        db.execute_batch("UPDATE cursorDiskKV SET value = json_set(CAST(value AS TEXT), '$.unifiedMode', 'plan') WHERE key = 'composerData:c2';").unwrap();
        reader.reread(&account, &look);
        assert_eq!(mode(&reader).as_deref(), Some("chat"));
        db.execute_batch("UPDATE composerHeaders SET value = json_set(value, '$.unifiedMode', 'plan') WHERE composerId = 'c2';").unwrap();
        reader.reread(&account, &look);
        assert_eq!(mode(&reader).as_deref(), Some("plan"));
        // A header that's caught up with what composerData said leaves it.
        reader.reread(&account, &look);
        assert_eq!(mode(&reader).as_deref(), Some("plan"));
    }

    #[test]
    fn a_chats_mode_is_its_own_then_the_apps_auto_run() {
        let db = app_fixture();
        let modes = json!({ "composerState": { "modes4": [
            { "id": "agent", "name": "Agent", "autoRun": 1, "fullAutoRun": 1, "smartModeAutoRun": 0 },
            { "id": "chat", "name": "Ask", "autoRun": 0 },
            { "id": "debug", "name": "Debug" },
        ] } });
        db.execute("INSERT INTO ItemTable (key, value) VALUES (?1, ?2)", rusqlite::params![APP_SETTINGS, modes.to_string()]).unwrap();
        let app = read_auto_run(&db);
        assert_eq!(app.agent, Some("unrestricted"));
        let said = |c: &Chat, app: &AutoRun| chat_mode(c, app).map(|m| (m.kind, m.label));
        let says = |kind: ModeKind, label: &str| Some((kind, label.to_string()));
        let chat = |mode: Option<&str>, approval: Option<&str>, cli: bool| Chat { mode: mode.map(String::from), approval: approval.map(String::from), cli, ..Chat::default() };
        assert_eq!(said(&chat(Some("agent"), None, false), &app), says(ModeKind::Skips, "Run Everything"));
        // Ask changes nothing, whatever auto-run says; another mode names itself.
        assert_eq!(said(&chat(Some("chat"), None, false), &app), says(ModeKind::ReadOnly, "Ask"));
        assert_eq!(said(&chat(Some("debug"), None, false), &app), says(ModeKind::Skips, "Debug"));
        // A chat's own setting wins, and with no settings the app's chats say nothing.
        assert_eq!(said(&chat(None, Some("ask-every-time"), false), &app), says(ModeKind::Asks, "Ask Every Time"));
        assert_eq!(said(&chat(Some("agent"), None, false), &AutoRun::default()), None);
        // The account's permissions.json wins over the app's settings and the chat's own.
        let home = crate::fixtures::scratch("cursor-permissions");
        assert_eq!(enforced_approval(&home), None);
        std::fs::write(home.join("permissions.json"), r#"{"approvalMode": "manual"}"#).unwrap();
        let enforced = AutoRun { enforced: enforced_approval(&home), ..app.clone() };
        assert_eq!(said(&chat(Some("agent"), Some("unrestricted"), false), &enforced), says(ModeKind::Asks, "Ask Every Time"));
        assert_eq!(said(&chat(Some("default"), None, true), &enforced), says(ModeKind::Edits, "Allowlist"));
        // The command line's: Allowlist unless it says otherwise, `search` is Ask.
        assert_eq!(said(&chat(Some("default"), None, true), &AutoRun::default()), says(ModeKind::Edits, "Allowlist"));
        assert_eq!(said(&chat(Some("auto-run"), None, true), &AutoRun::default()), says(ModeKind::Skips, "Run Everything"));
        assert_eq!(said(&chat(Some("search"), None, true), &AutoRun::default()), says(ModeKind::ReadOnly, "Ask"));
        assert_eq!(said(&chat(Some("default"), Some("auto-review"), true), &AutoRun::default()), says(ModeKind::Auto, "Auto-review"));
    }

    #[test]
    fn finds_a_folder_from_its_slug() {
        assert_eq!(slug("/Users/me/projects/spark-infra/.claude/worktrees/taco"), "Users-me-projects-spark-infra-claude-worktrees-taco");
        let root = crate::fixtures::scratch("cursor-slug");
        for d in ["Users/me/my app/src", "Users/me/my-app-two", "Users/me/my"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        assert_eq!(unslug(&root, "Users-me-my-app-src"), Some(root.join("Users/me/my app/src")));
        assert_eq!(unslug(&root, "Users-me-my-app-two"), Some(root.join("Users/me/my-app-two")));
        assert_eq!(unslug(&root, "Users-me-my"), Some(root.join("Users/me/my")));
        assert_eq!(unslug(&root, "Users-me-nowhere"), None);
    }

    #[test]
    fn knows_its_processes_by_their_arguments() {
        let bin = "/Users/me/.local/share/cursor-agent/versions/2026.08.11-e8db854/index.js";
        let ps = |rest: &str| format!("cursor-agent --use-system-ca {bin} {rest}");
        let id = "6ea31b00-0a64-4c8c-bfd0-f71170a1bf7f";
        let args = |interactive: bool, chat: Option<&str>, prompt: Option<&str>| Some(Args { interactive, chat: chat.map(String::from), prompt: prompt.map(String::from) });
        assert_eq!(cli_args(&ps("")), args(true, None, None));
        assert_eq!(cli_args(&ps(&format!("--resume {id}"))), args(true, Some(id), None));
        assert_eq!(cli_args(&ps(&format!("--new-session-id={id} --model gpt-5 fix it"))), args(true, Some(id), Some("fix it")));
        // As a start names the files it adds, then the prompt: `ps` writes a space in a folder's
        // path as it does between words, and a skill's prompt starts with a slash.
        let files = "/Users/me/Library/Application Support/Codealong/files";
        assert_eq!(cli_args(&ps(&format!("--new-session-id {id} --add-dir {files} Review pull request #7"))), args(true, Some(id), Some("Review pull request #7")));
        assert_eq!(cli_args(&ps(&format!("--add-dir {files} /review the diff"))), args(true, None, Some("/review the diff")));
        // A worktree's name is no prompt; a start puts the flag after the prompt, with none.
        assert_eq!(cli_args(&ps("--worktree review")), args(true, None, None));
        assert_eq!(cli_args(&ps("-w review --model gpt-5 fix it")), args(true, None, Some("fix it")));
        assert_eq!(cli_args(&ps(&format!("--new-session-id {id} fix it --worktree"))), args(true, Some(id), Some("fix it")));
        assert_eq!(cli_args(&ps("-p --output-format json fix it")), args(false, None, Some("fix it")));
        // A prompt that names a command is still a prompt after its first word.
        assert_eq!(cli_args(&ps("fix the login page")), args(true, None, Some("fix the login page")));
        assert_eq!(cli_args(&ps("login")), None);
        assert_eq!(cli_args(&ps("acp")), None);
        assert_eq!(cli_args(&format!("/Users/me/.local/bin/agent {bin} --resume")), args(true, None, None));
        assert_eq!(cli_args("/opt/homebrew/bin/agent run"), None);
        assert!(is_app("/Applications/Cursor.app/Contents/MacOS/Cursor"));
        assert!(!is_app("/Applications/Cursor.app/Contents/Frameworks/Cursor Helper.app/Contents/MacOS/Cursor Helper --type=gpu-process"));
        assert_eq!(held_chat(&[PathBuf::from("/Users/me/.cursor/chats/9f1c/6ea31b00-0a64/store.db-wal")]), Some("6ea31b00-0a64".into()));
        assert_eq!(held_chat(&[PathBuf::from("/Users/me/.cursor/ai-tracking/ai-code-tracking.db")]), None);
    }

    /// Every chat on this Mac, however old, as the board would show it, and the newest one's
    /// conversation, read from your own Cursor folders without writing to them:
    /// `cargo test cursor_here -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn cursor_here() {
        let home = crate::util::home().join(".cursor");
        let account = AccountCfg { name: "cursor".into(), harness: "cursor".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let started = Instant::now();
        let db = app_db(&home).and_then(|p| crate::harness::open_database(&p)).expect("Cursor's database");
        let mut chats = read(&db);
        chats.retain(|c| c.messages > 0);
        let app_ms = started.elapsed().as_millis();
        // What a read costs when nothing was written since: the list and how long each is.
        let started = Instant::now();
        let listed = read_app_chats(&db, 0, &HashSet::new()).unwrap();
        let lengths = written(&db, &listed.iter().map(|c| c.id.as_str()).collect::<Vec<_>>());
        println!("a read with nothing new: {} µs for {} chats' lengths and models", started.elapsed().as_micros(), lengths.len());
        chats.extend(read_cli_chats(&home, 0, &HashSet::new(), &mut Metas::new()).into_iter().map(|c| Chat { cwd: cli_cwd(&c), ..c }));
        let (procs, app_running) = processes(crate::procs::Listing::default().all());
        println!("{} chats ({app_ms} ms for the app's), the app {}running, {} command line processes", chats.len(), if app_running { "" } else { "not " }, procs.len());
        let now = crate::util::now_ms();
        for c in &chats {
            let Some(s) = session::cursor_session(&account, c, None, None, app_running, 0, now) else { continue };
            println!("{:8} {:3} {:40} {:50} | {} | {:?} {:?}", format!("{:?}", s.status), if c.cli { "cli" } else { "app" }, one_line(&s.title, 40), one_line(&s.cwd, 50), one_line(s.excerpt.as_deref().unwrap_or(""), 60), s.model, s.branch);
        }
        let newest = chats.iter().find(|c| !c.cli).expect("an app chat");
        let started = Instant::now();
        let page = app_page(&db, &newest.id, false, None, 30);
        println!("\n{} items of {:?} in {} ms, before {:?}, after {}", page.items.len(), newest.title, started.elapsed().as_millis(), page.before, page.after);
        for i in &page.items {
            println!("  {:6} {}{}", i.kind, one_line(&i.text, 90), i.output.as_deref().map(|o| format!("  → {}", one_line(o, 40))).unwrap_or_default());
        }
    }

    #[test]
    fn starts_and_resumes_in_a_terminal() {
        let account = AccountCfg { name: "cursor".into(), harness: "cursor".into(), home: "~/.cursor".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let id = "6ea31b00-0a64-4c8c-bfd0-f71170a1bf7f";
        let ask = |prompt: &'static str, model: Option<&'static str>, worktree: bool| crate::harness::StartAsk { prompt, session_id: id, model, effort: None, worktree, images_dir: Path::new("/i"), files_dir: Path::new("/f"), tools: None, name: None, env: &[] };
        let typed = Cursor.start_in_terminal(&account, &ask("-v please", Some("gpt-5"), true));
        assert_eq!(typed.input, format!("cursor-agent --new-session-id {id} --model 'gpt-5' \"${}\" --worktree\n", crate::start::PROMPT_VAR));
        assert_eq!(typed.env, vec![(crate::start::PROMPT_VAR.to_string(), " -v please".to_string())]);
        assert_eq!(typed.key.as_deref(), Some("cursor:cursor:6ea31b00-0a64-4c8c-bfd0-f71170a1bf7f"));
        assert_eq!(Cursor.start_in_terminal(&account, &ask("", None, false)).input, format!("cursor-agent --new-session-id {id}\n"));
        let s = Session::new(Harness::Cursor, "cursor", "abc");
        assert_eq!(Cursor.resume(&account, &s, &ask("", None, false)).unwrap(), ("cursor-agent --resume abc\n".to_string(), Vec::new()));
    }

    #[test]
    fn reads_skills_from_its_folders_and_the_ones_it_shares_and_names_them_with_a_slash() {
        // An account kept elsewhere still reads your home's.
        let account = AccountCfg { name: "cursor".into(), harness: "cursor".into(), home: "~/elsewhere/cursor".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let home = crate::util::home();
        // Commands of the command line's, which follows a link out of a folder only among yours.
        let how = |personal: bool| Some(crate::skills::AsCommands { surface: "cli", contained: !personal });
        let roots: Vec<(PathBuf, _)> = Cursor.account_skills(&account).into_iter().map(|r| (r.dir, r.as_commands)).collect();
        assert_eq!(roots[0], (home.join(".cursor/skills-cursor"), how(false)));
        assert_eq!(roots[1..], [".cursor/skills", ".claude/skills", ".codex/skills", ".agents/skills"].map(|f| (home.join(f), how(true))));
        // The session's own folder's, not those of the folders above it.
        let roots: Vec<(PathBuf, _)> = Cursor.worktree_skills(&[PathBuf::from("/r/app"), PathBuf::from("/r")]).into_iter().map(|r| (r.dir, r.as_commands)).collect();
        assert_eq!(roots, SKILL_FOLDERS.map(|f| (Path::new("/r/app").join(f), how(false))));
        assert_eq!(Cursor.skills_dir(&account), Some(home.join(".cursor/skills")));
        assert_eq!(Cursor.skill_mention("pr-review_2").as_deref(), Some("/pr-review_2"));
        // A name the command line wouldn't find in the prompt.
        assert_eq!(Cursor.skill_mention("figma:use"), None);
        assert_eq!(Cursor.skill_mention("v1.2"), None);
    }

    /// As `GetUserPrivacyMode` answered on 2026-10-13, and the other modes Cursor 3.22.7 knows.
    #[test]
    fn reads_privacy_mode_as_whether_cursor_trains_on_the_account() {
        use crate::training::State;
        let account = AccountCfg { name: "cursor".into(), harness: "cursor".into(), home: "~/.cursor".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let read = |v: Value| privacy_training(&account, &v);
        let off = read(json!({"privacyMode": "PRIVACY_MODE_NO_TRAINING", "accountPrivacyMode": "PRIVACY_MODE_NO_TRAINING"}));
        assert_eq!((off.state, off.can_stop, off.url.as_deref()), (State::Off, false, Some(PRIVACY_PAGE)));
        assert_eq!(read(json!({"privacyMode": "PRIVACY_MODE_NO_STORAGE"})).state, State::Off);
        let on = read(json!({"privacyMode": "PRIVACY_MODE_USAGE_CODEBASE_TRAINING_ALLOWED"}));
        assert_eq!((on.state, on.can_stop), (State::On, true));
        assert_eq!(read(json!({})).state, State::Unset, "a mode left out is unspecified");
        let team = read(json!({"privacyMode": "PRIVACY_MODE_USAGE_DATA_TRAINING_ALLOWED", "isEnforcedByTeam": true}));
        assert_eq!((team.state, team.can_stop), (State::On, false));
        assert!(team.note.ends_with("Your team sets it."));
    }

    /// As `GetCurrentPeriodUsage` answered a Pro+ account on 2026-10-14, and the other shapes
    /// Cursor 3.22.7's usage line reads.
    #[test]
    fn reads_the_billing_periods_usage_as_meters() {
        use crate::model::Severity;
        let pro_plus = json!({
            "billingCycleStart": "1790621503000", "billingCycleEnd": "1793213503000",
            "planUsage": { "totalSpend": 138, "includedSpend": 138, "remaining": 6862, "limit": 7000, "autoPercentUsed": 0.05833333333333334, "apiPercentUsed": 0.6181818181818182, "totalPercentUsed": 0.10534351145038168 },
            "spendLimitUsage": { "limitType": "user" }, "enabled": true
        });
        use UsageDisplay::*;
        let shown = |v: &Value, d| usage_meters(v, d).iter().map(|m| (m.key.clone(), (m.percent * 100.0).round() / 100.0, m.resets_at, m.model.clone())).collect::<Vec<_>>();
        // A plan that spills over has a limit for Cursor's own models and one for the rest.
        let cursor = ("model:Cursor".to_string(), 0.06, Some(1_793_213_503_000), Some("Cursor".to_string()));
        assert_eq!(shown(&pro_plus, Split), [cursor.clone(), ("model:Other".into(), 0.62, Some(1_793_213_503_000), Some("Other".into()))]);
        assert_eq!(shown(&pro_plus, CursorModelsOnly), [cursor]);
        // Any other has one, the total Settings shows, though the answer has the shares too.
        assert_eq!(shown(&pro_plus, Total), [("month".into(), 0.11, Some(1_793_213_503_000), None)]);
        // Without Cursor's total, what's spent of what the plan includes.
        let month = usage_meters(&json!({ "planUsage": { "includedSpend": 1800, "limit": 2000 } }), Total);
        assert_eq!((month.len(), month[0].percent.round(), month[0].severity), (1, 90.0, Severity::Critical));
        // On-demand spend counts once you've set a limit on it.
        let spend = json!({ "planUsage": { "limit": 2000 }, "spendLimitUsage": { "individualLimit": 5000, "individualUsed": 1250 } });
        assert_eq!(usage_meters(&spend, Total).iter().map(|m| (m.key.as_str(), m.percent)).collect::<Vec<_>>(), [("month", 0.0), ("spend", 25.0)]);
        // A plan with nothing to say says nothing.
        assert!(usage_meters(&json!({ "enabled": false }), Split).is_empty());
        assert!(usage_meters(&json!({ "planUsage": {} }), Total).is_empty());
        // Which it is, as the app's settings say.
        assert_eq!(display_of(Some("pro_plus"), true, false), Split);
        assert_eq!(display_of(Some("enterprise"), true, false), Total);
        assert_eq!(display_of(Some("enterprise"), false, true), Split);
        assert_eq!(display_of(Some("express"), true, false), CursorModelsOnly);
        assert_eq!(display_of(Some("pro"), false, false), Total);
        assert_eq!(display_of(None, false, false), Total);
    }

    /// The terminal UI's prompts as 2026.11.05 drew them in tmux (2026-11-09), a web search's with
    /// a second waiting behind it, and a command's with auto-review's reason wrapped.
    const SEARCH_SCREEN: &str = "  I'll look it up.\n\n    Explored available MCP tools cursor · WebSearch\n\n    WebSearch northwind traders sample database\n\n────────────────────────────────────────────────────────────────\n Approval 1 of 2\n\n 🔍 Web Search: northwind traders sample database\n\n Allow this web search?\n  → Allow search (y)\n    Run Everything (shift+tab)\n    Skip (esc or n)\n\n ←/→ to switch approval\n\n";
    const COMMAND_SCREEN: &str = "  $ rm -rf /tmp/lab/page.html && sudo -n true; echo ok Waiting for approval...\n────────────────────────────────────────────────────────────────\n $  rm -rf /tmp/lab/page.html && sudo -n true; echo ok in .\n Run this command?\n ⚠  Auto-review: The command combines file deletion with a sudo privilege check and\n    execution of a second instruction.\n  → Run (once) (y)\n    Add Shell(rm), Shell(sudo), Shell(echo) to allowlist? (tab)\n    Run Everything (shift+tab)\n    Skip & tell the agent what to do instead (esc or n)\n";

    #[test]
    fn a_permission_prompt_is_read_off_the_terminal() {
        let search = asked_on(SEARCH_SCREEN).unwrap();
        assert_eq!(search, Asked { question: "Allow this web search?".into(), what: "🔍 Web Search: northwind traders sample database".into(), why: None, always: None, tells: false, waiting: 2 });
        assert_eq!(search.label(), "Web search · northwind traders sample database");
        assert!(search.searches());
        let p = search.pending();
        assert_eq!((p.id.as_str(), p.always, p.cannot.as_deref()), (search.id().as_str(), false, None));

        let command = asked_on(COMMAND_SCREEN).unwrap();
        assert_eq!(command.label(), "Shell · `rm -rf /tmp/lab/page.html && sudo -n true; echo ok`");
        assert_eq!(command.why.as_deref(), Some("Auto-review: The command combines file deletion with a sudo privilege check and execution of a second instruction."));
        assert_eq!(command.always.as_deref(), Some("Add Shell(rm), Shell(sudo), Shell(echo) to allowlist?"));
        assert!(command.tells && !command.searches());
        let p = command.pending();
        assert!(p.always);
        assert_eq!(p.always_rule.as_deref(), Some("Adds Shell(rm), Shell(sudo), Shell(echo) to Cursor's allowlist, for every chat of yours."));
        assert_eq!(p.input.as_deref(), Some("$  rm -rf /tmp/lab/page.html && sudo -n true; echo ok in .\n\nAuto-review: The command combines file deletion with a sudo privilege check and execution of a second instruction."));
        // The id stays while the prompt's the same, and another prompt has another.
        assert_eq!(asked_on(COMMAND_SCREEN).unwrap().id(), command.id());
        assert_ne!(command.id(), search.id());
        // Once the chat has edited a file, a hint goes under the choices (2026-11-09).
        let edited = format!("{COMMAND_SCREEN}                                                  ctrl+r to review changed files\n");
        assert_eq!(asked_on(&edited), Some(command));
    }

    /// A write's and an MCP tool's, their choices as 2026.11.05's bundle words them; the lines over
    /// the question weren't seen (auto-review let every write tried run unasked).
    #[test]
    fn a_writes_skip_asks_what_to_do_instead_and_an_mcp_tools_doesnt() {
        let write = asked_on("──────────────────\n ✎ notes.txt\n Write to this file?\n in /tmp/lab/notes.txt\n  → Proceed (y)\n    Reject & propose changes (esc or n or p)\n    Add Write(/tmp/lab/notes.txt) to allowlist? (tab)\n").unwrap();
        assert_eq!((write.label().as_str(), write.why.as_deref(), write.tells), ("Write · ✎ notes.txt", Some("in /tmp/lab/notes.txt"), true));
        assert_eq!(write.always.as_deref(), Some("Add Write(/tmp/lab/notes.txt) to allowlist?"));
        let mcp = asked_on("──────────────────\n linear · create_issue\n Run this MCP tool?\n  → Run (once) (y)\n    Allowlist MCP Tool (tab)\n    Reject & propose changes (p)\n    Skip (esc or n)\n").unwrap();
        assert_eq!((mcp.tells, mcp.always.as_deref()), (false, Some("Allowlist MCP Tool")));
    }

    /// A key is taken in the terminal's own time, so its screen can still show the prompt it
    /// answered: that prompt isn't answered again (a `y` read off it would go to the prompt after
    /// it) until a screen read since shows it settled, however long that is. A screen that
    /// couldn't be read says nothing, nor does a resize, nor another call joining the queue.
    #[test]
    fn a_prompt_answered_isnt_answered_again_until_a_screen_shows_it_settled() {
        let search = asked_on(SEARCH_SCREEN).unwrap();
        let held = |read: &str| {
            let mut answered = Answered::default();
            let read = read.to_string();
            answered.answered("one", &search, move || Some(read.clone()), Duration::from_millis(50));
            answered
        };
        let mut answered = held(SEARCH_SCREEN);
        assert!(!answered.open("one", &search), "not again while it may still be taking it");
        assert!(!answered.open("one", &search), "however long it's been");
        assert!(answered.open("two", &search), "the same prompt in another chat is answered");
        // A read begun before the answer was held, showing it gone, then let in: older than the
        // hold, it says nothing.
        let mut answered = Answered::default();
        let early = Instant::now();
        answered.answered("one", &search, || Some(SEARCH_SCREEN.to_string()), Duration::from_millis(50));
        answered.seen("one", None, early);
        assert!(!answered.open("one", &search), "a read from before the hold");
        // Its terminal read since without the prompt: the key was taken, and the same question
        // asked again is answered.
        answered.seen("two", None, Instant::now());
        assert!(!answered.open("one", &search), "another chat's look says nothing of this one");
        answered.seen("one", None, Instant::now());
        assert!(answered.open("one", &search));
        // Another prompt of its up: this one was taken.
        let mut answered = held(SEARCH_SCREEN);
        assert!(answered.open("one", &asked_on(COMMAND_SCREEN).unwrap()));
        assert!(answered.open("one", &search), "and the hold is gone");
        // A resize reflows the text with the same prompt up, and another call joins the queue
        // with the same prompt shown: still held.
        let resized = SEARCH_SCREEN.replace("\n\n Allow this web search?", "\n\n\n\n Allow this web search?");
        let mut answered = held(&resized);
        assert!(!answered.open("one", &asked_on(&resized).unwrap()));
        let three = SEARCH_SCREEN.replace("Approval 1 of 2", "Approval 1 of 3");
        assert_eq!(asked_on(&three).unwrap().waiting, 3);
        let mut answered = held(&three);
        assert!(!answered.open("one", &asked_on(&three).unwrap()));
        // A screen that couldn't be read doesn't say it was taken.
        let mut answered = Answered::default();
        answered.answered("one", &search, || None, Duration::from_millis(50));
        assert!(!answered.open("one", &search));
        // Taken a moment later, the next of two prompts alike up now, one fewer waiting: nothing's
        // held, and that one is answered.
        let mut answered = Answered::default();
        let reads = std::cell::Cell::new(0);
        let next = SEARCH_SCREEN.replace(" Approval 1 of 2\n", "");
        answered.answered("one", &search, || { reads.set(reads.get() + 1); Some(if reads.get() < 3 { SEARCH_SCREEN.to_string() } else { next.clone() }) }, Duration::from_secs(5));
        assert_eq!(reads.get(), 3);
        assert!(answered.open("one", &asked_on(&next).unwrap()));
    }

    /// Enter after a skip only once the box for what to do instead is at the foot, for that call:
    /// an Enter at the prompt runs its highlighted choice.
    #[test]
    fn enter_follows_a_skip_only_once_its_box_is_up() {
        let command = asked_on(COMMAND_SCREEN).unwrap();
        let tell = format!("  $ rm -rf /tmp/lab/page.html && sudo -n true; echo ok Waiting for approval...\n ┌────────────────────────────────────┐\n │ $  rm -rf /tmp/lab/page.html && sudo -n true; echo ok in . │\n └────────────────────────────────────┘\n  → {TELL_INSTEAD} (Enter to send, empty to skip, Esc to cancel)        ctrl+c to stop\n");
        assert!(telling(&tell, &command));
        // The prompt still up: no, though the words are on the screen, even in the command itself.
        assert!(!telling(COMMAND_SCREEN, &command));
        let worded = COMMAND_SCREEN.replace("echo ok", &format!("echo '{TELL_INSTEAD}'"));
        let worded_asked = asked_on(&worded).unwrap();
        assert!(!telling(&worded, &worded_asked));
        // Another call's box, or one answered and gone on from.
        let other = asked_on(&COMMAND_SCREEN.replace("page.html", "other.html")).unwrap();
        assert!(!telling(&tell, &other));
        assert!(!telling(&format!("{tell}  The command was blocked.\n  → Add a follow-up\n"), &command));
    }

    #[test]
    fn a_prompt_answered_or_scrolled_up_isnt_one_thats_up() {
        // Answered: what came after it is under it.
        let answered = format!("{SEARCH_SCREEN}    WebSearch northwind traders sample database User Rejected\n  DONE\n\n  → Add a follow-up\n\n  Auto · 5.2%   Auto-review\n");
        assert_eq!(asked_on(&answered), None);
        // The box asking what to do instead of a skipped command.
        let telling = " ┌──────────┐\n │ $  rm -rf build in . │\n └──────────┘\n  → Tell the agent what to do instead (Enter to send, empty to skip, Esc to cancel)\n";
        assert_eq!(asked_on(telling), None);
        // A question with no box over it, or no choice that allows it, is only words.
        assert_eq!(asked_on(" Run this command?\n  → Run (once) (y)\n"), None);
        assert_eq!(asked_on("──────────────────\n $ ls\n Run this command?\n  → Skip (esc or n)\n"), None);
        assert_eq!(asked_on(""), None);
    }

    #[test]
    fn asked_id_is_deterministic_and_separates_fields() {
        let mk = |q: &str, w: &str| Asked { question: q.into(), what: w.into(), why: None, always: None, tells: false, waiting: 1 };
        let a = mk("Run?", "ls").id();
        let b = mk("Run?l", "s").id();
        assert!(a.starts_with("cursor-prompt-") && a.len() == "cursor-prompt-".len() + 16, "{a}");
        assert_ne!(a, b);
        assert_eq!(a, mk("Run?", "ls").id());
    }

    #[test]
    fn codealongs_mcp_server_goes_in_mcp_json_and_reads_back() {
        let home = crate::fixtures::scratch("cursor-own-mcp");
        let account = AccountCfg { name: "cursor".into(), harness: "cursor".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let own = crate::mcp::Own { name: "chrome-devtools", command: home.join("shim/codealong"), args: vec!["browser".into(), "mcp".into()] };
        let file = home.join("mcp.json");
        // The file was empty (0 bytes) on a Mac with Cursor, 2026-10-20.
        std::fs::write(&file, "").unwrap();
        assert!(Cursor.install_mcp_server(&account, &own, true).unwrap());
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v, json!({ "mcpServers": { "chrome-devtools": { "command": own.command(), "args": ["browser", "mcp"] } } }));
        assert_eq!(Cursor.mcp(&account).servers.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["chrome-devtools"]);
        assert!(!Cursor.install_mcp_server(&account, &own, true).unwrap(), "there already");
        assert!(Cursor.install_mcp_server(&account, &own, false).unwrap());
        assert!(Cursor.mcp(&account).servers.is_empty());
        // One you wrote yourself stays, whatever the setting.
        std::fs::write(&file, r#"{"mcpServers":{"chrome-devtools":{"command":"npx","args":["chrome-devtools-mcp@latest"]}}}"#).unwrap();
        assert!(!Cursor.install_mcp_server(&account, &own, true).unwrap());
        assert!(!Cursor.install_mcp_server(&account, &own, false).unwrap());
        assert!(std::fs::read_to_string(&file).unwrap().contains("npx"));
    }
}
