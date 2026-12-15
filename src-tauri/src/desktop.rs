//! Desktop pins: a session, worktree, todo, PR or bot pinned from its right-click menu to a card of
//! its own that floats over every other window, on every Space and over full-screen apps, as the
//! floating bar does (DesktopPin.tsx draws it). You drag a card where you want it, a click opens
//! what it shows, and its own right-click menu takes it off the desktop. A bot's card is its face
//! alone, with a bubble over it while it asks you something (DesktopBot.tsx), and it follows the
//! bot across its sessions.
//!
//! A thing can also be dragged onto the desktop: a session off the bar's pills (floating or in the
//! notch), a row out of a list in the main window, a bot's face out of the bots' band, a result out
//! of the quick panel. Its card is pinned as the drag leaves its window and follows the pointer
//! until the button comes up (`drag_out`); let go back over that window, the drag pinned nothing.
//!
//! Each card is its own window, made the way the bar is (panel.rs): a non-activating panel, so a
//! click in one leaves the app you're in active and never takes the keyboard. It gets what it
//! shows cut from the board, and only when that changed, as the bar gets its feed. A session or a
//! worktree on another of your Macs is cut from that Mac's worktrees beside the board (shown.rs),
//! faded while the Mac is away, as it was when last seen. What's pinned and where each card was
//! left are kept in `desktop.json` next to the config.

use std::collections::HashMap;
use std::sync::Mutex;

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Window, WindowEvent};

use crate::config::{support_dir, Theme};
use crate::geometry::{clamp, place, screen_for, screen_holding, Rect, EDGE, TOP_GAP};
use crate::model::{Board, Lane, PrItem};
use crate::shown::Shown;
use crate::panel;
use crate::todos::{Label, Todo};

/// Cards' windows are `desktop-1`, `desktop-2`… in the order they were made since launch.
pub const PREFIX: &str = "desktop-";
/// A card's window before its page has measured it: the card and room for its shadow.
const START: (f64, f64) = (304.0, 80.0);
/// A card's panel, as the floating bar's: it never has the keyboard and says it's key, so its
/// page gets hover and tooltips; it stays where it's put; and Mission Control leaves it in place.
const PANEL: panel::Config = panel::Config { keys: panel::Keys::WhenAsked, level: panel::Level::Card, spaces: panel::Spaces::Stationary, unconstrained: true, tooltips: true, steps: panel::Steps::Two };
/// Where the pointer holds a card it drags off the bar, from the window's top left: on the card's
/// first line, a little in from its left edge.
const GRAB: (f64, f64) = (36.0, 26.0);

/// What a card shows.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "DesktopKind"))]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Session,
    Worktree,
    Todo,
    Pr,
    Bot,
}

/// A thing pinned to the desktop: a session's key, a worktree's lane id, a todo's id, a PR's key
/// (`owner/name#number`), or a bot's id.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "DesktopPinned"))]
pub struct Pinned {
    #[serde(rename = "ref")]
    pub kind: Kind,
    pub key: String,
}

/// A card as `desktop.json` keeps it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Pin {
    #[serde(flatten)]
    what: Pinned,
    /// Its title when last seen, for when the board no longer has it.
    #[serde(default)]
    title: Option<String>,
    /// Where it was left.
    #[serde(default)]
    frame: Option<Rect>,
    /// The point of its window that stays where it is as the page changes size (`fit`), from the
    /// window's top left, y down: a bot's face, with its bubble over it or not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    keep: Option<(f64, f64)>,
}

#[derive(Default, Serialize, Deserialize, Debug, PartialEq)]
struct Saved {
    #[serde(default)]
    pins: Vec<Pin>,
}

impl Saved {
    /// What you pinned is yours: a desktop.json that doesn't read is left as it is, and a notice
    /// says so, rather than read as nothing pinned and saved over (`store::load_whole`).
    fn load() -> Saved {
        crate::store::load_whole(&support_dir().join("desktop.json"), "the cards pinned to the desktop")
    }

    fn save(self) {
        // A failure is a notice (`store::save_whole`); the cards stay up either way.
        panel::save_later(move || {
            let _ = crate::store::save_whole(&support_dir().join("desktop.json"), &self);
        });
    }
}

#[derive(Default)]
struct Desktop {
    inner: Mutex<Inner>,
    drag: Mutex<Drag>,
}

/// A thing being dragged out of a window onto the desktop, while the mouse button is down.
#[derive(Default)]
struct Drag {
    /// Counts drags, so an old one's watch stops.
    n: u64,
    what: Option<Pinned>,
    /// The window it's dragged out of: the bar, the quick panel, a main window.
    home: String,
    /// The card's window once it's there, and whether the drag made it.
    card: Option<(String, bool)>,
    /// The drag is making its card: a thing not pinned before gets one when the pointer first
    /// leaves the window.
    making: bool,
    /// Where a card pinned before was, for a drag that ends back over its window.
    before: Option<Rect>,
    /// The card is put away while the pointer is back over the window the drag came from.
    parked: bool,
    /// The pointer is off the window the drag came from, as that window was last told.
    away: bool,
    /// Where the pointer was last.
    last: Option<(f64, f64)>,
    /// The button came up before the card was made: over its window (true) or off it.
    ended: Option<bool>,
}

/// What the window a drag came from hears when the button comes up (`desktop-drag-end`).
#[derive(Serialize, Clone, Copy, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "DesktopDragEnd"))]
pub(crate) struct DragEnd {
    /// The card stayed on the desktop; false for a drag let go back over its window.
    kept: bool,
}

#[derive(Default)]
struct Inner {
    /// Each card's window and what it shows, in the order they were pinned.
    cards: Vec<(String, Pin)>,
    /// The feed last sent to each card's window, as sent, so an unchanged one isn't sent again.
    sent: HashMap<String, String>,
    /// The windows made into panels and put on screen, with the class each had before, which it
    /// gets back before it's destroyed. Until then, nothing may show one: a window once shown as
    /// a window stays off full-screen Spaces.
    placed: HashMap<String, Option<panel::Original>>,
    /// Numbers the windows.
    made: u64,
    /// A card moved, or what one shows got a new title, since `desktop.json` was written.
    dirty: bool,
}

impl Inner {
    fn save(&mut self) {
        Saved { pins: self.cards.iter().map(|(_, p)| p.clone()).collect() }.save();
        self.dirty = false;
    }

    fn label_of(&self, what: &Pinned) -> Option<String> {
        self.cards.iter().find(|(_, p)| &p.what == what).map(|(l, _)| l.clone())
    }
}

