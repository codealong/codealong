//! An agent paging its user, only from this machine's own socket. It's the caller's session
//! that needs attention, so it goes to the top of what waits on its user in Codealong too, however
//! the page itself goes (`Through::page`). No destination, session key or credentials come from the request.
//! Pushover handles repeats and acknowledgment, including when the machine sleeps. Bark
//! rings on the phone itself for up to 30 seconds from a single push.
//! https://github.com/Finb/bark-server/blob/master/docs/API_V2.md
//! https://pushover.net/api and https://pushover.net/api/receipts
//!
//! The same service carries the ordinary notifications Codealong sends by itself (`notify`, for
//! asknotify.rs): one push at the volume and through the Focus your phone gives any app.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::{self, Config, PagingCfg, PagingProvider};
use crate::model::{Board, Lane, PageWent, Raised, RaisedAs, Session, ELSEWHERE};
use crate::{boundary, engine, http, os, schedules, store, throttle, util};

const PUSHOVER: &str = "Codealong Pushover";
const PUSHOVER_SETUP: &str = "Run `codealong config pushover --device <name>` in your own terminal to set up Pushover.";
const BARK: &str = "Codealong Bark";
const BARK_SETUP: &str = "Run `codealong config bark` in your own terminal to set up Bark.";
/// Codealong's icon, which Bark's app fetches and shows on a notification in place of its own. It's
/// kept there for good by its address, so a changed picture needs a new address. Bark hands iOS the
/// file as it is, for a picture about 40 points wide: 192 pixels is enough on any iPhone.
const ICON: &str = "https://www.codealong.com/icon-192.png";
const EXPIRE: i64 = 300;
const GENERIC: &str = "An agent needs your attention.";

struct Pushover {
    token: String,
    user: String,
    device: String,
}

impl Pushover {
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
        let item = os::secrets::read(PUSHOVER).context(PUSHOVER_SETUP)?;
        let (token, rest) = item.split_once(':').context(PUSHOVER_SETUP)?;
        let (user, device) = rest.split_once(':').context(PUSHOVER_SETUP)?;
        Self::new(token, user, device)
    }

    fn address(&self) -> Value {
        json!({"token": self.token, "user": self.user, "device": self.device})
    }

    fn notify(&self, n: &Notification) -> Result<()> {
        let mut body = self.address();
        body["title"] = json!(n.title);
        body["message"] = json!(n.body);
        if let Some(url) = &n.link {
            body["url"] = json!(url);
        }
        post("messages", &body).context("Couldn't confirm delivery to Pushover.").map(|_| ())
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
            body["url_title"] = json!(if url == QUEUE { "Open queue" } else { "Open session" });
        }
        let reply = post("messages", &body).context("Couldn't confirm delivery to Pushover. The page may already be on its way.")?;
        reply.receipt.filter(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_alphanumeric()))
            .context("Pushover accepted the page but didn't return a usable receipt. Acknowledge it on the phone to stop repeats.")
    }
}

/// Checks and saves a destination without paging it. Never return either key, even on failure.
pub fn setup_pushover(token: &str, user: &str, device: &str) -> Result<()> {
    let d = Pushover::new(token.trim(), user.trim(), device.trim())?;
    d.validate()?;
    let item = format!("{}:{}:{}", d.token, d.user, d.device);
    save(PUSHOVER, &item)
}

fn save(service: &str, item: &str) -> Result<()> {
    ensure!(os::secrets::save(service, item).is_ok() && os::secrets::read(service).as_deref() == Some(item),
        "Couldn't save the {service} settings in the OS secret store.");
    Ok(())
}

struct Bark {
    server: String,
    key: String,
}

impl Bark {
    // Keep the server and key in one secret. A settings change must never redirect a stored
    // key to a different server. Only store characters safe inside the keychain's quotes.
    fn new(server: &str, key: &str) -> Result<Self> {
        const BAD_SERVER: &str = "Give Bark's HTTPS server address only, without a key, path or credentials.";
        let host = server.strip_prefix("https://").context(BAD_SERVER)?;
        let host = host.strip_suffix('/').unwrap_or(host);
        ensure!(!host.is_empty() && host.bytes().all(|c| c.is_ascii_alphanumeric() || b".-:[]".contains(&c)), BAD_SERVER);
        let url = url::Url::parse(server).ok().context(BAD_SERVER)?;
        ensure!(url.has_host() && url.port() != Some(0), BAD_SERVER);
        ensure!((1..=256).contains(&key.len()) && key.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)),
            "Paste one Bark device key using letters, digits, underscores or hyphens. Leave out the server address.");
        Ok(Self { server: url.origin().ascii_serialization(), key: key.into() })
    }

    fn read() -> Result<Self> {
        let item = os::secrets::read(BARK).context(BARK_SETUP)?;
        let (key, server) = item.split_once(':').context(BARK_SETUP)?;
        Self::new(server, key)
    }

    // No `ICON`: Bark holds an alert back while it fetches one, for 10 seconds when nothing answers
    // and about 30, all iOS gives it, in Game Mode (https://github.com/Finb/Bark/issues/336). A Bark
    // from before 2026 lost the critical sound too when that time ran out.
    fn send(&self, page: &Page) -> Result<()> {
        let mut body = json!({
            "device_key": self.key, "title": "Codealong", "body": page.message,
            "level": "critical", "sound": "alarm", "call": "1",
        });
        if let Some(url) = &page.link {
            body["url"] = json!(url);
        }
        self.push(&body)
    }

    fn notify(&self, n: &Notification) -> Result<()> {
        let mut body = json!({
            "device_key": self.key, "title": n.title, "body": n.body, "level": "active", "group": "Codealong", "icon": ICON,
        });
        if let Some(url) = &n.link {
            body["url"] = json!(url);
        }
        self.push(&body)
    }

    fn push(&self, body: &Value) -> Result<()> {
        let url = format!("{}/push", self.server);
        let response = http::call("POST", &url, &[], Some(body), Duration::from_secs(10)).ok()
            .context("Couldn't reach Bark. The push may already be on its way.")?;
        ensure!(response.status == 200, "Bark returned HTTP {}.", response.status);
        ensure!(response.json().and_then(|v| v["code"].as_u64()) == Some(200),
            "Couldn't confirm that Bark accepted the push. Check your server and device key.");
        Ok(())
    }
}

