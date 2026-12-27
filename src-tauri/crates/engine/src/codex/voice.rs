//! A call's voice (call.rs), on a ChatGPT plan: Codex's app-server starts one on a thread
//! (`thread/realtime/start`), its audio going straight between the window that has the microphone
//! and OpenAI over WebRTC, and the app-server only passing on the offer and its answer.
//!
//! Tried on codex-cli 0.177.3, signed in with ChatGPT and with no API key (2026-12-25, once through
//! this module), the whole of it marked experimental in Codex's schema and in none of its docs:
//!
//! - It takes `capabilities.experimentalApi` at `initialize`. Protocol `v3` is the full-duplex
//!   voice. The answer to the offer comes as a `thread/realtime/sdp` notification, 0.5 to 0.7 s on.
//! - What you ask it to do comes as a `handoff_request` item (`thread/realtime/itemAdded`) with
//!   your words. It's meant for the thread's own agent: even with `clientManagedHandoffs`, which
//!   only keeps that agent's answer from being spoken, Codex starts a turn on it. So the thread is
//!   a throwaway one, and each turn it begins is interrupted as it does (10 to 33 ms).
//! - `thread/realtime/appendSpeech` has it say something, whether or not you asked: in its own
//!   words, shorter, never word for word.
//! - `prompt` goes to OpenAI as the voice's instructions, and it goes by none of them: told in it who
//!   it was and what was going on, it said it was ChatGPT all the same (0.180.0, 2026-12-26, twice).
//!   The same words as a `developer` item of `initialItems` it does go by. Those take 128 items
//!   and 8,192 tokens in all, by Codex's own count (four bytes to one), and v3 alone has them.
//! - `thread/realtime/appendText` as a `developer` item gives it more to go by on the way, which it
//!   says nothing of by itself (0.180.0, 2026-12-27, a talk with made-up rows of a queue, twelve
//!   things said by a recorded voice): asked about a row it was told of so, it answered from that; and
//!   each of the nine things it was told to pass on ("next", "merge it", "wait, cancel that") came as a
//!   `handoff_request` 0.8 to 1.9 s after the words ended, the three questions it could answer not at all.
//! - What you say is written as you say it (`transcript/delta`), its first word about 1.4 s after you
//!   begin, and passed on 0.4 to 0.8 s after its last.
//! - Talking over it stops it. Silence is billed as talk is (`session.usage.updated` counts the
//!   time connected), and a session is over after two hours (`session.started`'s `expires_at`).

use std::path::Path;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};

use super::{appserver, Codex};
use crate::call::{Dial, Heard, Line};
use crate::config::AccountCfg;
use crate::rpc::{self, Failure};

/// How long Codex has to answer each thing asked of it as a call starts, the voice's own answer to
/// the window's offer among them.
const START: Duration = Duration::from_secs(20);
/// How long it has to take what it's given to say, and to be told the call is over.
const SAY: Duration = Duration::from_secs(5);
const STOP: Duration = Duration::from_secs(2);

/// How much a voice can be told before a call: what Codex takes, by its count (module header).
const TOLD_BYTES: usize = 8_192 * 4;

/// What the thread's own agent is told: it's never to answer, for the moment before it's
/// interrupted.
const NOT_YOU: &str = "This thread only carries a voice. Do nothing and use no tools: something else answers for you. Reply with only a dash.";

struct Realtime {
    client: rpc::Client,
    thread: String,
}

impl Line for Realtime {
    fn say(&self, text: &str) -> Result<()> {
        ask(&self.client, "thread/realtime/appendSpeech", json!({ "threadId": self.thread, "text": text }), SAY).map(|_| ())
    }

    fn tell(&self, text: &str) -> Result<()> {
        ask(&self.client, "thread/realtime/appendText", json!({ "threadId": self.thread, "role": "developer", "text": text }), SAY).map(|_| ())
    }

    fn hang_up(&self) {
        // Its process goes with the line whether or not it answers.
        let _ = self.client.request("thread/realtime/stop", json!({ "threadId": self.thread }), Some(STOP));
    }
}

/// What a line Codex wrote comes to.
#[derive(Debug, PartialEq)]
enum Wrote {
    Heard(Heard),
    /// The answer to the window's offer.
    Answer(String),
    /// The thread's own agent began this turn, which is to be interrupted.
    Began(String),
}

