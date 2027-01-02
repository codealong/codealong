//! What the engine has read in the background, each on a clock of its own and through
//! `throttle::background`, so that a read that falls over is still over: plan usage for the
//! harnesses that keep it somewhere slow to ask, the repos' team files, the accounts' data
//! settings, limit resets, command lines, sign-ins and MCP servers, and the terminals of starts that wait for
//! their session. Each but usage is a struct of its own that says what's due (`TrainingPoll`,
//! `ResetPoll`, `starting::Screens`…): the read is started here, and `run` hands its answer back.

use super::*;

/// How old the last numbers can be for a read the usage endpoint turned away (`rate_limited`)
/// to leave them as they were, unflagged: it does so now and then at any pace, and they're read
/// again after `USAGE_BACKOFF`. Older, they're dimmed with why, as any failed read's are.
const TURNED_AWAY_QUIET_MS: i64 = 20 * 60 * 1000;

/// A read that failed for a reason other than sign-in keeps the last good numbers; its error
/// says why they aren't fresh and `as_of` says how old they are, unless the endpoint only turned
/// it away while they're recent (`TURNED_AWAY_QUIET_MS`). An accepted response that reports no
/// limits (`as_of.is_some()`) is fresh, not a failed refresh, so it replaces the previous
/// reading instead of mixing old meters or email with a new account's plan.
fn keep_last_good(prev: Option<&Usage>, mut fresh: Usage, now: i64) -> Usage {
    if fresh.error.is_some() && !fresh.needs_sign_in && fresh.as_of.is_none() {
        if let Some(prev) = prev.filter(|p| !p.meters.is_empty()) {
            if fresh.rate_limited && prev.as_of.is_some_and(|at| now - at < TURNED_AWAY_QUIET_MS) {
                return Usage { error: None, rate_limited: true, ..prev.clone() };
            }
            fresh.meters = prev.meters.clone();
            fresh.plan = fresh.plan.or_else(|| prev.plan.clone());
            fresh.as_of = prev.as_of;
            fresh.extra_usable = prev.extra_usable;
            fresh.signed_in_as = fresh.signed_in_as.or_else(|| prev.signed_in_as.clone());
        }
    }
    fresh
}

impl Engine {
    /// Reads usage on a background thread for the accounts whose harness keeps it somewhere slow
    /// to ask (`Adapter::polls_usage`: Claude Code's endpoint). Usage that comes with the
    /// sessions is the reader's (`Reader::usage`: Codex's, in its rollouts).
    pub(super) fn fetch_usage(&mut self) {
        if self.usage_inflight {
            return;
        }
        let accounts: Vec<AccountCfg> = self.cfg.accounts.iter().filter(|a| harness::of(a).is_some_and(|h| h.polls_usage(a))).cloned().collect();
        self.usage_last = Some(Instant::now());
        if accounts.is_empty() {
            return;
        }
        self.usage_inflight = true;
        let tx = self.tx.clone();
        let began = now_ms();
        // `on_usage` hears that the read is over however it ends, so usage is read again.
        throttle::background("codealong-usage", move || usage::read_all(&accounts), move |list| {
            let _ = tx.send(Msg::UsageDone(began, list));
        });
    }

    /// Reads the team files of the repos checked out here that are due (`TeamFiles::due`), on a
    /// background thread: from each repo's default branch and the branches its open PRs merge
    /// into.
    pub(super) fn read_team_files(&mut self) {
        let asks = self.team_file_asks();
        if asks.is_empty() {
            return;
        }
        let tx = self.tx.clone();
        // `on_read` hears that the read is over however it ends, so the next one can go.
        throttle::background("codealong-team-files", move || asks.iter().map(teamfile::read).collect(), move |answers| {
            let _ = tx.send(Msg::TeamFiles(answers));
        });
    }

    /// Reads the data settings of the accounts that are due (`TrainingPoll::due`), on a
    /// background thread.
    pub(super) fn read_training(&mut self) {
        if self.passing {
            return;
        }
        let asks = self.training.due(&self.cfg.accounts, Instant::now());
        if asks.is_empty() {
            return;
        }
        let tx = self.tx.clone();
        // `on_read` hears that the read is over however it ends, so the next one can go.
        throttle::background("codealong-training", move || training::read_all(&asks), move |list| {
            let _ = tx.send(Msg::TrainingRead(list));
        });
    }

