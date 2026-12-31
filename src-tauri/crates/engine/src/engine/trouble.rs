//! What goes wrong in the background, said on the board as a notice until it goes right again:
//! the kinds of it (`Trouble`), each with its notice's key and title; how the engine notes one
//! (`set_trouble`, `read_or_warn`); the notices the board carries (`Engine::notices`), in the
//! order the windows have always had them; and `notices.log`, a bounded timestamped log of every
//! board notice transition (`shown`, `changed`, `cleared`). A new kind is a variant of `Trouble`,
//! with its line in `Trouble::notice` and its place in `Engine::notices`; what finds it wrong off
//! the engine's thread says so with `Handle::went`.

use super::*;

/// How big `notices.log` grows before moving to `notices.log.1`, keeping recent history across
/// rollover while bounding total disk usage.
const NOTICES_LOG_MAX: u64 = 2 << 20;

fn notices_log_path() -> PathBuf {
    crate::config::logs_dir().join("notices.log")
}

fn flat(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

/// Tab-separated transition payloads (`shown`, `changed`, `cleared`) between the notices on the
/// previous published board and the next one. Empty when nothing changed so steady-state publishes
/// incur no timestamping or file I/O.
pub(super) fn notice_events(prev: &[Notice], next: &[Notice]) -> Vec<String> {
    if prev.is_empty() && next.is_empty() {
        return Vec::new();
    }
    let mut events = Vec::new();
    for n in next {
        match prev.iter().find(|p| p.key == n.key) {
            None => events.push(format!("shown\t{}\t{}\t{}", flat(&n.key), flat(&n.title), flat(&n.text))),
            Some(p) if p.title != n.title || p.text != n.text => {
                events.push(format!("changed\t{}\t{}\t{}", flat(&n.key), flat(&n.title), flat(&n.text)));
            }
            Some(_) => {}
        }
    }
    for p in prev {
        if !next.iter().any(|n| n.key == p.key) {
            events.push(format!("cleared\t{}\t{}", flat(&p.key), flat(&p.title)));
        }
    }
    events
}

/// Appends `events` (from `notice_events`) with the current local timestamp to `notices.log`
/// beside `server.log`. No-op when `events` is empty or during tests.
pub(super) fn write_notice_events(events: &[String]) {
    if events.is_empty() || crate::os::in_tests() {
        return;
    }
    append_notice_events(&notices_log_path(), &crate::perf::stamp(), events, NOTICES_LOG_MAX);
}

fn append_notice_events(path: &std::path::Path, stamp: &str, events: &[String], max_bytes: u64) {
    use std::io::Write;
    if events.is_empty() {
        return;
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() >= max_bytes) {
        let mut rotated = path.as_os_str().to_owned();
        rotated.push(".1");
        let _ = std::fs::rename(path, rotated);
    }
    let mut buf = String::new();
    for event in events {
        buf.push_str(stamp);
        buf.push('\t');
        buf.push_str(event);
        buf.push('\n');
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(buf.as_bytes());
    }
}

/// What can go wrong in the background that the engine says as a notice until it goes right
/// again (`Engine::notices`): each has one sentence at most, the last that went wrong with it.
/// A new one is a variant here, with its notice's key and title in `Trouble::notice` and its
/// place among the notices in `Engine::notices`. What finds it wrong off the engine's thread
/// tells the engine with `Handle::went`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Trouble {
    /// config.toml doesn't read, couldn't be saved, or names a sound that isn't there.
    Config,
    /// The folders that couldn't be watched.
    Watch,
    /// A background repo scan stopped partway through.
    Repos,
    /// One or more harnesses or accounts failed during a session scan.
    Scan,
    /// Why todos.json couldn't be read or saved.
    Todos,
    /// Why the lock on todos.json couldn't be had, when a change was turned away for it.
    TodosLock,
    /// Why state.json couldn't be read or saved.
    State,
    /// Why pr-links.json didn't read.
    PrLinks,
    /// Why previews.json didn't read.
    Previews,
    /// Why worktrees.json didn't read.
    Reusable,
    /// Why moving a session a usage limit stopped didn't work, when Codealong moved it itself
    /// (limits.rs).
    Limits,
    /// Why a limit reset about to expire wasn't used (expiring.rs).
    Resets,
    /// Why an agent-requested self-move didn't work once its turn ended (agentmove.rs).
    AgentMove,
    /// Why a session didn't move where you picked for it once it was free (placemove.rs).
    PlaceMove,
    /// Pushover couldn't be asked to stop an outstanding page early.
    Paging,
    /// Why your phone wasn't told a session asks you something (asknotify.rs).
    AskNotify,
    /// Why a session wasn't told its PR was approved, when Codealong sends that itself
    /// (nudges.rs).
    Nudges,
    /// Why a session wasn't told what a command you ran for it printed (terminal.rs
    /// `report_ended`).
    TerminalRuns,
    /// Why a session wasn't told to carry on after a lost connection, a usage limit or a sign-in
    /// (reconnect.rs).
    Reconnect,
    /// The Mac repeatedly failed to resolve an API that a direct DNS query found.
    Dns,
    /// Why a reviewer wasn't asked to look again at a PR of yours after its fixes
    /// (rerequest.rs).
    Rerequests,
    /// Why a session started while the screen was locked didn't open in your terminal once it
    /// wasn't (launch.rs `show_unlocked`).
    Unlocked,
    /// Why a session wasn't told what its helper did (helpers.rs).
    Helpers,
    /// Which messages held for sessions that waited on their user were dropped, and why
    /// (outbox.rs).
    HeldMessages,
    /// Which message that waited for a session's turn, put into it while its agent held it open
    /// for its background agents (`acp::steer_held_queues`) or as you denied a call
    /// (`acp::denied`), left the queue without its delivery being known.
    HeldQueue,
    /// Why the last emblem drawn wasn't, until one is.
    Emblems,
    /// Why a worktree Mark as done left to remove later failed to go, or done-worktrees.json
    /// couldn't be read or saved (worktree_sweep.rs).
    Sweep,
    /// Why Allow wasn't pressed when Chrome asked to let a session's chrome-devtools-mcp in, with
    /// `[browser] allow_own_connections` on (devtools/allow.rs).
    ChromeAllow,
    /// Why transcript archiving failed to upload or quarantined a session
    /// (transcript_archive/mod.rs).
    TranscriptArchive,
    /// Why old conversations aren't being deleted as `[sessions] keep_conversations` says
    /// (retention.rs).
    Retention,
    /// What the engine's own thread fell over on, when it did and carried on (`run_guarded`).
    Engine,
}

