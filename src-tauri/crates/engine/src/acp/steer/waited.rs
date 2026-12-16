//! What waited long for the turn a session Codealong runs is taking goes into that turn.
//!
//! A session Codealong runs holds what's sent to it while a turn runs until the turn ends
//! (`acp/queue.rs`), where a Claude Code terminal session takes another session's message in at
//! its next step and Codex's own box steers one in. A turn that goes on and on kept everything
//! else waiting with it: one stayed in a single turn for over three hours while its user kept
//! sending their own messages in with Send now, and a helper's request for approval waited in its
//! queue for two of them, unseen (2026-12-15). So once a message from Codealong or another agent
//! has waited `LONG_WAIT_MS` and the turn is still running, what waits from Codealong and other
//! agents goes into the turn, oldest first, each as Send now on it puts it (`steer::steer_waiting`,
//! `steer_queued`), where the session's agent takes a message into a running turn
//! (`steer::can_steer`). One at a time rather than as one message: Send now claims one queued
//! message and puts it back alone when the agent won't take it, and each stays its own line in the
//! queue to edit or remove meanwhile. Never your own queued prompts, which you chose to queue and
//! can send now yourself. Not while the session waits on you (a call to allow, a question), nor
//! once you've picked a model or effort for after the turn (what waits goes after it, as
//! `takes_held_steer` has it), nor while another message is on its way in. Once the agent won't
//! take one into the turn (it answers `promptRequired` on codex-acp's compact or review turns),
//! it stays in its place in the queue (`Unsteered::StaysInPlace`, never ahead of your queued
//! replies as Send now's goes) and nothing more goes into that turn. A turn shorter than that
//! takes what waited at its end as before, and one its adapter holds open only for agents it left
//! running in the background is `steer_held_queues`'.
//!
//! `Waited` keeps what's on its way and which turns refused, and when to look again though no
//! board comes (`automate::WakeTimer`); serve.rs runs it on each board and at the time it asks for.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use super::super::queue::is_user;
use super::super::{state, Hosted};
use super::{can_steer_hosted, steer_waiting, unconfirmed, HeldSteered, Unsteered};
use crate::automate::WakeTimer;
use crate::config::AccountCfg;
use crate::model::{Board, Session};

/// How long a message from Codealong or another agent waits for the turn of a session Codealong
/// runs to end before it goes into the turn instead. A PR's news waits as long for such a
/// session's turn before it's sent into it (nudges.rs).
pub const LONG_WAIT_MS: i64 = 5 * 60_000;

/// How soon to look again at a session whose messages are due while the last went in: what came
/// meanwhile goes once that's over, though the board it publishes may come first.
const ON_ITS_WAY_MS: i64 = 15_000;

/// A message waiting for a hosted session's turn, as `Waited` reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub id: String,
    /// When it was queued (ms).
    pub at: i64,
    /// It waits for the turn's end however long that is: yours, or one a model or effort you
    /// picked for after the turn goes before.
    pub stays: bool,
}

/// A hosted session's running turn, with what waits for it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Turn {
    pub key: String,
    pub title: String,
    /// When the turn began, to tell it from the next (`Hosted::since`).
    pub since: i64,
    /// A message can go into the turn now: its agent takes one mid-turn, nothing waits on you, no
    /// model or effort you picked waits for the turn's end, and nothing else is on its way in.
    pub takes: bool,
    /// What waits, in the queue's order.
    pub queue: Vec<Held>,
}

/// What goes into a session's turn now: its messages' ids, oldest first.
#[derive(Clone, Debug, PartialEq)]
pub struct Due {
    pub key: String,
    pub title: String,
    pub since: i64,
    pub ids: Vec<String>,
}

/// What's on its way into long turns and which turns wouldn't take a message, and when to look
/// again.
#[derive(Default)]
pub struct Waited {
    /// Sessions whose due messages are going in.
    on_way: HashSet<String>,
    /// The turn (by when it began) each session's agent wouldn't take a message into: what waits
    /// goes at its end.
    refused: HashMap<String, i64>,
    wake: WakeTimer,
}

impl Waited {
    pub fn new() -> Waited {
        Waited::default()
    }