/// What a card's page gets: the thing it shows and the lanes it's in, as the board has them.
#[derive(Serialize, Clone, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "DesktopFeed"))]
#[serde(rename_all = "camelCase")]
pub struct Feed {
    pub pin: Pinned,
    /// Its title now, or when last seen once the board no longer has it.
    pub title: Option<String>,
    /// True until the engine's first full scan has finished: a card not found yet may still be.
    pub loading: bool,
    /// The board's time, for settling changes the windows show ahead of the engine (ahead.ts).
    pub generated_at: i64,
    pub theme: Theme,
    /// Whether keyboard shortcuts show all the time (`[appearance] show_keys`, src/keysShown.ts).
    pub show_keys: bool,
    /// The terminal app's name, for menu items such as "Show in Ghostty".
    pub terminal: String,
    /// Your editor and the others installed, as the board has them, for the Open in menus.
    pub editor: String,
    pub editor_id: String,
    pub editors: Vec<crate::config::Profile>,
    /// The worktree's own lane; the session's; the todo's linked worktrees and its sessions'; the
    /// worktrees that hold the PR and its sessions'. A worktree keeps all its sessions, the
    /// others only the ones the card shows.
    pub lanes: Vec<Lane>,
    /// The PR, for a PR's card; for a worktree's or a session's, its worktree's PR when the board
    /// lists it, which a click on its chip shows in Codealong (`listed_pr`).
    pub prs: Vec<PrItem>,
    /// The todo, for a todo's card.
    pub todos: Vec<Todo>,
    /// The todo's labels.
    pub labels: Vec<Label>,
    /// The bot, for a bot's card: its face, its session and its open questions to you. Its
    /// session's lane, and those of its helpers, cut down to them, are in `lanes`.
    pub bots: Vec<codealong_engine::bots::Item>,
    /// The point of the card's window its page keeps in place (`Pin::keep`), from the window's
    /// top left: a bot's face, which its page goes by until it has measured itself, so a card put
    /// back with its bubble up turns the bubble the way it was.
    pub keep: Option<(f64, f64)>,
}

/// The lane a session is listed under as its own, on whichever Mac it's on, cut down to that
/// session.
fn session_lane(shown: Shown, key: &str) -> Option<Lane> {
    let lane = shown.lanes().find(|l| l.sessions.iter().any(|s| s.key == key && s.visitor.is_none()))?;
    let mut lane = lane.clone();
    lane.sessions.retain(|s| s.key == key && s.visitor.is_none());
    Some(lane)
}

/// The keys a bot's session and its helpers report to: its session, the one it keeps going, and
/// its stand-in's (`bot:<id>`), which a helper reports to while the bot has no session.
fn bot_heads(bot: &codealong_engine::bots::Item) -> Vec<String> {
    let mut heads = vec![format!("bot:{}", bot.bot.id)];
    heads.extend(bot.session.iter().chain(bot.kept.iter()).cloned());
    heads
}

/// A bot's session and the sessions that work for it, where they're listed as their own, each
/// lane cut down to them: its helpers, theirs, and the sessions you put under it. Its face says
/// the most urgent of where they stand, as its face on the bots' band does (bots.ts `botBadge`).
fn bot_lanes(shown: Shown, bot: &codealong_engine::bots::Item) -> Vec<Lane> {
    let heads = bot_heads(bot);
    let own = |s: &crate::model::Session| s.visitor.is_none() && !s.archived;
    let parents: HashMap<&str, Option<&str>> = shown.lanes().flat_map(|l| l.sessions.iter()).filter(|s| own(s)).map(|s| (s.key.as_str(), s.helper.as_ref().and_then(|h| h.parent.as_deref()))).collect();
    // Whether a session is the bot's, or works for it, however far up its helpers go.
    let works_for = |key: &str| {
        let mut at = Some(key);
        for _ in 0..parents.len() + 1 {
            let Some(k) = at else { return false };
            if heads.iter().any(|h| h == k) || bot.attached.iter().any(|a| a == k) {
                return true;
            }
            at = parents.get(k).copied().flatten();
        }
        false
    };
    let mut lanes = Vec::new();
    for lane in shown.lanes() {
        if !lane.sessions.iter().any(|s| own(s) && works_for(&s.key)) {
            continue;
        }
        let mut lane = lane.clone();
        lane.sessions.retain(|s| own(s) && works_for(&s.key));
        lanes.push(lane);
    }
    lanes
}

/// The board's PR a worktree has, when the board lists it. A click on its chip on a card shows
/// it in the main window, which has a panel only for those; the card opens any other on GitHub
/// (DesktopPin.tsx `showPr`).
fn listed_pr(board: &Board, lane: &Lane) -> Option<PrItem> {
    let pr = lane.pr.as_ref()?;
    board.prs.iter().find(|p| p.url == pr.url).cloned()
}

/// What a card shows, cut from the board, or for a session or a worktree on another Mac from that
/// Mac's worktrees beside it. Todos and PRs are this Mac's.
pub fn feed(shown: Shown, pin: &Pinned, last_title: Option<&str>) -> Feed {
    let board = shown.board;
    let mut lanes: Vec<Lane> = Vec::new();
    let mut todos = Vec::new();
    let mut labels = Vec::new();
    let mut prs = Vec::new();
    let mut bots = Vec::new();
    let title = match pin.kind {
        Kind::Session => session_lane(shown, &pin.key).map(|l| {
            let title = l.sessions[0].title.clone();
            prs.extend(listed_pr(board, &l));
            lanes.push(l);
            title
        }),
        Kind::Worktree => shown.lane(&pin.key).map(|l| {
            prs.extend(listed_pr(board, l));
            lanes.push(l.clone());
            l.callsign.clone()
        }),
        Kind::Todo => board.todos.iter().find(|t| t.id == pin.key).map(|t| {
            for lane in &board.lanes {
                let linked = t.worktrees.contains(&lane.id);
                if !linked && !lane.sessions.iter().any(|s| s.visitor.is_none() && t.sessions.contains(&s.key)) {
                    continue;
                }
                let mut lane = lane.clone();
                lane.sessions.retain(|s| s.visitor.is_none() && t.sessions.contains(&s.key));
                lanes.push(lane);
            }
            labels = board.labels.iter().filter(|l| t.labels.contains(&l.id)).cloned().collect();
            todos.push(t.clone());
            t.title.clone()
        }),
        Kind::Pr => board.prs.iter().find(|p| p.key == pin.key).map(|p| {
            for lane in &board.lanes {
                let worked = |s: &crate::model::Session| p.sessions.iter().any(|x| x.key == s.key && x.lane == lane.id);
                if !p.lanes.contains(&lane.id) && !lane.sessions.iter().any(worked) {
                    continue;
                }
                let mut lane = lane.clone();
                lane.sessions.retain(worked);
                lanes.push(lane);
            }
            prs.push(p.clone());
            format!("#{} {}", p.number, p.title)
        }),
        Kind::Bot => board.bots.iter().find(|b| b.bot.id == pin.key).map(|b| {
            lanes = bot_lanes(shown, b);
            bots.push(b.clone());
            b.bot.name.clone()
        }),
    };
    Feed {
        pin: pin.clone(),
        title: title.or_else(|| last_title.map(str::to_string)),
        loading: board.loading,
        generated_at: board.generated_at,
        theme: board.theme,
        show_keys: board.show_keys,
        terminal: board.apps.terminal.clone(),
        editor: board.apps.editor.clone(),
        editor_id: board.apps.editor_id.clone(),
        editors: board.apps.editors.clone(),
        lanes,
        prs,
        todos,
        labels,
        bots,
        keep: None,
    }
}