/// Bark's registration check would put the device key in the URL. Keep setup local and
/// send it only in the JSON body of an authorized page.
pub fn setup_bark(server: Option<&str>, key: &str) -> Result<()> {
    let d = Bark::new(server.unwrap_or("https://api.day.app"), key.trim())?;
    save(BARK, &format!("{}:{}", d.key, d.server))
}

enum Destination {
    Pushover(Pushover),
    Bark(Bark),
}

impl Destination {
    fn check(provider: PagingProvider) -> Result<&'static str> {
        match provider {
            PagingProvider::Pushover => {
                ensure!(os::secrets::has(PUSHOVER), PUSHOVER_SETUP);
                Ok("Paging is allowed and Pushover keys are saved. No page sent.")
            }
            PagingProvider::Bark => {
                ensure!(os::secrets::has(BARK), BARK_SETUP);
                Ok("Paging is allowed and a Bark key is saved. This check doesn't verify the key or send a page.")
            }
        }
    }

    fn read(provider: PagingProvider) -> Result<Self> {
        match provider {
            PagingProvider::Pushover => {
                let d = Pushover::read()?;
                d.validate()?;
                Ok(Self::Pushover(d))
            }
            PagingProvider::Bark => Ok(Self::Bark(Bark::read()?)),
        }
    }

    fn notify(&self, n: &Notification) -> Result<()> {
        match self {
            Self::Pushover(d) => d.notify(n),
            Self::Bark(d) => d.notify(n),
        }
    }

    fn send(self, page: Page, engine: &engine::Handle, waiting: Arc<Waiting>) -> Result<String> {
        let what = if page.message == GENERIC { "a generic page" } else { "the page with your note" };
        match self {
            Self::Pushover(d) => {
                let receipt = d.send(&page)?;
                page.watch(engine.clone(), waiting, d.token, receipt);
                Ok(format!("Pushover accepted {what}. Repeats every 30 seconds for up to five minutes unless acknowledged. Don't page again."))
            }
            Self::Bark(d) => {
                d.send(&page)?;
                Ok(format!("Bark accepted {what}. Requested up to 30 seconds of ringing. Don't page again."))
            }
        }
    }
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
    provider: PagingProvider,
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
/// can write as Sender::You too, but never answers here from a window or phone. True when it was
/// yours and went, which takes up a page its session has out (`Handle::page_answered`).
pub(crate) fn replied(from: &crate::actions::From, key: &str, sent: Option<&crate::send::Sent>) -> bool {
    use crate::actions::From;
    if !matches!(from, From::Here | From::Phone) || sent.is_some_and(|s| s.opened) {
        return false;
    }
    for w in WAITING.lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(Weak::upgrade) {
        if w.key == key {
            w.answered.store(true, Ordering::Relaxed);
        }
    }
    true
}

/// A session key or the project its own worktree belongs to. Board::session can fall back to
/// a visiting copy, and a project removed from settings can still be on the board until a rescan.
fn direct(grant: &str, cfg: &Config, lane: &Lane, s: &Session) -> bool {
    let Some(name) = grant.strip_prefix("project:") else { return grant == s.key };
    s.visitor.is_none() && lane.device.is_none() && name != ELSEWHERE && name == lane.project
        && cfg.projects.iter().any(|p| p.name == name)
}

fn active_run(grant: &str, s: &Session, board: &Board) -> bool {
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
    false
}

fn grant_for(cfg: &Config, paging: &PagingCfg, lane: &Lane, s: &Session, board: &Board, dir: &Path) -> Result<String> {
    if let Some(grant) = paging.allow.iter().find(|g| direct(g, cfg, lane, s)) {
        return Ok(grant.clone());
    }
    let mut grants = paging.allow.iter().filter(|g| active_run(g, s, board)).peekable();
    if grants.peek().is_some() {
        let runs = schedules::load_runs_in(dir)?;
        for grant in grants {
            let Some(id) = grant.strip_prefix("schedule:").or_else(|| s.bot.as_ref().map(|b| b.id.as_str())) else { continue };
            let Some(track) = runs.of.get(id) else { continue };
            let Some(start) = &track.confirmed_start else { continue };
            if start == &s.key || (grant.starts_with("bot:") && track.thread.as_ref() == Some(&s.key)
                && crate::origins::current_checked_at(&dir.join("origins.json"))?.confirmed_copy(start, &s.key)) {
                return Ok(grant.clone());
            }
        }
    }
    bail!("This session isn't allowed to page you. Your user controls [paging] allow in config.toml. Don't change it yourself.");
}