impl Trouble {
    #[cfg(test)]
    const ALL: [Trouble; 31] = {
        use Trouble::*;
        [Engine, Config, Watch, Repos, Scan, Todos, TodosLock, State, PrLinks, Previews, Reusable, Limits, Resets, AgentMove, PlaceMove, Paging, AskNotify, Nudges, TerminalRuns, Reconnect, Dns, Rerequests, Unlocked, Helpers, HeldMessages, HeldQueue, Emblems, Sweep, ChromeAllow, TranscriptArchive, Retention]
    };

    /// Its notice's key, which the windows know a notice by, and its title.
    fn notice(self) -> (&'static str, &'static str) {
        match self {
            Trouble::Engine => ("engine", "Codealong hit a problem and carried on"),
            Trouble::Config => ("config", "config.toml has a problem"),
            Trouble::Watch => ("watch", "Live updates are off"),
            Trouble::Repos => ("repos", "Repositories weren't read"),
            Trouble::Scan => ("scan", "Some sessions weren't read"),
            Trouble::Todos => ("todos", "todos.json has a problem"),
            Trouble::TodosLock => ("todos-lock", "Todos can't be changed"),
            Trouble::State => ("state", "state.json has a problem"),
            Trouble::PrLinks => ("pr-links", "PR links weren't read"),
            Trouble::Previews => ("previews", "Previews weren't read"),
            Trouble::Reusable => ("reusable", "Reusable worktrees weren't read"),
            Trouble::Limits => ("limits", "A session didn't move"),
            Trouble::Resets => ("resets", "A limit reset wasn't used"),
            Trouble::AgentMove => ("agent-move", "A session didn't move"),
            Trouble::PlaceMove => ("place-move", "A session didn't move"),
            Trouble::Paging => ("paging", "Couldn't stop a Pushover page"),
            Trouble::AskNotify => ("ask-notify", "Your phone wasn't told a session asks you something"),
            Trouble::Nudges => ("nudges", "A session wasn't told its PR was approved"),
            Trouble::TerminalRuns => ("terminal-runs", "A session wasn't told what a command printed"),
            Trouble::Reconnect => ("reconnect", "A session wasn't told to carry on"),
            Trouble::Dns => ("dns", "DNS lookups disagree"),
            Trouble::Rerequests => ("rerequests", "A reviewer wasn't asked to look again"),
            Trouble::Unlocked => ("unlocked", "A session didn't open in your terminal"),
            Trouble::Helpers => ("helpers", "A session wasn't told what its helper did"),
            Trouble::HeldMessages => ("held-messages", "A message held for a session wasn't sent"),
            Trouble::HeldQueue => ("held-queue", "A message may not have reached its session"),
            Trouble::Emblems => ("emblems", "An emblem wasn't drawn"),
            Trouble::Sweep => ("worktree-sweep", "A worktree wasn't removed"),
            Trouble::ChromeAllow => ("chrome-allow", "Chrome's prompt wasn't answered"),
            Trouble::TranscriptArchive => ("transcript-archive", "Transcript archiving has a problem"),
            Trouble::Retention => ("retention", "Old conversations aren’t all being deleted"),
        }
    }
}

