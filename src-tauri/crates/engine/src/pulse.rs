//! The heartbeat at the foot of the main window (src/ui/Pulse.tsx): every model call of the last
//! couple of minutes, on every account, as a beat, from the token ledger (ledger.rs); and for the
//! card over it, a few numbers about the last minute, hour and day.
//!
//! The ledger reads every record once a minute, which would have the beats come in a minute late
//! and all at once. So while a window asks for the beats (`ask`, every couple of seconds while
//! it's shown), the engine hands the ledger the records it finds written (`written`), which it
//! reads on their own as they're written; once no window has asked for a while (`wanted`), it
//! goes back to its minute. A harness that keeps its calls in a database
//! (`Adapter::token_uses_since`) is still read on the minute.
//!
//! A call's time is its record's, so a beat read late is still drawn where it happened, and its
//! output is what it wrote: a reply's record is written as it streams, so a beat can grow as the
//! rest of it is read.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};

use anyhow::Result;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use crate::prices::Price;

pub(crate) mod plans;

/// How far back the beats go: the window draws the newest part, and keeps the rest for the moments
/// between one ask and the next.
pub const BEATS_MS: i64 = 2 * 60_000;
const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;
/// How far back the card's busiest session looks: what's busy now, not over the hour.
const NOW_MS: i64 = 10 * MINUTE_MS;
/// How many of the hour's models the card names.
const MODELS: usize = 3;
/// How long after a window last asked the ledger keeps reading the files the watcher hears
/// written: a few asks missed (a window busy, a slow read) don't send it back to its minute.
const WANTED_MS: i64 = 30_000;

/// When a window last asked for the beats (0 never).
static ASKED: AtomicI64 = AtomicI64::new(0);

/// A window is showing the heartbeat now: the ledger reads what's written as it's written.
pub fn ask(now: i64) {
    ASKED.store(now, Ordering::Relaxed);
}

/// Whether a window has asked for the beats lately, for the file watcher to hand the ledger the
/// files it hears written.
pub fn wanted(now: i64) -> bool {
    wanted_since(ASKED.load(Ordering::Relaxed), now)
}

fn wanted_since(asked: i64, now: i64) -> bool {
    asked > 0 && (0..WANTED_MS).contains(&(now - asked))
}

/// No window has asked: for a test that has asked (`ask`) to be done with it.
#[cfg(test)]
pub fn unask() {
    ASKED.store(0, Ordering::Relaxed);
}

/// Hands the ledger records just written, for their calls to beat now rather than on its minute,
/// while a window wants the beats: what the readers found grown (`Engine::take`), heard of by the
/// watcher or found by looking, as Codex's rollouts are (FSEvents can hold back what's appended to
/// one still open) and Antigravity's logs (under folders watched only at their top); and what the
/// watcher heard that the readers skip, as subagents' records (engine/watch.rs). A file handed in
/// twice in a moment is read once.
pub fn written(paths: impl IntoIterator<Item = PathBuf>, now: i64) {
    if !wanted(now) {
        return;
    }
    let paths: Vec<PathBuf> = paths.into_iter().collect();
    if !paths.is_empty() {
        crate::ledger::nudge_files(paths);
    }
}

/// One model call.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Beat {
    pub at: i64,
    /// The account it was made on, whose color it's drawn in.
    pub account: String,
    /// The tokens it wrote, thinking included: how tall its beat is.
    pub output: u64,
}

/// The heartbeat: the calls of the last `BEATS_MS` and how fast they're coming.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Pulse {
    /// Oldest first.
    pub beats: Vec<Beat>,
    /// Calls in the last minute: its beats a minute.
    pub per_minute: u32,
    /// Tokens written a second, over the last minute.
    pub per_second: f64,
    /// When the newest call there's any record of was made (none for an empty ledger): how long
    /// it's been flat.
    pub last_at: Option<i64>,
    /// When the ledger last read records (0 before its first read).
    pub as_of: i64,
    /// How fast the machine is receiving and sending (traffic.rs), for the card's machine load.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub network: Option<crate::traffic::Network>,
}

