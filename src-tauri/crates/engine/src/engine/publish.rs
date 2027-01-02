//! The board: composed from everything the engine holds (`compose`, on `board::compose`), and
//! published when it differs from the last one (`publish`, by `board_hash`), with what's done
//! once one is composed: starts linked to the sessions they made, spent marks forgotten, the
//! decision models asked. And what the board is given of PRs' links (`pr_links`).

use super::*;

impl Engine {
    /// A PR the board doesn't list, matched to these lanes' worktrees and sessions.
    pub(super) fn pr_card(&self, lanes: &[Lane], slug: &str, raw: &PrRaw, login: Option<&str>) -> PrItem {
        let links = self.pr_links();
        board::pr_card(&self.seeds_now(), lanes, slug, self.github.repo_names(), raw, self.github.login().or(login), &links, &self.working_elsewhere)
    }

    /// What pr-links.json and the sessions' records say of PRs, for the board, a moved
    /// conversation's records going on in its copy (`prlinks::carry_moves`).
    pub(super) fn pr_links(&self) -> board::PrLinks {
        let origins = origins::current();
        let moves = origins.moves();
        let (mut worked, unlinked, made) = prlinks::resolve(&prlinks::carry_moves(&self.pr_marks, &moves, prlinks::add_mark), &self.pr_store);
        // By the board before this one, as sends and schedules follow a session. With none yet,
        // every copy is taken to be there, or a watch would seem to begin with the next board.
        let picked = {
            let move_index = origins.move_index();
            let published = self.published.read();
            let keys: Option<HashSet<&str>> = if move_index.is_empty() {
                None
            } else {
                published.as_ref().ok().filter(|p| !p.board.lanes.is_empty()).map(|p| {
                    let mut set: HashSet<&str> = p.board.lanes.iter().flat_map(|l| l.sessions.iter().filter(|s| s.visitor.is_none()).map(|s| s.key.as_str())).collect();
                    set.extend(p.archived.keys());
                    set
                })
            };
            let exists = |k: &str| keys.as_ref().map_or(true, |set| set.contains(k));
            prlinks::picks_after_moves(&self.pr_store, |k| move_index.moved_to(k, exists), &mut worked)
        };
        let asked = crate::sharing::network::requests::open();
        board::PrLinks {
            worked,
            unlinked,
            made,
            pushed: prlinks::carry_moves(&self.pr_pushes, &moves, prlinks::add_push),
            picked,
            linked_at: self.pr_store.links.iter().filter(|l| l.linked).fold(HashMap::new(), |mut at, l| {
                let t = at.entry(prlinks::pr_key(&l.pr)).or_insert(l.at);
                *t = (*t).max(l.at);
                at
            }),
            nudged: self.pr_store.nudges.iter().cloned().collect(),
            not_nudged: self.pr_store.nudges_off.iter().cloned().collect(),
            watched: self.pr_store.watched.iter().cloned().collect(),
            nudge_by_default: self.cfg.pull_requests.nudge_by_default,
            nudge_by_default_in: self.team_files.settings(&self.cfg.repos).nudges_by_default(),
            agent_posts: self.reviews.prs.values().flat_map(|t| t.rounds.iter().filter_map(|r| r.comment.clone())).collect(),
            agent_submitted: crate::autoreview::submissions(&self.reviews, &self.machines),
            reviewed_elsewhere: crate::autoreview::done_elsewhere(&self.machines),
            team_asks: asked.asks.clone(),
            replies: asked.replies.clone(),
            asks: crate::autoreview::asks(&self.reviews, &self.machines),
        }
    }

    /// Writes down where headless runs and inferred helper sessions came from once they've
    /// outlived their process (`origins::ended_runs`, `origins::ended_helpers`). The board shows
    /// those origins already, so it isn't composed again.
    fn keep_run_origins(&self, board: &Board) {
        let store = origins::current();
        // Let go before the file's written: another thread may be composing a board.
        let runs = {
            let found = self.run_origins.lock().unwrap_or_else(|e| e.into_inner());
            if found.is_empty() { Vec::new() } else { origins::ended_runs(board, &found, &store) }
        };
        if !runs.is_empty() {
            origins::record_runs(&runs);
        }
        let helpers = {
            let found = self.helper_origins.lock().unwrap_or_else(|e| e.into_inner());
            if found.is_empty() { Vec::new() } else { origins::ended_helpers(board, &found, &store) }
        };
        if !helpers.is_empty() {
            origins::record_helpers(&helpers);
        }
    }

    /// Notes where sessions came from that starts from other sessions were waiting for, and
    /// finishes handing over ownership (todos, labels, pin, terminals, schedules) for any pending
    /// cross-provider move whose target session just appeared.
    fn link_origins(&mut self, board: &Board) -> bool {
        let now_inst = Instant::now();
        let mut flushed = false;
        if origins::has_unpersisted() {
            let outcome = origins::flush_unpersisted_paced(now_inst);
            if outcome.changed {
                flushed = true;
                crate::outbox::reconcile_moves();
            }
        }
        let mut store = origins::current();
        let mut reconciled_launching = false;
        if !board.loading && store.has_launching_moves() {
            reconciled_launching = origins::reconcile_launching_moves(board, now_ms());
            if reconciled_launching {
                crate::outbox::reconcile_moves();
                store = origins::current();
            }
        }
        if !self.seen.archive_ops.is_empty() {
            self.drain_archive_ops(now_inst);
        }
        if store.pending.is_empty() && !store.has_pending_handovers() {
            return flushed || reconciled_launching;
        }
        let lanes = todos::LaneIndex::of(&board.lanes);
        let (changed, handovers) = origins::resolve_pending_handovers(&origins::candidates(board, &store.pending), &lanes, now_ms());
        self.drain_pending_handovers(board, &lanes, &handovers, now_inst);
        flushed || reconciled_launching || changed
    }

    pub(super) fn compose(&self) -> Board {
        self.compose_with_occupancy().0
    }

    pub(super) fn compose_with_occupancy(&self) -> (Board, std::collections::BTreeMap<String, usize>) {
        self.compose_with_occupancy_wakes(&mut crate::acp::OverlayWakes::default())
    }