    /// What goes into a turn at `now` (ms) of `turns`, read with the board `rev`: each session's
    /// messages that may go, once the oldest of them has waited `LONG_WAIT_MS`, all of them in
    /// one go (so the turn is broken into once, not at each one's mark), marked as on their way;
    /// not while the turn can't take one or some are on their way already, nor into a turn that
    /// refused one. Forgets the sessions no longer in a turn with something waiting, and a refusal
    /// once its turn ended.
    pub fn on_turns(&mut self, turns: &[Turn], rev: u64, now: i64) -> Vec<Due> {
        self.wake.observe(rev);
        self.refused.retain(|k, since| turns.iter().any(|t| t.key == *k && t.since == *since));
        let mut next: Option<i64> = None;
        let mut soonest = |at: i64| next = Some(next.map_or(at, |n: i64| n.min(at)));
        let mut due = Vec::new();
        for t in turns.iter().filter(|t| self.refused.get(&t.key) != Some(&t.since)) {
            let mut going: Vec<&Held> = t.queue.iter().filter(|m| !m.stays).collect();
            let Some(oldest) = going.iter().map(|m| m.at).min() else { continue };
            if now < oldest + LONG_WAIT_MS {
                soonest(oldest + LONG_WAIT_MS);
                continue;
            }
            // While it waits on you, or for a switch you picked, or Send now is on its way, the
            // board that says it's over comes.
            if !t.takes {
                continue;
            }
            if self.on_way.contains(&t.key) {
                soonest(now + ON_ITS_WAY_MS);
                continue;
            }
            self.on_way.insert(t.key.clone());
            going.sort_by_key(|m| m.at);
            due.push(Due { key: t.key.clone(), title: t.title.clone(), since: t.since, ids: going.iter().map(|m| m.id.clone()).collect() });
        }
        self.wake.schedule(next);
        due
    }

    /// When to look again though no board comes by then: once for each time.
    pub fn wake(&mut self) -> Option<i64> {
        self.wake.take_wake()
    }

    /// The look asked for at `at` came, with `turns` read from the board `rev`: what's due, unless
    /// a later board was looked at meanwhile, and when to look next.
    pub fn woke(&mut self, at: i64, turns: &[Turn], rev: u64, now: i64) -> (Vec<Due>, Option<i64>) {
        let due = if self.wake.on_woke(at, rev) { self.on_turns(turns, rev, now) } else { Vec::new() };
        (due, self.wake())
    }

    /// What was due for `key`'s turn begun at `since` is over; where its agent `refused` one,
    /// nothing more goes into that turn, and what waits goes at its end.
    pub fn on_steered(&mut self, key: &str, since: i64, refused: bool) {
        self.on_way.remove(key);
        if refused {
            self.refused.insert(key.to_string(), since);
        }
    }
}

/// The running turns of the hosted sessions on `board` with messages waiting for them, as `Waited`
/// reads them. Not one its adapter holds open only for agents it left running in the background
/// (`Session::agents`), whose messages go in from the first (`steer_held_queues`).
pub fn turns(board: &Board) -> Vec<Turn> {
    let sessions: Vec<&Session> = board.lanes.iter().flat_map(|l| &l.sessions).filter(|s| s.hosted && s.agents.is_empty() && !s.queued.is_empty()).collect();
    if sessions.is_empty() {
        return Vec::new();
    }
    let st = state();
    sessions
        .into_iter()
        .filter_map(|s| {
            let h = st.sessions.get(&s.key).filter(|h| h.running && !h.queue.is_empty())?;
            Some(turn_of(s, h, can_steer_hosted(h, st.agents.get(&h.account).map(AsRef::as_ref), true)))
        })
        .collect()
}

/// Whether a model or effort you picked while the turn ran waits for its end (`Hosted::pending_model`,
/// `pending_effort`): what's queued goes after it, so nothing goes into the turn meanwhile.
pub(super) fn switch_waits(h: &Hosted) -> bool {
    h.pending_model.is_some() || h.pending_effort.is_some()
}

