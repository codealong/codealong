//! An engine for one pass: everything read once, with no watcher and nothing asked for an answer
//! later, for `--snapshot` (snapshot.rs) and for the `codealong` command when no server answers
//! (`light_snapshot`). Its caller's thread runs the pass and waits for each step, but not all the
//! reading is on that thread: git in every worktree, the records and the team files are read on
//! a few threads at once (`parallel_map`), and the repo scan's reads of folders it doesn't own
//! are each on a thread of its own (held.rs), where one macOS holds goes on after the scan has
//! gone on without it. Such an engine is `passing`: it's gone before what it would ask in the
//! background came back.

use super::*;

/// One synchronous pass for `--snapshot`: everything the board needs, no watchers. Claude usage
/// is read only when asked: the usage endpoint rate-limits, and the app polls it already.
pub fn snapshot(with_github: bool, with_usage: bool) -> Board {
    snapshot_engine(with_github, with_usage).compose()
}

/// One synchronous pass wrapped in a [`Handle`] that preserves live unlisted occupancy counts so
/// local `--snapshot` actions (`--remove-worktree`) keep the live-session guard.
pub fn snapshot_handle(with_github: bool, with_usage: bool) -> Handle {
    let (board, unlisted_running) = snapshot_engine(with_github, with_usage).compose_with_occupancy();
    Handle::over_with_occupancy(board, unlisted_running)
}

/// `--snapshot --pr-card`: a PR as a link to it gets it when the board doesn't list it.
pub fn snapshot_pr_card(slug: &str, number: u64) -> Result<PrItem> {
    let (raw, login) = github::one(slug, number)?;
    let e = snapshot_engine(false, false);
    let lanes = e.compose().lanes;
    Ok(e.pr_card(&lanes, slug, &raw, login.as_deref()))
}

pub(super) fn snapshot_engine(with_github: bool, with_usage: bool) -> Engine {
    let (tx, _rx) = channel();
    let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
    e.passing = true;
    // Which worktrees are at a merged PR's last commit, as the server's engine last heard.
    e.github.read_heads_from(&github::heads_file());
    let t = Instant::now();
    let lap = |label: &str, t: &Instant| eprintln!("  {label:<10} {:>6} ms", t.elapsed().as_millis());
    e.load_config();
    e.load_state();
    e.load_todos();
    lap("config", &t);
    e.scan_sessions();
    lap("sessions", &t);
    e.load_repos();
    lap("repos", &t);
    e.refresh_visitors(true);
    lap("visitors", &t);
    e.load_pr_links();
    e.load_reviews();
    e.scan_pr_marks(true);
    lap("pr marks", &t);
    e.load_previews();
    e.load_reusable();
    e.previews.servers = previews::scan_once(&e.server_roots());
    lap("previews", &t);
    e.load.on_tick(now_ms(), crate::os::system::system);
    e.loading = false;
    let _ = e.compose();
    lap("1st paint", &t);
    let jobs: Vec<(PathBuf, Option<String>)> = e.git_targets().into_iter().map(|p| (p.clone(), e.base_for(&p))).collect();
    for (p, info) in parallel_map(jobs, |(p, base)| Some((p.clone(), git::status(&p, base.as_deref())))) {
        e.git.insert(p, info);
    }
    lap("git", &t);
    if with_usage {
        for u in usage::read_all(&e.cfg.accounts) {
            e.usage.insert(u.account.clone(), u);
        }
        lap("usage", &t);
    }
    if with_github {
        let slugs: Vec<String> = board::polled_slugs(&e.seeds).into_iter().collect();
        e.github.set_marked(board::worked_prs(&e.pr_links(), &e.compose().lanes));
        let made = e.github.made_to_read(&e.seeds);
        for answer in github::read_once(&slugs, &made) {
            e.github.take(answer, &e.seeds, Now::real());
        }
        e.github.took_all(slugs);
        lap("github", &t);
    }
    let answers = parallel_map(e.team_file_asks(), |ask| Some(teamfile::read(&ask)));
    e.team_files.on_read(Some(answers));
    lap("team files", &t);
    e
}

/// The board without git, GitHub, visitors or usage: sessions, worktrees and todos as the
/// files say, in a couple of seconds. For the `codealong` command when no server answers.
pub fn light_snapshot() -> Board {
    light_snapshot_with_occupancy().0
}

