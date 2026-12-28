//! A session its agent doesn't hold any more while the agent itself goes on. claude-agent-acp runs
//! a `claude` for each session it holds; once one's process has ended (killed, crashed), it fails
//! the turn that process was taking, forgets the session, and answers every request about it after
//! `Resource not found`, though the conversation is saved as ever and `session/resume` picks it up
//! again (`.claude/rules/acp.md`). It says nothing of one that ended between turns, so Codealong
//! hears of it only as it next asks something of the session. So:
//!
//! - a turn whose own process ended under it was cut off, as one whose agent ended is
//!   (`ended_under`), and is told to carry on (reconnect.rs);
//! - a prompt the agent refused for not holding its session never ran, so the session is picked up
//!   again and the prompt goes once more (`send_again`), and so does a switch of its model, effort
//!   or mode (`again`). Only while nothing was heard of the agent in the turn (`answered`): the
//!   protocol's error is for anything that isn't there, and a prompt under way never runs twice;
//! - a session whose process ended by itself stays with its adapter, which turns down every prompt
//!   and hands it back as it is when it's picked up. It's closed there, so the next message picks it
//!   up afresh, and the prompt, which may have got to the process, is yours to send again
//!   (`give_up`).
//!
//! However it's picked up, it's put back in the mode it was in first (`modes.rs`).
//!
//! The adapter writes why a process ended only in its own log, among all else and with no time, so
//! the server's log gets it too as Codealong finds the session gone (`forget`).

use std::path::Path;

use anyhow::{anyhow, Result};
use serde_json::{json, Value};

use super::queue::{self, QueueAuthor, StartingPrompt};
use super::remember::note_queue_and_turn_locked;
use super::turn::{send_prompt, TurnStepOutcome};
use super::{current, handover, load, lock_turn_sync, log_path, notify, release, resume_cwd, slot, state, Agent, Change, Claim, TurnMark};
use crate::config::AccountCfg;

/// The protocol's error for a request about a session, or anything else, its agent doesn't have.
const NOT_FOUND: i64 = -32002;
/// How much of the end of an agent's log is looked through for why a session's process ended.
const LOG_READ: u64 = 256 * 1024;

/// What an agent refused a request with, its JSON-RPC `error`, said by its message. One for not
/// holding the session says so in words of ours: the protocol's name no session.
#[derive(Debug)]
pub(super) struct Refused(pub(super) Value);

impl Refused {
    /// Not for a file or anything else a prompt names, which the error gives by its `uri`.
    fn not_held(&self) -> bool {
        self.0.get("code").and_then(Value::as_i64) == Some(NOT_FOUND) && self.0.pointer("/data/uri").is_none()
    }
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.not_held() {
            return f.write_str("Its agent doesn't have this session any more.");
        }
        f.write_str(self.0.get("message").and_then(Value::as_str).unwrap_or("error"))
    }
}

impl std::error::Error for Refused {}

/// Whether a request failed because its agent doesn't hold the session it was about.
pub(super) fn not_held(e: &anyhow::Error) -> bool {
    e.downcast_ref::<Refused>().is_some_and(Refused::not_held)
}

/// Marks session `id` as one `ag` doesn't hold, so its next use picks it up again, and says so in
/// the server's log the first time, with why its process ended.
pub(super) fn forget(ag: &Agent, id: &str) {
    let mut lost = Vec::new();
    {
        let mut st = state();
        if !current(&st, &ag.account, &ag.client) {
            return;
        }
        for (key, h) in st.sessions.iter_mut().filter(|(_, h)| h.account == ag.account && h.id == id) {
            if h.loaded { lost.push(key.clone()); }
            (h.loaded, h.held) = (false, false);
        }
    }
    for key in lost {
        eprintln!("{} codealong: {}", crate::perf::stamp(), end_line(&log_path(&ag.account), &key, id));
    }
}

