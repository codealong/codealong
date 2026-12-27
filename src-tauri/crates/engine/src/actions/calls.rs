//! Calls to this Mac's sessions and bots (call.rs): who one would be with, its start, how it stands
//! and its end. A window here asks, for one here or on another of your Macs (`run_as` hands that to
//! call/far.rs); and your phone and another Mac's windows ask, for one here. Whoever asks has the
//! microphone and the voice; the Mac whose session it is tells it what you say. Yours alone to
//! make: an agent never turns a microphone on.

use codealong_peer::{api, proto};
use serde_json::Value;

use super::{params, to_value, Call, From};
use crate::call::{self, By};
use crate::engine::Handle;
use crate::peerfeed::remote_key;
use crate::util::words;

/// What's asked about a call.
pub(super) const CALLS: [&str; 5] = [api::CALL_PLAN, api::CALL_START, api::CALL_NOW, api::CALL_END, api::CALL_QUEUE];

const YOURS_ALONE: &str = "Talk is yours to start, in Codealong's windows or on your phone.";

/// The command never calls: an agent may have typed it.
pub(super) fn never_the_commands(_: &Value) -> Result<(), String> {
    Err(YOURS_ALONE.into())
}

/// What a Mac must say to be asked for a call from here: one from before takes only a phone's.
pub(super) fn from_a_mac(_: &Value) -> Option<(&'static str, &'static str)> {
    Some((proto::MAC_CALLS, "to talk with its sessions from here."))
}

/// What the call `c` asks about is made from. Another Mac's window asks as a phone does
/// (`asked_by_window`); a Mac that doesn't say its windows alone ask is one an agent may ask through.
fn by(c: &Call) -> Result<By, String> {
    match c.from {
        From::Here => Ok(By::Window),
        From::Phone => Ok(By::Device),
        From::Device | From::Command(_) => Err(YOURS_ALONE.into()),
    }
}

/// What another Mac, by its short id, answers about a call, for the windows here: the call's id and
/// who it's with as keys of that Mac's.
pub(crate) fn there(mut answer: Value, device: &str) -> Result<Value, String> {
    let within = answer.get("call").is_some_and(Value::is_object);
    let call = if within { &mut answer["call"] } else { &mut answer };
    for name in ["id", "with"] {
        if let Some(Value::String(own)) = call.get_mut(name) {
            *own = remote_key(device, own);
        }
    }
    Ok(answer)
}

pub(super) fn plan(engine: &Handle, c: &Call) -> Result<Value, String> {
    to_value(call::plan_here(engine, c.key, by(c)?).map_err(words)?)
}

pub(super) fn start(engine: &Handle, c: &Call) -> Result<Value, String> {
    let by = by(c)?;
    let p: params::CallStart = c.read()?;
    to_value(call::start(engine, c.key, by, &p.offer).map_err(words)?)
}

pub(super) fn now(_: &Handle, c: &Call) -> Result<Value, String> {
    by(c)?;
    let p: params::CallNow = c.read()?;
    to_value(call::standing_for_device(&p.call, p.seen).ok_or(call::OVER)?)
}

/// What's asked of a talk with the queue while it's on (call/queue.rs).
pub(super) fn queue(engine: &Handle, c: &Call) -> Result<Value, String> {
    by(c)?;
    let p: params::CallQueue = c.read()?;
    call::queue::asked_of(engine, &p).map(|_| Value::Null).map_err(words)
}

pub(super) fn end(_: &Handle, c: &Call) -> Result<Value, String> {
    by(c)?;
    let p: params::CallEnd = c.read()?;
    call::end(&p.call, None);
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::actions::{answer, command_may_ask, local};

    #[test]
    fn a_call_is_yours_alone_to_make() {
        let engine = Handle::for_tests();
        for name in CALLS {
            let ask = json!({ "key": "claude:claude:a", "offer": "v=0", "call": "none", "seen": 0 });
            assert_eq!(answer(&engine, name, ask.clone(), false).unwrap_err(), YOURS_ALONE, "another Mac's agent asked for {name}");
            let agents = From::Command(Some("claude:claude:b".into()));
            for from in [&agents, &From::Command(None)] {
                assert_eq!(local(&engine, from, name, "claude:claude:a", ask.clone()).unwrap_err(), YOURS_ALONE, "{from:?} asked for {name}");
            }
            assert_eq!(command_may_ask(name, &ask).unwrap_err(), YOURS_ALONE, "asked of another Mac by hand: {name}");
        }
        // Asked by a phone, or another Mac's window, it's about its call.
        assert_eq!(answer(&engine, api::CALL_NOW, json!({ "call": "none", "seen": 0 }), true).unwrap_err(), call::OVER);
        assert_eq!(answer(&engine, api::CALL_END, json!({ "call": "none" }), true), Ok(Value::Null));
    }

    #[test]
    fn another_macs_call_is_known_here_by_that_macs_keys() {
        let call = |id: &str, with: &str| json!({ "id": id, "with": with, "name": "Kestrel" });
        let theirs = call("@mini:c1", "@mini:bot:b-1");
        assert_eq!(there(json!({ "with": "bot:b-1", "name": "Kestrel" }), "mini").unwrap(), json!({ "with": "@mini:bot:b-1", "name": "Kestrel" }));
        assert_eq!(there(json!({ "sdp": "v=0", "call": call("c1", "bot:b-1") }), "mini").unwrap(), json!({ "sdp": "v=0", "call": theirs.clone() }));
        assert_eq!(there(json!({ "change": 4, "call": call("c1", "bot:b-1") }), "mini").unwrap(), json!({ "change": 4, "call": theirs }));
        assert_eq!(there(Value::Null, "mini").unwrap(), Value::Null, "hung up");
    }
}
