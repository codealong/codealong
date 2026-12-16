//! Other agents' messages a session Codealong runs dropped from its queue unread, and telling the
//! agents that sent them.
//!
//! When a turn is stopped, or ends on an error, nothing that waited behind it is sent (queue.rs
//! `return_all`, `return_waiting`): the user's own prompts go back to the reply box, and
//! Codealong's own messages (a PR's news, a review, a helper's news) are dropped, with nobody to
//! tell. An agent that sent one with `codealong session send` (a helper asking its parent for an
//! approval, say) would never learn it wasn't read, and would wait on an answer that can't come.
//! So each such message is noted here as it's dropped (`note`), and the server tells its sender
//! (`tell`, run on the board's next change, serve.rs) as Codealong tells a sender why its held
//! wake didn't go (wakeask.rs `live_sender`): only where the sender, or the copy it moved to, still
//! runs on this Mac, unarchived, since Codealong's word never starts or loads a session again (one
//! stopped, or put away as Codealong puts away a session it runs, would spend a turn on it), and
//! as Codealong's own message, held while the sender waits on its user (outbox.rs
//! `send_or_hold_codealong`). It says which session the message was for, that its turn was stopped
//! or ended on an error before it took the message in, how it began, and to send it again if it
//! still matters. What one session sent and was dropped at once goes to it as one message.
//!
//! The sender is the one its byline's answer command names (send.rs `sender_key_of`, as a queued
//! message's card names it), which Codealong wrote and which an agent's queued message keeps as
//! long as it's queued: one the user edits and sends again is theirs, and goes back to the reply
//! box. A side conversation's message, or one sent from a command line no session ran, names no
//! session, and nobody is told; nor is a session on another device, which this Mac's board
//! doesn't run (`@<device>:…`).

use std::sync::Mutex;

use super::super::Hosted;
use super::HeldPrompt;

/// How the turn ended that dropped what waited behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Stopped,
    Failed,
}

impl Ended {
    /// Why its messages weren't taken in, as the sender is told (`words`) and its card reads it
    /// back (`glance`).
    fn why(self, plural: bool) -> String {
        let them = if plural { "them" } else { "it" };
        match self {
            Ended::Stopped => format!("its turn was stopped before it took {them} in"),
            Ended::Failed => format!("its turn ended on an error before it took {them} in"),
        }
    }
}

/// An agent's message a session's queue dropped unread.
#[derive(Clone, Debug, PartialEq)]
pub struct Unread {
    /// The session it was for, by its account and id: a session's queue doesn't know its key.
    account: String,
    id: String,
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
    let found: Vec<Unread> = dropped
        .into_iter()
        .filter_map(|e| {
            let from = sender(e)?.to_string();
            Some(Unread { account: h.account.clone(), id: h.id.clone(), from, text: e.text.clone(), at: e.at, ended })
        })
        .collect();
    if !found.is_empty() {
        DROPPED.lock().unwrap_or_else(|e| e.into_inner()).extend(found);
    }
}

