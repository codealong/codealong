//! Codealong's server, `codealong serve`: the process that runs the engine and everything that
//! goes on whether a window is open or not. The engine and its board, your other devices
//! (peers.rs), the sessions Codealong runs itself (acp.rs) and their side conversations
//! (side.rs), the schedules, the automatic reviews and the rest of what acts on a board as it's
//! published, the token ledger and the socket the `codealong` command and the app talk to
//! (server.rs). The app is a view of it (view.rs): it shows the board the server publishes and
//! asks it for everything else (calls.rs), and quitting the app leaves the server, and the agents
//! it runs, going. The command starts one when none answers.
//!
//! It's started as a job of its own, launchd's on macOS (os/background.rs): never as the child of
//! whoever asked for it, whose sandbox and environment it would take, and whose end would be its
//! own. One runs for a folder of Codealong's files: a second finds the first answering and leaves.
//! An app keeps the server it finds when both were built from the same engine (`ENGINE`), so a
//! build that changed only the windows leaves the agents running, and replaces it otherwise.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::calls::Ctx;
use crate::engine::Handle;
use crate::server::{self, Request, Status};
use crate::util::words;
use crate::{acp, actions, agentdone, agentmove, api, automate, autoreview, bots, config, engine, experiments, helpers, hibernate, ledger, limits, listen, meetings, nudges, origins, os, outbox, peers, perf, reconnect, rerequest, reviewdone, schedules, search, send, side, store, terminal, terminals, util, views};

/// What the engine was built from (build.rs): a hash of the Rust that goes into it, so two builds
/// that differ only in their windows have the same.
pub const ENGINE: &str = env!("CODEALONG_ENGINE");

/// What `Status::role` says of a server; an app from before there were servers says nothing.
pub const ROLE: &str = "server";

/// How long a server just started has to answer on its socket.
const START_WAIT: Duration = Duration::from_secs(20);

/// How long a server asked to quit has to go before its job is taken out of launchd, which ends it.
const QUIT_WAIT: Duration = Duration::from_secs(10);

/// The server's log is cut back to nothing at its start once it's grown past this.
const LOG_MAX: u64 = 20 * 1024 * 1024;

/// How long an app waits for a server it asked to hand over to come back as its build, unless
/// it's in its exec then, when it waits as long as that lasts (`exec_waits`).
const HAND_OVER_WAIT: Duration = Duration::from_secs(60);

/// How long after a server wrote its list of what it hands over a start that didn't ask for the
/// hand-over still takes it for one in its exec (`wait_out_exec`): over three times the longest
/// exec seen. It can't tell the list from one a hand-over that failed left beside a server of a
/// build from before servers cleared those (`clear_left_list`) that has stopped answering, which
/// is replaced, as it would be with no list, once the list is older than this.
const UNASKED_EXEC_WAIT: Duration = Duration::from_secs(30 * 60);

/// What a server becoming a new build in place (`hand_over`) hands over, listed in a file
/// in this folder written last before its exec, and taken away by the new build as it starts
/// (`take_handover`): an app that sees it there knows the server is in its exec.
fn handover_dir() -> PathBuf {
    config::support_dir().join("handover")
}

/// The list's name in `handover_dir`.
const HANDOVER_LIST: &str = "terminals.json";

/// Set for the build a server becomes in place (`hand_over`): the file that lists the terminals
/// it handed over, and the socket their descriptors wait in.
const HANDOVER_VAR: &str = "CODEALONG_HANDOVER";
const HANDOVER_FDS_VAR: &str = "CODEALONG_HANDOVER_FDS";

/// How many descriptors go in one message of the hand-over's socket.
const FDS_A_MESSAGE: usize = 16;

/// The hand-over socket's buffers: all its messages wait in it at once. macOS's default held nine
/// messages of sixteen (Codex's probe, 2026-11-04); this holds thousands.
const HAND_OVER_ROOM: usize = 4 * 1024 * 1024;

/// What the build a server became in place takes over as it starts (`take_handover`).
static HANDED: Mutex<Option<Handover>> = Mutex::new(None);

/// What a server hands the build it becomes: its terminals, its live ACP adapters and their
/// sessions, and the processes of its own it started that aren't theirs, which this build reaps as
/// they end.
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Handover {
    version: u32,
    /// The server's pid, for a start that finds it in its exec to end it if you'd rather start
    /// fresh (`force_out`). Lists from before it was kept say none, and can't be ended so.
    #[serde(default)]
    pid: u32,
    terminals: Vec<terminals::Handed>,
    #[serde(default)]
    agents: Vec<acp::Handed>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    paused_sessions: Vec<acp::HandedPause>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    recovered_queues: Vec<acp::HandedRecoveredQueue>,
    /// Other agents' messages the server dropped unread and hadn't told their senders of yet
    /// (acp/queue/unread.rs), its hand-over's own drops among them. A build before them ignores
    /// them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unread: Vec<acp::unread::Unread>,
}

/// `codealong serve`: runs the server here until it's asked to quit.
pub fn run() -> i32 {
    // One server for the files: one already answering keeps them, and this one leaves without
    // an error, so launchd doesn't start it again.
    if let Some(s) = running() {
        eprintln!("Codealong's server is already running (pid {}).", s.pid);
        return 0;
    }
    // Before anything else runs: the variable goes from the environment before there are threads
    // to read it, and the processes the server started before it became this build are known
    // before this one starts any.
    take_handover();
    trim_log();
    perf::arm();
    os::system::no_app_nap();
    eprintln!("Codealong's server {} starting: pid {}, engine {ENGINE}, files in {}", crate::APP_VERSION, std::process::id(), util::tilde(&config::support_dir()));
    // An engine that can't get going (engine/guard.rs `run_guarded`) ends this server, which answers
    // nobody without one. What the listenings were in the middle of hearing is written first,
    // as a quit writes it, but not waited on for long, and the end is reached whether or not
    // there was a thread to write it on: no room for another is one of the ways an engine
    // can't get going.
    //
    // How it ends is `last_exit`'s to say.
    engine::when_spent(|_, had_got_going| {
        let (done, written) = std::sync::mpsc::channel();
        let writing = std::thread::Builder::new().name("codealong-last-words".into()).spawn(move || {
            crate::call::shut_down();
            crate::listen::shut_down();
            crate::ledger::finish_notes();
            let _ = done.send(());
        });
        if writing.is_ok() {
            let _ = written.recv_timeout(Duration::from_secs(5));
        }
        std::process::exit(last_exit(had_got_going))
    });
    match start() {
        Ok(_ctx) => loop {
            std::thread::park();
        },
        Err(e) => {
            eprintln!("Codealong's server couldn't start: {e}");
            // A start that failed fails the same way when it's tried again (a socket path too
            // long, files it can't write, another server holding them), so it ends as a server
            // that's done does, which launchd doesn't start again (os/background.rs `plist_for`):
            // ending in an error, it was started every ten seconds for as long as you were logged
            // in, for a test's home long gone. Whoever wants a server starts one again.
            0
        }
    }
}

/// How the server ends when its engine can't get going. One whose engine never got through
/// its first scan ends as a server that's done does, so launchd doesn't start it again: what
/// kept it from its first pass five times running is likely there the next time too, and
/// started every ten seconds it would read everything again for as long as you're logged in.
/// Whoever next wants a server (the app, a command) starts one. One that was working and then
/// couldn't go on ends in an error, which launchd starts again: a fresh process has nothing
/// left over from this one, and schedules shouldn't wait for somebody to open the app.
fn last_exit(had_got_going: bool) -> i32 {
    if had_got_going {
        70
    } else {
        0
    }
}

/// What launchd writes the server's output to grows for as long as it's kept, so a long one is
/// emptied as a server starts: launchd opened it to append, so what's written next goes at its
/// start.
fn trim_log() {
    let path = os::background::log_path();
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_MAX) {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&path) {
            let _ = f.set_len(0);
        }
    }
}

/// Starts everything the server runs, and the socket last, once there's an engine to answer
/// with. What's started here runs for the life of the process.
pub fn start() -> Result<Ctx, String> {
    // Here rather than in `run`, so the app's own server, when it runs one, gets it too.
    if os::system::more_open_files().is_none_or(|n| n < 1024) {
        eprintln!("Codealong's server couldn't raise its limit on open files, which may run out under many agents.");
    }
    // The files' one server first, then the socket: a server that can't have both starts nothing,
    // so no second engine runs. The lock is kept only once the socket is: a start that couldn't
    // bind (in the app, say) leaves it for the next.
    let handed_over = HANDED.lock().is_ok_and(|h| h.is_some());
    let support = config::support_dir();
    // Unless the server that has them was ended mid-switch for this one (`force_out`): it holds
    // them until its exec is through, then ends without running again, so this one starts beside
    // it, takes its socket's place, and has the lock once it goes.
    let forced = forced_note(&support);
    let run = match take_run_lock(&support, handed_over, std::thread::sleep) {
        Ok(run) => {
            // Whatever was ended has gone: no start passes the lock for it again.
            clear_forced(&support);
            Some(run)
        }
        Err(_) if beside_forced(forced.as_ref(), util::now_ms(), crate::procs::pid_alive) => {
            eprintln!("Starting beside Codealong's server (pid {}), ended mid-switch: it holds the run lock until its exec is through.", forced.as_ref().map_or(0, |f| f.pid));
            None
        }
        Err(e) => return Err(e),
    };
    let bound = server::bind(run.is_none())?;
    match run {
        Some(run) => keep_run_lock(run),
        None => once_free(support.clone(), keep_run_lock),
    }
    clear_left_list(&support);
    // Take over any ACP adapters handed across exec before the engine's first scan runs, so
    // active turns clear the `cut_off` mark `hosted.json` otherwise lays over them.
    let handed = HANDED.lock().ok().and_then(|mut h| h.take());
    let handed_terminals = handed.map(|h| {
        if !h.agents.is_empty() {
            let n = acp::take_over(h.agents);
            eprintln!("Took over {n} of Codealong's ACP agents from the server's last build.");
        }
        if !h.paused_sessions.is_empty() {
            let n = acp::take_over_pauses(h.paused_sessions);
            if n > 0 {
                eprintln!("Carried over {n} pending ACP stop(s) from the server's last build.");
            }
        }
        if !h.recovered_queues.is_empty() {
            let n = acp::take_over_recovered_queues(h.recovered_queues);
            if n > 0 {
                eprintln!("Restored {n} recovered ACP queue(s) from the server's last build.");
            }
        }
        acp::unread::take_over(h.unread);
        h.terminals
    });
    // And the side conversations' copies the last build left running, which it hands nothing of:
    // the first scan would list one as a session (side.rs `runs`).
    side::take_over_copies();
    // Your other devices (peers.rs). They come before the engine, which publishes to them, and ask
    // it for the board and for answers once it's there.
    let linked_helpers = crate::delegation::Reports::start();
    let engine_slot: Arc<OnceLock<Handle>> = Default::default();
    let peers = {
        let (boards, answers, runs) = (engine_slot.clone(), engine_slot.clone(), engine_slot.clone());
        peers::Peers::new(
            config::support_dir(),
            peers::Hooks {
                snapshot: Box::new(move || boards.get().map(|e| e.snapshot()).unwrap_or_default()),
                answer: Box::new(move |method, params, watching| match answers.get() {
                    Some(e) => actions::answer(e, method, params, watching),
                    None => Err("Codealong is still starting on that device.".into()),
                }),
                emit: Box::new(move |view| {
                    // The engine goes by what they run too (nudges.rs `running_elsewhere`), and the
                    // apps show them beside the board.
                    if let Some(engine) = runs.get() {
                        linked_helpers.on_devices(engine, &view);
                        let online: std::collections::HashSet<&str> = view.devices.iter().filter(|d| d.online).map(|d| d.short.as_str()).collect();
                        engine.peer_lanes(&view.lanes, &view.pr_sessions);
                        engine.peer_bots(&view.bots, &online);
                        engine.peer_machines(view.machines.clone());
                    }
                    views::emit_devices(view);
                }),
                side: Box::new(|s| views::emit("side", &s)),
            },
        )
    };
    let publishes = peers.clone();
    crate::call::queue::reaches(peers.clone());
    let continuer = Arc::new(Mutex::new(reconnect::Continuer::default()));
    let cut_by_us = continuer.clone();
    let reviewer = Arc::new(Mutex::new(autoreview::Reviewer::load()));
    let reviews = reviewer.clone();
    let supervisor = Mutex::new(build_supervisor(continuer, reviewer, peers.clone()));
    let sup_engine = engine_slot.clone();
    // Orchestrators from before they woke a bot become what one is now, before the engine reads the
    // schedules and the bots (orchestrate.rs `adopt`).
    schedules::orchestrate::adopt();
    let engine = engine::start(move |board| {
        // The apps first: they put together what they show from it (view.rs).
        views::emit_board(board);
        publishes.publish(board);
        // Each Mac whose ear a listening here hears with, told where it stands (farear.rs).
        crate::farear::relay_glances(board);
        // Only once there's a handle to act with, so a board before that leaves them due.
        if let Some(engine) = sup_engine.get() {
            dispatch_supervisor(&supervisor, engine, board);
        }
    });
    let _ = engine_slot.set(engine.clone());
    crate::sharing::network::resume(engine.clone(), peers.clone());
    // Agents' messages to sessions waiting on their user are held from now on, before the socket
    // answers; what a server before this one held goes as the first boards allow, and a clock
    // retries and drops them while the board sits still.
    outbox::start(engine.clone());
    // Agents' messages to stopped sessions whose automatic wake is off or blocked by permissions
    // are held here for one-click "Resume & send" approval.
    crate::wakeask::start(engine.clone());
    // Agents' asks to read a session a boundary group keeps from them, held for you to allow.
    crate::letout::start(Some(peers.clone()));
    // Schedules (schedules/runner.rs): what's due, every few seconds.
    schedules::runner::spawn(engine.clone(), peers.clone());
    // Experiments (experiments/runner.rs): active bake-off runs, every few seconds.
    experiments::runner::spawn(engine.clone());
    // Automatic reviews' sessions once they're done with (reviewdone.rs).
    reviewdone::spawn(engine.clone());
    // Sessions left idle long enough to hibernate, where config.toml says to (hibernate.rs), on a
    // clock of their own: a board that sits still is what crossing the wait looks like.
    hibernate::spawn(engine.clone());
    // Adapters of sessions Codealong runs that sat unused long enough to retire, where their
    // harness's keeps what it loaded (acp/handover/idle.rs), on a clock of their own too.
    let shown = engine.clone();
    acp::spawn_idle_retirer(move || {
        let (board, archived) = shown.snapshot();
        let sessions = board.lanes.iter().flat_map(|l| &l.sessions).chain(archived.iter().map(|(_, s)| s));
        sessions.filter(|s| s.tasks.iter().any(|t| t.ended_at.is_none())).map(|s| s.key.clone()).collect()
    });
    // Worktrees Mark as done left for later go once their days are up (worktree_sweep.rs), and the
    // records of background jobs that have finished (job_sweep.rs).
    crate::worktree_sweep::spawn(engine.clone());
    // Sessions waiting to be ended once their turn has, between the boards it publishes.
    agentdone::spawn(engine.clone());
    // Sessions waiting to move themselves or awaiting confirmation once their turn ends.
    agentmove::spawn(engine.clone());
    // The sessions that listen (listen.rs): the ones that were listening are taken up again, and
    // each is told what's new as it's heard.
    listen::spawn(engine.clone());
    // Ears lent to your other Macs' listenings and borrowed from them (farear.rs).
    crate::farear::start(engine.clone(), peers.clone());
    // The meetings in your calendar (meetings.rs): one about to start is offered, to take its notes.
    meetings::spawn(engine.clone());
    // The dashboards bots keep (dashboards/keepers.rs): a section out of date is asked of its bot,
    // on a clock of its own, since time passing is what makes one so.
    crate::dashboards::keepers::spawn();
    // Sessions Codealong runs itself: a turn's start and end recompose the board, and the reply as
    // it streams goes to the apps, which hand it to whichever windows show the session.
    {
        let (engine, watchers) = (engine.clone(), peers.clone());
        acp::init(move |change| match change {
            acp::Change::Board => engine.hosted_changed(),
            acp::Change::Stream(s) => {
                // Linked devices watching the session get it too (a phone showing it).
                watchers.stream(s.clone());
                views::emit("hosted-stream", &s);
            }
            acp::Change::UserSent { key, text, at } => {
                if let Some(bot) = engine.read(|b| crate::bots::voice::speaks_for(b, &key)) {
                    crate::bots::voice::heard(&crate::config::support_dir(), &bot, &key, &text, at);
                }
            }
        });
    }
    if acp::any_running() {
        engine.hosted_changed();
    }
    // A side conversation's answer, as its copy writes it, for the windows showing its session and
    // the linked devices that asked about it; the board again when what it lists of them changes.
    {
        let (engine, askers) = (engine.clone(), peers.clone());
        side::init(
            move |s| {
                askers.side(&s);
                views::emit("side", &s);
            },
            move || engine.sides_changed(),
        );
    }
    // Codealong's own terminals: their screens for the windows showing them, the board again when
    // what it lists of them changes.
    let living = config::support_dir().join("terminals.json");
    let lived = terminals::living_before(&living);
    {
        let (engine, watchers) = (engine.clone(), peers.clone());
        // Linked devices watching a terminal get its frames too (a phone showing it).
        let frames = move |frame: &terminals::Frame| {
            watchers.terminal(frame);
            views::emit("terminal-frame", frame);
        };
        terminals::init(frames, move || engine.terminals_changed(), living);
    }
    // One a session starts in, or one brought forward, shows in the main window (launch/codealong.rs).
    crate::launch::show_own_terminals_by(|reveal| {
        views::show(reveal);
    });
    // The terminals the server handed over as it became this build, before the socket answers, so
    // the first board a window gets has them.
    if let Some(mut taken) = handed_terminals {
        if !taken.is_empty() {
            crate::terminal::fill_done(&mut taken);
            let n = terminals::take_over(taken);
            eprintln!("Took over {n} of Codealong's terminals from the server's last build.");
        }
    }
    // Sessions that lived in the last server's terminals and didn't come across ended with it (a
    // crash, a quit, a server of another binary replaced): one cut off partway is carried on, as a
    // session Codealong runs itself is after a restart, in a terminal of Codealong's again.
    let ended = terminals::ended_with_server(&lived);
    if !ended.is_empty() {
        eprintln!("{} session(s) ended with the last server's terminals.", ended.len());
        if let Ok(mut c) = cut_by_us.lock() {
            c.ended_with_server(ended, util::now_ms());
        }
    }
    let ctx = Ctx { engine: engine.clone(), peers: peers.clone(), reviews, caller: crate::calls::Caller::User };
    server::serve(bound, ctx.clone())?;
    // What a command you ran for a session printed goes to that session once it ends, as your
    // message: the `!` you ran it with is for the session to read it.
    {
        let (board, asked, bots, sessions) = (engine.clone(), engine.clone(), engine.clone(), engine.clone());
        // The session it was for may have moved to another account, or been its bot's and gone on
        // from, while the command ran.
        let goes_to = move |key: &str| {
            let (board, archived) = sessions.snapshot();
            terminal::goes_to(&origins::current(), &board, &archived, key, util::now_ms())
        };
        let tellable = move |key: &str| config::current().is_ok_and(|cfg| send::takes_unattended(&asked.board(), &cfg, key));
        // A bot's session takes nothing while its bot moves (bots/home.rs `report_hold`), and a
        // non-hosted session waiting at a prompt refuses sends until you answer (`report_hold_for`).
        let hold = move |key: &str, waited: Option<&str>| {
            let (kept_by, waits_prompt) = bots.read(|b| (crate::bots::id_of_stand_in(key).or_else(|| crate::bots::keeping(b, key).map(|bot| bot.id.as_str())).map(String::from), terminal::session_waits_on_prompt(b, key)));
            terminal::report_hold_for(&config::support_dir(), kept_by, waits_prompt, waited)
        };
        terminal::report_ended(move || board.read(|b| !b.loading), goes_to, tellable, hold, move |run, to, text| {
            let command = util::one_line(&run.run.command, 60);
            let told = tell_run(&engine, &peers, to, text).map_err(|why| format!("What `{command}` printed didn't reach “{}”: {why} `codealong terminal read {}` has it.", run.run.session_title, run.run.id));
            let went = told.is_ok();
            engine.went(engine::Trouble::TerminalRuns, told);
            went
        });
    }
    // After the first scan and the first git runs, which have the Mac to themselves.
    search::spawn_warmer(Duration::from_secs(20));
    // The token ledger reads every record once, so it waits for the search index's first read.
    let board = ctx.engine.clone();
    let plans = ctx.engine.clone();
    ledger::spawn(Duration::from_secs(45), move || plans.board(), move |key| {
        let cfg = config::current().ok()?;
        board.read(|b| crate::decisions::session_projects(&cfg, &b.lanes, key))
    });
    std::thread::spawn(acp::refresh_adapters);
    follow_bot_merges(ctx.engine.clone());
    Ok(ctx)
}