/// `s`'s turn as `Waited` reads it, from what Codealong holds for it (`h`), whose agent takes a
/// message into it now where `steers` says (`can_steer_hosted`, which waits on any call to allow
/// or form to fill in). A question asked aside waits on you too (`Session::waits_at_a_prompt`).
fn turn_of(s: &Session, h: &Hosted, steers: bool) -> Turn {
    let bound = |id: &str| h.after_prompt_switch.as_ref().is_some_and(|a| a.matches_prompt(id));
    Turn {
        key: s.key.clone(),
        title: s.title.clone(),
        since: h.since,
        takes: steers && !s.waits_at_a_prompt() && !switch_waits(h),
        queue: h.queue.iter().map(|m| Held { id: m.id.clone(), at: m.at, stays: is_user(m) || bound(&m.id) }).collect(),
    }
}

/// How putting a session's due messages in went.
#[derive(Debug, Default, PartialEq)]
struct Put {
    /// Some went in.
    went: bool,
    /// Its agent wouldn't take one into the turn.
    refused: bool,
    /// One left the queue without its delivery being known: why.
    unknown: Option<String>,
}

/// Puts what's `due` into each session's turn, each on a thread of its own, telling `waited` when
/// it's over and `report` how it went: an error only when a message left the queue without its
/// delivery being known, since one the agent wouldn't take is still queued, and shows there.
pub fn steer_waited(due: Vec<Due>, waited: &Arc<Mutex<Waited>>, report: impl Fn(Result<(), String>) + Clone + Send + 'static) {
    for d in due {
        let (waited, report) = (waited.clone(), report.clone());
        let (key, since, title) = (d.key.clone(), d.since, d.title.clone());
        let account = |name: &str| crate::config::current().ok()?.accounts.iter().find(|a| a.name == name).cloned();
        crate::throttle::background("acp-waited", move || put_in(&d.key, &d.ids, account), move |put| {
            let put = put.unwrap_or_default();
            waited.lock().unwrap_or_else(|e| e.into_inner()).on_steered(&key, since, put.refused);
            match put.unknown {
                Some(why) => {
                    eprintln!("codealong: a message that waited for {key}'s turn left the queue without an answer: {why}");
                    report(Err(unconfirmed(&title)));
                }
                None if put.went => report(Ok(())),
                None => {}
            }
        });
    }
}

/// Puts the messages `ids` waiting for the hosted session `key`'s turn into it, in that order, as
/// Send now does on its `account`, while the turn still takes them: one that left the queue
/// meanwhile is passed over; once the turn ended, asks you something or has a switch you picked
/// waiting for its end, the rest wait; and once the agent won't take one, that one stays in its
/// place and the rest wait for the turn's end with it.
fn put_in(key: &str, ids: &[String], account: impl Fn(&str) -> Option<AccountCfg>) -> Put {
    let mut put = Put::default();
    for id in ids {
        let name = {
            let st = state();
            let Some(h) = st.sessions.get(key) else { break };
            if !h.queue.iter().any(|m| m.id == *id) {
                continue;
            }
            if !can_steer_hosted(h, st.agents.get(&h.account).map(AsRef::as_ref), true) || switch_waits(h) {
                break;
            }
            h.account.clone()
        };
        let Some(a) = account(&name) else { break };
        match steer_waiting(&a, key, id.clone(), Unsteered::StaysInPlace) {
            HeldSteered::Went => put.went = true,
            // Refused as it asked you something just then: it goes once you've answered.
            HeldSteered::Refused(_) if state().sessions.get(key).is_some_and(|h| !h.permissions.is_empty()) => break,
            HeldSteered::Refused(_) => {
                put.refused = true;
                break;
            }
            HeldSteered::Unknown(why) => {
                put.unknown = Some(why);
                break;
            }
        }
    }
    put
}

#[cfg(test)]
mod tests {
    use super::super::super::queue::{self, QueueAuthor};
    use super::super::super::tests::{heard, stand_in};
    use super::super::super::{key_of, options::OrderedSwitch, STEERS, STEERS_PROMPT_REQUIRED};
    use super::*;
    use crate::model::{Harness, Status};
    use crate::store;

    const MIN: i64 = 60_000;

