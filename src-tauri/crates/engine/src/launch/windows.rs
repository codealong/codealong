//! The terminal on Windows, `[apps] terminal = "terminal"` there as on Linux: Windows Terminal
//! (`wt.exe`, which Windows 11 has). It takes no scripts and no keys from outside, so a new
//! terminal is a new window running what Codealong would have typed, which Codealong can't type
//! into, find or bring forward afterwards. What Codealong types is a POSIX shell's (sh's quoting,
//! the `$VAR`s of the environment it sets), so the window runs it in Git Bash's bash, which Claude
//! Code needs on Windows too, from a script beside the others' launchers (launch.rs `launcher`),
//! since Windows Terminal takes a `;` on its command line for one of its own.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, Result};

use super::{launcher_script_text, next_launcher_path, on_path, typed_line, HostKind, Placement, Submit, Terminal, TerminalHost, Typed};

/// The names Windows Terminal's processes have: the window's, and the console host each tab
/// runs its program under.
const PROCESSES: [&str; 2] = ["WindowsTerminal", "OpenConsole"];

fn wt() -> Option<PathBuf> {
    on_path("wt")
}

/// Git Bash's bash (`procs::git_bash`), or in a test the one it stages.
fn bash() -> Option<PathBuf> {
    #[cfg(any(test, feature = "in-tests"))]
    if let Some(staged) = super::stage::on_path("bash") {
        return staged;
    }
    crate::procs::git_bash()
}

/// The script a new window's bash runs: it deletes itself, goes to `dir`, sets `env`, runs `line`
/// and stays as a login shell, as a new tab's shell would once the line was typed.
fn script_text(path: &Path, dir: &Path, env: &[(String, String)], line: &str) -> String {
    launcher_script_text(path, dir, env, Some(line), "exec bash -l")
}

/// What starts the window: Windows Terminal, in a window of its own at `dir`, named `label`,
/// running bash on the script.
fn window_args(wt: &Path, dir: &Path, label: Option<&str>, bash: &Path, script: &Path) -> Vec<String> {
    let mut args = vec![wt.to_string_lossy().into_owned(), "-w".into(), "new".into(), "new-tab".into(), "-d".into(), dir.to_string_lossy().into_owned()];
    if let Some(label) = label {
        args.extend(["--title".into(), label.replace(';', ",")]);
    }
    args.extend([bash.to_string_lossy().into_owned(), "-l".into(), script.to_string_lossy().into_owned()]);
    args
}

pub struct WindowsTerminal;

impl Terminal for WindowsTerminal {
    fn kind(&self) -> HostKind {
        HostKind::Windows
    }

    fn name(&self) -> &'static str {
        "Windows Terminal"
    }

    fn profile(&self) -> Option<&'static str> {
        Some("terminal")
    }

    fn installed(&self) -> bool {
        wt().is_some()
    }

    fn runs_as(&self, process: &str) -> bool {
        PROCESSES.contains(&process)
    }

    fn run(&self, place: Placement, dir: &Path, input: &str, env: &[(String, String)]) -> Result<()> {
        let wt = wt().ok_or_else(|| anyhow!("Windows Terminal isn't installed, and Codealong opens terminals on Windows in it."))?;
        let bash = bash().ok_or_else(|| anyhow!("Git Bash isn't installed: Codealong runs a new terminal's commands in its bash, as Claude Code needs it on Windows. Install Git for Windows."))?;
        let script = next_launcher_path();
        crate::store::write_private(&script, script_text(&script, dir, env, typed_line(input)))?;
        let all = window_args(&wt, dir, place.label, &bash, &script);
        let args: Vec<&str> = all[1..].iter().map(String::as_str).collect();
        crate::os::open::start_detached(&all[0], &args, Duration::from_secs(10))
    }

    fn focus_session(&self, _profile: &str, _pid: u32, _tty: &Path, _title: &str, _cwd: &Path) -> Result<Option<TerminalHost>> {
        Ok(None)
    }

    fn type_session(&self, _pid: u32, _cwd: &Path, _text: &str, _clear: bool, _submit: Submit, _passes: bool) -> Result<Typed> {
        Ok(Typed::Nowhere("Windows Terminal can't be typed into from outside".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_window_runs_what_would_be_typed_in_bash_from_a_script() {
        let script = Path::new("C:/Temp/codealong-launch-1-2.sh");
        let text = script_text(script, Path::new("C:/work/my app"), &[("CODEALONG_PROMPT".into(), "Fix it's bug".into()), ("BAD NAME".into(), "x".into())], "claude --session-id x");
        assert_eq!(text, "rm -f 'C:/Temp/codealong-launch-1-2.sh'\ncd 'C:/work/my app' 2>/dev/null\nexport CODEALONG_PROMPT='Fix it'\\''s bug'\nclaude --session-id x\nexec bash -l\n");
        let args = window_args(Path::new("C:/wt.exe"), Path::new("C:/work"), Some("app; fix"), Path::new("C:/Git/bin/bash.exe"), script);
        assert_eq!(args, ["C:/wt.exe", "-w", "new", "new-tab", "-d", "C:/work", "--title", "app, fix", "C:/Git/bin/bash.exe", "-l", "C:/Temp/codealong-launch-1-2.sh"]);
    }
}