/// Opens Queue in Codealong for iPhone, which lists every session that asks or has paged you.
pub(crate) const QUEUE: &str = "codealong://queue";

/// What a tap on a page or a notification opens in Codealong for iPhone, under `session_link`: the
/// session `named`, or Queue where there's none to name, since a boundary keeps its key
/// (`may_name`) or there are several. Queue's link is the same whichever they are, so it says
/// nothing of them.
pub(crate) fn link(paging: &PagingCfg, named: Option<&str>) -> Option<String> {
    if !paging.session_link {
        return None;
    }
    named.map_or_else(|| Some(QUEUE.to_string()), link_to)
}

/// The bot whose session `s` is, now or before it went on to another.
pub(crate) fn bot_of<'a>(board: &'a Board, s: &Session) -> Option<&'a crate::bots::Item> {
    s.bot.as_ref().and_then(|b| board.bots.iter().find(|i| i.bot.id == b.id))
}

/// Whether a boundary keeps the words of an alert about `s` (its title, a question, a page's note)
/// from the paging service, whatever `include_note` says. A bot's session carries what its earlier
/// ones asked, and works from their notes and conversation, which can have been inside a boundary
/// this one isn't in: what it says goes by all the bot has been, as for any reader outside
/// (`bots::kept_out`).
pub(crate) fn keeps_words(cfg: &Config, board: &Board, s: &Session) -> bool {
    let outside = boundary::Reader { account: String::new(), qualifies: false };
    boundary::group_of(cfg, &s.account).is_some() || bot_of(board, s).is_some_and(|i| crate::bots::kept_out(cfg, &outside, i))
}

/// Whether the link of an alert about `s` may name it: every boundary it's in says so (`[[boundaries]]
/// session_link`), and for a bot's session, every one the bot has been in.
pub(crate) fn may_name(cfg: &Config, board: &Board, s: &Session) -> bool {
    boundary::may_link(cfg, &s.account) && bot_of(board, s).is_none_or(|i| crate::bots::may_link(cfg, i))
}

/// The link that opens a session in Codealong for iPhone, which reads the key verbatim, including
/// its colons. None for a key a path can't hold as it is.
pub(crate) fn link_to(key: &str) -> Option<String> {
    key.bytes().all(|c| c.is_ascii_alphanumeric() || b":._-".contains(&c)).then(|| format!("codealong://session/{key}"))
}

/// An ordinary notification on your phone. Its words go to the service `[paging]` names, so whoever
/// writes it goes by `include_note`, `session_link` and the session's boundary, as a page does.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Notification {
    pub title: String,
    pub body: String,
    pub link: Option<String>,
}

/// Sends `n` through the service `[paging]` names. It rings no longer than any app's and repeats
/// nothing, so neither a page's grant nor its five minutes' rest applies.
pub(crate) fn notify(cfg: &Config, n: &Notification) -> Result<()> {
    let paging = cfg.paging.as_ref().filter(|p| p.enabled).context("[paging] is off in config.toml, and it names the service that reaches your phone. See `codealong config bark --help`.")?;
    Destination::read(paging.provider)?.notify(n)
}

fn plan(cfg: &Config, board: &Board, dir: &Path, key: &str, note: Option<&str>) -> Result<Page> {
    let paging = cfg.paging.as_ref().filter(|p| p.enabled).context("Paging is off. See [paging] in config.toml and `codealong config bark --help` or `codealong config pushover --help`.")?;
    let (lane, s) = board.session(key).context("The session asking to page isn't on this machine's board.")?;
    ensure!(lane.device.is_none() && s.live && !s.archived && s.snoozed_until.is_none(), "Only a live local session that isn't archived or snoozed can page.");
    let grant = grant_for(cfg, paging, lane, s, board, dir)?;
    let message = note.filter(|_| paging.include_note && !keeps_words(cfg, board, s)).and_then(|n| n.split(['\r', '\n']).next()).map(|n| util::one_line(n, 240))
        .filter(|n| !n.is_empty()).unwrap_or_else(|| GENERIC.to_string());
    let link = link(paging, Some(key).filter(|_| may_name(cfg, board, s)));
    Ok(Page { provider: paging.provider, key: key.into(), grant, message, link })
}

/// One page per machine per five minutes, even across restarts. Reserve before sending:
/// a timeout doesn't tell us whether the provider accepted it.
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
        if !cfg.paging.as_ref().is_some_and(|p| p.enabled && p.provider == self.provider && p.allow.contains(&self.grant)) {
            return true;
        }
        !board.loading && board.session(&self.key).is_none_or(|(lane, s)| {
            s.archived || s.snoozed_until.is_some()
                || !(direct(&self.grant, cfg, lane, s) || active_run(&self.grant, s, board))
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
    let key = crate::caller::paging_caller(&board, archived.iter().map(|(_, s)| s), pid, &cfg, check)
        .context("Can't identify a live session by its process. Run `codealong session page me` directly from that session.")?;
    let dir = config::support_dir();
    let page = plan(&cfg, &board, &dir, &key, None)?;
    if check {
        return Ok(Report { session: key, said: Destination::check(page.provider)?.into() });
    }
    let through = Through { dir: &dir, cfg: &|| config::current().map(|c| (*c).clone()), ready: &Destination::read, send: &|d: Destination, page, waiting| d.send(page, engine, waiting) };
    let said = through.page(engine, &key, page, note)?;
    Ok(Report { session: key, said })
}

/// What a page that's allowed goes through: the settings as they are at each step, and the paging
/// service, made ready and asked. Tests give stand-ins.
struct Through<'a, D> {
    dir: &'a Path,
    cfg: &'a dyn Fn() -> Result<Config>,
    ready: &'a dyn Fn(PagingProvider) -> Result<D>,
    send: &'a dyn Fn(D, Page, Arc<Waiting>) -> Result<String>,
}

