//! What a linked device asks of this one, as peers.rs's connections hand it over: whether it may
//! (it's linked, `api::REQUESTS` gives it the reach, remote control is on here for what acts, and
//! a boundary group lets it read the session, or one of its windows asks, which is you), the sessions it watches (`api::SESSION_WATCH`),
//! its answer, written for what the device knows, and the line in devices.log each request that
//! acts leaves.

use super::*;

/// Whether a device that asks `method` about a session is sent its side conversations as they
/// change from then on (`Msg::Side`): it asked one, or reads or closes them, as a window showing
/// the session does.
fn follows_sides(method: &str) -> bool {
    use codealong_peer::api;
    [api::SIDE_ASK, api::SIDE_GET, api::SIDE_PAST, api::SIDE_CLOSE, api::SIDE_STOP, api::SIDE_UNQUEUE, api::SIDE_STEER].contains(&method)
}

impl Inner {
    /// Whether a device may read a session here: `yours`, always (your phone, or a window of
    /// another of your Macs, `actions::asked_by_window`); else as a boundary group lets it.
    pub(super) fn may_read_session(&self, yours: bool, key: &str) -> Result<(), String> {
        if yours { return Ok(()); }
        let cfg = self.config()?;
        let (board, archived) = (self.hooks.snapshot)();
        crate::actions::boundary_may_read_in(&cfg, &board, &archived, &crate::actions::From::Device, key)
    }

    pub(super) fn watch_sessions(&self, key: &str, serial: u64, params: Value) -> Result<(), String> {
        let (watching, keys) = {
            let st = self.lock();
            if !Self::is_linked(&st, key) || !st.conns.get(key).is_some_and(|c| c.serial == serial) {
                return Err(format!("{} isn't linked with this device.", self.my_name(&st)));
            }
            let watching = st.linked.iter().find(|l| l.key == key).is_some_and(Linked::watches);
            let keys = codealong_peer::api::params::Keys::deserialize(&params).map(|p| p.keys).unwrap_or_default();
            (watching, keys)
        };
        if !watching && !keys.is_empty() {
            let cfg = self.config()?;
            let (board, archived) = (self.hooks.snapshot)();
            for k in &keys {
                crate::actions::boundary_may_read_in(&cfg, &board, &archived, &crate::actions::From::Device, k)?;
            }
        }
        let mut st = self.lock();
        let linked = Self::is_linked(&st, key);
        match st.conns.get_mut(key) {
            Some(c) if c.serial == serial && linked => { c.watching = keys.into_iter().collect(); Ok(()) }
            _ => Err(format!("{} isn't linked with this device.", self.my_name(&st))),
        }
    }

