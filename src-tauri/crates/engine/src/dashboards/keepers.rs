//! A dashboard a bot keeps (mod.rs `Keeper::Bot`) is the bot's to keep current. Its settings list
//! the dashboards it keeps (`kept_by`, bots/mod.rs `Item::dashboards`), and once a section of one
//! goes out of date (`stale_after` passed, `Section::stale`), Codealong sends the bot one message,
//! as Codealong's rather than yours (`Fired::codealong`), asking it to write that section again
//! (`look_in`, a minute apart while dashboards are on): sections of one dashboard that went out of
//! date together go in one message. A section is asked for once each time it goes out of date,
//! known by when it was last written (`Written::at`) and the bot asked, which dashboard-asks.json
//! remembers, so a server that starts again doesn't ask again. What's asked is written down before
//! it's sent: a look that can't write it down sends nothing, and one sent can't be sent twice.
//!
//! The notice for such a section says the bot was asked (`standing`, mod.rs `notices_of`), and is
//! a notice for you again only once the section is still out of date a full `stale_after` after
//! the bot was asked, or when no ask of it was written down. A paused bot isn't asked, nor a gone
//! one, nor is a schedule that keeps a dashboard run: what's out of date on theirs is a notice for
//! you, as it was.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::{Dashboard, Keeper, Scan, Section, StaleSection};
use crate::bots::{self, Bot};
use crate::schedules::{self, Fired};
use crate::store;

/// What each keeper bot was asked, next to the config.
pub const FILE: &str = "dashboard-asks.json";
const WHAT: &str = "the asks of dashboards' keepers";

/// How often the dashboards are looked at for what their bots should write again: staleness is a
/// matter of hours, and a section a look misses is asked for a minute later.
const LOOK_EVERY: Duration = Duration::from_secs(60);
/// How long a section just out of date counts as being asked for before an ask of it is written
/// down: the next look's, and a little more.
const PENDING_MS: i64 = 2 * 60_000;

/// A dashboard a bot keeps, as its settings list it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashKept"))]
pub struct Kept {
    pub id: String,
    pub name: String,
    /// The project it's in, as the app names it, or All projects.
    pub project: String,
}

/// The dashboards each bot keeps, by the bot's id, as they were made.
pub fn kept_by(all: &[Dashboard]) -> HashMap<String, Vec<Kept>> {
    let mut out: HashMap<String, Vec<Kept>> = HashMap::new();
    for d in all {
        if let Some(Keeper::Bot { id }) = &d.keeper {
            out.entry(id.clone()).or_default().push(Kept { id: d.id.clone(), name: d.name.clone(), project: d.project.clone() });
        }
    }
    out
}

/// What the keeper bots were asked, as dashboard-asks.json keeps it.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Asks {
    pub asked: Vec<Asked>,
}

/// A section a bot was asked to write again.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Asked {
    pub dashboard: String,
    pub section: String,
    /// When the section had last been written as it went out of date: it's asked for again only
    /// once it's written again and goes out of date once more.
    pub written: i64,
    /// When the bot was asked.
    pub at: i64,
    /// The bot asked, by its id.
    pub bot: String,
}

impl Asks {
    /// What `bot` was asked of a section since it was last written at `written`: a bot that keeps
    /// it now is asked whatever one that kept it before was.
    fn of(&self, dashboard: &str, section: &str, written: i64, bot: &str) -> Option<&Asked> {
        self.asked.iter().find(|a| a.dashboard == dashboard && a.section == section && a.written == written && a.bot == bot)
    }

    /// Keeps what's still asked: of a section not written since, on a dashboard there or one
    /// whose file doesn't read just now (forgetting it would ask again once it reads).
    fn prune(&mut self, scan: &Scan) {
        self.asked.retain(|a| match scan.dashboards.iter().find(|d| d.id == a.dashboard) {
            Some(d) => d.section(&a.section).is_some_and(|s| s.written.at == a.written),
            None => scan.unread.iter().any(|(file, _)| *file == format!("{}.json", a.dashboard)),
        });
    }
}

