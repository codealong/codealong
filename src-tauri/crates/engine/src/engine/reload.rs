//! What a change to config.toml has the engine read again (`Reload::of`), from the settings
//! before and after it. Settings writes the file on every change, and agents and people edit it
//! too, so most changes leave what's read as it was.
//!
//! Scanning the sessions again reads every account's records whole (`scan_sessions`), on the
//! engine's thread: on a Mac with some thousands of them it held the thread 4 to 8 seconds
//! after a change in Settings, at a low load, and everything behind it waited (2026-12-04). A
//! reader's scan is given the accounts of its harness and a `Look` (`harness::Reader::scan`),
//! and of an account it goes by which harness reads it, its name and its folder; the rest of an
//! account's settings, and every other setting, are read as the board is composed or as they're
//! used. So only a change to those has the sessions scanned again, and so does an account's
//! folder appearing as it first signs in (`read_homes_that_appeared`), config.toml unchanged.

use super::*;

/// How much of what hangs off the settings is read again, each step taking in the ones before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Reload {
    /// Nothing: what changed is read as the board is composed or as it's used (the theme, the
    /// shortcuts, the accounts' order, the apps, sounds, voice, the experiments…).
    Board,
    /// The repos read again off the engine's thread, and once they land git in every worktree,
    /// GitHub asked and the watcher set anew (`read_again`).
    Repos,
    /// That, and what's kept of each account (its usage, data setting, limit resets and MCP
    /// servers) kept for the accounts there are, and usage read again: an account's own
    /// settings changed (turned off, its command, its Chrome profile…), not which are read.
    Accounts,
    /// That, and every account's sessions scanned and their records read whole again: an
    /// account was added or taken out, or one's harness, name or folder changed.
    Sessions,
}

impl Reload {
    /// What going from `before` to `after` calls for. `home` is yours, where a harness that
    /// makes accounts of its own finds them (`harness::all_accounts_in`).
    pub(super) fn of(before: &Config, after: &Config, home: &Path) -> Reload {
        let (was, is) = (harness::all_accounts_in(before, home), harness::all_accounts_in(after, home));
        if read_as(&was) != read_as(&is) {
            Reload::Sessions
        } else if !config::same_accounts(&was, &is) {
            Reload::Accounts
        } else if shown_only(before, after) {
            Reload::Board
        } else {
            Reload::Repos
        }
    }
}

impl Engine {
    /// A new account's folder appears when it first signs in, after the watcher was set without
    /// it (`missing_homes`): its sessions are read, and the watcher set anew to watch it once the
    /// repos are read again. config.toml is as it was, so a reload would find nothing to read
    /// again. It's read once: from here it's no longer missing.
    pub(super) fn read_homes_that_appeared(&mut self) {
        let missing = self.missing_homes.len();
        self.missing_homes.retain(|home| !home.exists());
        if self.missing_homes.len() < missing {
            self.read_again(Reload::Sessions, false, false);
        }
    }
}

/// The accounts as the readers' scan goes by them: which harness, under what name, from which
/// folder. In an order of its own: putting them in another doesn't change what's read.
fn read_as(accounts: &[AccountCfg]) -> BTreeSet<(&str, &str, &str)> {
    accounts.iter().map(|a| (a.harness.as_str(), a.name.as_str(), a.home.as_str())).collect()
}

