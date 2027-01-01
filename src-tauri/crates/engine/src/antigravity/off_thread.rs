//! Antigravity's conversations as the engine drives them (`harness::Reader`), read on a thread of
//! their own.
//!
//! One conversation's change has an account read again whole: its summary tables, and for every
//! conversation since `Look::since`, changed or not, the title kept beside it and its transcript's
//! length. With 900 of them that's thousands of files looked up, 70 ms while macOS has them at
//! hand, half a second at a quiet load once it has let them go, and 4.4 s at the worst on one Mac
//! (2026-12-14), where the engine's thread waited for it: no board went out and no command was
//! answered meanwhile.
//!
//! So a read goes into a copy of what was read before (`Reader`), and the copy takes its place
//! whole when it's done (`landed`): until then the board shows what the last read found, never
//! half of this one. What changes while a read is out is read after it (`again`).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Instant, SystemTime};

use super::{cli_command, file_name, folders, has_cli, models, Asked, Reader};
use crate::config::AccountCfg;
use crate::harness::{Applied, Look, Wake};
use crate::model::{Harness, Session};

/// What a read came to: the reader as it left it. None when it fell over.
type Landed = Option<(Reader, Applied)>;

pub(super) struct OffThread {
    /// As last read. While a read is out nothing here changes, so what lands takes its place.
    at: Reader,
    /// The read that's out.
    out: Option<Receiver<Landed>>,
    /// Something changed while it was, or it fell over: everything is read again at the next
    /// glance after it.
    again: bool,
    /// Has the engine take a read in as it lands (`Reader::landed`).
    wake: Wake,
}

impl OffThread {
    pub(super) fn new(wake: Wake) -> OffThread {
        OffThread { at: Reader::default(), out: None, again: false, wake }
    }

    /// Sends `accounts` off to be read again, after a look at the processes when `processes` says
    /// so. One read at a time: with one out, everything is read once that has landed.
    fn send(&mut self, accounts: &[AccountCfg], look: &Look, processes: bool) {
        if self.out.is_some() {
            self.again = true;
            return;
        }
        let (mut at, ps) = (self.at.clone(), look.ps.clone());
        let asked: Vec<Asked> = accounts.iter().map(|a| Asked::of(a, look)).collect();
        let (tx, rx) = channel();
        self.out = Some(rx);
        let wake = self.wake.clone();
        let work = move || {
            // A question it finds is as urgent here as it was on the engine's thread.
            crate::os::system::user_initiated_thread();
            let t = Instant::now();
            let mut applied = Applied { dirty: processes && at.look_at_processes(&ps), ..Applied::default() };
            for a in &asked {
                applied.and(at.read(a, &ps, SystemTime::now()));
            }
            crate::perf::took(|| "read antigravity, off the engine's thread,".into(), t.elapsed());
            (at, applied)
        };
        // However it ends, so that the next one can go. One nobody waits for any more
        // (`read_here`) wakes nothing.
        crate::throttle::background("codealong-antigravity", work, move |landed| {
            if tx.send(landed).is_ok() {
                wake();
            }
        });
    }

    /// Reads `accounts` here and now, for what has to show at once. A read that's out is dropped:
    /// this one starts from what that one did, so it finds all that one would have.
    fn read_here(&mut self, accounts: &[AccountCfg], look: &Look) -> Applied {
        (self.out, self.again) = (None, false);
        let mut applied = Applied { dirty: self.at.look_at_processes(&look.ps), ..Applied::default() };
        for a in accounts {
            applied.and(self.at.reread(a, look));
        }
        applied
    }
}

impl crate::harness::Reader for OffThread {
    fn harness(&self) -> Harness {
        Harness::Antigravity
    }

    fn scan(&mut self, accounts: &[AccountCfg], look: &Look) {
        (self.out, self.again) = (None, false);
        self.at.scan(accounts, look);
    }

    fn scan_in(&mut self, accounts: &[AccountCfg], look: &Look, pool: &crate::harness::ScanPool<'_, '_>) -> Vec<String> {
        (self.out, self.again) = (None, false);
        self.at.scan_in(accounts, look, pool)
    }

    fn needs_processes(&self) -> bool {
        true
    }