    /// Everything here waits on nothing that could take long: a change to any session waits on
    /// this thread to reach the windows. What's asked of a process is asked in a way that doesn't
    /// wait for it (`procs::parent_and_name`, `procs::your_tty`), what a program would have to be
    /// run for is as it was last read, and a lock another thread holds as it starts one isn't
    /// waited for (side.rs `live_glances`). Each part says what it is (`perf::doing`), for the
    /// log to name one that waits all the same.
    fn compose_with_occupancy_wakes(&self, wakes: &mut crate::acp::OverlayWakes) -> (Board, std::collections::BTreeMap<String, usize>) {
        let now = now_ms();
        perf::doing("apps and editors");
        let apps = AppNames {
            session_target: self.cfg.apps.session_target.as_ref().map(|target| target.shown()),
            terminal: launch::terminal_name(&self.cfg.apps.terminal),
            terminal_id: self.cfg.apps.terminal.clone(),
            editor: editors::name(&self.cfg.apps.editor),
            editor_id: self.cfg.apps.editor.clone(),
            editors: editors::installed(),
            diff_editor: editors::diff_editor(&self.cfg.apps.editor),
            new_terminal: self.cfg.apps.new_terminal,
            run_in: self.cfg.apps.run_in,
        };
        let order: Vec<String> = self.cfg.projects.iter().map(|p| p.name.clone()).collect();
        perf::doing("notices");
        let notices = self.notices();
        perf::doing("usage");
        let usage = self.compose_usage(now);
        perf::doing("PRs' links");
        let pr_links = self.pr_links();
        perf::doing("team files");
        let repo_settings = self.team_files.settings(&self.cfg.repos);
        perf::doing("side conversations");
        let mut sides = crate::side::glances();
        perf::doing("listenings");
        // This Mac's listenings, then the ones of sessions on other Macs that hear with this Mac's
        // ear (farear.rs).
        let mut listenings = crate::listen::glances();
        listenings.extend(crate::farear::glances());
        perf::doing("worktrees' heads");
        let merged = self.github.merged_heads();
        let at_merged: HashSet<PathBuf> = self.heads_now().into_iter().filter(|(_, head)| merged.contains(head)).map(|(path, _)| path).collect();
        perf::doing("sessions left off the board");
        let unlisted_live = self.live_unlisted(now);
        let unlisted_running = board::unlisted_running_by_lane(&self.seeds, &unlisted_live);
        perf::doing("machines");
        let load = self.load.now();
        let machines = self.machines.with_my_load(load.as_ref().map(|l| l.level));
        let seeds = self.seeds_now();
        let sessions = self.sessions_with_wakes(now, &usage, &sides, &listenings, wakes);
        perf::doing("the board's rules");
        let mut board = board::compose_with_occupancy(board::Inputs {
            now,
            apps: &apps,
            seeds: &seeds,
            sessions,
            git: &self.git.info,
            prs: self.github.prs(),
            requested: self.github.requested(),
            made: self.github.made(),
            project_order: &order,
            notices,
            loading: self.loading,
            github_at: self.github.at(),
            visitors: &self.visitors.by_lane,
            pinned: &self.seen.pinned,
            github_login: self.github.login(),
            pr_links: &pr_links,
            previews: &self.previews,
            reusable: &self.reusable,
            review_snoozes: &self.seen.review_snoozes,
            auto_reviews: &crate::autoreview::OverBoard::new(&self.reviews, &self.cfg.reviews, &repo_settings),
            machines: &machines,
            session_settings: &self.cfg.sessions,
            at_merged: &at_merged,
            working_elsewhere: &self.working_elsewhere,
            repo_names: self.github.repo_names(),
        }, &crate::harness::board_hooks(), &unlisted_live);
        perf::doing("starts under way");
        // Starts whose sessions aren't here yet: a line under the session that asked for each, and
        // a notice for one in a terminal that never made its session, with what its tab shows.
        let word_of = |account: &str| self.harness_word(account);
        let waiting = origins::waiting_for(&board, now);
        let stuck = origins::stuck_notices(&waiting, &board, word_of, |at| self.screens.screen(at).map(String::from), now);
        board.notices.extend(stuck);
        board.starting = crate::starting::by_session(&waiting, &board, &self.screens, word_of, now);
        board.usage = usage;
        let signed_out = board::signed_out_notices(&board);
        board.notices.extend(signed_out);
        perf::doing("command lines");
        board.notices.extend(crate::start::cli_unavailable_notices(&self.cfg.accounts, &crate::util::home()));
        board.notices.extend(crate::autoreview::failure_streak_notices(&self.reviews, &self.cfg.accounts, now));
        perf::doing("schedules' notices");
        // What waited a day for a schedule's or a bot's session and was dropped, or failed to run.
        let all_schedules = crate::bots::with_bots(self.schedules.clone(), &self.bots);
        board.notices.extend(crate::schedules::dropped_notices(&all_schedules, &self.schedule_runs, now));
        board.notices.extend(crate::schedules::failed_run_notices(&all_schedules, &self.schedule_runs, now));
        // Schedules this version can't read, which don't run.
        board.notices.extend(crate::schedules::unread::notice(&self.schedules));
        perf::doing("dashboards");
        if self.cfg.experimental.dashboards {
            board.notices.extend(crate::dashboards::stale_notices(now, &self.bots));
        }
        perf::doing("accounts' settings");
        board.training = training::compose_all(&self.training.list(&self.cfg.accounts), &self.local_privacy.list(&self.cfg.accounts), &self.cfg);
        board.resets = crate::expiring::said(self.resets.list(&self.cfg.accounts), self.cfg.limits.use_expiring_resets);
        if self.cfg.updates.check {
            board.cli_versions = self.cli_versions.list(&self.cfg.accounts);
        }
        board.sign_ins = self.sign_ins.list(&self.cfg);
        usage::with_sign_ins(&mut board.usage, &board.sign_ins);
        board.mcp = self.mcp.list(&self.cfg.accounts);
        board.account_defaults = self.account_defaults.list(&self.cfg.accounts);
        for s in board.lanes.iter().flat_map(|l| &l.sessions) {
            if let Some(of) = sides.get_mut(&s.key) {
                board::settle_sides(s, of, self.seen.seen_at(&s.key));
            }
        }
        perf::doing("Codealong's terminals");
        board.sides = sides;
        adopt_terminals(&board.lanes, |pid| crate::procs::your_tty(pid).map(|t| t.to_string_lossy().into_owned()));
        board.terminals = crate::terminals::glances();
        board.listenings = listenings;
        perf::doing("meetings");
        board.meeting = crate::meetings::offered();
        board.meeting_soon = crate::meetings::soon();
        board.load = load;
        board.github_polled = self.github.polled();
        board.github_prs_loading = self.loading || (!self.github.ended_once() && self.seeds.iter().any(|s| s.repo_slug.is_some()));
        board.github_current = self.github.current();
        board.when_limited = self.cfg.limits.when_hit;
        board.nudge_about = self.cfg.pull_requests.nudge_about;
        board.merged_here = self.merged_here.iter().filter(|(_, at)| now - **at < 15 * 60_000).map(|(k, _)| k.clone()).collect();
        perf::doing("sessions stopped on their PRs");
        board.pr_stopped = crate::nudges::stopped_primaries(&board, &self.running_elsewhere, self.cfg.sessions.resume_for_pr_news, now, |s| crate::send::reaches_stopped(&self.cfg, s));
        perf::doing("settings and team files");
        board.reviews = self.cfg.reviews.clone();
        board.repos = self.cfg.repos.clone();
        board.repo_settings = repo_settings;
        self.deploys.apply(&mut board.prs);
        for pr in &mut board.prs {
            pr.review_first = board.repo_settings.pull_requests(&self.cfg.pull_requests, pr).reviews_first;
        }
        board.team_files = self.team_files.files();
        let teams = crate::sharing::network::requests::open();
        for f in &mut board.team_files {
            let Some(team) = &f.settings else { continue };
            let mine = board.repo_settings.mine_of(&f.repo);
            let reviews = config::reviews_for(&self.cfg.reviews, Some(team), mine);
            let prs = config::pull_requests_for(&self.cfg.pull_requests, Some(team), mine);
            f.offers = config::suggestions_left(&team.suggests, &reviews, &prs);
            f.offers_asking = team.suggests_asking && teams.asking_off.contains(&f.repo.to_lowercase());
        }

        board.pinned_worktrees = self.seen.pinned_worktrees.clone();
        board.pinned_prs = self.seen.pinned_prs.clone();
        board.theme = self.cfg.appearance.theme;
        board.zoom = self.cfg.appearance.zoom;
        board.glass = self.cfg.appearance.glass;
        board.show_keys = self.cfg.appearance.show_keys;
        board.show_started = self.cfg.sessions.show_started;
        board.tools = self.cfg.appearance.tools;
        board.quick_shortcut = self.cfg.shortcuts.quick_panel.clone();
        board.chat_shortcut = self.cfg.shortcuts.chat.clone();
        board.waiting_shortcut = self.cfg.shortcuts.waiting.clone();
        board.improve_shortcut = self.cfg.shortcuts.improve.clone();
        board.main_window_shortcut = self.cfg.shortcuts.main_window.clone();
        let in_use = self.cfg.shortcuts_in_use();
        board.talk_shortcut = in_use.talk;
        board.talk_orchestrator_shortcut = in_use.talk_orchestrator;
        board.listen_shortcut = in_use.listen;
        perf::doing("Codealong's own worktrees");
        // Codealong's own source's worktrees, and where a session that improves it goes.
        let sources: HashSet<PathBuf> = self.codealong_sources.iter().map(|(root, _)| root.clone()).collect();
        crate::improve_model::mark(&mut board.lanes, &self.git.lane_checkout, &sources);
        board.improve = crate::improve_model::Improve { installed: crate::build_info::is_release_build(), ..crate::improve_model::target(&board.lanes, &self.codealong_sources) };
        board.decisions = self.cfg.decisions.clone();
        board.experimental = self.cfg.experimental.clone();
        board.queue = self.cfg.queue.settled();
        // While `[queue]` leaves reviews or merges out, PRs of that kind are no cause for the
        // mark's color, as they're none for the bar's pills or the notch's count.
        let (reviews_on, merges_on) = (board.queue.waits("reviews"), board.queue.waits("merges"));
        if !reviews_on || !merges_on {
            board.logo_status = board::logo_status_with(&board.lanes, &board.prs, reviews_on, merges_on);
        }
        board.devices = self.cfg.devices.clone();
        board.project_rules = self.cfg.projects.clone();
        perf::doing("projects' icons");
        let project_owners = crate::orgavatars::project_owners(&self.cfg.projects, &self.seeds, |slug| self.github.renamed(slug).map(String::as_str));
        for p in &mut board.projects {
            use crate::model::ProjectIcon;
            let cfg_project = self.cfg.projects.iter().find(|cfg| cfg.name == p.name);
            let chosen = cfg_project.and_then(|cfg| cfg.icon.as_ref());
            p.icon = chosen.filter(|icon| icon.files().all(crate::attachments::valid_image)).cloned().map(ProjectIcon::Picture).or_else(|| {
                let owner = project_owners.get(&p.name)?;
                Some(ProjectIcon::Avatar(self.org_avatars.icon_for(owner)?.to_owned()))
            });
            p.default_bot = cfg_project
                .and_then(|cfg| cfg.default_bot.as_deref())
                .map(str::trim)
                .map(|id| id.strip_prefix(crate::bots::PREFIX).unwrap_or(id))
                .filter(|id| !id.is_empty())
                .map(str::to_string);
        }
        for lane in &mut board.lanes {
            lane.repo_slug_now = lane.repo_slug.as_deref().and_then(|slug| self.github.renamed(slug).cloned());
        }
        board.perf_log = perf::enabled();
        perf::doing("todos");
        board.todos = todos::awake_at(self.todos.todos.clone(), now);
        board.today = crate::util::day_key(crate::util::today_local());
        board.todo_clock = todos::todo_clock(&self.todos.todos, now);
        board.todos_unreadable = self.todos_unreadable;
        board.labels = self.todos.labels.clone();
        // Once the board has the PRs and the todos a session's work is known by.
        board::settle_finished_with(&mut board.lanes, &board.prs, &board.todos, &crate::harness::board_hooks());
        if self.cfg.decisions.todos {
            board.todo_hints = self.jev_todos.hints(&board, &self.todos.todos);
        }
        board.machines = std::sync::Arc::new(machines);
        perf::doing("bots");
        // Before the schedules, whose words say the bot each wakes by its name.
        board.bots = crate::bots::items(&self.bots, &self.schedules, &self.schedule_runs, &board, &self.cfg, now, &crate::schedules::rule::Local);
        board.bots.iter_mut().for_each(|i| i.face = self.emblems.of_bot(&i.bot));
        board.bots.iter_mut().for_each(|i| i.asks = self.bot_asks.get(&i.bot.id).cloned().unwrap_or_default());
        board.bots.iter_mut().for_each(|i| i.wrote = self.bot_wrote.get(&i.bot.id).copied());
        perf::doing("bots moved between machines");
        crate::bots::home::carried(&crate::config::support_dir(), &mut board.bots);
        board.bots.iter_mut().for_each(|i| i.attached = self.seen.attached_to_bot(&i.bot.id));
        perf::doing("who has each PR");
        // Once the bots have what you put under them, and the PRs their primary sessions.
        board.pr_bots = crate::bots::owner::of_prs(&board, &crate::bots::handover::kept().hand_overs);
        board::who_asks(&mut board.prs, &crate::pranswers::kept());
        perf::doing("dashboards");
        // The dashboards each keeps, a click from its settings, while there are dashboards.
        if self.cfg.experimental.dashboards {
            let mut kept = crate::dashboards::kept_by_bots(now);
            board.bots.iter_mut().for_each(|i| i.dashboards = kept.remove(&i.bot.id).unwrap_or_default());
        }
        perf::doing("schedules");
        board.schedules = crate::schedules::items(&self.schedules, &self.schedule_runs, &board, &self.cfg, now, &crate::schedules::rule::Local);
        board.notices.extend(crate::schedules::failing_notices(&board.schedules, now, &crate::schedules::rule::Local));
        board.notices.extend(crate::schedules::asks::notices(&board.schedules));
        apply_schedule_emblems(&mut board, &self.cfg, &self.emblems, &self.schedule_runs, &crate::origins::current());
        crate::schedules::orchestrate::mark(&mut board.lanes, &board.schedules, &board.bots);
        crate::bots::mark_status(&mut board.lanes, &board.bots);
        board.shared_schedules = crate::schedules::machines::outgoing(&self.schedules, &self.schedule_runs, &board, &self.cfg, &crate::schedules::rule::Local);
        board.shared_schedules.list.iter_mut().for_each(|x| {
            if self.schedules.schedules.iter().any(|s| s.id == x.id && matches!(s.run.to, crate::schedules::To::New | crate::schedules::To::Thread)) {
                x.emblem = self.emblems.shared(&x.id);
            }
        });
        board.schedules_problem = self.schedules_problem.clone();
        board.unread_schedules = self.schedules.unread.iter().map(crate::schedules::unread::Unread::shown).collect();
        perf::doing("the todo queue");
        // Once the board has its worktrees, its todos, the day and `[queue]`.
        board.todo_queue = crate::barfeed::todo_queue(&board);
        (board, unlisted_running)
    }