/// Why a page that was allowed wasn't sent, or may not have been.
enum Missed {
    /// Answered, or no longer allowed, while the service was being made ready.
    Off(anyhow::Error),
    /// It didn't ring, or may not have: the session is still at the top, saying so.
    Quiet(PageWent, anyhow::Error),
}

const AHEAD: &str = "This session is at the top of what waits on your user until they take it up.";

impl<D> Through<'_, D> {
    /// Puts the session at the top of what waits on its user, then pages them. It's moved first and
    /// stays there however the page goes: the user allowed it to interrupt them, and a phone that
    /// stays silent is the more reason to say so on their screen. Called off, it's as if it had
    /// never asked. One that didn't ring takes nothing from an earlier one that did and that
    /// they haven't taken up: it's that they were rung for.
    fn page(&self, engine: &engine::Handle, key: &str, page: Page, note: Option<&str>) -> Result<String> {
        let waiting = listen(key);
        let at = util::now_ms();
        let rang = engine.board().session(key).and_then(|(_, s)| s.paged.clone()).filter(|r| r.went == Some(PageWent::Sent));
        let why = note.map(|n| util::one_line(n, crate::tags::NOTE_LONGEST)).filter(|n| !n.is_empty());
        engine.paged(key, Raised { at, kind: RaisedAs::Paged, agent: true, note: why.clone(), ..Default::default() });
        match self.send(engine, key, &page, note, waiting) {
            Ok(said) => {
                engine.page_went(key, at, Some(PageWent::Sent));
                Ok(format!("{said} {AHEAD}"))
            }
            Err(Missed::Off(e)) => {
                engine.page_went(key, at, None);
                Err(e)
            }
            Err(Missed::Quiet(went, e)) => {
                match rang {
                    Some(earlier) => engine.paged(key, Raised { note: why.or(earlier.note.clone()), ..earlier }),
                    None => engine.page_went(key, at, Some(went)),
                }
                bail!("{} {AHEAD}", util::words(e))
            }
        }
    }

    fn send(&self, engine: &engine::Handle, key: &str, page: &Page, note: Option<&str>, waiting: Arc<Waiting>) -> std::result::Result<String, Missed> {
        let unsure = |e| Missed::Quiet(PageWent::Unsure, e);
        let d = (self.ready)(page.provider).map_err(unsure)?;
        // A keychain prompt or validation may have taken time. Apply the current settings and
        // check for a reply before committing to a page.
        let current = (self.cfg)().map_err(unsure)?;
        let board = engine.board();
        if waiting.answered.load(Ordering::Relaxed) || page.stop(&current, &board) {
            return Err(Missed::Off(anyhow::anyhow!("The request is no longer current.")));
        }
        let page = plan(&current, &board, self.dir, key, note).map_err(Missed::Off)?;
        reserve(self.dir, util::now_ms()).map_err(|e| Missed::Quiet(PageWent::Held, e))?;
        (self.send)(d, page, waiting).map_err(unsure)
    }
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
    fn a_project_grant_covers_each_home_session_and_stops_when_it_no_longer_belongs() {
        let dir = scratch("page-project");
        let mut cfg = settings("project:North Wind");
        cfg.projects.push(config::ProjectCfg { name: "North Wind".into(), ..Default::default() });
        let mut b = board(session(KEY));
        let helper = crate::model::Helper { parent: Some(KEY.into()), ..Default::default() };
        let ash = "claude:atlas:ash";
        b.lanes.push(lane("/r-next", vec![Session { helper: Some(helper), ..session(ash) }]));
        for l in &mut b.lanes {
            l.project = "North Wind".into();
        }
        let first = plan(&cfg, &b, &dir, KEY, None).unwrap();
        assert_eq!(first.grant, "project:North Wind");
        assert!(!first.stop(&cfg, &b));
        assert!(plan(&cfg, &b, &dir, ash, None).is_ok());
        b.lanes[1].sessions[0].snoozed_until = Some(42);
        assert!(plan(&cfg, &b, &dir, ash, None).is_err());
        for grant in ["project:", "project:*", "project:North", "project:north wind", "North Wind"] {
            let other = Config { projects: cfg.projects.clone(), ..settings(grant) };
            assert!(plan(&other, &b, &dir, KEY, None).is_err());
            assert!(first.stop(&other, &b));
        }
        let removed = settings("project:North Wind");
        assert!(plan(&removed, &b, &dir, KEY, None).is_err());
        assert!(first.stop(&removed, &b));
        b.lanes[0].sessions[0].visitor = Some("worked here".into());
        assert!(plan(&cfg, &b, &dir, KEY, None).is_err());
        assert!(first.stop(&cfg, &b));
        b.lanes[0].sessions[0].visitor = None;
        b.lanes[0].project = "Atlas".into();
        cfg.projects.push(config::ProjectCfg { name: "Atlas".into(), ..Default::default() });
        assert!(plan(&cfg, &b, &dir, KEY, None).is_err());
        assert!(first.stop(&cfg, &b));
        cfg.paging.as_mut().unwrap().allow.push(KEY.into());
        assert!(plan(&cfg, &b, &dir, KEY, None).is_ok());
    }

    /// Has the session page, with `ready` and `send` for the paging service, and says what the
    /// caller was told and what the session was put ahead with, if it was: nothing here reaches a
    /// real service or a stored key. Each test has a session of its own: a reply stops every page
    /// its session is sending (`replied`), another test's too.
    fn paged(key: &str, grant: &str, dir: &Path, note: Option<&str>, ready: &dyn Fn() -> Result<()>, send: &dyn Fn(&Page) -> Result<String>) -> (Result<String>, Option<Raised>) {
        paged_by(session(key), grant, dir, note, ready, send)
    }

    fn paged_by(s: Session, grant: &str, dir: &Path, note: Option<&str>, ready: &dyn Fn() -> Result<()>, send: &dyn Fn(&Page) -> Result<String>) -> (Result<String>, Option<Raised>) {
        let key = &s.key.clone();
        let (engine, seen) = engine::Handle::for_tests_raises(board(s));
        let cfg = || Ok(settings(grant));
        let through = Through { dir, cfg: &cfg, ready: &|_| ready(), send: &|(), page, _| send(&page) };
        let said = plan(&settings(grant), &engine.board(), dir, key, None).and_then(|page| through.page(&engine, key, page, note));
        // The rest is heard once this is answered.
        engine.seen_at(key);
        let kept = seen.lock().unwrap();
        (said, kept.raises_of(key).first().map(|r| r.raised.clone()))
    }

    #[test]
    fn a_page_puts_its_session_at_the_top_and_says_how_it_went() {
        const ASH: &str = "claude:atlas:ash";
        let ok = || Ok(());
        let dir = scratch("page-ahead");
        let sent = std::cell::RefCell::new(Vec::new());
        let service = |page: &Page| {
            sent.borrow_mut().push(page.message.clone());
            Ok("Accepted.".to_string())
        };
        let (said, kept) = paged(ASH, ASH, &dir, Some("Checkout is\n down"), &ok, &service);
        let kept = kept.expect("it's at the top");
        assert_eq!((kept.kind, kept.agent, kept.went, kept.note.as_deref()), (RaisedAs::Paged, true, Some(PageWent::Sent), Some("Checkout is")));
        assert!(said.unwrap().contains("at the top"));
        // Another within five minutes doesn't ring, and it's at the top all the same.
        let (said, kept) = paged(ASH, ASH, &dir, None, &ok, &service);
        assert_eq!(kept.and_then(|k| k.went), Some(PageWent::Held));
        assert!(said.unwrap_err().to_string().contains("at the top"));
        assert_eq!(sent.borrow().len(), 1);
        // Where the one before it rang and still stands, that's what it says, with the newer why.
        let rang = Raised { at: 5, kind: RaisedAs::Paged, went: Some(PageWent::Sent), agent: true, note: Some("Checkout is".into()), ..Default::default() };
        let (_, kept) = paged_by(Session { paged: Some(rang.clone()), ..session(ASH) }, ASH, &dir, Some("Still down"), &ok, &service);
        assert_eq!(kept, Some(Raised { note: Some("Still down".into()), ..rang }));
        // So is one the service turned down, or whose keys don't read.
        let dir = scratch("page-ahead-down");
        let (said, kept) = paged(ASH, ASH, &dir, None, &ok, &|_| bail!("Couldn't reach it."));
        assert_eq!(kept.and_then(|k| k.went), Some(PageWent::Unsure));
        assert!(said.unwrap_err().to_string().starts_with("Couldn't reach it."));
        let (_, kept) = paged(ASH, ASH, &scratch("page-ahead-keys"), None, &|| bail!("No keys."), &service);
        assert_eq!(kept.and_then(|k| k.went), Some(PageWent::Unsure));
        assert_eq!(sent.borrow().len(), 1);
    }

    #[test]
    fn a_page_that_isnt_allowed_or_was_answered_moves_nothing() {
        const FIR: &str = "claude:atlas:fir";
        let never = |_: &Page| -> Result<String> { panic!("nothing is sent") };
        let (said, kept) = paged(FIR, "claude:atlas:elm", &scratch("page-refused"), None, &|| Ok(()), &never);
        assert!(said.is_err() && kept.is_none());
        // Answered while the service was being made ready.
        let answered = || {
            replied(&crate::actions::From::Here, FIR, None);
            Ok(())
        };
        let (said, kept) = paged(FIR, FIR, &scratch("page-answered"), None, &answered, &never);
        assert!(said.unwrap_err().to_string().contains("no longer current") && kept.is_none());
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
    fn bot_grant_follows_only_confirmed_resumes_that_took_over() {
        use crate::origins::{Entry, MovePhase, Store};
        use schedules::{Runs, Track};
        let dir = scratch("page-resume");
        let middle = "claude:atlas:birch";
        let current = "claude:atlas:ash";
        let caller = board(Session {
            bot: Some(SessionBot { id: "night".into(), slug: "nightly".into(), current: true, ..SessionBot::default() }),
            ..session(current)
        });
        let track = |start: Option<&str>, thread: &str| {
            let t = Track { confirmed_start: start.map(String::from), thread: Some(thread.into()), ..Track::default() };
            let runs = Runs { of: [("night".into(), t)].into(), ..Runs::default() };
            store::save(&dir.join("schedule-runs.json"), &runs).unwrap();
        };
        let allowed = |origins: &Store| {
            store::save(&dir.join("origins.json"), origins).unwrap();
            plan(&settings("bot:nightly"), &caller, &dir, current, None).is_ok()
        };
        let copies = |middle: &str| {
            let mut origins = Store::default();
            for (from, to, at) in [(KEY, middle, 1), (middle, current, 2)] {
                origins.sessions.insert(to.into(), Entry { from: from.into(), how: crate::model::OriginHow::Fork, at, helper: false, report: false, known: true });
                origins.record_move_with(from, to, at, None, Some(false));
            }
            origins
        };
        let mut origins = copies(middle);
        track(None, current);
        assert!(!allowed(&origins));
        track(Some(KEY), middle);
        assert!(!allowed(&origins));
        track(Some(KEY), current);
        assert!(allowed(&origins));
        assert!(plan(&settings(KEY), &caller, &dir, current, None).is_err());
        assert!(!allowed(&copies("claude:other:birch")));
        origins.sessions.get_mut(middle).unwrap().known = false;
        assert!(!allowed(&origins));
        origins.sessions.get_mut(middle).unwrap().known = true;
        origins.chains[0].legs[1].escalates = Some(true);
        assert!(!allowed(&origins));
        origins.chains[0].legs[1].escalates = Some(false);
        origins.chains[0].legs[1].phase = MovePhase::Launching;
        assert!(!allowed(&origins));
        origins.chains.clear();
        assert!(!allowed(&origins));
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
        cfg.boundaries.push(config::BoundaryCfg {
            name: "work".into(),
            accounts: vec!["atlas".into()],
            ..Default::default()
        });
        // Queue, which names no session.
        assert_eq!(details(&cfg), (GENERIC.into(), Some("codealong://queue".into())));
        // Its own link once its boundary lets it, and still not the note.
        cfg.boundaries[0].session_link = true;
        assert_eq!(details(&cfg), (GENERIC.into(), Some(format!("codealong://session/{KEY}"))));
        cfg.paging.as_mut().unwrap().session_link = false;
        assert_eq!(details(&cfg), (GENERIC.into(), None));
    }

    /// A bot's page links to its session only where every boundary the bot has been in lets it.
    #[test]
    fn a_bots_page_names_its_session_only_where_every_boundary_it_has_been_in_says_so() {
        let dir = scratch("page-bot-link");
        let mut cfg = settings(KEY);
        cfg.paging.as_mut().unwrap().session_link = true;
        for (name, account) in [("work", "kestrel"), ("client", "wren")] {
            cfg.boundaries.push(config::BoundaryCfg { name: name.into(), accounts: vec![account.into()], ..Default::default() });
        }
        let mut b = board(Session { account: "atlas".into(), bot: Some(SessionBot { id: "b-1".into(), current: true, ..SessionBot::default() }), ..session(KEY) });
        let past = |key: &str| schedules::PastSession { key: key.into(), ..Default::default() };
        b.bots = vec![crate::bots::Item { bot: crate::bots::Bot { id: "b-1".into(), ..Default::default() }, past: vec![past("claude:kestrel:elm"), past("claude:wren:fir")], ..Default::default() }];
        let own = format!("codealong://session/{KEY}");
        for (work, client, expected) in [(false, false, "codealong://queue"), (true, false, "codealong://queue"), (false, true, "codealong://queue"), (true, true, own.as_str())] {
            (cfg.boundaries[0].session_link, cfg.boundaries[1].session_link) = (work, client);
            assert_eq!(plan(&cfg, &b, &dir, KEY, None).unwrap().link.as_deref(), Some(expected), "{work} {client}");
        }
        // One that starts in a boundary has been in it, whichever session it's on.
        b.bots[0].past.clear();
        b.bots[0].bot.account = "wren".into();
        cfg.boundaries[1].session_link = false;
        assert_eq!(plan(&cfg, &b, &dir, KEY, None).unwrap().link.as_deref(), Some("codealong://queue"));
    }

    /// A bot's page from outside every boundary keeps its note in once the bot has been in one, as
    /// its questions are kept (asknotify.rs): the service gets the generic words, and Codealong the
    /// note.
    #[test]
    fn a_bots_page_keeps_its_note_from_the_service_once_the_bot_has_been_in_a_boundary() {
        const YEW: &str = "claude:atlas:yew";
        let mut cfg = settings(YEW);
        cfg.paging.as_mut().unwrap().include_note = true;
        cfg.boundaries.push(config::BoundaryCfg { name: "work".into(), accounts: vec!["kestrel".into()], session_link: true, ..Default::default() });
        // What the service is sent, and the note on the session here.
        let paged = |run: &str, starts: &str, before: &[&str], current: bool| {
            let mut b = board(Session { account: "atlas".into(), bot: Some(SessionBot { id: "b-1".into(), current, ..SessionBot::default() }), ..session(YEW) });
            let past = before.iter().map(|k| schedules::PastSession { key: k.to_string(), ..Default::default() }).collect();
            b.bots = vec![crate::bots::Item { bot: crate::bots::Bot { id: "b-1".into(), account: starts.into(), ..Default::default() }, past, ..Default::default() }];
            let (engine, seen) = engine::Handle::for_tests_raises(b.clone());
            let dir = scratch(run);
            let sent = std::cell::RefCell::new(Vec::new());
            let send = |(): (), page: Page, _: Arc<Waiting>| {
                sent.borrow_mut().push(page.message);
                Ok("Accepted.".to_string())
            };
            let through = Through { dir: &dir, cfg: &|| Ok(cfg.clone()), ready: &|_| Ok(()), send: &send };
            through.page(&engine, YEW, plan(&cfg, &b, &dir, YEW, None).unwrap(), Some("Clear the disk?")).unwrap();
            engine.seen_at(YEW);
            let here = seen.lock().unwrap().raises_of(YEW).first().and_then(|r| r.raised.note.clone());
            assert_eq!(here.as_deref(), Some("Clear the disk?"), "{run}");
            sent.take()
        };
        assert_eq!(paged("page-note-never", "", &["claude:atlas:elm"], true), ["Clear the disk?"]);
        assert_eq!(paged("page-note-ran", "", &["claude:atlas:elm", "claude:kestrel:fir"], true), [GENERIC]);
        assert_eq!(paged("page-note-starts", "kestrel", &[], true), [GENERIC]);
        // One the bot has since gone on from, allowed by its own key.
        assert_eq!(paged("page-note-earlier", "", &["claude:kestrel:fir"], false), [GENERIC]);
    }

    /// All either service is sent of a session in a boundary, with everything `[paging]` can share
    /// on: that an agent needs you, and the way to Queue.
    #[test]
    fn a_page_from_inside_a_boundary_opens_queue_and_sends_nothing_of_its_session() {
        let dir = scratch("page-queue");
        let mut cfg = settings(KEY);
        cfg.boundaries.push(config::BoundaryCfg { name: "work".into(), accounts: vec!["atlas".into()], ..Default::default() });
        let p = cfg.paging.as_mut().unwrap();
        (p.include_note, p.session_link) = (true, true);
        let b = board(Session { account: "atlas".into(), title: "Fix the login".into(), ..session(KEY) });
        let page = plan(&cfg, &b, &dir, KEY, Some("Check the build")).unwrap();
        let expect = |body: Value, reply: &'static str| {
            stand_in::set(Some(Box::new(move |_, _, input, _| {
                assert_eq!(request_body(input.unwrap()), body);
                Ok(format!("{reply}\n200"))
            })));
        };
        expect(json!({"title":"Codealong","device_key":TOKEN,"body":GENERIC,"level":"critical","sound":"alarm","call":"1","url":"codealong://queue"}), "{\"code\":200}");
        Bark::new("https://api.day.app", TOKEN).unwrap().send(&page).unwrap();
        expect(json!({"title":"Codealong","message":GENERIC,"token":TOKEN,"user":USER,"device":"phone","priority":2,"retry":30,"expire":300,"url":"codealong://queue","url_title":"Open queue"}), "{\"status\":1,\"receipt\":\"abc123\"}");
        Pushover::new(TOKEN, USER, "phone").unwrap().send(&page).unwrap();
        stand_in::set(None);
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
        assert!(Pushover::new("short", USER, "phone").is_err());
        for bad in ["", "a,b", "phone:tablet", "phone\""] {
            assert!(Pushover::new(TOKEN, USER, bad).is_err());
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
            assert!(setup_pushover(TOKEN, USER, "missing").is_err());
            setup_pushover(TOKEN, USER, "phone").unwrap();
            assert_eq!(Pushover::read().unwrap().device, "phone");
        });
        stand_in::set(None);
    }

    fn request_body(input: &str) -> Value {
        let data = input.lines().find_map(|s| s.strip_prefix("data-binary = ")).unwrap();
        serde_json::from_str(&serde_json::from_str::<String>(data).unwrap()).unwrap()
    }

    #[test]
    fn bark_setup_keeps_one_https_origin_and_key_together_and_checks_locally() {
        for invalid in ["", "http://bark.example.com", "https://user@host", "https://host/key", "https://host?x=1", "https://host/#x", "https://host\n", "https://host:0", "https://{one,two}.example.com"] {
            assert!(Bark::new(invalid, TOKEN).is_err());
        }
        for invalid in ["", "two,keys", "key:other", "https://api.day.app/key", "key\nnext", "key\""] {
            assert!(Bark::new("https://api.day.app", invalid).is_err());
        }
        for (server, expected) in [(None, "https://api.day.app"), (Some("https://bark.example.com:8443/"), "https://bark.example.com:8443")] {
            let mut saved = String::new();
            stand_in::set(Some(Box::new(move |program, args, input, _| {
                assert_eq!(program, "secret-tool");
                assert!(!args.join(" ").contains(TOKEN));
                assert!(args.contains(&BARK));
                match args[0] {
                    "store" => { saved = input.unwrap().trim().to_string(); Ok(String::new()) }
                    "lookup" => Ok(saved.clone()),
                    _ => panic!(),
                }
            })));
            os::as_if(os::Os::Linux, || {
                setup_bark(server, TOKEN).unwrap();
                let check = Destination::check(PagingProvider::Bark).unwrap();
                assert!(check.contains("Bark") && !check.contains(TOKEN));
                let Destination::Bark(d) = Destination::read(PagingProvider::Bark).unwrap() else { panic!() };
                assert_eq!((d.server.as_str(), d.key.as_str()), (expected, TOKEN));
            });
            stand_in::set(None);
        }
    }

    #[test]
    fn bark_uses_one_critical_push_with_only_the_allowed_details() {
        let dir = scratch("page-bark");
        let mut cfg = settings(KEY);
        let b = board(session(KEY));
        let pushover = plan(&cfg, &b, &dir, KEY, None).unwrap();
        assert_eq!(pushover.provider, PagingProvider::Pushover);
        cfg.paging.as_mut().unwrap().provider = PagingProvider::Bark;
        assert!(pushover.stop(&cfg, &b));
        for details in [false, true] {
            let p = cfg.paging.as_mut().unwrap();
            p.include_note = details;
            p.session_link = details;
            let page = plan(&cfg, &b, &dir, KEY, Some("Check the build\nprivate")).unwrap();
            assert_eq!(page.provider, PagingProvider::Bark);
            let server = if details { "https://bark.example.com:8443" } else { "https://api.day.app" };
            let mut calls = 0;
            stand_in::set(Some(Box::new(move |program, args, input, _| {
                calls += 1;
                assert_eq!(calls, 1);
                assert_eq!(program, http::curl());
                assert!(!args.join(" ").contains(TOKEN));
                let input = input.unwrap();
                assert_eq!(input.lines().next().unwrap(), format!("url = \"{server}/push\""));
                assert!(input.contains("request = \"POST\""));
                // No icon, which could hold the page back.
                let mut expected = json!({"title":"Codealong","device_key":TOKEN,"body":GENERIC,"level":"critical","sound":"alarm","call":"1"});
                if details {
                    expected["body"] = json!("Check the build");
                    expected["url"] = json!(format!("codealong://session/{KEY}"));
                }
                assert_eq!(request_body(input), expected);
                Ok("{\"code\":200,\"message\":\"success\"}\n200".into())
            })));
            let d = Destination::Bark(Bark::new(server, TOKEN).unwrap());
            let said = d.send(page, &engine::Handle::over(b.clone()), listen(KEY)).unwrap();
            assert!(said.contains("Bark") && !said.contains("acknowledged") && !said.contains(TOKEN));
            stand_in::set(None);
        }
    }

    /// An ordinary notification: neither service is asked to ring on, repeat or go past a Focus.
    #[test]
    fn a_notification_is_one_quiet_push_through_the_service_paging_names() {
        let n = Notification { title: "Fix the login".into(), body: "Shall I land it?".into(), link: link_to(KEY) };
        let link = format!("codealong://session/{KEY}");
        let sent = |provider, item: String, url: &'static str, reply: &'static str, expected: Value| {
            stand_in::set(Some(Box::new(move |program, args, input, _| {
                assert!(!args.join(" ").contains(TOKEN));
                if program == "secret-tool" {
                    return Ok(item.clone());
                }
                let input = input.unwrap();
                if input.contains("/1/users/validate.json") {
                    return Ok("{\"status\":1,\"devices\":[\"phone\"]}\n200".into());
                }
                assert!(input.contains(url), "{input}");
                assert_eq!(request_body(input), expected);
                Ok(format!("{reply}\n200"))
            })));
            let mut cfg = settings(KEY);
            cfg.paging.as_mut().unwrap().provider = provider;
            os::as_if(os::Os::Linux, || notify(&cfg, &n).unwrap());
            cfg.paging.as_mut().unwrap().enabled = false;
            assert!(notify(&cfg, &n).is_err(), "off with [paging]");
            stand_in::set(None);
        };
        sent(PagingProvider::Bark, format!("{TOKEN}:https://api.day.app"), "https://api.day.app/push", "{\"code\":200}",
            json!({"title": "Fix the login", "body": "Shall I land it?", "device_key": TOKEN, "level": "active", "group": "Codealong", "icon": "https://www.codealong.com/icon-192.png", "url": link}));
        sent(PagingProvider::Pushover, format!("{TOKEN}:{USER}:phone"), "https://api.pushover.net/1/messages.json", "{\"status\":1}",
            json!({"title": "Fix the login", "message": "Shall I land it?", "token": TOKEN, "user": USER, "device": "phone", "url": link}));
    }

    #[test]
    fn bark_fails_closed_without_exposing_a_key_or_falling_back() {
        let dir = scratch("page-bark-errors");
        let page = plan(&settings(KEY), &board(session(KEY)), &dir, KEY, None).unwrap();
        let d = Bark::new("https://api.day.app", TOKEN).unwrap();
        for response in ["{\"code\":400}\n200", "{\"code\":200}\n500", "{}\n200", "bad\n200", "error"] {
            stand_in::set(Some(Box::new(move |_, _, _, _| {
                if response == "error" { bail!("{TOKEN}"); }
                Ok(response.to_string())
            })));
            assert!(!format!("{:#}", d.send(&page).unwrap_err()).contains(TOKEN));
        }
        stand_in::set(Some(Box::new(|program, args, _, _| {
            assert_eq!(program, "secret-tool");
            assert!(args.contains(&BARK));
            Ok(String::new())
        })));
        os::as_if(os::Os::Linux, || {
            assert!(Destination::check(PagingProvider::Bark).is_err());
            assert!(Destination::read(PagingProvider::Bark).is_err());
        });
        stand_in::set(None);
    }

    #[test]
    fn emergency_pages_use_receipts_and_keep_keys_out_of_arguments_and_errors() {
        let dir = scratch("page-send");
        let page = plan(&settings(KEY), &board(session(KEY)), &dir, KEY, Some("private")).unwrap();
        let d = Pushover::new(TOKEN, USER, "phone").unwrap();
        stand_in::set(Some(Box::new(|program, args, input, _| {
            assert_eq!(program, http::curl());
            assert!(!args.join(" ").contains(TOKEN));
            let input = input.unwrap();
            assert!(input.contains("https://api.pushover.net/1/messages.json"));
            let body = request_body(input);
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