/// The notice for a file of Codealong's whose last change couldn't be made (`store::problems`).
pub fn store_notice(file: &str, why: &str) -> Notice {
    Notice { key: file.to_string(), title: format!("{file} has a problem"), text: why.to_string(), ..Default::default() }
}

/// The notice for a background automation that panicked or whose state mutex was poisoned
/// (`automate::Supervisor`, `serve.rs`): kept apart from operational `Trouble` notices so
/// supervisor recovery never clears a worker's delivery failure (or vice versa).
pub fn automation_notice(name: &str, why: &str) -> Notice {
    let title = if name == "supervisor" {
        "Background automations stopped".to_string()
    } else {
        format!("The {name} automation stopped")
    };
    Notice { key: format!("automation-{name}"), title, text: why.to_string(), ..Default::default() }
}

impl Engine {
    /// Why `what` is going wrong, while it is.
    pub(super) fn trouble(&self, what: Trouble) -> Option<&String> {
        self.troubles.get(&what)
    }

    /// `what` went wrong, with why, or went right, with none.
    pub(super) fn set_trouble(&mut self, what: Trouble, why: Option<String>) {
        match why {
            Some(why) => self.troubles.insert(what, why),
            None => self.troubles.remove(&what),
        };
    }

    /// Why automation `name` is faulted under `Supervisor`, while it is.
    pub(super) fn automation_fault(&self, name: &str) -> Option<&String> {
        self.automation_faults.get(name)
    }

    /// Records or clears an internal supervisor/mutex fault for automation `name`.
    pub(super) fn set_automation_fault(&mut self, name: String, why: Option<String>) {
        match why {
            Some(why) => self.automation_faults.insert(name, why),
            None => self.automation_faults.remove(&name),
        };
    }

    /// What one of the stores' files said, or none, with why as `what`'s trouble for the board
    /// (`Engine::notices`): what was read before stays as it is until the file reads again.
    pub(super) fn read_or_warn<T>(&mut self, what: Trouble, read: Result<T>) -> Option<T> {
        self.set_trouble(what, read.as_ref().err().map(|e| format!("{e:#}")));
        read.ok()
    }

