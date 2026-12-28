//! How busy this machine is, read every half a minute for the board (`Board::load`) and for your
//! other machines (`DeviceInfo::load`, peers.rs). The windows show it where you pick a machine to
//! start a session on, and the quick panel offers a calm machine when the one a start goes to is
//! strained (src/machineLoad.ts). How much room its disk has goes with it, in a level of its own.
//!
//! A reading is a few system calls (os::system: the load average, the CPUs' time, a few sysctls and
//! the disk's `statfs`), no process. It's put in a word, calm, busy or strained, with some slack between the
//! levels so that a machine near a line doesn't flip at each reading, and its numbers are rounded,
//! so the board, and the feeds that follow it, change only when they move: under a steady load,
//! every few minutes.

use std::collections::VecDeque;

use codealong_peer::model::{Disk, Load, LoadLevel};

use crate::os::system::{CpuTime, Pressure, System};

/// How often the machine is read, in ms.
const EVERY_MS: i64 = 30_000;

/// The share of their time idle, in percent, at or under which a machine's CPUs have little left
/// for another session (busy), and next to nothing (strained). It needs no slack of its own: the
/// figure moves only by `IDLE_SLACK`.
const IDLE_LITTLE: u32 = 25;
const IDLE_NONE: u32 = 10;

/// Where the CPUs' idle time isn't known (a server's first half a minute, an OS that doesn't say),
/// the load per CPU (over five minutes) at which a machine is busy, every CPU having work, and
/// below which it's calm again: a little lower, so a machine that hovers there doesn't change at
/// each reading.
const BUSY_AT: f64 = 1.0;
const CALM_BELOW: f64 = 0.8;
/// The load per CPU at which a machine is strained, three more threads waiting for each CPU, and
/// below which it's only busy again.
const STRAINED_AT: f64 = 4.0;
const BUSY_BELOW: f64 = 3.0;

/// How far back the share of their time the CPUs sat idle goes, in ms: as far as the load average
/// that's read, so a build's burst doesn't stand for the machine.
const IDLE_OVER_MS: i64 = 5 * 60_000;
/// How far, in points of a percent, that share moves from the figure said before another is: more
/// than the rounding (to 5) is off by, so one between two steps doesn't go back and forth.
const IDLE_SLACK: f64 = 4.0;

/// Where the OS says nothing of memory pressure (Linux, Windows): the share of memory free, in
/// percent, at or under which a machine is busy, and strained; and how much more must be free
/// for it to come back down a level.
const FREE_BUSY: u32 = 20;
const FREE_STRAINED: u32 = 10;
const FREE_SLACK: u32 = 5;

/// What's free on the disk, in percent of its size and in GB, at or under which it's getting full
/// (busy) and almost full (strained): whichever of the two is less, so that a big disk isn't
/// called full with a hundred GB to spare, nor a small one only once it has a few left. It comes
/// back down a level once a quarter more than its line is free.
const DISK_BUSY: (u64, u64) = (10, 50);
const DISK_STRAINED: (u64, u64) = (5, 20);
const GB: u64 = 1_000_000_000;

/// The levels the CPUs, memory and disk each put the machine at on the reading before: each comes
/// back down only past its own slack.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Was {
    cpu: Option<LoadLevel>,
    memory: Option<LoadLevel>,
    disk: Option<LoadLevel>,
}

/// This machine's load, as last read.
#[derive(Default)]
pub struct Reading {
    read_at: Option<i64>,
    was: Was,
    idle: Idle,
    now: Option<Load>,
}

/// The share of their time the CPUs sat idle over the last `IDLE_OVER_MS`, from their counts at
/// each reading.
#[derive(Default)]
struct Idle {
    /// The counts since then, the last one before it first.
    seen: VecDeque<(i64, CpuTime)>,
    said: Option<u32>,
}

impl Idle {
    /// What to say after a reading of `time` at `now`: None until there are two to go by. A Mac
    /// that slept counted nothing meanwhile, so the stretch it was awake for is what's measured.
    fn on_reading(&mut self, now: i64, time: Option<CpuTime>) -> Option<u32> {
        let Some(time) = time else {
            *self = Idle::default();
            return None;
        };
        // Counts that started again, or the clock set back: from here on.
        if self.seen.back().is_some_and(|&(at, last)| at >= now || time.idle < last.idle || time.total < last.total) {
            *self = Idle::default();
        }
        self.seen.push_back((now, time));
        while self.seen.get(1).is_some_and(|&(at, _)| now - at >= IDLE_OVER_MS) {
            self.seen.pop_front();
        }
        let from = self.seen[0].1;
        let spent = time.total - from.total;
        if spent > 0 {
            let idle = (time.idle - from.idle).min(spent) as f64 * 100.0 / spent as f64;
            if !self.said.is_some_and(|s| (idle - s as f64).abs() < IDLE_SLACK) {
                self.said = Some((idle / 5.0).round() as u32 * 5);
            }
        }
        self.said
    }
}