    /// The usage of each account that isn't turned off: one turned off has no place in the bar.
    fn compose_usage(&self, now: i64) -> Vec<Usage> {
        self.cfg
            .accounts
            .iter()
            .filter(|a| !a.disabled)
            .map(|a| {
                let adapter = harness::of(a);
                if let Some(why) = adapter.and_then(|h| h.no_limits(a)) {
                    return usage::none(a, why);
                }
                // What comes with the sessions read anyway, else the last background read.
                let read = adapter.and_then(|h| self.readers.iter().find(|r| r.harness() == h.harness())).and_then(|r| r.usage(a, now));
                read.unwrap_or_else(|| self.usage.get(&a.name).cloned().unwrap_or_else(|| usage::loading(a)))
            })
            .collect()
    }

    pub(super) fn publish(&mut self) {
        let t = Instant::now();
        let timed = perf::enabled().then(|| perf::Timed::begin("compose"));
        perf::doing("files that don't parse");
        self.store_warnings = crate::store::problems(&config::support_dir());
        let mut wakes = crate::acp::OverlayWakes::default();
        let (mut board, mut unlisted_running) = self.compose_with_occupancy_wakes(&mut wakes);
        // Rare, so the board is composed again rather than patched. Before the todos' starts take
        // their sessions, so that a helper whose start an app made is known for one and isn't
        // taken (`todos::SessionRef::helper`).
        perf::doing("starts linked to their sessions");
        if self.link_origins(&board) {
            (board, unlisted_running) = self.compose_with_occupancy_wakes(&mut wakes);
        }
        perf::doing("todos linked to their sessions");
        if self.link_pending(&board) {
            board.todos = todos::awake_at(self.todos.todos.clone(), board.generated_at);
            board.todo_queue = crate::barfeed::todo_queue(&board);
        }
        perf::doing("origins kept");
        self.keep_run_origins(&board);
        // Where each session came from, for the ledger to keep (began.rs).
        if self.cfg.experimental.analytics && crate::began::due() {
            crate::began::note(crate::began::noted_on(&board, &crate::schedules::own_sessions(&self.schedules, &self.schedule_runs, &board)));
        }
        // The board already leaves them out.
        perf::doing("spent marks");
        self.forget_stale_suggestions(&board);
        self.forget_stale_tags(&board);
        self.forget_spent_agent_seen(&board);
        self.reconcile_done_after(&board);
        self.forget_spent_aside(&board);
        self.wake_called_back(&board);
        // Rare too: urgent work that's finished or whose word has lapsed, and a page you answered.
        if self.end_raises(&board) {
            (board, unlisted_running) = self.compose_with_occupancy_wakes(&mut wakes);
        }
        // Rare too: a session or PR snoozed until an event (room back, CI finished, PR activity,
        // turn ended) whose event has happened.
        if self.wake_events(&board) {
            (board, unlisted_running) = self.compose_with_occupancy_wakes(&mut wakes);
        }
        // A turn that just ended, whose reply Jev was just asked to read, waits for it with what's
        // working (`insights::ReadHolds`), rather than showing as Your turn first.
        perf::doing("decision models asked");
        if self.jev_look(&board) {
            (board, unlisted_running) = self.compose_with_occupancy_wakes(&mut wakes);
        }
        // Rare too: a schedule's emblem coming, or a session of it showing.
        perf::doing("emblems asked for");
        if self.look_emblems(&board) {
            (board, unlisted_running) = self.compose_with_occupancy_wakes(&mut wakes);
        }
        let composed = t.elapsed();
        if let Some(line) = timed.and_then(perf::Timed::over) {
            perf::log(&line);
        }
        self.dirty = false;
        self.git.dirty = false;
        let since_last = self.last_publish.map(|t| t.elapsed());
        self.last_publish = Some(Instant::now());
        // Keep archived sessions off the live Board and serve them on demand via `archived_sessions`.
        // Compute the new archive index without installing it yet so `board` and `archived` swap
        // atomically under one write lock below.
        let mut archived = crate::archived::ArchivedIndex::extract(&mut board);
        archived.set_unlisted_running(unlisted_running);
        let archived_hash = archived.hash();
        let archived_changed = archived_hash != self.last_archived_hash;
        if archived_changed {
            self.last_archived_hash = archived_hash;
            self.archived_rev += 1;
        }
        let unlisted_changed = self.published.read().map(|p| p.archived.unlisted_running() != archived.unlisted_running()).unwrap_or(true);
        let next_archived = (archived_changed || unlisted_changed).then(|| Arc::new(archived));
        board.archived_rev = self.archived_rev;
        let unreached_ready = crate::autoreview::unreached_ready(&self.reviews, board.github_at);
        let hash = board_hash_with(&mut board, self.github.confirmed(), &unreached_ready);
        let hashed = t.elapsed() - composed;
        let asked_by = std::mem::take(&mut self.asked_by);
        let done_after_changed = self.published.read().map(|p| *p.done_after != self.seen.done_after).unwrap_or(true);
        let next_done_after = done_after_changed.then(|| Arc::new(self.seen.done_after.clone()));
        if hash == self.last_hash {
            if next_archived.is_some() || next_done_after.is_some() {
                self.swap_published(None, next_archived, next_done_after);
            }
            if perf::enabled() {
                let by = if asked_by.is_empty() { "something unnamed".to_string() } else { asked_by.into_iter().collect::<Vec<_>>().join(", ") };
                perf::log(&format!("publish skipped, nothing changed: compose {} ms, hash {} ms; asked for by {by}", composed.as_millis(), hashed.as_millis()));
            }
            return;
        }
        self.last_hash = hash;
        // Numbered after the hash, which leaves the number out: what the windows are sent of it
        // says which board it changes (windowfeed.rs).
        self.rev += 1;
        board.rev = self.rev;
        // An account that just signed in may have cached failed pre-sign-in readings in the
        // hourly polls (Codex's resets read also carries its live usage before its first turn).
        let (signed_in_now, notice_events) = self
            .published
            .read()
            .map(|prev| {
                (
                    newly_signed_in(&prev.board.usage, &board.usage),
                    trouble::notice_events(&prev.board.notices, &board.notices),
                )
            })
            .unwrap_or_else(|_| (Vec::new(), trouble::notice_events(&[], &board.notices)));
        // The board `get_board` reads is this one before any window hears of it: a window that
        // reads the board as this push comes gets this board or a later one, never the one
        // before it, which nothing would correct while the board stays the same. Swap `board`,
        // `archived`, and `done_after` atomically under one write lock and release it before
        // invoking `emit` so concurrent readers never see torn state and slow listeners/peers
        // never hold a lock on the slot.
        let board = Arc::new(board);
        self.swap_published(Some(Arc::clone(&board)), next_archived, next_done_after);
        trouble::write_notice_events(&notice_events);
        {
            let t = Instant::now();
            (self.emit)(&board);
            // Flush deferred ACP idle wakes after `emit` so `AutoreviewAutomation::on_board`
            // evicts stale queued reviews for this board before parked dispatch workers wake.
            wakes.flush();
            let emitted = t.elapsed();
            // A whole pass: read, composed and out (`run_guarded`).
            self.passed = true;
            if perf::enabled() {
                let line = self.perf.publish_line(&board, composed, hashed, emitted, since_last, self.git.queue.running());
                perf::log(&line);
            }
        }
        if !signed_in_now.is_empty() {
            for name in &signed_in_now {
                self.training.reread(name);
                self.local_privacy.reread(name);
                self.resets.reread(name);
                self.mcp.reread(name);
                self.account_defaults.reread(name);
            }
            self.read_training();
            self.read_local_privacy();
            self.read_resets();
            self.read_mcp();
            self.read_account_defaults();
        }
    }
}