    fn held(id: &str, at: i64, stays: bool) -> Held {
        Held { id: id.into(), at, stays }
    }

    fn turn(queue: Vec<Held>) -> Turn {
        Turn { key: "codex:kestrel:t1".into(), title: "Kestrel".into(), since: 100, takes: true, queue }
    }

    fn ids(due: &[Due]) -> Vec<Vec<String>> {
        due.iter().map(|d| d.ids.clone()).collect()
    }

    /// A message from Codealong or an agent waits `LONG_WAIT_MS` for the turn to end, and is
    /// looked at again then though no board comes; then what waits from Codealong and agents goes
    /// in together, oldest first, and yours, which you queued and can send now yourself, waits
    /// for the turn's end however long it is.
    #[test]
    fn what_waited_five_minutes_goes_into_the_turn_oldest_first_and_yours_stays() {
        let mut w = Waited::new();
        let t = turn(vec![held("yours", 0, true), held("review", 2 * MIN, false), held("helper", MIN, false)]);
        assert!(w.on_turns(&[t.clone()], 1, 0).is_empty());
        assert!(w.on_turns(&[t.clone()], 2, MIN + LONG_WAIT_MS - 1).is_empty(), "the oldest of them has waited not quite five minutes");
        assert_eq!(w.wake(), Some(MIN + LONG_WAIT_MS), "looked at again at its mark");
        assert_eq!(w.wake(), None, "once");
        let (due, next) = w.woke(MIN + LONG_WAIT_MS, &[t.clone()], 2, MIN + LONG_WAIT_MS);
        assert_eq!(ids(&due), vec![vec!["helper".to_string(), "review".into()]], "both, the oldest first, and not yours");
        assert_eq!((due[0].key.as_str(), due[0].since), ("codex:kestrel:t1", 100));
        assert_eq!(next, None);

        // Only yours waiting: nothing goes, and nothing is looked at for it.
        let mut w = Waited::new();
        assert!(w.on_turns(&[turn(vec![held("yours", 0, true)])], 1, 60 * MIN).is_empty());
        assert_eq!(w.wake(), None);
    }

    /// Nothing goes while the session waits on you (a call to allow, a question, a switch you
    /// picked for the turn's end) or Send now is on its way: it goes once that's over, as the
    /// board then says. Nor while what was due is still going in; what came meanwhile goes after.
    #[test]
    fn nothing_goes_while_it_waits_on_you_or_another_is_on_its_way() {
        let mut w = Waited::new();
        let mut t = turn(vec![held("q1", 0, false)]);
        t.takes = false;
        assert!(w.on_turns(&[t.clone()], 1, 10 * MIN).is_empty());
        assert_eq!(w.wake(), None, "the board that says it's answered comes");
        t.takes = true;
        assert_eq!(ids(&w.on_turns(&[t.clone()], 2, 10 * MIN)), vec![vec!["q1".to_string()]]);

        t.queue.push(held("q2", MIN, false));
        assert!(w.on_turns(&[t.clone()], 3, 10 * MIN).is_empty(), "q1 is still going in");
        assert_eq!(w.wake(), Some(10 * MIN + ON_ITS_WAY_MS), "looked at again in case its board came first");
        w.on_steered(&t.key, t.since, false);
        t.queue.remove(0);
        assert_eq!(ids(&w.on_turns(&[t], 4, 10 * MIN)), vec![vec!["q2".to_string()]]);
    }

    /// Once the agent wouldn't take one into a turn, nothing more goes into that turn, what came
    /// since included: it all waits for the turn's end, as after Send now. In the session's next
    /// turn what still waits may go in again.
    #[test]
    fn once_the_agent_refuses_one_the_rest_wait_for_the_turns_end() {
        let mut w = Waited::new();
        let mut t = turn(vec![held("q1", 0, false), held("q2", 0, false)]);
        assert_eq!(ids(&w.on_turns(&[t.clone()], 1, 6 * MIN)), vec![vec!["q1".to_string(), "q2".into()]]);
        w.on_steered(&t.key, t.since, true);
        t.queue.push(held("q3", 6 * MIN, false));
        assert!(w.on_turns(&[t.clone()], 2, 20 * MIN).is_empty(), "the turn refused");
        assert_eq!(w.wake(), None);

        // Its turn ended with them still behind prompts of yours, and another began.
        t.since = 30 * MIN;
        assert_eq!(ids(&w.on_turns(&[t], 3, 31 * MIN)), vec![vec!["q1".to_string(), "q2".into(), "q3".into()]]);
    }