    /// Forces a fresh background read of every enabled account's local privacy settings and
    /// login-shell environment (used on explicit refresh, ⌘R).
    pub(super) fn refresh_local_privacy(&mut self) {
        for a in &self.cfg.accounts {
            if !a.disabled {
                self.local_privacy.reread(&a.name);
            }
        }
        self.read_local_privacy();
    }

    /// Reads local privacy settings (config files + one batched login-shell env check) off the
    /// engine thread when due (`LocalPrivacyPoll::due`), or when any watched local privacy file
    /// changed on disk since the last check.
    pub(super) fn read_local_privacy(&mut self) {
        if self.passing {
            return;
        }
        if !self.local_privacy.reading() {
            let next = training::local_stamp(&self.cfg.accounts);
            if !self.privacy_stamp.is_empty() && next != self.privacy_stamp {
                for a in &self.cfg.accounts {
                    if !a.disabled && self.privacy_stamp.get(&a.name) != next.get(&a.name) {
                        self.local_privacy.reread(&a.name);
                    }
                }
            }
            self.privacy_stamp = next;
        }
        let asks = self.local_privacy.due(&self.cfg.accounts, Instant::now());
        if asks.is_empty() {
            return;
        }
        let tx = self.tx.clone();
        throttle::background("codealong-local-privacy", move || training::read_local_all(&asks), move |list| {
            let _ = tx.send(Msg::LocalPrivacyRead(list));
        });
    }

    /// Applies a finished background read of all accounts' defaults.
    pub(super) fn on_account_defaults_read(&mut self, list: Option<Vec<crate::model::AccountDefaults>>) {
        let changed = self.account_defaults.on_read(list);
        self.dirty_if(changed, "account defaults");
    }

    /// Applies one account's updated defaults right after `set_account_default` writes a file.
    pub(super) fn on_account_defaults_one(&mut self, asked_as: &str, d: crate::model::AccountDefaults) {
        let changed = self.account_defaults.on_changed(asked_as, d);
        self.defaults_stamp = crate::account_defaults::stamp(&self.cfg.accounts);
        self.dirty_if(changed, "account defaults");
    }

    /// Forces a fresh background read of every enabled account's defaults (after config reload or
    /// explicit refresh).
    pub(super) fn refresh_account_defaults(&mut self) {
        for a in &self.cfg.accounts {
            if !a.disabled {
                self.account_defaults.reread(&a.name);
            }
        }
        self.read_account_defaults();
    }

    /// Reads per-account defaults off the engine thread when due (`AccountPoll::due`), or when
    /// any watched native settings file changed on disk since the last check.
    pub(super) fn read_account_defaults(&mut self) {
        if self.passing {
            return;
        }
        if !self.account_defaults.reading() {
            let next = crate::account_defaults::stamp(&self.cfg.accounts);
            if !self.defaults_stamp.is_empty() && next != self.defaults_stamp {
                for a in &self.cfg.accounts {
                    if !a.disabled && self.defaults_stamp.get(&a.name) != next.get(&a.name) {
                        self.account_defaults.reread(&a.name);
                    }
                }
            }
            self.defaults_stamp = next;
        }
        let asks = self.account_defaults.due(&self.cfg.accounts, Instant::now());
        if asks.is_empty() {
            return;
        }
        let cfg = self.cfg.clone();
        let ran: Vec<String> = self
            .published
            .read()
            .map(|p| p.board.lanes.iter().flat_map(|l| &l.sessions).filter_map(|s| s.model.clone()).collect())
            .unwrap_or_default();
        let tx = self.tx.clone();
        throttle::background(
            "codealong-account-defaults",
            move || {
                let refs: Vec<&str> = ran.iter().map(String::as_str).collect();
                crate::account_defaults::read_all(&cfg, &asks, &crate::util::home(), &refs)
            },
            move |list| {
                let _ = tx.send(Msg::AccountDefaultsRead(list));
            },
        );
    }

