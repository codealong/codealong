//! A call from a window here to a session or a bot on another of your Macs. That Mac runs it as it
//! runs a phone's (`By::Device`): the session, the account whose voice speaks and the boundaries are
//! its own. This one has the microphone. The window's offer goes there and the voice's answer comes
//! back (`api::CALL_START`), and the sound goes straight between the window and the voice's provider,
//! through neither Mac's Codealong.
//!
//! What's here is that call as this Mac knows it, one at a time with those of its own sessions, and
//! the thread that goes on asking the other Mac how it stands (`api::CALL_NOW`). That asking tells
//! the other Mac this one is still there, and what it answers is passed on to the window as a call
//! with a session here is (the `call` event), so the window needn't know which it's on.
//!
//! The call goes by the id that Mac gave it, made this Mac's as its sessions' keys are
//! (`peerfeed::remote_key`), so what asks about a call by its id knows whose it is.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use anyhow::Result;
use codealong_peer::api;
use serde_json::{json, Value};

use super::{already, can_call as can_call_by, Answered, By, Now, Stands, CALL, GONE_MS, OVER, RESTARTED};
use crate::actions::typed;
use crate::peerfeed::split_remote;
use crate::{config, util};

/// How long the other Mac may go without answering before the call ends here: a little less than
/// it gives this one (`DEVICE_GONE_MS`), so that this one says why.
const LOST_MS: i64 = 55_000;
/// How long until it's asked again, when it didn't answer.
const AGAIN: Duration = Duration::from_secs(1);

/// Asks the other Mac something about its call: a request's name and params (`actions::ask_device`).
pub type Ask = Arc<dyn Fn(&str, Value) -> Result<Value, String> + Send + Sync>;

struct Far {
    /// Which call it is while the other Mac hasn't said its id: one given up on isn't the next.
    n: u64,
    /// The call as that Mac last said it stands. With no id until its voice has answered.
    call: Now,
    /// What that Mac is called.
    mac: String,
    ask: Ask,
    /// When its window last said it's there, and when that Mac last answered.
    alive_at: i64,
    heard_at: i64,
}

impl Far {
    /// Why it's to end now, if it is.
    fn over(&self, voice: bool, now: i64) -> Option<String> {
        if !voice {
            Some("voice was turned off".into())
        } else if now - self.alive_at >= GONE_MS {
            Some("its window went away".into())
        } else if now - self.heard_at >= LOST_MS {
            Some(format!("{} lost touch with this Mac", self.mac))
        } else {
            None
        }
    }
}

/// The call with another Mac's session, if one is on or being dialed. Taken after `super::state`
/// where both are, never before.
fn state() -> MutexGuard<'static, Option<Far>> {
    static FAR: Mutex<Option<Far>> = Mutex::new(None);
    FAR.lock().unwrap_or_else(|e| e.into_inner())
}

/// Who the call with another Mac's session is with, while there's one: no name yet while it's dialed.
pub fn with() -> Option<String> {
    state().as_ref().map(|f| f.call.plan.name.clone())
}

/// Whether a window here can make calls at all, whoever they're to.
pub fn can_call() -> Result<()> {
    can_call_by(&*config::current()?, By::Window)
}

/// Calls a session on `mac`: `dial` asks that Mac to start it, and `ask` whatever else it's asked.
/// What it answered, for the window.
pub fn start(mac: String, dial: impl FnOnce() -> Result<Value, String>, ask: Ask) -> Result<Value, String> {
    can_call().map_err(util::words)?;
    let call = begin(mac, dial, ask)?;
    let id = call.call.id.clone();
    let followed = std::thread::Builder::new().name("codealong-far-call".into()).spawn({
        let id = id.clone();
        move || follow(&id)
    });
    if let Err(e) = followed {
        hang_up(&id, None);
        return Err(format!("The call couldn't be followed: {e}."));
    }
    serde_json::to_value(call).map_err(|e| e.to_string())
}