/// The server's line about session `key`, which its agent doesn't hold any more: what the agent's
/// `log` last says ended its process. That may be of an earlier time, as the log outlives the agent
/// and a process that ended by itself isn't in it.
fn end_line(log: &Path, key: &str, id: &str) -> String {
    let at = crate::util::tilde(log);
    let acp = release::harness_of(key).and_then(|h| slot::above().acp(h));
    let why = acp.zip(crate::util::read_last(log, LOG_READ).ok()).and_then(|(acp, tail)| {
        String::from_utf8_lossy(&tail.bytes).lines().rev().find_map(|line| acp.end_logged(line, id)).map(String::from)
    });
    match why {
        Some(why) => format!("{key} isn't open in its agent any more. {at} last says of it: {why}"),
        None => format!("{key} isn't open in its agent any more. {at} doesn't say why."),
    }
}

/// Does `f` again, once, when its agent answered that it doesn't hold the session: marked so as the
/// answer came (`Agent::request_if`), the session is picked up again first.
pub(super) fn again<T>(f: impl Fn() -> Result<T>) -> Result<T> {
    f().or_else(|e| if not_held(&e) { f() } else { Err(e) })
}

/// Whether a turn ended because its session's own process did, its agent going on: cut off partway,
/// as a turn whose agent ended is. The session isn't held any more, and `r` says what happened in
/// place of the adapter's advice to start a new one.
pub(super) fn ended_under(ag: &Agent, key: &str, id: &str, r: &mut Result<Value>) -> bool {
    let ended = r.as_ref().is_err_and(|e| said_by(key, e, |acp, error| acp.session_ended(error)));
    if ended {
        forget(ag, id);
        *r = Err(anyhow!("Its agent stopped."));
    }
    ended
}

/// Whether session `key`'s adapter refused with `e`, and `says` so of it.
fn said_by(key: &str, e: &anyhow::Error, says: impl FnOnce(&dyn crate::harness::Acp, &Value) -> bool) -> bool {
    let acp = release::harness_of(key).and_then(|h| slot::above().acp(h));
    acp.zip(e.downcast_ref::<Refused>()).is_some_and(|(acp, refused)| says(acp, &refused.0))
}

/// How a turn went whose prompt was answered (`sent`): as it was, unless the agent had lost the
/// session before the prompt ran.
pub(super) fn answered(ag: &Agent, key: &str, text: &str, author: Option<QueueAuthor>, sent: TurnStepOutcome) -> Option<TurnStepOutcome> {
    match &sent.4 {
        Err(e) if not_held(e) && !sent.1.is_heard() => send_again(ag, key, text, author, sent),
        Err(e) if said_by(key, e, |acp, error| acp.session_over(error)) => Some(give_up(ag, key, text, author, sent)),
        _ => Some(sent),
    }
}

/// A prompt refused because the session's process had ended by itself, its adapter holding on to
/// the session (`Acp::session_over`): closes it there, and gives you yours back to send again, since
/// nothing says whether it got to the process. So another agent isn't told that its message wasn't
/// taken in (`queue/unread.rs`): it may have been.
fn give_up(ag: &Agent, key: &str, text: &str, author: Option<QueueAuthor>, refused: TurnStepOutcome) -> TurnStepOutcome {
    let (id, turn, began, req_id, _) = refused;
    if ag.can("close") {
        let _ = release::send_close(ag, &id);
    }
    forget(ag, &id);
    if queue::is_user(&queue::make_as(text.to_string(), author)) {
        give_back(key, text, author, &turn);
        queue::resolve_starting_failed(key, &turn);
    }
    (id, turn, began, req_id, Err(anyhow!("Its agent's process had ended, so the last message may not have reached it.")))
}