impl Reading {
    /// The engine's tick: reads the machine when a reading is due, or the clock went back past the
    /// last one. True when what the board says of it changed.
    pub fn on_tick(&mut self, now: i64, read: impl FnOnce() -> System) -> bool {
        if self.read_at.is_some_and(|t| (0..EVERY_MS).contains(&(now - t))) {
            return false;
        }
        self.read_at = Some(now);
        let s = read();
        let cpu_idle = self.idle.on_reading(now, s.cpu_time);
        let (next, was) = load_of(&s, cpu_idle, self.was).map_or((None, Was::default()), |(l, w)| (Some(l), w));
        self.was = was;
        let changed = next != self.now;
        self.now = next;
        changed
    }

    pub fn now(&self) -> Option<Load> {
        self.now.clone()
    }
}

/// This machine's load read now, with no reading before it to go by, so by its load average: what
/// an app's loading screen says of a server slow to switch builds (view.rs `ServerWait`).
pub fn now() -> Option<Load> {
    load_of(&crate::os::system::system(), None, Was::default()).map(|(l, _)| l)
}

/// A reading put in a word, with the levels it leaves for the next (`was` the last one's); None
/// when it measured nothing: no CPUs counted, or neither them nor memory read, which would make a
/// machine look calm for want of a measurement. `cpu_idle` takes a reading before this one
/// (`Idle`), and says how busy the CPUs are where it's known. The load average doesn't: it read 20
/// to 32 for each CPU on a machine whose CPUs were 41% idle over five minutes, and 1.1 on one whose
/// were 18% (2026-12-27).
pub fn load_of(s: &System, cpu_idle: Option<u32>, was: Was) -> Option<(Load, Was)> {
    if s.cpus == 0 {
        return None;
    }
    let per_cpu = (!crate::os::is_windows()).then(|| s.load[1] / s.cpus as f64);
    let cpu = cpu_idle.map(idle_level).or_else(|| per_cpu.map(|l| cpu_level(l, was.cpu)));
    let memory = memory_level(s, was.memory);
    if cpu.is_none() && memory.is_none() {
        return None;
    }
    let level = cpu.unwrap_or(LoadLevel::Calm).max(memory.unwrap_or(LoadLevel::Calm));
    let memory_short = match s.pressure {
        Some(p) => p != Pressure::Normal,
        None => memory.is_some_and(|m| m >= LoadLevel::Busy),
    };
    let disk = match (s.disk_free, s.disk_size) {
        (Some(free), Some(size)) if size > 0 => Some(Disk { free: two_figures(free), size, level: disk_level(free, size, was.disk) }),
        _ => None,
    };
    let load = Load {
        level,
        per_cpu: per_cpu.map(rounded),
        cpus: s.cpus,
        memory_free: s.free_percent.map(|f| (f + 2) / 5 * 5),
        memory_short,
        cpu_level: cpu,
        memory_level: memory,
        cpu_idle,
        disk: disk.clone(),
    };
    Some((load, Was { cpu, memory, disk: disk.map(|d| d.level) }))
}

/// The level the CPUs' idle time puts a machine at.
fn idle_level(percent: u32) -> LoadLevel {
    match percent {
        i if i <= IDLE_NONE => LoadLevel::Strained,
        i if i <= IDLE_LITTLE => LoadLevel::Busy,
        _ => LoadLevel::Calm,
    }
}

/// The level the load per CPU puts a machine at. Going down waits for it to fall a little under
/// the line it crossed going up.
fn cpu_level(per_cpu: f64, was: Option<LoadLevel>) -> LoadLevel {
    let was = was.unwrap_or(LoadLevel::Calm);
    if per_cpu >= STRAINED_AT || (was == LoadLevel::Strained && per_cpu >= BUSY_BELOW) {
        LoadLevel::Strained
    } else if per_cpu >= BUSY_AT || (was >= LoadLevel::Busy && per_cpu >= CALM_BELOW) {
        LoadLevel::Busy
    } else {
        LoadLevel::Calm
    }
}