/// Looks again, a minute after the server starts and every two after that, at the merges bots'
/// asks were making (bots/merge.rs `follow_up_in`): one a stopped server left halfway, and one in
/// its merge queue. GitHub is asked only while there's one.
fn follow_bot_merges(engine: engine::Handle) {
    let spawned = std::thread::Builder::new().name("codealong-bot-merges".into()).spawn(move || {
        std::thread::sleep(Duration::from_secs(60));
        loop {
            let tell = |key: &str, text: &str| send::tell(&engine, key, text).map(|_| ()).map_err(util::words);
            let hands = crate::bots::merge::Hands { read: &crate::prmerge::merge_box, act: &crate::prmerge::act, tell: &tell };
            crate::bots::merge::follow_up_in(&config::support_dir(), &engine.board(), &hands, util::now_ms());
            std::thread::sleep(Duration::from_secs(120));
        }
    });
    // Without it, a queued merge isn't told of until the next start, which looks again.
    if let Err(e) = spawned {
        eprintln!("codealong: couldn't start following bots' merges: {e}");
    }
}

/// Hands this server's terminals to the build now at its binary's path by becoming it, for an app
/// of that build (`Request::HandOver`): the process stays, so the programs in its terminals stay
/// its children (they're waited on as before), launchd keeps its job, and macOS's privacy grants,
/// which go by the process that started them, hold. Each terminal's screen goes across as a
/// snapshot, listed in a file the new build reads (`take_handover`), and its side as a descriptor
/// sent through a socket (`os::pty::HandOverSocket`): the descriptors are never inheritable, so a
/// process another thread starts as this one changes gets none, and only the socket's other end is
/// passed through the exec. `lifelines`: the build takes on the watchers in the ACP adapters'
/// groups (`Request::HandOver`); for one that doesn't, they're told to go first. Returns only when
/// it couldn't: why.
pub fn hand_over(lifelines: bool) -> String {
    let dir = handover_dir();
    let (mut agents, recovered_queues) = acp::hand_over();
    if !lifelines {
        acp::release_lifelines(&mut agents);
    }
    let mut handed = Handover { version: 1, pid: std::process::id(), terminals: terminals::hand_over(&dir), agents, paused_sessions: acp::hand_over_pauses(), recovered_queues, ..Default::default() };
    // Room for every terminal's and ACP adapter's descriptors at once, as nothing reads them until
    // the new build does.
    let (keep, give) = match os::pty::HandOverSocket::pair(HAND_OVER_ROOM) {
        Ok(pair) => pair,
        Err(e) => return format!("couldn't make the socket to hand state over in: {e}"),
    };
    let mut to_send: Vec<(String, os::procs::Fd)> = Vec::with_capacity(handed.terminals.len() + handed.agents.len() * 3);
    for h in &handed.terminals {
        to_send.push((h.glance.id.clone(), h.fd));
    }
    for a in &handed.agents {
        if a.stdin_fd >= 0 {
            to_send.push((format!("acp-in:{}", a.account), a.stdin_fd));
        }
        if a.stdout_fd >= 0 {
            to_send.push((format!("acp-out:{}", a.account), a.stdout_fd));
        }
        // The end of the pipe the watcher in the adapter's group waits on: while the socket and
        // then the next build hold it, the watcher sees nothing as this process becomes that build.
        if a.lifeline_fd >= 0 {
            to_send.push((format!("acp-life:{}", a.account), a.lifeline_fd));
        }
    }
    let mut sent = 0;
    for batch in to_send.chunks(FDS_A_MESSAGE) {
        let fds: Vec<os::procs::Fd> = batch.iter().map(|(_, fd)| *fd).collect();
        let ids = batch.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>().join("\n");
        if let Err(e) = give.send(&fds, ids.as_bytes()) {
            // The ones that didn't fit end with this build, as without a hand-over; the rest
            // still go.
            eprintln!("Only {sent} of {} descriptors could be handed over: {e}", to_send.len());
            break;
        }
        sent += batch.len();
    }
    // The socket holds them now: this process's copies go.
    for h in &mut handed.terminals {
        // SAFETY: closing a copy this process made for the hand-over and owns alone.
        unsafe { os::pty::close(h.fd) };
        h.fd = -1;
    }
    for a in &mut handed.agents {
        // SAFETY: closing copies this process made for the hand-over and owns alone.
        unsafe {
            if a.stdin_fd >= 0 {
                os::pty::close(a.stdin_fd);
            }
            if a.stdout_fd >= 0 {
                os::pty::close(a.stdout_fd);
            }
            if a.lifeline_fd >= 0 {
                os::pty::close(a.lifeline_fd);
            }
        }
        a.stdin_fd = -1;
        a.stdout_fd = -1;
        a.lifeline_fd = -1;
    }
    drop(give);
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join(HANDOVER_LIST);
    // Taken last, after what the hand-over itself dropped; this build's again if it can't go.
    handed.unread = acp::unread::hand_over();
    let written = serde_json::to_vec(&handed).map_err(|e| e.to_string()).and_then(|b| std::fs::write(&file, b).map_err(|e| e.to_string()));
    if let Err(e) = written {
        acp::unread::take_over(handed.unread);
        return format!("couldn't write {}: {e}", file.display());
    }
    let Ok(exe) = std::env::current_exe() else {
        acp::unread::take_over(handed.unread);
        return "couldn't find its binary".into();
    };
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let mut env: Vec<(std::ffi::OsString, std::ffi::OsString)> = std::env::vars_os().filter(|(k, _)| k != HANDOVER_VAR && k != HANDOVER_FDS_VAR).collect();
    env.push((HANDOVER_VAR.into(), file.clone().into_os_string()));
    env.push((HANDOVER_FDS_VAR.into(), keep.fd().to_string().into()));
    let err = os::procs::exec_keeping(&exe, &args, &env, &[keep.fd()]);
    acp::unread::take_over(handed.unread);
    format!("couldn't run {}: {err}", exe.display())
}

/// What the server this process was handed over (`hand_over`), read once at its start, while it's
/// the only thread: its file read and removed, and the variable that named it taken out, so what
/// this server starts doesn't see it. The processes the server started that aren't its terminals'
/// or handed-over ACP adapters' (commands it was waiting on, skipped adapters) lost their way to
/// it as it changed, and are reaped as they end.
fn take_handover() {
    let Some(file) = std::env::var_os(HANDOVER_VAR) else { return };
    let socket = std::env::var(HANDOVER_FDS_VAR).ok().and_then(|s| s.parse::<os::procs::Fd>().ok());
    std::env::remove_var(HANDOVER_VAR);
    std::env::remove_var(HANDOVER_FDS_VAR);
    // The descriptors waiting in the socket, by their ids, each closed on exec as it's
    // taken, before anything here starts a process.
    let mut fds: std::collections::HashMap<String, os::procs::Fd> = std::collections::HashMap::new();
    // SAFETY: the socket's end this process was handed, which nothing else here has; it's closed
    // once read to its end.
    if let Some(sock) = socket.and_then(|fd| unsafe { os::pty::HandOverSocket::from_handed(fd) }.ok()) {
        while let Ok(Some((got, ids))) = sock.recv(FDS_A_MESSAGE) {
            let ids = String::from_utf8_lossy(&ids).into_owned();
            for (id, fd) in ids.split('\n').zip(got) {
                fds.insert(id.to_string(), fd);
            }
        }
    }
    let read = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Handover>(&b).ok());
    let _ = std::fs::remove_file(&file);
    let Some(mut handed) = read else {
        eprintln!("The state the server's last build handed over couldn't be read from {}.", PathBuf::from(&file).display());
        for fd in fds.into_values() {
            // SAFETY: a descriptor this process was handed and nothing will use.
            unsafe { os::pty::close(fd) };
        }
        return;
    };
    for h in &mut handed.terminals {
        h.fd = fds.remove(&h.glance.id).unwrap_or(-1);
    }
    for a in &mut handed.agents {
        a.stdin_fd = fds.remove(&format!("acp-in:{}", a.account)).unwrap_or(-1);
        a.stdout_fd = fds.remove(&format!("acp-out:{}", a.account)).unwrap_or(-1);
        a.lifeline_fd = fds.remove(&format!("acp-life:{}", a.account)).unwrap_or(-1);
    }
    for fd in fds.into_values() {
        // SAFETY: as above: handed over with no terminal or adapter listed for it.
        unsafe { os::pty::close(fd) };
    }
    // An adapter's watcher is waited on with its adapter (`acp::take_over`), unless its pipe's end
    // didn't come: then it ends the adapter's group, and is reaped here like the rest.
    let watchers = handed.agents.iter().filter(|a| a.lifeline_fd >= 0).map(|a| a.watcher);
    let theirs: Vec<u32> = handed.terminals.iter().map(|h| h.pid).chain(handed.agents.iter().map(|a| a.pid)).chain(watchers).collect();
    let me = std::process::id();
    let strays: Vec<u32> = crate::procs::list(Duration::from_secs(5)).lines.iter().filter(|p| p.ppid == me && !theirs.contains(&p.pid)).map(|p| p.pid).collect();
    for pid in strays {
        std::thread::spawn(move || os::pty::reap(pid));
    }
    if let Ok(mut h) = HANDED.lock() {
        *h = Some(handed);
    }
}

