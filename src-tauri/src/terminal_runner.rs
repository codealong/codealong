//! Persistent command runner for Codealong's own terminals (terminals.rs, terminal.rs).
//!
//! When `[apps] run_in = "codealong"`, clicking Run on a code block or running `! …` in a session's
//! box reuses one interactive login shell per session instead of spawning a fresh shell per click.
//! Each run's command file is sourced in that shell (`. "$__ca_d/command"`), so `cd`, shell
//! variables (`D=$(mktemp -d)`), exports and aliases carry across consecutive commands in a
//! walkthrough.
//!
//! Runs arrive over a per-terminal named pipe (`next`), keeping stdin attached to the PTY so
//! interactive prompts (`terraform`, `sudo`, `read`) work as usual. Output capture and exit codes
//! are delimited by private OSC 7777 markers carrying a per-runner token, stripped in terminals.rs
//! before reaching Ghostty's screen; terminals.rs flushes `output` before writing `exit`, so
//! `terminal::report_ended` never reads a half-flushed file.

use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::os;
use crate::util::now_ms;

/// Private OSC sequence prefix emitted by the runner script around each sourced command.
const PREFIX: &[u8] = b"\x1b]7777;";
/// Upper bound on a marker sequence so an unrelated escape never stalls screen output.
const MAX_MARKER: usize = 256;

/// Files in a runner's control folder (`runs_dir()/.runners/<id>`).
pub const RUNNERS_DIR: &str = ".runners";
const FIFO: &str = "next";
const SCRIPT: &str = "runner.sh";

/// Files written in a run's folder (`runs_dir()/<run-id>`) for or by the runner.
pub const HEADER: &str = "header";
pub const CWD_FILE: &str = "cwd";
pub const AFTER_CWD_FILE: &str = "after_cwd";

/// Environment variables handed to the runner shell at startup.
pub const ENV_FIFO: &str = "CODEALONG_RUNNER_FIFO";
pub const ENV_TOKEN: &str = "CODEALONG_RUNNER_TOKEN";
pub const ENV_SCRIPT: &str = "CODEALONG_RUNNER_SCRIPT";
pub const ENV_FIRST: &str = "CODEALONG_FIRST_RUN";

/// Command passed to `shell -i -c` to launch the persistent runner loop.
pub const START_CMD: &str = ". \"$CODEALONG_RUNNER_SCRIPT\"";

/// A runner terminal's state, kept across a server hand-over (`terminals::Handed`) so a relaunch
/// leaves the live shell reusable and preserves capture for any run in flight.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RunnerState {
    /// Control folder holding `next` (FIFO) and `runner.sh`. Removed when the terminal closes.
    pub control: PathBuf,
    /// Per-runner token in the OSC 7777 markers so command output can't spoof start or end.
    pub token: String,
    /// The run currently executing in this runner, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<ActiveRun>,
}

/// A run dispatched to a runner terminal.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ActiveRun {
    pub id: String,
    pub dir: PathBuf,
    /// True once the runner's `ca-start` marker was seen and PTY bytes are being written to
    /// `dir/output`.
    #[serde(default)]
    pub capturing: bool,
}

/// What ended when the runner finished a command.
#[derive(Clone, Debug, PartialEq)]
pub struct EndedRun {
    pub id: String,
    pub exit_code: i32,
    pub after_cwd: Option<String>,
}

/// What feeding a PTY output chunk into `Runner` produced.
pub struct Fed {
    /// Bytes to feed to the terminal emulator and attached taps (with runner markers stripped).
    pub screen: Vec<u8>,
    /// Runs that completed in this chunk (normally at most one).
    pub ended: Vec<EndedRun>,
}

/// Live runner state held by a terminal thread in `terminals.rs`.
pub struct Runner {
    state: RunnerState,
    scan: MarkerScan,
    output: Option<File>,
}

impl Runner {
    pub fn new(state: RunnerState) -> Self {
        let output = state.active.as_ref().filter(|a| a.capturing).and_then(|a| open_output(&a.dir).ok());
        let scan = MarkerScan::new(state.token.clone());
        Self { state, scan, output }
    }

    pub fn is_busy(&self) -> bool {
        self.state.active.is_some()
    }