/// The level memory puts a machine at: macOS's pressure where it says, which has slack of its own,
/// else what's free, which goes down a level only once `FREE_SLACK` more is free. None when
/// neither was read.
fn memory_level(s: &System, was: Option<LoadLevel>) -> Option<LoadLevel> {
    let was = was.unwrap_or(LoadLevel::Calm);
    Some(match (s.pressure, s.free_percent) {
        (Some(Pressure::Critical), _) => LoadLevel::Strained,
        (Some(Pressure::Warn), _) => LoadLevel::Busy,
        (Some(Pressure::Normal), _) => LoadLevel::Calm,
        (None, None) => return None,
        (None, Some(f)) if f <= FREE_STRAINED || (was == LoadLevel::Strained && f <= FREE_STRAINED + FREE_SLACK) => LoadLevel::Strained,
        (None, Some(f)) if f <= FREE_BUSY || (was >= LoadLevel::Busy && f <= FREE_BUSY + FREE_SLACK) => LoadLevel::Busy,
        (None, Some(_)) => LoadLevel::Calm,
    })
}

/// The level what's free on a disk of `size` puts it at. Going down waits for a quarter more than
/// the line it crossed going up to be free.
fn disk_level(free: u64, size: u64, was: Option<LoadLevel>) -> LoadLevel {
    let line = |(percent, gb): (u64, u64)| (size / 100 * percent).min(gb * GB);
    let (busy, strained) = (line(DISK_BUSY), line(DISK_STRAINED));
    let slack = |l: u64| l + l / 4;
    let was = was.unwrap_or(LoadLevel::Calm);
    if free <= strained || (was == LoadLevel::Strained && free <= slack(strained)) {
        LoadLevel::Strained
    } else if free <= busy || (was >= LoadLevel::Busy && free <= slack(busy)) {
        LoadLevel::Busy
    } else {
        LoadLevel::Calm
    }
}

/// How short of room a disk is for something as big as a new worktree and its builds, which is what
/// automatic placement goes by (cli/start_cmd.rs): the level it's at, or the one its GB lines alone
/// put it at when that's higher. A build takes as many GB on a small disk as on a big one, so 15 GB
/// is too little on either, though a small disk, whose level goes by its share, isn't called almost
/// full with that much free.
pub fn room_level(d: &Disk) -> LoadLevel {
    let by_gb = match d.free {
        f if f <= DISK_STRAINED.1 * GB => LoadLevel::Strained,
        f if f <= DISK_BUSY.1 * GB => LoadLevel::Busy,
        _ => LoadLevel::Calm,
    };
    d.level.max(by_gb)
}

/// How little a machine has left for another session, which is what automatic placement goes by
/// (cli/start_cmd.rs): its `level`, but for one that doesn't say how idle its CPUs are, whose level
/// goes by its load average. That may be far off, so its CPUs count as busy, neither calm nor strained.
pub fn spare_level(l: &Load) -> LoadLevel {
    cpu_spare_level(l).max(l.memory_level.unwrap_or(if l.memory_short { LoadLevel::Busy } else { LoadLevel::Calm }))
}

/// The CPUs' part of `spare_level`.
pub fn cpu_spare_level(l: &Load) -> LoadLevel {
    l.cpu_idle.map_or(LoadLevel::Busy, idle_level)
}

/// A count to its first two figures (123 GB is 120 GB, 8.34 GB is 8.3 GB), so what's free on a disk
/// that builds write to and clean changes only when it moves.
fn two_figures(n: u64) -> u64 {
    let mut unit = 1u64;
    while n / unit >= 100 {
        unit *= 10;
    }
    (n + unit / 2) / unit * unit
}

/// A disk's bytes as the command says them: in GB, to a tenth under 10, and in TB from a thousand.
pub fn gb_words(bytes: u64) -> String {
    let gb = bytes as f64 / GB as f64;
    if gb >= 1000.0 {
        format!("{:.1} TB", gb / 1000.0)
    } else if gb >= 10.0 {
        format!("{gb:.0} GB")
    } else {
        format!("{gb:.1} GB")
    }
}

/// A level in a word, as the windows say it.
fn level_word(l: LoadLevel) -> &'static str {
    match l {
        LoadLevel::Calm => "calm",
        LoadLevel::Busy => "busy",
        LoadLevel::Strained => "strained",
    }
}

