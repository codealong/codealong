//! Hold new builds (`[updates] hold`, Settings › General), in Codealong Dev. While the app is open,
//! scripts/relaunch.sh keeps the build it made aside, in the shared build folder's held/, rather
//! than quitting the app for it, and says what it kept in `held-build.json` beside the settings.
//! The app offers it (updates.rs `View::held`: the sidebar's New build ready · Switch, and Settings),
//! and Switch runs `relaunch.sh --switch` from the main checkout, which quits this app and opens
//! that build as a relaunch would have. A build that changed the engine hands the server over in
//! place as it opens (serve.rs), which takes seconds on a quiet Mac and has taken minutes on one
//! short of memory (2026-12-03): holding lets you pick when. Release builds never see a held build:
//! they wait for Restart to update already.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

/// How often the app looks at the file for a build kept aside: a stat, nothing more.
const LOOK_EVERY: Duration = Duration::from_secs(3);

/// A build relaunch.sh kept aside, as it wrote it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "HeldBuild"))]
#[serde(rename_all = "camelCase")]
pub struct Held {
    /// The bundle that waits, in the shared build folder's held/.
    pub bundle: String,
    /// The commit it was built from.
    pub commit: String,
    /// Whether the checkout had no uncommitted changes, so the build is that commit and no more.
    pub clean: bool,
    /// The main checkout's relaunch.sh, which a Switch runs: the worktree that built it may be gone.
    pub script: String,
    /// When it was kept aside, in ms.
    pub held_at: i64,
}

/// Where relaunch.sh writes what it kept aside.
pub fn path() -> PathBuf {
    crate::config::support_dir().join("held-build.json")
}

/// What's kept aside for this build to switch to, from the file at `path`: none when there's no
/// file, it doesn't read, its bundle is gone, or it's the build that runs (`running`, the commit
/// this one was built from), as when a relaunch went ahead after all.
pub fn read(path: &Path, running: Option<&str>, there: impl Fn(&Path) -> bool) -> Option<Held> {
    let held: Held = match crate::store::read(path, "a build kept aside") {
        Ok(held) => held?,
        Err(e) => {
            eprintln!("{e}");
            return None;
        }
    };
    if !there(Path::new(&held.bundle)) || (held.clean && running == Some(held.commit.as_str())) {
        return None;
    }
    Some(held)
}

/// Follows the file in a development build, telling the windows when a build is kept aside or
/// goes (updates.rs `set_held`).
pub fn watch(app: &AppHandle) {
    if crate::updates::enabled() {
        return;
    }
    let app = app.clone();
    let spawned = std::thread::Builder::new().name("held-build".into()).spawn(move || {
        let file = path();
        let mut seen: Option<Option<SystemTime>> = None;
        loop {
            let now = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
            if seen != Some(now) {
                seen = Some(now);
                let held = read(&file, crate::build_info::built_commit(), Path::exists);
                crate::updates::set_held(&app, held);
            }
            std::thread::sleep(LOOK_EVERY);
        }
    });
    if let Err(e) = spawned {
        eprintln!("Couldn't follow builds kept aside: {e}");
    }
}

/// Switches to the build kept aside: runs `relaunch.sh --switch`, apart from this app, which it
/// quits. What it prints goes to `switch.log` in Codealong's logs. Returns once it has started;
/// the app is quit a moment later.
pub fn switch() -> Result<(), String> {
    let held = read(&path(), crate::build_info::built_commit(), Path::exists).ok_or("No new build waits: a relaunch keeps one aside only while Hold new builds is on and the app is open.")?;
    let (program, args, dir) = switch_command(&held)?;
    let logs = crate::config::logs_dir();
    let _ = std::fs::create_dir_all(&logs);
    let log = std::fs::File::create(logs.join("switch.log")).map_err(|e| format!("Couldn't write {}: {e}", logs.join("switch.log").display()))?;
    let mut cmd = std::process::Command::new(program);
    cmd.args(args).current_dir(dir).env("PATH", crate::procs::user_path()).stdin(std::process::Stdio::null()).stdout(log.try_clone().map_err(|e| e.to_string())?).stderr(log);
    crate::os::procs::detach(&mut cmd);
    start_apart(&mut cmd).map(drop).map_err(|e| format!("Couldn't run {}: {e}", held.script))
}

/// Starts `cmd`, detached, and waits for it on a thread of its own: it outlives this app when it
/// quits it, and one that stops first ("Not switched", say) is reaped rather than left a zombie
/// under the app for each Switch, as `start_detached` (os/background.rs) does. Its pid.
fn start_apart(cmd: &mut std::process::Command) -> std::io::Result<u32> {
    let mut child = crate::os::procs::spawn(cmd)?;
    let pid = child.id();
    std::thread::spawn(move || child.wait());
    Ok(pid)
}

