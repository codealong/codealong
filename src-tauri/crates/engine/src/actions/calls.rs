//! Calls from your phone (call.rs): who one would be with, its start, how it stands and its end. The
//! phone has the microphone and the voice; this Mac tells whoever's called what you say, as it does
//! on a call from its own window. Only a phone asks: another Mac calls its own sessions from its
//! windows, and an agent never turns a microphone on.

use serde_json::Value;

use super::{params, to_value, Call, From};
use crate::call::{self, By};
use crate::engine::Handle;
use crate::util::words;

const PHONES_ALONE: &str = "A call from another device is your phone's to make.";

/// The command never calls: an agent may have typed it.
pub(super) fn from_the_phone(_: &Value) -> Result<(), String> {
    Err(PHONES_ALONE.into())
}

fn asked_by_phone(c: &Call) -> Result<(), String> {
    match c.from {
        From::Phone => Ok(()),
        _ => Err(PHONES_ALONE.into()),
    }
}

pub(super) fn plan(engine: &Handle, c: &Call) -> Result<Value, String> {
    asked_by_phone(c)?;
    to_value(call::plan_here(engine, c.key, By::Phone).map_err(words)?)
}

pub(super) fn start(engine: &Handle, c: &Call) -> Result<Value, String> {
    asked_by_phone(c)?;
    let p: params::CallStart = c.read()?;
    to_value(call::start(engine, c.key, By::Phone, &p.offer).map_err(words)?)
}

pub(super) fn now(_: &Handle, c: &Call) -> Result<Value, String> {
    asked_by_phone(c)?;
    let p: params::CallNow = c.read()?;
    to_value(call::standing_for_phone(&p.call, p.seen).ok_or("That call is over.")?)
}

pub(super) fn end(_: &Handle, c: &Call) -> Result<Value, String> {
    asked_by_phone(c)?;
    let p: params::CallEnd = c.read()?;
    call::end(&p.call, None);
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::actions::{answer, local, From};
    use crate::engine::Handle;
    use codealong_peer::api;

    #[test]
    fn a_call_is_the_phones_to_make() {
        let engine = Handle::for_tests();
        for name in [api::CALL_PLAN, api::CALL_START, api::CALL_NOW, api::CALL_END] {
            let ask = json!({ "key": "claude:claude:a", "offer": "v=0", "call": "none", "seen": 0 });
            assert!(answer(&engine, name, ask.clone(), false).is_err(), "another Mac asked for {name}");
            for from in [From::Command(None), From::Here] {
                assert_eq!(local(&engine, &from, name, "claude:claude:a", ask.clone()).unwrap_err(), super::PHONES_ALONE, "{from:?} asked for {name}");
            }
        }
        // Asked by one, it's about its call.
        assert_eq!(answer(&engine, api::CALL_NOW, json!({ "call": "none", "seen": 0 }), true).unwrap_err(), "That call is over.");
        assert_eq!(answer(&engine, api::CALL_END, json!({ "call": "none" }), true), Ok(serde_json::Value::Null));
    }
}
