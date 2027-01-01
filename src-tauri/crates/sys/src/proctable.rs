//! The processes on this machine as a table: each with its parent, its age and its command, the
//! tree under one, and ending a tree, each process signalled only while it's the one the table
//! listed.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// A process as `ps` lists it, with how long it has run and so about when it started (to the
/// second, as `ps` says).
#[derive(Clone, Debug, PartialEq)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    pub age_ms: i64,
    pub started: i64,
    pub command: String,
}

pub fn children_of(procs: &[Proc]) -> HashMap<u32, Vec<u32>> {
    let mut kids: HashMap<u32, Vec<u32>> = HashMap::new();
    for p in procs {
        kids.entry(p.ppid).or_default().push(p.pid);
    }
    kids
}

pub fn descendants(kids: &HashMap<u32, Vec<u32>>, pid: u32) -> Vec<u32> {
    let mut out = Vec::new();
    let mut stack: Vec<u32> = kids.get(&pid).cloned().unwrap_or_default();
    while let Some(p) = stack.pop() {
        if p == pid || out.contains(&p) || out.len() > 4096 {
            continue;
        }
        out.push(p);
        stack.extend(kids.get(&p).into_iter().flatten());
    }
    out
}

/// Every process; an error when they can't be listed, so nothing is judged on half a table. From
/// the kernel on macOS and Windows (`os::procs::table`), from one `ps` on Linux, which can take a
/// long while on a machine that stalls, so it's given one.
pub fn processes() -> anyhow::Result<Vec<Proc>> {
    if let Some(rows) = crate::os::procs::table() {
        let now = crate::util::now_ms();
        return Ok(rows.into_iter().filter_map(|r| Some(Proc { pid: r.pid, ppid: r.ppid, age_ms: now - r.started_ms?, started: r.started_ms?, command: r.command })).collect());
    }
    let out = crate::procs::run("/bin/ps", &["-axww", "-o", "pid=,ppid=,etime=,command="], None, Duration::from_secs(60))?;
    // Read after `ps` answers, which its ages count back from: one that took a while would
    // otherwise put every start that much early.
    Ok(parse_ps(&out, crate::util::now_ms()))
}

fn parse_ps(out: &str, now: i64) -> Vec<Proc> {
    out.lines()
        .filter_map(|line| {
            let mut f = line.split_whitespace();
            let pid = f.next()?.parse().ok()?;
            let ppid = f.next()?.parse().ok()?;
            let etime = f.next()?;
            let first = f.next()?;
            let command = line[line.find(etime)? + etime.len()..].trim_start();
            debug_assert!(command.starts_with(first));
            let age_ms = elapsed_ms(etime)?;
            Some(Proc { pid, ppid, age_ms, started: now - age_ms, command: command.to_string() })
        })
        .collect()
}

/// `ps`'s `etime`: `[[dd-]hh:]mm:ss`.
fn elapsed_ms(etime: &str) -> Option<i64> {
    let (days, rest) = match etime.split_once('-') {
        Some((d, r)) => (d.parse::<i64>().ok()?, r),
        None => (0, etime),
    };
    let secs = rest.split(':').try_fold(0i64, |acc, part| part.parse::<i64>().ok().map(|n| acc * 60 + n))?;
    Some((days * 86_400 + secs) * 1000)
}

/// A process to signal, known by its pid and when it started, so a pid that has gone to another
/// process meanwhile is never signalled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub pid: u32,
    started: i64,
}

impl Target {
    /// The process a table listed, if that's still what runs under its pid: the kernel's start
    /// time is the table's, which `ps` gives to the second.
    pub fn of(p: &Proc) -> Option<Target> {
        let started = crate::procs::proc_start_ms(p.pid)?;
        (p.pid > 1 && (started - p.started).abs() <= 2_000).then_some(Target { pid: p.pid, started })
    }

    /// It's still the process it was.
    pub fn here(&self) -> bool {
        crate::procs::proc_start_ms(self.pid) == Some(self.started)
    }
}

pub fn signal(targets: &[Target], sig: crate::os::procs::Signal) {
    for t in targets.iter().filter(|t| t.here()) {
        // A pid that's gone or not ours fails harmlessly.
        let _ = crate::os::procs::signal(t.pid, sig);
    }
}

pub fn wait_gone(targets: &[Target], within: Duration) -> Vec<Target> {
    let until = Instant::now() + within;
    loop {
        let left: Vec<Target> = targets.iter().copied().filter(Target::here).collect();
        if left.is_empty() || Instant::now() >= until {
            return left;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Ends a process `table` lists and every process under it, as `end` ends what it finds: asked
/// first (SIGTERM), killed if still there a few seconds on, each signalled only while it's the
/// one the table listed. For Stop on a command an agent left running in the background
/// (`Adapter::stop_task`). Returns the pids still running.
pub fn end_tree(table: &[Proc], root: u32) -> Vec<u32> {
    let kids = children_of(table);
    let by_pid: HashMap<u32, &Proc> = table.iter().map(|p| (p.pid, p)).collect();
    let tree: Vec<Target> = std::iter::once(root).chain(descendants(&kids, root)).filter_map(|p| by_pid.get(&p)).filter_map(|p| Target::of(p)).collect();
    signal(&tree, crate::os::procs::Signal::Terminate);
    let rest = wait_gone(&tree, Duration::from_secs(3));
    signal(&rest, crate::os::procs::Signal::Kill);
    wait_gone(&rest, Duration::from_secs(2)).iter().map(|t| t.pid).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    #[test]
    fn ps_lines_and_elapsed_times_read() {
        let procs = parse_ps("  412     1 02-03:05:15 /usr/bin/claude daemon run\n  413   412    15:10 claude --resume ab cd\n", NOW);
        assert_eq!(procs[0], Proc { pid: 412, ppid: 1, age_ms: ((2 * 24 + 3) * 3600 + 5 * 60 + 15) * 1000, started: NOW - ((2 * 24 + 3) * 3600 + 5 * 60 + 15) * 1000, command: "/usr/bin/claude daemon run".into() });
        assert_eq!(procs[1].command, "claude --resume ab cd");
        assert_eq!(procs[1].age_ms, (15 * 60 + 10) * 1000);
    }
}