    /// Reads the limit resets of the accounts that are due (`ResetPoll::due`), on a background
    /// thread.
    pub(super) fn read_resets(&mut self) {
        if self.passing {
            return;
        }
        let asks = self.resets.due(&self.cfg.accounts, Instant::now());
        if asks.is_empty() {
            return;
        }
        let tx = self.tx.clone();
        // `on_read` hears that the read is over however it ends, so the next one can go.
        throttle::background("codealong-resets", move || crate::resets::read_all(&asks), move |list| {
            let _ = tx.send(Msg::ResetsRead(list));
        });
    }

    /// Reads the command lines of the accounts that are due (`CliPoll::due`), on a background
    /// thread, and of any that's behind and has been replaced since it was read: Claude Code and
    /// Antigravity update themselves, and the mark goes then rather than on the hour.
    pub(super) fn read_cli_versions(&mut self) {
        if self.passing || !self.cfg.updates.check {
            return;
        }
        if !self.cli_versions.reading() {
            let behind = |a: &&AccountCfg| self.cli_versions.get(&a.name).is_some_and(|v| v.outdated && crate::cliversion::moved(a, v));
            let moved: Vec<String> = self.cfg.accounts.iter().filter(behind).map(|a| a.name.clone()).collect();
            for name in moved {
                self.cli_versions.reread(&name);
            }
        }
        let asks = self.cli_versions.due(&self.cfg.accounts, Instant::now());
        if asks.is_empty() {
            return;
        }
        let tx = self.tx.clone();
        // `on_read` hears that the read is over however it ends, so the next one can go.
        throttle::background("codealong-cli-versions", move || crate::cliversion::read_all(&asks), move |list| {
            let _ = tx.send(Msg::CliVersionsRead(list));
        });
    }

    /// Reads the accounts' sign-ins when they're due (`SignInPoll::due`), on a background thread:
    /// a provider is asked only of a boundary group's member whose answer is getting old.
    pub(super) fn read_sign_ins(&mut self) {
        let asks = self.sign_ins.due(&self.cfg, Instant::now());
        if asks.is_empty() {
            return;
        }
        let tx = self.tx.clone();
        // `on_read` hears that the read is over however it ends, so the next one can go.
        throttle::background("codealong-sign-ins", move || asks.iter().map(|(a, ask)| crate::signin::current(a, now_ms(), *ask)).collect(), move |list| {
            let _ = tx.send(Msg::SignInsRead(list));
        });
    }

    /// Reads the MCP servers of the accounts that are due (`McpPoll::due`), on a background
    /// thread.
    pub(super) fn read_mcp(&mut self) {
        if self.passing {
            return;
        }
        let asks = self.mcp.due(&self.cfg.accounts, Instant::now());
        if asks.is_empty() {
            return;
        }
        let tx = self.tx.clone();
        // `on_read` hears that the read is over however it ends, so the next one can go.
        throttle::background("codealong-mcp", move || crate::mcp::read_all(&asks), move |list| {
            let _ = tx.send(Msg::McpRead(list));
        });
    }

    /// Reads the terminals of starts waiting in one for their session that are due
    /// (`starting::Screens::due`), on a background thread, their processes found in the latest
    /// listing.
    pub(super) fn read_screens(&mut self) {
        if self.passing {
            return;
        }
        let Some(listed) = self.processes.clone() else { return };
        let now = now_ms();
        let waiting = self.published.read().map(|p| origins::waiting_for(&p.board, now)).unwrap_or_default();
        let asks = self.screens.due(&waiting, now);
        if asks.is_empty() {
            return;
        }
        // Every start still waiting in a terminal, which a read asks whether another could claim
        // the process it finds.
        let all: Vec<crate::starting::Ask> = waiting.iter().filter(|p| p.terminal).map(crate::starting::Ask::of).collect();
        let tx = self.tx.clone();
        // `on_read` hears that the read is over however it ends, so the next one can go.
        throttle::background("codealong-screens", move || crate::starting::read(&asks, &all, &listed.lines), move |found| {
            let _ = tx.send(Msg::Screens(found));
        });
    }