/// Where a new card goes: in the top right corner of the screen, under the cards already there,
/// else at the top of the next column to the left. With no room anywhere, in the corner.
pub fn new_frame(w: f64, h: f64, screen: Rect, others: &[Rect]) -> Rect {
    let mut right = screen.right() - EDGE;
    while right - w >= screen.x + EDGE {
        let mut top = screen.top() - TOP_GAP;
        loop {
            let r = Rect { x: right - w, y: top - h, w, h };
            if r.y < screen.y {
                break;
            }
            match others.iter().filter(|o| o.overlaps(r)).map(|o| o.y).reduce(f64::min) {
                Some(lowest) => top = lowest,
                None => return r,
            }
        }
        right -= w;
    }
    clamp(Rect { x: screen.right() - EDGE - w, y: screen.top() - TOP_GAP - h, w, h }, screen)
}

/// Makes a window for each card pinned before.
pub fn setup(app: &AppHandle) -> Result<()> {
    app.manage(Desktop::default());
    let saved = Saved::load();
    for pin in saved.pins {
        let size = start_size(&pin);
        let label = add(app, pin);
        if let Err(e) = make_window(app, &label, size) {
            eprintln!("Couldn't put a card back on the desktop: {e:#}");
        }
    }
    Ok(())
}

/// Takes a card into the list and names its window.
fn add(app: &AppHandle, pin: Pin) -> String {
    let Some(state) = app.try_state::<Desktop>() else { return String::new() };
    let Ok(mut inner) = state.inner.lock() else { return String::new() };
    inner.made += 1;
    let label = format!("{PREFIX}{}", inner.made);
    inner.cards.push((label.clone(), pin));
    label
}

/// The size a card's window starts at: the size it was left at, so it's put back where it was
/// (`put_back`) before its page measures itself, else a new card's.
fn start_size(pin: &Pin) -> (f64, f64) {
    pin.frame.filter(|r| r.w >= 1.0 && r.h >= 1.0).map_or(START, |r| (r.w, r.h))
}

/// Where a card left at `saved` goes back to, at `size`: by its top left corner, kept on its
/// screen. At the size it was left, that's where it was; at a new card's size, a card narrower
/// than that near the right edge was pushed in by the difference, and a bot's face with it.
fn put_back(saved: Rect, (w, h): (f64, f64), screen: Rect) -> Rect {
    clamp(Rect::from_top_left(saved.x, saved.top(), w, h), screen)
}

/// Makes a card's window at `size`, hidden, then on the main thread turns it into a panel and
/// shows it where it was left, or in a free spot on the screen the pointer is on.
fn make_window(app: &AppHandle, label: &str, size: (f64, f64)) -> Result<()> {
    let page = panel::Page { title: "Codealong", script: "window.__CODEALONG_DESKTOP__ = true;", size, focusable: false, first_mouse: true };
    panel::builder(app, label, page).build()?;
    let (handle, label) = (app.clone(), label.to_string());
    app.run_on_main_thread(move || place_and_show(&handle, &label))?;
    Ok(())
}

/// On the main thread.
fn place_and_show(app: &AppHandle, label: &str) {
    let (Some(state), Some(window)) = (app.try_state::<Desktop>(), app.get_webview_window(label)) else { return };
    // A panel before it's first shown: one shown as a window stays off full-screen Spaces.
    let original = panel::make(&window, PANEL);
    let screens = panel::screens();
    // The page may have sized the window already.
    let (w, h) = panel::frame(&window).map_or(START, |f| (f.w, f.h));
    let frame = {
        let Ok(mut inner) = state.inner.lock() else { return };
        let others: Vec<Rect> = inner.cards.iter().filter(|(l, _)| l != label).filter_map(|(_, p)| p.frame).collect();
        let Some(at) = inner.cards.iter().position(|(l, _)| l == label) else {
            drop(inner);
            // Unpinned before it was placed, so `unpin` found no class to give back: it gets it
            // back here, before `dispose` destroys it.
            if let Some(original) = original {
                panel::unmake(&window, original);
            }
            return;
        };
        let pin = &mut inner.cards[at].1;
        // Where it was left, by its top left corner, if that screen is still there.
        let left = pin.frame.and_then(|r| screen_holding(r.center(), &screens).map(|s| put_back(r, (w, h), s.visible)));
        let frame = match left {
            Some(r) => r,
            None => {
                let at = panel::pointer().and_then(|p| screen_holding(p, &screens)).or(screens.first().copied()).map(|s| s.visible);
                let Some(screen) = at else { return };
                new_frame(w, h, screen, &others)
            }
        };
        pin.frame = Some(frame);
        inner.placed.insert(label.to_string(), original);
        inner.save();
        frame
    };
    panel::set_frame(&window, frame);
    panel::show(&window);
}

/// Writes down where a card's window is now. On the main thread.
fn remember_frame(app: &AppHandle, label: &str) {
    let (Some(state), Some(window)) = (app.try_state::<Desktop>(), app.get_webview_window(label)) else { return };
    let Some(frame) = panel::frame(&window) else { return };
    if let Ok(mut inner) = state.inner.lock() {
        if let Some((_, pin)) = inner.cards.iter_mut().find(|(l, _)| l == label) {
            if pin.frame != Some(frame) {
                pin.frame = Some(frame);
                inner.dirty = true;
            }
        }
    };
}

/// Pins a thing to the desktop, or brings its card up if it's there already. `at` is where a new
/// card goes (a session dragged off the bar); without it, a free spot. Returns the card's window.
pub fn pin(app: &AppHandle, what: Pinned, at: Option<Rect>) -> Result<String> {
    let state = app.try_state::<Desktop>().ok_or_else(|| anyhow!("Desktop pins aren't ready yet."))?;
    let already = state.inner.lock().map_err(|_| anyhow!("Desktop pins are unavailable."))?.label_of(&what);
    if let Some(label) = already {
        let (handle, shown) = (app.clone(), label.clone());
        app.run_on_main_thread(move || {
            let placed = handle.try_state::<Desktop>().is_some_and(|s| s.inner.lock().is_ok_and(|i| i.placed.contains_key(&shown)));
            if let (true, Some(w)) = (placed, handle.get_webview_window(&shown)) {
                panel::show(&w);
            }
        })?;
        return Ok(label);
    }
    let new = Pin { what, title: None, frame: at, keep: None };
    let size = start_size(&new);
    let label = add(app, new);
    if let Err(e) = make_window(app, &label, size) {
        if let Ok(mut inner) = state.inner.lock() {
            inner.cards.retain(|(l, _)| l != &label);
        }
        return Err(e);
    }
    tell(app);
    Ok(label)
}

/// A card's window frame held by the pointer at `p`, at the window's size.
pub fn held_at(p: (f64, f64), (w, h): (f64, f64)) -> Rect {
    Rect::from_top_left(p.0 - GRAB.0, p.1 + GRAB.1, w, h)
}

