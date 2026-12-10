//! What you'd queued for a session Codealong runs goes into its turn as you deny a call it asks
//! to make.
//!
//! In a terminal Claude Code stops at a deny, and what was queued goes next. Run by its adapter,
//! it's told no and carries on (`.claude/rules/acp.md`), so a message of yours waited, unread,
//! behind whatever the agent tried in place of the call you denied (asked 2026-12-10). A deny now
//! sends yours into the turn, as Send now does (`steer_queued`), each in its turn: Codealong's
//! own messages and other agents' wait for the turn's end as before.
//!
//! Only where the agent takes a message into the turn it's taking by the request for it
//! (`_session/steering`): `agy acp` ends its turn at a deny, so what's queued goes next there
//! anyway. And only a call to allow: a plan's deny ends the turn, and a form's isn't of a call.
//!
//! claude-agent-acp hands a message to Claude Code at once only while nothing it asked waits for
//! its answer (its `steeringPriority`: `later` otherwise, which is after the turn). So yours go
//! once it says the denied call is over (`on_call_over`), not as the deny is written.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde_json::Value;

use super::steer::{self, HeldSteered};
use super::{queue, state};
use crate::config::AccountCfg;

/// How long the agent has to say a call you denied is over. One that never says leaves what you
/// queued waiting for the turn's end.
const OVER_WAIT: Duration = Duration::from_secs(10);

/// The last call you denied of a session whose agent hasn't said it's over yet.
struct Awaited {
    call: String,
    over: Sender<()>,
}

/// By session key. Locked with `state()` held, never the other way round.
static AWAITED: OnceLock<Mutex<HashMap<String, Awaited>>> = OnceLock::new();

fn awaited() -> MutexGuard<'static, HashMap<String, Awaited>> {
    AWAITED.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// A deny about to be given, whose turn takes what you queued once its agent has read it. Let go
/// of, nothing is sent any sooner.
pub struct Denying {
    call: String,
    over: Receiver<()>,
}

/// The call `id` that the session `key` asks to make, about to be denied: None where that sends
/// nothing in (this module's header). Asked before the answer is written, as its agent may be
/// done with the call by the time the answer returns.
pub fn denying(key: &str, id: &str) -> Option<Denying> {
    let st = state();
    let h = st.sessions.get(key).filter(|h| h.running)?;
    let ag = st.agents.get(&h.account)?;
    let asked = h.permissions.iter().find(|p| p.tool_call == id)?;
    if id.is_empty() || asked.plan || asked.form.is_some() || !steer::takes_into_turn(ag) {
        return None;
    }
    let (said, over) = channel();
    awaited().insert(key.to_string(), Awaited { call: id.to_string(), over: said });
    Some(Denying { call: id.to_string(), over })
}

/// The agent of the session `key` said a tool call is over (`update`): the one you denied, when
/// that's the one.
pub(super) fn on_call_over(key: &str, update: &Value) {
    let Some(call) = update.get("toolCallId").and_then(Value::as_str) else { return };
    if let Some(denied) = take(key, call) {
        // Nobody waits on one whose answer couldn't be written.
        let _ = denied.over.send(());
    }
}

fn take(key: &str, call: &str) -> Option<Awaited> {
    let mut all = awaited();
    if all.get(key)?.call != call {
        return None;
    }
    all.remove(key)
}

impl Denying {
    /// Puts what you queued for the session `key` (titled `title`) into its turn once its agent
    /// has read the deny, on a thread of its own. `report` hears how it went when anything did:
    /// an error only when a message left the queue without its delivery being known, since one
    /// the agent wouldn't take is still queued, and shows there.
    pub fn send_yours(self, key: &str, title: &str, report: impl FnOnce(Result<(), String>) + Send + 'static) {
        let (key, title) = (key.to_string(), title.to_string());
        let account = |name: &str| crate::config::current().ok()?.accounts.iter().find(|a| a.name == name).cloned();
        crate::throttle::background("acp-denied-queue", move || self.put_in(&key, OVER_WAIT, account), move |went| match went.flatten() {
            Some(HeldSteered::Went) => report(Ok(())),
            Some(HeldSteered::Unknown(why)) => {
                eprintln!("codealong: a message queued for “{title}” left the queue without an answer: {why}");
                report(Err(steer::unconfirmed(&title)));
            }
            _ => {}
        });
    }