/// Dials, holding the one line there is meanwhile.
fn begin(mac: String, dial: impl FnOnce() -> Result<Value, String>, ask: Ask) -> Result<Answered, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    {
        let here = super::state();
        let mut far = state();
        let on = here.as_ref().map(|c| &c.plan.name).or(far.as_ref().map(|f| &f.call.plan.name));
        if let Some(name) = on {
            return Err(already(name));
        }
        let now = util::now_ms();
        *far = Some(Far { n, call: Now::default(), mac, ask: ask.clone(), alive_at: now, heard_at: now });
    }
    let answered = dial().and_then(typed::<Answered>).inspect_err(|_| {
        state().take_if(|f| f.n == n);
    })?;
    if let Some(f) = state().as_mut().filter(|f| f.n == n) {
        let now = util::now_ms();
        (f.call, f.alive_at, f.heard_at) = (answered.call.clone(), now, now);
        return Ok(answered);
    }
    // Codealong began to stop meanwhile (`shut_down`).
    end_there(ask, &answered.call.id);
    Err("The call was ended before it began.".into())
}

/// Whether voice is on here, which a call needs all along: while the settings don't read, as it was.
fn voice() -> bool {
    config::current().map_or(true, |cfg| cfg.experimental.voice)
}

/// Asks how call `id` stands for as long as it's on, and passes it on to its window.
fn follow(id: &str) {
    let mut seen = 0;
    while let Some(asked) = look(id, seen, voice) {
        match asked {
            Asked::Stands(change) => seen = change,
            Asked::NoAnswer => std::thread::sleep(AGAIN),
        }
    }
}

/// What came of asking how a call that goes on stands: which change of it that was, if it was answered.
#[derive(Debug, PartialEq)]
enum Asked {
    Stands(u64),
    NoAnswer,
}

/// Asks once how call `id` stands, once it's other than at its change `seen`. None once it's over.
fn look(id: &str, seen: u64, voice: impl FnOnce() -> bool) -> Option<Asked> {
    let (_, own) = split_remote(id)?;
    let ask = state().as_ref().filter(|f| f.call.id == id).map(|f| f.ask.clone())?;
    let got = ask(api::CALL_NOW, json!({ "call": own, "seen": seen })).and_then(typed::<Stands>);
    let asked = match got {
        Ok(stands) if stands.call.ended => {
            finish(id, stands.call.why_ended);
            return None;
        }
        Ok(stands) => {
            heard(id, stands.call);
            Asked::Stands(stands.change)
        }
        // It ended, and that Mac has been on another since, or its Codealong has started again.
        Err(why) if why == OVER => {
            finish(id, Some("it was over on that Mac".into()));
            return None;
        }
        Err(_) => Asked::NoAnswer,
    };
    goes_on(id, voice(), util::now_ms()).then_some(asked)
}

/// The other Mac said how call `id` stands: its window is told when that's news.
fn heard(id: &str, call: Now) {
    let news = {
        let mut state = state();
        let Some(f) = state.as_mut().filter(|f| f.call.id == id) else { return };
        f.heard_at = util::now_ms();
        let news = f.call != call;
        f.call = call.clone();
        news
    };
    if news {
        crate::views::emit(CALL, &call);
    }
}

/// Whether call `id` is on, and nothing is to end it; what is ends it.
fn goes_on(id: &str, voice: bool, now: i64) -> bool {
    let why = match state().as_ref().filter(|f| f.call.id == id) {
        Some(f) => f.over(voice, now),
        None => return false,
    };
    if let Some(why) = why {
        hang_up(id, Some(why));
        return false;
    }
    true
}

/// Its window says it's still there: whether call `id` is still on. The other Mac being lost is
/// noticed here too, where asking it can take a while to come to nothing.
pub fn alive(id: &str) -> bool {
    says_alive(id, voice(), util::now_ms())
}

fn says_alive(id: &str, voice: bool, now: i64) -> bool {
    if let Some(f) = state().as_mut().filter(|f| f.call.id == id) {
        f.alive_at = now;
    }
    goes_on(id, voice, now)
}

/// Ends call `id` here and on the other Mac, with why when it wasn't you.
pub fn hang_up(id: &str, why: Option<String>) {
    if let Some(ask) = finish(id, why) {
        end_there(ask, id);
    }
}

/// Call `id` is over, which its window is told. How the other Mac is asked about it, if it was on.
fn finish(id: &str, why: Option<String>) -> Option<Ask> {
    let ended = state().take_if(|f| f.call.id == id)?;
    crate::views::emit(CALL, &Now { ended: true, why_ended: why, ..ended.call });
    Some(ended.ask)
}

