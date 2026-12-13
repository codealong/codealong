//! An agent paging its user, only from this machine's own socket. It's the caller's session
//! that needs attention. No destination, session key or credentials come from the request.
//! Pushover handles repeats and acknowledgment, including when the machine sleeps.
//! https://pushover.net/api and https://pushover.net/api/receipts

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::{self, Config, PagingCfg};
use crate::model::{Board, Session};
use crate::{boundary, engine, http, os, schedules, store, throttle, util};

const SERVICE: &str = "Codealong Pushover";
const SETUP: &str = "Run `codealong config pushover --device <name>` in your own terminal to set up Pushover.";
const EXPIRE: i64 = 300;
const GENERIC: &str = "An agent needs your attention.";

struct Destination {
    token: String,
    user: String,
    device: String,
}

impl Destination {
    // Only characters safe inside the OS secret store's quotes. A single item keeps a change
    // of account and destination atomic.
    fn new(token: &str, user: &str, device: &str) -> Result<Self> {
        let key = |s: &str| s.len() == 30 && s.bytes().all(|c| c.is_ascii_alphanumeric());
        ensure!(key(token) && key(user), "Pushover's application token and user key are each 30 letters and digits.");
        ensure!((1..=25).contains(&device.len()) && device.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)),
            "Give one Pushover device name, up to 25 letters, digits, underscores or hyphens.");
        Ok(Self { token: token.into(), user: user.into(), device: device.into() })
    }

    fn read() -> Result<Self> {
        let item = os::secrets::read(SERVICE).context(SETUP)?;
        let (token, rest) = item.split_once(':').context(SETUP)?;
        let (user, device) = rest.split_once(':').context(SETUP)?;
        Self::new(token, user, device)
    }

    fn address(&self) -> Value {
        json!({"token": self.token, "user": self.user, "device": self.device})
    }

    // Pushover falls back to all devices for an invalid name. Check again before each send.
    fn validate(&self) -> Result<()> {
        let reply = post("users/validate", &self.address()).context("Couldn't verify the Pushover keys and device.")?;
        ensure!(reply.devices.contains(&self.device), "That device isn't active on this Pushover account.");
        Ok(())
    }

    fn send(&self, page: &Page) -> Result<String> {
        let mut body = self.address();
        body["title"] = json!("Codealong");
        body["message"] = json!(page.message);
        body["priority"] = json!(2);
        body["retry"] = json!(30);
        body["expire"] = json!(EXPIRE);
        if let Some(url) = &page.link {
            body["url"] = json!(url);
            body["url_title"] = json!("Open session");
        }
        let reply = post("messages", &body).context("Couldn't confirm delivery to Pushover. The page may already be on its way.")?;
        reply.receipt.filter(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_alphanumeric()))
            .context("Pushover accepted the page but didn't return a usable receipt. Acknowledge it on the phone to stop repeats.")
    }
}

/// Checks and saves a destination without paging it. Never return either key, even on failure.
pub fn setup(token: &str, user: &str, device: &str) -> Result<()> {
    let d = Destination::new(token.trim(), user.trim(), device.trim())?;
    d.validate()?;
    let item = format!("{}:{}:{}", d.token, d.user, d.device);
    ensure!(os::secrets::save(SERVICE, &item).is_ok() && os::secrets::read(SERVICE).as_ref() == Some(&item),
        "Couldn't save the Pushover keys in the OS secret store.");
    Ok(())
}

#[derive(Deserialize)]
struct Reply {
    status: u8,
    #[serde(default)]
    devices: Vec<String>,
    receipt: Option<String>,
}

// Neither a transport error nor the provider's response body is safe to show as-is.
fn post(endpoint: &str, body: &Value) -> Result<Reply> {
    let url = format!("https://api.pushover.net/1/{endpoint}.json");
    let response = http::call("POST", &url, &[], Some(body), Duration::from_secs(10)).ok().context("Couldn't reach Pushover.")?;
    ensure!(response.status == 200, "Pushover returned HTTP {}.", response.status);
    let reply: Reply = serde_json::from_str(&response.body).ok().context("Couldn't read Pushover's answer.")?;
    ensure!(reply.status == 1, "Pushover turned down the request.");
    Ok(reply)
}

struct Page {
    key: String,
    grant: String,
    message: String,
    link: Option<String>,
}

// A reply may arrive even while the keychain or Pushover is being consulted. Keep each
// request's own signal until its watch ends, including when two requests race to reserve.
struct Waiting {
    key: String,
    answered: AtomicBool,
}