/// What the calls over a span came to.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PulseSpan"))]
#[serde(rename_all = "camelCase")]
pub struct Span {
    pub calls: u64,
    pub sessions: u64,
    /// Tokens written.
    pub output: u64,
    /// Every prompt's tokens, and how many of them were read from a cache.
    pub prompt: u64,
    pub cache_read: u64,
    /// What they'd cost at API prices (what a harness recorded, where it did), and the tokens no
    /// price was found for, which it leaves out.
    pub api: f64,
    pub unpriced: u64,
}

/// A share of what was written: a session's or an account's.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PulseShare"))]
#[serde(rename_all = "camelCase")]
pub struct Share {
    /// A session's key, or an account's name.
    pub key: String,
    pub output: u64,
}

/// What a model wrote, and how much of it on each account, whose colors its bar is drawn in.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PulseModel"))]
#[serde(rename_all = "camelCase")]
pub struct ModelShare {
    /// The model's name, empty for calls recorded without one.
    pub key: String,
    pub output: u64,
    /// The most first. None from a machine whose Codealong is from before it said.
    // Retire the default after v0.70, once every linked machine says it.
    #[serde(default)]
    pub accounts: Vec<Share>,
}

/// The session that's written the most lately.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PulseBusiest"))]
#[serde(rename_all = "camelCase")]
pub struct Busiest {
    pub key: String,
    pub output: u64,
    /// Its title as the board has it (calls.rs `pulse_card`): none for one the board doesn't list,
    /// which the card leaves out.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub title: Option<String>,
}

/// What the heartbeat's card says of the last hour and day.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PulseCard"))]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub hour: Span,
    /// The last 24 hours.
    pub day: Span,
    /// The busiest sixty seconds of the last hour, in tokens written a second.
    pub peak_per_second: f64,
    /// The session that wrote the most in the last ten minutes, a subagent's calls its session's.
    pub busiest: Option<Busiest>,
    /// The models that wrote the most in the last hour, the most first.
    pub models: Vec<ModelShare>,
    /// What the hour's other models wrote, by account, the most first. None from a machine whose
    /// Codealong is from before it said.
    // Retire the default after v0.70, once every linked machine says it.
    #[serde(default)]
    pub rest: Vec<Share>,
    /// Consumption of the five-hour limits in the last hour.
    pub plans: Vec<plans::Plan>,
}

impl Card {
    /// As another machine of yours is sent it, for this one's card there: without the session it's
    /// busiest with, whose title and key are this machine's, and the plans, which came with its feed.
    pub fn for_device(self) -> Self {
        Card { busiest: None, plans: Vec::new(), ..self }
    }
}

/// Read the heartbeat and keep the ledger following writes while the window asks.
pub fn read(now: i64) -> Result<Pulse> {
    ask(now);
    let mut pulse = crate::ledger::with_db(|db| read_in(db, now))?;
    pulse.as_of = crate::ledger::heard();
    pulse.network = crate::traffic::now(now);
    Ok(pulse)
}

pub fn read_in(db: &Connection, now: i64) -> Result<Pulse> {
    let mut stmt = db.prepare_cached("SELECT c.at, s.account, c.output FROM calls c JOIN sessions s ON s.id = c.session WHERE c.at >= ?1 ORDER BY c.at")?;
    let beats = stmt
        .query_map([now - BEATS_MS], |r| Ok(Beat { at: r.get(0)?, account: r.get(1)?, output: r.get::<_, i64>(2)?.max(0) as u64 }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let minute: Vec<&Beat> = beats.iter().filter(|b| b.at > now - MINUTE_MS).collect();
    let written: u64 = minute.iter().map(|b| b.output).sum();
    let last_at = db.query_row("SELECT max(at) FROM calls", [], |r| r.get::<_, Option<i64>>(0))?;
    Ok(Pulse { per_minute: minute.len() as u32, per_second: written as f64 / 60.0, beats, last_at, as_of: 0, network: None })
}

/// What the card says now, from the app's ledger, at config.toml's prices.
pub fn card(now: i64, usage: &[crate::model::Usage]) -> Result<Card> {
    let prices = crate::config::with_prices(|p| p.clone());
    let config = crate::config::current()?;
    crate::ledger::with_db(|db| {
        let mut card = card_in(db, &prices, now)?;
        card.plans = plans::recent(db, &config.accounts, usage, now)?;
        Ok(card)
    })
}

pub fn card_in(db: &Connection, prices: &BTreeMap<String, Price>, now: i64) -> Result<Card> {
    let hour = db
        .prepare_cached("SELECT at, output FROM calls WHERE at >= ?1 ORDER BY at")?
        .query_map([now - HOUR_MS], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?.max(0))))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let busiest = shares(db, "SELECT s.key, sum(c.output) FROM calls c JOIN sessions s ON s.id = c.session WHERE c.at >= ?1 GROUP BY s.key ORDER BY 2 DESC LIMIT ?2", now - NOW_MS, 1)?.into_iter().next();
    let (models, rest) = by_model(written_by(db, now - HOUR_MS)?);
    Ok(Card {
        plans: Vec::new(),
        hour: span(db, prices, now - HOUR_MS)?,
        day: span(db, prices, now - crate::util::DAY_MS)?,
        peak_per_second: busiest_minute(&hour) as f64 / 60.0,
        busiest: busiest.filter(|b| b.output > 0).map(|b| Busiest { key: b.key, output: b.output, title: None }),
        models,
        rest,
    })
}

