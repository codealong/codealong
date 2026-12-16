//! Other agents' messages a session Codealong runs dropped from its queue unread, and telling the
//! agents that sent them.
//!
//! When a turn is stopped, or ends on an error, nothing that waited behind it is sent: the user's
//! own prompts go back to the reply box, and Codealong's own messages (a PR's news, a review, a
//! helper's news) are dropped, with nobody to tell. An agent that sent one with `codealong session
//! send` (a helper asking its parent for an approval, say) would never learn it wasn't read, and
//! would wait on an answer that can't come. So each such message is noted here as it's dropped
//! (`note`, `note_key`), wherever what waited is put back in the reply box: a Stop's or an error's
//! end of the queue (queue.rs `return_all`, `return_waiting`, `resolve_starting_failed`), a message
//! that was on its way into the running turn and didn't go in (Send now's, or one put in after it
//! waited, steer/waited.rs: steer.rs `flush_stopped_steer`, `flush_steering_returned`, and
//! steer/prompt.rs's recovery of `agy acp`'s refused steers), and a server hand-over whose turn
//! didn't go on in the new build (handover.rs `restore_unreused_sessions_with`, `take_over`,
//! handover/recovered.rs). What a build noted and hadn't told yet goes to the next one with the
//! rest of a hand-over (serve.rs `hand_over`, `take_over`). Not a message whose delivery is
//! uncertain (a steer whose answer never came), which may have gone in, nor one a server that
//! crashed finds in its records as it starts (remember.rs `into_hosted`), which a hand-over's
//! reads too while the queue it hands over goes on.
//!
//! The server tells its senders on the next board that has finished its first scan (`on_board`,
//! serve.rs), as Codealong tells a sender why its held wake didn't go (wakeask.rs `live_sender`):
//! only where the sender, or the copy it moved to, still runs on this Mac, unarchived, since
//! Codealong's word never starts or loads a session again (one stopped, or put away as Codealong
//! puts away a session it runs, would spend a turn on it), and as Codealong's own message, held
//! while the sender waits on its user (outbox.rs `send_or_hold_codealong`). It says which session
//! the message was for, that its turn was stopped, ended on an error or ended as Codealong
//! restarted before it took the message in (or, sent into a turn that goes on, that the turn
//! refused it), how it began, and to send it again if it still matters. What one session sent and
//! was dropped at once goes to it as one message.
//!
//! The sender is the one its byline's answer command names (send.rs `sender_key_of`, as a queued
//! message's card names it), which Codealong wrote and which an agent's queued message keeps as
//! long as it's queued: one the user edits and sends again is theirs, and goes back to the reply
//! box. A side conversation's message, or one sent from a command line no session ran, names no
//! session, and nobody is told; nor is a session on another device, which this Mac's board
//! doesn't run (`@<device>:…`).

use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::super::Hosted;
use super::HeldPrompt;

/// How the turn ended that dropped what waited behind it, or what kept a message out of it.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Ended {
    Stopped,
    Failed,
    /// Codealong's server was replaced (a relaunch's hand-over) and the turn didn't go on in the
    /// new one.
    Restarted,
    /// The turn goes on, but wouldn't take the message sent into it (a steer `agy acp` refused,
    /// steer/prompt.rs).
    Refused,
}

impl Ended {
    /// Why its messages weren't taken in, as the sender is told (`words`) and its card reads it
    /// back (`glance`).
    fn why(self, plural: bool) -> String {
        let them = if plural { "them" } else { "it" };
        match self {
            Ended::Stopped => format!("its turn was stopped before it took {them} in"),
            Ended::Failed => format!("its turn ended on an error before it took {them} in"),
            Ended::Restarted => format!("its turn ended as Codealong restarted, before it took {them} in"),
            Ended::Refused => format!("the turn it was taking refused {them}"),
        }
    }

    /// How a turn a server hand-over didn't go on with ended: stopped where it had been, else as
    /// Codealong restarted.
    pub(in crate::acp) fn handed_over(stopped: bool) -> Ended {
        if stopped { Ended::Stopped } else { Ended::Restarted }
    }