static WAITING: Mutex<Vec<Weak<Waiting>>> = Mutex::new(Vec::new());

fn listen(key: &str) -> Arc<Waiting> {
    let waiting = Arc::new(Waiting { key: key.into(), answered: AtomicBool::new(false) });
    let mut all = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|w| w.strong_count() != 0);
    all.push(Arc::downgrade(&waiting));
    waiting
}

/// An answer or a message, including one queued before it reaches the harness. A schedule
/// can write as Sender::You too, but never answers here from a window or phone.
pub(crate) fn replied(from: &crate::actions::From, key: &str, sent: Option<&crate::send::Sent>) {
    use crate::actions::From;
    if !matches!(from, From::Here | From::Phone) || sent.is_some_and(|s| s.opened) {
        return;
    }
    for w in WAITING.lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(Weak::upgrade) {
        if w.key == key {
            w.answered.store(true, Ordering::Relaxed);
        }
    }
}

fn active(grant: &str, s: &Session, board: &Board) -> bool {
    if let Some(slug) = grant.strip_prefix("bot:") {
        return s.bot.as_ref().is_some_and(|b| b.current && !b.paused && b.slug == slug);
    }
    if let Some(id) = grant.strip_prefix("schedule:") {
        return board.schedules.iter().any(|i| i.schedule.id == id && !i.schedule.paused && match i.schedule.run.to {
            schedules::To::Thread => i.thread.as_deref() == Some(&s.key),
            schedules::To::New => true,
            _ => false,
        });
    }
    grant == s.key
}

fn grant_for(paging: &PagingCfg, s: &Session, board: &Board, dir: &Path) -> Result<String> {
    if paging.allow.contains(&s.key) {
        return Ok(s.key.clone());
    }
    let mut grants = paging.allow.iter().filter(|g| active(g, s, board)).peekable();
    if grants.peek().is_some() {
        let runs = schedules::load_runs_in(dir)?;
        for grant in grants {
            let Some(id) = grant.strip_prefix("schedule:").or_else(|| s.bot.as_ref().map(|b| b.id.as_str())) else { continue };
            if runs.of.get(id).and_then(|t| t.confirmed_start.as_ref()) == Some(&s.key) {
                return Ok(grant.clone());
            }
        }
    }
    bail!("This session isn't allowed to page you. Your user controls [paging] allow in config.toml. Don't change it yourself.");
}

fn plan(cfg: &Config, board: &Board, dir: &Path, key: &str, note: Option<&str>) -> Result<Page> {
    let paging = cfg.paging.as_ref().filter(|p| p.enabled).context("Paging is off. See [paging] in config.toml and `codealong config pushover --help`.")?;
    let (lane, s) = board.session(key).context("The session asking to page isn't on this machine's board.")?;
    ensure!(lane.device.is_none() && s.live && !s.archived && s.snoozed_until.is_none(), "Only a live local session that isn't archived or snoozed can page.");
    let grant = grant_for(paging, s, board, dir)?;
    let outside = boundary::group_of(cfg, &s.account).is_none();
    let message = note.filter(|_| outside && paging.include_note).and_then(|n| n.split(['\r', '\n']).next()).map(|n| util::one_line(n, 240))
        .filter(|n| !n.is_empty()).unwrap_or_else(|| GENERIC.to_string());
    // iPhone reads the key verbatim, including its colons. Omit an unsafe path altogether.
    let simple = key.bytes().all(|c| c.is_ascii_alphanumeric() || b":._-".contains(&c));
    let link = (outside && paging.session_link && simple).then(|| format!("codealong://session/{key}"));
    Ok(Page { key: key.into(), grant, message, link })
}

/// One page per machine per five minutes, even across restarts. Reserve before sending:
/// a timeout doesn't tell us whether Pushover accepted it.
fn reserve(dir: &Path, now: i64) -> Result<()> {
    let path = dir.join("last-page.json");
    let _lock = store::lock(&path)?;
    if let Some(last) = store::read::<i64>(&path, "last page")? {
        ensure!(now.saturating_sub(last) >= EXPIRE * 1000, "A page was already requested in the last five minutes. Don't retry.");
    }
    store::save(&path, &now)
}

impl Page {
    fn stop(&self, cfg: &Config, board: &Board) -> bool {
        if !cfg.paging.as_ref().is_some_and(|p| p.enabled && p.allow.contains(&self.grant)) {
            return true;
        }
        !board.loading && board.session(&self.key).is_none_or(|(_, s)| {
            s.archived || s.snoozed_until.is_some() || !active(&self.grant, s, board)
        })
    }