/// What each model wrote on each account since `from`, where it wrote anything.
fn written_by(db: &Connection, from: i64) -> Result<Vec<(String, Share)>> {
    let mut stmt = db.prepare_cached("SELECT c.model, s.account, sum(c.output) FROM calls c JOIN sessions s ON s.id = c.session WHERE c.at >= ?1 GROUP BY c.model, s.account HAVING sum(c.output) > 0")?;
    let rows = stmt.query_map([from], |r| Ok((r.get(0)?, Share { key: r.get(1)?, output: r.get::<_, i64>(2)?.max(0) as u64 })))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The `MODELS` that wrote the most, each with its accounts, and the accounts of all the others
/// together: the most first in each, and by name where two wrote as much.
fn by_model(written: Vec<(String, Share)>) -> (Vec<ModelShare>, Vec<Share>) {
    let mut models: BTreeMap<String, Vec<Share>> = BTreeMap::new();
    for (model, share) in written {
        models.entry(model).or_default().push(share);
    }
    let mut models: Vec<ModelShare> = models.into_iter().map(|(key, accounts)| ModelShare { key, output: accounts.iter().map(|a| a.output).sum(), accounts: most_first(accounts) }).collect();
    models.sort_by_key(|m| std::cmp::Reverse(m.output));
    let others = models.split_off(MODELS.min(models.len()));
    let mut rest: BTreeMap<String, u64> = BTreeMap::new();
    for share in others.into_iter().flat_map(|m| m.accounts) {
        *rest.entry(share.key).or_default() += share.output;
    }
    (models, most_first(rest.into_iter().map(|(key, output)| Share { key, output }).collect()))
}

fn most_first(mut shares: Vec<Share>) -> Vec<Share> {
    shares.sort_by(|a, b| b.output.cmp(&a.output).then_with(|| a.key.cmp(&b.key)));
    shares
}

/// The most written in any sixty seconds among `calls` (when each was made and what it wrote,
/// oldest first): over the minute up to each call, so a burst counts whole whatever the clock's
/// minutes, and for as long as it's among them. The last sixty seconds, the heartbeat's rate, are
/// within the minute up to the newest call, so this is never less.
fn busiest_minute(calls: &[(i64, i64)]) -> i64 {
    let (mut from, mut sum, mut most) = (0, 0, 0);
    for &(at, output) in calls {
        sum += output;
        while calls[from].0 <= at - MINUTE_MS {
            sum -= calls[from].1;
            from += 1;
        }
        most = most.max(sum);
    }
    most
}

fn span(db: &Connection, prices: &BTreeMap<String, Price>, from: i64) -> Result<Span> {
    let (calls, sessions, output, prompt, cache_read) = db
        .prepare_cached("SELECT count(*), count(DISTINCT session), coalesce(sum(output), 0), coalesce(sum(prompt), 0), coalesce(sum(cache_read), 0) FROM calls WHERE at >= ?1")?
        .query_row([from], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?)))?;
    let (api, unpriced) = crate::ledger::api_since(db, prices, from)?;
    let n = |v: i64| v.max(0) as u64;
    Ok(Span { calls: n(calls), sessions: n(sessions), output: n(output), prompt: n(prompt), cache_read: n(cache_read), api, unpriced })
}