    /// Each folder's summary table, its WAL and its journal, all in the folder itself.
    fn watch(&self, account: &AccountCfg) -> Vec<(PathBuf, bool)> {
        folders(&account.home_path()).into_iter().map(|f| (f.path, false)).collect()
    }

    fn owns(&self, account: &AccountCfg, path: &Path) -> bool {
        folders(&account.home_path()).iter().any(|f| path.starts_with(&f.path))
    }

    fn apply(&mut self, account: &AccountCfg, paths: &[PathBuf], look: &Look) -> Applied {
        let dirs = folders(&account.home_path());
        if paths.iter().any(|p| file_name(p).contains(".db") && dirs.iter().any(|f| p.parent() == Some(f.path.as_path()))) {
            self.send(std::slice::from_ref(account), look, false);
        }
        Applied::default()
    }

    /// Keeps the list of models a start can ask for at hand (`models`).
    fn poll(&mut self, accounts: &[AccountCfg]) {
        for a in accounts.iter().filter(|a| has_cli(a, &crate::util::home())) {
            models(cli_command(a), &a.home_path());
        }
    }

    /// Which conversations a command line process has open, and whether the app's agent runs.
    /// A process that came may have a conversation its table doesn't list yet, and one that
    /// went leaves its conversation as it was: either way they're read again, and the board shows
    /// both at once.
    fn processes(&mut self, accounts: &[AccountCfg], look: &Look) -> Applied {
        let applied = self.landed().unwrap_or_default();
        if !accounts.is_empty() && (self.out.is_some() || self.at.processes_moved(&look.ps)) {
            self.send(accounts, look, true);
        }
        if self.out.is_none() {
            self.at.watch_background(look);
        }
        applied
    }

    fn glance(&mut self, accounts: &[AccountCfg], look: &Look) -> Applied {
        let applied = self.landed().unwrap_or_default();
        // With a read out, what it misses is still there to find at the glance after it.
        if self.out.is_some() {
            return applied;
        }
        let told = self.at.told();
        let changed: Vec<AccountCfg> = accounts.iter().filter(|a| self.at.changed(a, &told)).cloned().collect();
        if std::mem::take(&mut self.again) {
            self.send(accounts, look, true);
        } else if !changed.is_empty() {
            self.send(&changed, look, false);
        }
        applied
    }

    fn landed(&mut self) -> Option<Applied> {
        let landed = match self.out.as_ref()?.try_recv() {
            Err(TryRecvError::Empty) => return None,
            landed => landed.ok().flatten(),
        };
        self.out = None;
        let Some((at, applied)) = landed else {
            // It fell over. The change it went out for is noted already (`Reader::changed`), so
            // nothing else would have it read: a step waiting on you could go unseen.
            self.again = true;
            return None;
        };
        self.at = at;
        Some(applied)
    }

    fn finish(&mut self, accounts: &[AccountCfg], look: &Look) -> Applied {
        let mut applied = self.landed().unwrap_or_default();
        if self.out.is_some() || self.again {
            applied.and(self.read_here(accounts, look));
        }
        applied
    }

    fn sessions(&self, account: &AccountCfg, look: &Look) -> Vec<Session> {
        self.at.sessions(account, look)
    }

    fn live_unlisted(&self, account: &AccountCfg, look: &Look) -> Vec<(String, Option<u32>)> {
        self.at.live_unlisted(account, look)
    }

    fn cwds(&self) -> Vec<String> {
        self.at.conversations.values().flatten().filter_map(|c| c.cwd.clone()).collect()
    }