    /// What a hosted session holds reads as a turn: yours and one a model you picked goes before
    /// stay, and it takes nothing while it asks you something or a model or effort you picked
    /// waits for the turn's end.
    #[test]
    fn a_hosted_sessions_queue_reads_as_its_turn() {
        let mut h = Hosted { account: "kestrel".into(), id: "t1".into(), running: true, since: 100, ..Default::default() };
        let yours = queue::enqueue(&mut h, "Use the staging bucket".into(), Some(QueueAuthor::User));
        let news = queue::enqueue(&mut h, "Your helper is waiting on you.".into(), Some(QueueAuthor::Codealong));
        let agents = queue::enqueue(&mut h, "From the northwind session".into(), Some(QueueAuthor::Agent));
        let mut s = crate::fixtures::session("codex:kestrel:t1");
        s.status = Status::Working;
        let t = turn_of(&s, &h, true);
        let stays: Vec<(String, bool)> = t.queue.iter().map(|m| (m.id.clone(), m.stays)).collect();
        assert_eq!(stays, vec![(yours.id, true), (news.id.clone(), false), (agents.id, false)]);
        assert!(t.takes && t.since == 100);
        assert!(!turn_of(&s, &h, false).takes, "its agent takes nothing now");
        h.pending_model = Some(OrderedSwitch::new("gpt-6.3", 1));
        assert!(!turn_of(&s, &h, true).takes, "a model picked for after the turn goes first");
        h.pending_model = None;
        h.pending_effort = Some(OrderedSwitch::new("high", 2));
        assert!(!turn_of(&s, &h, true).takes, "an effort picked for after the turn goes first");
        h.pending_effort = None;
        s.status = Status::Needs;
        assert!(!turn_of(&s, &h, true).takes, "it asks you something");
        // A model you picked for after the turn goes before the message it was picked with.
        use super::super::super::options::{AfterPromptSwitch, BoundSwitch};
        h.after_prompt_switch = AfterPromptSwitch::from_slots(Some(BoundSwitch::from_ordered(news.id, OrderedSwitch::new("gpt-6.3", 1))), None);
        assert!(turn_of(&s, &h, true).queue[1].stays);
    }