/// What a Switch runs: the script by bash, with `--switch`, in the checkout it's in.
fn switch_command(held: &Held) -> Result<(&'static str, Vec<String>, PathBuf), String> {
    let script = Path::new(&held.script);
    let dir = script.parent().and_then(Path::parent).filter(|_| script.is_file()).ok_or_else(|| format!("{} isn't there to switch with: a relaunch from Codealong's source keeps another build aside.", held.script))?;
    Ok(("/bin/bash", vec![held.script.clone(), "--switch".into()], dir.to_path_buf()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Switch whose script stops without quitting the app is reaped, not left a zombie under it.
    #[test]
    fn a_switch_that_stops_first_is_reaped() {
        let pid = start_apart(std::process::Command::new(crate::procs::posix_tool("sh")).args(["-c", "exit 0"])).unwrap();
        let until = std::time::Instant::now() + Duration::from_secs(30);
        // A zombie still answers a signal 0; a reaped process doesn't.
        while crate::procs::pid_alive(pid) {
            assert!(std::time::Instant::now() < until, "pid {pid} left unreaped");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn kept(commit: &str, clean: bool) -> Held {
        Held { bundle: "/t/held/Codealong Dev.app".into(), commit: commit.into(), clean, script: "/src/scripts/relaunch.sh".into(), held_at: 1 }
    }

    fn written(dir: &Path, text: &str) -> PathBuf {
        let file = dir.join("held-build.json");
        std::fs::write(&file, text).unwrap();
        file
    }

    /// relaunch.sh writes the file by hand (its `hold`): what it writes reads, and the app shows
    /// it unless its bundle is gone or it's the build that runs.
    #[test]
    fn a_build_kept_aside_shows_until_it_runs_or_goes() {
        let dir = crate::store::test_dir("held-build-read");
        let file = written(&dir, r#"{"bundle":"/t/held/Codealong Dev.app","commit":"abc","clean":true,"script":"/src/scripts/relaunch.sh","heldAt":1}"#);
        assert_eq!(read(&file, Some("def"), |_| true), Some(kept("abc", true)));
        assert_eq!(read(&file, None, |_| true), Some(kept("abc", true)));
        assert_eq!(read(&file, Some("def"), |_| false), None, "its bundle is gone");
        assert_eq!(read(&file, Some("abc"), |_| true), None, "it's what runs");
        // Built with uncommitted changes, it isn't the commit that runs even when that's its own.
        let dirty = written(&dir, r#"{"bundle":"/t/held/Codealong Dev.app","commit":"abc","clean":false,"script":"/src/scripts/relaunch.sh","heldAt":1}"#);
        assert_eq!(read(&dirty, Some("abc"), |_| true), Some(kept("abc", false)));
        // No file, or one that doesn't read, keeps nothing aside.
        assert_eq!(read(&dir.join("none.json"), None, |_| true), None);
        let bad = written(&dir, "{");
        assert_eq!(read(&bad, None, |_| true), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The field names are relaunch.sh's: a test there's the other half (cli/setup.rs reads it).
    #[test]
    fn relaunch_writes_the_fields_this_reads() {
        let script = std::fs::read_to_string(crate::fixtures::manifest_dir().join("../scripts/relaunch.sh")).unwrap();
        for field in ["\"bundle\"", "\"commit\"", "\"clean\"", "\"script\"", "\"heldAt\""] {
            assert!(script.contains(field), "relaunch.sh doesn't write {field}");
        }
        assert!(script.contains("held-build.json"));
        assert!(script.contains("--switch)"), "relaunch.sh takes --switch");
    }

    /// A Switch runs the main checkout's script with --switch, in that checkout; one whose script
    /// is gone is said so rather than run.
    #[test]
    fn a_switch_runs_the_script_that_was_named() {
        let dir = crate::store::test_dir("held-build-switch");
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        let script = dir.join("scripts").join("relaunch.sh");
        std::fs::write(&script, "#!/bin/bash\n").unwrap();
        let held = Held { script: script.to_string_lossy().into_owned(), ..kept("abc", true) };
        let (program, args, at) = switch_command(&held).unwrap();
        assert_eq!((program, args), ("/bin/bash", vec![held.script.clone(), "--switch".to_string()]));
        assert_eq!(at, dir);
        let gone = Held { script: dir.join("nowhere/scripts/relaunch.sh").to_string_lossy().into_owned(), ..kept("abc", true) };
        assert!(switch_command(&gone).unwrap_err().contains("isn't there"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