/// Asks a server of another build of this app, at this binary's path, to become this build in
/// place (`Request::HandOver`), so the terminals it holds carry on. The server once it answers as
/// this build; None when it had none to hand over (it quits then, as `Quit` has it), is gone, or
/// didn't come back as this build in time (`hand_over_waits`). `waits` is told once the server
/// has taken the ask, for the app to say why it has no board yet.
fn hand_over_from(s: &Status, waits: &mut dyn FnMut(Waiting)) -> Handed {
    // Taken before the ask, since the server lists what it hands over only once asked.
    let asked_at = std::time::SystemTime::now();
    let Some(Ok(reply)) = server::ask_within(&Request::HandOver { lifelines: true }, Duration::from_secs(3)) else { return Handed::Not };
    if !reply.get("handsOver").and_then(serde_json::Value::as_bool).unwrap_or(false) {
        return Handed::Not;
    }
    eprintln!("Codealong's server (pid {}) becomes this build, handing its terminals over.", s.pid);
    FRESH.store(false, Ordering::SeqCst);
    waits(Waiting::Switching { since: ms_of(asked_at), can_stop: true });
    // Its apps quit first, then each terminal is handed over once what it read and what it was
    // writing are in (terminals.rs `hand_over`): seconds at most on a busy Mac.
    let support = config::support_dir();
    let asked = Instant::now();
    let mut marks = 0;
    let mut exec = Exec::Unseen;
    let mut looked = Duration::ZERO;
    let mut said = false;
    loop {
        if let Some(now) = running_within(Duration::from_secs(2)).filter(|n| n.pid == s.pid && n.engine.as_deref() == Some(ENGINE)) {
            let waited = asked.elapsed();
            if waited >= HAND_OVER_WAIT {
                perf::note_handover(&format!("Codealong's server (pid {}) became this build {} s after it was asked.", s.pid, waited.as_secs()));
            }
            return Handed::Became(now);
        }
        if !crate::procs::pid_alive(s.pid) {
            return Handed::Not;
        }
        if FRESH.swap(false, Ordering::SeqCst) {
            perf::note_handover(&format!("Codealong's server (pid {}) hadn't become this build {} s after it was asked, and was ended for a fresh one, as you asked.", s.pid, asked.elapsed().as_secs()));
            force_out(&support, s.pid);
            return Handed::Forced;
        }
        let waited = asked.elapsed();
        if let Some(passed) = hand_over_marks_passed(waited, marks) {
            marks = passed;
            perf::sample_handover(s.pid, format!("Codealong's server (pid {}) hadn't become this build {} s after it was asked", s.pid, waited.as_secs()));
        }
        exec = exec.look(waited, still_in_exec(&support, asked_at, exec, waited, &mut looked));
        if !hand_over_waits(waited, exec) {
            return Handed::Not;
        }
        if waited >= HAND_OVER_WAIT && !said {
            said = true;
            perf::note_handover(&format!("Codealong's server (pid {}) got as far as its exec and hadn't become this build {} s after it was asked: waited on rather than replaced, which would end what it hands over.", s.pid, waited.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// What a start waiting for a server to become a new build in place has seen of its exec.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Exec {
    /// Not in it at any look yet.
    Unseen,
    /// In it at the last look.
    In,
    /// Out of it, found so this long after the wait began: the new build is starting.
    LeftAt(Duration),
}

impl Exec {
    /// What it is after a look, `waited` into the wait, that found the server `in_exec` or not.
    /// Out of its exec is from the first look that finds it so, however long since the one before
    /// (a thread can sit unscheduled for many seconds at the loads this happens at), and for good:
    /// the new build has taken the list, and none comes back but with another hand-over.
    fn look(self, waited: Duration, in_exec: bool) -> Exec {
        match (self, in_exec) {
            (Exec::LeftAt(at), _) => Exec::LeftAt(at),
            (_, true) => Exec::In,
            (Exec::In, false) => Exec::LeftAt(waited),
            (Exec::Unseen, false) => Exec::Unseen,
        }
    }
}

/// Whether a start goes on waiting for a server becoming a new build that hasn't answered,
/// `waited` into the wait, past `HAND_OVER_WAIT`: for as long as it's in its exec, and once it has
/// left it, for as long as the new build has to answer (`START_WAIT`), as one just started has.
///
/// An exec in place takes 0.3 to 7 s; at loads of hundreds some took from 75 s to past 160 s
/// (2026-12-01 to 03), and one over 8 minutes, in the kernel (`ps -M` lists no threads, or one with
/// no time of its own, or doesn't come back, and `sample` waits until the exec is over): it waits
/// for each of the server's threads to end, and one in macOS's background class gets a turn every
/// few seconds while a thousand like it wait for the same two cores. They're raised first since
/// 2026-12-23 (os/procs `exec_keeping`), but a server of a build from before that waits on its own.
/// Meanwhile the process can't answer, a signal waits for the exec to end (launchd's SIGKILL
/// didn't end it within 9 s either, and launchd abandoned it), and the run lock and the socket
/// stay its own until the exec closes them, so no server can start in its place ("Another of
/// Codealong's servers is running for these files", eleven times over three minutes). Giving up
/// on it, after `HAND_OVER_WAIT` and later after five minutes, gained nothing and lost
/// everything: the Terminate sent to replace it waited, and ended the new build the moment its
/// exec was through, with every terminal and ACP agent handed to it. So nothing gives up on an
/// exec under way: the run lock it holds says so (`still_in_exec`), and a server whose exec
/// fails, or that's ended in it, lets go of it as it goes. Only you end one, from the loading
/// screen (`start_fresh`), which starts the next server beside it rather than after it, and ends
/// what it carries over knowingly. Agents' `codealong` commands wait on
/// the start lock as long as this does, and a start after the app that asked has gone waits for
/// the server too (`wait_out_exec`).
fn exec_waits(waited: Duration, exec: Exec) -> bool {
    match exec {
        Exec::Unseen => false,
        Exec::In => true,
        Exec::LeftAt(at) => waited.saturating_sub(at) < START_WAIT,
    }
}

/// Whether an app goes on waiting for a server it asked to become this build that is still there
/// and hasn't answered as it, `waited` after asking: within `HAND_OVER_WAIT`, and past it while
/// `exec_waits`. One held up before its exec, or a new build that doesn't answer, is given up on
/// and replaced, as it can be: a signal ends either, and with it its hold on the run lock.
fn hand_over_waits(waited: Duration, exec: Exec) -> bool {
    waited < HAND_OVER_WAIT || exec_waits(waited, exec)
}

/// A server in its exec for an app that has gone since it asked (a relaunch quits the app, and
/// with it the start lock) answers nobody, and the next start, an app's or a command's, would
/// launch one in its place, taking its job out of launchd: that ends it, and all it hands over,
/// as surely as giving up on it did. So a start that finds no server answering and a list of what
/// one hands over in `support`, written within `UNASKED_EXEC_WAIT`, waits as the app that asked
/// would have (`exec_waits`, from the list's writing, up to `UNASKED_EXEC_WAIT`), and the server
/// once it answers, through `answer`, `since` saying how long it has waited. With the run lock
/// held the server is in its exec; with it free, either the exec just ended and the new build is
/// starting, or it failed and left its list, so the wait is only what a new build has to answer.
/// `waits` is told when it waits, from when the list was written.
fn wait_out_exec(support: &std::path::Path, mut answer: impl FnMut() -> Option<Status>, mut since: impl FnMut() -> Duration, waits: &mut dyn FnMut(Waiting)) -> Option<Status> {
    let list = support.join("handover").join(HANDOVER_LIST);
    let written = std::fs::metadata(&list).and_then(|m| m.modified()).ok()?;
    let age = std::time::SystemTime::now().duration_since(written).unwrap_or_default();
    let mut exec = exec_found(age, run_lock(support).is_err())?;
    eprintln!("Codealong's server is becoming a new build, its list of what it hands over written {} s ago: waiting for it rather than starting another.", age.as_secs());
    let pid = std::fs::read(&list).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).and_then(|v| v.get("pid").and_then(serde_json::Value::as_u64)).map_or(0, |p| p as u32);
    // Only a server in its exec, holding the run lock, is the list's: with the lock free, its pid
    // may be another process's by now, this one's even, and isn't signalled.
    let stoppable = |exec: Exec| pid > 0 && pid != std::process::id() && exec == Exec::In;
    FRESH.store(false, Ordering::SeqCst);
    waits(Waiting::Switching { since: ms_of(written), can_stop: stoppable(exec) });
    let mut looked = age;
    loop {
        if let Some(s) = answer() {
            return Some(s);
        }
        let waited = age + since();
        exec = exec.look(waited, still_in_exec(support, written, exec, waited, &mut looked));
        // Asked once it has left its exec, it's left to answer as the new build: moments.
        if FRESH.swap(false, Ordering::SeqCst) && stoppable(exec) {
            eprintln!("Ending Codealong's server (pid {pid}) in its exec for a fresh one, as you asked.");
            force_out(support, pid);
            return None;
        }
        if waited >= UNASKED_EXEC_WAIT || !exec_waits(waited, exec) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A server that didn't answer `running`'s ask, with no hand-over under way, but holds the run lock,
/// which the system lets go of only as its process ends: one too busy to answer, or still starting.
/// At a load of 690 one composed a board in 14 s, its engine 21 s behind, and the app, its
/// connection silent for 20 s, found it answering nobody and started another (2026-12-08). Starting
/// one takes the job out of launchd first, which ended the server and the 7 agents and 3
/// terminals it ran. So a start waits for it to answer (`answer`, `since` saying how long it has
/// waited), and starts one only once the lock is free (it went), or, for the app, you ask from the
/// loading screen (`fresh`, `start_fresh`). A start that has just ended a server in its exec for a
/// fresh one starts beside it without coming here (`ensure_under`); a later one comes here, since
/// the server that started beside it, which may be running agents by now, may be what's busy.
/// Nothing ends it on its own: a server that holds its files is there, and only
/// you can weigh what ending it ends. The wait goes `BUSY_ROUND` at a time and then says it's
/// `BUSY`: the command's ends so, and it reads the files instead; the app's goes round again,
/// letting go of the start lock meanwhile for the commands waiting on it. `app` is when the app's
/// wait began (`busy_began`), for its windows to say; the command's is none, and says nothing.
fn wait_out_busy(support: &std::path::Path, app: Option<i64>, mut answer: impl FnMut() -> Option<Status>, mut fresh: impl FnMut() -> bool, mut since: impl FnMut() -> Duration, waits: &mut dyn FnMut(Waiting)) -> Result<Option<Status>, String> {
    let gone = || run_lock(support).is_ok();
    if gone() {
        return Ok(None);
    }
    if let Some(began) = app {
        eprintln!("Codealong's server holds its files but hasn't answered for {} s: waiting for it rather than starting another, which would end it.", (util::now_ms() - began).max(0) / 1000);
        // Start fresh ends it by taking its job out of launchd (`launch`), which only macOS has.
        waits(Waiting::Busy { since: began, can_stop: os::is_macos() });
    }
    loop {
        if let Some(s) = answer() {
            return Ok(Some(s));
        }
        if gone() {
            return Ok(None);
        }
        if app.is_some() && fresh() {
            eprintln!("Starting Codealong's server afresh in place of the one too busy to answer, as you asked.");
            return Ok(None);
        }
        if since() >= BUSY_ROUND {
            return Err(BUSY.into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// When the app's wait on a server too busy to answer began: kept across its rounds, and now for
/// one that begins, when a Start fresh asked of another wait goes too.
fn busy_began() -> i64 {
    let began = BUSY_SINCE.load(Ordering::SeqCst);
    if began != 0 {
        return began;
    }
    FRESH.store(false, Ordering::SeqCst);
    let now = util::now_ms();
    BUSY_SINCE.store(now, Ordering::SeqCst);
    now
}

/// Whether a look `waited` into a wait for a server becoming a new build finds it in its exec: its
/// list of what it hands over, in `support`, is there, written since `since` (`in_exec`), and
/// while the last look found it in it (`exec`), the run lock is still held, looked at again every
/// `LOCK_LOOKS` (`looked`, when it last was), as a server whose exec fails, or that's ended in it,
/// lets go of the lock as it goes and leaves its list. The first is `LOCK_LOOKS` after the list
/// is first seen, so an exec of the usual seconds isn't looked at. A look takes the lock for a
/// moment when it's free, and only just after the list was seen there: until the new build takes
/// the list (`take_handover`, before anything else it does), it hasn't tried for the lock, and
/// it tries again for a while when it finds it taken (`take_run_lock`).
fn still_in_exec(support: &std::path::Path, since: std::time::SystemTime, exec: Exec, waited: Duration, looked: &mut Duration) -> bool {
    let there = in_exec(&support.join("handover").join(HANDOVER_LIST), since);
    if there && exec == Exec::Unseen {
        *looked = waited;
    }
    if !there || exec != Exec::In || waited.saturating_sub(*looked) < LOCK_LOOKS {
        return there;
    }
    *looked = waited;
    run_lock(support).is_err()
}

/// How often a wait for a server in its exec looks at the run lock again (`still_in_exec`).
const LOCK_LOOKS: Duration = Duration::from_secs(2);

/// The run lock for a server starting (`run_lock`), which a build that was `handed_over` tries
/// for again for up to `HANDED_LOCK_WAIT`, `wait`ing between tries: a start waiting out the exec
/// it came out of takes the lock for a moment when it looks at it (`still_in_exec`), and at the
/// loads slow execs come at a thread can sit unscheduled for seconds holding it. Failing then
/// would end every terminal and agent it was handed. Any other start fails at once, as the lock
/// taken says another server runs.
fn take_run_lock(support: &std::path::Path, handed_over: bool, mut wait: impl FnMut(Duration)) -> Result<std::fs::File, String> {
    let mut waited = Duration::ZERO;
    loop {
        match run_lock(support) {
            Err(_) if handed_over && waited < HANDED_LOCK_WAIT => {
                wait(LOCK_RETRY);
                waited += LOCK_RETRY;
            }
            got => return got,
        }
    }
}

/// How long a build handed over tries for the run lock (`take_run_lock`), within what one just
/// started has to answer (`START_WAIT`), and how long between tries.
const HANDED_LOCK_WAIT: Duration = Duration::from_secs(10);
const LOCK_RETRY: Duration = Duration::from_millis(50);

/// What a start finding no server answering takes a list of what one hands over, written `age`
/// ago, with the run lock `held` or not, to say of its exec: None when it's past waiting for.
fn exec_found(age: Duration, held: bool) -> Option<Exec> {
    (age < UNASKED_EXEC_WAIT).then_some(if held { Exec::In } else { Exec::LeftAt(age) })
}

/// A list of what a server hands over that's still there once a server has the run lock is one
/// a hand-over that failed left: the build it was handed to took it before trying for the lock
/// (`take_handover`), and a server in its exec would hold the lock. Cleared, so that a start
/// finding this server slow to answer, or stopped, doesn't take it for one in its exec and wait
/// for it (`wait_out_exec`).
fn clear_left_list(support: &std::path::Path) {
    let _ = std::fs::remove_file(support.join("handover").join(HANDOVER_LIST));
}

/// Whether a server asked at `asked_at` to become this build is in its exec: the list of what it
/// hands over (`list`), written last before its exec, is there, written since it was asked (a
/// second's leeway for a file system that keeps whole seconds), and no new build has taken it.
fn in_exec(list: &std::path::Path, asked_at: std::time::SystemTime) -> bool {
    let since = asked_at.checked_sub(Duration::from_secs(1)).unwrap_or(asked_at);
    std::fs::metadata(list).and_then(|m| m.modified()).is_ok_and(|at| at >= since)
}

/// When a server slow to become this build has what its threads are doing recorded (perf.rs
/// `sample_handover`): well past the 0.3 to 7 s one takes, and again before `HAND_OVER_WAIT` gives
/// up on it, to show whether it moved.
const HAND_OVER_SAMPLES: [Duration; 2] = [Duration::from_secs(15), Duration::from_secs(45)];

/// How many of `HAND_OVER_SAMPLES` a hand-over that has `waited` is past, when that's more than
/// the `taken` already recorded. Marks passed between two looks (a look waits up to 2 s for the
/// server, and a Mac asleep far longer) are one recording, not one for each a moment apart, which
/// would share a file name to the second and take each other's stacks.
fn hand_over_marks_passed(waited: Duration, taken: usize) -> Option<usize> {
    let passed = HAND_OVER_SAMPLES.iter().filter(|at| waited >= **at).count();
    (passed > taken).then_some(passed)
}

/// Keeps, for the life of the process, the lock one server for a folder of Codealong's files holds
/// beside them, however it was started (launchd, by hand, or in the app): two starting together,
/// with a socket left by a crash, would each take the other's new socket for that one and remove
/// it. The system lets it go as the process ends, crashed or not.
fn keep_run_lock(file: std::fs::File) {
    static HELD: OnceLock<std::fs::File> = OnceLock::new();
    let _ = HELD.set(file);
}

/// The run lock for the files in `dir`, held for as long as the file is open.
fn run_lock(dir: &std::path::Path) -> Result<std::fs::File, String> {
    let _ = std::fs::create_dir_all(dir);
    let path = dir.join("server.run.lock");
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(|e| format!("Couldn't open {}: {e}", path.display()))?;
    // Each open is a lock of its own, so a second start in this process is refused as another's is.
    if file.try_lock().is_err() {
        return Err("Another of Codealong's servers is running for these files.".into());
    }
    Ok(file)
}

/// Sends a session what a command you ran for it printed, as yours (terminal.rs `report_ended`):
/// not to one that takes a message only pasted into its app (send.rs `pasted_only`). To a bot that
/// keeps no session now, by its stand-in key (terminal.rs `goes_to`), as what you write to it goes.
fn tell_run(engine: &Handle, peers: &peers::Peers, key: &str, text: String) -> Result<(), String> {
    if let Some(bot) = bots::id_of_stand_in(key) {
        return tell_bot_run(&config::support_dir(), &engine.board(), bot, &text);
    }
    let cfg = config::current().map_err(words)?;
    let way = send::way_in(&engine.board(), &cfg, key).map_err(words)?;
    if way.as_ref().is_some_and(send::pasted_only) {
        return Err("it takes a message only pasted into its app, so it wasn't sent.".into());
    }
    let sent = actions::run(engine, peers, api::SESSION_SEND, key, actions::params::Send { text, ..Default::default() })?;
    match sent.get("opened").and_then(serde_json::Value::as_bool) {
        Some(true) => Err("its app opened with it to paste, which nobody did.".into()),
        _ => Ok(()),
    }
}

/// Has the bot `id` take what a command you ran for an earlier session of its printed, with
/// Codealong's data folder `support`: the session it starts next has it.
fn tell_bot_run(support: &std::path::Path, board: &crate::model::Board, id: &str, text: &str) -> Result<(), String> {
    let item = board.bots.iter().find(|b| b.bot.id == id).ok_or("its bot isn't here any more.")?;
    bots::send_in(support, &item.bot, text, None, Some(board), util::now_ms()).map(|_| ()).map_err(words)
}

/// Whatever answers on the socket now: a server, or an app from before there were servers.
pub fn running() -> Option<Status> {
    running_within(Duration::from_secs(5))
}

fn running_within(wait: Duration) -> Option<Status> {
    match server::ask_within(&Request::Status, wait) {
        Some(Ok(v)) => serde_json::from_value(v).ok(),
        _ => None,
    }
}

/// This process's binary (codealong-sys's procs.rs), which a server is told apart by and runs.
pub use codealong_sys::procs::this_binary;

/// Whether a status is a server's, not an app's from before there were servers.
pub fn is_server(s: &Status) -> bool {
    s.role.as_deref() == Some(ROLE)
}

/// Whether a server is this build's own: the same binary, built with the same engine. Codealong
/// Dev relaunched with only its windows changed is: its bundle is replaced where it was. A server
/// another binary runs isn't, even of the same engine (Codealong beside Codealong Dev, a debug
/// build in a worktree), since what it installs and starts comes from where it runs.
pub fn ours(s: &Status) -> bool {
    is_server(s) && same_build(s.engine.as_deref(), s.exe.as_deref())
}

/// Whether a process that says it runs `exe`, built with `engine`, is this build.
pub fn same_build(engine: Option<&str>, exe: Option<&str>) -> bool {
    engine == Some(ENGINE) && exe.map(PathBuf::from) == this_binary()
}

/// What `ensure` says to an app when the server that isn't its build's has an app on it opened
/// after this one: that one stays, and this one gives way rather than replacing its server.
pub const GIVE_WAY: &str = "A Codealong opened after this one runs on that server.";

/// The server, started when none answers. With `own`, a server that isn't this build's (`ours`)
/// is replaced, as an app wants (view.rs), unless an app opened after `since` is on it
/// (`GIVE_WAY`); without, whichever answers will do, as the command takes it. Starts are one at a
/// time for the folder of files, so a command and an app starting together start one between
/// them, and two apps opening together decide here which of them stays.
pub fn ensure(own: bool, since: Option<i64>) -> Result<Status, String> {
    ensure_held(own, since, &mut |_| {}).map(|(s, _)| s)
}

/// What a start is waiting on, from when (ms), as it begins to: what an app's windows say while
/// they have no board yet (view.rs `ServerWait`), where a switch of minutes would otherwise read
/// as Codealong stuck reading its sessions (2026-12-03, 755 s).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waiting {
    /// A server of this build starting: seconds.
    Starting { since: i64 },
    /// The server becoming this build in place, its agents and terminals carried over
    /// (`hand_over_from`, `wait_out_exec`): seconds, and minutes at times nothing but ending it,
    /// and them, can cut short (`start_fresh`), which `can_stop` says can be done.
    Switching { since: i64, can_stop: bool },
    /// A server of another build being stopped, ending what it runs, for this build's to start.
    Replacing { since: i64 },
    /// The server running, holding its files, but too busy to answer (`wait_out_busy`): waited on
    /// until it answers or goes, or you start fresh, which `can_stop` says can be done here.
    Busy { since: i64, can_stop: bool },
}

/// Asked for by an app's loading screen (Start fresh) while its start waits on a server switching
/// builds, or one too busy to answer: the wait ends it and starts one of this build in its place
/// (`force_out`, `wait_out_busy`).
static FRESH: AtomicBool = AtomicBool::new(false);

/// What a start says when the server holds its files but doesn't answer (`wait_out_busy`): the
/// command's, which then reads the files itself (cli/client.rs), and the app's at the end of each
/// round of its wait, which it takes up again rather than counting it a failed start (view.rs).
pub const BUSY: &str = "Codealong's server is running but too busy to answer. Try again in a moment.";

/// How long one start waits on a server too busy to answer (`wait_out_busy`): the command once,
/// the app round after round, letting go of the start lock between them. As long as a server just
/// started has to answer.
const BUSY_ROUND: Duration = START_WAIT;

/// When the app's wait on a server too busy to answer began (ms), kept across its rounds for the
/// loading screen's clock and Start fresh; 0 while it isn't waiting on one.
static BUSY_SINCE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// Stops waiting on a server switching to this build, which has taken minutes in its exec, where
/// nothing gets through to it (`exec_waits`): it's ended, with the agents and terminals it carries
/// over, and a server of this build starts beside it at once, so the app has a board in seconds.
/// A server too busy to answer is ended so too, and one started in its place (`wait_out_busy`).
/// The sessions cut off are carried on once it has, as after any server that ended. Taken by the
/// wait under way; one that's not waiting on a switch or a busy server ignores it.
pub fn start_fresh() {
    FRESH.store(true, Ordering::SeqCst);
}

/// What came of asking a server to become this build.
enum Handed {
    /// It did, and answers as it.
    Became(Status),
    /// It was ended for a fresh one as you asked (`start_fresh`): one starts beside it.
    Forced,
    /// It had nothing to hand over, went, or didn't come back as this build in time: replaced.
    Not,
}

/// A server ended in its exec for a fresh one (`force_out`): its pid, and when (ms).
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq)]
struct Forced {
    pid: u32,
    at: i64,
}

/// Where `force_out` says what it ended, for the servers that start while it holds the run lock
/// (`forced_note`).
fn forced_path(support: &std::path::Path) -> PathBuf {
    support.join("handover").join("forced.json")
}

/// Ends the server `pid`, in its exec, for a fresh one to start beside it. A kill waits for the
/// exec to be through (launchd's did too), and then ends it before the new build runs an
/// instruction, so it never acts again; until then it holds the run lock and its socket's
/// listener, which the next server passes over for the time being (`beside_forced`). Its list of
/// what it hands over goes, or every start would wait on it (`wait_out_exec`), and so do the agents
/// and terminals in it.
fn force_out(support: &std::path::Path, pid: u32) {
    let _ = os::procs::signal(pid, os::procs::Signal::Kill);
    clear_left_list(support);
    let said = store::save(&forced_path(support), &Forced { pid, at: util::now_ms() });
    if let Err(e) = said {
        eprintln!("Couldn't note the server ended for a fresh one: {e}");
    }
}

/// What the last `force_out` said. It holds for every start until a server has the run lock
/// (`clear_forced`): the one ended can hold it for many minutes, and the fresh server may start
/// again meanwhile (a crash, or becoming another build, which would otherwise end every agent it
/// was handed).
fn forced_note(support: &std::path::Path) -> Option<Forced> {
    store::read::<Forced>(&forced_path(support), "the server ended for a fresh one").ok().flatten()
}

/// Whether a server was ended for a fresh one (`force_out`) at `since` (ms) or after: by the start
/// that asks, which goes on to start one beside it, where a later start waits on whatever holds
/// the run lock (`wait_out_busy`).
fn forced_since(support: &std::path::Path, since: i64) -> bool {
    forced_note(support).is_some_and(|f| f.at >= since)
}

/// The server ended has gone and a server has the run lock: the note is done.
fn clear_forced(support: &std::path::Path) {
    let _ = std::fs::remove_file(forced_path(support));
}

/// Whether a server starting may go ahead though the run lock is held: by a server ended in its
/// exec for it (`forced`) that's still there, which can't run again; within as long as any start
/// waits for an exec (`UNASKED_EXEC_WAIT`), so a note no server cleared, its pid another
/// process's by then, can't let a start pass the lock of a server that runs.
fn beside_forced(forced: Option<&Forced>, now: i64, alive: impl Fn(u32) -> bool) -> bool {
    forced.is_some_and(|f| (0..UNASKED_EXEC_WAIT.as_millis() as i64).contains(&(now - f.at)) && alive(f.pid))
}

/// Takes the run lock for the server once the one ended in its exec lets go of it, as it ends,
/// and hands it to `keep`; the note that let it start beside goes then (`clear_forced`).
fn once_free(support: PathBuf, keep: impl FnOnce(std::fs::File) + Send + 'static) {
    let _ = std::thread::Builder::new().name("codealong-run-lock".into()).spawn(move || loop {
        if let Ok(run) = run_lock(&support) {
            clear_forced(&support);
            keep(run);
            return;
        }
        std::thread::sleep(Duration::from_secs(1));
    });
}

/// A time as ms since the epoch, as the board keeps times.
fn ms_of(at: std::time::SystemTime) -> i64 {
    at.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// `ensure`, with the start lock still held, for an app to connect to the server under it: an
/// older app's start, waiting on the lock, then finds the newer one connected and gives way, where
/// in between the two it would have found none and replaced the newer one's server. `waits` is
/// told what it waits on as each wait begins (`Waiting`); a server that answers at once is none.
pub fn ensure_held(own: bool, since: Option<i64>, waits: &mut dyn FnMut(Waiting)) -> Result<(Status, store::Lock), String> {
    let one = store::lock(&config::support_dir().join("server")).map_err(words)?;
    let found = ensure_under(own, since, waits)?;
    Ok((found, one))
}

fn ensure_under(own: bool, since: Option<i64>, waits: &mut dyn FnMut(Waiting)) -> Result<Status, String> {
    let support = config::support_dir();
    let asked = util::now_ms();
    let found = match running().or_else(|| {
        let began = Instant::now();
        wait_out_exec(&support, || running_within(Duration::from_secs(2)), move || began.elapsed(), waits)
    }) {
        Some(s) => Some(s),
        // The server in its exec, ended for a fresh one as you asked just now, holds the run lock
        // until its exec is through: one starts beside it (`beside_forced`).
        None if forced_since(&support, asked) => None,
        None => {
            let began = Instant::now();
            let fresh = || FRESH.swap(false, Ordering::SeqCst);
            wait_out_busy(&support, own.then(busy_began), || running_within(Duration::from_secs(2)), fresh, move || began.elapsed(), waits)?
        }
    };
    // Whatever comes next, a wait on a server too busy to answer is over.
    BUSY_SINCE.store(0, Ordering::SeqCst);
    match found {
        Some(s) if !is_server(&s) || !own || ours(&s) => return Ok(s),
        Some(s) if since.is_some_and(|me| s.views.iter().any(|v| v.since > me)) => return Err(GIVE_WAY.into()),
        Some(s) => {
            // One at this binary's path (the app updated where it is) becomes this build, so its
            // terminals carry on; else it's replaced, ending them.
            let handed = if s.hand_over && s.exe.as_deref().map(PathBuf::from) == this_binary() { hand_over_from(&s, waits) } else { Handed::Not };
            match handed {
                Handed::Became(now) => return Ok(now),
                // Ended already, and nothing to wait for: it can't go until its exec is through.
                Handed::Forced => {}
                Handed::Not => {
                    eprintln!("Replacing Codealong's server (pid {}, engine {}, {}) with this build's.", s.pid, s.engine.as_deref().unwrap_or("?"), s.exe.as_deref().unwrap_or("?"));
                    waits(Waiting::Replacing { since: util::now_ms() });
                    stop_it(&s, Request::Quit);
                }
            }
        }
        None => {}
    }
    waits(Waiting::Starting { since: util::now_ms() });
    launch(own)?;
    let until = Instant::now() + START_WAIT;
    while Instant::now() < until {
        if let Some(s) = running_within(Duration::from_secs(2)).filter(is_server) {
            return Ok(s);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("Codealong's server didn't start: {} may say why.", util::tilde(&os::background::log_path())))
}

/// Starts a server of this binary's, as a job of its own, for the app (`own`) or the command.
fn launch(own: bool) -> Result<(), String> {
    launch_for(&config::support_dir(), own || os::dirs::home_is_yours())
}

/// Starts a server for the files in `support`, when `home_ok`: the app starts one in any home (a
/// copy run to debug in one of its own has its own), the command only in yours (os/dirs.rs
/// `home_is_yours`), since in a test's or a script's throwaway home it would outlive the home and
/// what asked for it; it reads the files there instead. Never one that couldn't open its socket,
/// which would end as it started.
fn launch_for(support: &std::path::Path, home_ok: bool) -> Result<(), String> {
    if !home_ok {
        return Err(format!("Codealong's server wasn't started: {} isn't your home, and one started there by the command would outlive it. The app opened with that home starts one.", util::home().display()));
    }
    let socket = server::path_in(support);
    if !os::sock::fits(&socket) {
        return Err(format!("Codealong's server wasn't started: its socket would be {}, a longer path than the system lets a socket have. A home with a shorter path has room for it.", socket.display()));
    }
    let exe = this_binary().ok_or("Couldn't find this program.")?;
    let env = crate::install::server_environment();
    let log = os::background::log_path();
    if let Some(dir) = log.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let job = os::background::Job { exe: &exe, env: &env, log: &log };
    os::background::start(&job, support).map_err(words)
}

/// Stops the server that answers, telling its apps to quit too, and waits for it to go. Whether
/// one was running.
pub fn stop() -> bool {
    let _one = store::lock(&config::support_dir().join("server"));
    match running() {
        Some(s) => {
            stop_it(&s, Request::Quit);
            true
        }
        None => {
            // A job left loaded that runs nothing is taken out all the same.
            os::background::unload(&config::support_dir());
            false
        }
    }
}

/// Starts the server again, for the app's Restart server (menubar.rs): it quits without its apps,
/// which find it gone and start one of their own build as they do when it ends any other way
/// (view.rs `follow`). The start lock is held until the one that quit is gone and its job taken
/// out, so the start waits for that. Whether one was running and quit; one that runs in this
/// process (the app's, after its starts failed) is left be, since it would take the app with it.
pub fn restart() -> bool {
    let _one = store::lock(&config::support_dir().join("server"));
    match running() {
        Some(s) if s.pid == std::process::id() => false,
        Some(s) => {
            stop_it(&s, Request::Restart);
            true
        }
        None => false,
    }
}

/// Asks `s` to quit (`asked`: with its apps, or for them to start it again), and once it's gone
/// or the time is up, takes its job out of launchd, which ends it if it's still there.
fn stop_it(s: &Status, asked: Request) {
    // One too stuck to answer is ended at once rather than waited on.
    if !matches!(server::ask_within(&asked, Duration::from_secs(3)), Some(Ok(_))) {
        // One gone by now is refused.
        let _ = os::procs::signal(s.pid, os::procs::Signal::Terminate);
    }
    let until = Instant::now() + QUIT_WAIT;
    while os::procs::alive(s.pid) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    os::background::unload(&config::support_dir());
    if os::procs::alive(s.pid) {
        // Not launchd's (one started by hand, or on Linux and Windows): ended outright.
        let _ = os::procs::signal(s.pid, os::procs::Signal::Kill);
    }
}

fn build_supervisor(continuer: Arc<Mutex<reconnect::Continuer>>, reviewer: Arc<Mutex<autoreview::Reviewer>>, peers: peers::Peers) -> automate::Supervisor {
    let mut supervisor = automate::Supervisor::new();
    supervisor.add(LimitsAutomation(limits::Mover::default()));
    supervisor.add(crate::expiring::ExpiringAutomation::default());
    supervisor.add(NudgesAutomation(Arc::new(Mutex::new(nudges::Nudger::new()))));
    supervisor.add(ReconnectAutomation(continuer));
    supervisor.add(RerequestAutomation(Arc::new(Mutex::new(rerequest::Rerequester::default()))));
    supervisor.add(HelpersAutomation(Arc::new(Mutex::new(helpers::Reporter::new()))));
    supervisor.add(crate::asknotify::AskNotifyAutomation::new(peers));
    supervisor.add(VoiceAutomation(Arc::new(Mutex::new(crate::bots::voice::Voice::default()))));
    supervisor.add(AutoreviewAutomation(reviewer));
    supervisor.add(crate::pranswers::AsksAutomation::default());
    supervisor.add(AgentDoneAutomation(None));
    supervisor.add(AgentMoveAutomation(None));
    supervisor.add(OutboxAutomation(None));
    supervisor.add(WakeAskAutomation(None));
    supervisor.add(LetOutAutomation);
    supervisor.add(HeldQueueAutomation(Arc::new(Mutex::new(acp::Waited::new()))));
    supervisor.add(UnreadAutomation);
    supervisor.add(PlaceMoveAutomation);
    supervisor.add(crate::transcript_archive::TranscriptArchiveAutomation::default());
    supervisor
}

fn lock_automation<'a, T>(mutex: &'a Mutex<T>, name: &'static str) -> Result<std::sync::MutexGuard<'a, T>, String> {
    mutex.lock().map_err(|_| {
        format!("The {name} automation stopped after an internal error (its state was left inconsistent). Quitting Codealong and its server starts it afresh.")
    })
}

fn dispatch_supervisor(supervisor: &Mutex<automate::Supervisor>, engine: &Handle, board: &crate::model::Board) {
    match supervisor.lock() {
        Ok(mut sup) => sup.on_board(engine, board),
        Err(_) => {
            engine.automation_fault(
                "supervisor",
                Some("Background automations stopped after an internal error. Quitting Codealong and its server starts them afresh.".into()),
            );
        }
    }
}

fn lock_wake<'a, T>(mutex: &'a Mutex<T>, name: &'static str, engine: &Handle) -> Option<std::sync::MutexGuard<'a, T>> {
    match lock_automation(mutex, name) {
        Ok(guard) => Some(guard),
        Err(why) => {
            use std::io::Write;
            let _ = writeln!(std::io::stderr(), "Automation '{name}' wake loop aborted: {why}");
            engine.automation_fault(name, Some(why));
            None
        }
    }
}

struct LimitsAutomation(limits::Mover);
impl automate::Automation for LimitsAutomation {
    fn name(&self) -> &'static str {
        "limits"
    }
    fn on_board(&mut self, engine: &Handle, board: &crate::model::Board) -> Result<(), String> {
        for (key, to) in self.0.due(board, board.generated_at) {
            let engine = engine.clone();
            automate::spawn_worker("codealong-limits-move", move || limits::move_now(&engine, &key, &to));
        }
        Ok(())
    }
}

struct NudgesAutomation(Arc<Mutex<nudges::Nudger>>);
impl automate::Automation for NudgesAutomation {
    fn name(&self) -> &'static str {
        "nudges"
    }
    fn on_board(&mut self, engine: &Handle, board: &crate::model::Board) -> Result<(), String> {
        let (due, wake) = {
            let mut n = lock_automation(&self.0, self.name())?;
            (n.due_with(board, &engine.archived(), board.generated_at), n.wake())
        };
        if !due.is_empty() {
            let (engine, nudger) = (engine.clone(), self.0.clone());
            automate::spawn_worker("codealong-nudges", move || nudges::send_now(&engine, &nudger, due));
        }
        if let Some(at) = wake {
            let (engine, nudger) = (engine.clone(), self.0.clone());
            automate::spawn_wake_loop("codealong-nudges-wake", at, move |at| {
                let (board, archived) = engine.snapshot();
                let (due, next) = lock_wake(&nudger, "nudges", &engine)?.woke_with(at, &board, &archived, util::now_ms());
                if !due.is_empty() {
                    let (engine, nudger) = (engine.clone(), nudger.clone());
                    automate::spawn_worker("codealong-nudges", move || nudges::send_now(&engine, &nudger, due));
                }
                next
            });
        }
        Ok(())
    }
}

fn spawn_reconnect_worker(engine: Handle, continuer: Arc<Mutex<reconnect::Continuer>>, due: reconnect::Due) {
    automate::spawn_worker("codealong-reconnect", move || {
        reconnect::send_now(&engine, &continuer, due);
        let wake = lock_wake(&continuer, "reconnect", &engine).and_then(|mut c| c.wake());
        if let Some(at) = wake {
            spawn_reconnect_wake(engine, continuer, at);
        }
    });
}

fn spawn_reconnect_wake(engine: Handle, continuer: Arc<Mutex<reconnect::Continuer>>, at: i64) {
    automate::spawn_wake_loop("codealong-reconnect-wake", at, move |at| {
        let cut_offs = config::current().is_ok_and(|c| c.sessions.continue_after_restart);
        let board = engine.board();
        let (due, next) = {
            let mut c = lock_wake(&continuer, "reconnect", &engine)?;
            let work = c.woke(at, &board, util::now_ms(), cut_offs);
            c.report_dns(&engine);
            work
        };
        if !due.is_empty() {
            spawn_reconnect_worker(engine.clone(), continuer.clone(), due);
        }
        next
    });
}

struct ReconnectAutomation(Arc<Mutex<reconnect::Continuer>>);
impl automate::Automation for ReconnectAutomation {
    fn name(&self) -> &'static str {
        "reconnect"
    }
    fn on_board(&mut self, engine: &Handle, board: &crate::model::Board) -> Result<(), String> {
        let cut_offs = config::current().is_ok_and(|c| c.sessions.continue_after_restart);
        let (due, wake) = {
            let mut c = lock_automation(&self.0, self.name())?;
            let due = c.due(board, board.generated_at, cut_offs);
            c.report_dns(engine);
            (due, c.wake())
        };
        if !due.is_empty() {
            spawn_reconnect_worker(engine.clone(), self.0.clone(), due);
        }
        if let Some(at) = wake {
            spawn_reconnect_wake(engine.clone(), self.0.clone(), at);
        }
        Ok(())
    }
}

fn spawn_rerequest_worker(engine: Handle, rerequester: Arc<Mutex<rerequest::Rerequester>>, due: Vec<rerequest::Job>) {
    automate::spawn_worker("codealong-rerequest", move || {
        rerequest::send_now(&engine, &rerequester, due);
        let wake = lock_wake(&rerequester, "rerequest", &engine).and_then(|mut r| r.wake());
        if let Some(at) = wake {
            spawn_rerequest_wake(engine, rerequester, at);
        }
    });
}

fn spawn_rerequest_wake(engine: Handle, rerequester: Arc<Mutex<rerequest::Rerequester>>, at: i64) {
    automate::spawn_wake_loop("codealong-rerequest-wake", at, move |at| {
        let Ok(cfg) = config::current() else { return None };
        let board = engine.board();
        let (due, next) = lock_wake(&rerequester, "rerequest", &engine)?.woke(at, &board, &cfg.pull_requests, util::now_ms());
        if !due.is_empty() {
            spawn_rerequest_worker(engine.clone(), rerequester.clone(), due);
        }
        next
    });
}

struct RerequestAutomation(Arc<Mutex<rerequest::Rerequester>>);
impl automate::Automation for RerequestAutomation {
    fn name(&self) -> &'static str {
        "rerequest"
    }
    fn on_board(&mut self, engine: &Handle, board: &crate::model::Board) -> Result<(), String> {
        let Ok(cfg) = config::current() else { return Ok(()) };
        let (due, wake) = {
            let mut r = lock_automation(&self.0, self.name())?;
            (r.due(board, &cfg.pull_requests, board.generated_at), r.wake())
        };
        if !due.is_empty() {
            spawn_rerequest_worker(engine.clone(), self.0.clone(), due);
        }
        if let Some(at) = wake {
            spawn_rerequest_wake(engine.clone(), self.0.clone(), at);
        }
        Ok(())
    }
}

/// Bots' conversations (bots/voice.rs): each bot session's turns read into its bot's log as they
/// end, and its session quiet or not by whether they said something to you.
struct VoiceAutomation(Arc<Mutex<crate::bots::voice::Voice>>);
impl automate::Automation for VoiceAutomation {
    fn name(&self) -> &'static str {
        "bot-voice"
    }
    fn on_board(&mut self, engine: &Handle, board: &crate::model::Board) -> Result<(), String> {
        use crate::bots::voice;
        let support = crate::config::support_dir();
        let jobs = lock_automation(&self.0, self.name())?.due_in(&support, board, Some(&engine.archived()), |bot, key, n| voice::known(&voice::read_in(&support, bot), key, n), |bot| voice::last_session(&voice::read_in(&support, bot)));
        if !jobs.is_empty() {
            let (engine, state) = (engine.clone(), self.0.clone());
            automate::spawn_worker("codealong-bot-voice", move || voice::run(&engine, &state, jobs));
        }
        Ok(())
    }
}

struct HelpersAutomation(Arc<Mutex<helpers::Reporter>>);
impl automate::Automation for HelpersAutomation {
    fn name(&self) -> &'static str {
        "helpers"
    }
    fn on_board(&mut self, engine: &Handle, board: &crate::model::Board) -> Result<(), String> {
        let starts = origins::current();
        let (snap_board, snap_archived) = engine.try_snapshot().map_err(|e| e.to_string())?;
        let empty = crate::archived::ArchivedIndex::default();
        let (use_board, archived, now) = if snap_board.rev > 0 && snap_board.rev >= board.rev {
            (&*snap_board, &*snap_archived, board.generated_at.max(snap_board.generated_at))
        } else {
            let archived = if snap_board.rev == board.rev { &*snap_archived } else { &empty };
            (board, archived, board.generated_at)
        };
        let (due, wake, seen) = {
            let mut r = lock_automation(&self.0, self.name())?;
            (r.due_with(&starts, use_board, archived, now), r.wake(), r.take_seen_starts())
        };
        if !seen.is_empty() {
            automate::spawn_worker("codealong-helpers-seen", move || origins::noted_seen(&seen));
        }
        if !due.is_empty() {
            let (engine, reporter) = (engine.clone(), self.0.clone());
            automate::spawn_worker("codealong-helpers", move || helpers::send_now(&engine, &reporter, due));
        }
        if let Some(at) = wake {
            let (engine, reporter) = (engine.clone(), self.0.clone());
            automate::spawn_wake_loop("codealong-helpers-wake", at, move |at| {
                let (board, archived) = match engine.try_snapshot() {
                    Ok(pair) => pair,
                    Err(e) => {
                        engine.automation_fault("helpers", Some(e.to_string()));
                        return None;
                    }
                };
                let (due, next, seen) = {
                    let mut r = lock_wake(&reporter, "helpers", &engine)?;
                    let (due, next) = r.woke_with(at, &origins::current(), &board, &archived, util::now_ms());
                    (due, next, r.take_seen_starts())
                };
                if !seen.is_empty() {
                    automate::spawn_worker("codealong-helpers-seen", move || origins::noted_seen(&seen));
                }
                if !due.is_empty() {
                    let (engine, reporter) = (engine.clone(), reporter.clone());
                    automate::spawn_worker("codealong-helpers", move || helpers::send_now(&engine, &reporter, due));
                }
                next
            });
        }
        Ok(())
    }
}

fn spawn_autoreview_worker(engine: Handle, reviewer: Arc<Mutex<autoreview::Reviewer>>, job: autoreview::Job) {
    automate::spawn_worker("codealong-autoreview", move || {
        autoreview::run(&engine, &reviewer, job);
        let wake = lock_wake(&reviewer, "autoreview", &engine).and_then(|mut r| r.wake());
        if let Some(at) = wake {
            spawn_autoreview_wake(engine, reviewer, at);
        }
    });
}

fn spawn_autoreview_wake(engine: Handle, reviewer: Arc<Mutex<autoreview::Reviewer>>, at: i64) {
    automate::spawn_wake_loop("codealong-autoreview-wake", at, move |at| {
        let cfg = config::current().unwrap_or_default();
        let board = engine.board();
        let (due, next) = lock_wake(&reviewer, "autoreview", &engine)?.woke_with(at, &board, &board.reviews, &cfg, &crate::util::home(), util::now_ms());
        for job in due {
            spawn_autoreview_worker(engine.clone(), reviewer.clone(), job);
        }
        next
    });
}

struct AutoreviewAutomation(Arc<Mutex<autoreview::Reviewer>>);
impl automate::Automation for AutoreviewAutomation {
    fn name(&self) -> &'static str {
        "autoreview"
    }
    fn on_board(&mut self, engine: &Handle, board: &crate::model::Board) -> Result<(), String> {
        let cfg = config::current().unwrap_or_default();
        let queued_reviews = acp::queued_review_refs();
        let (due, stale, wake) = {
            let mut r = lock_automation(&self.0, self.name())?;
            let due = r.due_with(board, &board.reviews, &cfg, &crate::util::home(), board.generated_at);
            let stale = if queued_reviews.is_empty() {
                std::collections::HashSet::new()
            } else {
                r.stale_queued_reviews(board, &queued_reviews)
            };
            (due, stale, r.wake())
        };
        if !stale.is_empty() {
            acp::drop_stale_reviews(&stale);
        }
        for job in due {
            spawn_autoreview_worker(engine.clone(), self.0.clone(), job);
        }
        if let Some(at) = wake {
            spawn_autoreview_wake(engine.clone(), self.0.clone(), at);
        }
        Ok(())
    }
}

struct AgentDoneAutomation(Option<Arc<Mutex<agentdone::Waiting>>>);
impl automate::Automation for AgentDoneAutomation {
    fn name(&self) -> &'static str {
        "agentdone"
    }
    fn on_board(&mut self, engine: &Handle, board: &crate::model::Board) -> Result<(), String> {
        match &self.0 {
            Some(state) => agentdone::end_due_on(state, engine, board, board.generated_at),
            None => agentdone::end_due(engine, board, board.generated_at),
        }
    }
}