fn shares(db: &Connection, sql: &str, from: i64, most: usize) -> Result<Vec<Share>> {
    let mut stmt = db.prepare_cached(sql)?;
    let rows = stmt.query_map(params![from, most as i64], |r| Ok(Share { key: r.get(0)?, output: r.get::<_, i64>(1)?.max(0) as u64 }))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_790_000_000_000;

    /// A call of `output` tokens on `account`'s session `key`, `ago` ms before NOW.
    fn call(db: &Connection, n: i64, account: &str, key: &str, ago: i64, output: i64) {
        let sid = crate::ledger::session_row(db, key, account, "/Users/me/projects/northwind-app").unwrap();
        db.execute(
            "INSERT INTO calls (id, at, session, model, input, cache_read, output, prompt) VALUES (?1, ?2, ?3, 'claude-opus-5-5', 1000, 9000, ?4, 10000)",
            params![n, NOW - ago, sid, output],
        )
        .unwrap();
    }

    #[test]
    fn a_window_wants_the_beats_only_for_a_while_after_it_last_asked() {
        assert!(!wanted_since(0, NOW), "nothing has asked yet");
        assert!(wanted_since(NOW - 2_000, NOW));
        assert!(!wanted_since(NOW - WANTED_MS, NOW), "nothing has asked for a while");
        // A clock that went back doesn't keep it reading for good.
        assert!(!wanted_since(NOW + 60_000, NOW));
    }

    #[test]
    fn an_empty_ledger_gives_the_window_a_flat_line() {
        let db = crate::ledger::in_memory();
        assert_eq!(read_in(&db, NOW).unwrap(), Pulse::default());
    }

    #[test]
    fn the_beats_are_the_last_two_minutes_calls_oldest_first_with_the_last_minutes_rate() {
        let db = crate::ledger::in_memory();
        call(&db, 1, "claude", "claude:claude:a", 30 * MINUTE_MS, 900);
        call(&db, 2, "work", "claude:work:b", 90_000, 600);
        call(&db, 3, "claude", "claude:claude:a", 20_000, 1_200);
        call(&db, 4, "work", "claude:work:b", 5_000, 600);
        let p = read_in(&db, NOW).unwrap();
        assert_eq!(p.beats.iter().map(|b| (b.at, b.account.as_str(), b.output)).collect::<Vec<_>>(), [(NOW - 90_000, "work", 600), (NOW - 20_000, "claude", 1_200), (NOW - 5_000, "work", 600)]);
        assert_eq!(p.per_minute, 2);
        assert!((p.per_second - 1_800.0 / 60.0).abs() < 1e-9, "{}", p.per_second);
        assert_eq!(p.last_at, Some(NOW - 5_000));
    }

    /// A burst across two of the clock's minutes counts whole, and for as long as it's in the
    /// hour, not only while it's in the last minute.
    #[test]
    fn the_busiest_minute_is_any_sixty_seconds_of_the_hour() {
        // 6,000 tokens at 12:00:40 and at 12:01:10, then a quiet call at 12:30.
        let at = |m: i64, s: i64| m * MINUTE_MS + s * 1_000;
        let calls = [(at(0, 40), 6_000), (at(1, 10), 6_000), (at(30, 0), 500)];
        assert_eq!(busiest_minute(&calls), 12_000);
        // Sixty seconds apart are two minutes, not one.
        assert_eq!(busiest_minute(&[(at(0, 0), 6_000), (at(1, 0), 6_000)]), 6_000);
        assert_eq!(busiest_minute(&[]), 0);
    }

    #[test]
    fn an_empty_ledger_is_a_flat_line() {
        let p = read_in(&crate::ledger::in_memory(), NOW).unwrap();
        assert_eq!((p.beats.len(), p.per_minute, p.per_second, p.last_at), (0, 0, 0.0, None));
        let c = card_in(&crate::ledger::in_memory(), &BTreeMap::new(), NOW).unwrap();
        assert_eq!(c, Card::default());
    }

    #[test]
    fn the_card_sums_the_hour_and_day_and_names_the_busiest_session_and_models() {
        let db = crate::ledger::in_memory();
        call(&db, 1, "claude", "claude:claude:a", 20 * HOUR_MS, 50_000);
        call(&db, 2, "claude", "claude:claude:a", 30 * MINUTE_MS, 6_000);
        call(&db, 3, "claude", "claude:claude:a", 30 * MINUTE_MS + 1_000, 6_000);
        call(&db, 4, "work", "claude:work:b", 2 * MINUTE_MS, 3_000);
        db.execute("UPDATE calls SET model = 'gpt-6.3' WHERE id = 4", []).unwrap();
        let c = card_in(&db, &BTreeMap::new(), NOW).unwrap();
        assert_eq!((c.hour.calls, c.hour.sessions, c.hour.output, c.hour.prompt, c.hour.cache_read), (3, 2, 15_000, 30_000, 27_000));
        assert_eq!((c.day.calls, c.day.sessions, c.day.output), (4, 2, 65_000));
        // The two calls a second apart are one minute's: 12,000 tokens in it.
        assert!((c.peak_per_second - 12_000.0 / 60.0).abs() < 1e-9, "{}", c.peak_per_second);
        // Ten minutes back, only b was busy.
        assert_eq!(c.busiest, Some(Busiest { key: "claude:work:b".into(), output: 3_000, title: None }));
        let on = |key: &str, output| Share { key: key.into(), output };
        assert_eq!(c.models, [ModelShare { key: "claude-opus-5-5".into(), output: 12_000, accounts: vec![on("claude", 12_000)] }, ModelShare { key: "gpt-6.3".into(), output: 3_000, accounts: vec![on("work", 3_000)] }]);
        assert_eq!(c.rest, []);
        // Priced as the Analytics window prices them: Opus 5.5's two calls at its list prices.
        assert!(c.hour.api > 0.0 && c.day.api > c.hour.api, "{} {}", c.hour.api, c.day.api);
        // Another machine is sent the numbers and models, not which session was busy.
        let sent = c.clone().for_device();
        assert_eq!((&sent.hour, &sent.models, sent.busiest), (&c.hour, &c.models, None));
    }

    #[test]
    fn each_model_says_which_accounts_wrote_it_and_so_do_the_rest_together() {
        let db = crate::ledger::in_memory();
        let calls = [("claude", "opus", 5_000), ("work", "opus", 7_000), ("work", "opus", 2_000), ("codex", "sol", 6_000), ("work", "haiku", 900), ("claude", "flash", 300), ("codex", "mini", 200), ("claude", "nano", 250), ("work", "silent", 0)];
        for (n, (account, model, output)) in calls.into_iter().enumerate() {
            call(&db, n as i64, account, &format!("claude:{account}:a"), MINUTE_MS, output);
            db.execute("UPDATE calls SET model = ?1 WHERE id = ?2", params![model, n as i64]).unwrap();
        }
        let c = card_in(&db, &BTreeMap::new(), NOW).unwrap();
        let said = |shares: &[Share]| shares.iter().map(|s| format!("{} {}", s.key, s.output)).collect::<Vec<_>>().join(", ");
        assert_eq!(c.models.iter().map(|m| (m.key.as_str(), m.output, said(&m.accounts))).collect::<Vec<_>>(), [("opus", 14_000, "work 9000, claude 5000".into()), ("sol", 6_000, "codex 6000".into()), ("haiku", 900, "work 900".into())]);
        assert_eq!(said(&c.rest), "claude 550, codex 200");
        // The rows come to the hour's total.
        assert_eq!(c.models.iter().map(|m| m.output).sum::<u64>() + c.rest.iter().map(|s| s.output).sum::<u64>(), c.hour.output);
    }

    /// A linked machine of an earlier build says what each model wrote, not on which accounts.
    #[test]
    fn a_card_from_before_models_said_their_accounts_still_reads() {
        let mut sent = serde_json::to_value(Card { models: vec![ModelShare { key: "gpt-6.3".into(), output: 3_000, accounts: Vec::new() }], ..Card::default() }).unwrap();
        sent.as_object_mut().unwrap().remove("rest");
        sent["models"][0].as_object_mut().unwrap().remove("accounts");
        let card: Card = serde_json::from_value(sent).unwrap();
        assert_eq!((card.models[0].output, card.models[0].accounts.len(), card.rest.len()), (3_000, 0, 0));
    }
}