    pub fn snapshot(&self) -> RunnerState {
        self.state.clone()
    }

    /// Sends a new run to an idle runner shell through its FIFO. Fails without blocking if the
    /// runner shell has exited (`ENXIO`), letting the caller spawn a fresh runner instead.
    pub fn dispatch(&mut self, id: String, dir: PathBuf) -> std::io::Result<()> {
        let line = format!("{}\n", dir.display());
        os::files::write_fifo(&self.state.control.join(FIFO), line.as_bytes())?;
        self.state.active = Some(ActiveRun { id, dir, capturing: false });
        self.output = None;
        Ok(())
    }

    /// Processes a chunk of PTY output: strips runner markers, captures output bytes for the active
    /// run between `ca-start` and `ca-end`, and writes `exit` once `output` is flushed.
    pub fn feed(&mut self, bytes: &[u8]) -> Fed {
        let events = self.scan.feed(bytes);
        let mut screen = Vec::with_capacity(bytes.len());
        let mut ended = Vec::new();
        for ev in events {
            match ev {
                Event::Chunk(data) => {
                    screen.extend_from_slice(&data);
                    if self.state.active.as_ref().is_some_and(|a| a.capturing) {
                        if let Some(f) = &mut self.output {
                            let _ = f.write_all(&data);
                            let _ = f.flush();
                        }
                    }
                }
                Event::Started(id) => {
                    if let Some(a) = &mut self.state.active {
                        if a.id == id {
                            a.capturing = true;
                            self.output = open_output(&a.dir).ok();
                        }
                    }
                }
                Event::Ended(id, code) => {
                    if self.state.active.as_ref().is_some_and(|a| a.id == id) {
                        if let Some(mut f) = self.output.take() {
                            let _ = f.flush();
                        }
                        if let Some(a) = self.state.active.take() {
                            let after_cwd = read_valid_dir(&a.dir.join(AFTER_CWD_FILE));
                            write_exit(&a.dir, code);
                            ended.push(EndedRun { id, exit_code: code, after_cwd });
                        }
                    }
                }
            }
        }
        Fed { screen, ended }
    }

    /// Finalizes any in-flight run if the runner shell itself exited (e.g. the command ran `exit`
    /// or `set -e` triggered), so `output` is flushed and `exit` is written before the tab closes.
    pub fn finish_on_exit(&mut self, code: i32) {
        if let Some(mut f) = self.output.take() {
            let _ = f.flush();
        }
        if let Some(a) = self.state.active.take() {
            if !a.dir.join("exit").exists() {
                write_exit(&a.dir, code);
            }
        }
    }

    /// Removes the runner's control folder (`next` FIFO and `runner.sh`).
    pub fn cleanup(&self) {
        let _ = std::fs::remove_dir_all(&self.state.control);
    }
}

fn open_output(dir: &Path) -> std::io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    os::files::create_mode(&mut opts, 0o600).open(dir.join("output"))
}

fn write_exit(dir: &Path, code: i32) {
    let tmp = dir.join("exit.new");
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    if let Ok(mut f) = os::files::create_mode(&mut opts, 0o600).open(&tmp) {
        if f.write_all(format!("{code}\n").as_bytes()).is_ok() {
            let _ = std::fs::rename(&tmp, dir.join("exit"));
        }
    }
}

fn read_valid_dir(path: &Path) -> Option<String> {
    let s = std::fs::read_to_string(path).ok()?.trim().to_string();
    (!s.is_empty() && Path::new(&s).is_dir()).then_some(s)
}

/// Creates a runner's control folder with its FIFO (`next`) and `runner.sh`, returning the path to
/// `runner.sh` and the FIFO.
pub fn setup(control: &Path) -> Result<(PathBuf, PathBuf)> {
    std::fs::create_dir_all(control).with_context(|| format!("creating {}", control.display()))?;
    let _ = os::files::set_mode(control, 0o700);
    let fifo = control.join(FIFO);
    os::files::mkfifo(&fifo, 0o600).with_context(|| format!("creating fifo {}", fifo.display()))?;
    let script = control.join(SCRIPT);
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    let mut f = os::files::create_mode(&mut opts, 0o600).open(&script).with_context(|| format!("writing {}", script.display()))?;
    f.write_all(runner_script().as_bytes())?;
    Ok((fifo, script))
}