/// Has the other Mac end its call `id`, waited for by nobody: one that isn't told ends it once this
/// Mac has stopped asking about it.
fn end_there(ask: Ask, id: &str) {
    let Some((_, own)) = split_remote(id) else { return };
    let asked = json!({ "call": own });
    // With no thread to ask it on, it's the one that isn't told.
    let _ = std::thread::Builder::new().name("codealong-far-hang-up".into()).spawn(move || ask(api::CALL_END, asked));
}

/// Ends the call that's on, as `super::shut_down`.
pub fn shut_down() {
    let id = state().as_ref().map(|f| f.call.id.clone());
    match id {
        // Still being dialed: `begin` finds it gone, and ends it there once it's answered.
        Some(id) if id.is_empty() => *state() = None,
        Some(id) => hang_up(&id, Some(RESTARTED.into())),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::call::tests::one_call;
    use crate::call::{Phase, Plan};

    const ID: &str = "@mini:c1";

    /// The other Mac, which answers how its call stands with each of `answers` in turn, then not at
    /// all; and what it was asked.
    fn mini(answers: impl IntoIterator<Item = Result<Value, String>>) -> (Ask, mpsc::Receiver<(String, Value)>) {
        let left = Mutex::new(answers.into_iter().collect::<std::collections::VecDeque<_>>());
        let (tx, asked) = mpsc::channel();
        let ask = move |name: &str, params: Value| {
            let _ = tx.send((name.to_string(), params));
            left.lock().unwrap().pop_front().unwrap_or_else(|| Err("Mini isn't connected.".into()))
        };
        (Arc::new(ask), asked)
    }

    fn call(phase: Phase) -> Now {
        Now { id: ID.into(), plan: Plan { with: "@mini:bot:b-1".into(), name: "Kestrel".into(), ..Plan::default() }, phase, ..Now::default() }
    }

    fn stands(change: u64, call: Now) -> Result<Value, String> {
        serde_json::to_value(Stands { change, call }).map_err(|e| e.to_string())
    }

    fn answered() -> Result<Value, String> {
        serde_json::to_value(Answered { sdp: "v=0".into(), call: call(Phase::Connecting) }).map_err(|e| e.to_string())
    }

    fn on_a_call(ask: &Ask) {
        assert_eq!(begin("Mini".into(), answered, ask.clone()).unwrap().call.id, ID);
    }

    /// The next thing the other Mac was asked, by a thread of its own maybe.
    fn next(asked: &mpsc::Receiver<(String, Value)>) -> (String, Value) {
        asked.recv_timeout(Duration::from_secs(30)).unwrap()
    }

    fn end_asked() -> (String, Value) {
        (api::CALL_END.into(), json!({ "call": "c1" }))
    }

    #[test]
    fn a_call_on_another_mac_is_followed_until_that_mac_says_its_over() {
        let _one = one_call();
        let ended = Now { ended: true, why_ended: Some("nobody had said anything for 3 minutes".into()), ..call(Phase::Listening) };
        let (ask, asked) = mini([stands(3, call(Phase::Working)), stands(4, ended)]);
        on_a_call(&ask);
        assert_eq!(look(ID, 0, || true), Some(Asked::Stands(3)));
        assert_eq!(state().as_ref().unwrap().call.phase, Phase::Working, "as that Mac said");
        assert!(says_alive(ID, true, util::now_ms()));
        assert_eq!(look(ID, 3, || true), None);
        assert!(state().is_none() && !says_alive(ID, true, util::now_ms()));
        // It's asked by the id it gave the call, from the change it was last at.
        let now = |seen| (api::CALL_NOW.to_string(), json!({ "call": "c1", "seen": seen }));
        assert_eq!([next(&asked), next(&asked)], [now(0), now(3)]);
        // One that has forgotten the call says it's over too.
        let (ask, _asked) = mini([Err(OVER.into())]);
        on_a_call(&ask);
        assert_eq!(look(ID, 0, || true), None);
        assert!(state().is_none());
    }

    /// Both halves at once: what this Mac asks is what the other takes, and what that one answers,
    /// told as its call goes, reads here.
    #[test]
    fn the_other_macs_own_answers_read_here() {
        use crate::call::{tests::from_a_phone, with_call, Heard};
        let _one = one_call();
        let engine = crate::engine::Handle::for_tests();
        let ask: Ask = Arc::new(move |name, params| crate::actions::answer(&engine, name, params, true).and_then(|a| crate::actions::calls::there(a, "mini")));
        let theirs = || {
            on_a_call(&ask);
            let mut call = from_a_phone("c1");
            (call.plan.with, call.plan.name) = ("bot:b-1".into(), "Kestrel".into());
            *super::super::state() = Some(call);
        };
        theirs();
        with_call("c1", |c| c.talk.hear(Heard::Connected, util::now_ms()));
        assert_eq!(look(ID, 0, || true), Some(Asked::Stands(2)));
        let now = state().as_ref().unwrap().call.clone();
        assert_eq!((now.id.as_str(), now.plan.with.as_str(), now.phase), (ID, "@mini:bot:b-1", Phase::Listening));
        // Hung up there, it's over here, with why.
        crate::call::end("c1", Some("its voice left".into()));
        assert_eq!(look(ID, 2, || true), None);
        assert!(state().is_none());
        // Hung up here, it's over there.
        theirs();
        hang_up(ID, None);
        let until = std::time::Instant::now() + Duration::from_secs(30);
        while super::super::state().is_some() {
            assert!(std::time::Instant::now() < until, "it was never ended there");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn hanging_up_or_losing_the_window_ends_it_on_the_other_mac_too() {
        let _one = one_call();
        let (ask, asked) = mini([]);
        on_a_call(&ask);
        crate::call::hang_up(ID);
        assert_eq!(next(&asked), end_asked());
        // With voice turned off, or its window gone.
        for (voice, later) in [(false, 0), (true, GONE_MS)] {
            on_a_call(&ask);
            assert!(!goes_on(ID, voice, util::now_ms() + later));
            assert_eq!(next(&asked), end_asked());
        }
        assert!(state().is_none());
    }

    #[test]
    fn a_mac_that_doesnt_answer_for_a_while_is_still_on_the_call() {
        let _one = one_call();
        let (ask, asked) = mini([Err("Mini didn't answer in time.".into()), stands(2, call(Phase::Listening))]);
        on_a_call(&ask);
        assert_eq!(look(ID, 1, || true), Some(Asked::NoAnswer));
        assert_eq!(look(ID, 1, || true), Some(Asked::Stands(2)));
        // Its window goes on saying it's there; the other Mac has been gone too long.
        let heard_at = state().as_ref().unwrap().heard_at;
        assert!(says_alive(ID, true, heard_at + LOST_MS - 1));
        let why = state().as_ref().unwrap().over(true, heard_at + LOST_MS);
        assert_eq!(why.as_deref(), Some("Mini lost touch with this Mac"));
        assert!(!says_alive(ID, true, heard_at + LOST_MS));
        assert!([next(&asked), next(&asked), next(&asked)].contains(&end_asked()), "it's asked to end it, should it hear");
        const { assert!(LOST_MS < crate::call::DEVICE_GONE_MS) };
    }

    #[test]
    fn theres_one_call_at_a_time_here_and_there() {
        let _one = one_call();
        let (ask, asked) = mini([]);
        // Another is turned away while the first is dialed, and once it's on.
        let first = || {
            assert_eq!(begin("Mini".into(), || panic!("dialed"), ask.clone()).unwrap_err(), "You're on a call already.");
            answered()
        };
        begin("Mini".into(), first, ask.clone()).unwrap();
        assert_eq!(begin("Mini".into(), || panic!("dialed"), ask.clone()).unwrap_err(), "You're on a call with Kestrel already.");
        assert_eq!(with().as_deref(), Some("Kestrel"), "nor is one of this Mac's own dialed");
        hang_up(ID, None);
        assert_eq!(next(&asked), end_asked());
        // One of this Mac's own is on.
        *super::super::state() = Some(crate::call::tests::from_a_phone("p"));
        assert!(begin("Mini".into(), || panic!("dialed"), ask.clone()).unwrap_err().contains("already"));
        *super::super::state() = None;
        // One that isn't answered leaves the line free.
        assert_eq!(begin("Mini".into(), || Err("Mini isn't connected.".into()), ask.clone()).unwrap_err(), "Mini isn't connected.");
        assert_eq!(with(), None);
        // Codealong stopping as one is dialed ends it there once it's answered.
        let stopping = || {
            shut_down();
            answered()
        };
        assert!(begin("Mini".into(), stopping, ask.clone()).unwrap_err().contains("ended before it began"));
        assert_eq!(next(&asked), end_asked());
    }
}
