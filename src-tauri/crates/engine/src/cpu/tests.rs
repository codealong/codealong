use super::*;
use crate::fixtures::{lane, session};

const NOW: i64 = 1_790_000_000_000;
/// A core's time over the ten seconds between two looks.
const CORE: u64 = 10_000_000_000;
const SERVER: u32 = 10;

/// A process: its pid, the one above it, what it and its ended children have used in tenths of a
/// core's ten seconds, and its command line.
type Row = (u32, u32, u64, u64, &'static str);

fn look(nth: i64, busy: u64, rows: &[Row]) -> Look {
    let procs = rows.iter().map(|&(pid, ppid, own, ended, command)| (pid, Proc { ppid, used: CpuUsed { own_ns: own * CORE / 10, ended_ns: ended * CORE / 10, started: u64::from(pid) }, command: command.into() })).collect();
    // Ten CPUs, of whose time `busy` tenths of each ten seconds were spent.
    let ran = nth as u64;
    Look { at: NOW + nth * 10_000, cpus: 10, machine: Some(CpuTime { idle: ran * (100 - busy), total: ran * 100 }), procs }
}

/// What a process says of itself in these tests: its command line's words say it, as
/// `env:<id>`, `app:<name>`, `codealong` and `claude --resume=<id>`.
fn says(_: u32, command: &str) -> Says {
    let word = |prefix: &str| command.split(' ').filter_map(|w| w.strip_prefix(prefix)).map(String::from).next();
    Says {
        runs: crate::harness::session_named(command),
        under: word("env:").map(|id| (Harness::Claude, id)).into_iter().collect(),
        codealong: command.starts_with("codealong"),
        app: word("app:"),
        name: called(command, None),
    }
}

fn running(key: &str, pid: Option<u32>) -> Session {
    Session { pid, ..session(key) }
}

/// What's said after `looks`, with these sessions.
fn after(looks: Vec<Look>, sessions: &[Session]) -> Option<CpuUse> {
    let runs = Runs::of(sessions.iter());
    let mut cpu = Cpu::default();
    for l in looks {
        cpu.on_look(l, &runs, SERVER, says);
    }
    cpu.now()
}

fn parts(of: &[PartUse]) -> Vec<(Option<&str>, f64)> {
    of.iter().map(|p| (p.name.as_deref(), p.cores)).collect()
}

fn by_session(u: &CpuUse) -> Vec<(&str, f64)> {
    u.sessions.iter().map(|s| (s.key.as_str(), s.cores)).collect()
}

#[test]
fn a_session_is_its_process_and_everything_under_it() {
    let sessions = [running("a", Some(20)), running("b", Some(30))];
    let was: &[Row] = &[(20, 1, 50, 0, "claude"), (21, 20, 0, 0, "zsh -c x"), (22, 21, 5, 0, "node /x/node_modules/.bin/vitest run"), (30, 1, 7, 0, "claude")];
    let is: &[Row] = &[(20, 1, 51, 0, "claude"), (21, 20, 0, 0, "zsh -c x"), (22, 21, 20, 0, "node /x/node_modules/.bin/vitest run"), (30, 1, 7, 0, "claude")];
    assert_eq!(after(vec![look(1, 50, was)], &sessions), None, "one look says nothing");
    let u = after(vec![look(1, 50, was), look(2, 50, is)], &sessions).unwrap();
    // What they'd used before the first look isn't counted, and one that used nothing isn't there.
    assert_eq!(by_session(&u), [("a", 1.6)]);
    assert_eq!(parts(&u.sessions[0].programs), [(Some("vitest"), 1.5), (Some("Claude Code"), 0.1)]);
    assert_eq!((u.cpus, u.as_of, u.codealong, u.other), (10, NOW + 20_000, 0.0, 3.4), "the rest of the five cores that were busy");
}

/// A nested agent's own process is nearer than its parent's, so what it runs is its own.
#[test]
fn the_nearest_session_above_has_it() {
    let sessions = [running("a", Some(20)), running("b", Some(30))];
    let at = |n: u64| vec![(20, 1, 0, 0, "claude"), (30, 20, 0, 0, "claude -p"), (31, 30, n, 0, "rustc")];
    let u = after(vec![look(1, 50, &at(0)), look(2, 50, &at(10))], &sessions).unwrap();
    assert_eq!(by_session(&u), [("b", 1.0)]);
}

/// One Codealong runs itself has no process on the board: its command line names it. So does the
/// environment of a command left to launchd, and the server's own is passed on to all it runs.
#[test]
fn a_session_is_known_by_its_command_line_and_by_its_commands_environment() {
    let sessions = [running("hosted", None), running("left", None), running("server", None)];
    let at = |n: u64| {
        vec![
            (SERVER, 1, 0, 0, "codealong serve env:server"),
            (11, SERVER, n, 0, "node adapter.js env:server"),
            (12, 11, n, 0, "/x/Application Support/y/claude --output-format=x --resume=hosted env:server"),
            (13, 12, n * 2, 0, "rustc"),
            (40, 1, n * 3, 0, "cargo build env:left"),
        ]
    };
    let u = after(vec![look(1, 90, &at(0)), look(2, 90, &at(10))], &sessions).unwrap();
    assert_eq!(by_session(&u), [("hosted", 3.0), ("left", 3.0)]);
    assert_eq!((u.codealong, u.other), (1.0, 2.0), "the adapter every session shares is Codealong's");
}

/// A parent's pid that has gone to a session's process since doesn't make its old children the
/// session's.
#[test]
fn one_started_before_what_is_above_it_is_not_its() {
    let sessions = [running("a", Some(20))];
    let at = |nth: i64, n: u64| {
        let mut l = look(nth, 50, &[(20, 1, 0, 0, "claude"), (21, 20, n, 0, "rustc")]);
        l.procs.get_mut(&20).unwrap().used.started = 999;
        l
    };
    let u = after(vec![at(1, 0), at(2, 10)], &sessions).unwrap();
    assert_eq!((by_session(&u), u.other), (vec![], 5.0));
}

#[test]
fn a_process_several_sessions_share_is_none_of_theirs() {
    let sessions = [running("a", Some(20)), running("b", Some(20))];
    let at = |n: u64| vec![(20, 1, n, 0, "opencode")];
    let u = after(vec![look(1, 50, &at(0)), look(2, 50, &at(10))], &sessions).unwrap();
    assert_eq!((by_session(&u), u.other), (vec![], 5.0));
}

#[test]
fn apps_are_named_when_they_use_a_lot() {
    let at = |n: u64| vec![(SERVER, 1, n, 0, "codealong serve"), (11, SERVER, n, 0, "gh api"), (50, 1, n, 0, "vm app:Docker"), (51, 1, n, 0, "x app:Docker"), (52, 1, n / 5, 0, "y app:Notes"), (53, 1, n, 0, "web app:Browser")];
    let u = after(vec![look(1, 60, &at(0)), look(2, 60, &at(10))], &[]).unwrap();
    assert_eq!((parts(&u.apps), u.codealong, u.other), (vec![(Some("Docker"), 2.0), (Some("Browser"), 1.0)], 2.0, 1.0));
}

/// A compiler or a test worker is often gone by the next look: its time comes to what waited for
/// it. What the look before had of one that was there then isn't counted twice, however deep it
/// was.
#[test]
fn what_came_and_went_is_counted_once() {
    let sessions = [running("a", Some(20))];
    let first: &[Row] = &[(20, 1, 0, 0, "claude"), (21, 20, 1, 0, "zsh"), (22, 21, 10, 2, "rustc")];
    // The shell and the compiler both ended, half a core's ten seconds later between them, and the
    // session has waited for them: the 13 tenths seen, and 5 more.
    let second: &[Row] = &[(20, 1, 0, 18, "claude")];
    let u = after(vec![look(1, 50, &[(20, 1, 0, 0, "claude")]), look(2, 50, first), look(3, 50, second)], &sessions).unwrap();
    assert_eq!(by_session(&u), [("a", 0.9)], "1.8 cores' ten seconds in all, over twenty");
    assert_eq!(parts(&u.sessions[0].programs), [(Some("rustc"), 0.5), (None, 0.35), (Some("zsh"), 0.05)]);
}

/// One that has ended isn't in its parent's count until the parent waits for it, maybe a look later.
#[test]
fn one_waited_for_late_is_still_counted_once() {
    let sessions = [running("a", Some(20))];
    let looks = || vec![look(1, 50, &[(20, 1, 0, 0, "claude")]), look(2, 50, &[(20, 1, 0, 0, "claude"), (21, 20, 10, 0, "rustc")]), look(3, 50, &[(20, 1, 0, 0, "claude")])];
    let mut late = looks();
    late.push(look(4, 50, &[(20, 1, 0, 10, "claude")]));
    assert_eq!(by_session(&after(late, &sessions).unwrap()), [("a", 0.33)], "one core's ten seconds over thirty");
    // One nothing ever waits for isn't held against what comes after.
    let mut never = looks();
    never.extend([look(4, 50, &[(20, 1, 0, 0, "claude")]), look(5, 50, &[(20, 1, 0, 10, "claude")])]);
    assert_eq!(by_session(&after(never, &sessions).unwrap()), [("a", 0.5)]);
}

/// A pid that went to another process isn't the one it was.
#[test]
fn a_pid_used_again_is_counted_from_its_start() {
    let sessions = [running("a", Some(20))];
    let first = look(1, 50, &[(20, 1, 0, 0, "claude"), (21, 20, 90, 0, "rustc")]);
    let mut again = look(2, 50, &[(20, 1, 0, 90, "claude"), (21, 20, 5, 0, "rustc")]);
    again.procs.get_mut(&21).unwrap().used.started = 999;
    assert_eq!(by_session(&after(vec![first, again], &sessions).unwrap()), [("a", 0.5)]);
}

#[test]
fn it_goes_back_a_minute_and_starts_again_after_a_gap() {
    let sessions = [running("a", Some(20))];
    let at = |nth: i64, n: u64| look(nth, 50, &[(20, 1, n, 0, "claude")]);
    let burst = |last: i64| (0..=last).map(|i| at(i, if i == 0 { 0 } else { 60 })).collect::<Vec<_>>();
    assert_eq!(by_session(&after(burst(1), &sessions).unwrap()), [("a", 6.0)]);
    assert_eq!(by_session(&after(burst(6), &sessions).unwrap()), [("a", 1.0)]);
    assert_eq!(by_session(&after(burst(7), &sessions).unwrap()), []);
    assert_eq!(after(vec![at(0, 0), at(1, 10), at(60, 500)], &sessions), None, "the machine slept");
    // Two listings got to one right after the other: the second adds nothing and loses nothing.
    let again = Look { at: NOW + 10_003, ..at(1, 10) };
    assert_eq!(by_session(&after(vec![at(0, 0), at(1, 10), again, at(2, 20)], &sessions).unwrap()), [("a", 1.0)]);
    assert_eq!(after(vec![at(5, 0), at(6, 10), at(2, 500)], &sessions), None, "the clock went back");
}

#[test]
fn a_program_is_called_what_it_is() {
    let named = |command: &str| called(command, None);
    assert_eq!(named("/Users/me/.rustup/toolchains/stable/bin/rustc --crate-name atlas src/lib.rs"), "rustc");
    assert_eq!(named("node --max-old-space-size=8192 -r /x/hook.js /x/node_modules/.bin/vitest run"), "vitest");
    assert_eq!(named("node /x/node_modules/@playwright/test/cli.js test"), "@playwright/test");
    assert_eq!(named("/opt/homebrew/bin/python3.14 tools/churn.py --all"), "churn.py");
    assert_eq!(named("python3 -m pytest -q"), "pytest");
    assert_eq!(named("node -e 1"), "node");
    assert_eq!(named("-zsh"), "zsh");
    let in_app = |command: &str, exe: &str| called(command, Some(Path::new(exe)));
    let chrome = "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Helpers/Google Chrome Helper (Renderer).app/Contents/MacOS/Google Chrome Helper (Renderer)";
    assert_eq!(in_app(&format!("{chrome} --type=renderer"), chrome), "Google Chrome");
    // Homebrew's Python is in a bundle of its own, and is still only what runs the script.
    let python = "/opt/homebrew/Cellar/python@3.14/Python.app/Contents/MacOS/Python";
    assert_eq!(in_app(&format!("{python} /opt/homebrew/bin/aws s3 ls"), python), "aws");
    assert_eq!(in_app("/Users/me/Library/Application Support/x/bin/codex app-server", "/Users/me/Library/Application Support/x/bin/codex"), "codex");
}

/// You're told everything, each session by its name. An agent is told how much the sessions it may
/// know of use, and not what they run; what's left out is in the rest.
#[test]
fn an_agent_is_told_how_much_and_not_what_runs() {
    let sessions = vec![session("a"), session("b"), Session { incognito: Some("hidden".into()), ..session("hidden") }];
    let board = Board { lanes: vec![lane("/r", sessions)], ..Default::default() };
    let using = |key: &str| SessionUse { key: key.into(), cores: 1.0, programs: vec![PartUse { name: Some("rustc".into()), cores: 1.0 }], ..Default::default() };
    let use_ = CpuUse { cpus: 10, sessions: vec![using("a"), using("hidden"), using("gone")], other: 0.5, ..Default::default() };
    let none = ArchivedIndex::default();
    let yours = use_.clone().told(&board, &none, None);
    assert_eq!(yours.sessions.iter().map(|s| (s.title.as_deref(), s.programs.len())).collect::<Vec<_>>(), [(Some("Title a"), 1), (Some("Title hidden"), 1), (None, 1)]);
    let agents = use_.told(&board, &none, Some("b"));
    assert_eq!(by_session(&agents), [("a", 1.0)]);
    assert_eq!((agents.sessions[0].programs.len(), agents.sessions[0].title.as_deref(), agents.other), (0, None, 2.5));
}

/// The real thing, over this machine's own processes: what this test spends is found.
#[test]
fn it_reads_the_processes_there_are() {
    let me = std::process::id();
    let listed = || Listed { at: crate::util::now_ms(), lines: vec![procs::PsLine { pid: me, ppid: 1, tty: "??".into(), cpu: None, command: "claude".into() }] };
    let read = |l: &Listed| l.lines.iter().filter_map(|l| Some((l.pid, Proc { ppid: l.ppid, used: procs::cpu_used(l.pid)?, command: l.command.clone() }))).collect::<HashMap<_, _>>();
    let first = Look { at: NOW, cpus: 1, machine: None, procs: read(&listed()) };
    assert!(first.procs.contains_key(&me));
    let before = procs::cpu_used(me).unwrap().own_ns;
    while procs::cpu_used(me).unwrap().own_ns < before + 20_000_000 {
        std::hint::black_box((0..100_000u64).sum::<u64>());
    }
    let second = Look { at: NOW + 1_000, cpus: 64, machine: None, procs: read(&listed()) };
    let (spent, _) = spent_between(&first, &second, &HashMap::new());
    assert!(spent[&me].own >= 20_000_000, "{spent:?}");
}