    /// Runs a linked device's request, after checking it may make it.
    pub(super) fn answer(&self, from: &str, method: &str, params: Value) -> std::result::Result<Value, String> {
        let (linked, watching, control, me, them, knows, notes) = {
            let st = self.lock();
            let watching = st.linked.iter().find(|l| l.key == from).is_some_and(Linked::watches);
            let knows = st.conns.get(from).map(|c| c.knows.clone()).unwrap_or_default();
            let notes = st.conns.get(from).is_some_and(|c| !c.knows.iter().any(|k| k == peerproto::PEER_ITEMS));
            (Self::is_linked(&st, from), watching, st.cfg.remote_control, self.my_name(&st), self.name_of(&st, from), knows, notes)
        };
        if !linked {
            return Err(format!("{me} isn't linked with this device."));
        }
        // Who may ask for what is api::REQUESTS's: reading and listing for any linked device,
        // driving an agent only with remote control on here.
        let acts = codealong_peer::api::reach(method) == Some(codealong_peer::api::Reach::Control);
        if acts && !control {
            return Err(format!("{REMOTE_CONTROL_OFF}{me}; turn it on there in Settings › Devices."));
        }
        // Your other Macs' windows type into this one's terminals and read them as your phone does,
        // once they say their command never asks for that (actions/terminals.rs); one from before
        // would pass on what an agent there asked.
        if crate::actions::TERMINALS_FROM_A_MAC.contains(&method) && !watching && !knows.iter().any(|k| k == peerproto::MAC_TERMINALS) {
            return Err(format!("Update Codealong on {them} to use {me}'s terminals from there."));
        }
        // Running commands for a session (`Run` / `!`) and allowing `Run in your terminal` prompts
        // and schedules' commands from another Mac's windows need `proto::MAC_RUN`, which promises its command never asks
        // for them.
        if !watching && !knows.iter().any(|k| k == peerproto::MAC_RUN) {
            if method == codealong_peer::api::SESSION_RUN {
                return Err(format!("Update Codealong on {them} to run commands on {me} from there."));
            }
            if method == codealong_peer::api::SESSION_ANSWER && crate::actions::is_command_allow(&params) {
                return Err(format!("Update Codealong on {them} to allow commands on {me} from there."));
            }
        }
        // Toggling Accept all from another Mac's windows needs `proto::MAC_ACCEPT_ALL`, which
        // promises its command never asks for it.
        if method == codealong_peer::api::SESSION_ACCEPT_ALL && !watching && !knows.iter().any(|k| k == peerproto::MAC_ACCEPT_ALL) {
            return Err(format!("Update Codealong on {them} to toggle Accept all on {me} from there."));
        }
        // Archiving idle sessions from a bot's ask via another Mac's windows needs
        // `proto::BOT_ARCHIVE`, which promises its command never asks for it.
        if method == codealong_peer::api::BOT_DESKTOP && params.get("archive_ask").is_some() && !watching && !knows.iter().any(|k| k == peerproto::BOT_ARCHIVE) {
            return Err(format!("Update Codealong on {them} to archive sessions from {me}'s bots from there."));
        }
        if method == codealong_peer::api::NOTIFY_ME {
            return self.notify_me(from, watching, params);
        }
        let by_window = !watching && crate::actions::asked_by_window(method, &params, &knows);
        let yours = watching || by_window;
        if by_window {
            let mut st = self.lock();
            if Self::is_linked(&st, from) {
                st.by_window.insert(from.to_string());
            }
        }
        let key = params.get("key").and_then(Value::as_str).unwrap_or_default().to_string();
        // What devices.log says it was about: the session, or the bot a request about one names.
        let about = if key.is_empty() { params.get("bot").or_else(|| params.pointer("/archive_ask/bot_id")).and_then(Value::as_str).map(|b| format!("bot {b}")).unwrap_or_default() } else { key.clone() };
        if follows_sides(method) && !key.is_empty() && knows.iter().any(|k| k == peerproto::SIDES) && self.may_read_session(yours, &key).is_ok() {
            let mut st = self.lock();
            if Self::is_linked(&st, from) {
                st.sides_asked.entry(from.to_string()).or_default().insert(key.clone());
            }
        }
        let started = std::time::Instant::now();
        // An agent return address is always relative to the authenticated connection.
        let mut params = params;
        // So is the Mac whose ear a listening hears with (farear.rs): the one asking.
        if matches!(method, codealong_peer::api::BOT_HOME | codealong_peer::api::BOT_DESKTOP | codealong_peer::api::HELPER_START | codealong_peer::api::AGENT_MESSAGE | codealong_peer::api::HELPER_DONE | codealong_peer::api::SESSION_LISTEN | codealong_peer::api::EAR_START | codealong_peer::api::EAR_STOP) {
            let object = params.as_object_mut().ok_or("Missing agent request.")?;
            object.insert("device".into(), Value::String(short_of(from).to_string()));
            // And only a Mac whose command never says so is believed that its user let it out of a
            // boundary (`proto::LET_OUT`).
            if !knows.iter().any(|k| k == peerproto::LET_OUT) {
                object.remove(crate::actions::LET_OUT);
            }
        }
        // A device that doesn't read what a bot says along a turn of yours gets its pages cut
        // without the updates, which it would show as replies.
        if method == codealong_peer::api::BOT_CONVERSATION {
            let object = params.as_object_mut().ok_or("Missing page request.")?;
            object.insert(crate::actions::WITHOUT_UPDATES.into(), Value::Bool(!knows.iter().any(|k| k == peerproto::BOT_ALONG)));
        }
        let mut got = (self.hooks.answer)(method, params, yours);
        if let Ok(v) = &mut got {
            if !peerfeed::knows_every_harness(&knows) {
                peerfeed::for_knows(v, &knows);
            }
            if notes && (method == codealong_peer::api::SESSION_PAGE || method == codealong_peer::api::SESSION_NEWER) {
                peerfeed::peer_items_as_notes(v);
            }
            if method == codealong_peer::api::BOT_CONVERSATION && !knows.iter().any(|k| k == peerproto::BOT_ASKS) {
                peerfeed::bot_conversation_for_older(v);
            }
        }
        if acts {
            audit(&them, short_of(from), method, &about, &got, started.elapsed());
        }
        got
    }
}

/// Every request that acts on a session here from another device, what it was, how it went and
/// how long it took (the device stops waiting after a while: codealong-peer's `ACT_WAIT`), in
/// devices.log. The prompt itself isn't written down.
fn audit(from: &str, short: &str, method: &str, key: &str, got: &std::result::Result<Value, String>, took: std::time::Duration) {
    let took = format!("{:.1} s", took.as_secs_f64());
    let outcome = match got {
        Ok(_) => format!("done in {took}"),
        Err(e) => format!("refused after {took}: {e}"),
    };
    log_device(&format!("{} {from} ({short}) {method} {key}: {outcome}\n", crate::perf::stamp()));
}