/// Moves a session where you picked for it once it's free (placemove.rs).
struct PlaceMoveAutomation;
impl automate::Automation for PlaceMoveAutomation {
    fn name(&self) -> &'static str {
        "placemove"
    }
    fn on_board(&mut self, engine: &Handle, board: &crate::model::Board) -> Result<(), String> {
        crate::placemove::tick(engine, board);
        Ok(())
    }
}

struct AgentMoveAutomation(Option<Arc<Mutex<agentmove::Queue>>>);
impl automate::Automation for AgentMoveAutomation {
    fn name(&self) -> &'static str {
        "agentmove"
    }
    fn on_board(&mut self, engine: &Handle, board: &crate::model::Board) -> Result<(), String> {
        match &self.0 {
            Some(state) => agentmove::tick_on(state, engine, board, board.generated_at),
            None => agentmove::tick(engine, board, board.generated_at),
        }
    }
}

struct OutboxAutomation(Option<Arc<Mutex<outbox::Outbox>>>);
impl automate::Automation for OutboxAutomation {
    fn name(&self) -> &'static str {
        "outbox"
    }
    fn on_board(&mut self, engine: &Handle, board: &crate::model::Board) -> Result<(), String> {
        match &self.0 {
            Some(state) => outbox::send_due_on(state, engine, board, util::now_ms()),
            None => outbox::send_due(engine, board, util::now_ms()),
        }
    }
}