/// Starts dragging a thing out of the window `home` onto the desktop: the pointer is watched
/// from here (`follow_drag`) until the button comes up, since a page can't place a window under
/// it, hears little of the pointer once it leaves, and the docked bar lets clicks through. The
/// window's page starts it once a pill or a row has moved with the button down. On the main
/// thread.
pub fn drag_out(app: &AppHandle, what: Pinned, home: &str) {
    let Some(state) = app.try_state::<Desktop>() else { return };
    let Some(p) = panel::pointer() else { return };
    let existing = state.inner.lock().ok().and_then(|i| i.cards.iter().find(|(_, pin)| pin.what == what).map(|(l, pin)| (l.clone(), pin.frame)));
    let n = {
        let Ok(mut d) = state.drag.lock() else { return };
        let n = d.n + 1;
        let (card, before) = existing.map_or((None, None), |(l, f)| (Some((l, false)), f));
        *d = Drag { n, what: Some(what), home: home.to_string(), card, making: false, before, parked: false, away: false, last: Some(p), ended: None };
        n
    };
    // Off the bar the card is there at once.
    follow_drag(app, n);
    let going = move |app: &AppHandle| app.try_state::<Desktop>().is_some_and(|s| s.drag.lock().is_ok_and(|d| d.n == n && d.what.is_some() && d.ended.is_none()));
    panel::poll(app, panel::DRAG_EVERY, going, move |app| follow_drag(app, n));
}

/// Pins the dragged thing, its card held by the pointer at `p` (off the main thread, which
/// making a window waits on), and hands the card to the drag (`made_for_drag`).
fn make_for_drag(app: &AppHandle, n: u64, what: Pinned, p: (f64, f64)) {
    let handle = app.clone();
    std::thread::spawn(move || {
        let made = pin(&handle, what, Some(held_at(p, START)));
        let app = handle.clone();
        let _ = handle.run_on_main_thread(move || made_for_drag(&app, n, made.ok()));
    });
}

/// Whether the pointer at `p` is back over the window a drag came from: on the bar's card or
/// docked shape, else anywhere in the window's frame. On the main thread.
fn at_home(app: &AppHandle, home: &str, p: (f64, f64)) -> bool {
    if home == crate::bar::LABEL {
        return crate::bar::covers(app, p);
    }
    app.get_webview_window(home).is_some_and(|w| w.is_visible().unwrap_or(false) && panel::frame(&w).is_some_and(|f| f.contains(p)))
}

/// What a dragged card does while the button is down, by where the pointer is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Held {
    /// It hangs from the pointer.
    Follow,
    /// It's put away: the pointer is back over the window the drag came from, whose page shows
    /// where a drop there would go.
    Park,
}

/// A card dragged off the bar stays under the pointer over the bar too, where the pill it came
/// from is; out of any other window it's put away over that window, which it would cover.
pub fn held(home_is_bar: bool, at_home: bool) -> Held {
    if at_home && !home_is_bar {
        Held::Park
    } else {
        Held::Follow
    }
}

/// The card a drag pinned is there: it follows the pointer from now on, or if the button came up
/// meanwhile, is dropped where the pointer last was. On the main thread.
fn made_for_drag(app: &AppHandle, n: u64, label: Option<String>) {
    let Some(state) = app.try_state::<Desktop>() else { return };
    let (what, last, home) = {
        let Ok(mut d) = state.drag.lock() else { return };
        if d.n != n {
            return;
        }
        let Some(label) = label.clone() else {
            d.what = None;
            return;
        };
        let Some(home) = d.ended else {
            d.card = Some((label, true));
            // Put where the pointer is now, or away, without waiting for the next look.
            d.parked = false;
            drop(d);
            follow_drag(app, n);
            return;
        };
        (d.what.take(), d.last, home)
    };
    let Some(label) = label else { return };
    if let Some(p) = last {
        move_card(app, &label, p);
    }
    drop_card(app, what, &label, true, None, home);
}

/// What a look at the pointer has a drag do.
enum Step {
    Nothing,
    /// The thing isn't pinned yet and the pointer has left its window: pin it.
    Make(Pinned),
    Move(String),
    Park(String, bool, Option<Rect>),
    Drop(String, bool, Option<Pinned>, Option<Rect>),
}

/// Looks at the pointer for a drag: while the button is down the card hangs from it, made when
/// the pointer first leaves the window the drag came from, and put away while it's back over
/// that window; once the button is up the card is left where it is, unless that's over that
/// window. On the main thread.
fn follow_drag(app: &AppHandle, n: u64) {
    let Some(state) = app.try_state::<Desktop>() else { return };
    let Some(p) = panel::pointer() else { return };
    let down = panel::button_down();
    let Some(home) = state.drag.lock().ok().filter(|d| d.n == n).map(|d| d.home.clone()) else { return };
    let home_now = at_home(app, &home, p);
    let mut left = None;
    let step = {
        let Ok(mut d) = state.drag.lock() else { return };
        if d.n != n || d.what.is_none() || d.ended.is_some() {
            return;
        }
        d.last = Some(p);
        if down && d.away == home_now {
            d.away = !home_now;
            left = Some(d.away);
        }
        let park = held(home == crate::bar::LABEL, home_now) == Held::Park;
        // Let go off its window before a look saw it leave, it's pinned where it was let go.
        let make = if down { !park } else { !home_now };
        if !down {
            d.ended = Some(home_now);
        }
        match (down, d.card.clone()) {
            (true, Some((label, made))) => {
                let turned = park != d.parked;
                d.parked = park;
                match (park, turned) {
                    (false, _) => Step::Move(label),
                    (true, true) => Step::Park(label, made, d.before),
                    (true, false) => Step::Nothing,
                }
            }
            (false, Some((label, made))) => {
                d.card = None;
                Step::Drop(label, made, d.what.take(), d.before.take())
            }
            // A card still being made is placed or dropped by its maker (`made_for_drag`).
            (_, None) if make && !d.making => {
                d.making = true;
                d.what.clone().map_or(Step::Nothing, Step::Make)
            }
            (_, None) => Step::Nothing,
        }
    };
    match step {
        Step::Nothing => {}
        Step::Make(what) => make_for_drag(app, n, what, p),
        Step::Move(label) => {
            show_card(app, &label);
            move_card(app, &label, p);
        }
        Step::Park(label, made, before) => park_card(app, &label, made, before),
        Step::Drop(label, made, what, before) => drop_card(app, what, &label, made, before, home_now),
    }
    // The window's page shows where a drop on it would land only while the pointer is over it,
    // and it may hear nothing of the pointer once it has left.
    if let Some(away) = left {
        let _ = app.emit_to(home.as_str(), "desktop-drag-away", away);
    }
    if !down {
        let _ = app.emit_to(home.as_str(), "desktop-drag-end", DragEnd { kept: !home_now });
    }
}

/// Puts a dragged card away while the pointer is back over the window it came from: a card the
/// drag made can't be seen, and one pinned before goes back where it was. On the main thread.
fn park_card(app: &AppHandle, label: &str, made: bool, before: Option<Rect>) {
    let Some(window) = app.get_webview_window(label) else { return };
    if made {
        panel::set_alpha(&window, 0.0);
    } else if let Some(before) = before {
        panel::set_frame(&window, before);
        remember_frame(app, label);
    }
}

/// A card put away can be seen again. On the main thread.
fn show_card(app: &AppHandle, label: &str) {
    if let Some(window) = app.get_webview_window(label) {
        panel::set_alpha(&window, 1.0);
    }
}