    /// What isn't working in the background, as the windows say it: a few words for each, and
    /// the whole of it.
    pub(super) fn notices(&self) -> Vec<Notice> {
        let held = held_warning(&self.reads.out_for(HELD_WARN_AFTER));
        let team_files = self.team_files.notice();
        let clones = self.clones.notice();
        let ledger = crate::ledger::problem();
        let jev_usage = crate::ledger::jev_problem();
        let review = self.review_warning.as_ref();
        let said = |key: &str, title: &str, text: Option<&String>| Some(Notice { key: key.into(), title: title.into(), text: text?.clone(), ..Default::default() });
        let trouble = |what: Trouble| {
            let (key, title) = what.notice();
            said(key, title, self.trouble(what))
        };
        [
            // Its title counts the falls, so that one dismissed doesn't hide the next: a window
            // knows a notice it dismissed by its key and title.
            trouble(Trouble::Engine).map(|n| if self.fell > 1 { Notice { title: format!("{}, {} times", n.title, self.fell), ..n } } else { n }),
            trouble(Trouble::Config),
            self.github.notice(),
            trouble(Trouble::Watch),
            trouble(Trouble::Repos),
            trouble(Trouble::Scan),
            trouble(Trouble::Todos),
            trouble(Trouble::TodosLock),
            trouble(Trouble::State),
            trouble(Trouble::PrLinks),
            trouble(Trouble::Previews),
            trouble(Trouble::Reusable),
            said("held", "Waiting to open a folder", held.as_ref()),
            trouble(Trouble::Limits),
            trouble(Trouble::Resets),
            trouble(Trouble::AgentMove),
            trouble(Trouble::PlaceMove),
            trouble(Trouble::Paging),
            trouble(Trouble::AskNotify),
            trouble(Trouble::Nudges),
            trouble(Trouble::TerminalRuns),
            trouble(Trouble::Reconnect),
            trouble(Trouble::Dns),
            trouble(Trouble::Rerequests),
            trouble(Trouble::Unlocked),
            trouble(Trouble::Helpers),
            trouble(Trouble::HeldMessages),
            trouble(Trouble::HeldQueue),
            trouble(Trouble::Emblems),
            trouble(Trouble::Sweep),
            trouble(Trouble::ChromeAllow),
            trouble(Trouble::TranscriptArchive),
            trouble(Trouble::Retention),
            said("reviews", "A pull request wasn't reviewed", review.map(|s| &s.text)).map(|n| Notice { review_again: review.and_then(|s| s.again.clone()), ..n }),
            said("team-files", "A repo's team settings aren't used", team_files.as_ref()),
            said("clones", "A repo wasn't cloned for its review", clones.as_ref()),
            said("ledger", "Usage is missing some sessions", ledger.as_ref()),
            said("jev-usage", "Decision models' usage is missing requests", jev_usage.as_ref()),

        ]
        .into_iter()
        .flatten()
        .chain(self.store_warnings.iter().map(|(file, why)| store_notice(file, why)))
        .chain(self.automation_faults.iter().map(|(name, why)| automation_notice(name, why)))
        .collect()
    }
}

/// Says which folders the scan has been waiting a while to open: most likely macOS is asking
/// whether Codealong may, and nobody has answered yet.
fn held_warning(paths: &[PathBuf]) -> Option<String> {
    let first = tilde(paths.first()?);
    let (what, them) = match paths.len() {
        1 => (first, "it"),
        2 => (format!("{first} and 1 more folder"), "them"),
        n => (format!("{first} and {} more folders", n - 1), "them"),
    };
    Some(format!("Waiting to open {what}. If macOS is asking whether Codealong may access {them}, answer on this Mac."))
}