struct WakeAskAutomation(Option<Arc<Mutex<crate::wakeask::Store>>>);
impl automate::Automation for WakeAskAutomation {
    fn name(&self) -> &'static str {
        "wakeask"
    }
    fn on_board(&mut self, engine: &Handle, board: &crate::model::Board) -> Result<(), String> {
        match &self.0 {
            Some(state) => crate::wakeask::tick_on(state, engine, board, util::now_ms()),
            None => crate::wakeask::tick(engine, board, util::now_ms()),
        }
    }
}

/// A boundary group's message held for a session since archived goes, and its sender is told
/// (letout.rs `on_board`).
struct LetOutAutomation;
impl automate::Automation for LetOutAutomation {
    fn name(&self) -> &'static str {
        "letout"
    }
    fn on_board(&mut self, engine: &Handle, board: &crate::model::Board) -> Result<(), String> {
        crate::letout::on_board(engine, board);
        Ok(())
    }
}

/// Other agents' messages a session Codealong runs dropped unread, as its turn was stopped or
/// ended, are told to the agents that sent them (unread.rs, of what acp/queue/unread.rs notes).
struct UnreadAutomation;
impl automate::Automation for UnreadAutomation {
    fn name(&self) -> &'static str {
        "unread"
    }
    fn on_board(&mut self, engine: &Handle, board: &crate::model::Board) -> Result<(), String> {
        crate::unread::on_board(engine, board);
        Ok(())
    }
}