/// Writes the header line printed before a command in the runner tab (`dir/header`).
pub fn write_header(dir: &Path, text: &str) -> Result<()> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    let mut f = os::files::create_mode(&mut opts, 0o600).open(dir.join(HEADER))?;
    f.write_all(text.as_bytes())?;
    Ok(())
}

/// Reads the cwd recorded by the runner right before sourcing a run's command, when present and
/// valid.
pub fn recorded_cwd(dir: &Path) -> Option<PathBuf> {
    read_valid_dir(&dir.join(CWD_FILE)).map(PathBuf::from)
}

/// The shell a persistent runner starts: your login shell when it speaks POSIX sh syntax
/// (`zsh`, `bash`, `ksh`, `sh`), else `/bin/sh`, matching `terminal::wrapper`.
pub fn runner_shell() -> PathBuf {
    let login = crate::launch::login_shell();
    let name = Path::new(&login).file_name().and_then(|n| n.to_str()).unwrap_or("");
    match name {
        "zsh" | "bash" | "ksh" | "sh" => PathBuf::from(login),
        _ => PathBuf::from("/bin/sh"),
    }
}

/// Unique token per runner instance, mixed into its OSC 7777 markers.
pub fn new_token() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("{:x}-{:x}-{}", std::process::id(), now_ms() as u64, n)
}

/// Removes stale runner control folders left behind by a crashed server.
pub fn prune_stale(runs_dir: &Path, live_controls: &[PathBuf]) {
    let dir = runs_dir.join(RUNNERS_DIR);
    let Ok(entries) = std::fs::read_dir(&dir) else { return };
    let cutoff = std::time::SystemTime::now().checked_sub(std::time::Duration::from_secs(600));
    for e in entries.flatten() {
        let p = e.path();
        if live_controls.iter().any(|c| c == &p) {
            continue;
        }
        let old = cutoff.is_some_and(|c| std::fs::metadata(&p).and_then(|m| m.modified()).is_ok_and(|m| m < c));
        if old {
            let _ = std::fs::remove_dir_all(&p);
        }
    }
}

/// The top-level shell loop sourced by a persistent runner terminal.
///
/// Runs at top-level (not inside a shell function) so `cd`, shell variables (`D=...`), `export`,
/// `declare`/`typeset`, `alias`, and `fnm`/`nvm` switches persist identically to an interactive
/// shell. Uses `__ca_*` variable names, `command` builtins, and `>|` clobber redirects so user
/// variables, aliases or `noclobber` cannot break the loop.
pub fn runner_script() -> &'static str {
    r#"# Persistent command runner for a Codealong session (terminal_runner.rs).