/// What's asked of the keeper bots, or why the file doesn't read, which the notice says.
pub(super) fn asks() -> std::result::Result<Asks, String> {
    store::read(&crate::config::support_dir().join(FILE), WHAT).map(Option::unwrap_or_default).map_err(|e| format!("{e:#}"))
}

/// The bot that keeps a dashboard, and is there and not paused to be asked.
fn keeper_bot<'a>(keeper: Option<&Keeper>, bots: &'a bots::File) -> Option<&'a Bot> {
    let Some(Keeper::Bot { id }) = keeper else { return None };
    bots.bots.iter().find(|b| &b.id == id && !b.paused)
}

/// The sections of a dashboard its bot is to be asked to write again.
struct Due<'a> {
    pub d: &'a Dashboard,
    pub bot: &'a Bot,
    pub sections: Vec<&'a Section>,
}

/// What's out of date on the dashboards bots keep and their bots weren't asked about yet: one for
/// each dashboard, with each of its sections that went out of date since it was last asked. Only
/// ids as a write checks them are named in a message: a file copied in by hand isn't checked as
/// it's read, and an id is what the commands in the message run with.
fn due<'a>(all: &'a [Dashboard], bots: &'a bots::File, asks: &Asks, now: i64) -> Vec<Due<'a>> {
    all.iter()
        .filter(|d| super::check::id(&d.id).is_ok())
        .filter_map(|d| {
            let bot = keeper_bot(d.keeper.as_ref(), bots)?;
            let sections: Vec<&Section> = d.sections.iter().filter(|s| s.stale(now) && super::check::section_id(&s.id).is_ok() && asks.of(&d.id, &s.id, s.written.at, &bot.id).is_none()).collect();
            (!sections.is_empty()).then_some(Due { d, bot, sections })
        })
        .collect()
}

impl Due<'_> {
    /// The message that asks the bot, as Codealong's. The dashboard and its sections are named by
    /// their ids alone, which are letters, digits and dashes, so the commands it names run as
    /// written whatever their writers called them. Each section's `stale_after` is said as the limit
    /// it's past, not as how often it's written: it's how long the section may go unwritten, and its
    /// writer may well write it far more often.
    pub fn fired(&self, now: i64) -> Fired {
        let one = self.sections.len() == 1;
        let id = &self.d.id;
        let each: Vec<String> = self
            .sections
            .iter()
            .map(|s| format!("`{}` (last written {}, past its {} limit)", s.id, crate::util::ago_words(s.written.at, now), s.body.stale_after.as_deref().unwrap_or_default().trim()))
            .collect();
        let text = format!(
            "From Codealong: you keep the dashboard {id}, and {} {} out of date. Write {} again from where {} from: `codealong dashboard show {id}` shows {}, and `codealong dashboard put {id} <section>` writes one.",
            if one { format!("its section {}", each[0]) } else { format!("its sections {}", each.join(", ")) },
            if one { "is" } else { "are" },
            if one { "it" } else { "them" },
            if one { "it comes" } else { "they come" },
            if one { "it" } else { "them" },
        );
        let titles: Vec<&str> = self.sections.iter().map(|s| s.body.title.as_str()).collect();
        Fired {
            id: schedules::fired_id(),
            schedule: self.bot.id.clone(),
            at: now,
            title: format!("Out of date on {}: {}", self.d.name, titles.join(", ")),
            text,
            codealong: true,
            ..Fired::default()
        }
    }

    /// What's written down of it as the bot is asked.
    fn asked(&self, now: i64) -> impl Iterator<Item = Asked> + '_ {
        self.sections.iter().map(move |s| Asked { dashboard: self.d.id.clone(), section: s.id.clone(), written: s.written.at, at: now, bot: self.bot.id.clone() })
    }

    /// Whether `a` is what was written down of it as it was asked at `now`.
    fn wrote(&self, a: &Asked, now: i64) -> bool {
        a.at == now && a.dashboard == self.d.id && a.bot == self.bot.id && self.sections.iter().any(|s| s.id == a.section && s.written.at == a.written)
    }
}