/// What waited for a hosted session's turn goes into it: while its adapter holds that turn open
/// only for its background agents (`acp::steer_held_queues`), and once a message from Codealong
/// or another agent has waited five minutes for a turn still running (`acp::Waited`), looked at
/// again then though no board comes.
struct HeldQueueAutomation(Arc<Mutex<acp::Waited>>);
impl automate::Automation for HeldQueueAutomation {
    fn name(&self) -> &'static str {
        "held-queue"
    }
    fn on_board(&mut self, engine: &Handle, board: &crate::model::Board) -> Result<(), String> {
        let report = {
            let engine = engine.clone();
            move |went| engine.went(crate::engine::Trouble::HeldQueue, went)
        };
        acp::steer_held_queues(board, report.clone());
        let turns = acp::waited_turns(board);
        let (due, wake) = {
            let mut w = lock_automation(&self.0, self.name())?;
            (w.on_turns(&turns, board.rev, board.generated_at), w.wake())
        };
        acp::steer_waited(due, &self.0, report.clone());
        if let Some(at) = wake {
            let (engine, waited) = (engine.clone(), self.0.clone());
            automate::spawn_wake_loop("codealong-waited-wake", at, move |at| {
                let board = engine.board();
                let turns = acp::waited_turns(&board);
                let (due, next) = lock_wake(&waited, "held-queue", &engine)?.woke(at, &turns, board.rev, util::now_ms());
                acp::steer_waited(due, &waited, report.clone());
                next
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server whose engine worked and then couldn't go on ends in an error, for launchd to
    /// start it afresh; one whose engine never got through its first scan ends as a server
    /// that's done, so it isn't started every ten seconds to fall the same way.
    #[test]
    fn a_server_that_worked_ends_in_an_error_and_one_that_never_started_ends_done() {
        assert_eq!((last_exit(true), last_exit(false)), (70, 0));
    }

    /// What a command you ran for a bot's session printed goes to the bot itself while it keeps no
    /// session, as what you write to it does: noted as yours, for its next session to start on.
    #[test]
    fn what_a_run_printed_waits_with_a_bot_that_keeps_no_session() {
        let dir = crate::fixtures::scratch("run-to-a-bot");
        let bot = bots::Bot { id: "b-1".into(), slug: "atlas".into(), name: "Atlas".into(), ..Default::default() };
        let board = crate::model::Board { bots: vec![bots::Item { bot, ..Default::default() }], ..Default::default() };
        tell_bot_run(&dir, &board, "b-1", "[Codealong · user ran in terminal · exit 0]").unwrap();
        let fired: Vec<_> = schedules::load_runs_in(&dir).unwrap().fired.into_iter().map(|f| (f.schedule, f.text, f.codealong)).collect();
        assert_eq!(fired, [("b-1".to_string(), "[Codealong · user ran in terminal · exit 0]".to_string(), false)]);
        assert_eq!(bots::voice::read_in(&dir, "b-1").last().map(|e| e.kind), Some(bots::voice::Kind::You));
        assert!(tell_bot_run(&dir, &board, "b-gone", "text").is_err());
    }

    /// A hand-over that hasn't come back is recorded once it's well past what one takes, and
    /// again later, each mark once and marks passed together once, and never before.
    #[test]
    fn a_slow_hand_over_is_recorded_at_each_mark_once() {
        let s = Duration::from_secs;
        assert_eq!(hand_over_marks_passed(s(7), 0), None, "within what a hand-over takes");
        assert_eq!(hand_over_marks_passed(s(15), 0), Some(1));
        assert_eq!(hand_over_marks_passed(s(20), 1), None, "the first taken, the second not yet due");
        assert_eq!(hand_over_marks_passed(s(45), 1), Some(2));
        assert_eq!(hand_over_marks_passed(s(59), 2), None, "both taken");
        // A wait that got past both marks between looks is recorded once, for both.
        assert_eq!(hand_over_marks_passed(s(50), 0), Some(2));
        assert_eq!(hand_over_marks_passed(s(51), 2), None, "and not again at the next look");
        assert!(HAND_OVER_SAMPLES.iter().all(|at| *at < HAND_OVER_WAIT), "each before the app gives up on it");
    }

    /// A server still in its exec when `HAND_OVER_WAIT` is up is waited on, not replaced: the
    /// exec holds the run lock, so nothing could start in its place, and the Terminate a replacing
    /// app sent waited and ended the new build as its exec got through, with every agent handed to
    /// it (2026-12-03: 75 s in its exec). One that never got to its exec, or whose new build
    /// doesn't answer, is given up on as before.
    #[test]
    fn a_server_in_its_exec_is_waited_on_past_the_hand_over_wait() {
        let s = Duration::from_secs;
        // In its exec from 3 s after the ask to 75 s, the new build answering at 77 s.
        let mut exec = Exec::Unseen;
        for at in (0..77).map(s) {
            exec = exec.look(at, (s(3)..s(75)).contains(&at));
            assert!(hand_over_waits(at, exec), "waited on {at:?} after the ask");
        }
        assert_eq!(exec, Exec::LeftAt(s(75)));
        // Never seen in its exec (held up before it): given up on at `HAND_OVER_WAIT`, as before.
        assert!(hand_over_waits(HAND_OVER_WAIT - s(1), Exec::Unseen));
        assert!(!hand_over_waits(HAND_OVER_WAIT, Exec::Unseen));
        // Out of its exec and not answering: the new build has what a server just started has.
        assert!(hand_over_waits(s(75) + START_WAIT - s(1), Exec::LeftAt(s(75))));
        assert!(!hand_over_waits(s(75) + START_WAIT, Exec::LeftAt(s(75))));
        // In its exec all along: waited on however long it takes, as nothing can start in its
        // place meanwhile (2026-12-03: one took over 8 minutes, and giving up at five ended it).
        assert!(hand_over_waits(s(170), Exec::In));
        assert!(hand_over_waits(s(9 * 60), Exec::In));
        assert!(hand_over_waits(s(60 * 60), Exec::In));
    }

    /// The new build's time to answer counts from the first look that finds the exec over, not
    /// from the last that found it going on: a waiting thread unscheduled for longer than
    /// `START_WAIT` at a load of hundreds would otherwise give up on a build just started, and end
    /// it. A list gone doesn't come back to keep a wait going.
    #[test]
    fn a_new_builds_time_to_answer_counts_from_when_its_exec_is_seen_over() {
        let s = Duration::from_secs;
        // Seen in its exec at 60 s, the next look 23 s later finding it over.
        let exec = Exec::In.look(s(83), false);
        assert_eq!(exec, Exec::LeftAt(s(83)));
        assert!(hand_over_waits(s(83), exec));
        assert!(hand_over_waits(s(83) + START_WAIT - s(1), exec));
        assert!(!hand_over_waits(s(83) + START_WAIT, exec));
        assert_eq!(exec.look(s(90), true), exec, "over for good");
        assert_eq!(Exec::Unseen.look(s(5), false), Exec::Unseen);
    }

    /// A start that comes after the app that asked has gone (a relaunch quits it), and finds
    /// nobody answering, waits for a server in its exec as that app would have, rather than
    /// launching one, which would take the job out of launchd and end it with all it hands over.
    #[test]
    fn a_later_start_waits_for_a_server_in_its_exec_rather_than_launching() {
        let s = Duration::from_secs;
        // Its list written 70 s ago, the run lock held: in its exec.
        assert_eq!(exec_found(s(70), true), Some(Exec::In));
        assert!(exec_waits(s(70), Exec::In));
        // The run lock free: its exec is over, or failed; a new build has `START_WAIT` to answer.
        let after = exec_found(s(70), false).unwrap();
        assert!(exec_waits(s(70) + START_WAIT - s(1), after));
        assert!(!exec_waits(s(70) + START_WAIT, after));
        // One written 9 minutes ago is still an exec under way; one from longer ago than any
        // exec takes is no sign of a hand-over going on.
        assert_eq!(exec_found(s(9 * 60), true), Some(Exec::In));
        assert_eq!(exec_found(UNASKED_EXEC_WAIT, true), None);

        // With a list just written and the run lock held, the start waits for the server's
        // answer; with no list it goes on to start one, at once.
        let support = crate::fixtures::scratch("wait-out-exec");
        let held = run_lock(&support).unwrap();
        let asked = std::cell::Cell::new(0);
        let answer = || {
            asked.set(asked.get() + 1);
            (asked.get() == 3).then(|| Status { pid: 7, ..Default::default() })
        };
        let mut said = Vec::new();
        assert!(wait_out_exec(&support, answer, || Duration::ZERO, &mut |w| said.push(w)).is_none(), "no list");
        assert_eq!(asked.get(), 0);
        assert!(said.is_empty(), "nothing waited on, so nothing for the windows to say");
        std::fs::create_dir_all(support.join("handover")).unwrap();
        let list = support.join("handover").join(HANDOVER_LIST);
        std::fs::write(&list, b"{}").unwrap();
        assert_eq!(wait_out_exec(&support, answer, || Duration::ZERO, &mut |w| said.push(w)).map(|s| s.pid), Some(7));
        assert_eq!(asked.get(), 3, "asked until it answered");
        // The windows say it's switching builds, since the list was written: the wait began then.
        let written = ms_of(std::fs::metadata(&list).unwrap().modified().unwrap());
        // A list with no server's pid in it, as from a build before it was kept, can't be ended.
        assert_eq!(said, vec![Waiting::Switching { since: written, can_stop: false }]);
        drop(held);
    }

    /// A server that holds its files but didn't answer, with no hand-over under way, is too busy to
    /// (at a load of 690 on 2026-12-08), and a start that launched one in its place took its job
    /// out of launchd, ending it with the agents and terminals it ran. The command's start waits a
    /// round for its answer and then says it's busy, starting nothing; one whose server has gone
    /// (the run lock free) still starts one at once, as before.
    #[test]
    fn a_server_too_busy_to_answer_is_waited_on_and_never_started_over() {
        let support = crate::fixtures::scratch("busy");
        let held = std::cell::RefCell::new(Some(run_lock(&support).unwrap()));
        let looks = std::cell::Cell::new(0u32);
        // A made-up clock, five seconds a look.
        let since = || Duration::from_secs(5) * looks.get();
        let never = || false;
        let mut said = Vec::new();
        // It answers at the third look.
        let answer = || {
            looks.set(looks.get() + 1);
            (looks.get() == 3).then(|| Status { pid: 7, ..Default::default() })
        };
        assert_eq!(wait_out_busy(&support, None, answer, never, since, &mut |w| said.push(w)).unwrap().map(|s| s.pid), Some(7));
        // It doesn't: a round, then busy, with nothing started.
        looks.set(0);
        let silent = || {
            looks.set(looks.get() + 1);
            None
        };
        assert_eq!(wait_out_busy(&support, None, silent, never, since, &mut |w| said.push(w)).unwrap_err(), BUSY);
        assert!(since() >= BUSY_ROUND && since() <= BUSY_ROUND + Duration::from_secs(5), "a round: {:?}", since());
        assert!(said.is_empty(), "the command's wait has no windows to tell");
        // It goes while it's waited on (the run lock let go of as its process ends): one is started.
        looks.set(0);
        let goes = || {
            looks.set(looks.get() + 1);
            if looks.get() == 2 {
                held.borrow_mut().take();
            }
            None
        };
        assert!(matches!(wait_out_busy(&support, None, goes, never, since, &mut |_| {}), Ok(None)));
        assert_eq!(looks.get(), 2);
        // Gone already: one is started at once, without asking it.
        let asked = std::cell::Cell::new(false);
        let ask = || {
            asked.set(true);
            None
        };
        assert!(matches!(wait_out_busy(&support, None, ask, never, || Duration::ZERO, &mut |_| {}), Ok(None)));
        assert!(!asked.get());
    }

    /// After Start fresh ended a server in its exec, the one ended holds the run lock until its exec
    /// is through, and the server started beside it may be running agents by then: only the start
    /// that ended it starts beside it. A later start that finds nothing answering waits as on any
    /// busy server, rather than taking the new one's job out of launchd.
    #[test]
    fn only_the_start_that_ended_a_server_in_its_exec_starts_beside_it() {
        let support = crate::fixtures::scratch("busy-after-fresh");
        let _held = run_lock(&support).unwrap();
        let mut ended = std::process::Command::new(crate::procs::posix_tool("sh")).args(["-c", "exec sleep 120"]).spawn().unwrap();
        let began = util::now_ms();
        store::save(&forced_path(&support), &Forced { pid: ended.id(), at: began + 5 }).unwrap();
        assert!(forced_since(&support, began), "the start that ended it starts beside it");
        assert!(!forced_since(&support, began + 10_000), "a start that began after doesn't");
        // That later start, with the server started beside it too busy to answer: waited on.
        let looks = std::cell::Cell::new(0u32);
        let silent = || {
            looks.set(looks.get() + 1);
            None
        };
        let since = || Duration::from_secs(5) * looks.get();
        assert_eq!(wait_out_busy(&support, None, silent, || false, since, &mut |_| {}).unwrap_err(), BUSY);
        let _ = ended.kill();
        let _ = ended.wait();
    }

    /// The app's wait tells its windows, as of when it began across its rounds, and starts one in
    /// the busy server's place only when you ask (Start fresh), never by itself.
    #[test]
    fn the_app_waits_on_a_busy_server_round_after_round_until_you_start_fresh() {
        let support = crate::fixtures::scratch("busy-app");
        let _held = run_lock(&support).unwrap();
        let looks = std::cell::Cell::new(0u32);
        let since = || Duration::from_secs(5) * looks.get();
        let silent = || {
            looks.set(looks.get() + 1);
            None
        };
        let began = util::now_ms() - 90_000;
        let mut said = Vec::new();
        for _ in 0..3 {
            looks.set(0);
            assert_eq!(wait_out_busy(&support, Some(began), silent, || false, since, &mut |w| said.push(w)).unwrap_err(), BUSY);
        }
        assert_eq!(said, vec![Waiting::Busy { since: began, can_stop: os::is_macos() }; 3], "the same wait each round, for the screen's clock and its Start fresh");
        // Start fresh pressed at the second look: one is started in its place.
        looks.set(0);
        let pressed = || looks.get() >= 2;
        assert!(matches!(wait_out_busy(&support, Some(began), silent, pressed, since, &mut |_| {}), Ok(None)));
        assert_eq!(looks.get(), 2);
        // The command's start takes no press for its own.
        looks.set(0);
        assert_eq!(wait_out_busy(&support, None, silent, || true, since, &mut |_| {}).unwrap_err(), BUSY);

        // Its rounds keep when it began; a server that answers (`ensure_under`) ends it.
        BUSY_SINCE.store(0, Ordering::SeqCst);
        let first = busy_began();
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(busy_began(), first);
        BUSY_SINCE.store(0, Ordering::SeqCst);
    }

    /// Start fresh on the loading screen ends a server stuck in its exec: the wait kills it, takes
    /// away its list, so no other start waits on it, and says it for the server that starts next,
    /// which may then start beside it (`beside_forced`) though it still holds the run lock.
    #[test]
    fn start_fresh_ends_a_server_in_its_exec_and_lets_the_next_start_beside_it() {
        let support = crate::fixtures::scratch("start-fresh");
        let held = run_lock(&support).unwrap();
        // The server in its exec, which only a kill ends.
        let mut stuck = std::process::Command::new(crate::procs::posix_tool("sh")).args(["-c", "exec sleep 120"]).spawn().unwrap();
        let pid = stuck.id();
        std::fs::create_dir_all(support.join("handover")).unwrap();
        let list = support.join("handover").join(HANDOVER_LIST);
        std::fs::write(&list, serde_json::to_vec(&serde_json::json!({ "version": 1, "pid": pid, "terminals": [] })).unwrap()).unwrap();
        let mut said = Vec::new();
        // Asked for while it waits, and again each look, as another test's wait may take it back.
        let answer = || {
            start_fresh();
            None
        };
        assert!(wait_out_exec(&support, answer, || Duration::ZERO, &mut |w| said.push(w)).is_none(), "gives up, for a fresh one to start");
        assert!(matches!(said[..], [Waiting::Switching { can_stop: true, .. }]), "its pid in the list, it can be stopped: {said:?}");
        let ended = stuck.wait().unwrap();
        assert!(!ended.success(), "killed: {ended:?}");
        assert!(!list.exists(), "no later start waits on its list");
        let forced = forced_note(&support).expect("said for the next start");
        assert_eq!(forced.pid, pid);
        drop(held);
    }

    /// The note holds for every start while the server ended still holds the run lock, which can
    /// be many minutes: the fresh server's next start (a crash, or becoming another build, with
    /// agents handed to it) passes the lock too. It goes once a server has the lock.
    #[test]
    fn the_note_holds_for_every_start_until_a_server_has_the_run_lock() {
        let support = crate::fixtures::scratch("forced-note");
        let held = run_lock(&support).unwrap();
        let mut ended = std::process::Command::new(crate::procs::posix_tool("sh")).args(["-c", "exec sleep 120"]).spawn().unwrap();
        store::save(&forced_path(&support), &Forced { pid: ended.id(), at: util::now_ms() }).unwrap();
        for start in ["the fresh server", "its next start"] {
            let note = forced_note(&support);
            assert!(run_lock(&support).is_err() && beside_forced(note.as_ref(), util::now_ms(), crate::procs::pid_alive), "{start} passes the lock");
        }
        let (kept, got) = std::sync::mpsc::channel();
        once_free(support.clone(), move |run| {
            let _ = kept.send(run);
        });
        std::thread::sleep(Duration::from_millis(1500));
        assert!(forced_note(&support).is_some(), "still held by the one ended");
        drop(held);
        let _run = got.recv_timeout(Duration::from_secs(30)).expect("the lock once it's free");
        assert!(forced_note(&support).is_none(), "done once a server has the lock");
        let _ = ended.kill();
        let _ = ended.wait();
    }

    /// A list left beside a free run lock (a hand-over that failed, up to `UNASKED_EXEC_WAIT` ago)
    /// names a pid that may be another process's by now: Start fresh isn't offered for it, and a
    /// press doesn't signal it.
    #[test]
    fn start_fresh_never_signals_a_list_s_pid_with_the_run_lock_free() {
        let support = crate::fixtures::scratch("start-fresh-free");
        let mut other = std::process::Command::new(crate::procs::posix_tool("sh")).args(["-c", "exec sleep 120"]).spawn().unwrap();
        std::fs::create_dir_all(support.join("handover")).unwrap();
        let list = support.join("handover").join(HANDOVER_LIST);
        std::fs::write(&list, serde_json::to_vec(&serde_json::json!({ "version": 1, "pid": other.id(), "terminals": [] })).unwrap()).unwrap();
        let mut said = Vec::new();
        let answer = || {
            start_fresh();
            None
        };
        let clock = std::cell::Cell::new(Duration::ZERO);
        let since = || {
            clock.set(clock.get() + Duration::from_secs(5));
            clock.get()
        };
        assert!(wait_out_exec(&support, answer, since, &mut |w| said.push(w)).is_none());
        assert!(matches!(said[..], [Waiting::Switching { can_stop: false, .. }]), "not offered: {said:?}");
        assert!(other.try_wait().unwrap().is_none(), "left alone");
        assert!(forced_note(&support).is_none(), "nothing ended, so no start passes the lock for it");
        let _ = other.kill();
        let _ = other.wait();
    }

    /// A start goes ahead beside the run lock's holder only when that's a server ended for a fresh
    /// one, still there: not one ended longer ago than any exec waits, one gone (the lock is free
    /// then), or with nothing said, when the lock says another server runs.
    #[test]
    fn a_start_passes_the_run_lock_only_for_a_server_ended_for_it() {
        let now = 60 * 60 * 1000;
        let f = |ago: i64| Forced { pid: 7, at: now - ago };
        let alive = |pid: u32| pid == 7;
        assert!(beside_forced(Some(&f(5_000)), now, alive));
        assert!(beside_forced(Some(&f(12 * 60 * 1000)), now, alive), "as long as the longest exec seen, and more");
        assert!(!beside_forced(Some(&f(UNASKED_EXEC_WAIT.as_millis() as i64)), now, alive), "too long ago");
        assert!(!beside_forced(Some(&f(-5_000)), now, alive), "from a clock ahead");
        assert!(!beside_forced(Some(&f(5_000)), now, |_| false), "gone, so the lock is free");
        assert!(!beside_forced(None, now, alive));
    }

    /// A server whose exec fails, or that's killed in it, while a later start waits for it lets
    /// go of the run lock and leaves its list: the start waits only what a new build would have
    /// to answer, then starts one, as with no hand-over, rather than for all of
    /// `UNASKED_EXEC_WAIT` with every other start waiting behind it.
    #[test]
    fn a_later_start_stops_waiting_once_the_server_in_its_exec_is_gone() {
        let support = crate::fixtures::scratch("exec-gone");
        let held = std::cell::RefCell::new(Some(run_lock(&support).unwrap()));
        std::fs::create_dir_all(support.join("handover")).unwrap();
        std::fs::write(support.join("handover").join(HANDOVER_LIST), b"{}").unwrap();
        let looks = std::cell::Cell::new(0u32);
        // The server goes at the first look; a made-up clock moves five seconds a look.
        let answer = || {
            held.borrow_mut().take();
            looks.set(looks.get() + 1);
            None
        };
        let since = || Duration::from_secs(5) * looks.get();
        assert!(wait_out_exec(&support, answer, since, &mut |_| {}).is_none());
        let waited = since();
        assert!(waited >= START_WAIT && waited <= START_WAIT + LOCK_LOOKS + Duration::from_secs(10), "gave up {waited:?} in, past what a new build has to answer and well before UNASKED_EXEC_WAIT");
        assert!(support.join("handover").join(HANDOVER_LIST).exists(), "the list left as it was");
    }

    /// While the server in its exec still holds the run lock, the looks at the lock keep a later
    /// start waiting past what a new build has to answer: a slow exec that's alive is never
    /// taken for one that's gone. Once it lets go, the start waits only that.
    #[test]
    fn a_later_start_waits_as_long_as_the_server_in_its_exec_holds_the_run_lock() {
        let support = crate::fixtures::scratch("exec-held");
        let held = std::cell::RefCell::new(Some(run_lock(&support).unwrap()));
        std::fs::create_dir_all(support.join("handover")).unwrap();
        std::fs::write(support.join("handover").join(HANDOVER_LIST), b"{}").unwrap();
        let looks = std::cell::Cell::new(0u32);
        let since = || Duration::from_secs(5) * looks.get();
        // In its exec for 60 s, by a made-up clock five seconds a look, then gone.
        let answer = || {
            looks.set(looks.get() + 1);
            if since() >= Duration::from_secs(60) {
                held.borrow_mut().take();
            }
            None
        };
        assert!(wait_out_exec(&support, answer, since, &mut |_| {}).is_none());
        let waited = since();
        let gone = Duration::from_secs(60);
        assert!(waited >= gone + START_WAIT && waited <= gone + START_WAIT + LOCK_LOOKS + Duration::from_secs(5), "gave up {waited:?} in");
    }

    /// The app that asked goes by the same looks: a list written since its ask with the run lock
    /// held is an exec under way however long it lasts, and the lock let go of with the list still
    /// there (the exec over and the new build not yet started, or a server ended in its exec)
    /// is a new build that has what one just started has to answer.
    #[test]
    fn the_app_that_asked_waits_while_the_run_lock_is_held_and_no_longer() {
        let s = Duration::from_secs;
        let support = crate::fixtures::scratch("asked-exec");
        let held = run_lock(&support).unwrap();
        let asked = std::time::SystemTime::now();
        let mut looked = Duration::ZERO;
        assert!(!still_in_exec(&support, asked, Exec::Unseen, s(1), &mut looked), "no list yet");
        std::fs::create_dir_all(support.join("handover")).unwrap();
        std::fs::write(support.join("handover").join(HANDOVER_LIST), b"{}").unwrap();
        let mut exec = Exec::Unseen;
        for at in (2..9 * 60).step_by(7).map(s) {
            exec = exec.look(at, still_in_exec(&support, asked, exec, at, &mut looked));
            assert_eq!(exec, Exec::In, "{at:?} after the ask");
            assert!(hand_over_waits(at, exec));
        }
        drop(held);
        let at = s(9 * 60);
        exec = exec.look(at, still_in_exec(&support, asked, exec, at, &mut looked));
        assert_eq!(exec, Exec::LeftAt(at), "the lock let go of");
        assert!(hand_over_waits(at + START_WAIT - s(1), exec));
        assert!(!hand_over_waits(at + START_WAIT, exec));
    }

    /// The run lock is first looked at `LOCK_LOOKS` after the list is first seen, however long the
    /// server took to write it, so an exec of the usual seconds isn't looked at, nor its new build
    /// met at the lock.
    #[test]
    fn the_run_lock_is_first_looked_at_a_while_after_the_list_is_seen() {
        let s = Duration::from_secs;
        let support = crate::fixtures::scratch("first-look");
        let asked = std::time::SystemTime::now();
        std::fs::create_dir_all(support.join("handover")).unwrap();
        std::fs::write(support.join("handover").join(HANDOVER_LIST), b"{}").unwrap();
        // The lock free: a look at it would find the exec over.
        let mut looked = Duration::ZERO;
        let mut exec = Exec::Unseen;
        exec = exec.look(s(10), still_in_exec(&support, asked, exec, s(10), &mut looked));
        assert_eq!(exec, Exec::In, "the list first seen 10 s after the ask");
        exec = exec.look(s(11), still_in_exec(&support, asked, exec, s(11), &mut looked));
        assert_eq!(exec, Exec::In, "not looked at a second later");
        exec = exec.look(s(12), still_in_exec(&support, asked, exec, s(12), &mut looked));
        assert_eq!(exec, Exec::LeftAt(s(12)), "looked at once LOCK_LOOKS have gone");
    }

    /// A build handed over tries for the run lock again for a while, so a start waiting out its
    /// exec that has it for a moment as it looks doesn't end it with all it was handed; any other
    /// start fails at once, as another server has it.
    #[test]
    fn a_build_handed_over_tries_again_for_a_run_lock_taken_for_a_moment() {
        let support = crate::fixtures::scratch("handed-lock");
        let held = std::cell::RefCell::new(Some(run_lock(&support).unwrap()));
        let waits = std::cell::Cell::new(0u32);
        assert!(take_run_lock(&support, false, |_| waits.set(waits.get() + 1)).is_err());
        assert_eq!(waits.get(), 0, "not handed over: no waiting");
        let got = take_run_lock(&support, true, |_| {
            waits.set(waits.get() + 1);
            if waits.get() == 3 {
                held.borrow_mut().take();
            }
        });
        assert!(got.is_ok(), "taken once let go of");
        assert_eq!(waits.get(), 3);
        drop(got);
        // Held all along: given up on after `HANDED_LOCK_WAIT`, by a made-up clock.
        let _other = run_lock(&support).unwrap();
        let waited = std::cell::Cell::new(Duration::ZERO);
        assert!(take_run_lock(&support, true, |d| waited.set(waited.get() + d)).is_err());
        assert_eq!(waited.get(), HANDED_LOCK_WAIT);
    }

    /// A start that didn't ask waits for a list with the run lock held only as long after its
    /// writing as an exec could be going on: past that it's one a failed hand-over left beside a
    /// server that holds the lock and has stopped answering, which is replaced as without a list.
    #[test]
    fn a_later_start_gives_up_on_a_list_older_than_any_exec() {
        let support = crate::fixtures::scratch("exec-left");
        let held = run_lock(&support).unwrap();
        std::fs::create_dir_all(support.join("handover")).unwrap();
        std::fs::write(support.join("handover").join(HANDOVER_LIST), b"{}").unwrap();
        let looks = std::cell::Cell::new(0u32);
        let step = Duration::from_secs(5 * 60);
        let since = || step * looks.get();
        let answer = || {
            looks.set(looks.get() + 1);
            None
        };
        assert!(wait_out_exec(&support, answer, since, &mut |_| {}).is_none());
        let waited = since();
        assert!(waited >= UNASKED_EXEC_WAIT && waited <= UNASKED_EXEC_WAIT + step, "gave up {waited:?} in");
        drop(held);
    }

    /// A server that has the run lock clears a list a failed hand-over left, and nothing else
    /// in the hand-over's folder.
    #[test]
    fn a_server_starting_clears_a_list_a_failed_hand_over_left() {
        let support = crate::fixtures::scratch("left-list");
        let dir = support.join("handover");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(HANDOVER_LIST), b"{}").unwrap();
        std::fs::write(dir.join("term-1-1.snap"), b"").unwrap();
        clear_left_list(&support);
        assert!(!dir.join(HANDOVER_LIST).exists());
        assert!(dir.join("term-1-1.snap").exists());
        clear_left_list(&support);
    }

    /// The list of what a server hands over says it's in its exec only while it's there and was
    /// written since the server was asked: one left by an exec that failed before is no sign.
    #[test]
    fn the_list_written_since_the_ask_says_the_server_is_in_its_exec() {
        let dir = crate::fixtures::scratch("in-exec");
        let list = dir.join(HANDOVER_LIST);
        // On a whole second, so the half second before it is kept as the second before it is
        // where times are kept in whole seconds.
        let asked = std::time::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        assert!(!in_exec(&list, asked), "none written");
        std::fs::write(&list, b"{}").unwrap();
        let file = std::fs::File::options().write(true).open(&list).unwrap();
        file.set_modified(asked - Duration::from_secs(30)).unwrap();
        assert!(!in_exec(&list, asked), "left from before the ask");
        file.set_modified(asked - Duration::from_millis(500)).unwrap();
        assert!(in_exec(&list, asked), "within a file system's whole second of the ask");
        file.set_modified(asked + Duration::from_secs(2)).unwrap();
        assert!(in_exec(&list, asked), "written after the ask");
        std::fs::remove_file(&list).unwrap();
        assert!(!in_exec(&list, asked), "taken by the new build");
    }

    /// An app keeps a server only when it's this build's: its binary and its engine.
    #[test]
    fn a_server_is_ours_only_with_our_binary_and_engine() {
        let exe = this_binary().map(|p| p.to_string_lossy().into_owned());
        let ours_now = Status { role: Some(ROLE.into()), engine: Some(ENGINE.into()), exe: exe.clone(), ..Default::default() };
        assert!(ours(&ours_now));
        assert!(!ours(&Status { engine: Some("0000000000000000".into()), ..ours_now.clone() }), "another engine");
        assert!(!ours(&Status { exe: Some("/Applications/Codealong.app/Contents/MacOS/codealong".into()), ..ours_now.clone() }), "another binary");
        assert!(!ours(&Status { role: None, ..ours_now.clone() }), "an app from before there were servers");
        assert!(!ours(&Status { exe: None, ..ours_now }), "a server that doesn't say");
    }

    /// No server is given to launchd for the command in a home that isn't yours (a test's), nor
    /// for anyone whose socket the system couldn't open: launchd would start it again every ten
    /// seconds as it failed, long after the home was gone. Nothing is written for either, and
    /// launchd isn't asked anything.
    #[test]
    fn no_server_is_started_for_a_home_not_yours_or_a_socket_path_too_long() {
        let dir = crate::fixtures::scratch("refused-server");
        let long = dir.join("T/tmp.AdybP1KmpN/home/Library/Application Support/Codealong").join("x".repeat(40));
        let short = dir.join("home/Library/Application Support/Codealong");
        let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = asked.clone();
        crate::procs::stand_in::set(Some(Box::new(move |program, args, _, _| {
            log.borrow_mut().push(format!("{program} {args:?}"));
            Ok(String::new())
        })));
        let (too_long, not_yours) = os::as_if(os::Os::MacOs, || (launch_for(&long, true), launch_for(&short, false)));
        crate::procs::stand_in::set(None);
        let why = too_long.unwrap_err();
        assert!(why.contains("a longer path than the system lets a socket have") && why.contains(&*long.to_string_lossy()), "{why}");
        assert!(not_yours.unwrap_err().contains("isn't your home"));
        assert!(!long.exists() && !short.exists(), "nothing written for either");
        assert!(asked.borrow().is_empty(), "{:?}", asked.borrow());
        assert!(os::sock::fits(&server::path_in(std::path::Path::new("/Users/me/Library/Application Support/Codealong"))));
    }

    /// One server for a folder of files: a second start is refused while the first holds the
    /// lock, in this process or another, and takes it once the first has gone.
    #[test]
    fn one_server_holds_a_folders_run_lock() {
        let dir = crate::fixtures::scratch("run-lock");
        let first = run_lock(&dir).unwrap();
        assert!(run_lock(&dir).unwrap_err().contains("Another of Codealong's servers"));
        drop(first);
        assert!(run_lock(&dir).is_ok());
    }

    /// A `Handover` manifest written by a server before ACP hand-over existed (no `agents` field)
    /// still deserializes cleanly so upgrading across the first build keeps its terminals.
    #[test]
    fn handover_without_agents_field_deserializes() {
        let h: Handover = serde_json::from_str(r#"{"version":1,"terminals":[]}"#).unwrap();
        assert_eq!(h.version, 1);
        assert!(h.terminals.is_empty());
        assert!(h.agents.is_empty());
    }

    #[test]
    fn supervisor_registers_agentdone_agentmove_and_outbox_independently() {
        let continuer = Arc::new(Mutex::new(reconnect::Continuer::default()));
        let reviewer = Arc::new(Mutex::new(autoreview::Reviewer::default()));
        let supervisor = build_supervisor(continuer, reviewer, peers::Peers::for_tests());
        let names = supervisor.names();
        for expected in ["agentdone", "agentmove", "outbox"] {
            assert!(names.contains(&expected), "missing {expected} in {names:?}");
        }
        assert_eq!(names.iter().filter(|&&n| n == "agentdone" || n == "agentmove" || n == "outbox").count(), 3);
    }

    #[test]
    fn poisoned_nudges_automation_surfaces_board_notice_instead_of_silent_noop() {
        let nudger = Arc::new(Mutex::new(nudges::Nudger::new()));
        let to_poison = Arc::clone(&nudger);
        let _ = std::thread::spawn(move || {
            let _guard = to_poison.lock().unwrap();
            panic!("poison nudger");
        })
        .join();
        assert!(nudger.is_poisoned());

        let mut supervisor = automate::Supervisor::new();
        supervisor.add(NudgesAutomation(nudger));
        let (handle, mut next_board) = engine::Handle::for_tests_engine();
        supervisor.on_board(&handle, &crate::model::Board::default());
        let b1 = next_board();
        let notice = b1.notices.iter().find(|n| n.key == "automation-nudges").expect("poisoned nudges surfaces board notice");
        assert!(notice.text.contains("nudges"), "{}", notice.text);
        supervisor.on_board(&handle, &crate::model::Board { rev: 2, ..Default::default() });
        let b2 = next_board();
        assert!(b2.notices.iter().any(|n| n.key == "automation-nudges"), "{:?}", b2.notices);
    }

    #[test]
    fn poisoned_agentmove_agentdone_and_outbox_keep_outage_visible_on_second_board() {
        fn poison<T: Default + Send + 'static>() -> Arc<Mutex<T>> {
            let m = Arc::new(Mutex::new(T::default()));
            let c = Arc::clone(&m);
            let _ = std::thread::spawn(move || {
                let _g = c.lock().unwrap();
                panic!("poison state");
            })
            .join();
            assert!(m.is_poisoned());
            m
        }

        let mut supervisor = automate::Supervisor::new();
        supervisor.add(AgentMoveAutomation(Some(poison::<agentmove::Queue>())));
        supervisor.add(AgentDoneAutomation(Some(poison::<agentdone::Waiting>())));
        supervisor.add(OutboxAutomation(Some(poison::<outbox::Outbox>())));
        supervisor.add(WakeAskAutomation(Some(poison::<crate::wakeask::Store>())));

        let (handle, mut next_board) = engine::Handle::for_tests_engine();
        supervisor.on_board(&handle, &crate::model::Board { rev: 1, ..Default::default() });
        let b1 = next_board();
        for key in ["automation-agentmove", "automation-agentdone", "automation-outbox", "automation-wakeask"] {
            assert!(b1.notices.iter().any(|n| n.key == key), "missing {key} on board 1: {:?}", b1.notices);
        }

        // Second board must keep all four outages visible rather than silently returning Ok(()).
        supervisor.on_board(&handle, &crate::model::Board { rev: 2, ..Default::default() });
        let b2 = next_board();
        for key in ["automation-agentmove", "automation-agentdone", "automation-outbox", "automation-wakeask"] {
            assert!(b2.notices.iter().any(|n| n.key == key), "missing {key} on board 2: {:?}", b2.notices);
        }
    }

    #[test]
    fn poisoned_supervisor_mutex_surfaces_board_notice() {
        let supervisor = Arc::new(Mutex::new(automate::Supervisor::new()));
        let to_poison = Arc::clone(&supervisor);
        let _ = std::thread::spawn(move || {
            let _guard = to_poison.lock().unwrap();
            panic!("poison supervisor");
        })
        .join();
        assert!(supervisor.is_poisoned());

        let (handle, mut next_board) = engine::Handle::for_tests_engine();
        dispatch_supervisor(&supervisor, &handle, &crate::model::Board::default());
        let b = next_board();
        let notice = b.notices.iter().find(|n| n.key == "automation-supervisor").expect("poisoned supervisor surfaces dedicated automation notice");
        assert!(notice.text.contains("Background automations stopped"), "{}", notice.text);
    }
}