    /// Polls `[apps.session_target]`'s socket on a background thread when due
    /// (`session_target::TargetPoll::due`) to discover native sessions owned by that app.
    pub(super) fn read_target_sessions(&mut self) {
        if self.passing {
            return;
        }
        match self.target_poll.due(&self.cfg, Instant::now()) {
            crate::session_target::PollAction::None => {}
            crate::session_target::PollAction::SocketMissing(socket) => {
                self.dirty_if(crate::session_target::clear_live(&socket), "session target");
            }
            crate::session_target::PollAction::Query(target, accounts) => {
                let tx = self.tx.clone();
                throttle::background(
                    "codealong-session-target",
                    move || crate::session_target::query_sessions(&target, &accounts),
                    move |found| {
                        let _ = tx.send(Msg::TargetSessions(found));
                    },
                );
            }
        }
    }

    /// A poll of `[apps.session_target]`'s socket is over (`read_target_sessions`).
    pub(super) fn on_target_sessions(&mut self, found: Option<crate::session_target::PollResult>) {
        let changed = self.target_poll.on_read(found, Instant::now());
        self.dirty_if(changed, "session target");
    }

    /// A read of the starts' terminals is over (`read_screens`). A start whose process ended
    /// without making its session (starting.rs `ended`) isn't waited for any more
    /// (`origins::end_start`): nothing will make its session now, and its line would say it waits
    /// in its terminal until the day's wait for one is up (origins.rs `PROMPTED_MS`). A helper's
    /// whose session waits on its report is kept until that session is told (helpers.rs
    /// `News::Closed`); any other is forgotten, as Stop forgets one.
    pub(super) fn on_screens(&mut self, found: Option<Vec<crate::starting::Found>>) {
        let ended: Vec<i64> = found.iter().flatten().filter(|f| f.ended).map(|f| f.at).collect();
        let mut changed = self.screens.on_read(found);
        for at in ended {
            match origins::end_start(at) {
                Ok(()) => changed = true,
                Err(e) => eprintln!("Couldn't stop waiting for a start whose process ended: {e:#}"),
            }
        }
        self.dirty_if(changed, "screens");
    }

    /// The team files due to be read now (`TeamFiles::due`), marked under way.
    pub(super) fn team_file_asks(&mut self) -> Vec<teamfile::Ask> {
        let repos: Vec<teamfile::Repo> = self
            .git
            .checkouts
            .iter()
            .filter_map(|(_, c)| {
                let (owner, name) = c.github.clone()?;
                let default = self.git.default_branch.get(&c.root).cloned().flatten().and_then(|b| b.strip_prefix("origin/").map(String::from));
                Some(teamfile::Repo { slug: format!("{owner}/{name}"), root: c.root.clone(), default })
            })
            .collect();
        let open = self.github.prs().iter().chain(self.github.requested()).flat_map(|(slug, prs)| prs.iter().filter(|p| p.state.is_open()).map(move |p| (slug.as_str(), p.base_ref.as_deref())));
        let bases = teamfile::bases(open);
        self.team_files.due(&repos, &bases, Instant::now())
    }

    /// The usage read that began at `began` (ms) is over. One that fell over, or never started,
    /// read nothing: the numbers and the backoff stay as they were, and the next read goes at its
    /// usual time.
    pub(super) fn on_usage(&mut self, began: i64, list: Option<Vec<Usage>>) {
        self.usage_inflight = false;
        let Some(list) = list else { return };
        let turned_away: Vec<&str> = list.iter().filter(|u| u.rate_limited).map(|u| u.account.as_str()).collect();
        self.usage_backoff = !turned_away.is_empty();
        // Said in the server's log, so how often it happens, and to which accounts, can be told.
        if self.usage_backoff {
            eprintln!("Usage reads turned away (rate limited): {}; reading again in {} minutes.", turned_away.join(", "), USAGE_BACKOFF.as_secs() / 60);
        }
        let now = now_ms();
        for u in list {
            // One that couldn't say (offline, turned away) is no word that it's signed out still.
            match u.needs_sign_in {
                true => self.signed_out_reads.insert(u.account.clone(), began),
                false => self.signed_out_reads.remove(&u.account),
            };
            let u = keep_last_good(self.usage.get(&u.account), u, now);
            self.usage.insert(u.account.clone(), u);
        }
        // This engine's tests make their numbers up.
        if !crate::os::in_tests() {
            usage::keep(&self.cfg.accounts, &self.usage);
        }
        self.mark_dirty("usage");
    }