/// Whether nothing changed but what's read as the board is composed or as it's used.
fn shown_only(before: &Config, after: &Config) -> bool {
    let mut rest = after.clone();
    // A picture is picked as we compose the board, independent of the project's repos.
    for (p, was) in rest.projects.iter_mut().zip(&before.projects) {
        p.icon.clone_from(&was.icon);
    }
    rest.appearance = before.appearance.clone();
    rest.shortcuts = before.shortcuts.clone();
    rest.debug = before.debug.clone();
    // Accounts put in another order (the usage bar's chips, dragged) are the same accounts:
    // the board lists them in the new order.
    if config::same_accounts(&rest.accounts, &before.accounts) {
        rest.accounts = before.accounts.clone();
    }
    // The apps are read as the board is composed, and so is which PRs nudge by default.
    rest.apps = before.apps.clone();
    rest.pull_requests = before.pull_requests.clone();
    // Flag protection changes scheduling and delivery, not how any record is read.
    rest.sessions.block_flagged_sessions = before.sessions.block_flagged_sessions;
    // Sounds are read as each one plays (sounds.rs).
    rest.sounds = before.sounds.clone();
    // Voice is read as a key goes down and as a listening is looked at (dictation.rs,
    // listen.rs), and the experiments only show and hide what's there.
    rest.voice = before.voice.clone();
    rest.experimental = before.experimental.clone();
    // Transcript archive targets are read by the background archive automation as boards land.
    rest.transcript_archive = before.transcript_archive.clone();
    rest == *before
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(name: &str, harness: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: harness.into(), home: format!("~/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    fn with_accounts() -> Config {
        Config { accounts: vec![account("claude", "claude"), account("claude-work", "claude"), account("codex", "codex")], ..Config::default() }
    }

    /// What each change calls for, on a made-up home with no harness's own accounts in it.
    fn reload(change: impl FnOnce(&mut Config)) -> Reload {
        let before = with_accounts();
        let mut after = before.clone();
        change(&mut after);
        Reload::of(&before, &after, Path::new("/Users/me/nowhere"))
    }

    #[test]
    fn changing_a_project_icon_only_republishes_the_board() {
        let before = config::from_text("[[projects]]\nname = 'Atlas'").unwrap();
        let mut after = before.clone();
        after.projects[0].icon = Some(config::ProjectPicture { picture: "0123456789abcdef.png".into(), dark_picture: None, monochrome: true });
        let home = Path::new("/Users/me/nowhere");
        assert_eq!(Reload::of(&before, &after, home), Reload::Board);
        assert_eq!(Reload::of(&after, &before, home), Reload::Board);
        after.projects[0].folders.push("~/notes".into());
        assert_eq!(Reload::of(&before, &after, home), Reload::Repos);
    }

    /// Only a change to which accounts are read, and as what, scans the sessions again: the
    /// settings Settings writes as you use it leave them as they were read.
    #[test]
    fn only_a_change_to_the_accounts_read_scans_the_sessions_again() {
        assert_eq!(reload(|_| {}), Reload::Board);
        assert_eq!(reload(|c| c.appearance.theme = Theme::Dark), Reload::Board);
        assert_eq!(reload(|c| c.accounts.reverse()), Reload::Board, "the accounts in another order");
        assert_eq!(reload(|c| c.experimental.voice = true), Reload::Board);

        // Settings the repos, git or GitHub go by read those again, off the engine's thread.
        assert_eq!(reload(|c| c.scan.push("~/code".into())), Reload::Repos);
        assert_eq!(reload(|c| c.projects.push(config::ProjectCfg { name: "northwind".into(), repos: vec!["github.com/northwind/*".into()], folders: vec![], chrome_profile: None, default: None, decisions: None, routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None })), Reload::Repos);
        assert_eq!(reload(|c| c.search.days = 3), Reload::Repos);

        // An account's own settings: its usage is read again, its sessions aren't.
        assert_eq!(reload(|c| c.accounts[1].disabled = true), Reload::Accounts);
        assert_eq!(reload(|c| c.accounts[0].chrome_profile = Some("Work".into())), Reload::Accounts);
        assert_eq!(reload(|c| c.accounts[2].command = Some("codex --yolo".into())), Reload::Accounts);
        assert_eq!(reload(|c| c.accounts[0].monthly = Some(200.0)), Reload::Accounts);

        // Which accounts are read, and as what.
        assert_eq!(reload(|c| c.accounts.push(account("opencode", "opencode"))), Reload::Sessions, "one added");
        assert_eq!(reload(|c| { c.accounts.remove(1); }), Reload::Sessions, "one taken out");
        assert_eq!(reload(|c| c.accounts[1].name = "claude-team".into()), Reload::Sessions, "one renamed");
        assert_eq!(reload(|c| c.accounts[1].home = "~/.claude-team".into()), Reload::Sessions, "its folder moved");
        assert_eq!(reload(|c| c.accounts[2].harness = "opencode".into()), Reload::Sessions, "read by another harness");
    }

    /// What a reader was asked to read: how many scans, and the paths it was handed.
    #[derive(Default)]
    struct Noted {
        scans: usize,
        applied: Vec<PathBuf>,
    }

    /// A Codex reader (Codex asks for no usage of its own) that notes what it's asked to read,
    /// and owns what's in its accounts' folders.
    struct Noting(Arc<Mutex<Noted>>);

    impl harness::Reader for Noting {
        fn harness(&self) -> Harness {
            Harness::Codex
        }
        fn scan(&mut self, _: &[AccountCfg], _: &harness::Look) {
            self.0.lock().unwrap().scans += 1;
        }
        fn watch(&self, _: &AccountCfg) -> Vec<(PathBuf, bool)> {
            vec![]
        }
        fn owns(&self, account: &AccountCfg, path: &Path) -> bool {
            path.starts_with(account.home_path())
        }
        fn apply(&mut self, _: &AccountCfg, paths: &[PathBuf], _: &harness::Look) -> harness::Applied {
            self.0.lock().unwrap().applied.extend_from_slice(paths);
            harness::Applied::default()
        }
        fn sessions(&self, _: &AccountCfg, _: &harness::Look) -> Vec<Session> {
            vec![]
        }
        fn cwds(&self) -> Vec<String> {
            vec![]
        }
    }

    /// An engine reading with a `Noting` reader, and what it notes.
    fn noting(cfg: Config) -> (Engine, Arc<Mutex<Noted>>) {
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        engine.cfg = cfg;
        let noted = Arc::new(Mutex::new(Noted::default()));
        engine.readers = vec![Box::new(Noting(noted.clone()))];
        (engine, noted)
    }

    /// The engine scans the sessions on its thread for a change that calls for it and for no
    /// other, though each reads the repos again (off the thread) and has a board composed.
    #[test]
    fn the_engine_scans_the_sessions_only_for_a_change_that_calls_for_it() {
        // No folders to look in, so reading the repos again reads nothing of this Mac's.
        let (mut engine, noted) = noting(Config { scan: vec![], ..Config::default() });
        for again in [Reload::Repos, Reload::Accounts] {
            engine.dirty = false;
            engine.read_again(again, false, false);
            assert_eq!(noted.lock().unwrap().scans, 0, "{again:?} leaves the sessions as they were read");
            assert!(engine.dirty && engine.config_settled);
        }
        engine.read_again(Reload::Sessions, false, false);
        assert_eq!(noted.lock().unwrap().scans, 1);
    }

    /// An account's folder that wasn't there has its sessions read as it appears, once.
    #[test]
    fn a_new_accounts_folder_is_read_as_it_appears() {
        let home = std::env::temp_dir().join(format!("codealong-appeared-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let (mut engine, noted) = noting(Config { scan: vec![], accounts: vec![AccountCfg { home: home.to_string_lossy().into_owned(), ..account("codex", "codex") }], ..Config::default() });
        engine.missing_homes = vec![home.clone()];
        engine.read_homes_that_appeared();
        assert_eq!(noted.lock().unwrap().scans, 0, "not there yet");
        std::fs::create_dir_all(&home).unwrap();
        engine.read_homes_that_appeared();
        engine.read_homes_that_appeared();
        std::fs::remove_dir_all(&home).unwrap();
        assert_eq!(noted.lock().unwrap().scans, 1, "read as it appears, and not again");
        assert!(engine.missing_homes.is_empty());
    }

    /// A record that changed in the same batch as config.toml is read with the batch, unless the
    /// reload read every record again. config.toml is the home folder's, so this runs in a copy
    /// of this test binary with an empty home of its own.
    #[test]
    fn a_record_that_changed_with_config_toml_is_read() {
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-config-batch-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["engine::reload::tests::a_record_that_changed_with_config_toml_is_read", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), PathBuf::from(own), "never the real home folder");

        let folder = crate::util::home().join(".codex");
        let cfg = Config { scan: vec![], accounts: vec![AccountCfg { home: folder.to_string_lossy().into_owned(), ..account("codex", "codex") }], ..Config::default() };
        // As Settings or an editor writes it: `config::write` only writes a first file.
        let save = |c: &Config| std::fs::write(config::config_path(), config::render(c)).unwrap();
        config::write(&cfg).unwrap();
        let (mut engine, noted) = noting(cfg.clone());
        engine.load_config();
        let record = folder.join("sessions/2026/12/05/rollout-northwind.jsonl");

        // A setting only the repos go by: the record is read as the batch's.
        let mut more_days = cfg.clone();
        more_days.search.days += 1;
        save(&more_days);
        engine.apply_fs(vec![config::config_path(), record.clone()]);
        let read = |n: &Arc<Mutex<Noted>>| {
            let n = n.lock().unwrap();
            (n.scans, n.applied.clone())
        };
        assert_eq!(read(&noted), (0, vec![record.clone()]));

        // Another account: every record is read again, this one among them.
        let mut another = more_days.clone();
        another.accounts.push(account("codex-work", "codex"));
        save(&another);
        engine.apply_fs(vec![config::config_path(), record.clone()]);
        assert_eq!(read(&noted), (1, vec![record]));
        std::fs::write(crate::util::home().join("ran"), "").unwrap();
    }
}