/// A load in words, for the command: `strained: 27 per CPU of 10, CPUs 35% idle, 40% of memory
/// free, 120 GB of 995 GB disk free`.
pub fn words(l: &Load) -> String {
    let level = level_word(l.level);
    let mut parts = Vec::new();
    if let Some(p) = l.per_cpu {
        parts.push(format!("{p} per CPU of {}", l.cpus));
    }
    if let Some(i) = l.cpu_idle {
        parts.push(format!("CPUs {i}% idle"));
    }
    if let Some(f) = l.memory_free {
        parts.push(format!("{f}% of memory free"));
    }
    if l.memory_short {
        parts.push("memory getting short".into());
    }
    if let Some(d) = &l.disk {
        parts.push(format!("{} of {} disk free", gb_words(d.free), gb_words(d.size)));
        match d.level {
            LoadLevel::Calm => {}
            LoadLevel::Busy => parts.push("disk getting full".into()),
            LoadLevel::Strained => parts.push("disk almost full".into()),
        }
    }
    if parts.is_empty() {
        level.into()
    } else {
        format!("{level}: {}", parts.join(", "))
    }
}

/// A load per CPU as it's shown: to a tenth under 2, where calm and busy part, and whole from
/// there, so a busy machine's number doesn't change at each reading.
fn rounded(per_cpu: f64) -> f64 {
    if per_cpu < 2.0 {
        (per_cpu * 10.0).round() / 10.0
    } else {
        per_cpu.round()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os::{self, AsIf, Os};

    fn machine(five_minutes: f64, cpus: u32, free: Option<u32>, pressure: Option<Pressure>) -> System {
        System { load: [five_minutes, five_minutes, five_minutes], cpus, memory: 32 << 30, free_percent: free, pressure, ..Default::default() }
    }

    fn read(s: &System, was: Was) -> Load {
        load_of(s, None, was).unwrap().0
    }

    fn level(s: &System) -> LoadLevel {
        read(s, Was::default()).level
    }

    #[test]
    fn the_load_per_cpu_says_how_busy_a_machine_is() {
        // On an OS that keeps a load average, whatever this test runs on.
        let _on = AsIf::new(Os::MacOs);
        let normal = Some(Pressure::Normal);
        assert_eq!(level(&machine(4.0, 10, Some(60), normal)), LoadLevel::Calm);
        assert_eq!(level(&machine(12.0, 10, Some(60), normal)), LoadLevel::Busy);
        assert_eq!(level(&machine(270.0, 10, Some(38), normal)), LoadLevel::Strained);
        // The five minutes' average, not the last minute's.
        let s = System { load: [90.0, 5.0, 2.0], ..machine(0.0, 10, Some(60), normal) };
        assert_eq!(level(&s), LoadLevel::Calm);
    }

    #[test]
    fn idle_cpus_say_how_busy_a_machine_is_whatever_its_load_average() {
        let _on = AsIf::new(Os::MacOs);
        let at = |per_cpu: f64, idle| {
            let l = load_of(&machine(per_cpu * 10.0, 10, Some(60), Some(Pressure::Normal)), Some(idle), Was::default()).unwrap().0;
            assert_eq!(l.cpu_level, Some(l.level));
            l.level
        };
        assert_eq!([at(32.0, 40), at(32.0, 25), at(32.0, 10)], [LoadLevel::Calm, LoadLevel::Busy, LoadLevel::Strained]);
        assert_eq!([at(0.7, 30), at(1.1, 20), at(1.1, 5)], [LoadLevel::Calm, LoadLevel::Busy, LoadLevel::Strained]);
        // Memory still counts, with every CPU idle.
        let short = load_of(&machine(1.0, 10, Some(5), Some(Pressure::Critical)), Some(90), Was::default()).unwrap().0;
        assert_eq!((short.level, short.cpu_level), (LoadLevel::Strained, Some(LoadLevel::Calm)));
    }

    #[test]
    fn a_machine_near_a_line_stays_where_it_was() {
        let _on = AsIf::new(Os::MacOs);
        let at = |per_cpu: f64, was| read(&machine(per_cpu * 10.0, 10, Some(60), Some(Pressure::Normal)), Was { cpu: Some(was), memory: Some(LoadLevel::Calm), disk: None }).level;
        // Up at the line, down only a little under it.
        assert_eq!(at(0.9, LoadLevel::Calm), LoadLevel::Calm);
        assert_eq!(at(0.9, LoadLevel::Busy), LoadLevel::Busy);
        assert_eq!(at(0.7, LoadLevel::Busy), LoadLevel::Calm);
        assert_eq!(at(3.5, LoadLevel::Busy), LoadLevel::Busy);
        assert_eq!(at(3.5, LoadLevel::Strained), LoadLevel::Strained);
        assert_eq!(at(2.9, LoadLevel::Strained), LoadLevel::Busy);
        assert_eq!(at(0.5, LoadLevel::Strained), LoadLevel::Calm);
    }

    #[test]
    fn memory_short_keeps_a_machine_busy_or_strained_whatever_its_cpus() {
        let _on = AsIf::new(Os::MacOs);
        assert_eq!(level(&machine(1.0, 10, Some(30), Some(Pressure::Warn))), LoadLevel::Busy);
        assert_eq!(level(&machine(1.0, 10, Some(5), Some(Pressure::Critical))), LoadLevel::Strained);
        assert!(read(&machine(1.0, 10, Some(30), Some(Pressure::Warn)), Was::default()).memory_short);
        // macOS's pressure, not its free share, which runs low with memory to spare.
        let mac = read(&machine(1.0, 10, Some(8), Some(Pressure::Normal)), Was::default());
        assert_eq!((mac.level, mac.memory_short), (LoadLevel::Calm, false));
        // Elsewhere, what's free.
        assert_eq!(level(&machine(1.0, 10, Some(15), None)), LoadLevel::Busy);
        assert_eq!(level(&machine(1.0, 10, Some(8), None)), LoadLevel::Strained);
        assert!(read(&machine(1.0, 10, Some(15), None), Was::default()).memory_short);
    }

    #[test]
    fn what_is_free_comes_back_down_a_level_only_past_its_slack() {
        let _on = AsIf::new(Os::Linux);
        let at = |free: u32, was| read(&machine(1.0, 10, Some(free), None), Was { cpu: Some(LoadLevel::Calm), memory: Some(was), disk: None }).level;
        assert_eq!(at(11, LoadLevel::Busy), LoadLevel::Busy);
        assert_eq!(at(11, LoadLevel::Strained), LoadLevel::Strained);
        assert_eq!(at(16, LoadLevel::Strained), LoadLevel::Busy);
        assert_eq!(at(24, LoadLevel::Busy), LoadLevel::Busy);
        assert_eq!(at(26, LoadLevel::Busy), LoadLevel::Calm);
        // The CPUs' level doesn't hold memory's up: busy CPUs with memory to spare aren't short.
        let l = read(&machine(20.0, 10, Some(24), None), Was { cpu: Some(LoadLevel::Busy), memory: Some(LoadLevel::Calm), disk: None });
        assert_eq!((l.level, l.memory_short), (LoadLevel::Busy, false));
    }

    #[test]
    fn its_numbers_are_rounded_so_it_changes_only_when_they_move() {
        let _on = AsIf::new(Os::MacOs);
        let l = read(&machine(1.53 * 4.0, 4, Some(38), None), Was::default());
        assert_eq!((l.per_cpu, l.memory_free, l.cpus), (Some(1.5), Some(40), 4));
        // Whole numbers once busy, so a busy machine doesn't change at each reading.
        assert_eq!(read(&machine(51.4, 10, Some(37), None), Was::default()).per_cpu, Some(5.0));
        assert_eq!(read(&machine(271.4, 10, Some(37), None), Was::default()).per_cpu, Some(27.0));
    }

    #[test]
    fn windows_says_nothing_of_its_cpus_and_nothing_measured_says_nothing() {
        os::as_if(Os::Windows, || {
            let l = read(&machine(0.0, 8, Some(50), None), Was::default());
            assert_eq!((l.per_cpu, l.level), (None, LoadLevel::Calm));
            assert_eq!(level(&machine(0.0, 8, Some(9), None)), LoadLevel::Strained);
            // Its memory not read either: no word rather than a calm one.
            assert_eq!(load_of(&machine(0.0, 8, None, None), None, Was::default()), None);
            // How idle its CPUs are it does say, once there are two readings to go by.
            let l = load_of(&machine(0.0, 8, Some(50), None), Some(5), Was::default()).unwrap().0;
            assert_eq!((l.per_cpu, l.level, l.cpu_level), (None, LoadLevel::Strained, Some(LoadLevel::Strained)));
        });
        assert_eq!(load_of(&machine(3.0, 0, Some(50), None), None, Was::default()), None);
    }

    #[test]
    fn a_load_in_words_says_its_level_and_numbers() {
        let _on = AsIf::new(Os::MacOs);
        let l = read(&machine(270.0, 10, Some(38), Some(Pressure::Warn)), Was::default());
        assert_eq!(words(&l), "strained: 27 per CPU of 10, 40% of memory free, memory getting short");
        let windows = Load { level: LoadLevel::Calm, per_cpu: None, cpus: 8, memory_free: None, memory_short: false, cpu_level: None, memory_level: None, cpu_idle: None, disk: None };
        assert_eq!(words(&windows), "calm");
        assert_eq!(words(&Load { cpu_idle: Some(35), ..l }), "strained: 27 per CPU of 10, CPUs 35% idle, 40% of memory free, memory getting short");
        let full = with_disk(machine(2.0, 10, Some(60), Some(Pressure::Normal)), 8_340_000_000, 994_660_000_000);
        assert_eq!(words(&read(&full, Was::default())), "calm: 0.2 per CPU of 10, 60% of memory free, 8.3 GB of 995 GB disk free, disk almost full");
        let roomy = with_disk(machine(2.0, 10, None, None), 1_234_000_000_000, 2_000_000_000_000);
        assert_eq!(words(&read(&roomy, Was::default())), "calm: 0.2 per CPU of 10, 1.2 TB of 2.0 TB disk free");
    }

    fn with_disk(s: System, free: u64, size: u64) -> System {
        System { disk_free: Some(free), disk_size: Some(size), ..s }
    }

    fn disk_at(free_gb: f64, size_gb: u64, was: Option<LoadLevel>) -> LoadLevel {
        let s = with_disk(machine(2.0, 10, Some(60), Some(Pressure::Normal)), (free_gb * GB as f64) as u64, size_gb * GB);
        read(&s, Was { disk: was, ..Was::default() }).disk.unwrap().level
    }

    #[test]
    fn a_disk_is_full_by_what_is_free_on_it_for_its_size() {
        let _on = AsIf::new(Os::MacOs);
        // A 1 TB disk: getting full at 50 GB free, almost full at 20.
        assert_eq!(disk_at(120.0, 1000, None), LoadLevel::Calm);
        assert_eq!(disk_at(45.0, 1000, None), LoadLevel::Busy);
        assert_eq!(disk_at(12.0, 1000, None), LoadLevel::Strained);
        // A small one goes by its share: 10% and 5% of 256 GB are under 50 and 20 GB.
        assert_eq!(disk_at(30.0, 256, None), LoadLevel::Calm);
        assert_eq!(disk_at(20.0, 256, None), LoadLevel::Busy);
        assert_eq!(disk_at(11.0, 256, None), LoadLevel::Strained);
        // A big one by GB: 150 GB free of 4 TB is room enough, under 4%.
        assert_eq!(disk_at(150.0, 4000, None), LoadLevel::Calm);
        // It doesn't touch the machine's level, which is how quickly it gets things going.
        let full = read(&with_disk(machine(2.0, 10, Some(60), Some(Pressure::Normal)), 5 * GB, 1000 * GB), Was::default());
        assert_eq!((full.level, full.cpu_level, full.memory_level), (LoadLevel::Calm, Some(LoadLevel::Calm), Some(LoadLevel::Calm)));
        // Not read: nothing said of it.
        assert_eq!(read(&machine(2.0, 10, Some(60), None), Was::default()).disk, None);
    }

    #[test]
    fn a_disk_comes_back_down_a_level_only_past_its_slack() {
        let _on = AsIf::new(Os::MacOs);
        // A quarter more than the line it crossed: 25 GB over 20, 62.5 over 50.
        assert_eq!(disk_at(23.0, 1000, Some(LoadLevel::Strained)), LoadLevel::Strained);
        assert_eq!(disk_at(26.0, 1000, Some(LoadLevel::Strained)), LoadLevel::Busy);
        assert_eq!(disk_at(60.0, 1000, Some(LoadLevel::Busy)), LoadLevel::Busy);
        assert_eq!(disk_at(60.0, 1000, None), LoadLevel::Calm);
        assert_eq!(disk_at(70.0, 1000, Some(LoadLevel::Strained)), LoadLevel::Calm);
        // And the reading carries it over.
        let mut r = Reading::default();
        let at = |gb: u64| move || with_disk(machine(2.0, 10, Some(60), Some(Pressure::Normal)), gb * GB, 1000 * GB);
        r.on_tick(0, at(15));
        r.on_tick(30_000, at(23));
        assert_eq!(r.now().unwrap().disk.unwrap().level, LoadLevel::Strained);
    }

    #[test]
    fn room_for_a_worktree_goes_by_gb_on_a_disk_of_any_size() {
        let room = |free: u64, size: u64, level| room_level(&Disk { free: free * GB, size: size * GB, level });
        // A small disk's level goes by its share, and a build doesn't.
        assert_eq!(room(15, 250, LoadLevel::Busy), LoadLevel::Strained);
        assert_eq!(room(30, 250, LoadLevel::Calm), LoadLevel::Busy);
        assert_eq!(room(60, 250, LoadLevel::Calm), LoadLevel::Calm);
        assert_eq!(room(45, 1000, LoadLevel::Busy), LoadLevel::Busy);
        // Still called almost full, a little over the line: so it is here.
        assert_eq!(room(23, 1000, LoadLevel::Strained), LoadLevel::Strained);
    }

    #[test]
    fn what_is_free_on_a_disk_is_rounded_to_two_figures() {
        assert_eq!(two_figures(123_456_789_012), 120_000_000_000);
        assert_eq!(two_figures(8_349_999_999), 8_300_000_000);
        assert_eq!(two_figures(8_350_000_000), 8_400_000_000);
        assert_eq!(two_figures(99_600_000_000), 100_000_000_000);
        assert_eq!((two_figures(42), two_figures(0)), (42, 0));
        let _on = AsIf::new(Os::MacOs);
        let l = read(&with_disk(machine(2.0, 10, Some(60), None), 123_456_789_012, 994_662_584_320), Was::default());
        assert_eq!(l.disk, Some(Disk { free: 120_000_000_000, size: 994_662_584_320, level: LoadLevel::Calm }));
    }

    /// The CPUs' counts after another half a minute of ten CPUs, `idle` percent of it idle.
    fn later(t: CpuTime, idle: u64) -> CpuTime {
        CpuTime { idle: t.idle + 30 * 10 * idle, total: t.total + 30 * 10 * 100 }
    }

    #[test]
    fn the_cpus_idle_share_is_over_five_minutes_and_changes_only_when_it_moves() {
        let mut idle = Idle::default();
        let (mut now, mut t) = (0, CpuTime { idle: 5_000_000, total: 9_000_000 });
        // One reading says nothing: the counts go back to when the machine started.
        assert_eq!(idle.on_reading(now, Some(t)), None);
        let mut next = |idle: &mut Idle, share: u64| {
            (now, t) = (now + 30_000, later(t, share));
            idle.on_reading(now, Some(t))
        };
        assert_eq!(next(&mut idle, 32), Some(30));
        for _ in 0..12 {
            next(&mut idle, 32);
        }
        // A burst of half a minute is a tenth of it, too little to say.
        assert_eq!(next(&mut idle, 0), Some(30));
        // Once it's gone on for the five minutes, it's all there is.
        let said: Vec<_> = (0..9).map(|_| next(&mut idle, 0).unwrap()).collect();
        assert!(said.is_sorted_by(|a, b| a >= b) && said.last() == Some(&0), "{said:?}");
        assert_eq!(idle.seen.len(), 11);
        // Between two steps, it stays at the one it was at.
        let mut near = Idle { said: Some(30), ..Idle::default() };
        near.on_reading(0, Some(t));
        assert_eq!(near.on_reading(30_000, Some(later(t, 33))), Some(30));
        assert_eq!(near.on_reading(60_000, Some(later(later(t, 33), 37))), Some(35));
    }

    #[test]
    fn the_cpus_idle_share_starts_over_when_there_is_nothing_to_go_by() {
        let t = CpuTime { idle: 5_000_000, total: 9_000_000 };
        let read = || {
            let mut idle = Idle::default();
            idle.on_reading(0, Some(t));
            assert_eq!(idle.on_reading(30_000, Some(later(t, 50))), Some(50));
            idle
        };
        // Its counts started again from 0, the clock was set back, or it couldn't be read.
        assert_eq!(read().on_reading(60_000, Some(CpuTime { idle: 10, total: 9_100_000 })), None);
        assert_eq!(read().on_reading(10_000, Some(later(t, 60))), None);
        let mut lost = read();
        assert_eq!(lost.on_reading(60_000, None), None);
        assert_eq!(lost.on_reading(90_000, Some(t)), None);
        // Awake again after hours in which nothing was counted: the half minute it's been awake.
        assert_eq!(read().on_reading(9_000_000, Some(later(later(t, 50), 90))), Some(90));
    }

    #[test]
    fn what_a_machine_has_left_goes_by_idle_time_and_memory_not_its_load_average() {
        let _on = AsIf::new(Os::MacOs);
        let swamped = read(&machine(320.0, 10, Some(40), Some(Pressure::Normal)), Was::default());
        let at = |cpu_idle| spare_level(&Load { cpu_idle, ..swamped.clone() });
        assert_eq!(swamped.level, LoadLevel::Strained);
        assert_eq!([at(Some(35)), at(Some(25)), at(Some(15)), at(Some(10)), at(None)], [LoadLevel::Calm, LoadLevel::Busy, LoadLevel::Busy, LoadLevel::Strained, LoadLevel::Busy]);
        // Memory counts as it does for the level.
        let short = |pressure| spare_level(&Load { cpu_idle: Some(80), ..read(&machine(1.0, 10, Some(30), Some(pressure)), Was::default()) });
        assert_eq!([short(Pressure::Warn), short(Pressure::Critical)], [LoadLevel::Busy, LoadLevel::Strained]);
        // From a build that sent no level for it, short is busy.
        assert_eq!(spare_level(&Load { cpu_idle: Some(80), memory_short: true, memory_level: None, ..swamped }), LoadLevel::Busy);
    }

    #[test]
    fn it_reads_the_machine_every_half_a_minute_and_says_when_the_board_changes() {
        let _on = AsIf::new(Os::MacOs);
        let mut r = Reading::default();
        let reads = std::cell::Cell::new(0);
        let read = |per_cpu: f64| {
            reads.set(reads.get() + 1);
            machine(per_cpu * 10.0, 10, Some(60), Some(Pressure::Normal))
        };
        assert!(r.on_tick(0, || read(0.5)));
        assert_eq!(r.now().unwrap().level, LoadLevel::Calm);
        // Not due yet: not read.
        assert!(!r.on_tick(10_000, || read(5.0)));
        assert_eq!(reads.get(), 1);
        // Read again, the same: nothing to publish.
        assert!(!r.on_tick(30_000, || read(0.5)));
        assert!(r.on_tick(60_000, || read(5.0)));
        assert_eq!(r.now().unwrap().level, LoadLevel::Strained);
        // Its slack carries over from one reading to the next.
        assert!(r.on_tick(90_000, || read(3.5)));
        assert_eq!(r.now().unwrap().level, LoadLevel::Strained);
        assert_eq!(reads.get(), 4);
        // The clock set back an hour: read again at once, not an hour later.
        assert!(r.on_tick(90_000 - 3_600_000, || read(0.5)));
        assert_eq!(r.now().unwrap().level, LoadLevel::Calm);
        assert_eq!(reads.get(), 5);
        // The CPUs' idle share goes with it once two readings say it, and is a change too.
        let mut r = Reading::default();
        let t = CpuTime { idle: 5_000_000, total: 9_000_000 };
        let at = |time| move || System { cpu_time: Some(time), ..machine(5.0, 10, Some(60), Some(Pressure::Normal)) };
        r.on_tick(0, at(t));
        assert_eq!(r.now().unwrap().cpu_idle, None);
        assert!(r.on_tick(30_000, at(later(t, 40))));
        assert_eq!(r.now().unwrap().cpu_idle, Some(40));
        assert!(!r.on_tick(60_000, at(later(later(t, 40), 41))));
        // A server that just started goes by the load average, then by what's idle.
        let mut r = Reading::default();
        let at = |time| move || System { cpu_time: Some(time), ..machine(320.0, 10, Some(60), Some(Pressure::Normal)) };
        r.on_tick(0, at(t));
        assert_eq!(r.now().unwrap().level, LoadLevel::Strained);
        r.on_tick(30_000, at(later(t, 40)));
        assert_eq!(r.now().unwrap().level, LoadLevel::Calm);
    }

    /// What this machine's own CPUs say, read twice.
    #[test]
    fn this_machines_cpus_are_idle_for_some_share_of_their_time() {
        let mut idle = Idle::default();
        let first = crate::os::system::system().cpu_time.expect("read");
        idle.on_reading(0, Some(first));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let second = loop {
            let t = crate::os::system::system().cpu_time.expect("read");
            if t.total > first.total || std::time::Instant::now() > until {
                break t;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        assert!(second.total > first.total, "{first:?} {second:?}");
        assert!(idle.on_reading(30_000, Some(second)).is_some_and(|i| i <= 100 && i % 5 == 0));
    }
}