    fn logs(&self) -> Vec<(PathBuf, String)> {
        self.at.log_tracker.logs(&self.at.conversations)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::antigravity::{SUMMARIES, STEP_DONE, STEP_USER_INPUT, STEP_WAITING};
    use crate::harness::Reader as _;
    use crate::model::Status;
    use crate::procs::{Listed, Listing, PsLine};
    use rusqlite::Connection;
    use std::sync::mpsc::Sender;
    use std::sync::Arc;
    use std::time::Duration;

    const NOW: i64 = 1_796_000_000_000;

    /// The hub app's folder with one conversation, `c1`, whose turn is under way.
    struct Made {
        dir: PathBuf,
        account: AccountCfg,
        seen: crate::state::SeenState,
    }

    impl Made {
        fn new(name: &str) -> Made {
            let dir = crate::fixtures::scratch(name).join("antigravity");
            std::fs::create_dir_all(dir.join("conversations")).unwrap();
            Connection::open(dir.join(SUMMARIES))
                .unwrap()
                .execute_batch(
                    "CREATE TABLE conversation_summaries (conversation_id TEXT, title TEXT, preview TEXT, step_count INTEGER, last_modified_time INTEGER, workspace_uris TEXT, status TEXT, source TEXT,
                         parent_conversation_id TEXT, nesting_depth INTEGER, not_fully_idle INTEGER, killed INTEGER, last_user_input_time INTEGER);
                     INSERT INTO conversation_summaries VALUES ('c1', 'Fix the build', '', 2, 1795999990, '[\"file:///Users/me/projects/northwind-app\"]', 'CASCADE_RUN_STATUS_RUNNING', '', '', 0, 1, 0, 1795999980);",
                )
                .unwrap();
            let steps = Connection::open(dir.join("conversations/c1.db")).unwrap();
            steps.execute_batch("CREATE TABLE steps (idx INTEGER PRIMARY KEY, step_type INTEGER NOT NULL DEFAULT 0, status INTEGER NOT NULL DEFAULT 0, step_payload BLOB);").unwrap();
            steps.execute("INSERT INTO steps (idx, step_type, status) VALUES (0, ?1, ?2)", [STEP_USER_INPUT, STEP_DONE]).unwrap();
            let account = AccountCfg { name: "antigravity".into(), harness: "antigravity".into(), home: dir.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
            Made { dir, account, seen: Default::default() }
        }

        fn look(&self) -> Look<'_> {
            let app = PsLine { pid: 4_200_041, ppid: 1, tty: "??".into(), cpu: None, command: "/Applications/Antigravity.app/Contents/Resources/bin/language_server --standalone".into() };
            Look { seen: &self.seen, since: 0, now: NOW, ps: Listing::of(Arc::new(Listed { at: NOW, lines: vec![app] })), keep: None }
        }

        /// A step of `c1`'s starts to wait on you, its summary staying as it was.
        fn ask(&self) {
            Connection::open(self.dir.join("conversations/c1.db")).unwrap().execute("INSERT INTO steps (idx, step_type, status) VALUES (1, 132, ?1)", [STEP_WAITING]).unwrap();
        }

        fn title(&self, title: &str) {
            Connection::open(self.dir.join(SUMMARIES)).unwrap().execute("UPDATE conversation_summaries SET title = ?1", [title]).unwrap();
        }

        /// What the board shows of `c1`.
        fn shown(&self, reader: &OffThread) -> (Status, String) {
            let s = reader.sessions(&self.account, &self.look()).remove(0);
            (s.status, s.title)
        }
    }

    /// A reader whose wakes come down a channel.
    fn reader() -> (OffThread, Receiver<()>) {
        let (tx, woke) = channel();
        let tx = std::sync::Mutex::new(tx);
        let wake = move || {
            let _ = tx.lock().unwrap().send(());
        };
        (OffThread::new(Arc::new(wake)), woke)
    }

    /// Has every read wait, as one does for a busy disk, until told to go on: reads go by the
    /// list of side conversations, which this keeps to itself. After a minute it lets go, so that
    /// an engine's thread that waits for a read fails its test rather than hang it.
    fn hold_reads() -> (Sender<()>, std::thread::JoinHandle<()>) {
        let ((held, holds), (go_on, told)) = (channel(), channel());
        let holder = std::thread::spawn(move || {
            let _kept = crate::antigravity::side::hidden_state();
            held.send(()).unwrap();
            let _ = told.recv_timeout(Duration::from_secs(60));
        });
        holds.recv().unwrap();
        (go_on, holder)
    }