/// Accounts whose usage just moved from `needs_sign_in` to signed in (and not still loading).
fn newly_signed_in(prev: &[Usage], next: &[Usage]) -> Vec<String> {
    next.iter()
        .filter(|u| !u.needs_sign_in && !u.loading && prev.iter().any(|p| p.account == u.account && p.needs_sign_in))
        .map(|u| u.account.clone())
        .collect()
}

/// A hash of everything the UI shows except timestamps whose advance alone changes nothing
/// (`generated_at`, and `github_at`/`github_current` once already present), so identical boards
/// aren't resent. The board is hashed as it's written out, with those timestamps set aside
/// meanwhile: it's some 2 MB, and neither a copy of it nor its text is made for this.
#[cfg(test)]
pub(crate) fn board_hash(board: &mut Board) -> u64 {
    board_hash_with(board, 0, &[])
}

pub(crate) fn board_hash_with(board: &mut Board, github_confirmed: u64, unreached_ready: &[String]) -> u64 {
    use std::hash::Hasher;
    struct Hashed(std::collections::hash_map::DefaultHasher);
    impl std::io::Write for Hashed {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.write(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    // Buffered, so the hasher is handed a few kilobytes at a time, not each comma and quote.
    let mut out = std::io::BufWriter::new(Hashed(std::collections::hash_map::DefaultHasher::new()));
    // Neither what's read of the repos' team files, which limits have lifted long enough to be
    // carried on, nor which PRs' unsaid fixes have settled long enough to ask their reviewer about
    // is sent, but what acts on the board waits on them; the last two come with time alone, which
    // the heartbeat's board then goes out for. Nor what this machine's reviews of each PR come to,
    // which goes to your other machines in its feed (peerfeed.rs).
    let lifted = crate::reconnect::lifted(board, board.generated_at);
    let cut_turns = crate::reconnect::cut_turns(board);
    let settled: Vec<String> = crate::board::unsaid::settled(board, board.generated_at).into_iter().map(String::from).collect();
    let shared: Vec<&codealong_peer::pr::SharedReview> = board.prs.iter().map(|p| &p.shared_review).collect();
    let at = std::mem::take(&mut board.generated_at);
    let github_at = board.github_at.take();
    let github_current = std::mem::take(&mut board.github_current);
    let current_ready: Vec<(&str, bool)> = github_current.iter().map(|(k, v)| (k.as_str(), v.is_some())).collect();
    let written = serde_json::to_writer(&mut out, &*board).and_then(|()| {
        serde_json::to_writer(
            &mut out,
            &(
                board.repo_settings.readiness(),
                lifted,
                cut_turns,
                settled,
                shared,
                board.github_prs_loading,
                github_at.is_some(),
                current_ready,
                github_confirmed,
                unreached_ready,
            ),
        )
    });
    board.generated_at = at;
    board.github_at = github_at;
    board.github_current = github_current;
    // A board that can't be written out hashes as nothing at all, as it did.
    match (written, out.into_inner()) {
        (Ok(()), Ok(hashed)) => hashed.0.finish(),
        _ => std::collections::hash_map::DefaultHasher::new().finish(),
    }
}

/// A terminal of Codealong's that a live session's own process runs in is that session's
/// (launch/codealong.rs): one opened to start or resume a session belongs to none until its
/// process turns up on the board, found by the terminal device it has (`tty_of`), and one a
/// session lives in goes to whichever session runs there now, as a new conversation in the same
/// process (`/clear`, `/resume` in Claude Code) is a new session. A terminal beside a session (its
/// drawer's) stays that session's, whatever you run in it. Asked only while there's such a
/// terminal, so most boards cost nothing.
fn adopt_terminals(lanes: &[crate::model::Lane], tty_of: impl Fn(u32) -> Option<String>) {
    let open: Vec<crate::terminals::Glance> = crate::terminals::list().into_iter().filter(|g| g.running && (g.session.is_empty() || g.hosts) && !g.tty.is_empty()).collect();
    if open.is_empty() {
        return;
    }
    for s in lanes.iter().flat_map(|l| &l.sessions).filter(|s| s.live && !s.archived) {
        let Some(tty) = s.pid.and_then(&tty_of) else { continue };
        if let Some(g) = open.iter().find(|g| g.tty == tty && g.session != s.key) {
            crate::terminals::adopt(&g.id, &s.key);
        }
    }
}

/// Fills in each schedule's emblem by what it actually wakes (SchedulesView.tsx, SchedulePanel.tsx):
/// - `To::New` / `To::Thread`: the schedule's own emblem, which its sessions inherit.
/// - `To::Bot`: the face of the bot it wakes, never a stale schedule emblem from before it woke a bot.
/// - `To::Session`: the emblem of the session it sends to (followed where it moved or handed over,
///   including archived sessions before `ArchivedIndex::extract`, else its replacement `thread`).
/// - `To::Command`: none (no agent session; the UI shows a terminal icon).
fn apply_schedule_emblems(board: &mut Board, cfg: &Config, emblems: &crate::emblems::Store, runs: &crate::schedules::Runs, origins: &crate::origins::Store) {
    let moves = board.schedules.iter().any(|i| i.schedule.run.to == crate::schedules::To::Session).then(|| origins.move_index());
    let resolved: Vec<Option<crate::model::Emblem>> = board
        .schedules
        .iter()
        .map(|i| match i.schedule.run.to {
            crate::schedules::To::New | crate::schedules::To::Thread => {
                emblems.of_schedule(&i.schedule.id, crate::boundary::effective_emblem_kind_for_target(cfg, &i.schedule.run.account))
            }
            crate::schedules::To::Bot => board.bots.iter().find(|b| b.bot.id == i.schedule.run.bot).and_then(|b| b.face.clone()),
            crate::schedules::To::Session => {
                let track = runs.of.get(&i.schedule.id);
                let key = moves
                    .as_ref()
                    .and_then(|m| crate::schedules::runner::target_in_index(board, &crate::archived::ArchivedIndex::default(), &i.schedule, track, m))
                    .or_else(|| i.thread.clone());
                key.and_then(|k| board.session(&k)).and_then(|(_, s)| s.emblem.clone())
            }
            crate::schedules::To::Command => None,
        })
        .collect();
    for (item, emblem) in board.schedules.iter_mut().zip(resolved) {
        item.emblem = emblem;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn worktrees_carry_what_github_calls_a_renamed_repo_now() {
        use super::*;

        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let seed = |path: &str, slug: &str| LaneSeed { repo_slug: Some(slug.into()), origin: Origin::Main, ..folder_seed(PathBuf::from(path), "P", "repo", false) };
        engine.seeds = vec![seed("/x/spark", "SparkHQ/spark"), seed("/x/spur", "spurhq/spur")];
        engine.on_github(ghpoll::Event::RepoNames(vec![("sparkhq/spark".into(), Some("sprucehq/spark".into())), ("spurhq/spur".into(), Some("spurhq/spur".into()))]));
        assert!(engine.dirty, "a rename changes the board");
        let board = engine.compose();
        let now = |path: &str| board.lanes.iter().find(|l| l.path == path).map(|l| l.repo_slug_now.clone());
        assert_eq!(now("/x/spark"), Some(Some("sprucehq/spark".to_string())));
        assert_eq!(now("/x/spur"), Some(None), "a repo that kept its name says nothing more");

        engine.dirty = false;
        engine.on_github(ghpoll::Event::RepoNames(vec![("spurhq/spur".into(), Some("spurhq/spur".into()))]));
        assert!(!engine.dirty, "a repo that kept its name changes nothing");
    }

    #[test]
    fn boards_that_differ_only_in_their_time_hash_alike() {
        use super::*;
        let board = |at: i64, loading: bool| Board { generated_at: at, loading, quick_shortcut: "Alt+Cmd+/".into(), ..Board::default() };
        let (mut first, mut later, mut other) = (board(1_000, false), board(2_000, false), board(1_000, true));
        assert_eq!(board_hash(&mut first), board_hash(&mut later));
        assert_ne!(board_hash(&mut first), board_hash(&mut other), "a real difference");
        later.notices.push(Notice { key: "github".into(), title: "GitHub didn't answer".into(), text: "GitHub: couldn't load PRs".into(), ..Default::default() });
        assert_ne!(board_hash(&mut first), board_hash(&mut later));
        // The board goes out with the time it was made, and hashes the same each time.
        assert_eq!((first.generated_at, later.generated_at), (1_000, 2_000));
        assert_eq!(board_hash(&mut first), board_hash(&mut first.clone()));
    }

    /// A repo's team file read without a file changes nothing the windows get, but a review that
    /// waited on it goes on only once the board with it is published (autoreview.rs reads the
    /// published board), so it counts as a change.
    #[test]
    fn a_team_file_read_without_a_file_is_a_change_to_publish() {
        use super::*;
        let mut before = Board { repo_settings: crate::teamfile::RepoSettings { unread: true, ..Default::default() }, ..Board::default() };
        let mut started = Board { repo_settings: crate::teamfile::RepoSettings { here: ["o/r".to_string()].into(), ..Default::default() }, ..Board::default() };
        let mut read = started.clone();
        read.repo_settings.read.insert(("o/r".into(), "main".into()));
        assert_ne!(board_hash(&mut before), board_hash(&mut started), "the first read was asked for");
        assert_ne!(board_hash(&mut started), board_hash(&mut read), "a branch was read");
        assert_eq!(board_hash(&mut read), board_hash(&mut read.clone()));
    }

    /// A limit that has lifted long enough to be carried on changes nothing the windows get, and
    /// comes with time alone, but a board saying so has to go out for reconnect.rs to hear it.
    #[test]
    fn a_limit_lifted_long_enough_to_carry_on_is_a_change_to_publish() {
        use super::*;
        let limit = SessionLimit { at: 1_000, resets_at: Some(10_000), continues: true, ..SessionLimit::default() };
        let session = Session { live: true, status: Status::Error, limit: Some(limit), ..crate::fixtures::session("claude:claude:a") };
        let board = |at: i64| Board { generated_at: at, lanes: vec![crate::fixtures::lane("/work", vec![session.clone()])], ..Board::default() };
        let (mut before, mut lifted) = (board(10_001), board(10_001 + 60 * 60_000));
        let mut later = board(10_002 + 60 * 60_000);
        assert_ne!(board_hash(&mut before), board_hash(&mut lifted));
        assert_eq!(board_hash(&mut lifted), board_hash(&mut later), "only once");
    }

    /// A terminal opened to start a session becomes that session's own once its process runs
    /// there, found by the device; a session elsewhere takes none.
    #[test]
    #[cfg_attr(windows, ignore = "Codealong's own terminals aren't on Windows yet")]
    fn a_session_running_in_a_terminal_of_codealongs_makes_it_its_own() {
        use super::*;
        use crate::terminals;
        let g = terminals::open(terminals::Open { folder: std::env::temp_dir(), command: Some("sleep 5".into()), size: Some(terminals::DEFAULT_SIZE), ..Default::default() }).unwrap();
        let here = crate::model::Session { live: true, pid: Some(4242), ..crate::fixtures::session("test:adopts:here") };
        let elsewhere = crate::model::Session { live: true, pid: Some(4343), ..crate::fixtures::session("test:adopts:elsewhere") };
        let lanes = vec![crate::fixtures::lane("/r", vec![elsewhere, here])];
        let tty = g.tty.clone();
        adopt_terminals(&lanes, |pid| match pid {
            4242 => Some(tty.clone()),
            _ => Some("/dev/ttys999".into()),
        });
        let found = terminals::glances().get("test:adopts:here").cloned().unwrap_or_default();
        assert!(found.iter().any(|t| t.id == g.id && t.hosts), "{found:?}");
        assert!(terminals::glances().get("test:adopts:elsewhere").is_none());
        // A new conversation in the same process (`/clear`): the terminal goes with it.
        let next = crate::model::Session { live: true, pid: Some(4242), ..crate::fixtures::session("test:adopts:next") };
        let tty = g.tty.clone();
        adopt_terminals(&[crate::fixtures::lane("/r", vec![next])], |pid| (pid == 4242).then(|| tty.clone()));
        assert!(terminals::glances().get("test:adopts:next").is_some_and(|l| l.iter().any(|t| t.id == g.id && t.hosts)));
        assert!(terminals::glances().get("test:adopts:here").is_none());
        terminals::close(&g.id).unwrap();
    }

    #[test]
    fn detects_accounts_that_just_signed_in() {
        use super::*;
        let u = |account: &str, needs_sign_in: bool, loading: bool| Usage { account: account.into(), harness: Harness::Codex, plan: None, meters: Vec::new(), as_of: None, error: None, needs_sign_in, loading, no_limits: false, preferred: false, rate_limited: false, extra_usable: None, signed_in_as: None };
        let prev = vec![u("codex", false, false), u("codex2", true, false), u("claude2", true, false)];
        let next = vec![u("codex", false, false), u("codex2", false, false), u("claude2", false, true)];
        assert_eq!(newly_signed_in(&prev, &next), ["codex2"]);
        assert!(newly_signed_in(&next, &next).is_empty());
    }

    #[test]
    fn handle_board_shares_arc_and_read_does_not_hold_lock() {
        use super::*;
        let h = Handle::over(Board { rev: 7, ..Default::default() });
        let a = h.board();
        let b = h.board();
        assert!(Arc::ptr_eq(&a, &b), "Handle::board() returns a shared Arc without deep-cloning");
        h.read(|board| {
            assert_eq!(board.rev, 7);
            assert!(h.published.try_write().is_ok(), "Handle::read releases the RwLock before running its closure");
        });
    }

    #[test]
    fn publish_releases_board_lock_before_calling_emit() {
        use super::*;

        // `publish` calls `link_origins` (which reads/prunes `origins.json` under the support
        // folder), so run it in a subprocess with an isolated temporary home.
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-publish-lock-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["engine::publish::tests::publish_releases_board_lock_before_calling_emit", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("XDG_DATA_HOME")
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(home(), std::path::PathBuf::from(own), "never the real home folder");

        let (tx, _rx) = channel();
        let slot: Arc<RwLock<Published>> = Arc::default();
        let check = Arc::clone(&slot);
        let saw_unlocked = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = Arc::clone(&saw_unlocked);
        let mut engine = Engine::new(
            Box::new(move |b: &Arc<Board>| {
                assert_eq!(b.rev, 1);
                flag.store(check.try_write().is_ok(), std::sync::atomic::Ordering::SeqCst);
            }),
            tx,
            slot,
        );
        engine.publish();
        assert!(saw_unlocked.load(std::sync::atomic::Ordering::SeqCst), "publish must release the board RwLock before invoking emit");
        std::fs::write(home().join("ran"), "").unwrap();
    }

    #[test]
    fn publish_swaps_board_and_archived_atomically_and_invalidates_on_branch_change() {
        use super::*;
        use crate::fixtures::session;

        // Drive the real `Engine::publish` pipeline in an isolated temporary home so `link_origins`,
        // `ArchivedIndex::extract`, `archived_rev` invalidation, and atomic `Published` swaps are
        // exercised end-to-end.
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-publish-atomic-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["engine::publish::tests::publish_swaps_board_and_archived_atomically_and_invalidates_on_branch_change", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("XDG_DATA_HOME")
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(home(), std::path::PathBuf::from(own), "never the real home folder");

        let archived_flag = Arc::new(std::sync::atomic::AtomicBool::new(true));
        struct StubReader {
            cwd: String,
            archived: Arc<std::sync::atomic::AtomicBool>,
        }
        impl crate::harness::Reader for StubReader {
            fn harness(&self) -> Harness { Harness::Claude }
            fn scan(&mut self, _: &[config::AccountCfg], _: &crate::harness::Look) {}
            fn watch(&self, _: &config::AccountCfg) -> Vec<(PathBuf, bool)> { Vec::new() }
            fn owns(&self, _: &config::AccountCfg, _: &Path) -> bool { false }
            fn apply(&mut self, _: &config::AccountCfg, _: &[PathBuf], _: &crate::harness::Look) -> crate::harness::Applied {
                crate::harness::Applied::default()
            }
            fn sessions(&self, _: &config::AccountCfg, _: &crate::harness::Look) -> Vec<Session> {
                vec![Session {
                    account: "claude".into(),
                    cwd: self.cwd.clone(),
                    archived: self.archived.load(std::sync::atomic::Ordering::SeqCst),
                    title: "Old task".into(),
                    ..session("claude:claude:1")
                }]
            }
            fn cwds(&self) -> Vec<String> { vec![self.cwd.clone()] }
        }

        let work = home().join("north");
        std::fs::create_dir_all(&work).unwrap();
        let work_s = work.to_string_lossy().into_owned();

        let mut cfg = config::Config::default();
        cfg.accounts.push(config::AccountCfg {
            name: "claude".into(),
            harness: "claude".into(),
            home: home().join("claude").to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        });
        config::write(&cfg).unwrap();

        let (tx, _rx) = channel();
        let slot: Arc<RwLock<Published>> = Arc::default();
        let handle = Handle { tx: tx.clone(), published: Arc::clone(&slot), terminal_use: None, elsewhere: Arc::default(), in_memory: true };
        let emit_slot = Arc::clone(&slot);
        let emitted_log: Arc<std::sync::Mutex<Vec<(u64, u64, bool, bool)>>> = Arc::default();
        let log_ref = Arc::clone(&emitted_log);
        let mut engine = Engine::new(
            Box::new(move |emitted: &Arc<Board>| {
                let guard = emit_slot.try_read().expect("emit must not run under published write lock");
                let snap_b = Arc::clone(&guard.board);
                let snap_a = Arc::clone(&guard.archived);
                assert_eq!(snap_b.rev, emitted.rev, "snapshot board rev must match emitted board inside emit");
                assert_eq!(snap_b.archived_rev, emitted.archived_rev, "snapshot archived_rev must match emitted board inside emit");
                let in_live = snap_b.session("claude:claude:1").is_some();
                let in_arch = snap_a.contains("claude:claude:1");
                assert_ne!(in_live, in_arch, "transitioning session must appear in exactly one of board and archive inside emit");
                log_ref.lock().unwrap().push((emitted.rev, emitted.archived_rev, in_live, in_arch));
            }),
            tx,
            slot,
        );
        engine.cfg = cfg;
        engine.seeds = vec![board::LaneSeed {
            path: work.clone(),
            project: "Northwind".into(),
            repo: "north".into(),
            repo_slug: None,
            head_owners: Vec::new(),
            callsign: "north".into(),
            origin: crate::model::Origin::Main,
            branch: Some("feat/one".into()),
            head: None,
            default_branch: Some("main".into()),
            elsewhere: false,
            chats: false,
            starts_chats: false,
            exact: false,
        }];
        engine.readers = vec![Box::new(StubReader { cwd: work_s, archived: Arc::clone(&archived_flag) })];

        // 1. Initial publish extracts the archived session off `board` into `archived` and bumps `archived_rev`.
        engine.publish();
        let (b1, a1) = handle.snapshot();
        assert!(b1.session("claude:claude:1").is_none() && a1.contains("claude:claude:1"));
        assert_eq!(a1.get("claude:claude:1").unwrap().0.branch.as_deref(), Some("feat/one"));
        let rev1 = b1.archived_rev;
        assert!(rev1 >= 1);

        // 2. Branch-only change updates the archived lane metadata and bumps `archived_rev` via `Engine::publish`.
        engine.seeds[0].branch = Some("feat/two".into());
        engine.publish();
        let (b2, a2) = handle.snapshot();
        assert_eq!(a2.get("claude:claude:1").unwrap().0.branch.as_deref(), Some("feat/two"));
        assert!(b2.archived_rev > rev1, "branch change must bump archived_rev ({} -> {})", rev1, b2.archived_rev);

        // 3. Unarchiving swaps board and archived atomically via `Engine::publish`.
        archived_flag.store(false, std::sync::atomic::Ordering::SeqCst);
        engine.publish();
        let (b3, a3) = handle.snapshot();
        assert!(b3.session("claude:claude:1").is_some() && !a3.contains("claude:claude:1"));
        assert!(b3.archived_rev > b2.archived_rev);
        assert!(handle.find_session("claude:claude:1").is_some());

        let emissions = emitted_log.lock().unwrap().clone();
        assert_eq!(
            emissions.iter().map(|&(_, _, l, a)| (l, a)).collect::<Vec<_>>(),
            vec![(false, true), (false, true), (true, false)],
            "emit callback must observe atomic board/archive transitions: {emissions:?}"
        );

        std::fs::write(home().join("ran"), "").unwrap();
    }

    /// When a single board scan observes both an advanced PR head and a hosted session entering
    /// a passive background wait, `Engine::publish` defers waking the parked ACP queue until
    /// `emit` (where `AutoreviewAutomation::on_board` evicts stale reviews) returns, so the stale
    /// review never reaches the adapter while a fresh sibling review in the same queue still drains.
    #[test]
    fn publish_evicts_stale_queued_review_before_waking_parked_queue_and_drains_fresh_sibling() {
        use super::*;
        use std::sync::atomic::{AtomicBool, Ordering};

        // `Engine::publish` calls `link_origins` (which reads/writes under the support folder),
        // so run in a subprocess with an isolated temporary home like the adjacent publish tests.
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-publish-evict-wake-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["engine::publish::tests::publish_evicts_stale_queued_review_before_waking_parked_queue_and_drains_fresh_sibling", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("APPDATA", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("XDG_DATA_HOME")
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            let _ = std::fs::remove_dir_all(&home);
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(home(), std::path::PathBuf::from(own), "never the real home folder");

        let acct = "test-publish-evict-before-wake";
        let id = "s1";
        let key = format!("claude:{acct}:{id}");
        let dir = home().join("work");
        let work = dir.join("repo");
        std::fs::create_dir_all(&work).unwrap();
        let work_s = work.to_string_lossy().into_owned();
        let log = dir.join("prompt.log");

        let make_pr_item = |number: u64, title: &str| PrItem {
            key: format!("northwind/publish-wake#{number}"),
            repo_slug: "northwind/publish-wake".into(),
            repo: "publish-wake".into(),
            project: "Northwind".into(),
            number,
            title: title.into(),
            url: format!("https://github.com/northwind/publish-wake/pull/{number}"),
            state: PrState::Open,
            author: Some("gwen".into()),
            mine: true,
            review_requested: false,
            requested_by: None,
            requested_at: None,
            reviewers_asked: Vec::new(),
            team_asks: Vec::new(),
            asked: None,
            snoozed_until: None,
            snoozed_wake: None,
            nudge: true,
            nudge_by_default: false,
            watched: false,
            review_first: false,
            waits_to_merge: false,
            taken_over: false,
            primary: None,
            primary_by: None,
            head: format!("feat/{number}"),
            base: Some("main".into()),
            checks: Checks::default(),
            merge: Merge::Unknown,
            additions: 10,
            deletions: 2,
            changed_files: 1,
            created_at: 1_000,
            updated_at: 1_000,
            merged_at: None,
            closed_at: None,
            lanes: Vec::new(),
            sessions: Vec::new(),
            head_oid: None,
            authored_by: None,
            labels: Vec::new(),
            auto_review: None,
            last_review: None,
            stale_approval: None,
            turn: None,
            deploy: None,
            shared_review: Default::default(),
        };
        let pr_old = make_pr_item(739, "Stale PR");
        let pr_fresh = make_pr_item(740, "Fresh PR");
        let stale_msg = crate::send::by_codealong(&crate::autoreview::back_message(&pr_old, "77aa111", "Codex", "gwen", "[r1.md](files/a/r1.md)", 1));
        let fresh_msg = crate::send::by_codealong(&crate::autoreview::back_message(&pr_fresh, "55bb222", "Codex", "gwen", "[r2.md](files/a/r2.md)", 1));

        crate::acp::tests::seed_parked_queue_for_publish_test(acct, &key, id, &dir, &log, vec![stale_msg, fresh_msg]);

        struct BgReader {
            key: String,
            cwd: String,
            in_bg: Arc<AtomicBool>,
        }
        impl harness::Reader for BgReader {
            fn harness(&self) -> Harness { Harness::Claude }
            fn scan(&mut self, _: &[AccountCfg], _: &harness::Look) {}
            fn watch(&self, _: &AccountCfg) -> Vec<(PathBuf, bool)> { Vec::new() }
            fn owns(&self, _: &AccountCfg, _: &Path) -> bool { false }
            fn apply(&mut self, _: &AccountCfg, _: &[PathBuf], _: &harness::Look) -> harness::Applied { harness::Applied::default() }
            fn sessions(&self, _: &AccountCfg, _: &harness::Look) -> Vec<Session> {
                let mut s = crate::fixtures::session(&self.key);
                s.cwd = self.cwd.clone();
                s.live = true;
                s.status = Status::Working;
                if self.in_bg.load(Ordering::SeqCst) {
                    s.background = Some("gh pr view 739".into());
                }
                vec![s]
            }
            fn cwds(&self) -> Vec<String> { vec![self.cwd.clone()] }
        }

        let in_bg = Arc::new(AtomicBool::new(false));
        let saw_stale_in_emit = Arc::new(AtomicBool::new(false));
        let saw_stale_ref = Arc::clone(&saw_stale_in_emit);
        let key_for_emit = key.clone();
        let log_for_emit = log.clone();
        let reviewer = Arc::new(std::sync::Mutex::new(crate::autoreview::Reviewer::default()));
        let reviewer_ref = Arc::clone(&reviewer);
        let (tx, _rx) = channel();
        let mut engine = Engine::new(
            Box::new(move |board: &Arc<Board>| {
                let queued = crate::acp::queued_review_refs();
                let stale = reviewer_ref.lock().unwrap().stale_queued_reviews(board, &queued);
                if !stale.is_empty() {
                    assert!(!crate::acp::is_running(&key_for_emit), "parked queue must not start running before emit evicts stale reviews");
                    assert!(crate::acp::tests::has_waiting_idle_dispatch(&key_for_emit), "idle dispatch must stay parked until emit finishes");
                    assert!(!log_for_emit.exists(), "parked queue must not dispatch before emit evicts stale reviews");
                    saw_stale_ref.store(true, Ordering::SeqCst);
                    crate::acp::drop_stale_reviews(&stale);
                }
            }),
            tx,
            Arc::default(),
        );
        engine.cfg.accounts.push(AccountCfg {
            name: acct.into(),
            harness: "claude".into(),
            home: dir.join("acct").to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        });
        engine.seeds = vec![board::LaneSeed {
            path: work.clone(),
            project: "Northwind".into(),
            repo: "publish-wake".into(),
            repo_slug: Some("northwind/publish-wake".into()),
            head_owners: Vec::new(),
            callsign: "publish-wake".into(),
            origin: crate::model::Origin::Main,
            branch: Some("main".into()),
            head: None,
            default_branch: Some("main".into()),
            elsewhere: false,
            chats: false,
            starts_chats: false,
            exact: false,
        }];
        engine.readers = vec![Box::new(BgReader { key: key.clone(), cwd: work_s, in_bg: Arc::clone(&in_bg) })];

        let raw_pr = |number: u64, title: &str, head_oid: &str| crate::github::PrRaw {
            number,
            title: title.into(),
            url: format!("https://github.com/northwind/publish-wake/pull/{number}"),
            state: PrState::Open,
            head_ref: format!("feat/{number}"),
            head_owner: Some("gwen".into()),
            writes: Some(true),
            merging: false,
            head_oid: Some(head_oid.into()),
            updated_at: 1_000,
            merged_at: None,
            closed_at: None,
            checks: Checks::default(),
            merge: Merge::Unknown,
            author: Some("gwen".into()),
            base_ref: Some("main".into()),
            created_at: 1_000,
            additions: 10,
            deletions: 2,
            changed_files: 1,
            review_requested: false,
            requested_by: None,
            requested_at: None,
            reviewers_asked: Vec::new(),
            assigned: None,
            authored_by: None,
            labels: Vec::new(),
            last_review: None,
            stale_approval: None,
            head_at: None,
            said: Vec::new(),
            said_from: None,
            changes_asked: Vec::new(),
        };

        // Tick 1: active turn, both PRs at their queued commits -> nothing evicted or dispatched.
        engine.on_github(ghpoll::Event::Repo(
            "northwind/publish-wake".into(),
            Ok(crate::github::RepoPrs {
                deploys: Default::default(),
                login: Some("gwen".into()),
                prs: vec![
                    raw_pr(739, "Stale PR", "77aa111111111111111111111111111111111111"),
                    raw_pr(740, "Fresh PR", "55bb222111111111111111111111111111111111"),
                ],
            }),
            None,
        ));
        engine.publish();
        assert!(!saw_stale_in_emit.load(Ordering::SeqCst));
        assert!(!log.exists(), "queued reviews must stay parked during active autonomous turn");

        // Tick 2: in the SAME scan, PR #739 advances to a newer head AND the session enters a
        // passive background wait. `publish()` must run `emit` eviction BEFORE waking the queue,
        // dropping #739 (77aa111) and draining only the fresh sibling #740 (55bb222).
        in_bg.store(true, Ordering::SeqCst);
        engine.on_github(ghpoll::Event::Repo(
            "northwind/publish-wake".into(),
            Ok(crate::github::RepoPrs {
                deploys: Default::default(),
                login: Some("gwen".into()),
                prs: vec![
                    raw_pr(739, "Stale PR", "99cc333222222222222222222222222222222222"),
                    raw_pr(740, "Fresh PR", "55bb222111111111111111111111111111111111"),
                ],
            }),
            None,
        ));
        engine.publish();
        assert!(saw_stale_in_emit.load(Ordering::SeqCst), "emit must see and evict the stale review before waking the queue");

        crate::acp::tests::wait_until("fresh sibling review drained after stale review evicted", 5, || {
            !crate::acp::is_running(&key) && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("55bb222"))
        });
        let sent = std::fs::read_to_string(&log).unwrap();
        assert!(sent.contains("55bb222"), "fresh sibling must drain: {sent}");
        assert!(!sent.contains("77aa111"), "stale review must NEVER reach adapter: {sent}");

        crate::acp::tests::cleanup_session(acct, &key, &dir);
        std::fs::write(home().join("ran"), "").unwrap();
    }

    #[test]
    fn unchanged_github_poll_timestamps_hash_alike_while_readiness_and_confirmations_differ() {
        use super::*;
        let board = |gh_at: Option<i64>, current: &[(&str, Option<i64>)]| Board {
            github_at: gh_at,
            github_current: current.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            ..Board::default()
        };
        let mut unread = board(None, &[("o/r", None)]);
        let mut first = board(Some(1_000), &[("o/r", Some(1_000))]);
        let mut later = board(Some(61_000), &[("o/r", Some(61_000))]);
        assert_ne!(board_hash(&mut unread), board_hash(&mut first), "first read must publish");
        assert_eq!(board_hash(&mut first), board_hash(&mut later), "pure timestamp advance skips publish");
        assert_eq!((first.github_at, later.github_at), (Some(1_000), Some(61_000)), "timestamps stay on the board");
        assert_eq!(later.github_current.get("o/r"), Some(&Some(61_000)));
        assert_ne!(board_hash_with(&mut first, 0, &[]), board_hash_with(&mut later, 1, &[]), "confirmed local action must publish");
        assert_ne!(
            board_hash_with(&mut first, 0, &[]),
            board_hash_with(&mut later, 0, &["o/r#1".into()]),
            "an unreached autoreview retry becoming ready must publish"
        );
    }

    #[test]
    fn engine_skips_publish_on_unchanged_github_poll_and_publishes_on_unreached_retry() {
        use super::*;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let emitted = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&emitted);
        let (tx, _rx) = channel();
        let mut engine = Engine::new(
            Box::new(move |_| {
                count.fetch_add(1, Ordering::SeqCst);
            }),
            tx,
            Arc::default(),
        );
        let slug = "sprucehq/spark".to_string();
        engine.seeds = vec![LaneSeed { repo_slug: Some(slug.clone()), origin: Origin::Main, branch: Some("dev".into()), ..folder_seed(PathBuf::from("/x/spark"), "P", "spark", false) }];

        // Initial poll publishes.
        let stamp = crate::github::Stamp { glance: "g1".into(), at: 1_000 };
        engine.on_github(ghpoll::Event::Glance(Ok(crate::github::Glance { login: Some("gwen".into()), ..Default::default() })));
        engine.on_github(ghpoll::Event::Repo(slug.clone(), Ok(crate::github::RepoPrs { deploys: Default::default(), login: Some("gwen".into()), prs: vec![] }), Some(stamp)));
        engine.on_github(ghpoll::Event::Requested(Ok(crate::github::Requested { login: Some("gwen".into()), prs: vec![] }), None));
        engine.on_github(ghpoll::Event::PollEnded);
        assert!(engine.dirty);
        engine.publish();
        let after_first = emitted.load(Ordering::SeqCst);
        assert_eq!(after_first, 1);

        // Unchanged glance + requested leaves engine clean, and even a heartbeat publish skips emitting.
        engine.on_github(ghpoll::Event::Glance(Ok(crate::github::Glance {
            login: Some("gwen".into()),
            repos: HashMap::from([(slug.clone(), Some("g1".into()))]),
            ..Default::default()
        })));
        engine.on_github(ghpoll::Event::Requested(Ok(crate::github::Requested { login: Some("gwen".into()), prs: vec![] }), None));
        engine.on_github(ghpoll::Event::PollEnded);
        assert!(!engine.dirty, "unchanged poll must not mark dirty");
        engine.publish();
        assert_eq!(emitted.load(Ordering::SeqCst), after_first, "heartbeat after unchanged poll must skip emit");

        // An unreached autoreview round waiting for GitHub to answer again DOES trigger a publish.
        let before_at = engine.github.at().unwrap();
        engine.reviews.prs.insert(
            "sprucehq/spark#1".into(),
            crate::autoreview::Tracked {
                rounds: vec![crate::autoreview::Round {
                    head: "abc".into(),
                    since: None,
                    stage: ReviewStage::Failed,
                    at: before_at,
                    ended_at: Some(before_at),
                    comment: None,
                    note: Some(codealong_github::DIDNT_ANSWER.into()),
                    parts: Vec::new(),
                    sent: None,
                    submitted: None,
                    by_hand: false,
                    from: None,
                    diff_hash: None,
                    reply_at: None,
                    held: None,
                }],
                ..Default::default()
            },
        );
        while crate::util::now_ms() <= before_at {
            std::thread::yield_now();
        }
        engine.on_github(ghpoll::Event::Glance(Ok(crate::github::Glance {
            login: Some("gwen".into()),
            repos: HashMap::from([(slug, Some("g1".into()))]),
            ..Default::default()
        })));
        assert!(engine.dirty, "a newer GitHub answer unlocking an unreached retry must mark dirty");
        engine.publish();
        assert_eq!(emitted.load(Ordering::SeqCst), after_first + 1);
    }

    #[test]
    fn schedule_emblems_follow_what_each_schedule_wakes_and_ignore_stale_entries() {
        use super::*;
        use crate::config::EmblemKind;
        use crate::model::Emblem;
        use crate::schedules::{Run, Runs, RunsOn, Schedule, To, Track};

        let mut cfg = Config::default();
        cfg.emblems.kind = EmblemKind::Drawn;
        let now = 1_800_000_000_000;

        let mut emblems = crate::emblems::Store::default();
        // Give every schedule id a kept schedule emblem — including converted bot, session, and
        // command schedules whose stale entries remain in emblems.json.
        for (id, pic, name) in [
            ("s-new", "rocket.png", "rocket"),
            ("s-thread", "owl.png", "owl"),
            ("s-bot", "stale-detector.png", "smoke detector"),
            ("s-bot-plain", "stale-bell.png", "bell"),
            ("s-session", "stale-funnel.png", "funnel"),
            ("s-session-arch", "stale-lamp.png", "lamp"),
            ("s-session-moved", "stale-kite.png", "kite"),
            ("s-session-replaced", "stale-cup.png", "cup"),
            ("s-cmd", "stale-shears.png", "pruning shears"),
        ] {
            emblems.drawn(&crate::emblems::schedule_key(id), pic.into(), name.into(), now);
        }

        let live_emblem = Emblem { emoji: None, picture: Some("live-sess.png".into()), name: "compass".into() };
        let arch_emblem = Emblem { emoji: Some("🦉".into()), picture: None, name: "owl".into() };
        let moved_emblem = Emblem { emoji: None, picture: Some("moved-sess.png".into()), name: "lighthouse".into() };
        let repl_emblem = Emblem { emoji: None, picture: Some("repl-sess.png".into()), name: "anchor".into() };
        let bot_face = Emblem { emoji: Some("🛠️".into()), picture: Some("specops.png".into()), name: "Specops".into() };

        let mut s_live = crate::fixtures::session("claude:claude:live");
        s_live.emblem = Some(live_emblem.clone());
        let mut s_arch = crate::fixtures::session("claude:claude:arch");
        s_arch.archived = true;
        s_arch.emblem = Some(arch_emblem.clone());
        let mut s_moved = crate::fixtures::session("claude:claude2:moved");
        s_moved.emblem = Some(moved_emblem.clone());
        let mut s_repl = crate::fixtures::session("claude:claude:repl");
        s_repl.emblem = Some(repl_emblem.clone());

        let mut origins = crate::origins::Store::default();
        origins.sessions.insert(
            "claude:claude2:moved".into(),
            crate::origins::Entry { from: "claude:claude:old".into(), how: crate::model::OriginHow::Fork, at: 1, helper: false, report: false, known: true },
        );

        let sched = |id: &str, to: To, bot: &str, session: &str, thread: Option<&str>| crate::schedules::Item {
            schedule: Schedule {
                id: id.into(),
                name: id.into(),
                runs_on: RunsOn::Every,
                run: Run { to, bot: bot.into(), session: session.into(), prompt: "Run".into(), ..Run::default() },
                ..Schedule::default()
            },
            thread: thread.map(String::from),
            ..Default::default()
        };

        let mut board = Board {
            lanes: vec![crate::fixtures::lane("/work", vec![s_live, s_arch, s_moved, s_repl])],
            bots: vec![
                crate::bots::Item {
                    bot: crate::bots::Bot { id: "b-ops".into(), name: "Specops".into(), emoji: "🛠️".into(), ..Default::default() },
                    face: Some(bot_face.clone()),
                    ..Default::default()
                },
                crate::bots::Item {
                    bot: crate::bots::Bot { id: "b-plain".into(), name: "Plain".into(), ..Default::default() },
                    face: None,
                    ..Default::default()
                },
            ],
            schedules: vec![
                sched("s-new", To::New, "", "", None),
                sched("s-thread", To::Thread, "", "", None),
                sched("s-bot", To::Bot, "b-ops", "", None),
                sched("s-bot-plain", To::Bot, "b-plain", "", None),
                sched("s-session", To::Session, "", "claude:claude:live", None),
                sched("s-session-arch", To::Session, "", "claude:claude:arch", None),
                sched("s-session-moved", To::Session, "", "claude:claude:old", None),
                sched("s-session-replaced", To::Session, "", "claude:claude:gone", Some("claude:claude:repl")),
                sched("s-cmd", To::Command, "", "", None),
            ],
            ..Board::default()
        };
        let runs = Runs {
            of: [("s-session-replaced".into(), Track { thread: Some("claude:claude:repl".into()), ..Track::default() })].into(),
            ..Runs::default()
        };

        apply_schedule_emblems(&mut board, &cfg, &emblems, &runs, &origins);

        let of = |id: &str| board.schedules.iter().find(|i| i.schedule.id == id).and_then(|i| i.emblem.clone());
        assert_eq!(of("s-new").and_then(|e| e.picture).as_deref(), Some("rocket.png"));
        assert_eq!(of("s-thread").and_then(|e| e.picture).as_deref(), Some("owl.png"));
        assert_eq!(of("s-bot"), Some(bot_face), "bot schedule shows its bot's face, not its stale schedule emblem");
        assert_eq!(of("s-bot-plain"), None, "bot without a face never falls back to a stale schedule emblem");
        assert_eq!(of("s-session"), Some(live_emblem), "session schedule shows its target session's emblem");
        assert_eq!(of("s-session-arch"), Some(arch_emblem), "archived target session still contributes its emblem before extraction");
        assert_eq!(of("s-session-moved"), Some(moved_emblem), "moved target session is followed via origins");
        assert_eq!(of("s-session-replaced"), Some(repl_emblem), "gone target falls back to its replacement thread session");
        assert_eq!(of("s-cmd"), None, "command schedule never shows a stale schedule emblem");

        // Shared schedules broadcast emblems only for schedules that start their own sessions.
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        engine.cfg = cfg;
        engine.emblems = emblems;
        engine.schedules = crate::schedules::File {
            schedules: vec![
                Schedule { id: "s-new".into(), name: "New".into(), runs_on: RunsOn::Every, run: Run { to: To::New, prompt: "Look".into(), ..Run::default() }, ..Schedule::default() },
                Schedule { id: "s-bot".into(), name: "Bot".into(), runs_on: RunsOn::Every, run: Run { to: To::Bot, bot: "b-ops".into(), prompt: "Look".into(), ..Run::default() }, ..Schedule::default() },
                Schedule { id: "s-cmd".into(), name: "Cmd".into(), runs_on: RunsOn::Every, run: Run { to: To::Command, command: "echo hi".into(), ..Run::default() }, ..Schedule::default() },
            ],
            ..Default::default()
        };
        let composed = engine.compose();
        let shared_of = |id: &str| composed.shared_schedules.list.iter().find(|x| x.id == id).and_then(|x| x.emblem.as_ref());
        assert!(shared_of("s-new").is_some(), "new schedule shares its own emblem");
        assert!(shared_of("s-bot").is_none(), "converted bot schedule does not share a stale emblem");
        assert!(shared_of("s-cmd").is_none(), "converted command schedule does not share a stale emblem");
    }
}

/// What composing a board waits on: nothing that could hold the engine's thread, and a part that
/// does is named.
#[cfg(test)]
mod waits {
    use super::*;

    /// A reader with one live session in a terminal, its process `pid`, whose look at it takes
    /// `look`, on the thread's made-up clock.
    struct Live {
        pid: u32,
        look: Duration,
    }

    impl crate::harness::Reader for Live {
        fn harness(&self) -> Harness { Harness::Codex }
        fn scan(&mut self, _: &[config::AccountCfg], _: &crate::harness::Look) {}
        fn watch(&self, _: &config::AccountCfg) -> Vec<(PathBuf, bool)> { Vec::new() }
        fn owns(&self, _: &config::AccountCfg, _: &Path) -> bool { false }
        fn apply(&mut self, _: &config::AccountCfg, _: &[PathBuf], _: &crate::harness::Look) -> crate::harness::Applied {
            crate::harness::Applied::default()
        }
        fn sessions(&self, _: &config::AccountCfg, _: &crate::harness::Look) -> Vec<Session> {
            perf::pass(self.look);
            let plan = crate::model::SessionMode { kind: crate::model::ModeKind::Plan, label: "Plan".into(), detail: String::new(), id: "plan".into(), expected: false };
            vec![Session {
                account: "codex".into(),
                harness: Harness::Codex,
                surface: crate::model::Surface::Cli,
                status: crate::model::Status::Working,
                cwd: std::env::temp_dir().to_string_lossy().into_owned(),
                live: true,
                turn_open: true,
                pid: Some(self.pid),
                modes: vec![plan],
                ..crate::fixtures::session("codex:codex:1")
            }]
        }
        fn cwds(&self) -> Vec<String> { Vec::new() }
    }

    fn engine_with(reader: Live) -> Engine {
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        e.cfg.accounts = vec![toml::from_str("name = \"codex\"\nharness = \"codex\"\nhome = \"/nowhere/codex\"").unwrap()];
        e.readers = vec![Box::new(reader)];
        e
    }

    /// Composing asks the kernel nothing of a session's process, or of those above it, that
    /// waits for one in the middle of an exec: the mode it can be switched to, whether it can be
    /// stopped or steered, and whose terminal it's in are all asked for each board. One that was
    /// held the engine's thread for as long as the exec took (os/procs/macos.rs
    /// `an_exec_holds_up_only_what_asks_kern_proc_pid`).
    #[test]
    #[cfg_attr(windows, ignore = "Codealong's own terminals aren't on Windows yet")]
    fn composing_asks_nothing_that_waits_for_another_process() {
        // In a process of its own: a terminal opened here is on every board composed meanwhile,
        // another test's too.
        const ALONE: &str = "CODEALONG_TEST_ALONE";
        if std::env::var_os(ALONE).is_none() {
            let mut itself = std::process::Command::new(std::env::current_exe().unwrap());
            itself.args(["engine::publish::waits::composing_asks_nothing_that_waits_for_another_process", "--exact"]).env(ALONE, "1");
            let run = itself.output().unwrap();
            let said = format!("{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            assert!(run.status.success() && said.contains("1 passed"), "{said}");
            return;
        }
        // One of Codealong's terminals that's no session's yet: whose process is in it is asked.
        let g = crate::terminals::open(crate::terminals::Open { folder: std::env::temp_dir(), command: Some("sleep 30".into()), size: Some(crate::terminals::DEFAULT_SIZE), ..Default::default() }).unwrap();
        let e = engine_with(Live { pid: std::process::id(), look: Duration::ZERO });
        let before = crate::os::procs::WAITING_LOOKUPS.get();
        let sessions = e.sessions_with_wakes(now_ms(), &[], &Default::default(), &Default::default(), &mut Default::default());
        let _ = e.compose();
        assert_eq!(sessions.iter().map(|s| (s.live, s.pid)).collect::<Vec<_>>(), [(true, Some(std::process::id()))], "the session was looked at");
        assert_eq!(crate::os::procs::WAITING_LOOKUPS.get() - before, 0);
        crate::terminals::close(&g.id).unwrap();
    }

    /// A slow board's line names what it waited on: here the harness whose sessions took 20 s to
    /// read, by the thread's made-up clock.
    #[test]
    fn a_slow_board_names_the_part_that_took_its_time() {
        let e = engine_with(Live { pid: std::process::id(), look: Duration::from_secs(20) });
        perf::pass(Duration::ZERO);
        let timed = perf::Timed::begin("compose");
        let _ = e.compose();
        let line = timed.over().expect("a board that took 20 s");
        assert!(line.starts_with("slow compose, 20000 ms: codex 20000 ms, "), "{line}");
    }
}