/// What `line` says of `thread`'s call; nothing for the rest of what an app-server writes, or
/// another thread's.
fn read(line: &Value, thread: &str) -> Option<Wrote> {
    let p = line.get("params")?;
    if p["threadId"].as_str() != Some(thread) {
        return None;
    }
    let text = |key: &str| p[key].as_str().unwrap_or_default().to_string();
    let mine = p["role"].as_str() == Some("user");
    Some(match line["method"].as_str()? {
        "thread/realtime/sdp" => Wrote::Answer(text("sdp")),
        "thread/realtime/started" => Wrote::Heard(Heard::Connected),
        "thread/realtime/transcript/delta" => Wrote::Heard(Heard::Saying { mine, more: text("delta") }),
        "thread/realtime/transcript/done" => Wrote::Heard(Heard::Said { mine, text: text("text") }),
        "thread/realtime/itemAdded" if p.pointer("/item/type").and_then(Value::as_str) == Some("handoff_request") => {
            Wrote::Heard(Heard::Asked(p.pointer("/item/input_transcript")?.as_str()?.trim().to_string()))
        }
        "thread/realtime/error" => Wrote::Heard(Heard::Over(Some(text("message")))),
        // "requested" is ours.
        "thread/realtime/closed" => Wrote::Heard(Heard::Over(p["reason"].as_str().filter(|r| *r != "requested").map(String::from))),
        "turn/started" => Wrote::Began(p.pointer("/turn/id")?.as_str()?.to_string()),
        _ => return None,
    })
}

/// What of `text` a voice can be told: its start, where it's more than Codex takes, which would
/// refuse the call.
fn told(text: &str) -> &str {
    &text[..text.floor_char_boundary(TOLD_BYTES)]
}

fn ask(client: &rpc::Client, method: &str, params: Value, wait: Duration) -> Result<Value> {
    client.request(method, params, Some(wait)).map_err(|e| match e {
        Failure::Timeout => anyhow!("Codex didn't answer in time."),
        Failure::Closed(said) if said.is_empty() => anyhow!("Codex stopped."),
        Failure::Closed(said) => anyhow!("Codex stopped: {}", crate::util::truncate(&said.join(" "), 300)),
        Failure::Refused(e) => anyhow!("Codex: {}", e["message"].as_str().unwrap_or("unknown error")),
        Failure::Write(e) => e.into(),
    })
}

/// `dial`, with the app-server `cmd` runs, its thread in `cwd`.
fn dial_with(cmd: std::process::Command, cwd: &Path, dial: &Dial, on: Box<dyn Fn(Heard) + Send + Sync>) -> Result<(Realtime, String)> {
    let thread: Arc<OnceLock<String>> = Arc::default();
    let (answered, answer) = channel::<std::result::Result<String, String>>();
    let hears = {
        let thread = thread.clone();
        move |link: &rpc::Link, heard: rpc::Heard<'_>| match heard {
            rpc::Heard::Line(line) => {
                let Some(wrote) = thread.get().and_then(|t| read(line, t)) else { return };
                take(link, wrote, thread.get().map_or("", String::as_str), &answered, &on);
            }
            rpc::Heard::Closed(_) => {
                let _ = answered.send(Err("Codex stopped.".into()));
                on(Heard::Over(Some("Codex stopped".into())));
            }
        }
    };
    let client = rpc::Client::spawn(cmd, rpc::Stderr::Tail, rpc::Wire::Bare, hears).context(appserver::NOT_STARTED)?;
    ask(&client, appserver::INITIALIZE, appserver::experimental_hello(), START)?;
    client.notify(appserver::INITIALIZED, Value::Null)?;
    let started = ask(&client, "thread/start", json!({ "cwd": cwd, "ephemeral": true, "sandbox": "read-only", "approvalPolicy": "never", "developerInstructions": NOT_YOU }), START)?;
    let id = started.pointer("/thread/id").and_then(Value::as_str).ok_or_else(|| anyhow!("Codex made no thread for the call."))?.to_string();
    let _ = thread.set(id.clone());
    let params = json!({
        "threadId": id,
        "version": "v3",
        "outputModality": "audio",
        "transport": { "type": "webrtc", "sdp": dial.offer },
        "clientManagedHandoffs": true,
        "includeStartupContext": false,
        // Not in place of what it's told: without one Codex sends instructions of its own.
        "prompt": "",
        "initialItems": [{ "role": "developer", "text": told(&dial.prompt) }],
    });
    ask(&client, "thread/realtime/start", params, START)?;
    match answer.recv_timeout(START) {
        Ok(Ok(sdp)) => Ok((Realtime { client, thread: id }, sdp)),
        Ok(Err(why)) => bail!("The voice couldn't start: {}", why.trim_end_matches('.')),
        Err(_) => bail!("The voice didn't answer in time."),
    }
}