    /// Loads cached GitHub org avatars for the current projects and schedules background fetches
    /// for any missing or stale ones (orgavatars.rs).
    pub(super) fn refresh_org_avatars(&mut self) {
        let owners = crate::orgavatars::project_owners(&self.cfg.projects, &self.seeds, |slug| self.github.renamed(slug).map(String::as_str));
        if self.org_avatars.load_cached(&owners) {
            self.mark_dirty("org avatars");
        }
        if self.passing {
            return;
        }
        let Some(due) = self.org_avatars.to_fetch(&owners, Instant::now(), now_ms()) else { return };
        let tx = self.tx.clone();
        throttle::background(
            "codealong-org-avatars",
            move || {
                crate::os::system::utility_thread();
                due.into_iter()
                    .map(|owner| {
                        let outcome = crate::orgavatars::fetch(&owner);
                        (owner, outcome)
                    })
                    .collect::<Vec<_>>()
            },
            move |results| {
                let _ = tx.send(Msg::OrgAvatars(results));
            },
        );
    }

    /// The background fetch of GitHub org avatars finished.
    pub(super) fn on_org_avatars(&mut self, results: Option<Vec<(String, crate::orgavatars::Outcome)>>) {
        if self.org_avatars.on_fetched(results, now_ms()) {
            self.mark_dirty("org avatars");
        }
    }

    /// Clones a repo a project covers that GitHub's search found PRs waiting on your review in,
    /// with no checkout here, while reviews are on for it (clones.rs), one at a time. Never in a
    /// test, where `gh` would clone for real: what's due there stays under way.
    pub(super) fn clone_covered(&mut self) {
        if self.passing || !self.github.names_known(&self.seeds) {
            return;
        }
        let root = crate::clones::root(&self.cfg.scan);
        let Some(c) = self.clones.due(&self.github.not_here(&self.seeds), &self.cfg, root.as_deref(), Instant::now()) else { return };
        if crate::os::in_tests() {
            return;
        }
        let tx = self.tx.clone();
        let back = c.clone();
        throttle::background(
            "codealong-clone",
            move || {
                crate::os::system::utility_thread();
                crate::clones::run(&c)
            },
            move |went| {
                let _ = tx.send(Msg::Cloned(back, went));
            },
        );
    }