/// Moves a card so the pointer at `p` holds it. On the main thread.
fn move_card(app: &AppHandle, label: &str, p: (f64, f64)) {
    let (Some(state), Some(window)) = (app.try_state::<Desktop>(), app.get_webview_window(label)) else { return };
    let size = panel::frame(&window).map_or(START, |f| (f.w, f.h));
    let frame = held_at(p, size);
    let placed = {
        let Ok(mut inner) = state.inner.lock() else { return };
        if let Some((_, pin)) = inner.cards.iter_mut().find(|(l, _)| l == label) {
            pin.frame = Some(frame);
        }
        inner.dirty = true;
        inner.placed.contains_key(label)
    };
    // Until it's placed, the frame it's placed at is the one just written down.
    if placed {
        panel::set_frame(&window, frame);
    }
}

/// Where a drag leaves its card: back over the window it came from (`home`), a card it made goes,
/// and one pinned before goes back where it was; anywhere else it stays, kept on its screen. On
/// the main thread.
fn drop_card(app: &AppHandle, what: Option<Pinned>, label: &str, made: bool, before: Option<Rect>, home: bool) {
    if home {
        match (made, what, before) {
            (true, Some(what), _) => unpin(app, &what),
            (false, _, Some(before)) => {
                if let Some(w) = app.get_webview_window(label) {
                    panel::set_frame(&w, before);
                }
                remember_frame(app, label);
            }
            _ => {}
        }
        return;
    }
    let Some(window) = app.get_webview_window(label) else { return };
    panel::set_alpha(&window, 1.0);
    let Some(frame) = panel::frame(&window) else { return };
    let Some(screen) = screen_for(frame, &panel::screens()) else { return };
    let kept = clamp(frame, screen);
    if kept != frame {
        panel::set_frame(&window, kept);
    }
    remember_frame(app, label);
}

/// Takes a card off the desktop: its window goes back to being a window, then away.
pub fn unpin(app: &AppHandle, what: &Pinned) {
    let Some(state) = app.try_state::<Desktop>() else { return };
    let (label, original) = {
        let Ok(mut inner) = state.inner.lock() else { return };
        let Some(label) = inner.label_of(what) else { return };
        inner.cards.retain(|(l, _)| l != &label);
        inner.sent.remove(&label);
        let original = inner.placed.remove(&label).flatten();
        inner.save();
        (label, original)
    };
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(w) = handle.get_webview_window(&label) {
            panel::dispose(w, original);
        }
    });
    tell(app);
}

/// Turns the card that shows session `from` into `to`'s, where it is: a session moved to another
/// account goes on as a new session (start.rs `move_to`), and its card goes with it. Nothing
/// changes when `to` has a card already.
pub fn follow(app: &AppHandle, from: &str, to: &str) {
    let Some(state) = app.try_state::<Desktop>() else { return };
    {
        let Ok(mut inner) = state.inner.lock() else { return };
        let (from, to) = (Pinned { kind: Kind::Session, key: from.to_string() }, Pinned { kind: Kind::Session, key: to.to_string() });
        let Some(label) = inner.label_of(&from).filter(|_| inner.label_of(&to).is_none()) else { return };
        if let Some((_, pin)) = inner.cards.iter_mut().find(|(l, _)| *l == label) {
            pin.what = to;
        }
        // The next publish sends it the copy.
        inner.sent.remove(&label);
        inner.save();
    }
    tell(app);
}

/// What's pinned, in the order it was pinned.
pub fn pinned(app: &AppHandle) -> Vec<Pinned> {
    app.try_state::<Desktop>().and_then(|s| s.inner.lock().ok().map(|i| i.cards.iter().map(|(_, p)| p.what.clone()).collect())).unwrap_or_default()
}

/// The cards' windows.
pub fn labels(app: &AppHandle) -> Vec<String> {
    app.try_state::<Desktop>().and_then(|s| s.inner.lock().ok().map(|i| i.cards.iter().map(|(l, _)| l.clone()).collect())).unwrap_or_default()
}

/// The cards that show a session: each one's window and the session's key.
pub fn session_cards(app: &AppHandle) -> Vec<(String, String)> {
    let Some(state) = app.try_state::<Desktop>() else { return Vec::new() };
    let Ok(inner) = state.inner.lock() else { return Vec::new() };
    inner.cards.iter().filter(|(l, p)| p.what.kind == Kind::Session && inner.placed.contains_key(l)).map(|(l, p)| (l.clone(), p.what.key.clone())).collect()
}

/// Tells every window what's pinned, for their menus.
fn tell(app: &AppHandle) {
    let _ = app.emit("desktop-pins", pinned(app));
}

/// The feed for the card in this window, for its first render; after that it gets
/// `desktop-feed` events.
pub fn feed_for(app: &AppHandle, label: &str, shown: Shown) -> Option<Feed> {
    let state = app.try_state::<Desktop>()?;
    let inner = state.inner.lock().ok()?;
    let (_, pin) = inner.cards.iter().find(|(l, _)| l == label)?;
    Some(Feed { keep: pin.keep, ..feed(shown, &pin.what, pin.title.as_deref()) })
}

/// Sends each card what it shows after the engine publishes, or your other Macs' worktrees
/// change, if that changed. The board's time changes with every publish and alone doesn't send a
/// feed.
pub fn publish(app: &AppHandle, shown: Shown) {
    let Some(state) = app.try_state::<Desktop>() else { return };
    let mut out = Vec::new();
    {
        let Ok(mut inner) = state.inner.lock() else { return };
        let Inner { cards, sent, dirty, .. } = &mut *inner;
        for (label, pin) in cards.iter_mut() {
            let mut feed = Feed { keep: pin.keep, ..feed(shown, &pin.what, pin.title.as_deref()) };
            if feed.title.is_some() && feed.title != pin.title {
                pin.title = feed.title.clone();
                *dirty = true;
            }
            let at = std::mem::take(&mut feed.generated_at);
            let Ok(text) = serde_json::to_string(&feed) else { continue };
            feed.generated_at = at;
            if sent.get(label.as_str()) == Some(&text) {
                continue;
            }
            sent.insert(label.clone(), text);
            out.push((label.clone(), feed));
        }
    }
    for (label, feed) in out {
        let _ = app.emit_to(label.as_str(), "desktop-feed", feed);
    }
}

/// Where a card's window goes at a new size: with a point to keep (`keep`, from the window's top
/// left, y down), that point stays where it was on the screen, so a bot's face stays put as the
/// bubble over it opens and closes; else it keeps its top edge and the side of the screen it's
/// nearest, as the bar does. It stays on the screen either way.
pub fn fitted(current: Rect, (w, h): (f64, f64), keep: Option<((f64, f64), (f64, f64))>, screen: Rect) -> Rect {
    match keep {
        Some((was, now)) => {
            let at = (current.x + was.0, current.top() - was.1);
            clamp(Rect::from_top_left(at.0 - now.0, at.1 + now.1, w, h), screen)
        }
        None => place(current, w, h, screen),
    }
}