/// Asks each keeper bot to write again what went out of date on the dashboards it keeps, once each
/// time, and forgets what was asked of a section written since: how many dashboards it asked
/// about. What's asked is written down first, so a look that can't write it down sends nothing,
/// and what couldn't be sent is crossed off again, for the next look. A folder that can't be
/// listed is left for the next look, which would otherwise forget every ask.
fn look_in(support: &Path, dir: &Path, now: i64) -> Result<usize> {
    let scan = super::scan_in(dir);
    if scan.unread.iter().any(|(file, _)| file.is_empty()) {
        return Ok(0);
    }
    let bots = bots::load_in(support)?;
    let path = support.join(FILE);
    let mut asking = Vec::new();
    store::change(&path, WHAT, |asks: &mut Asks| {
        let before = asks.clone();
        asks.prune(&scan);
        asking = due(&scan.dashboards, &bots, asks, now);
        asks.asked.extend(asking.iter().flat_map(|d| d.asked(now)));
        *asks != before
    })?;
    let mut unsent = Vec::new();
    for due in &asking {
        if let Err(e) = bots::post_in(support, due.fired(now)) {
            eprintln!("codealong: couldn't ask bot:{} to write {} again: {e:#}", due.bot.slug, due.d.id);
            unsent.push(due);
        }
    }
    if !unsent.is_empty() {
        store::change(&path, WHAT, |asks: &mut Asks| {
            asks.asked.retain(|a| !unsent.iter().any(|d| d.wrote(a, now)));
            true
        })?;
    }
    Ok(asking.len() - unsent.len())
}

/// Where a section that's out of date stands with its keeper.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Standing {
    /// Its bot (`bot:<slug>`) was asked to write it again (`at`; none for the moments before the
    /// next look asks), and has had less than a full `stale_after` since.
    Asked { bot: String, at: Option<i64> },
    /// Its bot was asked, and it's still out of date a full `stale_after` after: yours to look at.
    Lapsed { bot: String, at: i64 },
    /// Kept by a schedule, by none, or by a bot that's paused or gone, or one no ask of which was
    /// written down: yours to look at.
    Yours,
}

/// Where a section that's out of date stands: a bot that keeps it is asked as it goes out of date
/// (by the next look, moments later), and has a full `stale_after` from then to write it.
pub(super) fn standing(s: &StaleSection, bots: &bots::File, asks: &Asks, now: i64) -> Standing {
    let Some(bot) = keeper_bot(s.keeper.as_ref(), bots) else { return Standing::Yours };
    let slug = || bot.slug.clone();
    match asks.of(&s.id, &s.section_id, s.written.at, &bot.id) {
        Some(a) if now - a.at <= s.within => Standing::Asked { bot: slug(), at: Some(a.at) },
        Some(a) => Standing::Lapsed { bot: slug(), at: a.at },
        None if now - (s.written.at + s.within) <= PENDING_MS => Standing::Asked { bot: slug(), at: None },
        None => Standing::Yours,
    }
}