    /// A clone `clone_covered` started is over: one that's there is read with the repos, and
    /// GitHub read again in full, its search too, whose answer before the clone left the repo's
    /// PRs out, and whose answer starts the next repo waiting; one that isn't says why as a
    /// notice, and the next starts with the next search's answer.
    pub(super) fn on_cloned(&mut self, c: crate::clones::ToClone, went: Option<crate::clones::Cloned>) {
        if self.clones.on_cloned(&c, went) {
            self.rescan_repos_with(AfterScan { github_changed: true, ..AfterScan::default() });
        } else {
            self.mark_dirty("clones");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::keep_last_good;
    use crate::model::{Harness, Meter, Severity, Usage};

    fn usage(error: Option<&str>, needs_sign_in: bool, percent: f64) -> Usage {
        Usage {
            account: "claude".into(),
            harness: Harness::Claude,
            plan: Some("Max 20x".into()),
            meters: if error.is_some() {
                vec![]
            } else {
                vec![Meter { key: "week".into(), label: "Week".into(), window: "Weekly".into(), percent, resets_at: None, severity: Severity::Normal, model: None }]
            },
            as_of: if error.is_some() { None } else { Some(1) },
            error: error.map(str::to_string),
            needs_sign_in,
            loading: false,
            no_limits: false,
            preferred: false,
            rate_limited: false,
            extra_usable: None,
            signed_in_as: None,
        }
    }

    /// Usage is read on a thread nobody watches, and isn't read again while a read is on its
    /// way: one that fell over has to be over too.
    #[test]
    fn a_usage_read_that_falls_over_is_over() {
        use super::*;
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        engine.usage.insert("claude".into(), usage(None, false, 47.0));
        (engine.usage_inflight, engine.usage_backoff) = (true, true);
        engine.on_usage(0, None);
        assert!(!engine.usage_inflight, "the next read can go");
        assert!(engine.usage_backoff && !engine.dirty, "nothing was read: nothing else changes");
        assert_eq!(engine.usage["claude"].meters[0].percent, 47.0);

        engine.usage_inflight = true;
        engine.on_usage(0, Some(vec![usage(None, false, 50.0)]));
        assert!(!engine.usage_inflight && !engine.usage_backoff && engine.dirty);
        assert_eq!(engine.usage["claude"].meters[0].percent, 50.0);
    }

    /// Which accounts the latest read found signed out, by when it began, is what a bot's session
    /// goes by to leave one (`SignedOut::read_out`). One that couldn't say is no word of it.
    #[test]
    fn an_account_is_signed_out_by_its_latest_read_alone() {
        use super::*;
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let mut read = |began: i64, u: Usage| {
            engine.on_usage(began, Some(vec![u]));
            engine.signed_out_reads.get("claude").copied()
        };
        let out = || usage(Some("Sign-in expired"), true, 0.0);
        assert_eq!(read(1_000, out()), Some(1_000));
        assert_eq!(read(2_000, out()), Some(2_000));
        assert_eq!(read(3_000, usage(Some("Couldn't read usage: offline"), false, 0.0)), None);
        assert_eq!(read(4_000, out()), Some(4_000));
        assert_eq!(read(5_000, usage(None, false, 20.0)), None);
    }

    #[test]
    fn a_failed_usage_read_keeps_the_last_numbers() {
        let good = Usage {
            plan: Some("Pro".into()),
            signed_in_as: Some(crate::model::SignedInAs { email: Some("cursor@example.com".into()), ..Default::default() }),
            ..usage(None, false, 47.0)
        };
        let kept = keep_last_good(Some(&good), usage(Some("Couldn't read usage: HTTP 500"), false, 0.0), 2);
        assert_eq!(kept.meters, good.meters);
        assert_eq!(kept.as_of, Some(1));
        assert_eq!(kept.signed_in_as, good.signed_in_as);
        assert!(kept.error.is_some());
        // Signing out isn't papered over.
        let signed_out = keep_last_good(Some(&good), usage(Some("Sign-in expired"), true, 0.0), 2);
        assert!(signed_out.meters.is_empty());
        assert_eq!(signed_out.signed_in_as, None);
        // An accepted reading that reports no limits (e.g., a CLI account with no meters after a
        // metered desktop account) is fresh (`as_of.is_some()`), so old meters/email are cleared.
        let no_limits = Usage {
            plan: Some("Enterprise".into()),
            as_of: Some(2),
            ..usage(Some("Cursor reports no usage limits for this plan."), false, 0.0)
        };
        let accepted = keep_last_good(Some(&good), no_limits, 2);
        assert!(accepted.meters.is_empty());
        assert_eq!(accepted.signed_in_as, None);
        assert_eq!(accepted.plan.as_deref(), Some("Enterprise"));
        assert_eq!(accepted.as_of, Some(2));
    }

    /// The endpoint turns reads away now and then at any pace: numbers read minutes ago aren't
    /// flagged for it, and are once they've gone a while without a read that went through.
    #[test]
    fn a_read_turned_away_flags_the_numbers_only_once_theyre_old() {
        const MIN: i64 = 60 * 1000;
        let good = Usage { as_of: Some(100 * MIN), ..usage(None, false, 47.0) };
        let turned_away = || Usage { rate_limited: true, ..usage(Some("Couldn't read usage: rate limited, trying again in a few minutes"), false, 0.0) };

        let recent = keep_last_good(Some(&good), turned_away(), 105 * MIN);
        assert_eq!(recent.error, None, "minutes-old numbers aren't dimmed");
        assert_eq!((recent.meters.clone(), recent.as_of), (good.meters.clone(), Some(100 * MIN)));
        assert!(recent.rate_limited);
        // Turned away again after the backoff, and they're still recent enough.
        let again = keep_last_good(Some(&recent), turned_away(), 115 * MIN);
        assert_eq!(again.error, None);

        let old = keep_last_good(Some(&again), turned_away(), 121 * MIN);
        assert!(old.error.as_deref().is_some_and(|e| e.contains("rate limited")), "{:?}", old.error);
        assert_eq!((old.meters, old.as_of), (good.meters.clone(), Some(100 * MIN)));
        // Any other failure says so at once.
        let failed = keep_last_good(Some(&good), usage(Some("Couldn't read usage: HTTP 500"), false, 0.0), 101 * MIN);
        assert!(failed.error.is_some());
    }

    #[test]
    fn fetched_org_avatars_mark_dirty_and_appear_on_the_board() {
        use super::*;
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        engine.cfg.projects.push(crate::config::ProjectCfg {
            name: "Northwind".into(),
            repos: vec!["github.com/northwind/*".into()],
            folders: Vec::new(),
            chrome_profile: None,
            default: None,
            decisions: None,
            routing_prompt: None,
            default_bot: None,
            icon: None,
            env: Default::default(), archive: None,
        });
        engine.seeds.push(LaneSeed {
            path: PathBuf::from("/work/northwind-app"),
            project: "Northwind".into(),
            repo: "app".into(),
            repo_slug: Some("northwind/app".into()),
            head_owners: Vec::new(),
            callsign: "app".into(),
            origin: Origin::Main,
            branch: None,
            head: None,
            default_branch: None,
            elsewhere: false,
            chats: false,
            starts_chats: false,
            exact: false,
        });
        let url = "data:image/png;base64,iVBORw==".to_string();
        engine.on_org_avatars(Some(vec![("northwind".into(), crate::orgavatars::Outcome::Avatar(url.clone()))]));
        assert!(engine.dirty);
        let board = engine.compose();
        let proj = board.projects.iter().find(|p| p.name == "Northwind").unwrap();
        assert_eq!(proj.icon, Some(crate::model::ProjectIcon::Avatar(url)));

        // A manual refresh schedules a re-fetch and updates the board when the avatar changes.
        engine.dirty = false;
        engine.org_avatars.on_refresh();
        let owners = crate::orgavatars::project_owners(&engine.cfg.projects, &engine.seeds, |_| None);
        assert_eq!(engine.org_avatars.to_fetch(&owners, Instant::now(), now_ms()), Some(vec!["northwind".to_string()]));
        // Picking a picture while the fetch is in flight wins. Reset reveals the new avatar.
        let icon = crate::config::ProjectPicture { picture: "0123456789abcdef.png".into(), dark_picture: None, monochrome: true };
        engine.cfg.projects[0].icon = Some(icon.clone());
        let updated = "data:image/png;base64,R0lGOD==".to_string();
        engine.on_org_avatars(Some(vec![("northwind".into(), crate::orgavatars::Outcome::Avatar(updated.clone()))]));
        assert!(engine.dirty);
        let board = engine.compose();
        let proj = board.projects.iter().find(|p| p.name == "Northwind").unwrap();
        assert_eq!(proj.icon, Some(crate::model::ProjectIcon::Picture(icon.clone())));
        engine.cfg.projects[0].icon = None;
        let board = engine.compose();
        assert_eq!(board.projects.iter().find(|p| p.name == "Northwind").unwrap().icon, Some(crate::model::ProjectIcon::Avatar(updated)));
        engine.cfg.projects[0].icon = Some(icon.clone());
        engine.seeds[0].repo_slug = None;
        engine.cfg.projects[0].repos.clear();
        let board = engine.compose();
        assert_eq!(board.projects.iter().find(|p| p.name == "Northwind").unwrap().icon, Some(crate::model::ProjectIcon::Picture(icon)));
    }
}
