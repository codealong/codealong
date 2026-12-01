//! Persistent command runner for Codealong's own terminals (terminals.rs, terminal.rs).
//!
//! When `[apps] run_in = "codealong"`, clicking Run on a code block or running `! …` in a session's
//! box reuses one interactive login shell per session instead of spawning a fresh shell per click.
//! Each run's command file is sourced in that shell (`. "$__ca_d/command"`), so `cd`, shell
//! variables (`D=$(mktemp -d)`), exports and aliases carry across consecutive commands in a
//! walkthrough.
//!
//! Runs arrive over a per-terminal named pipe (`next`) on fd 9, keeping stdin attached to the PTY
//! so interactive prompts (`terraform`, `sudo`, `read`) work as usual. Output capture and exit
//! codes are delimited by private OSC 7777 markers carrying a per-runner random token, stripped in
//! terminals.rs before reaching Ghostty's screen; terminals.rs flushes `output` before writing
//! `exit`, so `terminal::report_ended` never reads a half-flushed file.

use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use codealong_sys::os;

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

/// Environment variables handed to the runner shell at startup (unset inside `runner.sh` right
/// after copying into non-exported shell variables so child processes never inherit them).
pub const ENV_FIFO: &str = "CODEALONG_RUNNER_FIFO";
pub const ENV_TOKEN: &str = "CODEALONG_RUNNER_TOKEN";
pub const ENV_SCRIPT: &str = "CODEALONG_RUNNER_SCRIPT";
pub const ENV_FIRST: &str = "CODEALONG_FIRST_RUN";

/// Command passed to `shell -i -c` to launch the persistent runner loop.
pub const START_CMD: &str = ". \"$CODEALONG_RUNNER_SCRIPT\"";

/// A runner terminal's state, kept across a server hand-over (`terminals::Handed`) so a relaunch
/// leaves the live shell reusable and preserves capture (including any partial OSC marker bytes)
/// for any run in flight.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RunnerState {
    /// Control folder holding `next` (FIFO) and `runner.sh`. Removed when the terminal closes.
    pub control: PathBuf,
    /// Per-runner random token in the OSC 7777 markers so command output can't spoof start or end.
    pub token: String,
    /// The run currently executing in this runner, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<ActiveRun>,
    /// Any incomplete OSC 7777 prefix buffered by `MarkerScan` at hand-over time so a marker split
    /// across the hand-over boundary is still matched by the next server.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<u8>,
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

/// What ended when the runner finished or skipped a command.
#[derive(Clone, Debug, PartialEq)]
pub struct EndedRun {
    pub id: String,
    /// Exit status of the command, or `None` if the runner skipped a duplicate/already-started run
    /// without running it.
    pub exit_code: Option<i32>,
    pub after_cwd: Option<String>,
}

/// What feeding a PTY output chunk into `Runner` produced.
pub struct Fed {
    /// Bytes to feed to the terminal emulator and attached taps (with runner markers stripped).
    pub screen: Vec<u8>,
    /// Runs that completed or were skipped in this chunk (normally at most one).
    pub ended: Vec<EndedRun>,
}

/// Live runner state held by a terminal thread in `terminals.rs`.
pub struct Runner {
    state: RunnerState,
    scan: MarkerScan,
    output: Option<File>,
}

impl Runner {
    pub fn new(mut state: RunnerState) -> Self {
        let output = state.active.as_ref().filter(|a| a.capturing).and_then(|a| open_output(&a.dir).ok());
        let pending = std::mem::take(&mut state.pending);
        let scan = MarkerScan::with_pending(state.token.clone(), pending);
        Self { state, scan, output }
    }

    pub fn is_busy(&self) -> bool {
        self.state.active.is_some()
    }

    pub fn active_id(&self) -> Option<&str> {
        self.state.active.as_ref().map(|a| a.id.as_str())
    }

    pub fn snapshot(&self) -> RunnerState {
        RunnerState { pending: self.scan.pending.clone(), ..self.state.clone() }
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
                            ended.push(EndedRun { id, exit_code: Some(code), after_cwd });
                        }
                    }
                }
                Event::Skipped(id) => {
                    if self.state.active.as_ref().is_some_and(|a| a.id == id) {
                        self.output = None;
                        self.state.active = None;
                        ended.push(EndedRun { id, exit_code: None, after_cwd: None });
                    }
                }
            }
        }
        Fed { screen, ended }
    }

    /// Finalizes any in-flight run if the runner shell itself exited (e.g. the command ran `exit`
    /// or `set -e` triggered), so `output` is flushed and `exit` is written before the tab ends.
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
/// the FIFO and `runner.sh`.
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
    let login = crate::login_shell();
    let name = Path::new(&login).file_name().and_then(|n| n.to_str()).unwrap_or("");
    match name {
        "zsh" | "bash" | "ksh" | "sh" => PathBuf::from(login),
        _ => PathBuf::from("/bin/sh"),
    }
}