    /// `ended` where the turn a steer was refused by had stopped or failed, else the refusal.
    pub(in crate::acp) fn refused_unless(ended_first: bool, ended: Ended) -> Ended {
        if ended_first { ended } else { Ended::Refused }
    }

    /// What its card says of it.
    fn said(self) -> &'static str {
        match self {
            Ended::Stopped => "its turn was stopped",
            Ended::Failed => "its turn ended on an error",
            Ended::Restarted => "its turn ended as Codealong restarted",
            Ended::Refused => "its turn refused it",
        }
    }
}

/// How `h`'s turn ended, where the code dropping what waited finds it ended without saying how
/// (`steer::turn_stopped_or_failed`): on an error where it has one, else stopped.
pub(in crate::acp) fn ended_of(h: &Hosted) -> Ended {
    if h.error.is_some() { Ended::Failed } else { Ended::Stopped }
}

/// `ended_of`, where the turn a steer went for ended unsuccessfully before (`prev_failed`): an
/// error's then, unless the turn was stopped too.
pub(in crate::acp) fn ended_after(h: &Hosted, prev_failed: bool, stopped: bool) -> Ended {
    if prev_failed && !stopped { Ended::Failed } else { ended_of(h) }
}

/// `queue::return_from` for a server hand-over's copy of the session `key`'s queue: the user's
/// prompts back to `returned`, and another agent's noted for its sender as the turn `ended`.
pub(in crate::acp) fn return_from_key(key: &str, returned: &mut Vec<crate::model::QueuedMessage>, dropped: Vec<HeldPrompt>, ended: Ended) -> (bool, bool) {
    note_key(key, &dropped, ended);
    super::return_from(returned, dropped)
}

/// How a turn that answered `r` ended: stopped where it was cancelled, else on an error.
pub(in crate::acp) fn ended_by(r: &anyhow::Result<serde_json::Value>) -> Ended {
    let cancelled = r.as_ref().ok().and_then(|v| v.get("stopReason")).and_then(serde_json::Value::as_str) == Some("cancelled");
    if cancelled { Ended::Stopped } else { Ended::Failed }
}

/// The session a dropped message was for: by its key where the code dropping it has one (a
/// server hand-over's), else by the account and id its queue knows it by (`Hosted`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum To {
    Key(String),
    Hosted { account: String, id: String },
}

/// An agent's message a session's queue dropped unread, as a hand-over carries it to the next
/// build (serve.rs `Handover::unread`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Unread {
    /// The session it was for.
    to: To,
    /// The session that sent it.
    from: String,
    text: String,
    /// When it was queued (ms).
    at: i64,
    ended: Ended,
}

/// What was dropped and not yet told, for the server to take on the board's next change.
static DROPPED: Mutex<Vec<Unread>> = Mutex::new(Vec::new());

/// The session that sent `entry`, where it's another agent's message: not the user's, nor
/// Codealong's own, and with a byline that names the session an answer goes to (a side
/// conversation's and a command line's name none).
fn sender(entry: &HeldPrompt) -> Option<&str> {
    if super::is_user(entry) || super::is_codealong(entry) {
        return None;
    }
    crate::send::sender_key_of(&entry.text).filter(|k| k.contains(':') && !k.contains('`'))
}

/// Notes, of what `h`'s queue is dropping, the messages other agents sent, for their senders to
/// be told.
pub(in crate::acp) fn note<'a>(h: &Hosted, dropped: impl IntoIterator<Item = &'a HeldPrompt>, ended: Ended) {
    note_to(&To::Hosted { account: h.account.clone(), id: h.id.clone() }, dropped, ended);
}

/// `note`, for the session `key`, where what's dropped is a server hand-over's copy of its queue.
pub(in crate::acp) fn note_key<'a>(key: &str, dropped: impl IntoIterator<Item = &'a HeldPrompt>, ended: Ended) {
    note_to(&To::Key(key.to_string()), dropped, ended);
}

fn note_to<'a>(to: &To, dropped: impl IntoIterator<Item = &'a HeldPrompt>, ended: Ended) {
    let found: Vec<Unread> = dropped
        .into_iter()
        .filter_map(|e| {
            let from = sender(e)?.to_string();
            Some(Unread { to: to.clone(), from, text: e.text.clone(), at: e.at, ended })
        })
        .collect();
    if !found.is_empty() {
        DROPPED.lock().unwrap_or_else(|e| e.into_inner()).extend(found);
    }
}