/// A prompt its agent refused (`refused`) for not holding the session, which it so never ran: picks
/// the session up again and sends the prompt once more, in the same turn, which a Stop meanwhile
/// ends as it does any whose session is being picked up. Where that can't be, the prompt goes back
/// to the reply box. Returns how the turn went; None once it's no longer this one's to end.
fn send_again(ag: &Agent, key: &str, text: &str, author: Option<QueueAuthor>, refused: TurnStepOutcome) -> Option<TurnStepOutcome> {
    let (id, turn, began, req_id, r) = refused;
    forget(ag, &id);
    let Some(cwd) = reopen(ag, key, text, author, &turn, began) else {
        queue::resolve_starting_failed(key, &turn);
        let r = if turn.is_cancelled() { Ok(json!({ "stopReason": "cancelled" })) } else { r };
        return Some((id, turn, began, req_id, r));
    };
    notify(Change::Board);
    let account = crate::config::current().ok().and_then(|c| c.accounts.iter().find(|a| a.name == ag.account).cloned());
    if let Err(e) = pick_up(ag, key, &id, &cwd, account.as_ref()) {
        if handover::abort_pickup_for_handover(key, &ag.account, &turn) || !turn.try_send(false) {
            return None;
        }
        // Answered, and never run: with its claim left open, an agent that ended as it was asked
        // to pick the session up would have the turn told to carry on (`run_turn_loop` `closed`).
        turn.mark_settled();
        queue::resolve_starting_failed(key, &turn);
        return Some((id, turn, began, None, Err(e)));
    }
    let sent = send_prompt(ag, key, text, author, turn)?;
    if sent.4.as_ref().is_err_and(not_held) {
        give_back(key, text, author, &sent.1);
        queue::resolve_starting_failed(key, &sent.1);
    }
    Some(sent)
}

/// Picks session `id` up again in `cwd`, unless its account is turned off meanwhile.
fn pick_up(ag: &Agent, key: &str, id: &str, cwd: &str, account: Option<&AccountCfg>) -> Result<()> {
    account.map_or(Ok(()), AccountCfg::ensure_on)?;
    load(ag, key, id, &resume_cwd(cwd, None)?).map(|_| ())
}

/// Makes the refused prompt the turn's unsent one again, as it was before it went, on disk too, and
/// returns the session's folder. None when the turn was stopped meanwhile, or the server is handing
/// its agents to its next build, which waits for none that begins now.
fn reopen(ag: &Agent, key: &str, text: &str, author: Option<QueueAuthor>, turn: &Claim, began: Option<i64>) -> Option<String> {
    let sync = lock_turn_sync();
    give_back(key, text, author, turn);
    let cwd = {
        let mut st = state();
        let h = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn)))?;
        if handover::is_handing_over_account(&ag.account) || !turn.reopen() {
            return None;
        }
        h.prompt_id = None;
        h.cwd.clone()
    };
    // Not a turn under way either, until it goes: a server that ended now would have it told to
    // carry on a turn that never ran, before the prompt.
    note_queue_and_turn_locked(&sync, key, began.map(|b| (b, TurnMark::Done)));
    Some(cwd)
}

/// Puts a prompt that went and never ran back as the one `turn` is starting, for Stop to return or
/// `resolve_starting_failed` to.
fn give_back(key: &str, text: &str, author: Option<QueueAuthor>, turn: &Claim) {
    super::set(key, |h| {
        if h.starting_prompt.is_none() && h.turn.as_ref().is_some_and(|t| t.is(turn)) {
            h.starting_prompt = Some(StartingPrompt::new(queue::make_as(text.to_string(), author), Some(turn.clone())));
            h.queue_gen = h.queue_gen.wrapping_add(1);
        }
    });
}