/// What was dropped since it was last taken.
pub fn take() -> Vec<Unread> {
    std::mem::take(&mut *DROPPED.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Tells each sender of `dropped` what became of its messages (`words`), naming each session they
/// were for as the board or the archive has it.
pub fn tell(engine: &crate::engine::Handle, dropped: Vec<Unread>) {
    let (board, archived) = engine.snapshot();
    let cfg = crate::config::current().ok();
    let origins = crate::origins::current();
    let reaches = |from: &str| crate::wakeask::live_sender(&board, &origins, from);
    let named = |account: &str, id: &str| {
        let shown = board.lanes.iter().flat_map(|l| &l.sessions).find(|s| s.hosted && s.account == account && s.id == id);
        if let Some(s) = shown {
            return (s.key.clone(), s.title.clone());
        }
        let harness = cfg.as_ref().and_then(|c| c.accounts.iter().find(|a| a.name == account)).map(|a| crate::model::Harness::from_config(&a.harness));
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
/// a paragraph for each session its messages were for (`named`: its key and title, from its
/// account and id), saying which, why they weren't taken in, how each began, and to send them
/// again if they still matter. Each goes to the session `reaches` says it's told at (the sender's
/// live copy), and none to a sender it says isn't, nor back to the session a message was for.
pub fn words(dropped: &[Unread], named: impl Fn(&str, &str) -> (String, String), reaches: impl Fn(&str) -> Option<String>, now: i64) -> Vec<(String, String)> {
    let mut told: Vec<(String, Vec<String>)> = Vec::new();
    let mut groups: Vec<(&str, (&str, &str), Vec<&Unread>)> = Vec::new();
    for d in dropped {
        match groups.iter_mut().find(|(from, to, _)| *from == d.from && *to == (d.account.as_str(), d.id.as_str())) {
            Some((_, _, list)) => list.push(d),
            None => groups.push((d.from.as_str(), (d.account.as_str(), d.id.as_str()), vec![d])),
        }
    }
    for (from, (account, id), list) in groups {
        let (key, title) = named(account, id);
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
    let why = if tail.contains(&Ended::Stopped.why(n > 1)) {
        "its turn was stopped"
    } else if tail.contains(&Ended::Failed.why(n > 1)) {
        "its turn ended on an error"
    } else {
        return None;
    };
    let title = to.strip_prefix('“').and_then(|s| s.strip_suffix('”')).unwrap_or_default().trim();
    let what = if n == 1 { "message".to_string() } else { format!("{n} messages") };
    Some(crate::glance::Part {
        session: Some(crate::glance::Named { key: key.to_string(), title: title.to_string() }),
        line: crate::glance::cut(&format!("{what} not taken in: {why}")),
        ..crate::glance::Part::default()
    })
}

/// Takes out what was noted for the session `id` only, for a test that runs beside others noting
/// their own.
#[cfg(test)]
pub(in crate::acp) fn take_for(id: &str) -> Vec<Unread> {
    let mut all = DROPPED.lock().unwrap_or_else(|e| e.into_inner());
    let (mine, rest) = std::mem::take(&mut *all).into_iter().partition(|u| u.id == id);
    *all = rest;
    mine
}

#[cfg(test)]
mod tests {
    use super::super::{enqueue, make_as, return_all, return_on_error, return_waiting, QueueAuthor, StartingPrompt};
    use super::*;

    /// An agent's message as send.rs words it (`byline`), from the session `from`.
    fn from_agent(from: &str, said: &str) -> String {
        format!("[Codealong · message from “Kestrel helper” (claude on work), not your user · answer only what it asks: `codealong session send {from} \"<answer>\"`]\n\n{said}")
    }

    fn hosted(id: &str) -> Hosted {
        Hosted { account: "work".into(), id: id.into(), ..Hosted::default() }
    }

    fn named(account: &str, id: &str) -> (String, String) {
        (format!("claude:{account}:{id}"), "Fix the atlas build".into())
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
        let (_, returned) = return_waiting(&mut h);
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
    fn a_session_isnt_told_of_its_own_message_and_one_sender_hears_of_two_sessions_at_once() {
        let d = |id: &str, from: &str| Unread { account: "work".into(), id: id.into(), from: from.into(), text: from_agent(from, "Hi."), at: 0, ended: Ended::Failed };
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
        let d = |from: &str| Unread { account: "work".into(), id: "parent".into(), from: from.into(), text: from_agent(from, "Approve?"), at: 0, ended: Ended::Stopped };
        let dropped = [d("claude:work:asleep"), d("claude:work:awake"), d("claude:work:moved"), d("claude:work:gone"), d("@mini:claude:work:far")];
        let told = words(&dropped, named, reaches, 0).into_iter().map(|(to, _)| to).collect::<Vec<_>>();
        // A session Codealong runs and has put away isn't loaded again to be told, nor is an
        // archived one, nor one on another device, which this Mac's board doesn't run.
        assert_eq!(told, vec!["claude:work:awake", "claude:work:copy"]);
    }

    #[test]
    fn its_card_names_the_sessions_and_why() {
        let d = |id: &str, n: i64, ended| Unread { account: "work".into(), id: id.into(), from: "claude:work:x".into(), text: from_agent("claude:work:x", "Hi."), at: n, ended };
        let told = words(&[d("a", 0, Ended::Stopped), d("a", 1, Ended::Stopped), d("b", 2, Ended::Failed)], |a, id| (format!("claude:{a}:{id}"), format!("Atlas {id}")), everyone, 60_000);
        let g = crate::glance::of_single(&told[0].1);
        let parts = g.parts.iter().map(|p| (p.session.as_ref().map(|s| (s.key.as_str(), s.title.as_str())), p.line.as_str())).collect::<Vec<_>>();
        assert_eq!(parts, vec![(Some(("claude:work:a", "Atlas a")), "2 messages not taken in: its turn was stopped"), (Some(("claude:work:b", "Atlas b")), "message not taken in: its turn ended on an error")]);
        assert!(glance("Your message to “X” (claude:a:b), sent just now, wasn't sent: gone. It began: “x”").is_none(), "the outbox's own word isn't read as this");
    }
}