/// What was dropped since it was last taken.
fn take() -> Vec<Unread> {
    std::mem::take(&mut *DROPPED.lock().unwrap_or_else(|e| e.into_inner()))
}

/// What's noted and not yet told, for the build this server hands over to (serve.rs `hand_over`),
/// whose drops as it hands over come first.
pub fn hand_over() -> Vec<Unread> {
    take()
}

/// What the last build noted and hadn't told (`hand_over`), told as this one's own are, or put
/// back where the hand-over didn't happen after all.
pub fn take_over(unread: Vec<Unread>) {
    DROPPED.lock().unwrap_or_else(|e| e.into_inner()).extend(unread);
}

/// Whether a board is one to tell senders on: not while the first scan is under way (a new
/// server's, which a hand-over's drops come before), when none would show as running yet, nor
/// while this server hands over (`handing_over`, never cleared in it), when sessions it runs take
/// no message and what it noted goes to the next build (`hand_over`) rather than a thread the
/// exec ends.
fn tells_on(board: &crate::model::Board, handing_over: bool) -> bool {
    board.rev > 0 && !board.loading && !handing_over
}

/// Tells the senders of what was dropped since the last board, where `tells_on` it. Board-driven
/// (serve.rs).
pub fn on_board(engine: &crate::engine::Handle, board: &crate::model::Board) {
    if !tells_on(board, super::super::HANDING_OVER.load(std::sync::atomic::Ordering::SeqCst)) {
        return;
    }
    let dropped = take();
    if dropped.is_empty() {
        return;
    }
    let engine = engine.clone();
    // A send can wait on a session's queue locks, which whatever dropped these may still hold.
    std::thread::spawn(move || tell(&engine, dropped));
}

/// Tells each sender of `dropped` what became of its messages (`words`), naming each session they
/// were for as the board or the archive has it.
fn tell(engine: &crate::engine::Handle, dropped: Vec<Unread>) {
    let (board, archived) = engine.snapshot();
    let cfg = crate::config::current().ok();
    let origins = crate::origins::current();
    let reaches = |from: &str| crate::wakeask::live_sender(&board, &origins, from);
    let named = |to: &To| {
        let (account, id) = match to {
            To::Key(key) => return (key.clone(), board.session(key).or_else(|| archived.get(key)).map(|(_, s)| s.title.clone()).unwrap_or_default()),
            To::Hosted { account, id } => (account, id),
        };
        let shown = board.lanes.iter().flat_map(|l| &l.sessions).find(|s| s.hosted && s.account == *account && s.id == *id);
        if let Some(s) = shown {
            return (s.key.clone(), s.title.clone());
        }
        let harness = cfg.as_ref().and_then(|c| c.accounts.iter().find(|a| a.name == *account)).map(|a| crate::model::Harness::from_config(&a.harness));
        let key = harness.map_or_else(|| id.to_string(), |h| crate::model::Session::key_for(h, account, id));
        let title = archived.get(&key).map(|(_, s)| s.title.clone()).unwrap_or_default();
        (key, title)
    };
    for (to, text) in words(&dropped, named, reaches, crate::util::now_ms()) {
        if let Err(e) = crate::outbox::send_or_hold_codealong_outcome(engine, &to, &text) {
            eprintln!("codealong: couldn't tell {to} its message wasn't taken in: {e:#}");
        }
    }
}

