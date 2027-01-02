//! Embedded and remote terminal call handlers (`calls.rs`): listing a session's terminals,
//! opening shells or commands, watching frames, typing/pasting, resizing, theming, copying and
//! closing. All but the list are Codealong's own windows' to ask, of a terminal here as of another
//! Mac's (`windows_own`): the command is refused the same.

use serde_json::Value;

use crate::util::{self, words};
use crate::{api, remote_terminals, terminals, views};

use super::{windows_own, Ctx};

pub(super) fn list(c: &Ctx, key: String) -> Result<Vec<terminals::Glance>, String> {
    if remote_terminals::is_theirs(&key) {
        return remote_terminals::list(&c.engine, &c.peers, &key);
    }
    Ok(terminals::glances().remove(&key).unwrap_or_default())
}

pub(super) fn open(c: &Ctx, key: String, folder: String, command: Option<String>, size: Option<terminals::Size>, theme: Option<terminals::Theme>) -> Result<terminals::Glance, String> {
    windows_own(c, api::TERMINAL_OPEN, &Value::Null)?;
    if remote_terminals::is_theirs(&key) {
        if command.is_some() {
            return Err("Run it on the machine the session runs on.".into());
        }
        return remote_terminals::open(&c.engine, &c.peers, &key, size);
    }
    if !key.is_empty() && c.engine.find_session(&key).is_none() {
        return Err("Codealong doesn't list that session.".into());
    }
    let dir = crate::launch::folder_of_file(&util::expand(&folder)).map_err(words)?;
    // A shell closes when it exits, as a tab does; a command stays to say how it ended.
    let close_on_exit = command.is_none();
    let opened = terminals::open(terminals::Open { session: key.clone(), folder: dir, command, size, theme, close_on_exit, ..Default::default() })?;
    if key.is_empty() {
        views::show(serde_json::json!({ "kind": "terminal", "id": opened.id, "wait": false }));
    }
    Ok(opened)
}

pub(super) fn watch(c: &Ctx, id: String, on: bool, window_label: Option<String>) -> Result<(), String> {
    windows_own(c, api::TERMINAL_WATCH, &Value::Null)?;
    let window = window_label.as_deref().unwrap_or("main");
    if remote_terminals::is_theirs(&id) {
        return remote_terminals::watch(&c.engine, &c.peers, &id, window, on);
    }
    terminals::watch(&id, window, on)
}

pub(super) fn input(c: &Ctx, id: String, inputs: Vec<terminals::Input>) -> Result<(), String> {
    windows_own(c, api::TERMINAL_INPUT, &Value::Null)?;
    if remote_terminals::is_theirs(&id) {
        return remote_terminals::input(&c.engine, &c.peers, &id, inputs);
    }
    terminals::input(&id, inputs)
}

pub(super) fn paste(c: &Ctx, id: String, text: String, force: bool) -> Result<bool, String> {
    windows_own(c, api::TERMINAL_INPUT, &Value::Null)?;
    if remote_terminals::is_theirs(&id) {
        return remote_terminals::paste(&c.engine, &c.peers, &id, text, force);
    }
    terminals::paste(&id, text, force)
}

pub(super) fn resize(c: &Ctx, id: String, size: terminals::Size) -> Result<(), String> {
    windows_own(c, api::TERMINAL_RESIZE, &Value::Null)?;
    if remote_terminals::is_theirs(&id) {
        return remote_terminals::resize(&c.engine, &c.peers, &id, size);
    }
    terminals::resize(&id, size)
}

pub(super) fn theme(c: &Ctx, id: String, theme: terminals::Theme) -> Result<(), String> {
    windows_own(c, api::TERMINAL_WATCH, &Value::Null)?;
    if remote_terminals::is_theirs(&id) {
        return Ok(());
    }
    terminals::theme(&id, theme)
}

pub(super) fn copy(c: &Ctx, id: String) -> Result<Option<String>, String> {
    windows_own(c, api::TERMINAL_READ, &Value::Null)?;
    if remote_terminals::is_theirs(&id) {
        return remote_terminals::read(&c.engine, &c.peers, &id, false);
    }
    terminals::copy(&id)
}

pub(super) fn text(c: &Ctx, id: String) -> Result<String, String> {
    windows_own(c, api::TERMINAL_READ, &Value::Null)?;
    if remote_terminals::is_theirs(&id) {
        return remote_terminals::read(&c.engine, &c.peers, &id, true).map(Option::unwrap_or_default);
    }
    terminals::text(&id)
}

pub(super) fn close(c: &Ctx, id: String) -> Result<(), String> {
    windows_own(c, api::TERMINAL_CLOSE, &Value::Null)?;
    if remote_terminals::is_theirs(&id) {
        return remote_terminals::close(&c.engine, &c.peers, &id);
    }
    terminals::close(&id)
}