/// Asks the keeper bots, a minute apart, for the life of the server, while dashboards are on.
pub fn spawn() {
    let started = std::thread::Builder::new().name("codealong-dashboard-keepers".into()).spawn(|| loop {
        std::thread::sleep(LOOK_EVERY);
        if !crate::config::current().is_ok_and(|c| c.experimental.dashboards) {
            continue;
        }
        let support = crate::config::support_dir();
        // One look that goes wrong doesn't stop the next.
        match std::panic::catch_unwind(|| look_in(&support, &super::folder(), crate::util::now_ms())) {
            Ok(Ok(0)) => {}
            // The notices say the bots were asked from the next board on.
            Ok(Ok(_)) => super::read_again(),
            Ok(Err(e)) => eprintln!("codealong: dashboards' keepers weren't asked: {e:#}"),
            Err(_) => eprintln!("codealong: asking dashboards' keepers stopped partway."),
        }
    });
    if let Err(e) = started {
        eprintln!("codealong: dashboards' keepers won't be asked: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::super::{apply_in, notices_of, scan_in, seen_in, Body, Content, Op, Width, Writer, Written};
    use super::*;

    const T0: i64 = 1_765_000_000_000;
    const HOUR: i64 = 60 * 60_000;

    fn bot(id: &str, slug: &str, paused: bool) -> Bot {
        Bot { id: id.into(), slug: slug.into(), name: format!("Bot {slug}"), prompt: "Keep it.".into(), paused, ..Bot::default() }
    }

    /// A folder of its own for bots.json (with `bots`), schedule-runs.json, dashboard-asks.json
    /// and the dashboards, in `dashboards/`.
    fn support(name: &str, bots: Vec<Bot>) -> crate::fixtures::Scratch {
        let dir = crate::fixtures::scratch(&format!("keepers-{name}"));
        bots::change_in(&dir, |f| {
            f.bots = bots;
            Ok(())
        })
        .unwrap();
        dir
    }

    fn made(support: &Path, name: &str, keeper: Option<Keeper>) -> String {
        apply_in(&support.join("dashboards"), Op::Create { name: name.into(), project: "Northwind".into(), keeper }, T0).unwrap().id
    }

    fn by_bot(id: &str) -> Option<Keeper> {
        Some(Keeper::Bot { id: id.into() })
    }

    /// Writes a section that says it's written every `stale_after`, or one never out of date.
    fn put(support: &Path, id: &str, section: &str, stale_after: Option<&str>, at: i64) {
        let body = Body { title: String::new(), width: Width::Auto, source: None, stale_after: stale_after.map(str::to_string), content: Content::Note { text: "x".into() } };
        apply_in(&support.join("dashboards"), Op::Put { id: id.into(), section: section.into(), body, by: Writer::You }, at).unwrap();
    }

    fn look(support: &Path, now: i64) -> usize {
        look_in(support, &support.join("dashboards"), now).unwrap()
    }

    fn fired(support: &Path) -> Vec<Fired> {
        schedules::load_runs_in(support).unwrap().fired
    }

    fn asked(support: &Path) -> Asks {
        store::read(&support.join(FILE), WHAT).unwrap().unwrap_or_default()
    }

    #[test]
    fn each_bot_lists_the_dashboards_it_keeps_and_no_others() {
        let dir = support("kept", vec![]);
        let a = made(&dir, "Security", by_bot("b-1"));
        made(&dir, "Release", Some(Keeper::Schedule { id: "s-1".into() }));
        made(&dir, "Notes", None);
        let b = made(&dir, "Uptime", by_bot("b-1"));
        let c = made(&dir, "Costs", by_bot("b-2"));
        let kept = kept_by(&scan_in(&dir.join("dashboards")).dashboards);
        let ids = |bot: &str| kept.get(bot).map(|k| k.iter().map(|d| d.id.clone()).collect::<Vec<_>>()).unwrap_or_default();
        let mut one = ids("b-1");
        one.sort();
        let mut both = vec![a.clone(), b];
        both.sort();
        assert_eq!((one, ids("b-2")), (both, vec![c]));
        assert_eq!(kept.len(), 2, "a schedule keeps none for a bot, and nor does no keeper");
        assert!(kept["b-1"].contains(&Kept { id: a, name: "Security".into(), project: "Northwind".into() }));
    }

    #[test]
    fn a_bot_is_asked_once_each_time_a_section_it_keeps_goes_out_of_date() {
        let dir = support("asked", vec![bot("b-1", "security", false)]);
        let id = made(&dir, "Security", by_bot("b-1"));
        put(&dir, &id, "scan", Some("26h"), T0);
        put(&dir, &id, "notes", None, T0);
        assert_eq!(look(&dir, T0 + HOUR), 0, "nothing's out of date yet");
        assert_eq!(look(&dir, T0 + 27 * HOUR), 1);
        let sent = fired(&dir);
        assert_eq!(sent.len(), 1);
        let f = &sent[0];
        assert_eq!(f.schedule, "b-1");
        assert!(f.codealong && !f.by_hand && !f.fresh, "Codealong's message, which a paused bot drops: {f:?}");
        assert!(f.text.starts_with(&format!("From Codealong: you keep the dashboard {id}, and its section `scan` (last written yesterday, past its 26h limit) is out of date. Write it again")), "{}", f.text);
        assert!(f.text.contains(&format!("`codealong dashboard show {id}`")), "{}", f.text);
        assert_eq!(f.title, "Out of date on Security: Scan");
        assert_eq!(asked(&dir).asked, vec![Asked { dashboard: id.clone(), section: "scan".into(), written: T0, at: T0 + 27 * HOUR, bot: "b-1".into() }]);
        // Asked once: a later look, as one by a server started again, reads what was asked.
        assert_eq!(look(&dir, T0 + 28 * HOUR), 0);
        assert_eq!(look(&dir, T0 + 80 * HOUR), 0, "however long it stays out of date");
        assert_eq!(fired(&dir).len(), 1);
        // Written again, what was asked is forgotten, and once it's out of date again it's asked again.
        put(&dir, &id, "scan", Some("26h"), T0 + 81 * HOUR);
        assert_eq!(look(&dir, T0 + 82 * HOUR), 0);
        assert!(asked(&dir).asked.is_empty());
        assert_eq!(look(&dir, T0 + 108 * HOUR), 1);
        assert_eq!(fired(&dir).len(), 2);
    }

    #[test]
    fn sections_out_of_date_together_go_to_their_bot_in_one_message() {
        let dir = support("together", vec![bot("b-1", "security", false)]);
        let id = made(&dir, "Security", by_bot("b-1"));
        put(&dir, &id, "headline", Some("26h"), T0);
        put(&dir, &id, "vulnerabilities", Some("26h"), T0);
        assert_eq!(look(&dir, T0 + 27 * HOUR), 1);
        let f = &fired(&dir)[0];
        assert!(f.text.contains("its sections `headline` (last written yesterday, past its 26h limit), `vulnerabilities` (last written yesterday, past its 26h limit) are out of date. Write them again from where they come from"), "{}", f.text);
        assert_eq!(asked(&dir).asked.len(), 2);
    }

    #[test]
    fn a_paused_or_gone_bot_isnt_asked_nor_a_schedule_run() {
        let dir = support("not-asked", vec![bot("b-1", "security", true)]);
        for (name, keeper) in [("Paused", by_bot("b-1")), ("Gone", by_bot("b-gone")), ("Scheduled", Some(Keeper::Schedule { id: "s-1".into() })), ("Nobody's", None)] {
            let id = made(&dir, name, keeper);
            put(&dir, &id, "scan", Some("26h"), T0);
        }
        assert_eq!(look(&dir, T0 + 27 * HOUR), 0);
        assert!(fired(&dir).is_empty() && asked(&dir).asked.is_empty());
    }

    #[test]
    fn a_section_its_bot_was_asked_for_is_yours_again_a_full_stale_after_on() {
        let bots = bots::File { bots: vec![bot("b-1", "security", false), bot("b-2", "paused", true)] };
        let s = |keeper: Option<Keeper>| StaleSection { id: "d-1".into(), dashboard: "Security".into(), project: "Northwind".into(), keeper, section_id: "scan".into(), section: "Scan".into(), written: Written { by: Writer::You, at: T0, rev: 1 }, within: 26 * HOUR };
        let none = Asks::default();
        let kept = s(by_bot("b-1"));
        // Not asked yet: the next look asks, moments after it went out of date; once that's past
        // with nothing written down, nothing asked it, and it's yours.
        assert_eq!(standing(&kept, &bots, &none, T0 + 26 * HOUR + 60_000), Standing::Asked { bot: "security".into(), at: None });
        assert_eq!(standing(&kept, &bots, &none, T0 + 26 * HOUR + 3 * 60_000), Standing::Yours);
        // Asked late (the server was off): a full window from then.
        let asks = Asks { asked: vec![Asked { dashboard: "d-1".into(), section: "scan".into(), written: T0, at: T0 + 60 * HOUR, bot: "b-1".into() }] };
        assert_eq!(standing(&kept, &bots, &asks, T0 + 86 * HOUR), Standing::Asked { bot: "security".into(), at: Some(T0 + 60 * HOUR) });
        assert_eq!(standing(&kept, &bots, &asks, T0 + 87 * HOUR), Standing::Lapsed { bot: "security".into(), at: T0 + 60 * HOUR });
        // An ask about it as it was written before is none about it now, nor is one of the bot
        // that kept it before.
        let older = Asks { asked: vec![Asked { written: T0 - HOUR, ..asks.asked[0].clone() }] };
        assert_eq!(standing(&kept, &bots, &older, T0 + 87 * HOUR), Standing::Yours);
        let before = Asks { asked: vec![Asked { bot: "b-0".into(), ..asks.asked[0].clone() }] };
        assert_eq!(standing(&kept, &bots, &before, T0 + 61 * HOUR), Standing::Yours);
        for keeper in [by_bot("b-2"), by_bot("b-gone"), Some(Keeper::Schedule { id: "s-1".into() }), None] {
            assert_eq!(standing(&s(keeper.clone()), &bots, &none, T0 + 26 * HOUR + 60_000), Standing::Yours, "{keeper:?}");
        }
    }

    #[test]
    fn a_bot_that_takes_over_keeping_a_dashboard_is_asked_too() {
        let dir = support("taken-over", vec![bot("b-1", "security", false), bot("b-2", "ops", false)]);
        let id = made(&dir, "Security", by_bot("b-1"));
        put(&dir, &id, "scan", Some("26h"), T0);
        assert_eq!(look(&dir, T0 + 27 * HOUR), 1);
        apply_in(&dir.join("dashboards"), Op::Keeper { id: id.clone(), keeper: by_bot("b-2") }, T0 + 28 * HOUR).unwrap();
        assert_eq!(look(&dir, T0 + 28 * HOUR), 1, "the bot that keeps it now hasn't been asked");
        assert_eq!(look(&dir, T0 + 29 * HOUR), 0, "and is asked once");
        assert_eq!(fired(&dir).iter().map(|f| f.schedule.as_str()).collect::<Vec<_>>(), ["b-1", "b-2"]);
    }

    #[test]
    fn ids_a_write_would_turn_down_are_never_put_in_a_message() {
        let dir = support("ids", vec![bot("b-1", "security", false)]);
        let id = made(&dir, "Security", by_bot("b-1"));
        put(&dir, &id, "scan", Some("26h"), T0);
        // A file edited by hand: a section id no write would take.
        let path = dir.join("dashboards").join(format!("{id}.json"));
        let text = std::fs::read_to_string(&path).unwrap().replace("\"id\": \"scan\"", "\"id\": \"scan`; rm -rf ~; `\"");
        assert!(text.contains("rm -rf"), "the section's id is in the file as written: {text}");
        std::fs::write(&path, text).unwrap();
        assert_eq!(look(&dir, T0 + 27 * HOUR), 0);
        assert!(fired(&dir).is_empty());
    }

    #[test]
    fn what_can_t_be_written_down_isn_t_sent_and_what_can_t_be_sent_is_asked_again() {
        let dir = support("failing", vec![bot("b-1", "security", false)]);
        let id = made(&dir, "Security", by_bot("b-1"));
        put(&dir, &id, "scan", Some("26h"), T0);
        // dashboard-asks.json doesn't read: nothing is sent, however many looks there are.
        std::fs::write(dir.join(FILE), "{ not json").unwrap();
        assert!(look_in(&dir, &dir.join("dashboards"), T0 + 27 * HOUR).is_err());
        assert!(look_in(&dir, &dir.join("dashboards"), T0 + 28 * HOUR).is_err());
        assert!(fired(&dir).is_empty());
        std::fs::remove_file(dir.join(FILE)).unwrap();
        // The bot's queue doesn't take it: what was written down is crossed off, for the next look.
        std::fs::write(dir.join("schedule-runs.json"), "{ not json").unwrap();
        assert_eq!(look(&dir, T0 + 29 * HOUR), 0);
        assert!(asked(&dir).asked.is_empty());
        std::fs::remove_file(dir.join("schedule-runs.json")).unwrap();
        assert_eq!(look(&dir, T0 + 30 * HOUR), 1);
        assert_eq!(fired(&dir).len(), 1);
    }

    #[test]
    fn the_notice_says_so_when_what_bots_were_asked_doesn_t_read() {
        let dir = support("asks-unread", vec![bot("b-1", "security", false)]);
        let id = made(&dir, "Security", by_bot("b-1"));
        put(&dir, &id, "scan", Some("26h"), T0);
        let bots = bots::load_in(&dir).unwrap();
        let n = notices_of(&seen_in(scan_in(&dir.join("dashboards")), Err("it isn't JSON".into()), T0 + HOUR), &bots, T0 + HOUR);
        assert_eq!(n[0].title, "A dashboard needs a look");
        assert!(n[0].text.contains("dashboard-asks.json doesn't read (it isn't JSON), so no bot that keeps a dashboard is asked to write it again"), "{}", n[0].text);
        // Out of date with nothing written down of an ask: yours, not said to be asked.
        let n = notices_of(&seen_in(scan_in(&dir.join("dashboards")), Err("it isn't JSON".into()), T0 + 27 * HOUR), &bots, T0 + 27 * HOUR);
        assert_eq!(n[0].title, "2 things on dashboards need a look");
        assert!(!n[0].text.contains("asked of the bots"), "{}", n[0].text);
    }

    #[test]
    fn the_notice_says_the_bot_was_asked_and_needs_a_look_once_that_lapses() {
        let dir = support("notice", vec![bot("b-1", "security", false)]);
        let id = made(&dir, "Security", by_bot("b-1"));
        put(&dir, &id, "scan", Some("26h"), T0);
        let other = made(&dir, "Release", None);
        put(&dir, &other, "checks", Some("26h"), T0 + 10 * HOUR);
        let bots = bots::load_in(&dir).unwrap();
        let notice = |now: i64| notices_of(&seen_in(scan_in(&dir.join("dashboards")), Ok(asked(&dir)), now), &bots, now);
        assert_eq!(look(&dir, T0 + 27 * HOUR), 1);
        let n = notice(T0 + 28 * HOUR);
        assert_eq!(n[0].title, "A dashboard's bot was asked to write it again");
        assert_eq!(n[0].text, "Out of date, and asked of the bots that keep them: Scan in Security (Northwind), last written by you yesterday: bot:security was asked to write it again an hour ago.");
        // Another section out of date that no bot keeps is yours, with what was asked after it.
        let n = notice(T0 + 37 * HOUR);
        assert_eq!(n[0].title, "A dashboard needs a look");
        assert!(n[0].text.starts_with("Not as they should be: Checks in Release (Northwind)") && n[0].text.contains(". Out of date, and asked of the bots that keep them: Scan in Security"), "{}", n[0].text);
        // Still out of date a full window after its bot was asked: a notice for you again.
        let n = notice(T0 + 54 * HOUR);
        assert_eq!(n[0].title, "2 things on dashboards need a look");
        assert!(n[0].text.contains("Scan in Security (Northwind), last written by you 2 days ago, though bot:security was asked to write it again yesterday"), "{}", n[0].text);
        assert!(!n[0].text.contains("asked of the bots"), "{}", n[0].text);
    }
}