/// What each sender in `dropped` is told, one message a sender, each in the order first dropped:
/// a paragraph for each session its messages were for (`named`: its key and title), saying which,
/// why they weren't taken in, how each began, and to send them again if they still matter. Each
/// goes to the session `reaches` says it's told at (the sender's live copy), and none to a sender
/// it says isn't, nor back to the session a message was for.
pub fn words(dropped: &[Unread], named: impl Fn(&To) -> (String, String), reaches: impl Fn(&str) -> Option<String>, now: i64) -> Vec<(String, String)> {
    let mut told: Vec<(String, Vec<String>)> = Vec::new();
    let mut groups: Vec<(&str, &To, Vec<&Unread>)> = Vec::new();
    for d in dropped {
        match groups.iter_mut().find(|(from, to, _)| *from == d.from && **to == d.to) {
            Some((_, _, list)) => list.push(d),
            None => groups.push((d.from.as_str(), &d.to, vec![d])),
        }
    }
    for (from, to, list) in groups {
        let (key, title) = named(to);
        let Some(at) = reaches(from).filter(|at| *at != key && from != key) else { continue };
        let said = paragraph(&key, &title, &list, now);
        match told.iter_mut().find(|(f, _)| *f == at) {
            Some((_, paras)) => paras.push(said),
            None => told.push((at, vec![said])),
        }
    }
    told.into_iter().map(|(from, paras)| (from, paras.join("\n\n"))).collect()
}

/// How the start of what one session's dropped messages said is cut.
const SAID_MOST: usize = 300;

/// The paragraph about the messages in `list`, all from one sender to the session `key`.
fn paragraph(key: &str, title: &str, list: &[&Unread], now: i64) -> String {
    let to = if title.trim().is_empty() { "a session Codealong runs".to_string() } else { crate::send::quoted(title) };
    let began = |u: &Unread| format!("“{}”", crate::util::clip(crate::send::from_an_agent(&u.text).unwrap_or(u.text.as_str()), SAID_MOST));
    let first = list.iter().map(|u| u.at).min().unwrap_or(now);
    let ended = list[0].ended;
    if let [one] = list {
        return format!("Your message to {to} ({key}), sent {}, wasn't taken in: {}. It began: {} Send it again if it still matters.", crate::util::ago_words(first, now), ended.why(false), began(one));
    }
    let each = list.iter().map(|u| began(u)).collect::<Vec<_>>().join("; ");
    format!("Your {} messages to {to} ({key}), the first sent {}, weren't taken in: {}. They began: {each} Send them again if they still matter.", list.len(), crate::util::ago_words(first, now), ended.why(true))
}

/// What a message `words` wrote comes to on its card: a part for each session it names, linked,
/// saying how many weren't taken in and why.
pub fn glance(text: &str) -> Option<crate::glance::Glance> {
    let parts = text.split("\n\n").map(part).collect::<Option<Vec<_>>>()?;
    Some(crate::glance::Glance { about: crate::glance::About::Other, parts, ..crate::glance::Glance::default() })
}

/// One paragraph of `words`'s as a card's part.
fn part(para: &str) -> Option<crate::glance::Part> {
    let rest = para.trim().strip_prefix("Your ")?;
    let (n, rest) = match rest.strip_prefix("message to ") {
        Some(rest) => (1, rest),
        None => {
            let (n, rest) = rest.split_once(" messages to ")?;
            (n.parse::<usize>().ok()?, rest)
        }
    };
    let (head, tail) = ["), sent ", "), the first sent "].iter().filter_map(|m| rest.split_once(m)).min_by_key(|(h, _)| h.len())?;
    let (to, key) = head.rsplit_once(" (")?;
    if key.is_empty() || key.contains(char::is_whitespace) || !key.contains(':') {
        return None;
    }
    let why = [Ended::Stopped, Ended::Failed, Ended::Restarted, Ended::Refused].into_iter().find(|e| tail.contains(&e.why(n > 1)))?.said();
    let title = to.strip_prefix('“').and_then(|s| s.strip_suffix('”')).unwrap_or_default().trim();
    let what = if n == 1 { "message".to_string() } else { format!("{n} messages") };
    Some(crate::glance::Part {
        session: Some(crate::glance::Named { key: key.to_string(), title: title.to_string() }),
        line: crate::glance::cut(&format!("{what} not taken in: {why}")),
        ..crate::glance::Part::default()
    })
}

/// Takes out what was noted for the session `id` (a queue's `Hosted` id, or its key) only, for a
/// test that runs beside others noting their own.
#[cfg(test)]
fn take_for(id: &str) -> Vec<Unread> {
    let mut all = DROPPED.lock().unwrap_or_else(|e| e.into_inner());
    let (mine, rest) = std::mem::take(&mut *all).into_iter().partition(|u| match &u.to {
        To::Key(key) => key == id,
        To::Hosted { account, id: i } => i == id || id.ends_with(&format!(":{account}:{i}")),
    });
    *all = rest;
    mine
}