#[cfg(test)]
pub(super) mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::super::options::Switched;
    use super::super::current_option;
    use super::super::tests::{cleanup_session, heard, stand_in, test_account, wait_until};
    use super::super::{cancel, carry_on, init, key_of, overlay_at, send_as, switch, switch_mode, CarriedOn, Hosted, Remembered};
    use super::*;
    use crate::harness::Switch;
    use crate::model::{Harness, Session, Status};
    use crate::store;

    /// claude-agent-acp as it answers about a session whose `claude` has ended: `Resource not
    /// found` until the session is resumed, which runs `resume` first. `gone` starts it without
    /// the session; a prompt saying "die" ends its process under the turn, one saying "over" finds it
    /// ended by itself, which the session stays as until it's closed, and one saying "said" is
    /// answered so after the agent spoke.
    pub(in crate::acp) fn adapter(gone: bool, resume: &str) -> String {
        format!(
            r#"gone={gone} over=0
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$1"
  id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
  ok() {{ printf '{{"jsonrpc":"2.0","id":%s,"result":%s}}\n' "$id" "$1"; }}
  lost() {{ printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32002,"message":"Resource not found","data":{{"sessionId":"s1"}}}}}}\n' "$id"; }}
  ended() {{ printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32603,"message":"Internal error: The Claude Agent session has ended. Please start a new session."}}}}\n' "$id"; }}
  case "$line" in
    *'"method":"session/resume"'*) {resume} ;;
    *'"method":"session/close"'*) gone=1 over=0; ok '{{}}' ;;
    *'"method":"session/set_config_option"'*'"value":"plan"'*) if [ $gone = 1 ]; then lost; elif [ "$refuse" = 1 ]; then refuse=0; ended; else ok '{{"configOptions":{planning}}}'; fi ;;
    *'"method":"session/set_config_option"'*) if [ $gone = 1 ]; then lost; else ok '{{"configOptions":{options}}}'; fi ;;
    *'"method":"session/prompt"'*'"sessionId":"s2"'*) ;;
    *'"method":"session/prompt"'*)
      if [ $over = 1 ]; then ended; elif [ $gone = 1 ]; then lost
      else case "$line" in
        *'"text":"said"'*) printf '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"On it"}}}}}}}}\n'; lost ;;
        *'"text":"over"'*) over=1; ended ;;
        *'"text":"die"'*) gone=1; printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32603,"message":"Internal error: The Claude Agent process exited unexpectedly. Please start a new session."}}}}\n' "$id" ;;
        *) ok '{{"stopReason":"end_turn"}}' ;;
      esac; fi ;;
  esac
