//! A boundary member's message to a session on another of your machines (`codealong session send
//! '@<device>:<key>'`), held for you as one to a session here is (letout.rs), in the same store and
//! on the same card, where the boundary says so (`BoundaryCfg::send_to_machines`). Without that
//! it's turned down, as everything else a boundary keeps on its machine is.
//!
//! What you let out is what you read: the text as it's written, the pictures that go with it by
//! their very bytes (`Going`), to that one session, once. A picture that changed since makes it
//! another message, which asks you again under an id of its own. Only you answer, here or from your
//! phone: not the command, which may turn down other asks, nor another Mac, nor a voice
//! (call/queue/words.rs `for_the_screen`). It goes as the agent's own message (actions/linked.rs
//! `send_let_out`), which that machine takes as any agent's from here, never as yours: letting it
//! out doesn't make it your word. That machine is told you let it out (`proto::LET_OUT`), since a
//! boundary of its own turns down what agents elsewhere send into it.
//!
//! Its sender hears that it's held, then what came of it: sent, kept in, not reached (it's held
//! still, and you send it again from the card), gone after a day, or that it may have arrived, when
//! that machine was asked and never said. That one isn't held again, lest it arrive twice. A send
//! the server stopped in the middle of is such a one too (`There::sending`).
//!
//! Letting one out lets the session it went to answer it (`Replies`): its messages to the sender
//! come in, which a boundary here turns down from any other agent on another machine, until the
//! sender is archived or the boundary stops sending to machines.

use codealong_peer::api::{CrossingThere, FileGoing, KeptThere, SessionBoundary};
use codealong_peer::proto;
use sha2::{Digest, Sha256};

use super::*;
use crate::config::BoundaryCfg;
use crate::peerfeed::{remote_key, split_remote};
use crate::peers::{NoAnswer, Peers};

/// What an ask for another machine has beside the rest of it (`Ask::there`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct There {
    /// What that machine was called when it was held.
    pub machine: String,
    /// The account of the session it's for; empty for a bot.
    #[serde(default)]
    pub account: String,
    #[serde(default)]
    pub kept: KeptThere,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Going>,
    /// Why it didn't go when you last sent it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    /// When it began to go (epoch ms): it's on no card meanwhile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sending: Option<i64>,
}

/// A picture that goes with a held message, as it was when you were asked.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Going {
    #[serde(flatten)]
    pub file: FileGoing,
    /// The SHA-256 of its bytes, as hex.
    pub sha256: String,
}

/// A session on another machine that may answer one in a boundary here, which you let write to it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Replies {
    /// Whose messages come in, by its key here (`@<device>:<key>`).
    pub from: String,
    /// Where: the session, or the bot (`bot:<id>`) it was sent for.
    pub to: String,
    /// The boundary it was let out of.
    pub group: String,
    /// When (epoch ms).
    pub at: i64,
}

/// What anyone but you is told who answers one.
pub(crate) const ONLY_YOU: &str = "Only you answer a message leaving a boundary for another machine: in Codealong on this machine, or from your phone.";

/// What its agent is told of one that may have arrived.
const MAYBE: &str = "Codealong couldn't tell whether it arrived. Don't send it again";

static PEERS: Mutex<Option<Peers>> = Mutex::new(None);

/// Your other devices, which the server has from its start; and the clock of this server
/// (`since`) starts.
pub(super) fn start(peers: Option<Peers>) {
    since();
    *PEERS.lock().unwrap_or_else(|e| e.into_inner()) = peers;
}