__ca_fifo="$CODEALONG_RUNNER_FIFO"
__ca_tok="$CODEALONG_RUNNER_TOKEN"
__ca_d="${CODEALONG_FIRST_RUN:-}"
unset CODEALONG_FIRST_RUN
exec 3<>"$__ca_fifo"
while true; do
  if [ -z "$__ca_d" ]; then
    trap ':' INT
    IFS= read -r __ca_d <&3 || break
    [ -n "$__ca_d" ] || continue
  fi
  if ! command mkdir "$__ca_d/started" 2>/dev/null; then
    __ca_d=""
    continue
  fi
  command printf '%s %s\n' "$$" "$PPID" >| "$__ca_d/pids.new" && command mv -f "$__ca_d/pids.new" "$__ca_d/pids"
  command printf '%s' "$$" >| "$__ca_d/shell"
  __ca_pwd=$(command pwd -P 2>/dev/null || command pwd)
  command printf '%s' "$__ca_pwd" >| "$__ca_d/cwd"
  __ca_says=$(command cat "$__ca_d/header" 2>/dev/null)
  command printf '\n\033[2m%s\033[0m\n' "$__ca_says"
  command sed 's/^/  /' "$__ca_d/command"
  command printf '\n'
  __ca_id="${__ca_d##*/}"
  command printf '\033]7777;ca-start;%s;%s\007' "$__ca_tok" "$__ca_id"
  trap 'return 130 2>/dev/null || :' INT
  . "$__ca_d/command"
  __ca_s=$?
  trap ':' INT
  __ca_after=$(command pwd -P 2>/dev/null || command pwd)
  command printf '%s' "$__ca_after" >| "$__ca_d/after_cwd"
  command printf '\033]7777;ca-end;%s;%s;%s\007' "$__ca_tok" "$__ca_id" "$__ca_s"
  case "$__ca_after" in
    "$HOME") __ca_shown="~" ;;
    "$HOME"/*) __ca_shown="~/${__ca_after#"$HOME"/}" ;;
    *) __ca_shown="$__ca_after" ;;
  esac
  command printf '\n\033[2mIt exited with status %s. Ready in %s.\033[0m\n' "$__ca_s" "$__ca_shown"
  __ca_d=""
done
"#
}

/// Events produced by `MarkerScan` from a raw PTY byte stream.
#[derive(Debug, PartialEq, Eq)]
enum Event {
    Chunk(Vec<u8>),
    Started(String),
    Ended(String, i32),
}

/// Streaming scanner that strips `\x1b]7777;ca-start;<tok>;<id>\x07` and
/// `\x1b]7777;ca-end;<tok>;<id>;<code>\x07` across arbitrary chunk boundaries.
struct MarkerScan {
    token: String,
    pending: Vec<u8>,
}

impl MarkerScan {
    fn new(token: String) -> Self {
        Self { token, pending: Vec::new() }
    }

    fn feed(&mut self, bytes: &[u8]) -> Vec<Event> {
        let mut buf = if self.pending.is_empty() {
            bytes.to_vec()
        } else {
            let mut b = std::mem::take(&mut self.pending);
            b.extend_from_slice(bytes);
            b
        };
        let mut events: Vec<Event> = Vec::new();
        let mut plain: Vec<u8> = Vec::new();
        let flush_plain = |plain: &mut Vec<u8>, events: &mut Vec<Event>| {
            if !plain.is_empty() {
                events.push(Event::Chunk(std::mem::take(plain)));
            }
        };
        let mut pos = 0;
        while pos < buf.len() {
            let Some(rel) = buf[pos..].iter().position(|&b| b == b'\x1b') else {
                plain.extend_from_slice(&buf[pos..]);
                break;
            };
            if rel > 0 {
                plain.extend_from_slice(&buf[pos..pos + rel]);
                pos += rel;
            }
            let rem = &buf[pos..];
            if rem.len() < PREFIX.len() {
                if PREFIX.starts_with(rem) {
                    self.pending = rem.to_vec();
                    break;
                }
                plain.push(rem[0]);
                pos += 1;
                continue;
            }
            if !rem.starts_with(PREFIX) {
                plain.push(rem[0]);
                pos += 1;
                continue;
            }
            let after_prefix = &rem[PREFIX.len()..];
            if let Some(bel) = after_prefix.iter().position(|&b| b == b'\x07') {
                let body = &after_prefix[..bel];
                if let Some(ev) = self.parse(body) {
                    flush_plain(&mut plain, &mut events);
                    events.push(ev);
                } else {
                    plain.extend_from_slice(&rem[..PREFIX.len() + bel + 1]);
                }
                pos += PREFIX.len() + bel + 1;
            } else if rem.len() <= MAX_MARKER {
                self.pending = rem.to_vec();
                break;
            } else {
                plain.push(rem[0]);
                pos += 1;
            }
        }
        buf.clear();
        flush_plain(&mut plain, &mut events);
        events
    }

    fn parse(&self, body: &[u8]) -> Option<Event> {
        let text = std::str::from_utf8(body).ok()?;
        let mut parts = text.split(';');
        match parts.next()? {
            "ca-start" => {
                let tok = parts.next()?;
                let id = parts.next()?;
                (tok == self.token && parts.next().is_none() && !id.is_empty()).then(|| Event::Started(id.to_string()))
            }
            "ca-end" => {
                let tok = parts.next()?;
                let id = parts.next()?;
                let code = parts.next()?.parse::<i32>().ok()?;
                (tok == self.token && parts.next().is_none() && !id.is_empty()).then(|| Event::Ended(id.to_string(), code))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_scan_strips_markers_and_handles_byte_by_byte_splits() {
        let input = b"header\n\x1b]7777;ca-start;tok1;run-a\x07\x1b[32mhello\x1b[0m\n\x1b]7777;ca-end;tok1;run-a;42\x07footer\n";
        // Whole chunk at once
        let mut whole = MarkerScan::new("tok1".into());
        assert_eq!(
            whole.feed(input),
            vec![
                Event::Chunk(b"header\n".to_vec()),
                Event::Started("run-a".into()),
                Event::Chunk(b"\x1b[32mhello\x1b[0m\n".to_vec()),
                Event::Ended("run-a".into(), 42),
                Event::Chunk(b"footer\n".to_vec()),
            ]
        );
        // One byte at a time
        let mut split = MarkerScan::new("tok1".into());
        let mut events = Vec::new();
        for b in input {
            for ev in split.feed(&[*b]) {
                match (events.last_mut(), ev) {
                    (Some(Event::Chunk(prev)), Event::Chunk(next)) => prev.extend_from_slice(&next),
                    (_, ev) => events.push(ev),
                }
            }
        }
        assert_eq!(
            events,
            vec![
                Event::Chunk(b"header\n".to_vec()),
                Event::Started("run-a".into()),
                Event::Chunk(b"\x1b[32mhello\x1b[0m\n".to_vec()),
                Event::Ended("run-a".into(), 42),
                Event::Chunk(b"footer\n".to_vec()),
            ]
        );
    }

    #[test]
    fn marker_scan_ignores_spoofed_tokens_and_other_osc_sequences() {
        let mut scan = MarkerScan::new("real".into());
        let spoof = b"before\x1b]7777;ca-end;fake;run-1;0\x07\x1b]0;title\x07after";
        assert_eq!(scan.feed(spoof), vec![Event::Chunk(spoof.to_vec())]);
    }

    #[test]
    fn runner_captures_only_between_start_and_end_and_writes_exit() {
        let scratch = crate::fixtures::scratch("runner-capture");
        let run_dir = scratch.join("run-1");
        let after = scratch.join("sub");
        std::fs::create_dir_all(&run_dir).unwrap();
        std::fs::create_dir_all(&after).unwrap();
        std::fs::write(run_dir.join(AFTER_CWD_FILE), after.to_string_lossy().as_bytes()).unwrap();
        let state = RunnerState {
            control: scratch.join("ctrl"),
            token: "t1".into(),
            active: Some(ActiveRun { id: "run-1".into(), dir: run_dir.clone(), capturing: false }),
        };
        let mut runner = Runner::new(state);
        let fed = runner.feed(b"header\n\x1b]7777;ca-start;t1;run-1\x07line 1\nline 2\n\x1b]7777;ca-end;t1;run-1;7\x07Ready.\n");
        assert_eq!(fed.screen, b"header\nline 1\nline 2\nReady.\n");
        assert_eq!(fed.ended, vec![EndedRun { id: "run-1".into(), exit_code: 7, after_cwd: Some(after.to_string_lossy().into_owned()) }]);
        assert!(!runner.is_busy());
        assert_eq!(std::fs::read_to_string(run_dir.join("output")).unwrap(), "line 1\nline 2\n");
        assert_eq!(std::fs::read_to_string(run_dir.join("exit")).unwrap().trim(), "7");
    }

    #[test]
    fn runner_writes_exit_when_shell_exits_mid_run() {
        let scratch = crate::fixtures::scratch("runner-exit");
        let run_dir = scratch.join("run-2");
        std::fs::create_dir_all(&run_dir).unwrap();
        let state = RunnerState {
            control: scratch.join("ctrl"),
            token: "t2".into(),
            active: Some(ActiveRun { id: "run-2".into(), dir: run_dir.clone(), capturing: false }),
        };
        let mut runner = Runner::new(state);
        let _ = runner.feed(b"\x1b]7777;ca-start;t2;run-2\x07boom\n");
        runner.finish_on_exit(3);
        assert!(!runner.is_busy());
        assert_eq!(std::fs::read_to_string(run_dir.join("output")).unwrap(), "boom\n");
        assert_eq!(std::fs::read_to_string(run_dir.join("exit")).unwrap().trim(), "3");
    }
}