/// `take_for`, as who sent each and why it was dropped, for the tests of the code that drops them.
#[cfg(test)]
pub(in crate::acp) fn dropped_for(id: &str) -> Vec<(String, Ended)> {
    take_for(id).into_iter().map(|u| (u.from, u.ended)).collect()
}

/// An agent's message as send.rs words it (`byline`), from the session `from`, for tests.
#[cfg(test)]
pub(in crate::acp) fn from_agent(from: &str, said: &str) -> String {
    format!("[Codealong · message from “Kestrel helper” (claude on work), not your user · answer only what it asks: `codealong session send {from} \"<answer>\"`]\n\n{said}")
}

#[cfg(test)]
mod tests {
    use super::super::{enqueue, make_as, return_all, return_on_error, return_waiting, QueueAuthor, StartingPrompt};
    use super::*;

    fn hosted(id: &str) -> Hosted {
        Hosted { account: "work".into(), id: id.into(), ..Hosted::default() }
    }

    fn named(to: &To) -> (String, String) {
        let key = match to {
            To::Key(key) => key.clone(),
            To::Hosted { account, id } => format!("claude:{account}:{id}"),
        };
        (key, "Fix the atlas build".into())
    }

    /// Every sender still runs where it sent from.
    fn everyone(from: &str) -> Option<String> {
        Some(from.to_string())
    }

    #[test]
    fn a_stop_tells_each_agent_once_of_what_it_sent_and_leaves_the_rest_as_they_were() {
        let mut h = hosted("unread-stop");
        let user = enqueue(&mut h, "Also check the tests.".into(), Some(QueueAuthor::User));
        enqueue(&mut h, crate::send::by_codealong("PR merged."), Some(QueueAuthor::Codealong));
        enqueue(&mut h, from_agent("claude:work:helper", "May I merge the northwind fix?"), Some(QueueAuthor::Agent));
        enqueue(&mut h, from_agent("claude:work:helper", "Also: the deploy is ready."), Some(QueueAuthor::Agent));
        enqueue(&mut h, from_agent("codex:work:other", "Done with the kestrel docs."), Some(QueueAuthor::Agent));
        // Edited from an agent's message and sent again: the user's now.
        let edited = enqueue(&mut h, from_agent("claude:work:helper", "Edited by the user."), Some(QueueAuthor::User));
        // A side conversation's: no session to tell.
        enqueue(&mut h, "[Codealong · from your side conversation (side s1): a copy of this conversation your user asked questions in, which wrote these words when they asked it to tell you; not your user's own · reply here]\n\nLook at line 4.".into(), Some(QueueAuthor::Agent));

        for m in h.queue.iter_mut() {
            m.at = 1_000;
        }
        let (_, returned) = return_waiting(&mut h, Ended::Stopped);
        assert!(returned);
        assert_eq!(h.returned.iter().map(|m| m.id.clone()).collect::<Vec<_>>(), vec![user.id, edited.id]);

        let dropped = take_for("unread-stop");
        assert_eq!(dropped.iter().map(|d| (d.from.as_str(), d.ended)).collect::<Vec<_>>(), vec![("claude:work:helper", Ended::Stopped), ("claude:work:helper", Ended::Stopped), ("codex:work:other", Ended::Stopped)]);
        assert!(take_for("unread-stop").is_empty(), "each is taken once");

        let now = 1_000 + 5 * 60_000;
        let told = words(&dropped, named, everyone, now);
        assert_eq!(told.len(), 2, "one message a sender: {told:?}");
        let (to, text) = &told[0];
        assert_eq!(to, "claude:work:helper");
        assert_eq!(text, "Your 2 messages to “Fix the atlas build” (claude:work:unread-stop), the first sent 5 minutes ago, weren't taken in: its turn was stopped before it took them in. They began: “May I merge the northwind fix?”; “Also: the deploy is ready.” Send them again if they still matter.");
        assert_eq!(told[1].0, "codex:work:other");
        assert_eq!(told[1].1, "Your message to “Fix the atlas build” (claude:work:unread-stop), sent 5 minutes ago, wasn't taken in: its turn was stopped before it took it in. It began: “Done with the kestrel docs.” Send it again if it still matters.");
    }