/// The point a card's window kept last and the one its page asks to keep now, for `fitted`, with
/// the new one kept from here (`last`). A fit that keeps none leaves the last as it is: a bot's card
/// measures itself before it knows it's a bot's (DesktopPin.tsx's waiting card), and after a
/// relaunch the face goes back to the point saved with it.
fn kept(last: &mut Option<(f64, f64)>, keep: Option<(f64, f64)>) -> Option<((f64, f64), (f64, f64))> {
    let was = *last;
    if keep.is_some() {
        *last = keep;
    }
    was.zip(keep)
}

/// Sizes a card's window to its page, which measures itself whenever what it shows changes, and
/// says which of its points to keep in place, if one (`fitted`).
pub fn fit(app: &AppHandle, label: &str, width: f64, height: f64, keep: Option<(f64, f64)>) {
    let (handle, label) = (app.clone(), label.to_string());
    let _ = app.run_on_main_thread(move || {
        let Some(window) = handle.get_webview_window(&label) else { return };
        let Some(current) = panel::frame(&window) else { return };
        let Some(screen) = screen_for(current, &panel::screens()) else { return };
        // The point it kept last, which is where the one it keeps now goes.
        let keeping = handle.try_state::<Desktop>().and_then(|s| {
            let mut inner = s.inner.lock().ok()?;
            let Inner { cards, dirty, .. } = &mut *inner;
            let (_, pin) = cards.iter_mut().find(|(l, _)| *l == label)?;
            let before = pin.keep;
            let keeping = kept(&mut pin.keep, keep);
            *dirty |= pin.keep != before;
            keeping
        });
        let next = fitted(current, (width.ceil(), height.ceil()), keeping, screen);
        if next != current {
            panel::set_frame(&window, next);
            // Keeping its top edge doesn't move the window as Tauri sees it, so no Moved comes;
            // the next card placed needs its real height.
            remember_frame(&handle, &label);
        }
    });
}

/// Puts back up a card macOS left off the Space in front, unless another card covers it (you put
/// one on the other: showing it each time would swap them every second), and writes down where
/// cards were moved to. On the main thread.
pub(crate) fn keep_up(app: &AppHandle) {
    let Some(state) = app.try_state::<Desktop>() else { return };
    let cards: Vec<(String, Option<Rect>)> = {
        let Ok(mut inner) = state.inner.lock() else { return };
        if inner.dirty {
            inner.save();
        }
        inner.cards.iter().filter(|(l, _)| inner.placed.contains_key(l)).map(|(l, p)| (l.clone(), p.frame)).collect()
    };
    for (label, frame) in &cards {
        let Some(window) = app.get_webview_window(label) else { continue };
        let covered = frame.is_some_and(|f| cards.iter().any(|(l, o)| l != label && o.is_some_and(|o| f.overlaps(o))));
        if !covered && !panel::on_screen(&window) {
            panel::show(&window);
        }
    }
}