fn peers() -> Option<Peers> {
    PEERS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// When this server started: one that began to go before was another server's.
fn since() -> i64 {
    static SINCE: OnceLock<i64> = OnceLock::new();
    *SINCE.get_or_init(now_ms)
}

/// The pictures `text` takes with it, by their bytes now. What's in any other file isn't on the card
/// you read before you let the message out, so a message with one is never held: it's the error.
fn going(text: &str, machine: &str) -> Result<Vec<Going>, String> {
    use crate::attachments::{files_dir, going_with_in, images_dir, names_in, FILES};
    let files = going_with_in(text, &images_dir(), &files_dir());
    if let Some((_, file)) = files.iter().find(|(path, _)| path.starts_with(FILES)) {
        return Err(format!("“{}” is a file, and only images go to {machine} with a message out of a boundary, so nothing was sent. Put what's in it in the text.", crate::util::file_name(file)));
    }
    let names = names_in(text);
    files
        .into_iter()
        .map(|(path, file)| {
            let bytes = crate::actions::image_to_send(&file)?;
            let name = names.iter().find(|(p, n)| *p == path && !n.trim().is_empty()).map_or_else(|| path.clone(), |(_, n)| n.clone());
            Ok(Going { file: FileGoing { name, path, size: bytes.len() as u64 }, sha256: hash(&bytes) })
        })
        .collect()
}

fn hash(bytes: &[u8]) -> String {
    data_encoding::HEXLOWER.encode(&Sha256::digest(bytes))
}

/// Which boundary there keeps the session `own` of `device`, beside `group` here, asked of it.
fn kept_there(peers: &Peers, device: &str, own: &str, group: &str) -> KeptThere {
    if peers.knows(device, proto::LET_OUT) != Some(true) {
        return KeptThere::Unsaid;
    }
    let said = crate::actions::ask_device(peers, api::SESSION_BOUNDARY, device, serde_json::json!({ "key": own })).and_then(crate::actions::typed::<SessionBoundary>);
    match said.map(|b| b.boundary) {
        Err(_) => KeptThere::Unsaid,
        Ok(None) => KeptThere::None,
        Ok(Some(name)) if name == group => KeptThere::Same { name },
        Ok(Some(name)) => KeptThere::Other { name },
    }
}

/// Holds the message `text` of the session `from`, in the boundary `group`, to `to` on another
/// machine for you to let out, or turns it down where `group` doesn't send there. What its agent is
/// told.
pub(crate) fn hold(engine: &Handle, peers: &Peers, from: &Session, group: &BoundaryCfg, to: &str, text: &str, fyi: bool) -> Result<Sent, String> {
    let name = group.name.trim();
    let (device, own) = split_remote(to).ok_or("That session isn't on another machine.")?;
    let machine = peers.name(device);
    if !group.send_to_machines {
        return Err(format!("Your session is in the boundary {name}, which keeps its messages on this machine, so nothing was sent. Your user can have Codealong ask them to send each one instead: Settings › Boundaries › {name} › Your other machines."));
    }
    if text.trim().is_empty() {
        return Err("There's nothing to send.".into());
    }
    let found = peers.find_there(device, own).ok_or_else(|| format!("{machine} doesn't list {own}, so nothing was sent. It may be archived there."))?;
    let q = quoted(&found.title);
    if found.archived {
        return Err(format!("{q} is archived on {machine}, so nothing was sent."));
    }
    let there = There { files: going(text, &machine)?, kept: kept_there(peers, device, &found.own, name), account: found.account, machine: machine.clone(), ..There::default() };
    let at = now_ms();
    let a = Ask { id: next_id(at), asker: from.key.clone(), key: remote_key(device, &found.own), title: found.title.clone(), group: name.into(), text: Some(text.into()), fyi, asker_title: from.title.trim().to_string(), question: None, there: Some(there), at };
    match keep(engine, a).map_err(|e| format!("{q} is on {machine}, outside the boundary {name} your session is in, so nothing was sent. {e}"))? {
        Asked::Asked => Ok(crate::send::sent(format!("{q} is on {machine}, and your session is in the boundary {name}, so Codealong holds your message for your user to read and send (for up to a day), on your session once this turn ends. It goes exactly as you wrote it, as yours. You'll be told what came of it. Don't send it again."))),
        Asked::Already => Ok(crate::send::sent(format!("Codealong already holds that message to {q} on {machine} for your user to send, so it wasn't held twice."))),
        Asked::Full => Err(format!("{q} is on {machine}, outside the boundary {name} your session is in, and {MOST} asks of yours wait on your user already, so nothing was sent.")),
    }
}

impl There {
    /// What the card of `a` says of where it goes.
    pub(super) fn card(&self, a: &Ask) -> CrossingThere {
        let stopped = split_remote(&a.key).and_then(|(device, own)| peers()?.find_there(device, own)).is_some_and(|f| f.stopped);
        CrossingThere { machine: self.machine.clone(), account: self.account.clone(), kept: self.kept.clone(), stopped, files: self.files.iter().map(|g| g.file.clone()).collect(), failed: self.failed.clone(), until: a.at + KEEP_MS }
    }
}

/// Asks the machine the ask `a` is for which boundary keeps its session, where it was away or from
/// before it could say when the message was held, and keeps what it says.
pub(super) fn learn_kept(a: &mut Ask) {
    let Some(there) = a.there.as_mut().filter(|t| t.kept == KeptThere::Unsaid) else { return };
    let (Some(peers), Some((device, own))) = (peers(), split_remote(&a.key)) else { return };
    there.kept = kept_there(&peers, device, own, &a.group);
    if there.kept == KeptThere::Unsaid {
        return;
    }
    let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = st.asks.iter_mut().find(|o| o.id == a.id).and_then(|o| o.there.as_mut()) {
        t.kept = there.kept.clone();
        keep_store(&st);
    }
}

/// Whether the ask `id` is one only you answer, turned down as well as let out.
pub(crate) fn only_yours(id: &str) -> bool {
    is_id(id) && store().lock().is_ok_and(|st| st.asks.iter().any(|a| a.id == id && a.there.is_some()))
}

fn keep_store(st: &Store) {
    if let Err(e) = save(st) {
        eprintln!("Couldn't save let-out.json: {e:#}");
    }
}

impl Store {
    /// Takes the ask `id` of `asker` off its card as it starts to go, at `now`.
    fn start_sending(&mut self, asker: &str, id: &str, now: i64) -> Option<Ask> {
        let a = self.asks.iter_mut().find(|a| a.asker == asker && a.id == id && !a.going() && now - a.at <= KEEP_MS)?;
        a.there.as_mut()?.sending = Some(now);
        Some(a.clone())
    }

    /// Ends the ask `id`, letting the session it went to answer `to`.
    fn went(&mut self, id: &str, to: &str, now: i64) {
        let Some(i) = self.asks.iter().position(|a| a.id == id) else { return };
        let a = self.asks.remove(i);
        self.let_answer(Replies { from: a.key, to: to.into(), group: a.group, at: now });
    }

    fn let_answer(&mut self, r: Replies) {
        if !self.replies.iter().any(|o| (&o.from, &o.to, &o.group) == (&r.from, &r.to, &r.group)) {
            self.replies.push(r);
        }
    }

    /// Puts the ask `id` back on its card, saying `why` it didn't go; with `files`, as another ask,
    /// since those aren't the ones you were shown. Whether it hadn't failed before.
    fn back(&mut self, id: &str, why: &str, files: Option<Vec<Going>>, now: i64) -> bool {
        let Some(a) = self.asks.iter_mut().find(|a| a.id == id) else { return false };
        let Some(there) = a.there.as_mut() else { return false };
        there.sending = None;
        let first = there.failed.replace(why.to_string()).is_none();
        if let Some(files) = files {
            there.files = files;
            a.id = next_id(now);
        }
        first
    }

    /// Takes out what you left for a day, and what a server before this one, which started at
    /// `since`, was sending when it stopped: the first weren't sent, the second may have been.
    fn lapsed(&mut self, now: i64, since: i64) -> (Vec<Ask>, Vec<Ask>) {
        let (cut, rest): (Vec<Ask>, Vec<Ask>) = std::mem::take(&mut self.asks).into_iter().partition(|a| a.there.as_ref().and_then(|t| t.sending).is_some_and(|at| at < since));
        let (old, kept): (Vec<Ask>, Vec<Ask>) = rest.into_iter().partition(|a| a.there.is_some() && !a.going() && now - a.at > KEEP_MS);
        self.asks = kept;
        (old, cut)
    }

    /// Whether a message from any of `from` may come in to `to`, a session or a bot a boundary
    /// keeps, as the answer to one you let out (`Replies`).
    fn lets_reply(&self, cfg: &Config, from: &[String], to: &str) -> bool {
        self.replies.iter().any(|r| r.to == to && from.contains(&r.from) && crate::boundary::named(cfg, &r.group).is_some_and(|b| b.send_to_machines))
    }
}

/// `Store::lets_reply`. Never outside the server.
pub(crate) fn lets_reply(cfg: &Config, from: &[String], to: &str) -> bool {
    runs() && store().lock().is_ok_and(|st| st.lets_reply(cfg, from, to))
}

/// Sends the message `a` across (`Says::across`), each picture only as the bytes you were shown.
pub(super) fn across(engine: &Handle, a: &Ask) -> Result<String, NoAnswer> {
    let peers = peers().ok_or_else(|| NoAnswer::Not("Codealong isn't linked with your other machines yet.".into()))?;
    let (there, text) = (a.there.clone().unwrap_or_default(), a.text.as_deref().unwrap_or_default());
    let may_go = |path: &str, bytes: &[u8]| match there.files.iter().any(|g| g.file.path == path && g.sha256 == hash(bytes)) {
        true => Ok(()),
        false => Err("A picture in it changed as it was sent.".to_string()),
    };
    let old = split_remote(&a.key).is_some_and(|(device, _)| peers.knows(device, proto::LET_OUT) == Some(false));
    crate::actions::send_let_out(engine, &peers, &a.asker, &a.key, text, a.fyi, &may_go).map_err(|e| match e {
        // Retire once no linked Mac is without `proto::LET_OUT`: one from before takes nothing into
        // a boundary of its own, whoever let it out here.
        NoAnswer::Not(why) if old && why.contains("boundary") => NoAnswer::Not(format!("{why} Update Codealong on {} for it to take this.", there.machine)),
        e => e,
    })
}

/// Changes the store, and has the board built again with it.
fn change<R>(engine: &Handle, f: impl FnOnce(&mut Store) -> R) -> R {
    let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
    let r = f(&mut st);
    keep_store(&st);
    drop(st);
    engine.hosted_changed();
    r
}

/// Takes the ask `id` of the session `key` off its card to go, saved before anything is sent, so a
/// second answer finds nothing to send twice and the next server knows it was going.
fn start_sending(engine: &Handle, key: &str, id: &str) -> Result<Ask, String> {
    let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
    let before = st.clone();
    let a = st.start_sending(key, id, now_ms()).ok_or("It isn't waiting on that any more.")?;
    if let Err(e) = save(&st) {
        *st = before;
        return Err(format!("Couldn't save let-out.json, so nothing was sent: {e:#}"));
    }
    drop(st);
    engine.hosted_changed();
    Ok(a)
}

/// Sends the ask `id` of the session `key` as you let it out, and tells its agent what came of it.
/// What you're told.
pub(super) fn send(engine: &Handle, says: &impl Says, key: &str, id: &str) -> Result<Value, String> {
    let a = start_sending(engine, key, id)?;
    let (there, text) = (a.there.clone().unwrap_or_default(), a.text.as_deref().unwrap_or_default());
    let (machine, group) = (there.machine.as_str(), a.group.as_str());
    let q = format!("{} on {machine}", quoted(&a.title));
    let told = format!("Your user let your message to {q} ({}) out of the boundary {group}", a.key);
    // Who that session will answer, worked out before it goes.
    let to = crate::actions::answers_to(engine, key);
    let sent = match going(text, machine) {
        Ok(files) if files != there.files => {
            let why = "A picture in it changed since you were asked: look at it again.";
            change(engine, |st| st.back(id, why, Some(files), now_ms()));
            return Err(format!("{why} It wasn't sent, and is held for you still."));
        }
        Ok(_) => says.across(engine, &a),
        Err(why) => Err(NoAnswer::Not(why)),
    };
    match sent {
        Ok(said) => {
            change(engine, |st| st.went(id, &to, now_ms()));
            // An answer comes as their messages do, which remote control here lets in.
            let shut = !a.fyi && peers().is_some_and(|p| !p.takes_messages());
            let theirs = Some(said.trim()).filter(|s| !s.is_empty()).map(|s| format!(" {machine} says: {s}")).unwrap_or_default();
            let answer = match (a.fyi, shut) {
                (true, _) => "",
                (_, true) => " An answer can't come back while remote control is off on this machine (Settings › Devices).",
                _ => " If it answers, its message comes to you here.",
            };
            says.tell(engine, key, format!("{told}, and it was sent, as yours.{theirs}{answer}"));
            Ok(Value::String(format!("Sent it to {q}.{}", if shut { answer } else { "" })))
        }
        Err(NoAnswer::Lost(why)) => {
            change(engine, |st| st.went(id, &to, now_ms()));
            says.tell(engine, key, format!("{told}, and {MAYBE}. {why}"));
            Err(format!("{why} It may have arrived, so it isn't held any more: look there before it's sent again."))
        }
        Err(NoAnswer::Not(why)) => {
            if change(engine, |st| st.back(id, &why, None, now_ms())) {
                says.tell(engine, key, format!("{told}, and it couldn't be sent: {why} Codealong holds it still, for them to send again. Don't send it again yourself."));
            }
            Err(format!("{why} It wasn't sent, and is held for you still."))
        }
    }
}

/// Drops, as each board comes, what lapsed (`Store::lapsed`), telling each sender where it's still
/// live, and what let a session answer one that's `gone`.
pub(super) fn on_board(engine: &Handle, gone: impl Fn(&str) -> bool) {
    let (old, cut) = {
        let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
        if st.replies.is_empty() && !st.asks.iter().any(|a| a.there.is_some()) {
            return;
        }
        let before = (st.asks.len(), st.replies.len());
        let (old, cut) = st.lapsed(now_ms(), since());
        for a in &cut {
            st.let_answer(Replies { from: a.key.clone(), to: crate::actions::answers_to(engine, &a.asker), group: a.group.clone(), at: a.at });
        }
        st.replies.retain(|r| r.to.starts_with(crate::bots::PREFIX) || !gone(&r.to));
        if before == (st.asks.len(), st.replies.len()) {
            return;
        }
        keep_store(&st);
        (old, cut)
    };
    engine.hosted_changed();
    let tell = |a: &Ask, what: String| crate::wakeask::notify_live_sender(engine, Some(&a.asker), what);
    let to = |a: &Ask| format!("{} on {} ({})", quoted(&a.title), a.there.as_ref().map_or("another machine", |t| &t.machine), a.key);
    for a in &old {
        tell(a, format!("Your message to {} wasn't sent: your user left it for a day, so it isn't held any more.", to(a)));
    }
    for a in &cut {
        tell(a, format!("Your user let your message to {} out of the boundary {}, and Codealong stopped as it went, so {MAYBE}.", to(a), a.group));
    }
}

#[cfg(test)]
mod tests;