    /// The engine's thread went for seconds without a board going out or a command answered while
    /// a glance read every conversation again. The read waits here, and nothing the engine asks of
    /// the reader does; the board shows what was read before until it lands, and then the step.
    #[test]
    fn the_engine_goes_on_while_the_conversations_are_read() {
        let made = Made::new("agy-off-thread");
        let accounts = std::slice::from_ref(&made.account);
        let (mut reader, woke) = reader();
        reader.scan(accounts, &made.look());
        assert_eq!(made.shown(&reader), (Status::Working, "Fix the build".into()));
        // The first glance notes how the databases stand.
        reader.glance(accounts, &made.look());
        assert!(reader.out.is_none());

        made.ask();
        let (go_on, holder) = hold_reads();
        assert!(!reader.glance(accounts, &made.look()).dirty);
        assert!(reader.landed().is_none(), "it's still out");
        assert_eq!(made.shown(&reader).0, Status::Working);
        // What changes meanwhile, by the watcher's word, a glance's or the tick's, waits its turn.
        made.title("Land the fix");
        reader.apply(&made.account, &[made.dir.join(SUMMARIES)], &made.look());
        reader.glance(accounts, &made.look());
        reader.processes(accounts, &made.look());
        assert!(woke.try_recv().is_err(), "one read at a time");
        go_on.send(()).unwrap();
        holder.join().unwrap();

        woke.recv().unwrap();
        assert!(reader.landed().is_some_and(|read| read.dirty));
        assert_eq!(made.shown(&reader).0, Status::Needs);
        // The glance after it reads what it may have missed.
        reader.glance(accounts, &made.look());
        woke.recv().unwrap();
        assert!(reader.landed().is_some());
        assert_eq!(made.shown(&reader), (Status::Needs, "Land the fix".into()));
        // And with nothing changed since, the next one reads nothing.
        reader.glance(accounts, &made.look());
        assert!(reader.out.is_none());
    }

    /// A rename answers with the board that shows it, so it's read by then, and a read that went
    /// out before it, which may have the name as it was, never takes its place.
    #[test]
    fn what_a_caller_waits_for_is_read_by_then() {
        let made = Made::new("agy-off-thread-finish");
        let accounts = std::slice::from_ref(&made.account);
        let (mut reader, woke) = reader();
        reader.scan(accounts, &made.look());
        let table = [made.dir.join(SUMMARIES)];
        for (title, out_before) in [("Land the fix", false), ("Land the fix today", true)] {
            if out_before {
                reader.apply(&made.account, &table, &made.look());
            }
            made.title(title);
            reader.apply(&made.account, &table, &made.look());
            reader.finish(accounts, &made.look());
            assert_eq!(made.shown(&reader).1, title);
            assert!(reader.out.is_none() && !reader.again && reader.landed().is_none());
        }
        // Nor does one that went out before everything was scanned again.
        let (go_on, holder) = hold_reads();
        reader.apply(&made.account, &table, &made.look());
        go_on.send(()).unwrap();
        holder.join().unwrap();
        reader.scan(accounts, &made.look());
        assert!(reader.landed().is_none());
        // Nothing handed over, nothing read.
        while woke.try_recv().is_ok() {}
        assert!(!reader.finish(accounts, &made.look()).dirty && reader.out.is_none());
    }

    /// A read that fell over is over: the board stays as it was, and the next glance reads what
    /// that one was for, though nothing has changed since.
    #[test]
    fn a_read_that_falls_over_is_made_again() {
        let made = Made::new("agy-off-thread-fell");
        let accounts = std::slice::from_ref(&made.account);
        let (mut reader, woke) = reader();
        reader.scan(accounts, &made.look());
        reader.glance(accounts, &made.look());
        made.ask();
        assert!(reader.at.changed(&made.account, &[]), "noted, as by the glance that sends the read");
        let (tx, rx) = channel();
        reader.out = Some(rx);
        tx.send(None).unwrap();
        assert!(reader.landed().is_none() && reader.out.is_none());
        assert_eq!(made.shown(&reader).0, Status::Working);
        reader.glance(accounts, &made.look());
        assert!(reader.out.is_some(), "read again");
        woke.recv().unwrap();
        assert!(reader.landed().is_some_and(|read| read.dirty));
        assert_eq!(made.shown(&reader).0, Status::Needs);
        reader.glance(accounts, &made.look());
        assert!(reader.out.is_none(), "once");
    }
}