fn take(link: &rpc::Link, wrote: Wrote, thread: &str, answered: &Sender<std::result::Result<String, String>>, on: &(dyn Fn(Heard) + Send + Sync)) {
    match wrote {
        Wrote::Answer(sdp) => {
            let _ = answered.send(Ok(sdp));
        }
        Wrote::Began(turn) => {
            // Its answer comes back as a line, which `read` passes over. One that can't be written
            // is a process that's stopping, which says so itself.
            let _ = link.send(&rpc::request_line(format!("interrupt-{turn}"), "turn/interrupt", json!({ "threadId": thread, "turnId": turn })));
        }
        Wrote::Heard(heard) => {
            // Before the voice has answered, why it won't is what the start says.
            if let Heard::Over(why) = &heard {
                let _ = answered.send(Err(why.clone().unwrap_or_else(|| "it was closed".into())));
            }
            on(heard);
        }
    }
}

impl crate::harness::Voices for Codex {
    fn speaks(&self) -> bool {
        true
    }

    fn audio_goes_to(&self) -> &'static str {
        "OpenAI"
    }

    fn dial(&self, account: &AccountCfg, ask: &Dial, on: Box<dyn Fn(Heard) + Send + Sync>) -> Result<(Box<dyn Line>, String)> {
        // A folder of its own, with nothing in it for the thread's agent to read.
        let cwd = crate::config::support_dir().join("calls");
        std::fs::create_dir_all(&cwd)?;
        let cmd = appserver::app_server_of(&appserver::newest_codex_binary(), &account.home_path())?;
        let (line, answer) = dial_with(cmd, &cwd, ask, on)?;
        Ok((Box::new(line), answer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// As codex-cli 0.177.3 wrote them on a call (2026-12-25), its ids shortened.
    #[test]
    fn what_codex_writes_of_a_call_is_read() {
        let at = |line: Value| read(&line, "t1");
        assert_eq!(at(json!({"method":"thread/realtime/started","params":{"threadId":"t1","realtimeSessionId":"r1","version":"v3"}})), Some(Wrote::Heard(Heard::Connected)));
        assert_eq!(at(json!({"method":"thread/realtime/sdp","params":{"threadId":"t1","sdp":"v=0"}})), Some(Wrote::Answer("v=0".into())));
        assert_eq!(at(json!({"method":"thread/realtime/transcript/delta","params":{"threadId":"t1","role":"user","delta":" Hey"}})), Some(Wrote::Heard(Heard::Saying { mine: true, more: " Hey".into() })));
        assert_eq!(at(json!({"method":"thread/realtime/transcript/done","params":{"threadId":"t1","role":"assistant","text":" I’ll check."}})), Some(Wrote::Heard(Heard::Said { mine: false, text: " I’ll check.".into() })));
        let handoff = json!({"method":"thread/realtime/itemAdded","params":{"threadId":"t1","item":{"type":"handoff_request","handoff_id":"i1","item_id":"i1","input_transcript":"Which of my agents waits on me ","active_transcript":[{"role":"user","text":" Which of my agents waits on me "}]}}});
        assert_eq!(at(handoff), Some(Wrote::Heard(Heard::Asked("Which of my agents waits on me".into()))));
        assert_eq!(at(json!({"method":"turn/started","params":{"threadId":"t1","turn":{"id":"u1","status":"inProgress"}}})), Some(Wrote::Began("u1".into())));
        assert_eq!(at(json!({"method":"thread/realtime/closed","params":{"threadId":"t1","reason":"requested"}})), Some(Wrote::Heard(Heard::Over(None))));
        assert_eq!(at(json!({"method":"thread/realtime/closed","params":{"threadId":"t1","reason":"expired"}})), Some(Wrote::Heard(Heard::Over(Some("expired".into())))));
        // Another thread's, and what isn't the call's.
        assert_eq!(read(&json!({"method":"turn/started","params":{"threadId":"t2","turn":{"id":"u1"}}}), "t1"), None);
        assert_eq!(at(json!({"method":"account/rateLimits/updated","params":{}})), None);
        assert_eq!(at(json!({"id":"interrupt-u1","result":{}})), None);
    }

    #[test]
    fn a_voice_is_told_no_more_than_codex_takes() {
        assert_eq!(told("You are “Northwind”."), "You are “Northwind”.");
        let long = told(&"“".repeat(TOLD_BYTES)).len();
        assert!(long <= TOLD_BYTES && long > TOLD_BYTES - 3);
    }

    /// A shell that answers as an app-server does, each line it's sent kept in `heard`.
    #[cfg(unix)]
    fn stand_in(heard: &Path, to_start: &str) -> std::process::Command {
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=${{line#*\"id\":}}; id=${{id%%,*}}; case "$line" in
*'"initialize"'*) echo "{{\"id\":$id,\"result\":{{}}}}";;
*'"thread/start"'*) echo "{{\"id\":$id,\"result\":{{\"thread\":{{\"id\":\"t1\"}}}}}}";;
*'"thread/realtime/start"'*) {to_start};;
*'"thread/realtime/appendSpeech"'*) echo "{{\"id\":$id,\"result\":{{}}}}";;
esac; done"#
        );
        let mut cmd = std::process::Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", &script, "sh"]).arg(heard);
        cmd
    }

    #[cfg(unix)]
    #[test]
    fn a_call_is_answered_and_the_threads_own_agent_kept_quiet() {
        let dir = crate::store::test_dir("codex-voice-call");
        let heard = dir.join("heard");
        let start = r#"echo "{\"id\":$id,\"result\":{}}"; echo '{"method":"thread/realtime/started","params":{"threadId":"t1","version":"v3"}}'; echo '{"method":"thread/realtime/sdp","params":{"threadId":"t1","sdp":"answer"}}'; echo '{"method":"thread/realtime/itemAdded","params":{"threadId":"t1","item":{"type":"handoff_request","input_transcript":"Run the tests"}}}'; echo '{"method":"turn/started","params":{"threadId":"t1","turn":{"id":"u1"}}}'"#;
        let got: Arc<Mutex<Vec<Heard>>> = Arc::default();
        let on = { let got = got.clone(); move |h| got.lock().unwrap().push(h) };
        let dial = Dial { offer: "offer".into(), prompt: "You are a voice.".into() };
        let (line, answer) = dial_with(stand_in(&heard, start), &dir, &dial, Box::new(on)).unwrap();
        assert_eq!(answer, "answer");
        // Its lines are read in order, so by the answer to the first thing it's given to say the rest
        // is in, and by the answer to the second it has what was written of that: the interrupt.
        line.say("Kestrel passed.").unwrap();
        line.say("So did Atlas.").unwrap();
        assert_eq!(got.lock().unwrap()[..2], [Heard::Connected, Heard::Asked("Run the tests".into())]);
        let wrote = std::fs::read_to_string(&heard).unwrap();
        let sent = |method: &str| wrote.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).find(|l| l["method"] == method).unwrap_or_else(|| panic!("{method} wasn't asked:\n{wrote}"));
        assert_eq!(sent("initialize")["params"]["capabilities"]["experimentalApi"], true);
        assert_eq!((&sent("thread/start")["params"]["ephemeral"], &sent("thread/start")["params"]["sandbox"]), (&json!(true), &json!("read-only")));
        let started = sent("thread/realtime/start");
        assert_eq!((&started["params"]["transport"], &started["params"]["clientManagedHandoffs"]), (&json!({ "type": "webrtc", "sdp": "offer" }), &json!(true)));
        // What it's told is where it goes by it: `prompt` isn't.
        assert_eq!((&started["params"]["initialItems"], &started["params"]["prompt"]), (&json!([{ "role": "developer", "text": "You are a voice." }]), &json!("")));
        assert_eq!(sent("turn/interrupt")["params"], json!({ "threadId": "t1", "turnId": "u1" }));
        assert_eq!(sent("thread/realtime/appendSpeech")["params"]["text"], "Kestrel passed.");
    }

    #[cfg(unix)]
    #[test]
    fn a_voice_that_wont_start_says_why() {
        let dir = crate::store::test_dir("codex-voice-refused");
        let dial = Dial { offer: "offer".into(), prompt: String::new() };
        let refused = |to_start: &str| dial_with(stand_in(&dir.join("heard"), to_start), &dir, &dial, Box::new(|_| {})).err().unwrap().to_string();
        assert_eq!(refused(r#"echo "{\"id\":$id,\"error\":{\"code\":-1,\"message\":\"realtime conversation requires API key auth\"}}""#), "Codex: realtime conversation requires API key auth");
        assert_eq!(refused(r#"echo "{\"id\":$id,\"result\":{}}"; echo '{"method":"thread/realtime/error","params":{"threadId":"t1","message":"usage limit reached."}}'"#), "The voice couldn't start: usage limit reached");
    }
}