done"#,
            gone = i32::from(gone),
            options = options("default"),
            planning = options("plan"),
        )
    }

    /// Picks the session up again.
    fn picks_up() -> String {
        picks_up_in("default")
    }

    pub(in crate::acp) fn picks_up_in(mode: &str) -> String {
        format!(r#"gone=0; ok '{{"configOptions":{}}}'"#, options(mode))
    }

    fn was_put_in(key: &str, mode: &str) {
        let mut st = state();
        st.sessions.get_mut(key).unwrap().options = options(mode);
        st.modes.insert(key.to_string(), super::super::modes::Picked { mode: mode.into(), at: crate::util::now_ms() });
    }

    /// What it lists of a session in `mode`.
    pub(in crate::acp) fn options(mode: &str) -> Value {
        json!([
            { "id": "model", "category": "model", "currentValue": "opus", "options": [{ "value": "opus" }, { "value": "sonnet" }] },
            { "id": "mode", "category": "mode", "currentValue": mode, "options": [{ "value": "default" }, { "value": "plan" }] },
        ])
    }

    /// Session s1 on `account`, loaded in a stand-in running `script`, as Codealong has it whose
    /// agent said nothing of its process's end.
    pub(in crate::acp) fn hosted(account: &str, script: &str) -> (PathBuf, String, Arc<Agent>) {
        init(|_| {});
        let dir = store::test_dir(account);
        let file = dir.join("hosted.json");
        let key = key_of(Harness::Claude, account, "s1");
        let cwd = dir.to_string_lossy().into_owned();
        super::super::remember_in(&file, Remembered::new(Harness::Claude, account.into(), "s1".into(), cwd.clone())).unwrap();
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd, loaded: true, held: true, options: options("default"), remembered: true, remembered_file: Some(file), ..Default::default() });
        let ag = stand_in(account, script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        (dir, key, ag)
    }

    pub(in crate::acp) fn say(account: &str, key: &str, text: &str) {
        assert_eq!(send_as(&test_account(account, "claude"), key, text, None, Some(QueueAuthor::User)).unwrap().message, "Sent.");
    }

    pub(in crate::acp) fn ends(key: &str) -> Hosted {
        wait_until("the turn to end", 30, || !state().sessions[key].running);
        state().sessions[key].clone()
    }

    /// What the agent was asked, by its method, a prompt with its text.
    pub(in crate::acp) fn asked(dir: &Path) -> Vec<String> {
        heard(dir)
            .iter()
            .map(|l| {
                let v: Value = serde_json::from_str(l).unwrap();
                let method = v["method"].as_str().unwrap_or_default().trim_start_matches("session/").to_string();
                v.pointer("/params/prompt/0/text").and_then(Value::as_str).map_or(method.clone(), |t| format!("{method} {t}"))
            })
            .collect()
    }

    /// A session whose process ended between turns takes the next message all the same: refused for
    /// not being held, it's picked up again and sent once more. Every message to one ended on
    /// "Resource not found" until its agent was restarted (2026-12-28, 22 sessions at once).
    #[test]
    fn a_message_to_a_session_its_agent_lost_picks_it_up_again() {
        let account = "test-lost-send";
        let (dir, key, _ag) = hosted(account, &adapter(true, &picks_up()));
        say(account, &key, "continue");
        let h = ends(&key);
        assert_eq!(asked(&dir), ["prompt continue", "resume", "prompt continue"]);
        assert_eq!((h.error, h.cut_off, h.loaded, h.held), (None, None, true, true));
        assert!(h.returned.is_empty() && h.starting_prompt.is_none(), "it went, so nothing comes back to the reply box");

        say(account, &key, "and then");
        ends(&key);
        assert_eq!(asked(&dir)[3..], ["prompt and then"], "held again, it's sent to as ever");
        cleanup_session(account, &key, &dir);
    }

    /// One that can't be picked up either gives the message back, and says why once, as an error
    /// and not a turn cut off: nothing of it ran for the agent to carry on.
    #[test]
    fn a_message_that_cant_go_comes_back() {
        for (account, resume, why, heard) in [
            ("test-lost-unsaved", "lost".to_string(), "Its agent doesn't have this session any more.", vec!["prompt continue", "resume"]),
            // It says it picked it up, and still doesn't have it.
            ("test-lost-again", "ok '{}'".to_string(), "Its agent doesn't have this session any more.", vec!["prompt continue", "resume", "prompt continue"]),
        ] {
            let (dir, key, _ag) = hosted(account, &adapter(true, &resume));
            say(account, &key, "continue");
            let h = ends(&key);
            assert_eq!(asked(&dir), heard, "{account}");
            assert_eq!((h.error.as_deref(), h.cut_off), (Some(why), None), "{account}");
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["continue"], "{account}");
            assert!(h.turn.is_none() && h.starting_prompt.is_none(), "{account}");
            cleanup_session(account, &key, &dir);
        }
    }

    /// An agent that ends as it's asked to pick the session up leaves the message with you too.
    #[test]
    fn an_agent_that_ends_as_it_picks_one_up_cuts_nothing_off() {
        let account = "test-lost-agent-ends";
        let (dir, key, _ag) = hosted(account, &adapter(true, "exit 0"));
        say(account, &key, "continue");
        let h = ends(&key);
        assert_eq!(asked(&dir), ["prompt continue", "resume"]);
        assert_eq!(h.cut_off, None, "the message never ran, so there's nothing to carry on");
        assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["continue"]);
        cleanup_session(account, &key, &dir);
    }

    /// Stop while the session is being picked up again ends the turn there, as it does while one
    /// is first picked up: the message never goes, and is back in the reply box.
    #[test]
    fn a_stop_as_its_picked_up_again_ends_the_turn() {
        let account = "test-lost-stop";
        let gate = store::test_dir("test-lost-stop-gate").join("go");
        let resume = format!("while [ ! -f '{}' ]; do sleep 0.02; done; {}", gate.display(), picks_up());
        let (dir, key, _ag) = hosted(account, &adapter(true, &resume));
        say(account, &key, "continue");
        wait_until("the session to be picked up again", 30, || asked(&dir).iter().any(|m| m == "resume"));
        assert!(state().sessions[&key].running, "it's still the same turn");
        // On disk it's a message to send and no turn under way: a server that starts now sends it,
        // and has nothing cut off to carry on.
        let on_disk: Vec<Remembered> = store::read_or_default(&dir.join("hosted.json"));
        assert_eq!((on_disk[0].turn, on_disk[0].queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>()), (None, vec!["continue"]));
        cancel(&key).unwrap();
        let h = state().sessions[&key].clone();
        assert_eq!((h.running, h.returned.iter().map(|m| m.text.clone()).collect::<Vec<_>>()), (false, vec!["continue".to_string()]));
        std::fs::write(&gate, "").unwrap();
        wait_until("the pick-up to end", 30, || state().sessions[&key].loading == 0);

        say(account, &key, "something else");
        assert_eq!(ends(&key).error, None);
        assert_eq!(asked(&dir), ["prompt continue", "resume", "prompt something else"]);
        cleanup_session(account, &key, &dir);
        let _ = std::fs::remove_dir_all(gate.parent().unwrap());
    }

    /// A session comes back in the mode of its last prompt, so one switched since is put back in the
    /// mode it was in before the message goes: it's never run in Bypass once you've picked another.
    #[test]
    fn a_message_goes_in_the_mode_its_session_was_in() {
        let account = "test-lost-mode";
        let (dir, key, _ag) = hosted(account, &adapter(true, &picks_up()));
        was_put_in(&key, "plan");
        say(account, &key, "continue");
        let h = ends(&key);
        assert_eq!(asked(&dir), ["prompt continue", "resume", "set_config_option", "prompt continue"]);
        assert_eq!((h.error, current_option(&h.options, "mode").as_deref()), (None, Some("plan")));
        cleanup_session(account, &key, &dir);

        // One it isn't put back in isn't loaded, and the message comes back: sent again, it's put
        // back first again.
        let (dir, key, _ag) = hosted(account, &adapter(true, &format!("refuse=${{refuse:-1}}; {}", picks_up())));
        was_put_in(&key, "plan");
        say(account, &key, "continue");
        let h = ends(&key);
        assert_eq!(asked(&dir), ["prompt continue", "resume", "set_config_option"]);
        assert_eq!((h.error.is_some(), h.returned.len(), h.loaded), (true, 1, false));
        say(account, &key, "continue");
        let h = ends(&key);
        assert_eq!(asked(&dir)[3..], ["resume", "set_config_option", "prompt continue"]);
        assert_eq!((h.error, current_option(&h.options, "mode").as_deref()), (None, Some("plan")));
        cleanup_session(account, &key, &dir);

        // A mode its agent doesn't offer any more, where it would skip your prompts instead: nothing
        // goes until you pick another.
        let (dir, key, _ag) = hosted(account, &adapter(true, &picks_up_in("bypassPermissions")));
        was_put_in(&key, "gone");
        say(account, &key, "continue");
        assert!(ends(&key).error.is_some_and(|e| e.contains("(gone)")));
        // It isn't open now, so the next is turned down as it's sent, and stays in the reply box.
        let e = send_as(&test_account(account, "claude"), &key, "continue", None, Some(QueueAuthor::User)).unwrap_err();
        assert!(e.to_string().contains("(gone)"), "{e}");
        assert_eq!(asked(&dir), ["prompt continue", "resume", "resume"]);
        assert_eq!(switch_mode(&test_account(account, "claude"), &key, "plan", None).unwrap(), "plan");
        say(account, &key, "continue");
        assert_eq!(ends(&key).error, None);
        assert_eq!(asked(&dir)[3..], ["resume", "set_config_option", "set_config_option", "prompt continue"]);
        cleanup_session(account, &key, &dir);
    }

    /// Nothing picks a session up on an account that's turned off, this no more than a message to
    /// one that isn't loaded.
    #[test]
    fn a_session_isnt_picked_up_on_an_account_turned_off() {
        let account = "test-lost-off";
        let (dir, key, ag) = hosted(account, &adapter(true, &picks_up()));
        let off = AccountCfg { disabled: true, ..test_account(account, "claude") };
        let e = pick_up(&ag, &key, "s1", &dir.to_string_lossy(), Some(&off)).unwrap_err();
        assert!(e.to_string().contains("turned off"), "{e}");
        assert!(asked(&dir).is_empty());
        cleanup_session(account, &key, &dir);
    }

    /// A turn whose session's own process ended under it was cut off partway, for Codealong to tell
    /// it to carry on, and the agent and its other sessions go on as they were.
    #[test]
    fn a_turn_whose_own_process_ended_is_cut_off_and_carried_on() {
        let account = "test-lost-under-turn";
        let (dir, key, ag) = hosted(account, &adapter(false, &picks_up()));
        let other = key_of(Harness::Claude, account, "s2");
        state().sessions.insert(other.clone(), Hosted { account: account.into(), id: "s2".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, held: true, ..Default::default() });
        say(account, &other, "Take your time");
        // Each turn is sent from a thread of its own, so the second could get there first.
        wait_until("the other's prompt to arrive", 30, || asked(&dir).iter().any(|m| m == "prompt Take your time"));
        say(account, &key, "die");
        let h = ends(&key);
        let cut = h.cut_off.expect("cut off partway");
        assert_eq!((h.error.as_deref(), h.loaded, h.not_cut_off), (Some("Its agent stopped."), false, None));
        assert!(ag.client.is_writable() && state().sessions[&other].running && state().sessions[&other].loaded, "the agent and its other session go on");

        // Its process gone from the account's records, the board has it as one Codealong tells to
        // carry on (reconnect.rs `cut_off_here`).
        let mut s = Session { live: false, last_prompt_at: cut, last_activity: cut + 1, ..crate::fixtures::session(&key) };
        overlay_at(&mut s, 0, crate::util::now_ms());
        assert_eq!((s.hosted, s.live, s.cut_off.is_some(), s.status), (true, false, true, Status::Error));

        assert!(matches!(carry_on(&test_account(account, "claude"), &key, "Carry on", None, cut).unwrap(), CarriedOn::Sent(_)));
        let h = ends(&key);
        assert_eq!((h.error, h.cut_off, h.loaded), (None, None, true));
        assert_eq!(asked(&dir), ["prompt Take your time", "prompt die", "resume", "prompt Carry on"]);
        state().sessions.remove(&other);
        cleanup_session(account, &key, &dir);
    }

    /// A model or a mode picked for a session its agent lost is set once it's picked up again.
    #[test]
    fn a_switch_on_a_session_its_agent_lost_picks_it_up_again() {
        let account = "test-lost-switch";
        let a = test_account(account, "claude");
        let (dir, key, _ag) = hosted(account, &adapter(true, &picks_up()));
        assert_eq!(switch(&a, &key, Switch::Model("sonnet"), None).unwrap(), Switched::Now);
        assert_eq!(asked(&dir), ["set_config_option", "resume", "set_config_option"]);
        cleanup_session(account, &key, &dir);

        let (dir, key, _ag) = hosted(account, &adapter(true, &picks_up()));
        assert_eq!(switch_mode(&a, &key, "plan", None).unwrap(), "plan");
        // Put in it as it's picked up, then set as any other is.
        assert_eq!(asked(&dir), ["set_config_option", "resume", "set_config_option", "set_config_option"]);
        cleanup_session(account, &key, &dir);
    }

    /// The same answer once the agent has said something isn't taken for a prompt that never ran: it
    /// would run twice.
    #[test]
    fn a_prompt_under_way_never_goes_again() {
        let account = "test-lost-under-way";
        let (dir, key, _ag) = hosted(account, &adapter(false, &picks_up()));
        say(account, &key, "said");
        let h = ends(&key);
        assert_eq!(asked(&dir), ["prompt said"]);
        assert_eq!((h.error.as_deref(), h.returned.len()), (Some("Its agent doesn't have this session any more."), 0));
        cleanup_session(account, &key, &dir);
    }

    /// One whose process ended by itself stays with its adapter, which hands it back dead: it's
    /// closed there first, so the next message goes. The one that found out is back with you, once,
    /// as it may have run.
    #[test]
    fn a_session_whose_process_ended_by_itself_is_closed_and_picked_up() {
        let account = "test-lost-over";
        let (dir, key, ag) = hosted(account, &adapter(false, &format!("if [ $over = 1 ]; then ok '{{}}'; else {}; fi", picks_up())));
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        say(account, &key, "over");
        let h = ends(&key);
        assert_eq!(h.error.as_deref(), Some("Its agent's process had ended, so the last message may not have reached it."));
        assert_eq!((h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), h.cut_off, h.loaded), (vec!["over"], None, false));
        say(account, &key, "again");
        assert_eq!(ends(&key).error, None);
        assert_eq!(asked(&dir), ["prompt over", "close", "resume", "prompt again"]);
        cleanup_session(account, &key, &dir);
    }

    /// Another agent's message that found it out may have gone in, so its sender isn't told it
    /// wasn't, and it's no draft of yours; one that never ran, its sender is told of.
    #[test]
    fn an_agents_message_is_only_said_to_be_unread_when_it_is() {
        let account = "test-lost-from-agent";
        let sent = |key: &str| {
            let text = queue::unread::from_agent("claude:work:helper", "Is the atlas fix in?");
            assert_eq!(send_as(&test_account(account, "claude"), key, &text, None, Some(QueueAuthor::Agent)).unwrap().message, "Sent.");
            (ends(key), queue::unread::dropped_for(key))
        };
        // It can't be closed here, so it stays as it is for the next message too.
        let (dir, key, _ag) = hosted(account, &adapter(false, &picks_up()));
        say(account, &key, "over");
        ends(&key);
        let (h, unread) = sent(&key);
        assert_eq!(asked(&dir).len(), 3, "{:?}", asked(&dir));
        assert_eq!(h.error.as_deref(), Some("Its agent's process had ended, so the last message may not have reached it."));
        assert_eq!((h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), unread), (vec!["over"], vec![]));
        cleanup_session(account, &key, &dir);

        let (dir, key, _ag) = hosted(account, &adapter(true, "lost"));
        assert_eq!(sent(&key).1, [("claude:work:helper".to_string(), queue::unread::Ended::Failed)]);
        cleanup_session(account, &key, &dir);
    }

    /// What ended a session's process is in the server's line, as its agent's log last has it.
    #[test]
    fn the_servers_log_says_what_ended_a_session() {
        let dir = store::test_dir("test-lost-log");
        let log = dir.join("acp-work.log");
        let key = key_of(Harness::Claude, "work", "s1");
        let line = || end_line(&log, &key, "s1");
        assert!(line().starts_with(&key) && line().ends_with("acp-work.log doesn't say why."), "{}", line());
        std::fs::write(&log, "Session s1: Claude Agent process died: Claude Code process exited with code 1\nSession s1: Claude Agent process died: Claude Code process terminated by signal SIGKILL\nSession s2: Claude Agent process died: Claude Code process exited with code 143\nsomething else\n").unwrap();
        assert!(line().ends_with("acp-work.log last says of it: Claude Code process terminated by signal SIGKILL"), "{}", line());
        // No other harness's adapter runs a process a session.
        for h in [Harness::Codex, Harness::Opencode, Harness::Antigravity, Harness::Cursor] {
            assert!(end_line(&log, &key_of(h, "work", "s1"), "s1").ends_with("doesn't say why."), "{h:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The protocol's error is for anything a request names that isn't there: a file a prompt
    /// links to is no sign the session is gone.
    #[test]
    fn a_missing_file_isnt_a_lost_session() {
        let refused = |v: Value| anyhow::Error::from(Refused(v));
        assert!(not_held(&refused(json!({ "code": -32002, "message": "Resource not found", "data": { "sessionId": "s1" } }))));
        assert!(not_held(&refused(json!({ "code": -32002, "message": "Resource not found" }))));
        let file = refused(json!({ "code": -32002, "message": "Resource not found: file:///w/a.png", "data": { "uri": "file:///w/a.png" } }));
        assert!(!not_held(&file));
        assert_eq!(file.to_string(), "Resource not found: file:///w/a.png");
        assert!(!not_held(&refused(json!({ "code": -32603, "message": "Internal error" }))));
        assert!(!not_held(&anyhow!("Resource not found")));
    }
}