/// Like [`light_snapshot`], returning live zero-turn occupancy counts per lane alongside the board
/// so no-server CLI actions (`codealong worktree remove`) preserve the live-session guard.
pub fn light_snapshot_with_occupancy() -> (Board, std::collections::BTreeMap<String, usize>) {
    let (tx, _rx) = channel();
    let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
    e.passing = true;
    e.load_config();
    e.load_state();
    e.load_todos();
    e.scan_sessions();
    e.load_repos();
    e.load_previews();
    e.load_reusable();
    e.previews.servers = previews::scan_once(&e.server_roots());
    e.loading = false;
    e.compose_with_occupancy()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api;

    /// One-shot `compose_with_occupancy` -> `Handle::over_with_occupancy` (used by `--snapshot`
    /// and the no-server CLI fallback) keeps an unprompted live Claude terminal off the board and
    /// out of `ArchivedIndex`, while still blocking `actions::local(..., api::WORKTREE_REMOVE, ...)`
    /// on a clean, unlocked linked worktree.
    #[test]
    fn oneshot_handle_preserves_unlisted_occupancy_for_worktree_remove() {
        let dir = std::env::temp_dir().join(format!("codealong-pass-unlisted-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dunce::canonicalize(&dir).unwrap();

        let main = dir.join("meadow");
        std::fs::create_dir_all(&main).unwrap();
        let git = |args: &[&str]| crate::procs::run("git", &[&["-C", main.to_str().unwrap()], args].concat(), None, Duration::from_secs(20)).unwrap();
        git(&["init", "-b", "main"]);
        git(&["config", "user.email", "meadow@example.test"]);
        git(&["config", "user.name", "Meadow Test"]);
        std::fs::write(main.join("README.md"), "hello\n").unwrap();
        git(&["add", "README.md"]);
        git(&["commit", "-m", "initial"]);

        let wt = dir.join("meadow-scratch");
        git(&["worktree", "add", "-b", "worktree-meadow-scratch", wt.to_str().unwrap()]);
        let wt = dunce::canonicalize(&wt).unwrap();
        let wt_str = wt.to_string_lossy().into_owned();

        let home = dir.join("claude-home");
        std::fs::create_dir_all(home.join("sessions")).unwrap();
        let pid = std::process::id();
        let now = now_ms();
        let entry = serde_json::json!({
            "pid": pid,
            "sessionId": "meadow-oneshot-empty",
            "cwd": wt_str,
            "name": "meadow-scratch",
            "status": "idle",
            "kind": "interactive",
            "startedAt": now - 5_000,
            "statusUpdatedAt": now - 1_000
        });
        std::fs::write(home.join(format!("sessions/{pid}.json")), entry.to_string()).unwrap();

        let acct = AccountCfg {
            name: "claude".into(),
            harness: "claude".into(),
            home: home.to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
        };
        let seed = LaneSeed {
            path: wt.clone(),
            project: "Meadow".into(),
            repo: "meadow".into(),
            repo_slug: None,
            head_owners: vec![],
            callsign: "meadow-scratch".into(),
            origin: Origin::ClaudeApp,
            branch: Some("worktree-meadow-scratch".into()),
            head: None,
            default_branch: Some("main".into()),
            elsewhere: false,
            chats: false,
            starts_chats: false,
            exact: false,
        };

        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        e.passing = true;
        e.cfg = Config { accounts: vec![acct], ..Config::default() };
        e.seeds = vec![seed];
        e.loading = false;
        e.scan_sessions();

        let (board, unlisted_running) = e.compose_with_occupancy();
        assert_eq!(board.lanes.len(), 1);
        assert!(board.lanes[0].sessions.is_empty(), "unprompted terminal stays off the board");
        assert_eq!(unlisted_running.get(&wt_str), Some(&1), "one-shot pass records live unlisted occupancy");

        let handle = Handle::over_with_occupancy(board, unlisted_running);
        assert!(handle.archived().is_empty(), "unprompted terminal stays out of ArchivedIndex entries");
        assert_eq!(handle.archived().unlisted_running_in(&wt_str), 1);

        for dry_run in [true, false] {
            let v = crate::actions::local(
                &handle,
                &crate::actions::From::Device,
                api::WORKTREE_REMOVE,
                &wt_str,
                api::params::Remove { dry_run, ..Default::default() },
            )
            .unwrap();
            let removal: api::Removal = serde_json::from_value(v).unwrap();
            assert!(!removal.removed, "dry_run={dry_run}: must refuse removing worktree with unprompted live terminal: {removal:?}");
            assert!(removal.message.contains("running"), "dry_run={dry_run}: expected running reason, got {:?}", removal.message);
        }
        assert!(wt.exists(), "worktree must remain on disk");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