    #[test]
    fn a_turn_ending_on_an_error_tells_the_sender_it_ended_so() {
        let mut h = hosted("unread-error");
        h.starting_prompt = Some(StartingPrompt::new(make_as(from_agent("claude:work:parent", "Approve the plan?"), Some(QueueAuthor::Agent)), None));
        enqueue(&mut h, "Keep going.".into(), Some(QueueAuthor::User));
        h.error = Some("The reply ran out of room.".into());
        assert!(return_on_error(&mut h));
        let dropped = take_for("unread-error");
        assert_eq!(dropped.iter().map(|d| (d.from.as_str(), d.ended)).collect::<Vec<_>>(), vec![("claude:work:parent", Ended::Failed)]);
        let told = words(&dropped, named, everyone, dropped[0].at);
        assert_eq!(told, vec![("claude:work:parent".to_string(), "Your message to “Fix the atlas build” (claude:work:unread-error), sent just now, wasn't taken in: its turn ended on an error before it took it in. It began: “Approve the plan?” Send it again if it still matters.".to_string())]);
        // A turn stopped with `cancelled` ends with no error: it was stopped.
        let mut h = hosted("unread-cancelled");
        enqueue(&mut h, from_agent("claude:work:parent", "Still there?"), Some(QueueAuthor::Agent));
        return_all(&mut h, Ended::Stopped);
        assert_eq!(take_for("unread-cancelled").iter().map(|d| d.ended).collect::<Vec<_>>(), vec![Ended::Stopped]);
    }

    #[test]
    fn a_message_queued_before_authors_were_kept_is_told_by_its_byline() {
        let mut h = hosted("unread-legacy");
        h.queue.push(HeldPrompt { id: "acp-q-1".into(), at: 1, text: from_agent("claude:work:old", "From an older build."), author: None, bot_voice: false });
        h.queue.push(HeldPrompt { id: "acp-q-2".into(), at: 2, text: "Typed by the user.".into(), author: None, bot_voice: false });
        h.queue.push(HeldPrompt { id: "acp-q-3".into(), at: 3, text: crate::send::by_codealong("PR merged."), author: None, bot_voice: false });
        return_all(&mut h, Ended::Stopped);
        assert_eq!(h.returned.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec!["acp-q-2"]);
        assert_eq!(take_for("unread-legacy").iter().map(|d| d.from.as_str()).collect::<Vec<_>>(), vec!["claude:work:old"]);
    }

    #[test]
    fn what_one_build_noted_goes_to_the_next_and_waits_for_a_board_that_says_who_runs() {
        let mut h = hosted("unread-handed");
        enqueue(&mut h, from_agent("claude:work:helper", "Approve the atlas plan?"), Some(QueueAuthor::Agent));
        return_all(&mut h, Ended::Stopped);
        note_key("claude:work:unread-handed-key", [&make_as(from_agent("claude:work:helper", "And this?"), Some(QueueAuthor::Agent))], Ended::Restarted);
        let noted = [take_for("unread-handed"), take_for("claude:work:unread-handed-key")].concat();
        assert_eq!(noted.len(), 2);
        // The next build reads what this one wrote into the hand-over (serve.rs `Handover`).
        let carried: Vec<Unread> = serde_json::from_str(&serde_json::to_string(&noted).unwrap()).unwrap();
        take_over(carried);
        // Before the first scan, a board can't say which senders run: nothing is taken.
        let engine = crate::engine::Handle::for_tests();
        on_board(&engine, &crate::model::Board::default());
        on_board(&engine, &crate::model::Board { rev: 1, loading: true, ..crate::model::Board::default() });
        assert_eq!([take_for("unread-handed"), take_for("claude:work:unread-handed-key")].concat(), noted);
        // Nor does a board a server publishes as it hands over, whose notes go to the next build.
        let scanned = crate::model::Board { rev: 2, ..crate::model::Board::default() };
        assert!(tells_on(&scanned, false));
        assert!(!tells_on(&scanned, true));
    }