    /// A stand-in adapter for the hosted Codex session `s1` of `acct`, answering each
    /// `_session/steering` with `outcome`, in a running turn with yours, Codealong's and an agent's
    /// messages queued; their ids, in that order.
    fn running_with_three_queued(acct: &str, outcome: &str) -> (std::path::PathBuf, String, [String; 3]) {
        let _ = super::super::super::NOTIFY.set(Box::new(|_| {}));
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Codex, acct, "s1");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"{outcome}\"}}}}";; esac; done"#
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = serde_json::json!({ STEERS: true, STEERS_PROMPT_REQUIRED: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() });
        let mut st = state();
        let h = st.sessions.get_mut(&key).unwrap();
        let yours = queue::enqueue(h, "Use the staging bucket".into(), Some(QueueAuthor::User)).id;
        let news = queue::enqueue(h, "Atlas's checks passed".into(), Some(QueueAuthor::Codealong)).id;
        let agents = queue::enqueue(h, "Northwind wants your approval".into(), Some(QueueAuthor::Agent)).id;
        drop(st);
        (dir, key, [yours, news, agents])
    }

    fn account(acct: &str) -> AccountCfg {
        serde_json::from_value(serde_json::json!({ "name": acct, "harness": "codex", "home": "/h" })).unwrap()
    }

    fn steered(dir: &std::path::Path) -> Vec<String> {
        heard(dir).into_iter().filter(|l| l.contains("_session/steering")).collect()
    }

    fn queued(key: &str) -> Vec<String> {
        state().sessions[key].queue.iter().map(|m| m.id.clone()).collect()
    }

    fn done(acct: &str, key: &str, dir: &std::path::Path) {
        {
            let mut st = state();
            st.sessions.remove(key);
            st.agents.remove(acct);
        }
        super::super::super::remember::clear_unflushed_queue(key);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What's due goes into the turn as Send now puts each, in the order given, leaving yours
    /// queued; one that left the queue meanwhile is passed over. With an effort you picked for
    /// after the turn, none goes.
    #[test]
    fn what_is_due_goes_in_as_send_now_puts_it() {
        let acct = "test-waited-put-in";
        let (dir, key, [yours, news, agents]) = running_with_three_queued(acct, "injected");
        let a = account(acct);
        state().sessions.get_mut(&key).unwrap().pending_effort = Some(OrderedSwitch::new("high", 1));
        assert_eq!(put_in(&key, &[agents.clone(), news.clone()], |_| Some(a.clone())), Put::default());
        assert!(steered(&dir).is_empty(), "the effort you picked goes first, at the turn's end");
        state().sessions.get_mut(&key).unwrap().pending_effort = None;

        let put = put_in(&key, &[agents.clone(), "gone".into(), news.clone()], |_| Some(a.clone()));
        assert_eq!(put, Put { went: true, refused: false, unknown: None });
        let steered = steered(&dir);
        assert_eq!(steered.len(), 2, "{steered:?}");
        assert!(steered[0].contains("Northwind wants your approval") && steered[1].contains("Atlas's checks passed"), "{steered:?}");
        assert_eq!(queued(&key), vec![yours]);
        done(acct, &key, &dir);
    }

    /// A turn that won't take a message as it runs (codex-acp answers `promptRequired` on its
    /// compact and review turns) leaves it in its place in the queue, not next as Send now's goes:
    /// nothing goes ahead of your queued reply, which runs first at the turn's end, and nothing
    /// more is tried in that turn.
    #[test]
    fn one_the_turn_wont_take_stays_in_its_place_behind_yours() {
        let acct = "test-waited-prompt-required";
        let (dir, key, [yours, news, agents]) = running_with_three_queued(acct, "promptRequired");
        let a = account(acct);
        let put = put_in(&key, &[news.clone(), agents.clone()], |_| Some(a.clone()));
        assert_eq!(put, Put { went: false, refused: true, unknown: None });
        assert_eq!(steered(&dir).len(), 1, "nothing more is tried in that turn");
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            assert!(h.priority_next.is_empty() && h.steering.is_none());
            assert_eq!(h.queue.iter().map(|m| m.id.clone()).collect::<Vec<_>>(), vec![yours.clone(), news, agents]);
            let (next, _, _) = queue::take_next_prompt(h).unwrap();
            assert_eq!(next.id, yours, "your reply runs first at the turn's end");
        }
        done(acct, &key, &dir);
    }

    /// What Codealong puts into a turn by itself as Send now puts a message (a PR's news that
    /// waited long for the turn, send.rs `tell_now`) goes after a model or effort you picked for
    /// after the turn, as what waits in the queue does, the send queueing it behind the turn;
    /// your own Send now goes in at once.
    #[test]
    fn what_codealong_puts_in_goes_after_a_model_or_effort_you_picked() {
        let acct = "test-waited-news-switch";
        let (dir, key, _) = running_with_three_queued(acct, "injected");
        for (model, effort) in [(Some("gpt-6.3"), None), (None, Some("high"))] {
            {
                let mut st = state();
                let h = st.sessions.get_mut(&key).unwrap();
                (h.pending_model, h.pending_effort) = (model.map(|m| OrderedSwitch::new(m, 1)), effort.map(|e| OrderedSwitch::new(e, 2)));
            }
            assert!(super::super::steer_now(&key, "Atlas was approved", Some(QueueAuthor::Codealong)).unwrap().is_none(), "{model:?} {effort:?}");
            assert!(steered(&dir).is_empty());
        }
        assert!(super::super::steer_now(&key, "Use the staging bucket", Some(QueueAuthor::User)).unwrap().is_some(), "your Send now");
        assert_eq!(steered(&dir).len(), 1);
        done(acct, &key, &dir);
    }
}