/// A moved card is remembered. On the main thread.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if let WindowEvent::Moved(_) = event {
        if window.label().starts_with(PREFIX) {
            remember_frame(window.app_handle(), window.label());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { x: 0.0, y: 0.0, w: 1500.0, h: 900.0 };

    fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn new_cards_stack_down_the_top_right_corner() {
        let first = new_frame(300.0, 80.0, SCREEN, &[]);
        assert_eq!(first, r(1192.0, 814.0, 300.0, 80.0));
        let second = new_frame(300.0, 100.0, SCREEN, &[first]);
        assert_eq!(second, r(1192.0, 714.0, 300.0, 100.0));
        // A gap a card was dragged out of is filled first.
        let third = new_frame(300.0, 80.0, SCREEN, &[second]);
        assert_eq!(third, r(1192.0, 814.0, 300.0, 80.0));
        // A card moved elsewhere on the screen doesn't count.
        assert_eq!(new_frame(300.0, 80.0, SCREEN, &[r(100.0, 814.0, 300.0, 80.0)]), first);
    }

    #[test]
    fn a_full_column_starts_the_next_one_to_the_left() {
        let tall = r(1192.0, 0.0, 300.0, 894.0);
        assert_eq!(new_frame(300.0, 80.0, SCREEN, &[tall]), r(892.0, 814.0, 300.0, 80.0));
        // No room anywhere: the corner, over the others.
        let wall = r(0.0, 0.0, 1500.0, 900.0);
        assert_eq!(new_frame(300.0, 80.0, SCREEN, &[wall]), r(1192.0, 814.0, 300.0, 80.0));
    }

    #[test]
    fn a_dragged_card_hangs_from_the_pointer_by_its_first_line() {
        // The pointer is 36 in from the window's left and 26 down from its top (y grows up).
        assert_eq!(held_at((500.0, 400.0), (304.0, 80.0)), r(464.0, 346.0, 304.0, 80.0));
        let f = held_at((500.0, 400.0), (304.0, 180.0));
        assert_eq!((f.x, f.top()), (464.0, 426.0));
    }

    #[test]
    fn a_dragged_card_is_put_away_over_the_window_it_came_from_but_not_over_the_bar() {
        // Out of a list or the quick panel: under the pointer outside, away over the window.
        assert_eq!(held(false, false), Held::Follow);
        assert_eq!(held(false, true), Held::Park);
        // Off the bar it stays under the pointer, over the bar too.
        assert_eq!(held(true, false), Held::Follow);
        assert_eq!(held(true, true), Held::Follow);
    }

    #[test]
    fn saved_pins_read_old_and_partial_files() {
        let s: Saved = serde_json::from_str("{}").unwrap();
        assert_eq!(s, Saved::default());
        let s: Saved = serde_json::from_str(r#"{"pins":[{"ref":"session","key":"claude:claude:1"},{"ref":"todo","key":"t1","title":"Fix it","frame":{"x":1,"y":2,"w":3,"h":4}}]}"#).unwrap();
        assert_eq!(s.pins[0].what, Pinned { kind: Kind::Session, key: "claude:claude:1".into() });
        assert_eq!(s.pins[0].frame, None);
        assert_eq!(s.pins[1].title.as_deref(), Some("Fix it"));
        assert_eq!(s.pins[1].frame, Some(r(1.0, 2.0, 3.0, 4.0)));
        let text = serde_json::to_string(&s).unwrap();
        assert!(text.contains(r#""ref":"todo""#), "{text}");
        // A bot's card, and the point of it that stays in place.
        let s: Saved = serde_json::from_str(r#"{"pins":[{"ref":"bot","key":"b1","keep":[40,30]}]}"#).unwrap();
        assert_eq!(s.pins[0].what, Pinned { kind: Kind::Bot, key: "b1".into() });
        assert_eq!(s.pins[0].keep, Some((40.0, 30.0)));
        assert!(!serde_json::to_string(&Saved { pins: vec![Pin { keep: None, ..s.pins[0].clone() }] }).unwrap().contains("keep"));
    }

    fn session(key: &str, visitor: bool) -> crate::model::Session {
        crate::model::Session {
            status: crate::model::Status::Working,
            status_since: Some(1),
            last_activity: 1,
            last_prompt_at: 1,
            visitor: visitor.then(|| "elsewhere".to_string()),
            ..crate::fixtures::session(key)
        }
    }

    fn lane(id: &str, sessions: Vec<crate::model::Session>) -> Lane {
        Lane { callsign: format!("cs-{id}"), ..crate::fixtures::lane(id, sessions) }
    }

    fn todo(id: &str, worktrees: &[&str], sessions: &[&str], labels: &[&str]) -> Todo {
        serde_json::from_value(serde_json::json!({
            "id": id, "project": "P", "title": format!("Todo {id}"), "description": "", "status": "todo",
            "labels": labels, "worktrees": worktrees, "sessions": sessions, "createdAt": 0, "updatedAt": 0, "doneAt": null
        }))
        .expect("a todo")
    }

    fn board() -> Board {
        let mut b = Board::default();
        b.lanes = vec![
            lane("/a", vec![session("s1", false), session("s2", false), session("s3", true)]),
            lane("/b", vec![session("s3", false)]),
            lane("/c", vec![]),
        ];
        b.todos = vec![todo("t1", &["/c"], &["s2", "s3"], &["l1"])];
        b.labels = vec![
            serde_json::from_value(serde_json::json!({"id": "l1", "name": "Bug", "color": "red"})).unwrap(),
            serde_json::from_value(serde_json::json!({"id": "l2", "name": "Idea", "color": "blue"})).unwrap(),
        ];
        b
    }

    fn keys(l: &Lane) -> Vec<&str> {
        l.sessions.iter().map(|s| s.key.as_str()).collect()
    }

    #[test]
    fn a_session_comes_with_its_own_lane_cut_down_to_it() {
        let f = feed(Shown::here(&board()), &Pinned { kind: Kind::Session, key: "s3".into() }, None);
        assert_eq!(f.title.as_deref(), Some("Title s3"));
        assert_eq!(f.lanes.len(), 1);
        // Listed under /a as a visitor, its own lane is /b.
        assert_eq!(f.lanes[0].id, "/b");
        assert_eq!(keys(&f.lanes[0]), ["s3"]);
    }

    #[test]
    fn a_worktree_comes_with_all_its_sessions() {
        let f = feed(Shown::here(&board()), &Pinned { kind: Kind::Worktree, key: "/a".into() }, None);
        assert_eq!(f.title.as_deref(), Some("cs-/a"));
        assert_eq!(keys(&f.lanes[0]), ["s1", "s2", "s3"]);
    }

    #[test]
    fn a_todo_comes_with_its_worktrees_sessions_and_labels() {
        let f = feed(Shown::here(&board()), &Pinned { kind: Kind::Todo, key: "t1".into() }, None);
        assert_eq!(f.title.as_deref(), Some("Todo t1"));
        let lanes: Vec<(&str, Vec<&str>)> = f.lanes.iter().map(|l| (l.id.as_str(), keys(l))).collect();
        assert_eq!(lanes, [("/a", vec!["s2"]), ("/b", vec!["s3"]), ("/c", vec![])]);
        assert_eq!(f.todos.len(), 1);
        assert_eq!(f.labels.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["l1"]);
    }

    /// PR 7 in o/r, held by /c and worked on by s2 from /a.
    fn pr7() -> PrItem {
        serde_json::from_value(serde_json::json!({
            "key": "o/r#7", "repoSlug": "o/r", "repo": "r", "project": "P", "number": 7, "title": "Fix it", "url": "https://github.com/o/r/pull/7",
            "state": "open", "author": "me", "mine": true, "reviewRequested": false, "head": "fix", "base": "main",
            "checks": {"passed": 1, "failed": 0, "pending": 0, "skipped": 0, "failing": []}, "merge": "clean",
            "additions": 1, "deletions": 0, "changedFiles": 1, "createdAt": 0, "updatedAt": 0, "mergedAt": null, "closedAt": null,
            "lanes": ["/c"], "sessions": [{"key": "s2", "lane": "/a"}]
        }))
        .expect("a PR")
    }

    #[test]
    fn a_worktree_or_session_comes_with_its_worktrees_pr_only_when_the_board_lists_it() {
        let mut b = board();
        let pr = |url: &str| serde_json::from_value(serde_json::json!({
            "number": 7, "title": "Fix it", "url": url, "state": "open",
            "checks": {"passed": 1, "failed": 0, "pending": 0, "skipped": 0, "failing": []}, "merge": "clean",
            "updatedAt": 0, "mergedAt": null, "closedAt": null
        }))
        .expect("a lane's PR");
        b.lanes[0].pr = Some(pr("https://github.com/o/r/pull/7"));
        b.lanes[1].pr = Some(pr("https://github.com/o/r/pull/8"));
        b.prs = vec![pr7()];
        let prs = |kind: Kind, key: &str| feed(Shown::here(&b), &Pinned { kind, key: key.into() }, None).prs.into_iter().map(|p| p.key).collect::<Vec<_>>();
        assert_eq!(prs(Kind::Worktree, "/a"), ["o/r#7"]);
        assert_eq!(prs(Kind::Session, "s1"), ["o/r#7"]);
        // #8 isn't on the board: the card opens it on GitHub.
        assert!(prs(Kind::Worktree, "/b").is_empty());
        assert!(prs(Kind::Session, "s3").is_empty());
        assert!(prs(Kind::Worktree, "/c").is_empty());
    }

    #[test]
    fn a_pr_comes_with_the_worktrees_that_hold_it_and_the_sessions_that_worked_on_it() {
        let mut b = board();
        b.prs = vec![pr7()];
        let f = feed(Shown::here(&b), &Pinned { kind: Kind::Pr, key: "o/r#7".into() }, None);
        assert_eq!(f.title.as_deref(), Some("#7 Fix it"));
        assert_eq!(f.prs.len(), 1);
        let lanes: Vec<(&str, Vec<&str>)> = f.lanes.iter().map(|l| (l.id.as_str(), keys(l))).collect();
        assert_eq!(lanes, [("/a", vec!["s2"]), ("/c", vec![])]);
        // As `desktop.json` and the windows name it.
        assert_eq!(serde_json::to_string(&f.pin).unwrap(), r##"{"ref":"pr","key":"o/r#7"}"##);
    }

    #[test]
    fn a_session_or_worktree_on_another_mac_comes_from_its_worktrees_beside_the_board() {
        let tag = crate::model::DeviceTag { name: "Mac mini".into(), short: "abc".into(), color: "teal".into(), online: false, last_seen: Some(1) };
        let there = Lane { device: Some(tag), ..lane("@abc:/x", vec![session("@abc:s9", false), session("@abc:s8", false)]) };
        let mut elsewhere = crate::shown::Elsewhere::default();
        elsewhere.on_devices(&[there]);
        let b = board();
        let f = feed(elsewhere.beside(&b), &Pinned { kind: Kind::Session, key: "@abc:s9".into() }, None);
        assert_eq!(f.title.as_deref(), Some("Title @abc:s9"));
        // Its Mac is away: it shows as it was when last seen, with the device it's on.
        assert_eq!(keys(&f.lanes[0]), ["@abc:s9"]);
        assert!(f.lanes[0].device.as_ref().is_some_and(|d| !d.online));
        let f = feed(elsewhere.beside(&b), &Pinned { kind: Kind::Worktree, key: "@abc:/x".into() }, None);
        assert_eq!(keys(&f.lanes[0]), ["@abc:s9", "@abc:s8"]);
        // Without them, nothing: the card keeps its last title.
        assert!(feed(Shown::here(&b), &Pinned { kind: Kind::Session, key: "@abc:s9".into() }, Some("Old")).lanes.is_empty());
    }

    /// A bot, `b1`, whose session is `session`.
    fn bot(session: Option<&str>, attached: &[&str]) -> codealong_engine::bots::Item {
        serde_json::from_value(serde_json::json!({"id": "b1", "slug": "sec", "name": "Security", "session": session, "attached": attached})).expect("a bot")
    }

    fn helping(key: &str, parent: &str) -> crate::model::Session {
        let mut s = session(key, false);
        s.helper = Some(serde_json::from_value(serde_json::json!({"parent": parent})).expect("a helper"));
        s
    }

    #[test]
    fn a_bot_comes_with_its_session_and_what_works_for_it_cut_down_to_them() {
        let mut b = board();
        // s1 is the bot's session; h1 its helper, h2 h1's, in another worktree; s9 you put under
        // it; h3 helps a session that isn't the bot's.
        b.lanes = vec![
            lane("/a", vec![session("s1", false), helping("h1", "s1"), session("s2", false), helping("h3", "s2")]),
            lane("/b", vec![helping("h2", "h1"), session("s9", false), session("h1", true)]),
            lane("/c", vec![session("s4", false)]),
        ];
        b.bots = vec![bot(Some("s1"), &["s9"])];
        let f = feed(Shown::here(&b), &Pinned { kind: Kind::Bot, key: "b1".into() }, None);
        assert_eq!(f.title.as_deref(), Some("Security"));
        assert_eq!(f.bots.iter().map(|b| b.bot.id.as_str()).collect::<Vec<_>>(), ["b1"]);
        let lanes: Vec<(&str, Vec<&str>)> = f.lanes.iter().map(|l| (l.id.as_str(), keys(l))).collect();
        assert_eq!(lanes, [("/a", vec!["s1", "h1"]), ("/b", vec!["h2", "s9"])]);
        // With no session, a helper reporting to its stand-in is still its.
        b.lanes = vec![lane("/a", vec![helping("h1", "bot:b1"), session("s2", false)])];
        b.bots = vec![bot(None, &[])];
        let f = feed(Shown::here(&b), &Pinned { kind: Kind::Bot, key: "b1".into() }, None);
        assert_eq!(f.lanes.iter().map(|l| keys(l)).collect::<Vec<_>>(), [vec!["h1"]]);
        // A bot deleted since keeps its last name, and shows nothing.
        let f = feed(Shown::here(&board()), &Pinned { kind: Kind::Bot, key: "b1".into() }, Some("Security"));
        assert_eq!(f.title.as_deref(), Some("Security"));
        assert!(f.bots.is_empty() && f.lanes.is_empty());
    }

    #[test]
    fn a_card_that_keeps_a_point_keeps_it_in_place_as_it_changes_size() {
        // The face is 40 in and 30 down in an 80 by 80 window; a bubble over it makes the window
        // 300 by 200 with the face 260 in and 170 down: the face stays where it was.
        let current = r(1000.0, 500.0, 80.0, 80.0);
        let next = fitted(current, (300.0, 200.0), Some(((40.0, 30.0), (260.0, 170.0))), SCREEN);
        assert_eq!(next, r(780.0, 520.0, 300.0, 200.0));
        assert_eq!((next.x + 260.0, next.top() - 170.0), (current.x + 40.0, current.top() - 30.0));
        // And back when it closes.
        assert_eq!(fitted(next, (80.0, 80.0), Some(((260.0, 170.0), (40.0, 30.0))), SCREEN), current);
        // Kept on the screen all the same.
        let corner = r(1400.0, 800.0, 80.0, 80.0);
        let f = fitted(corner, (300.0, 200.0), Some(((40.0, 50.0), (40.0, 170.0))), SCREEN);
        assert!(f.right() <= SCREEN.right() && f.top() <= SCREEN.top(), "{f:?}");
        // With nothing to keep, as the bar: its top edge and the side it's nearest.
        assert_eq!(fitted(current, (300.0, 200.0), None, SCREEN), place(current, 300.0, 200.0, SCREEN));
    }

    #[test]
    fn a_bots_face_comes_back_where_it_was_left_after_a_relaunch() {
        // Its face alone, 72 square near the right edge of the screen, its middle kept.
        let saved = r(1420.0, 500.0, 72.0, 72.0);
        let pin = Pin { what: Pinned { kind: Kind::Bot, key: "b1".into() }, title: None, frame: Some(saved), keep: Some((36.0, 36.0)) };
        // Its window starts at the size it was left, so putting it back doesn't push it in from
        // the edge, as a new card's 304 points did, by 232.
        let back = put_back(saved, start_size(&pin), SCREEN);
        assert_eq!(back, saved);
        assert_eq!(put_back(saved, START, SCREEN).x, 1500.0 - EDGE - 304.0);
        // Then the page measures itself as the face, keeping its middle: where it was.
        let mut keep = pin.keep;
        assert_eq!(fitted(back, (72.0, 72.0), kept(&mut keep, Some((36.0, 36.0))), SCREEN), saved);
        // Left with its bubble over it and out to its left, then put back with the bubble gone:
        // the face is where it was.
        let bubbled = r(1100.0, 300.0, 344.0, 380.0);
        let mut keep = Some((308.0, 344.0));
        let face = (bubbled.x + 308.0, bubbled.top() - 344.0);
        let back = put_back(bubbled, start_size(&Pin { frame: Some(bubbled), keep, ..pin.clone() }), SCREEN);
        let f = fitted(back, (72.0, 72.0), kept(&mut keep, Some((36.0, 36.0))), SCREEN);
        assert_eq!((f.x + 36.0, f.top() - 36.0), face);
        // A new card, with nothing left, starts at a new card's size.
        assert_eq!(start_size(&Pin { frame: None, keep: None, ..pin }), START);
    }

    #[test]
    fn a_fit_that_keeps_no_point_leaves_the_last_one_for_the_next() {
        // Put back after a relaunch, with the point saved: the page's waiting card measures itself
        // first, keeping none, then the bot's face asks to keep its middle.
        let mut last = Some((260.0, 170.0));
        assert_eq!(kept(&mut last, None), None);
        assert_eq!(last, Some((260.0, 170.0)));
        assert_eq!(kept(&mut last, Some((40.0, 30.0))), Some(((260.0, 170.0), (40.0, 30.0))));
        assert_eq!(last, Some((40.0, 30.0)));
        // A new card keeps nothing until its page says.
        let mut fresh = None;
        assert_eq!(kept(&mut fresh, Some((40.0, 30.0))), None);
        assert_eq!(fresh, Some((40.0, 30.0)));
    }

    #[test]
    fn a_thing_the_board_lost_keeps_its_last_title() {
        let f = feed(Shown::here(&board()), &Pinned { kind: Kind::Todo, key: "gone".into() }, Some("Old title"));
        assert_eq!(f.title.as_deref(), Some("Old title"));
        assert!(f.lanes.is_empty() && f.todos.is_empty());
    }
}