    // Pushover stops on acknowledgment itself. Ask it to stop early on a reply in Codealong
    // or a revoked grant too. Nothing persisted here can replay a page.
    fn watch(self, engine: engine::Handle, waiting: Arc<Waiting>, token: String, receipt: String) {
        let report = engine.clone();
        throttle::background("page", move || {
            let started = util::now_ms();
            while util::now_ms() - started < EXPIRE * 1000 {
                if waiting.answered.load(Ordering::Relaxed) || config::current().is_ok_and(|cfg| engine.read(|b| self.stop(&cfg, b))) {
                    return post(&format!("receipts/{receipt}/cancel"), &json!({"token": token})).is_ok();
                }
                std::thread::sleep(Duration::from_secs(3));
            }
            true
        }, move |ok| {
            let result = match ok {
                Some(true) => Ok(()),
                _ => Err("Acknowledge the page on your phone if it still rings. Repeats end after five minutes.".to_string()),
            };
            report.went(engine::Trouble::Paging, result);
        });
    }
}

#[derive(Serialize, Deserialize)]
pub struct Report {
    pub session: String,
    pub said: String,
}

/// The socket's own PID, never a session or PID claimed by the caller.
pub fn request(engine: &engine::Handle, pid: Option<u32>, note: Option<&str>, check: bool) -> Result<Report> {
    let pid = pid.context("Couldn't verify the process asking to page.")?;
    let (board, archived) = engine.try_snapshot()?;
    let cfg = config::current()?;
    let key = crate::cli::paging_caller(&board, archived.iter().map(|(_, s)| s), pid, &cfg, check)
        .context("Can't identify a live session by its process. Run `codealong session page me` directly from that session.")?;
    let dir = config::support_dir();
    let page = plan(&cfg, &board, &dir, &key, None)?;
    if check {
        ensure!(os::secrets::has(SERVICE), SETUP);
        return Ok(Report { session: key, said: "Paging is allowed and Pushover keys are saved. No page sent.".into() });
    }
    let waiting = listen(&key);
    let d = Destination::read()?;
    d.validate()?;
    // A keychain prompt or validation may have taken time. Apply the current settings and
    // check for a reply before committing to a page.
    let current = config::current()?;
    let board = engine.board();
    ensure!(!waiting.answered.load(Ordering::Relaxed) && !page.stop(&current, &board), "The request is no longer current.");
    let page = plan(&current, &board, &dir, &key, note)?;
    reserve(&dir, util::now_ms())?;
    let receipt = d.send(&page)?;
    let said = if page.message == GENERIC { "Pushover accepted a generic page." } else { "Pushover accepted the page with your note." };
    page.watch(engine.clone(), waiting, d.token, receipt);
    Ok(Report { session: key, said: format!("{said} Repeats every 30 seconds for up to five minutes unless acknowledged. Don't page again.") })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{lane, scratch, session};
    use crate::model::SessionBot;
    use crate::procs::stand_in;

    const KEY: &str = "claude:atlas:oak";
    const TOKEN: &str = "012345678901234567890123456789";
    const USER: &str = "abcdefabcdefabcdefabcdefabcdef";

    fn settings(grant: &str) -> Config {
        let paging = PagingCfg { enabled: true, allow: vec![grant.into()], ..PagingCfg::default() };
        Config { paging: Some(paging), ..Config::default() }
    }

    fn board(s: Session) -> Board {
        Board { lanes: vec![lane("/r", vec![s])], ..Board::default() }
    }

    #[test]
    fn paging_requires_a_local_live_unsnoozed_caller_and_an_exact_grant() {
        let dir = scratch("page");
        let calling = session(KEY);
        let b = board(calling.clone());
        let allowed = |cfg, b: &Board| plan(&cfg, b, &dir, KEY, None).is_ok();
        assert!(!allowed(Config::default(), &b));
        for wrong in ["*", "claude:atlas", "oak", "bot:oak"] {
            assert!(!allowed(settings(wrong), &b));
        }
        assert!(allowed(settings(KEY), &b));
        for other in [
            Session { live: false, ..calling.clone() },
            Session { archived: true, ..calling.clone() },
            Session { snoozed_until: Some(42), ..calling },
        ] {
            assert!(!allowed(settings(KEY), &board(other)));
        }
        assert!(request(&engine::Handle::over(b), None, None, false).is_err());
    }

    #[test]
    fn grants_follow_current_bots_and_owned_schedule_sessions_only() {
        let dir = scratch("page-schedule");
        use schedules::{runner, Item, Run, Runs, Schedule, To, Track};
        let known = Track { confirmed_start: Some(KEY.into()), ..Default::default() };
        let mut runs = Runs { of: [("daily".into(), known.clone()), ("night".into(), known)].into(), ..Runs::default() };
        store::save(&dir.join("schedule-runs.json"), &runs).unwrap();
        let bot = |current, paused| board(Session { bot: Some(SessionBot { id: "night".into(), slug: "nightly".into(), current, paused, ..SessionBot::default() }), ..session(KEY) });
        let cfg = settings("bot:nightly");
        let page = plan(&cfg, &bot(true, false), &dir, KEY, None).unwrap();
        for b in [bot(false, false), bot(true, true), board(session(KEY))] {
            assert!(plan(&cfg, &b, &dir, KEY, None).is_err());
            assert!(page.stop(&cfg, &b));
        }

        let cfg = settings("schedule:daily");
        let scheduled = |to, paused| {
            let schedule = Schedule { id: "daily".into(), paused, run: Run { to, ..Run::default() }, ..Schedule::default() };
            Board { schedules: vec![Item { schedule, thread: Some(KEY.into()), ..Item::default() }], ..board(session(KEY)) }
        };
        let b = scheduled(To::Thread, false);
        let page = plan(&cfg, &b, &dir, KEY, None).unwrap();
        assert!(!page.stop(&cfg, &b));
        for other in [scheduled(To::Session, false), scheduled(To::Thread, true), board(session(KEY))] {
            assert!(plan(&cfg, &other, &dir, KEY, None).is_err());
            assert!(page.stop(&cfg, &other));
        }
        let pending = schedules::Pending { lane: "/r".into(), account: "claude".into(), at: 1000 };
        let run = schedules::RunRecord { at: 1000, outcome: schedules::Outcome::Started, pending: Some(pending), ..Default::default() };
        runs.of.insert("daily".into(), Track { runs: vec![run], ..Track::default() });
        runner::apply(&mut runs, &runner::Note::Shown { id: "daily".into(), run_at: 1000, key: KEY.into(), thread: true });
        assert_eq!(runs.of["daily"].thread.as_deref(), Some(KEY));
        store::save(&dir.join("schedule-runs.json"), &runs).unwrap();
        assert!(plan(&cfg, &b, &dir, KEY, None).is_err());
    }

    #[test]
    fn details_are_opt_in_and_boundary_pages_always_stay_generic() {
        let dir = scratch("page-private");
        let b = board(Session { account: "atlas".into(), ..session(KEY) });
        let mut cfg = settings(KEY);
        let details = |cfg: &Config| {
            let p = plan(cfg, &b, &dir, KEY, Some("Review the build\nmore")).unwrap();
            (p.message, p.link)
        };
        assert_eq!(details(&cfg), (GENERIC.into(), None));
        cfg.paging.as_mut().unwrap().session_link = true;
        assert_eq!(details(&cfg), (GENERIC.into(), Some(format!("codealong://session/{KEY}"))));
        cfg.paging.as_mut().unwrap().include_note = true;
        assert_eq!(details(&cfg).0, "Review the build");
        for note in ["\nprivate", ":::details\nprivate", "  \rprivate"] {
            assert_eq!(plan(&cfg, &b, &dir, KEY, Some(note)).unwrap().message, GENERIC);
        }
        cfg.routing.groups.push(config::RoutingGroupCfg {
            boundary: true, members: vec![config::GroupMemberCfg { account: "atlas".into(), ..Default::default() }], ..Default::default()
        });
        assert_eq!(details(&cfg), (GENERIC.into(), None));
    }

    #[test]
    fn replies_snoozes_and_revocation_stop_repeats_but_agent_activity_doesnt() {
        let dir = scratch("page-cancel");
        let mut cfg = settings(KEY);
        let mut b = board(Session { last_prompt_at: 10, ..session(KEY) });
        let page = plan(&cfg, &b, &dir, KEY, None).unwrap();
        b.lanes[0].sessions[0].last_activity = 80;
        assert!(!page.stop(&cfg, &b));
        // A scheduled prompt can advance this too. Only a reply from a window or phone counts.
        assert!(!page.stop(&cfg, &board(Session { last_prompt_at: 11, ..session(KEY) })));
        assert!(page.stop(&cfg, &board(Session { snoozed_until: Some(100), ..session(KEY) })));
        assert!(page.stop(&settings("other"), &b));
        cfg.paging.as_mut().unwrap().enabled = false;
        assert!(page.stop(&cfg, &b));
    }

    #[test]
    fn a_queued_reply_from_the_phone_stops_only_the_page_it_answers() {
        use crate::actions::From;
        let queued = crate::send::Sent { queued: Some("q1".into()), ..crate::send::sent("Queued.".into()) };
        let w = listen(KEY);
        replied(&From::Phone, "claude:atlas:birch", Some(&queued));
        replied(&From::Device, KEY, Some(&queued));
        replied(&From::Command(None), KEY, Some(&queued));
        replied(&From::Here, KEY, Some(&crate::send::opened("Ready to paste.".into())));
        assert!(!w.answered.load(Ordering::Relaxed));
        replied(&From::Phone, KEY, Some(&queued));
        assert!(w.answered.load(Ordering::Relaxed));
        let next = listen(KEY);
        assert!(!next.answered.load(Ordering::Relaxed));
        replied(&From::Here, KEY, None);
        assert!(next.answered.load(Ordering::Relaxed));
    }

    #[test]
    fn cooldown_is_shared_and_a_corrupt_record_fails_closed() {
        let dir = scratch("page-rate");
        reserve(&dir, 1000).unwrap();
        assert!(reserve(&dir, 300999).is_err());
        reserve(&dir, 301000).unwrap();
        store::write(&dir.join("last-page.json"), "oops").unwrap();
        assert!(reserve(&dir, 700000).is_err());
    }

    #[test]
    fn only_valid_keys_and_one_active_device_are_saved() {
        assert!(Destination::new("short", USER, "phone").is_err());
        for bad in ["", "a,b", "phone:tablet", "phone\""] {
            assert!(Destination::new(TOKEN, USER, bad).is_err());
        }
        stand_in::set(Some(Box::new(|program, args, input, _| {
            assert!(!args.join(" ").contains(TOKEN));
            if program == http::curl() {
                assert!(input.unwrap().contains("/1/users/validate.json"));
                return Ok("{\"status\":1,\"devices\":[\"phone\"]}\n200".into());
            }
            assert_eq!(program, "secret-tool");
            let item = format!("{TOKEN}:{USER}:phone");
            match args[0] {
                "store" => { assert_eq!(input.unwrap().trim(), item); Ok(String::new()) }
                "lookup" => Ok(item),
                _ => panic!(),
            }
        })));
        os::as_if(os::Os::Linux, || {
            assert!(setup(TOKEN, USER, "missing").is_err());
            setup(TOKEN, USER, "phone").unwrap();
            assert_eq!(Destination::read().unwrap().device, "phone");
        });
        stand_in::set(None);
    }

    #[test]
    fn emergency_pages_use_receipts_and_keep_keys_out_of_arguments_and_errors() {
        let dir = scratch("page-send");
        let page = plan(&settings(KEY), &board(session(KEY)), &dir, KEY, Some("private")).unwrap();
        let d = Destination::new(TOKEN, USER, "phone").unwrap();
        stand_in::set(Some(Box::new(|program, args, input, _| {
            assert_eq!(program, http::curl());
            assert!(!args.join(" ").contains(TOKEN));
            let input = input.unwrap();
            assert!(input.contains("https://api.pushover.net/1/messages.json"));
            let data = input.lines().find_map(|s| s.strip_prefix("data-binary = ")).unwrap();
            let body: Value = serde_json::from_str(&serde_json::from_str::<String>(data).unwrap()).unwrap();
            assert_eq!(body, json!({"title":"Codealong","message":GENERIC,"token":TOKEN,"user":USER,"device":"phone","priority":2,"retry":30,"expire":300}));
            Ok("{\"status\":1,\"receipt\":\"abc123\"}\n200".into())
        })));
        assert_eq!(d.send(&page).unwrap(), "abc123");
        for response in ["{\"status\":1}\n200", "{\"status\":0}\n200", "no\n500", "error"] {
            stand_in::set(Some(Box::new(move |_, _, _, _| {
                if response == "error" { bail!("{TOKEN}"); }
                Ok(response.to_string())
            })));
            let error = d.send(&page).unwrap_err();
            assert!(!format!("{error:#}").contains(TOKEN));
        }
        stand_in::set(None);
    }
}