#[cfg(test)]
mod tests {
    /// A repo that wasn't cloned for its review says why, until it is (clones.rs).
    #[test]
    fn a_repo_that_wasnt_cloned_is_a_notice() {
        use super::*;

        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let c = crate::clones::ToClone { slug: "acme/plugins".into(), into: vec![PathBuf::from("/code/plugins")] };
        engine.on_cloned(c, Some(Err("gh repo clone into ~/code/plugins failed: offline.".into())));
        assert!(engine.dirty, "the board says so");
        let said = engine.notices().into_iter().find(|n| n.key == "clones").unwrap();
        assert_eq!(said.title, "A repo wasn't cloned for its review");
        assert!(said.text.starts_with("acme/plugins wasn't cloned to review the pull request that waits on you there: gh repo clone into ~/code/plugins failed: offline."));
        assert!(engine.compose().notices.contains(&said));
    }

    /// GitHub's notice is one of the board's, in the place it always had: after config.toml's.
    #[test]
    fn what_went_wrong_with_github_is_a_notice() {
        use super::*;

        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        engine.set_trouble(Trouble::Config, Some("config.toml doesn't read.".into()));
        engine.set_trouble(Trouble::Watch, Some("Couldn't watch 2 folders; their lanes update every 10 seconds.".into()));
        let keys = |e: &Engine| e.notices().into_iter().map(|n| n.key).collect::<Vec<_>>();
        assert_eq!(keys(&engine), ["config", "watch"]);

        engine.on_github(ghpoll::Event::Glance(Err(github::Failure::RateLimited { resets: None, said: String::new() })));
        assert!(engine.dirty, "the board says so");
        assert_eq!(keys(&engine), ["config", "github", "watch"]);
        let said = engine.notices().remove(1);
        assert_eq!((said.title.as_str(), said.until), ("GitHub rate limit reached", None));
        assert_eq!(said.text, "GitHub: your account's rate limit is used up, so PRs wait until it resets. `gh` and your agents draw on the same limit.");
        assert!(engine.compose().notices.contains(&said));

        // The next glance that's answered ends it.
        engine.on_github(ghpoll::Event::Glance(Ok(github::Glance::default())));
        assert_eq!(keys(&engine), ["config", "watch"]);
    }

    /// Whatever goes wrong in the background is a notice of its own, with the key and the place
    /// it always had, until it goes right again.
    #[test]
    fn each_trouble_is_a_notice_until_it_goes_right() {
        use super::*;

        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let keys = |e: &Engine| e.notices().into_iter().map(|n| n.key).collect::<Vec<_>>();
        assert!(keys(&engine).is_empty());
        for what in Trouble::ALL {
            engine.set_trouble(what, Some(format!("{what:?} went wrong.")));
            let said = engine.notices();
            assert_eq!(said.len(), 1, "{what:?}");
            assert_eq!((said[0].key.as_str(), said[0].title.as_str(), said[0].text.clone()), (what.notice().0, what.notice().1, format!("{what:?} went wrong.")));
            engine.set_trouble(what, None);
            assert!(keys(&engine).is_empty(), "{what:?}");
        }
        for what in Trouble::ALL {
            engine.set_trouble(what, Some("It went wrong.".into()));
        }
        assert_eq!(
            keys(&engine),
            ["engine", "config", "watch", "repos", "scan", "todos", "todos-lock", "state", "pr-links", "previews", "reusable", "limits", "resets", "agent-move", "place-move", "paging", "ask-notify", "nudges", "terminal-runs", "reconnect", "dns", "rerequests", "unlocked", "helpers", "held-messages", "held-queue", "emblems", "worktree-sweep", "chrome-allow", "transcript-archive", "retention"]
        );
    }

    #[test]
    fn each_fall_is_a_notice_of_its_own() {
        use super::*;
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        engine.fell_over("index out of bounds");
        let first = engine.notices().remove(0);
        assert_eq!((first.key.as_str(), first.title.as_str()), ("engine", "Codealong hit a problem and carried on"));
        assert!(first.text.contains("index out of bounds"), "{}", first.text);
        engine.fell_over("a bay with nobody in it");
        let second = engine.notices().remove(0);
        // By its title a window tells it from the one it may have dismissed.
        assert_eq!(second.title, "Codealong hit a problem and carried on, 2 times");
        assert!(second.text.contains("a bay with nobody in it"));
    }