    #[test]
    fn a_session_isnt_told_of_its_own_message_and_one_sender_hears_of_two_sessions_at_once() {
        let d = |id: &str, from: &str| Unread { to: To::Hosted { account: "work".into(), id: id.into() }, from: from.into(), text: from_agent(from, "Hi."), at: 0, ended: Ended::Failed };
        let told = words(&[d("a", "claude:work:a"), d("a", "claude:work:b"), d("c", "claude:work:b")], named, everyone, 0);
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(told[0].0, "claude:work:b");
        assert_eq!(told[0].1.matches("Your message to").count(), 2);
    }

    #[test]
    fn only_a_sender_still_running_here_is_told_and_at_the_copy_it_moved_to() {
        let session = |key: &str, live: bool, archived: bool| crate::model::Session { live, archived, hosted: true, ..crate::fixtures::session(key) };
        let sessions = vec![
            session("claude:work:asleep", false, false),
            session("claude:work:awake", true, false),
            session("claude:work:copy", true, false),
            session("claude:work:gone", true, true),
        ];
        let board = crate::model::Board { lanes: vec![crate::fixtures::lane("/r/atlas", sessions)], ..crate::model::Board::default() };
        let mut origins = crate::origins::Store::default();
        origins.record_move("claude:work:moved", "claude:work:copy", 1, None);
        let reaches = |from: &str| crate::wakeask::live_sender(&board, &origins, from);
        let d = |from: &str| Unread { to: To::Hosted { account: "work".into(), id: "parent".into() }, from: from.into(), text: from_agent(from, "Approve?"), at: 0, ended: Ended::Stopped };
        let dropped = [d("claude:work:asleep"), d("claude:work:awake"), d("claude:work:moved"), d("claude:work:gone"), d("@mini:claude:work:far")];
        let told = words(&dropped, named, reaches, 0).into_iter().map(|(to, _)| to).collect::<Vec<_>>();
        // A session Codealong runs and has put away isn't loaded again to be told, nor is an
        // archived one, nor one on another device, which this Mac's board doesn't run.
        assert_eq!(told, vec!["claude:work:awake", "claude:work:copy"]);
    }

    #[test]
    fn its_card_names_the_sessions_and_why() {
        let d = |id: &str, n: i64, ended| Unread { to: To::Hosted { account: "work".into(), id: id.into() }, from: "claude:work:x".into(), text: from_agent("claude:work:x", "Hi."), at: n, ended };
        let restarted = Unread { to: To::Key("codex:work:c".into()), ..d("c", 3, Ended::Restarted) };
        let named = |to: &To| match to {
            To::Key(key) => (key.clone(), "Atlas c".to_string()),
            To::Hosted { account, id } => (format!("claude:{account}:{id}"), format!("Atlas {id}")),
        };
        let told = words(&[d("a", 0, Ended::Stopped), d("a", 1, Ended::Stopped), d("b", 2, Ended::Failed), restarted, d("e", 4, Ended::Refused)], named, everyone, 60_000);
        assert!(told[0].1.contains("Your message to “Atlas c” (codex:work:c), sent just now, wasn't taken in: its turn ended as Codealong restarted, before it took it in."), "{}", told[0].1);
        assert!(told[0].1.contains("Your message to “Atlas e” (claude:work:e), sent just now, wasn't taken in: the turn it was taking refused it."), "{}", told[0].1);
        let g = crate::glance::of_single(&told[0].1);
        let parts = g.parts.iter().map(|p| (p.session.as_ref().map(|s| (s.key.as_str(), s.title.as_str())), p.line.as_str())).collect::<Vec<_>>();
        assert_eq!(
            parts,
            vec![
                (Some(("claude:work:a", "Atlas a")), "2 messages not taken in: its turn was stopped"),
                (Some(("claude:work:b", "Atlas b")), "message not taken in: its turn ended on an error"),
                (Some(("codex:work:c", "Atlas c")), "message not taken in: its turn ended as Codealong restarted"),
                (Some(("claude:work:e", "Atlas e")), "message not taken in: its turn refused it"),
            ]
        );
        assert!(glance("Your message to “X” (claude:a:b), sent just now, wasn't sent: gone. It began: “x”").is_none(), "the outbox's own word isn't read as this");
    }
}