    /// Waits up to `wait` for the denied call to be over, then puts yours in, in the order you
    /// sent them, up to the first that doesn't go. How the last tried went; None when none was.
    fn put_in(self, key: &str, wait: Duration, account: impl Fn(&str) -> Option<AccountCfg>) -> Option<HeldSteered> {
        if self.over.recv_timeout(wait).is_err() {
            take(key, &self.call);
            return None;
        }
        let (account_name, yours): (String, Vec<String>) = {
            let st = state();
            let h = st.sessions.get(key)?;
            (h.account.clone(), h.queue.iter().filter(|m| queue::is_user(m)).map(|m| m.id.clone()).collect())
        };
        let a = account(&account_name)?;
        let mut went = None;
        for id in yours {
            let this = steer::steer_waiting(&a, key, id);
            let stop = this != HeldSteered::Went;
            went = Some(this);
            if stop {
                break;
            }
        }
        went
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use serde_json::json;

    use super::super::queue::{enqueue, QueueAuthor};
    use super::super::tests::{heard, stand_in, wait_until};
    use super::super::{answer, forms, key_of, Hosted, STEERS, STEERS_PROMPT_REQUIRED};
    use super::*;
    use crate::harness::Answer;
    use crate::model::{Board, Harness, Session};
    use crate::store;

    const LONG: Duration = Duration::from_secs(60);

    fn account(name: &str) -> Option<AccountCfg> {
        Some(serde_json::from_value(json!({ "name": name, "harness": "claude", "home": "/h" })).unwrap())
    }

    fn asks(id: &str) -> String {
        format!(r#"echo '{{"jsonrpc":"2.0","id":"{id}","method":"session/request_permission","params":{{"sessionId":"s1","toolCall":{{"toolCallId":"call-{id}","title":"Run ls"}},"options":[{{"optionId":"ok","kind":"allow_once"}},{{"optionId":"no","kind":"reject_once"}}]}}}}'"#)
    }

    /// A session on a stand-in for an adapter that asks to make the calls `ids`, says each is over
    /// once it's answered where `says_over`, and takes what's steered into its turn.
    fn asking(account: &str, ids: &[&str], says_over: bool) -> (PathBuf, String) {
        let dir = store::test_dir(&format!("acp-{account}"));
        let answered: String = ids
            .iter()
            .map(|id| {
                let over = format!(r#"echo '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":{{"sessionUpdate":"tool_call_update","toolCallId":"call-{id}","status":"failed"}}}}}}'"#);
                format!(r#"*'"id":"{id}"'*) {};; "#, if says_over { over.as_str() } else { ":" })
            })
            .collect();
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"initialize"'*) echo '{{"jsonrpc":"2.0","id":1,"result":{{}}}}'; {};; {answered}*'"method":"_session/steering"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"injected\"}}}}";; esac; done"#,
            ids.iter().map(|id| asks(id)).collect::<Vec<_>>().join("; ")
        );
        let key = key_of(Harness::Claude, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, ..Default::default() });
        let ag = stand_in(account, &script, &dir);
        ag.initialize().unwrap();
        *ag.caps.lock().unwrap() = json!({ STEERS: true, STEERS_PROMPT_REQUIRED: true });
        wait_until("it to ask", 30, || state().sessions[&key].permissions.len() == ids.len());
        (dir, key)
    }

    fn queue_up(key: &str, what: &[(&str, QueueAuthor)]) {
        let mut st = state();
        let h = st.sessions.get_mut(key).unwrap();
        for (text, author) in what {
            enqueue(h, text.to_string(), Some(*author));
        }
    }

    fn queued(key: &str) -> Vec<String> {
        state().sessions[key].queue.iter().map(|m| m.text.clone()).collect()
    }

    /// What was steered in, in order.
    fn steered(dir: &Path) -> Vec<String> {
        heard(dir)
            .iter()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|v| v["method"] == "_session/steering")
            .map(|v| v["params"]["prompt"][0]["text"].as_str().unwrap_or_default().to_string())
            .collect()
    }

    fn end(account: &str, key: &str, dir: &Path) {
        let _gone = {
            let mut st = state();
            (st.sessions.remove(key), st.agents.remove(account))
        };
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The agent carries on past a deny, so what you'd queued goes to it then, in the order you
    /// sent it; what Codealong and other agents sent waits for the turn's end, as it did.
    #[test]
    fn a_deny_sends_what_you_queued_into_the_turn() {
        let name = "test-denied-sends";
        let (dir, key) = asking(name, &["p1"], true);
        queue_up(&key, &[("an agent's", QueueAuthor::Agent), ("yours", QueueAuthor::User), ("Codealong's", QueueAuthor::Codealong), ("yours too", QueueAuthor::User)]);
        let denying = denying(&key, "call-p1").unwrap();
        assert_eq!(answer(&key, "call-p1", Answer::Deny).unwrap(), "Denied.");
        assert_eq!(denying.put_in(&key, LONG, account), Some(HeldSteered::Went));
        assert!(heard(&dir)[1].contains(r#""id":"p1""#), "the deny goes first: {:?}", heard(&dir));
        assert_eq!(steered(&dir), ["yours", "yours too"]);
        assert_eq!(queued(&key), ["an agent's", "Codealong's"]);
        end(name, &key, &dir);
    }

    /// claude-agent-acp keeps what's steered while a request of its own is open for after the
    /// turn, so nothing goes until it says the denied call is over, and another's end isn't that.
    #[test]
    fn nothing_goes_in_before_the_denied_call_is_over() {
        let name = "test-denied-waits";
        let (dir, key) = asking(name, &["p1"], false);
        queue_up(&key, &[("yours", QueueAuthor::User)]);
        let denying = denying(&key, "call-p1").unwrap();
        answer(&key, "call-p1", Answer::Deny).unwrap();
        on_call_over(&key, &json!({ "toolCallId": "call-other", "status": "completed" }));
        assert_eq!(denying.put_in(&key, Duration::from_millis(50), account), None);
        assert!(!awaited().contains_key(&key), "and it isn't waited for any more");
        assert!(steered(&dir).is_empty());
        assert_eq!(queued(&key), ["yours"]);
        end(name, &key, &dir);
    }

    /// Of calls asked about together, the last you deny sends yours: the agent takes nothing in
    /// while it waits on you for another.
    #[test]
    fn what_you_queued_waits_while_another_call_waits_on_you() {
        let name = "test-denied-together";
        let (dir, key) = asking(name, &["p1", "p2"], true);
        queue_up(&key, &[("yours", QueueAuthor::User), ("yours too", QueueAuthor::User)]);
        let first = denying(&key, "call-p1").unwrap();
        answer(&key, "call-p1", Answer::Deny).unwrap();
        assert!(matches!(first.put_in(&key, LONG, account), Some(HeldSteered::Refused(_))));
        assert_eq!(queued(&key), ["yours", "yours too"]);
        let last = denying(&key, "call-p2").unwrap();
        answer(&key, "call-p2", Answer::Deny).unwrap();
        assert_eq!(last.put_in(&key, LONG, account), Some(HeldSteered::Went));
        assert_eq!(steered(&dir), ["yours", "yours too"]);
        end(name, &key, &dir);
    }

    /// Only a call to allow, in a turn that's running, whose agent takes a message into it: a
    /// plan's deny ends the turn, and a form's id is no call's.
    #[test]
    fn only_a_call_denied_in_a_turn_that_takes_messages_sends_any() {
        let name = "test-denied-only";
        let (dir, key) = asking(name, &["p1"], false);
        let is_denying = |id: &str| denying(&key, id).is_some();
        assert!(is_denying("call-p1"));
        assert!(!is_denying("call-p2"));
        let change = |f: &dyn Fn(&mut Hosted)| f(state().sessions.get_mut(&key).unwrap());
        change(&|h| h.permissions[0].plan = true);
        assert!(!is_denying("call-p1"));
        change(&|h| h.permissions[0].plan = false);
        change(&|h| {
            let form = json!({ "mode": "form", "message": "Which?", "requestedSchema": { "type": "object", "properties": { "which": { "type": "string" } } } });
            h.permissions[0].form = Some(forms::read(&form).unwrap());
        });
        assert!(!is_denying("call-p1"));
        change(&|h| h.permissions[0].form = None);
        change(&|h| h.running = false);
        assert!(!is_denying("call-p1"));
        change(&|h| h.running = true);
        // codex-acp, which would start a turn of its own; agy, whose deny ends the turn.
        for caps in [json!({ STEERS: true }), json!({})] {
            *state().agents[name].caps.lock().unwrap() = caps;
            assert!(!is_denying("call-p1"));
        }
        end(name, &key, &dir);
    }

    /// As your phone denies it: what you'd queued goes in, and then the words you denied it with.
    #[test]
    fn a_deny_from_the_phone_sends_what_you_queued_and_then_its_words() {
        let name = "northwind-denied";
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-denied-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["acp::denied::tests::a_deny_from_the_phone_sends_what_you_queued_and_then_its_words", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        let home = PathBuf::from(own);
        assert_eq!(crate::util::home(), home, "never the real home folder");
        let config = crate::config::config_path();
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(&config, format!("[[accounts]]\nname = \"{name}\"\nharness = \"claude\"\nhome = \"~/.claude\"\n")).unwrap();

        super::super::init(|_| {});
        let (dir, key) = asking(name, &["p1"], true);
        queue_up(&key, &[("an agent's", QueueAuthor::Agent), ("yours", QueueAuthor::User)]);
        let session = Session { hosted: true, account: name.into(), harness: Harness::Claude, ..crate::fixtures::session(&key) };
        let board = Board { lanes: vec![crate::fixtures::lane("/w", vec![session])], ..Board::default() };
        let engine = crate::engine::Handle::over(board);
        let deny = json!({ "id": "call-p1", "answer": "deny", "message": "Use the staging target." });
        let said = crate::actions::local(&engine, &crate::actions::From::Phone, codealong_peer::api::SESSION_ANSWER, &key, deny).unwrap();
        assert_eq!(said, json!("Denied it, then sent what you wrote. It goes into the turn it's taking."));
        wait_until("both to go in", 30, || steered(&dir).len() == 2);
        assert_eq!(steered(&dir), ["yours", "Use the staging target."]);
        wait_until("them to leave the queue", 30, || queued(&key) == ["an agent's"]);
        end(name, &key, &dir);
        std::fs::write(home.join("ran"), "").unwrap();
    }
}