    /// A file noted in the background (where a session came from, a side conversation) has
    /// nobody waiting to hear that it couldn't be: the board says so.
    #[test]
    fn a_background_change_that_could_not_be_made_is_a_notice() {
        use super::*;

        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        assert!(engine.notices().is_empty());
        engine.store_warnings = vec![("origins.json".into(), "origins.json doesn't read as a list of where sessions came from.".into())];
        let said = engine.notices();
        assert_eq!(said.len(), 1);
        assert_eq!((said[0].key.as_str(), said[0].title.as_str(), said[0].until), ("origins.json", "origins.json has a problem", None));
        assert_eq!(said[0].text, "origins.json doesn't read as a list of where sessions came from.");
    }

    #[test]
    fn the_board_says_which_folders_it_waits_to_open() {
        use super::*;
        assert_eq!(held_warning(&[]), None);
        assert_eq!(
            held_warning(&[PathBuf::from("/Volumes/T7/wt")]).as_deref(),
            Some("Waiting to open /Volumes/T7/wt. If macOS is asking whether Codealong may access it, answer on this Mac.")
        );
        let three = held_warning(&["/Volumes/T7/a", "/Volumes/T7/b", "/Volumes/T7/c"].map(PathBuf::from)).unwrap();
        assert!(three.starts_with("Waiting to open /Volumes/T7/a and 2 more folders. "), "{three}");
    }

    #[test]
    fn notice_transitions_record_shown_changed_and_cleared_and_rotate_bounded_log() {
        use super::*;
        let n = |key: &str, title: &str, text: &str| Notice { key: key.into(), title: title.into(), text: text.into(), ..Default::default() };

        assert!(notice_events(&[], &[]).is_empty());

        let first = vec![n("held-messages", "A message held for a session wasn't sent", "line1\tline2\nline3")];
        assert_eq!(
            notice_events(&[], &first),
            ["shown\theld-messages\tA message held for a session wasn't sent\tline1 line2 line3"]
        );
        // Steady-state publish emits nothing.
        assert!(notice_events(&first, &first).is_empty());

        let updated = vec![
            n("held-messages", "A message held for a session wasn't sent", "another drop"),
            n("automation-outbox", "The outbox automation stopped", "mutex poisoned"),
        ];
        assert_eq!(
            notice_events(&first, &updated),
            [
                "changed\theld-messages\tA message held for a session wasn't sent\tanother drop",
                "shown\tautomation-outbox\tThe outbox automation stopped\tmutex poisoned",
            ]
        );

        assert_eq!(
            notice_events(&updated, &[]),
            [
                "cleared\theld-messages\tA message held for a session wasn't sent",
                "cleared\tautomation-outbox\tThe outbox automation stopped",
            ]
        );

        let dir = crate::fixtures::scratch("notices-log-rotate");
        let log = dir.join("notices.log");
        let rotated = dir.join("notices.log.1");
        let e1 = notice_events(&[], &first);
        append_notice_events(&log, "2026-12-21 09:00:00.000", &e1, 40);
        assert!(log.exists() && !rotated.exists());
        let e2 = notice_events(&first, &[]);
        // File size is now >= 40 bytes, so the next write rotates the previous log to notices.log.1.
        append_notice_events(&log, "2026-12-21 09:05:00.000", &e2, 40);
        assert_eq!(
            std::fs::read_to_string(&rotated).unwrap(),
            "2026-12-21 09:00:00.000\tshown\theld-messages\tA message held for a session wasn't sent\tline1 line2 line3\n"
        );
        assert_eq!(
            std::fs::read_to_string(&log).unwrap(),
            "2026-12-21 09:05:00.000\tcleared\theld-messages\tA message held for a session wasn't sent\n"
        );
    }
}
