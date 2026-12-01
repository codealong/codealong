//! Desktop-app half of `codealong board show|move|arrange` (boards.rs): asks the main Tauri
//! webview window to work out a board's Kanban/Canvas layout and receives its answer back.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, OnceLock};

use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager};

use crate::boards::{Ask, WAIT};

#[derive(Default)]
struct Asks {
    last: u64,
    waiting: HashMap<u64, Sender<Result<Value, String>>>,
}

impl Asks {
    fn open(&mut self) -> (u64, Receiver<Result<Value, String>>) {
        self.last += 1;
        let (tx, rx) = channel();
        self.waiting.insert(self.last, tx);
        (self.last, rx)
    }

    /// Hands an answer to the request it's for; false when nothing waits for it any more.
    fn answer(&mut self, id: u64, answer: Result<Value, String>) -> bool {
        self.waiting.remove(&id).is_some_and(|tx| tx.send(answer).is_ok())
    }
}

fn asks() -> &'static Mutex<Asks> {
    static ASKS: OnceLock<Mutex<Asks>> = OnceLock::new();
    ASKS.get_or_init(Default::default)
}

/// Asks the main window about the board `board` (an id) in `project`, and waits for its answer.
pub fn ask(app: &AppHandle, board: String, project: String, ask: Ask) -> Result<Value, String> {
    if app.get_webview_window("main").is_none() {
        return Err("Codealong's main window is gone, and it works boards out.".into());
    }
    let (id, rx) = asks().lock().map_err(|_| "Codealong's board requests are stuck.".to_string())?.open();
    let sent = app.emit_to("main", "board-ask", serde_json::json!({ "id": id, "board": board, "project": project, "ask": ask }));
    let got = sent.ok().and_then(|_| rx.recv_timeout(WAIT).ok());
    if let Ok(mut asks) = asks().lock() {
        asks.waiting.remove(&id);
    }
    got.unwrap_or_else(|| Err("Codealong's main window didn't answer in time. Ask again once it's open.".into()))
}

/// The main window's answer to a request (lib.rs `board_answer`).
pub fn answer(id: u64, answer: Result<Value, String>) {
    if let Ok(mut asks) = asks().lock() {
        asks.answer(id, answer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_answer_goes_to_the_request_it_is_for_once() {
        let mut asks = Asks::default();
        let (one, first) = asks.open();
        let (two, second) = asks.open();
        assert!(asks.answer(two, Ok(json!(2))));
        assert_eq!(second.try_recv().unwrap(), Ok(json!(2)));
        assert!(first.try_recv().is_err());
        assert!(!asks.answer(two, Ok(json!(3))));
        assert!(asks.answer(one, Err("no".into())));
        assert_eq!(first.try_recv().unwrap(), Err("no".to_string()));
    }

    #[test]
    fn an_answer_nothing_waits_for_goes_nowhere() {
        let mut asks = Asks::default();
        let (id, rx) = asks.open();
        drop(rx);
        assert!(!asks.answer(id, Ok(Value::Null)));
        assert!(asks.waiting.is_empty());
    }
}