/// Cryptographically random token per runner instance, mixed into its OSC 7777 markers so
/// untrusted command output cannot predict or spoof start/end markers.
pub fn new_token() -> String {
    let mut bytes = [0u8; 16];
    os::system::random_bytes(&mut bytes);
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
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
/// shell. Copies startup env vars into non-exported `__ca_*` vars and unsets the exported ones so
/// child processes cannot read the token or FIFO path. Uses fd 9, `command` builtins, and `>|`
/// clobber redirects so user scripts, aliases, or `noclobber` cannot break the loop, and resets
/// `set +e +u` after each block so strict options from one block do not poison later ones.
pub fn runner_script() -> &'static str {
    r#"# Persistent command runner for a Codealong session (terminal_runner.rs).
__ca_fifo="$CODEALONG_RUNNER_FIFO"
__ca_tok="$CODEALONG_RUNNER_TOKEN"
__ca_d="${CODEALONG_FIRST_RUN:-}"
unset CODEALONG_RUNNER_FIFO CODEALONG_RUNNER_TOKEN CODEALONG_RUNNER_SCRIPT CODEALONG_FIRST_RUN
exec 9<>"$__ca_fifo"
while true; do
  if [ -z "$__ca_d" ]; then
    trap ':' INT
    IFS= read -r __ca_d <&9
    __ca_rs=$?
    if [ "$__ca_rs" -ne 0 ]; then
      [ "$__ca_rs" -gt 128 ] && { __ca_d=""; continue; }
      break
    fi
    [ -n "$__ca_d" ] || continue
  fi
  __ca_id="${__ca_d##*/}"
  if ! PATH="${PATH:+$PATH:}/usr/bin:/bin" command mkdir "$__ca_d/started" 2>/dev/null; then
    if [ -d "$__ca_d/started" ]; then
      PATH="${PATH:+$PATH:}/usr/bin:/bin" command printf '\033]7777;ca-skip;%s;%s\007' "$__ca_tok" "$__ca_id"
    else
      PATH="${PATH:+$PATH:}/usr/bin:/bin" command printf '\033]7777;ca-start;%s;%s\007' "$__ca_tok" "$__ca_id"
      PATH="${PATH:+$PATH:}/usr/bin:/bin" command printf 'Codealong could not start this command in %s.\n' "$__ca_d"
      PATH="${PATH:+$PATH:}/usr/bin:/bin" command printf '\033]7777;ca-end;%s;%s;1\007' "$__ca_tok" "$__ca_id"
    fi
    __ca_d=""
    continue
  fi
  PATH="${PATH:+$PATH:}/usr/bin:/bin" command printf '%s %s\n' "$$" "$PPID" >| "$__ca_d/pids.new" && PATH="${PATH:+$PATH:}/usr/bin:/bin" command mv -f "$__ca_d/pids.new" "$__ca_d/pids"
  PATH="${PATH:+$PATH:}/usr/bin:/bin" command printf '%s' "$$" >| "$__ca_d/shell"
  __ca_pwd=$(PATH="${PATH:+$PATH:}/usr/bin:/bin" command pwd -P 2>/dev/null || PATH="${PATH:+$PATH:}/usr/bin:/bin" command pwd)
  PATH="${PATH:+$PATH:}/usr/bin:/bin" command printf '%s' "$__ca_pwd" >| "$__ca_d/cwd"
  __ca_says=$(PATH="${PATH:+$PATH:}/usr/bin:/bin" command cat "$__ca_d/header" 2>/dev/null)
  PATH="${PATH:+$PATH:}/usr/bin:/bin" command printf '\n\033[2m%s\033[0m\n' "$__ca_says"
  PATH="${PATH:+$PATH:}/usr/bin:/bin" command sed 's/^/  /' "$__ca_d/command"
  PATH="${PATH:+$PATH:}/usr/bin:/bin" command printf '\n'
  exec 9<&-
  PATH="${PATH:+$PATH:}/usr/bin:/bin" command printf '\033]7777;ca-start;%s;%s\007' "$__ca_tok" "$__ca_id"
  trap 'return 130 2>/dev/null || :' INT
  . "$__ca_d/command"
  __ca_s=$?
  { set +e +u +x +v; } 2>/dev/null || true
  trap ':' INT
  exec 9<>"$__ca_fifo"
  __ca_after=$(PATH="${PATH:+$PATH:}/usr/bin:/bin" command pwd -P 2>/dev/null || PATH="${PATH:+$PATH:}/usr/bin:/bin" command pwd)
  PATH="${PATH:+$PATH:}/usr/bin:/bin" command printf '%s' "$__ca_after" >| "$__ca_d/after_cwd"
  PATH="${PATH:+$PATH:}/usr/bin:/bin" command printf '\033]7777;ca-end;%s;%s;%s\007' "$__ca_tok" "$__ca_id" "$__ca_s"
  case "$__ca_after" in
    "$HOME") __ca_shown="~" ;;
    "$HOME"/*) __ca_shown="~/${__ca_after#"$HOME"/}" ;;
    *) __ca_shown="$__ca_after" ;;
  esac
  PATH="${PATH:+$PATH:}/usr/bin:/bin" command printf '\n\033[2mIt exited with status %s. Ready in %s.\033[0m\n' "$__ca_s" "$__ca_shown"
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
    Skipped(String),
}

/// Streaming scanner that strips `\x1b]7777;ca-start;<tok>;<id>\x07`,
/// `\x1b]7777;ca-end;<tok>;<id>;<code>\x07`, and `\x1b]7777;ca-skip;<tok>;<id>\x07` across
/// arbitrary chunk boundaries without letting malformed or ST-terminated OSC sequences swallow a
/// real marker after them.
struct MarkerScan {
    token: String,
    pending: Vec<u8>,
}

impl MarkerScan {
    fn with_pending(token: String, pending: Vec<u8>) -> Self {
        Self { token, pending }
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
            // A real marker is at most `MAX_MARKER` bytes and never contains ESC between PREFIX
            // and BEL. Bound the single scan to `MAX_MARKER - PREFIX.len()` so repeated malformed
            // or ST-terminated `\x1b]7777;...\x1b\\` sequences run in linear time, and emit only
            // `rem[0]` on failure so the loop re-scans and matches any subsequent real marker.
            let limit = (MAX_MARKER - PREFIX.len()).min(after_prefix.len());
            match after_prefix[..limit].iter().position(|&b| b == b'\x07' || b == b'\x1b') {
                Some(end) if after_prefix[end] == b'\x07' => {
                    if let Some(ev) = self.parse(&after_prefix[..end]) {
                        flush_plain(&mut plain, &mut events);
                        events.push(ev);
                        pos += PREFIX.len() + end + 1;
                    } else {
                        plain.push(rem[0]);
                        pos += 1;
                    }
                }
                Some(_) => {
                    plain.push(rem[0]);
                    pos += 1;
                }
                None if rem.len() <= MAX_MARKER => {
                    self.pending = rem.to_vec();
                    break;
                }
                None => {
                    plain.push(rem[0]);
                    pos += 1;
                }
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
            "ca-skip" => {
                let tok = parts.next()?;
                let id = parts.next()?;
                (tok == self.token && parts.next().is_none() && !id.is_empty()).then(|| Event::Skipped(id.to_string()))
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
        let mut whole = MarkerScan::with_pending("tok1".into(), Vec::new());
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
        let mut split = MarkerScan::with_pending("tok1".into(), Vec::new());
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
        let mut scan = MarkerScan::with_pending("real".into(), Vec::new());
        let spoof = b"before\x1b]7777;ca-end;fake;run-1;0\x07\x1b]0;title\x07after";
        assert_eq!(scan.feed(spoof), vec![Event::Chunk(spoof.to_vec())]);
    }

    #[test]
    fn marker_scan_unterminated_or_st_osc_does_not_swallow_real_end_marker() {
        // Unterminated `\x1b]7777;...` right before the real `ca-end`.
        let mut scan = MarkerScan::with_pending("tok1".into(), Vec::new());
        let input = b"out\x1b]7777;unterminated\x1b]7777;ca-end;tok1;run-1;0\x07after";
        assert_eq!(
            scan.feed(input),
            vec![
                Event::Chunk(b"out\x1b]7777;unterminated".to_vec()),
                Event::Ended("run-1".into(), 0),
                Event::Chunk(b"after".to_vec()),
            ]
        );
        // ST-terminated (`\x1b\\`) `\x1b]7777;...` right before the real `ca-end`, split across chunks.
        let mut split = MarkerScan::with_pending("tok1".into(), Vec::new());
        let ev1 = split.feed(b"a\x1b]7777;foo");
        assert_eq!(ev1, vec![Event::Chunk(b"a".to_vec())]);
        let ev2 = split.feed(b"\x1b\\\x1b]7777;ca-end;tok1;run-2;9\x07b");
        assert_eq!(
            ev2,
            vec![
                Event::Chunk(b"\x1b]7777;foo\x1b\\".to_vec()),
                Event::Ended("run-2".into(), 9),
                Event::Chunk(b"b".to_vec()),
            ]
        );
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
            pending: Vec::new(),
        };
        let mut runner = Runner::new(state);
        let fed = runner.feed(b"header\n\x1b]7777;ca-start;t1;run-1\x07line 1\nline 2\n\x1b]7777;ca-end;t1;run-1;7\x07Ready.\n");
        assert_eq!(fed.screen, b"header\nline 1\nline 2\nReady.\n");
        assert_eq!(fed.ended, vec![EndedRun { id: "run-1".into(), exit_code: Some(7), after_cwd: Some(after.to_string_lossy().into_owned()) }]);
        assert!(!runner.is_busy());
        assert_eq!(std::fs::read_to_string(run_dir.join("output")).unwrap(), "line 1\nline 2\n");
        assert_eq!(std::fs::read_to_string(run_dir.join("exit")).unwrap().trim(), "7");
    }

    #[test]
    fn runner_clears_busy_on_skip_without_writing_exit() {
        let scratch = crate::fixtures::scratch("runner-skip");
        let run_dir = scratch.join("run-dup");
        std::fs::create_dir_all(&run_dir).unwrap();
        let state = RunnerState {
            control: scratch.join("ctrl"),
            token: "t3".into(),
            active: Some(ActiveRun { id: "run-dup".into(), dir: run_dir.clone(), capturing: false }),
            pending: Vec::new(),
        };
        let mut runner = Runner::new(state);
        let fed = runner.feed(b"\x1b]7777;ca-skip;t3;run-dup\x07");
        assert_eq!(fed.ended, vec![EndedRun { id: "run-dup".into(), exit_code: None, after_cwd: None }]);
        assert!(!runner.is_busy());
        assert!(!run_dir.join("exit").exists());
    }

    #[test]
    fn runner_snapshot_preserves_split_marker_across_hand_over() {
        let scratch = crate::fixtures::scratch("runner-handover-marker");
        let run_dir = scratch.join("run-split");
        std::fs::create_dir_all(&run_dir).unwrap();
        let state = RunnerState {
            control: scratch.join("ctrl"),
            token: "tok-h".into(),
            active: Some(ActiveRun { id: "run-split".into(), dir: run_dir.clone(), capturing: false }),
            pending: Vec::new(),
        };
        let mut before = Runner::new(state);
        let fed1 = before.feed(b"\x1b]7777;ca-start;tok-h;run-split\x07hello\n\x1b]7777;ca-end;tok-h;");
        assert!(fed1.ended.is_empty());
        assert!(before.is_busy());
        let snap = before.snapshot();
        assert!(!snap.pending.is_empty(), "partial marker kept in snapshot");

        let mut after = Runner::new(snap);
        let fed2 = after.feed(b"run-split;0\x07Ready.\n");
        assert_eq!(fed2.ended, vec![EndedRun { id: "run-split".into(), exit_code: Some(0), after_cwd: None }]);
        assert!(!after.is_busy());
        assert_eq!(std::fs::read_to_string(run_dir.join("output")).unwrap(), "hello\n");
        assert_eq!(std::fs::read_to_string(run_dir.join("exit")).unwrap().trim(), "0");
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
            pending: Vec::new(),
        };
        let mut runner = Runner::new(state);
        let _ = runner.feed(b"\x1b]7777;ca-start;t2;run-2\x07boom\n");
        runner.finish_on_exit(3);
        assert!(!runner.is_busy());
        assert_eq!(std::fs::read_to_string(run_dir.join("output")).unwrap(), "boom\n");
        assert_eq!(std::fs::read_to_string(run_dir.join("exit")).unwrap().trim(), "3");
    }

    #[test]
    fn new_token_is_32_random_hex_chars() {
        let (a, b) = (new_token(), new_token());
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn marker_scan_handles_many_st_sequences_linearly_before_real_end() {
        let mut scan = MarkerScan::with_pending("tok1".into(), Vec::new());
        let mut input = Vec::new();
        for _ in 0..5_000 {
            input.extend_from_slice(b"\x1b]7777;noise\x1b\\");
        }
        input.extend_from_slice(b"\x1b]7777;ca-end;tok1;run-lin;0\x07");
        let events = scan.feed(&input);
        assert!(matches!(events.last(), Some(Event::Ended(id, 0)) if id == "run-lin"));
    }
}
