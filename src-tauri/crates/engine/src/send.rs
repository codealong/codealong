//! Sending a prompt to a session that already exists, the way its harness takes one in.
//!
//! Each harness says which ways reach a session, best first (`Adapter::routes`), and they're
//! tried in that order until one works. Two are the same for every harness: typing the prompt
//! into the session's terminal, where it arrives as if you'd typed it, done here, and resuming a
//! session that isn't running in a new terminal, on the prompt, which is `start::resume`'s (a
//! window's box asks that for the other places it can go on in). The others are a harness's own
//! (`Own`: its background service, a socket its sessions listen on, its app), and its module
//! sends by them.
//!
//! What you type in Codealong's windows here is yours, as if typed in the session. A message
//! from another device isn't known to be, and an agent's never is. Every way in is told whose
//! a message is and whether its sender skips permission prompts itself, so a harness that
//! holds another session's message for its user to allow can't be got past through Codealong
//! (claude/peer.rs).
//!
//! A session that's waiting on you for a permission prompt is never typed into: what's typed
//! would answer the prompt. One whose last reply asks you something is at its prompt, so what's
//! typed is its answer. Busy sessions are fine, stuck ones too; each harness queues the prompt
//! until the agent can take it. A run goes past another session's message held for your OK, by a
//! way that leaves it held (`send_run`).
//!
//! A prompt of yours that starts with `!` is a command for the session's own shell, as Claude
//! Code's box takes one (bash mode: it runs in the session, and the agent reads what it prints),
//! and Codex's terminal and OpenCode's service do too. It goes only the ways that run it there:
//! typed into a box that takes `!` so (`Adapter::typed_shell_commands`), or a way of the
//! harness's own that runs it (`Own::runs_shell_commands`), never one that would hand the agent
//! the words, or resume the session on them (`shell_routes`). That's for one sent from another
//! device, and for ⌥⏎ in a window's box here (`shell_way_in` says where it would go); ⏎ there,
//! and Run on a block in the conversation, run it in a terminal of yours instead and tell the
//! session what it printed (actions.rs `run_command`).
//!
//! An agent's message (`codealong session send`) is never yours. It starts with who sent it, that
//! it isn't from the session's user, and how to answer, and it goes only the ways that don't read
//! as the user's own words or need someone at this Mac: a harness's own way in for other
//! sessions' messages where it has one (`Adapter::takes_messages`), which tells the model as
//! much, and for the harnesses that have none, their terminal or service. It never leaves a
//! prompt for someone to send, and doesn't resume a session that isn't running by the ways an
//! agent's message takes: Codealong resumes it out of sight with the message, by itself, as
//! `[sessions] resume_for_any_session` has it, or only for a message along a start with just
//! `[sessions] resume_for_sessions_it_started` on (`wakes`). The session is told it had stopped,
//! and the agent that it was resumed.
//!
//! What Codealong sends by itself, as you set it up to (a PR's news, a review handed back, a
//! helper's news, carrying on after a lost connection or at another account; `tell`), isn't
//! yours either: it starts with a bracketed line saying Codealong sent it, what about, and that
//! it isn't its user's words (`header`), and goes first by the ways an agent's message takes, under
//! the name Codealong, so Claude Code shows it as a message from Codealong and not as a prompt;
//! typed into its terminal only where there's no such way, the line saying whose it is. It
//! claims the session's own permission class, as what you send does, since it's your setting
//! that sends it: Claude Code doesn't hold it for you. Conversations show it as Codealong's
//! (transcript.rs `shown_in`, claude/conversation.rs `peer_item`).

use std::borrow::{Borrow, Cow};
use std::path::Path;
use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex};
#[cfg(test)]
use std::time::Duration;

use anyhow::{anyhow, bail, Result};

use crate::attachments::{self, Style};
use crate::config::{AccountCfg, Config};
use crate::harness::Switch;
use crate::launch;
use crate::model::{Board, Session, Status};
use crate::start::Place;

/// How a send went, and how one would go; they go back to other devices too, so they're in
/// codealong-peer.
pub use codealong_peer::api::{ModeSwitched, Sent, Way};

/// Who a message is from: how the session is told, and which ways in it may take.
#[derive(Debug, Clone, PartialEq)]
pub enum Sender {
    /// You, in one of Codealong's windows on this Mac, or on your phone, which runs no agents.
    You,
    /// Another of your Macs, or the engine's `--snapshot --send`, where an agent may have
    /// written it.
    Elsewhere,
    /// An agent, through `codealong session send`: the key of the session that ran the command,
    /// when the command found one.
    Agent(Option<String>),
    /// An agent sending a one-way notice (`codealong session send --fyi`): tells the receiver not
    /// to reply unless blocked.
    AgentFyi(Option<String>),
    /// A verified remote helper replying to the session whose launch receipt matches.
    LinkedHelper { from: String, parent: String, fyi: bool },
    /// Codealong itself, by a setting of yours: a PR's news, a review handed back, a helper's
    /// news, carrying on after a lost connection (`tell`).
    Codealong,
    /// The session's own side conversation (side.rs): its copy ran `codealong session send`, told
    /// there by you to tell the session something, with its secret (actions.rs `sender_for`),
    /// carrying the side conversation's record id (`Side::id`) where known so the thread can link
    /// back to it. The copy wrote the words, so it goes as an agent's message does, but it runs in
    /// the session's own permission mode and sends only when asked to (`side::rules`), so its
    /// message claims the session's class, as yours does, rather than being held for you.
    Side(Option<String>),
}

impl Sender {
    /// An agent wrote it: another session's, or the copy in a side conversation. It never runs as
    /// a command in the session's shell, never resumes a session, and never answers a prompt.
    fn agent(&self) -> bool {
        matches!(self, Sender::Agent(_) | Sender::AgentFyi(_) | Sender::LinkedHelper { .. } | Sender::Side(_))
    }

    /// The sending agent session's key, when an agent sent it from a known session.
    pub(crate) fn agent_key(&self) -> Option<&str> {
        match self {
            Sender::Agent(Some(k)) | Sender::AgentFyi(Some(k)) | Sender::LinkedHelper { from: k, .. } => Some(k.as_str()),
            _ => None,
        }
    }

    /// Whether this is a one-way FYI message (`--fyi`).
    pub(crate) fn is_fyi(&self) -> bool {
        matches!(self, Sender::AgentFyi(_) | Sender::LinkedHelper { fyi: true, .. })
    }
}

/// The line what Codealong sends by itself starts with (`Sender::Codealong`), and reading it:
/// glance.rs, since it names what the message's card reads it as.
pub use crate::glance::{by_codealong, from_codealong, header};

/// The line a message starts with where it resumed the session it's for (`wake`), ahead of the
/// agent's byline: the session had stopped and goes on for another session's message, which isn't
/// its user's. A resume's prompt reads as typed, so the line says so where a message's way in
/// would (claude/peer.rs). Recognized ahead of a byline (`past_resumed`).
pub const RESUMED_FOR_A_MESSAGE: &str = "You had stopped, and Codealong resumed you for this message from another session, as your user set it up to; your user didn't write it.";

/// Sends a session what Codealong has to tell it by itself (`Sender::Codealong`), the way its
/// harness takes a message from outside. Every one of Codealong's own messages goes this way.
pub fn tell(engine: &crate::engine::Handle, key: &str, text: &str) -> Result<Sent> {
    send_here(engine, key, text, Sender::Codealong, false)
}

/// Tells a cut-off session to carry on after a restart (`reconnect.rs` `Why::CutOff`). For a
/// hosted session, claims the cut atomically (`acp::carry_on`) so a concurrent manual Carry on
/// or user reply never queues a second prompt behind the running turn; returns `Ok(false)` when
/// another caller already claimed or moved past `cut_at`.
pub fn tell_cut_off(engine: &crate::engine::Handle, key: &str, cut_at: i64) -> Result<bool> {
    let cfg = crate::config::current()?;
    let board = engine.board();
    ensure_not_moved(&crate::origins::current(), &board, key)?;
    if let Some((lane, session)) = board.session(key).filter(|(_, s)| s.hosted) {
        ensure_not_flagged(&cfg, session, &Sender::Codealong)?;
        let account = crate::harness::account_of(&cfg, session)
            .ok_or_else(|| anyhow!("There's no account named {} in config.toml.", session.account))?;
        let text = by_codealong(crate::start::CARRY_ON);
        return match crate::acp::carry_on(&account, key, &text, Some(Path::new(&lane.path)), cut_at)? {
            crate::acp::CarriedOn::Sent(_) => Ok(true),
            crate::acp::CarriedOn::AlreadyGoing => Ok(false),
        };
    }
    send_here(engine, key, crate::start::CARRY_ON, Sender::Codealong, false).map(|_| true)
}

/// Carries on a cut-off Codealong-hosted session (`start::resume` for `Place::Codealong` with
/// an empty prompt), claiming its cut atomically on the ACP host (`acp::carry_on`). Returns
/// `Ok(None)` when `key` isn't a hosted session on `board`.
pub fn carry_on_hosted(board: &Board, cfg: &Config, key: &str) -> Result<Option<crate::start::Resumed>> {
    let Some((lane, s)) = board.session(key).filter(|(_, s)| s.hosted) else {
        return Ok(None);
    };
    let title = quoted(&s.title);
    if s.live || s.status == Status::Working {
        bail!("{title} is running already; send it a message instead.");
    }
    let Some(cut_at) = s.cut_off else {
        bail!("{title} isn't cut off any more.");
    };
    let account = crate::harness::account_of(cfg, s)
        .ok_or_else(|| anyhow!("There's no account named {} in config.toml.", s.account))?;
    match crate::acp::carry_on(&account, key, crate::start::CARRY_ON, Some(Path::new(&lane.path)), cut_at)? {
        crate::acp::CarriedOn::Sent(_) => Ok(Some(crate::start::Resumed {
            key: Some(key.to_string()),
            sent: sent(format!("Carrying on {title} in Codealong.")),
        })),
        crate::acp::CarriedOn::AlreadyGoing => bail!("{title} is running already; send it a message instead."),
    }
}

/// The line past Codealong's own (`by_codealong`) that what it tells a session by itself starts
/// with where it resumed the session to tell it (`tell_waking`).
pub const RESUMED_TO_TELL: &str = "You had stopped, and Codealong resumed you to tell you this.";

/// Tells a session what Codealong has to tell it by itself, as `tell` does, whether or not it's
/// running: one that isn't, whose harness goes on by a resume (`Route::Resume`), is resumed out of
/// sight with it (`start::resume_out_of_sight`, `resume_once`), led by the line that says it had
/// stopped (`RESUMED_TO_TELL`), as `wake` resumes one for an agent's message; one whose own way
/// in takes it while it isn't running (the Codex app, OpenCode's service) is sent it that way. For
/// a PR's news to its primary session (nudges.rs, `[sessions] resume_for_pr_news`) and a reporting
/// helper's news to its stopped parent (helpers.rs, `resume_for_sessions_it_started` /
/// `resume_for_any_session`). How
/// it went, with the key it goes on under (a copy's, where its harness copied it); None where it
/// can't go on without someone at this Mac (a Claude app session goes on in its app), you archived
/// it or turned its account off: nothing is sent, as nothing was before it could be resumed.
pub fn tell_waking(engine: &crate::engine::Handle, key: &str, text: &str) -> Result<Option<crate::start::Resumed>> {
    let cfg = crate::config::current()?;
    let board = engine.board();
    let target = crate::origins::current().follow_move(key, |k| board.session(k).is_some());
    let (session, account) = crate::harness::find(&board, &cfg, &target)?;
    ensure_not_flagged(&cfg, session, &Sender::Codealong)?;
    let routes = || crate::harness::adapter(session.harness).routes(&account, session);
    match waking(session, &account, routes, || crate::start::resume_out_of_sight(&account, &crate::util::home())) {
        Waking::Send => send_from(Some(engine), || engine.board(), &cfg, &target, text, Sender::Codealong, false).map(|sent| Some(crate::start::Resumed { key: Some(target), sent })),
        Waking::Nowhere => Ok(None),
        Waking::Resume(place) => {
            let prompt = by_codealong(&format!("{RESUMED_TO_TELL}\n\n{}", text.trim()));
            match resume_once(&board, &cfg, session, place, &prompt)? {
                Some(resumed) => Ok(Some(resumed)),
                None => bail!("{} is being resumed for something else just now, so it wasn't told this yet.", quoted(&session.title)),
            }
        }
    }
}

/// Whether `tell_waking` would reach a session that isn't running, for nudges.rs
/// `stopped_primaries`.
pub fn reaches_stopped(cfg: &Config, session: &Session) -> bool {
    if ensure_not_flagged(cfg, session, &Sender::Codealong).is_err() {
        return false;
    }
    let Some(account) = crate::harness::account_of(cfg, session) else { return false };
    let routes = || crate::harness::adapter(session.harness).routes(&account, session);
    waking(session, &account, routes, || crate::start::resume_out_of_sight(&account, &crate::util::home())) != Waking::Nowhere
}

/// How `tell_waking` reaches a session.
#[derive(Debug, PartialEq)]
enum Waking {
    /// Sent it as `tell` sends: it runs, or a way in of its harness's takes it while it doesn't.
    Send,
    /// Resumed with it, out of sight here.
    Resume(Place),
    /// Not at all.
    Nowhere,
}

/// How `tell_waking` reaches `session`, given its ways in (`Adapter::routes`) and where its
/// account resumes one out of sight (`start::resume_out_of_sight`), each asked only when it's
/// needed.
fn waking(session: &Session, account: &AccountCfg, routes: impl FnOnce() -> Vec<Route>, out_of_sight: impl FnOnce() -> Option<Place>) -> Waking {
    if session.live {
        return Waking::Send;
    }
    if session.archived || account.ensure_on().is_err() {
        return Waking::Nowhere;
    }
    // Codealong ran it, and goes on with it when it's sent something (acp.rs `send`).
    if session.hosted {
        return Waking::Send;
    }
    let routes = routes();
    if routes.iter().any(|r| matches!(r, Route::Resume)) {
        return out_of_sight().map_or(Waking::Nowhere, Waking::Resume);
    }
    match codealong_routes(session, routes) {
        Ok(_) => Waking::Send,
        Err(_) => Waking::Nowhere,
    }
}

/// Who an agent's message is from, as the session it goes to reads it.
#[derive(Debug, Clone, PartialEq)]
struct Byline {
    /// The line the message starts with: that it's another agent's and not the user's, whose,
    /// how to answer it, and the link that names its sender to the user.
    intro: String,
    /// The name its sender goes by, for a way in that says whose a message is.
    name: String,
}

/// An agent's byline. `from` is the original sending session's key; the board names it. When
/// `origins` shows the sender moved to another session, attribution (`who`) preserves the original
/// sender identity while the link and reply command point to its current copy so recipients can
/// answer without hitting a moved-session error. With `fyi`, tells the receiver it's a one-way
/// notice and not to reply unless blocked.
#[cfg(test)]
fn byline(board: &Board, from: Option<&str>, fyi: bool) -> Byline {
    byline_with_origins(board, None, from, fyi)
}

fn byline_with_origins(board: &Board, origins: Option<&crate::origins::Store>, from: Option<&str>, fyi: bool) -> Byline {
    let opens = if fyi { FYI_FROM } else { FROM_AN_AGENT };
    let Some(key) = from else {
        let tail = if fyi { "; no reply unless blocked" } else { "" };
        return Byline { intro: format!("{opens}a command line, not a session Codealong knows: maybe an agent's, not your user's{tail}]"), name: "codealong".into() };
    };
    let reply_key = origins.map(|o| o.follow_move(key, |k| board.session(k).is_some())).unwrap_or_else(|| key.to_string());
    // Keep attribution strictly on the original sender record (or bare original key when archived
    // off the board) so a moved copy's harness/account is never printed beside the original key.
    let orig_author = board.session(key).map(|(_, s)| s);
    let reply_author = board.session(&reply_key).map(|(_, s)| s);
    let who = match orig_author {
        // On one line, whatever lines its title has (Codex takes a thread's name as written).
        Some(s) => format!("{} ({} on {})", quoted(&s.title.split_whitespace().collect::<Vec<_>>().join(" ")), s.harness.word(), s.account),
        None => "another session".into(),
    };
    // The answer's command comes last: `sender_key_of` reads the key from the last `codealong
    // session send` in the line, and a title can name one. It's the only place the key is: the
    // skill says to name the session to your user as a link with it (*Naming a session*).
    let answer = if fyi { "no reply unless blocked" } else { "answer only what it asks" };
    let intro = format!("{opens}{who}, not your user · {answer}: `codealong session send {reply_key} \"<answer>\"`]");
    Byline { intro, name: orig_author.or(reply_author).map(|s| s.title.clone()).unwrap_or_else(|| key.to_string()) }
}

/// What an agent's byline said of a message sent with `--fyi` before 2026-12-05 (`FYI_FROM` now):
/// it waits on no answer. `is_fyi` reads it back.
const FYI_SAYS: &str = "This is an FYI; do not reply unless something is blocked";

/// Whether an agent's message was sent as an FYI (`--fyi`), as its byline says: a window marks it
/// as one that waits on no answer.
pub fn is_fyi(text: &str) -> bool {
    let intro = past_resumed(text).split("\n\n").next().unwrap_or_default();
    intro.starts_with(FYI_FROM) || (BYLINES_BEFORE[..2].iter().any(|s| intro.starts_with(s)) && intro.contains(FYI_SAYS))
}

/// Says of a message its session holds (`Session::queued`) whether it's another session's, and
/// whose, as the conversation will once it goes in (transcript.rs `shown`): a window shows it as
/// that agent's message, not as yours.
pub fn mark_queued(m: &mut crate::model::QueuedMessage) {
    let Some(said) = from_an_agent(&m.text) else { return };
    // A queue that lists a message by its first line alone (Aside's) has its byline and no more:
    // what its agent wrote isn't there to show, so it shows as listed.
    if said == past_resumed(&m.text).trim() {
        return;
    }
    m.said = Some(said.to_string());
    m.from = sender_of(&m.text).map(String::from);
    m.from_key = sender_key_of(&m.text).map(String::from);
    m.from_side = sender_side_of(&m.text).map(String::from);
    m.fyi = is_fyi(&m.text);
}

/// How a Mac before 2026-10-14 began its note of another session's message, which another
/// device may still send (changes.rs `texts`, and the windows' ahead.ts `inRecord`), and which a
/// device from before still gets (peerfeed.rs `peer_items_as_notes`); a Mac since sends the
/// message whole, as a `peer` item.
pub const FROM_ANOTHER_SESSION: &str = "From another session";

/// How an agent's message begins (`byline`): a bracketed line, as Codealong's own begin
/// (glance.rs `header`), saying whose it is and the command that answers it. What to do with one
/// (answer only a question or a decision, no acknowledgements, name its session to your user as a
/// link) is the skill's to say once, not each message's (2026-12-05).
const FROM_AN_AGENT: &str = "[Codealong · message from ";
const FYI_FROM: &str = "[Codealong · FYI from ";

/// How a message from a session's side conversation begins (`Sender::Side`): what it is, that
/// the copy wrote it, and that an answer goes in the session's reply, there being no session to
/// send one to.
const FROM_ITS_SIDE: &str = "[Codealong · from your side conversation";
const SIDE_SAYS: &str = ": a copy of this conversation your user asked questions in, which wrote these words when they asked it to tell you; not your user's own · reply here]";

/// How those began before 2026-12-05, which records keep: an agent's from a session, one from a
/// command line, and a side conversation's (each read as the line now is).
const BYLINES_BEFORE: [&str; 3] = ["This message is from another agent, ", "This message was sent with `codealong session send`", "This message is from your side conversation: "];

/// The name a side conversation's message goes by (`Sender::Side`).
const SIDE_NAME: &str = "Side conversation";

/// How an agent's message begins, for each way `byline` words it now and did before, and a side
/// conversation's.
const AGENT_BYLINES: [&str; 6] = [FROM_AN_AGENT, FYI_FROM, FROM_ITS_SIDE, BYLINES_BEFORE[0], BYLINES_BEFORE[1], BYLINES_BEFORE[2]];

/// The rest of an agent's byline past where it begins, for one from a session (`byline` with a
/// key), as worded now or before.
fn past_agent_opening(text: &str) -> Option<&str> {
    let t = past_resumed(text);
    [FROM_AN_AGENT, FYI_FROM, BYLINES_BEFORE[0]].iter().find_map(|p| t.strip_prefix(p))
}

/// Whether a message is a side conversation's (`Sender::Side`), as worded now or before.
fn from_its_side(text: &str) -> bool {
    let t = past_resumed(text);
    t.starts_with(FROM_ITS_SIDE) || t.starts_with(BYLINES_BEFORE[2])
}

/// An agent's message without the byline it starts with, as the conversation shows it
/// (claude/conversation.rs `peer_item`, transcript.rs `shown`): the byline says whose it is,
/// which the conversation says already.
pub fn without_byline(text: &str) -> &str {
    let t = text.trim();
    if let Some(said) = from_codealong(t) {
        return said;
    }
    match t.split_once("\n\n") {
        Some((intro, rest)) if AGENT_BYLINES.iter().any(|s| intro.starts_with(s)) => rest.trim(),
        _ => t,
    }
}

/// Text an agent sent with `codealong session send`, as a session that takes it typed in records
/// it, or that was resumed on it, without its byline: what the agent said. None for anything else.
pub fn from_an_agent(text: &str) -> Option<&str> {
    let t = past_resumed(text);
    AGENT_BYLINES.iter().any(|s| t.starts_with(s)).then(|| without_byline(t))
}

/// What a message asks, past the lines Codealong leads it with where Codealong sent it by itself
/// (`by_codealong`, `RESUMED_TO_TELL`) or another session sent it (`byline`,
/// `RESUMED_FOR_A_MESSAGE`); other text as it is. For a harness that records such messages as
/// prompts (Codex's are user messages): a session's title, excerpt and latest prompt say what was
/// asked, where those lines would say only who asked it.
pub fn past_sender_lines(text: &str) -> &str {
    match from_codealong(text) {
        Some(said) => said.strip_prefix(RESUMED_TO_TELL).map_or(said, str::trim_start),
        None => from_an_agent(text).unwrap_or(text),
    }
}

/// Text past the line that says a message resumed its session (`RESUMED_FOR_A_MESSAGE`), or the
/// text as it is.
fn past_resumed(text: &str) -> &str {
    let t = text.trim_start();
    t.strip_prefix(RESUMED_FOR_A_MESSAGE).map_or(t, str::trim_start)
}

/// The session an agent's message is from, by the title its byline quotes; None where the byline
/// names no session the board knew.
pub fn sender_of(text: &str) -> Option<&str> {
    if from_its_side(text) {
        return Some(SIDE_NAME);
    }
    let who = past_agent_opening(text)?.strip_prefix('“')?;
    who.split_once('”').map(|(title, _)| title.trim()).filter(|t| !t.is_empty())
}

/// The key of the session an agent's message is from, as its byline says where an answer goes;
/// None where the byline gives none (a command line's, a side conversation's).
pub fn sender_key_of(text: &str) -> Option<&str> {
    let intro = past_agent_opening(text)?.split("\n\n").next()?;
    let (_, answer) = intro.rsplit_once("`codealong session send ")?;
    answer.split(' ').next().filter(|key| !key.is_empty())
}

/// The id of the side conversation a message is from, where its byline gave it; None for messages
/// sent before it did, or any other message.
pub fn sender_side_of(text: &str) -> Option<&str> {
    let intro = past_resumed(text).split("\n\n").next()?;
    if !from_its_side(intro) {
        return None;
    }
    let id = match intro.strip_prefix(FROM_ITS_SIDE) {
        Some(rest) => rest.strip_prefix(" (side ")?.split_once(')')?.0,
        None => intro.strip_suffix(')')?.rsplit_once(" (side ")?.1,
    };
    (!id.is_empty() && !id.chars().any(char::is_whitespace)).then_some(id)
}

/// What goes to the session: the text as it gets it, before its attachments are written out for
/// the way in, who it's from, and whether it's to go in now.
struct Message<'a> {
    text: Cow<'a, str>,
    sender: &'a Sender,
    /// Sent now: into the turn the session is taking at once, rather than once the step it's on
    /// ends (`harness::steerable`), by its harness's own way where the way in has one.
    now: bool,
    /// An agent's: its text starts with the intro.
    byline: Option<Byline>,
    /// Whether the message claims the session's own permission class, so a session that skips
    /// permission prompts takes it without holding it for you (and can be resumed for it when
    /// stopped): you, Codealong itself, a side conversation, an agent whose own session skips
    /// prompts too, or a message along a known helper or PR-review link (`from_its_helper`,
    /// `to_its_helper`), or a bot that may wake sessions (`from_bot`).
    bypasses: bool,
    /// The bot whose session sent it (`bots::keeping`), by its slug, and whether its messages go
    /// as yours would (`Bot::wakes`): a stopped session is resumed for one whatever `[sessions]
    /// resume_for_any_session` says (`wakes`).
    from_bot: Option<(String, bool)>,
}

/// Formats `text` with the byline `sender` gets (agent, FYI, side conversation, or Codealong),
/// returning both the attributed text and its `Byline` metadata. Shared by `Message::new_with_origins`
/// and `format_for_question` so attribution stays in one place.
fn attributed_text<'a>(board: &Board, origins: Option<&crate::origins::Store>, text: &'a str, sender: &Sender) -> (Cow<'a, str>, Option<Byline>) {
    match sender {
        Sender::Agent(_) | Sender::AgentFyi(_) | Sender::LinkedHelper { .. } => {
            let b = byline_with_origins(board, origins, sender.agent_key(), sender.is_fyi());
            (Cow::Owned(format!("{}\n\n{}", b.intro, text.trim())), Some(b))
        }
        Sender::Side(side) => {
            let intro = match side.as_deref().filter(|id| !id.is_empty()) {
                Some(id) => format!("{FROM_ITS_SIDE} (side {id}){SIDE_SAYS}"),
                None => format!("{FROM_ITS_SIDE}{SIDE_SAYS}"),
            };
            let b = Byline { intro, name: SIDE_NAME.into() };
            (Cow::Owned(format!("{}\n\n{}", b.intro, text.trim())), Some(b))
        }
        Sender::Codealong => {
            let text = by_codealong(text);
            let b = Byline { intro: text.lines().next().unwrap_or_default().to_string(), name: "Codealong".into() };
            (Cow::Owned(text), Some(b))
        }
        _ => (Cow::Borrowed(text), None),
    }
}

impl<'a> Message<'a> {
    fn new(board: &Board, cfg: &Config, text: &'a str, sender: &'a Sender, now: bool) -> Message<'a> {
        Self::new_with_origins(board, None, cfg, text, sender, now)
    }

    fn new_with_origins(board: &Board, origins: Option<&crate::origins::Store>, cfg: &Config, text: &'a str, sender: &'a Sender, now: bool) -> Message<'a> {
        let (text, byline) = attributed_text(board, origins, text, sender);
        let from_bot = sender.agent_key().and_then(|from| crate::bots::keeping(board, from)).map(|b| (b.slug.clone(), b.wakes()));
        let bypasses = from_bot.as_ref().is_some_and(|b| b.1)
            || match sender {
                Sender::Agent(from) | Sender::AgentFyi(from) => from
                    .as_deref()
                    .and_then(|k| crate::harness::find(board, cfg, k).ok())
                    .is_some_and(|(s, account)| s.live && crate::harness::adapter(s.harness).skips_permission_prompts(&crate::harness::Ctx { account: &account }, s)),
                Sender::Side(_) | Sender::Codealong | Sender::You => true,
                Sender::LinkedHelper { .. } | Sender::Elsewhere => false,
            };
        Message { text, sender, now, byline, bypasses, from_bot }
    }

    fn from_agent(&self) -> bool {
        self.sender.agent()
    }

    /// The message as one of a harness's own ways in gets it.
    fn delivery<'b>(&'b self, session: &'b Session, account: &'b AccountCfg, untyped: Option<&'b str>) -> Delivery<'b> {
        Delivery { session, account, text: &self.text, agent: self.byline.as_ref().map(|b| b.name.as_str()), bypasses: self.bypasses, now: self.now_for(session), untyped }
    }

    /// Whether it goes in now: sending now matters only while a turn runs, since otherwise the
    /// prompt starts one either way.
    fn now_for(&self, session: &Session) -> bool {
        self.now && session.status == Status::Working && !session.waits_in_background()
    }
}

/// Formats `text` with the byline `sender` gets (side conversation, agent, or Codealong) and
/// expands any attachments, for delivering it as the answer to an open question prompt.
pub(crate) fn format_for_question(board: &Board, text: &str, sender: &Sender) -> String {
    let origins = crate::origins::current();
    let (raw, _) = attributed_text(board, Some(&origins), text.trim(), sender);
    attachments::expand(&raw, Style::Path)
}

/// Which session a start says made another (`origins::Store`), and which session stands for that
/// one now: where it moved (`follow_move`), or the session a bot, an orchestrator or a thread
/// schedule keeps going in its place, once it took over from it (`schedules::successor`). The
/// board lists the helpers an earlier session of theirs started under the one now, which they
/// report to (engine/sessions.rs `apply_origins`), so that one's messages to them, and theirs to
/// it, go as along their start. The schedules' runs are read only when that's asked.
pub(crate) struct Starts<'a> {
    origins: &'a crate::origins::Store,
    runs: std::cell::OnceCell<crate::schedules::Runs>,
}

impl<'a> Starts<'a> {
    fn new(origins: &'a crate::origins::Store) -> Self {
        Starts { origins, runs: std::cell::OnceCell::new() }
    }

    /// Whether `to` stands for `starter`, a session a start names: it is that session, where it
    /// moved, or the session its schedule keeps going now in its place.
    fn stands_for(&self, starter: &str, to: &str, exists: impl Fn(&str) -> bool) -> bool {
        let moved = self.origins.follow_move(starter, exists);
        // A runs file that doesn't read has no successors: such a message goes as before, held
        // for you rather than taken along a link nothing shows.
        moved == to || crate::schedules::successor(self.runs.get_or_init(|| crate::schedules::load_runs().unwrap_or_default()), &moved).as_deref() == Some(to)
    }
}

/// Whether `helper` is still a helper of `parent` on the board and was started as one by a start
/// that said which session it made (`origins::Store::known_helper_of`), by `parent` or a session it
/// stands for (`Starts::stands_for`). A remote start's receipt suffix isn't part of the parent
/// address.
fn is_known_helper(board: &Board, starts: &Starts, helper: &str, parent: &str) -> bool {
    let helps = board.session(helper).is_some_and(|(_, s)| s.helper.as_ref().and_then(|h| h.parent.as_deref()) == Some(parent));
    let exists = |k: &str| board.session(k).is_some();
    helps && (crate::bots::is_attached_to(board, helper, parent) || starts.origins.known_helper_of(helper).is_some_and(|p| {
        if crate::peerfeed::split_remote(p).is_some() { p.split('#').next() == Some(parent) } else { starts.stands_for(p, parent, exists) }
    }))
}

/// Whether an agent's message comes from a helper the session it goes to started
/// (`codealong start --helper`), by a start that said which session it made
/// (`origins::Store::known_helper_of`), or from the automatic review of a PR that session opened,
/// which is handed back to it (autoreview.rs `reviews_for`). What such a helper says is the work
/// its parent asked for, so may use the parent's class. A start matched only by time and
/// worktree might be another session. Linked starts require a receipt on the home machine and
/// a known origin on the worker (actions/linked.rs).
fn from_its_helper(board: &Board, cfg: &Config, starts: &Starts, sender: &Sender, to: &str) -> bool {
    let Some(from) = sender.agent_key() else { return false };
    if let Sender::LinkedHelper { parent, .. } = sender { return parent == to }
    is_known_helper(board, starts, from, to) || crate::autoreview::reviews_for(board, &cfg.reviews, from, to)
}

/// Whether an agent's message goes to a helper its session started (`codealong start --helper`),
/// by a start that said which session it made (`is_known_helper`), while it's still that session's
/// helper on the board and working for it rather than for you (`Session::helps_an_agent`). That
/// session already wrote the helper's opening prompt, so follow-up messages to it are more of the
/// work it started the helper for and claim the helper's own class, rather than being held for
/// you. Once you've taken the helper over by talking to it yourself (`Helper::yours`), its
/// parent's messages are held again.
fn to_its_helper(board: &Board, starts: &Starts, sender: &Sender, to: &str) -> bool {
    let Some(from) = sender.agent_key() else { return false };
    board.session(to).is_some_and(|(_, s)| s.helps_an_agent()) && is_known_helper(board, starts, to, from)
}

/// Whether an agent's message would take what a boundary group's session says (boundary.rs) to
/// a session outside the group: one on an account it doesn't list, or whose sign-in doesn't
/// qualify (as the server keeps it, never asked here). The group, when it would. Such a message
/// isn't sent: Claude Code's own hold of another session's message isn't one to lean on here,
/// since a session in another mode, or set to take such messages (`crossSessionInbound`), takes
/// it at once, and a held one's words show on the session that holds it (`held_pending`). One
/// you let read the sender (letout.rs) may have its messages.
pub(crate) fn leaves_boundary(board: &Board, cfg: &Config, sender: &Sender, to: &Session) -> Option<String> {
    let from = sender.agent_key().filter(|from| !crate::letout::lets(&to.key, from))?;
    // By its key when the board doesn't list it yet, as a session just started.
    let account = board.session(from).map(|(_, s)| s.account.as_str()).or_else(|| crate::boundary::account_of_key(from))?;
    let group = crate::boundary::group_of(cfg, account)?;
    let qualifies = cfg.accounts.iter().find(|a| a.name == to.account).is_some_and(|a| crate::signin::current(a, crate::util::now_ms(), crate::signin::Ask::Never).qualifies());
    (!crate::boundary::may_send(cfg, account, &to.account, qualifies)).then(|| group.name.trim().to_string())
}

/// How a prompt reaches a session, tried in order until one works.
#[derive(Debug, Clone)]
pub enum Route {
    /// Pasted into the session's terminal tab, then Return.
    Type { pid: u32 },
    /// Not running: a new terminal resumes it with the prompt.
    Resume,
    /// A way in of the harness's own, which its module sends by.
    Own(Arc<dyn Own>),
}

impl Route {
    /// What goes this way lands in the session's own box as if typed there: its terminal, or a
    /// harness's own way that pastes into it (`Own::as_typed`, a background job's box), so a
    /// harness's command goes in as one.
    fn as_typed(&self) -> bool {
        match self {
            Route::Type { .. } => true,
            Route::Own(own) => own.as_typed(),
            Route::Resume => false,
        }
    }
}

/// One of a harness's own ways in, as its adapter lists it (`Adapter::routes`): its background
/// service, a socket its sessions listen on, its app. The harness's module has the type, and
/// with it everything about how a prompt goes that way.
pub trait Own: std::fmt::Debug + Send + Sync {
    /// What it comes to, for the session's box to say before you send (`way_in`). The words
    /// go to other devices too, so they're codealong-peer's.
    fn way(&self) -> Way;

    /// Whether another agent's message may go this way: one that tells the session whose the
    /// message is, or posts it with nobody needed at this Mac. Not one where it would read as
    /// the session's user's own words, or that leaves the prompt for someone to send.
    fn takes_agents(&self) -> bool;

    /// What goes this way lands in the session's own box as if typed there (a background job's
    /// terminal), so a prompt that starts with `!` runs in the session's shell (`shell_command`).
    /// Not a way that hands the agent the words, or opens an app with them.
    fn as_typed(&self) -> bool {
        false
    }

    /// A command of yours led by `!` sent this way runs in the session's own shell, as its
    /// harness's box runs one, rather than going to the agent as words: pasted into its box
    /// (`as_typed`), or by a way of the harness's own to run a command in the session, which
    /// `deliver` takes when `Delivery::shell_command` says so.
    fn runs_shell_commands(&self) -> bool {
        self.as_typed()
    }

    /// Nothing takes the prompt this way: the harness takes none from outside, and it's only
    /// left on the clipboard for someone at this Mac to paste. An agent is told as much.
    fn leaves_it_to_paste(&self) -> bool {
        false
    }

    /// What goes this way goes in under the dialog of another session's message the session holds
    /// for your OK and leaves it up: no key reaches its terminal, and it won't hold this message
    /// too (`bypasses`: it may claim the session's class, `Delivery::bypasses`). `past_held_routes`.
    fn goes_past_a_held_message(&self, _session: &Session, _bypasses: bool) -> bool {
        false
    }

    /// Sends the message this way, and says how it went.
    fn deliver(&self, d: &Delivery) -> Result<Sent>;

    /// The app this way goes through sets the model and effort level the session's next turn
    /// runs on, running or not (`switch`).
    fn switches(&self) -> bool {
        false
    }

    /// Switches the session to a model or an effort level this way, for it alone, and says the
    /// one it's on now, which may be the nearest the model takes. Only where `switches`.
    fn switch(&self, session: &Session, _account: &AccountCfg, to: Switch) -> Result<String> {
        bail!("{} can't be switched to another {} this way.", quoted(&session.title), to.what())
    }
}

impl<T: Own + 'static> From<T> for Route {
    fn from(own: T) -> Route {
        Route::Own(Arc::new(own))
    }
}

/// Two ways in are the same, for a test, when they read the same.
#[cfg(test)]
impl PartialEq for Route {
    fn eq(&self, other: &Route) -> bool {
        format!("{self:?}") == format!("{other:?}")
    }
}

/// What a harness's own way in is handed to send.
pub struct Delivery<'a> {
    pub session: &'a Session,
    pub account: &'a AccountCfg,
    /// The text as the session gets it, before its attachments are written out for the way in.
    pub text: &'a str,
    /// An agent's message: the name its sender's session goes by, for a way in that says whose
    /// a message is. None for yours.
    pub agent: Option<&'a str>,
    /// Whether its sender skips permission prompts itself, so that the message may say so to a
    /// session that skips them too: you, or an agent whose own session does.
    pub bypasses: bool,
    /// Sent now, while the session's turn runs: into that turn at once, by the harness's own way
    /// to (`harness::steerable`), rather than once the step it's on ends.
    pub now: bool,
    /// Why typing into the session's terminal didn't work, when that was tried first.
    pub untyped: Option<&'a str>,
}

impl Delivery<'_> {
    pub fn from_agent(&self) -> bool {
        self.agent.is_some()
    }

    /// A command of yours led by `!`, for the session's own shell: it comes only a way that
    /// `runs_shell_commands` (`shell_routes`). An agent's message, or Codealong's, starts with
    /// who it's from, so it's never one.
    pub fn shell_command(&self) -> bool {
        self.agent.is_none() && shell_command(self.text)
    }

    /// The session's title as a sentence names it.
    pub fn title(&self) -> String {
        quoted(&self.session.title)
    }

    /// The session is in the middle of a turn, and takes the prompt after it.
    pub fn busy(&self) -> bool {
        mid_turn(self.session)
    }
}

/// Whether a session is in the middle of a turn, stuck in one too, so a prompt goes in once the
/// step it's on ends. One working only on what its turn left running in the background
/// (`Session::waits_in_background`) takes it as a new turn at once.
fn mid_turn(session: &Session) -> bool {
    (session.status == Status::Working && !session.waits_in_background()) || crate::harness::turn_running(session)
}

/// The prompt went, where it lives.
pub fn sent(message: String) -> Sent {
    Sent { message, opened: false, fell_back: false, uncertain: false, queued: None, to_bot: false }
}

/// The prompt went to the session's bot instead, which takes it in the session it keeps going.
pub fn to_bot(message: String) -> Sent {
    Sent { to_bot: true, ..sent(message) }
}

/// The prompt is in a window that came forward, for someone to send from there.
pub fn opened(message: String) -> Sent {
    Sent { message, opened: true, fell_back: false, uncertain: false, queued: None, to_bot: false }
}

/// Sends `text` to the session with this key; `now` sends it into the turn the session is
/// taking at once, where its way in can (`harness::steerable`), and otherwise as any send goes.
/// The same text sent to the same session while it's still on its way (the peek closed and
/// opened again, and you sent what it still showed, or another window sent it too) joins that
/// send and gets its outcome, rather than going twice.
pub fn send(board: &Board, cfg: &Config, session_key: &str, text: &str, sender: Sender, now: bool) -> Result<Sent> {
    send_from(None, || board, cfg, session_key, text, sender, now)
}

/// `send` on the board `board` reads, which is read again once the session's input box is held
/// (`at_the_box`): a send that waited there behind a Remove goes by the session as it is then,
/// which may wait on you by now, not as it was when it was asked.
fn send_from<B: Borrow<Board>>(engine: Option<&crate::engine::Handle>, board: impl Fn() -> B, cfg: &Config, session_key: &str, text: &str, sender: Sender, now: bool) -> Result<Sent> {
    send_from_opts(engine, board, cfg, session_key, text, sender, now, true)
}

fn send_from_opts<B: Borrow<Board>>(engine: Option<&crate::engine::Handle>, board: impl Fn() -> B, cfg: &Config, session_key: &str, text: &str, sender: Sender, now: bool, forward_moves: bool) -> Result<Sent> {
    send_from_opts_with(engine, board, || Ok(crate::origins::current()), cfg, session_key, None, text, sender, now, Held::Waits, forward_moves)
}

#[allow(clippy::too_many_arguments)]
fn send_from_opts_with<B: Borrow<Board>, O: Borrow<crate::origins::Store>>(
    engine: Option<&crate::engine::Handle>,
    board: impl Fn() -> B,
    origins: impl Fn() -> Result<O>,
    cfg: &Config,
    session_key: &str,
    leg: Option<u64>,
    text: &str,
    sender: Sender,
    now: bool,
    held: Held,
    forward_moves: bool,
) -> Result<Sent> {
    let b = board();
    let orig = origins()?;
    let (target, note) = if forward_moves {
        resolve_moved_target(orig.borrow(), b.borrow(), session_key, &sender)?
    } else {
        ensure_not_moved_exact_from(orig.borrow(), b.borrow(), session_key, leg)?;
        (session_key.to_string(), None)
    };
    if let Some((_, s)) = b.borrow().session(&target) {
        ensure_not_flagged(cfg, s, &sender)?;
    }
    send_resolved_opts(engine, board, origins, cfg, &target, leg, note, text, sender, now, held, !forward_moves)
}

/// After the automation check, or a deliberate Send review click. The click changes only
/// whether a flagged session may receive it, never its author or its delivery routes.
fn send_allowed<B: Borrow<Board>>(engine: Option<&crate::engine::Handle>, board: impl Fn() -> B, cfg: &Config, key: &str, text: &str, sender: Sender, now: bool) -> Result<Sent> {
    let (target, note) = resolve_moved_target(&crate::origins::current(), board().borrow(), key, &sender)?;
    send_resolved(engine, board, cfg, &target, note, text, sender, now)
}

fn send_resolved<B: Borrow<Board>>(engine: Option<&crate::engine::Handle>, board: impl Fn() -> B, cfg: &Config, key: &str, note: Option<String>, text: &str, sender: Sender, now: bool) -> Result<Sent> {
    send_resolved_opts(engine, board, || Ok(crate::origins::current()), cfg, key, None, note, text, sender, now, Held::Waits, false)
}

#[allow(clippy::too_many_arguments)]
fn send_resolved_opts<B: Borrow<Board>, O: Borrow<crate::origins::Store>>(
    engine: Option<&crate::engine::Handle>,
    board: impl Fn() -> B,
    origins: impl Fn() -> Result<O>,
    cfg: &Config,
    key: &str,
    leg: Option<u64>,
    note: Option<String>,
    text: &str,
    sender: Sender,
    now: bool,
    held: Held,
    exact_recipient: bool,
) -> Result<Sent> {
    let flight_leg = if exact_recipient { leg } else { None };
    let mut sent = join_with_policy(key, text.trim(), exact_recipient, flight_leg, &sender, now, held, || {
        at_the_box(key, || {
            let b = board();
            // Revalidate exact-recipient dispatch AFTER acquiring the session's input box AND
            // immediately before any route commits to sending, using a checked read of the
            // authoritative `origins` chains so corrupt/unreadable move history fails closed.
            let check_exact = || {
                if exact_recipient {
                    let orig = origins()?;
                    ensure_not_moved_exact_from(orig.borrow(), b.borrow(), key, leg)?;
                }
                Ok(())
            };
            check_exact()?;
            deliver_with(engine, b.borrow(), cfg, key, text, &sender, now, held, &check_exact)
        })
    })?;
    if let Some(note) = note {
        sent.message.push_str(&note);
    }
    Ok(sent)
}

/// Each session's input box, held by whatever types into it or presses keys there for a while:
/// a send, Send now on what it holds, and Remove (`Adapter::remove_queued`), whose ↑ and
/// clearing would take a send's text with them, or a send take what ↑ gave back.
static BOXES: Mutex<BTreeMap<String, Arc<Mutex<()>>>> = Mutex::new(BTreeMap::new());

/// Runs `f` holding the input box of the session `key`, after anything else that holds it.
pub(crate) fn at_the_box<T>(key: &str, f: impl FnOnce() -> T) -> T {
    let held = {
        let mut boxes = BOXES.lock().unwrap_or_else(|e| e.into_inner());
        // The ones nothing holds or waits on go, so the map stays as small as what's under way.
        boxes.retain(|_, b| Arc::strong_count(b) > 1);
        boxes.entry(key.to_string()).or_default().clone()
    };
    let _alone = held.lock().unwrap_or_else(|e| e.into_inner());
    f()
}

/// A review you explicitly asked to send is still Codealong's message, with its byline and
/// routes. It can reach a flagged session, but can't open an app with text left to paste.
pub fn tell_by_hand(engine: &crate::engine::Handle, key: &str, text: &str) -> Result<Sent> {
    let cfg = crate::config::current()?;
    send_allowed(Some(engine), || engine.board(), &cfg, key, text, Sender::Codealong, false)
}

/// A flag stops messages from Codealong and other agents before any delivery path, including
/// hosted sessions and automatic resumes. A person can still reply or resume deliberately.
pub fn ensure_not_flagged(cfg: &Config, s: &Session, sender: &Sender) -> Result<()> {
    if cfg.sessions.blocks(s) && (*sender == Sender::Codealong || sender.agent()) {
        bail!("“{}” was flagged by its provider. Automatic messages and resumes are blocked in Settings › Automation; nothing was sent.", s.title);
    }
    Ok(())
}

/// Where a send to `key` goes when `key` moved to another session (`origins::Store::moved_to`).
///
/// Helpers of the moved session, its side conversation (`Sender::Side`), and Codealong itself
/// (`Sender::Codealong`) are forwarded transparently to the current copy so work started before
/// the move doesn't waste a turn hitting a moved-session error — while still passing the target
/// through `ensure_not_flagged`, `leaves_boundary`, and inbound-message permission rules. Agent
/// senders get a forwarding note appended to `Sent::message` naming the new key. Everyone else
/// (`Sender::You`, unrelated agents, other devices) gets `moved_words` so they act on the copy.
pub(crate) fn resolve_moved_target(origins: &crate::origins::Store, board: &Board, key: &str, sender: &Sender) -> Result<(String, Option<String>)> {
    let Some(copy) = origins.moved_to(key, |k| board.session(k).is_some()) else {
        return Ok((key.to_string(), None));
    };
    let forward = match sender {
        Sender::Codealong | Sender::Side(_) => true,
        _ => sender.agent_key().is_some_and(|from| {
            board.session(from).is_some_and(|(_, s)| {
                s.helper.as_ref().and_then(|h| h.parent.as_deref()).is_some_and(|p| p == copy || p == key)
            })
        }),
    };
    if !forward {
        bail!("{}", moved_words(board, key, &copy));
    }
    let note = sender.agent_key().map(|_| {
        let title = board.session(key).map_or_else(|| key.to_string(), |(_, s)| quoted(&s.title));
        let account = copy.split(':').nth(1).unwrap_or_default();
        format!(" (Forwarded: {title} moved to {account} as {copy}; use {copy} going forward.)")
    });
    Ok((copy, note))
}

/// A session that moved to another account (start.rs `move_to`) is neither sent to nor resumed
/// (start.rs `resume`): either would bring it back to life where it was, beside the copy that
/// goes on. Says where it went, for the sender to go there instead. `origins` is where sessions
/// came from (`origins::current`), and a copy counts while the board has it.
pub fn ensure_not_moved(origins: &crate::origins::Store, board: &Board, key: &str) -> Result<()> {
    if let Some(copy) = origins.moved_to(key, |k| board.session(k).is_some()) {
        return Err(SessionMoved { from: key.to_string(), to: copy.clone(), message: moved_words(board, key, &copy), escalates: None }.into());
    }
    Ok(())
}

/// Authoritative move check for exact-recipient dispatch (outbox / `use_held`): enforces recorded
/// move chains in `origins` from `leg` (catching round trips `A -> B -> A` as well as unpublished
/// moves), carrying the combined worst-case `escalates` verdict across every intervening leg, and
/// failing closed on provisional moves or stale snapshots.
pub fn ensure_not_moved_exact_from(origins: &crate::origins::Store, board: &Board, key: &str, leg_id: Option<u64>) -> Result<()> {
    match origins.moves_from(key, leg_id) {
        crate::origins::MoveResolution::Moved { target, escalates, .. } => {
            return Err(SessionMoved { from: key.to_string(), to: target.clone(), message: moved_words(board, key, &target), escalates }.into());
        }
        crate::origins::MoveResolution::Provisional => {
            bail!("That session is in the middle of moving; holding delivery until the move settles.");
        }
        crate::origins::MoveResolution::StaleSnapshot => {
            bail!("Session move history snapshot is older than this message's leg; retrying.");
        }
        crate::origins::MoveResolution::Stayed => {}
    }
    if let Some(copy) = origins.legacy_moved_to_recorded(key, |k| board.session(k).is_some()) {
        return Err(SessionMoved { from: key.to_string(), to: copy.clone(), message: moved_words(board, key, &copy), escalates: None }.into());
    }
    Ok(())
}

/// Where a moved session went, in a sentence that names the session to send to instead.
pub fn moved_words(board: &Board, key: &str, copy: &str) -> String {
    let title = board.session(key).map_or_else(|| key.to_string(), |(_, s)| format!("“{}”", s.title));
    let account = copy.split(':').nth(1).unwrap_or_default();
    format!("{title} moved to {account} and goes on there as {copy}. Send to that session instead.")
}

/// Sends to a session on this device, on the board the windows have and the settings as they
/// stand: what a window's reply box, another device's request and `codealong session send`
/// through the app all come to.
pub fn send_here(engine: &crate::engine::Handle, key: &str, text: &str, sender: Sender, now: bool) -> Result<Sent> {
    let cfg = crate::config::current()?;
    send_from_opts(Some(engine), || engine.board(), &cfg, key, text, sender, now, true)
}

/// A schedule's or a bot's run, sent as `send_here` sends, and past another session's message the
/// session holds for your OK, which stays held for you (`Held::GoesPast`; asked 2026-12-05).
pub(crate) fn send_run(engine: &crate::engine::Handle, key: &str, text: &str, sender: Sender) -> Result<Sent> {
    let cfg = crate::config::current()?;
    send_from_opts_with(Some(engine), || engine.board(), || Ok(crate::origins::current()), &cfg, key, None, text, sender, false, Held::GoesPast, true)
}

/// Whether a send waits for your answer to another session's message the session holds for your
/// OK, as for any prompt (`ensure_not_waiting`), or goes past it by the ways that leave it held
/// (`past_held_routes`), as a run does.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Held { Waits, GoesPast }

/// Like `send_here`, bound strictly to `(key, leg)` without forwarding across a session move and
/// failing closed if `origins.json` cannot be read: used by `outbox.rs` and `use_held` so a move
/// or round trip after claim acquisition can never forward a held message onto a moved copy.
pub(crate) fn send_here_exact_from(engine: &crate::engine::Handle, key: &str, leg_id: Option<u64>, text: &str, sender: Sender, now: bool) -> Result<Sent> {
    let cfg = crate::config::current()?;
    send_from_opts_with(Some(engine), || engine.board(), crate::origins::current_checked, &cfg, key, leg_id, text, sender, now, Held::Waits, false)
}

/// How a message from you would reach the session with this key, for its box to say before you
/// send it: the first of its ways in (`Adapter::routes`) that applies, as `send` tries them. None
/// for a session Codealong runs itself, which its box says in its own words.
pub fn way_in(board: &Board, cfg: &Config, key: &str) -> Result<Option<Way>> {
    first_way(board, cfg, key, |_, routes| routes)
}

/// Whether the session `key` takes a message Codealong sends with nobody at the Mac, as it sends
/// what a command you ran for it printed (serve.rs `tell_run`).
pub fn takes_unattended(board: &Board, cfg: &Config, key: &str) -> bool {
    let Ok((session, _)) = crate::harness::find(board, cfg, key) else { return false };
    reaches_unattended(session.hosted, way_in(board, cfg, key).ok().flatten().as_ref())
}

/// `takes_unattended` for a session Codealong runs itself or not, reached by its first way in:
/// one it runs itself takes it, and one that has a way in that isn't a paste (`pasted_only`).
/// One with none takes nothing.
fn reaches_unattended(hosted: bool, way: Option<&Way>) -> bool {
    hosted || way.is_some_and(|w| !pasted_only(w))
}

/// Whether a session reached this way takes a message only pasted into its app, which would come
/// forward from the background with it on the clipboard and nobody there to paste it.
pub fn pasted_only(way: &Way) -> bool {
    matches!(way, Way::ClaudeApp | Way::Antigravity | Way::Cursor)
}

/// The first of the session's ways in that `keep` keeps and that applies, as `send` tries them.
fn first_way(board: &Board, cfg: &Config, key: &str, keep: impl FnOnce(&dyn crate::harness::Adapter, Vec<Route>) -> Vec<Route>) -> Result<Option<Way>> {
    let (session, account) = crate::harness::find(board, cfg, key)?;
    if session.hosted {
        return Ok(None);
    }
    let adapter = crate::harness::adapter(session.harness);
    let routes = keep(adapter, adapter.routes(&account, session));
    let resume_in = launch::terminal_name(&cfg.apps.terminal);
    Ok(routes.iter().find_map(|r| way_of(r, &|pid| launch::terminal_kind(pid).map(|k| k.name()), &resume_in)))
}

/// What a way in comes to, with `terminal` naming the terminal a process runs in: typing goes
/// into that one, and a session in no terminal Codealong can type into passes to its next way,
/// as a send does.
fn way_of(route: &Route, terminal: &dyn Fn(u32) -> Option<&'static str>, resume_in: &str) -> Option<Way> {
    Some(match route {
        Route::Type { pid } => Way::Typed { app: terminal(*pid)?.to_string() },
        Route::Resume => Way::Resume { app: resume_in.to_string() },
        Route::Own(own) => own.way(),
    })
}

/// A send on its way, which a send of the same text, sender, leg, and delivery options to the same
/// session waits on.
struct Flight {
    key: String,
    text: String,
    /// Exact-recipient dispatches (`send_here_exact_from`) never join an ordinary send's flight so
    /// a held claim cannot skip exact-recipient move validation by inheriting an ordinary leader.
    exact: bool,
    /// Claimed durable move-occurrence ID for exact dispatches so a pre-round-trip claim never
    /// joins a newer leg's flight on the returned session key.
    leg: Option<u64>,
    /// Distinct senders never share a flight so boundary checks, permission class, and attribution
    /// always run under the caller's own identity.
    sender: Sender,
    /// Immediate steer (`now`) and queued delivery never share a flight, nor sends that go past a
    /// message the session holds and ones that wait on it (`held`).
    now: bool,
    held: Held,
    outcome: Mutex<Option<std::result::Result<Sent, Unsent>>>,
    landed: Condvar,
    /// How many sends joined it.
    joined: std::sync::atomic::AtomicUsize,
}

static FLIGHTS: Mutex<Vec<Arc<Flight>>> = Mutex::new(Vec::new());

/// How a send that others joined failed, as each of them gets it: what it said, and that the
/// session waits on its user, for which the server holds an agent's message (outbox.rs) whichever
/// send of it was first.
#[derive(Clone)]
struct Unsent {
    said: String,
    waits: Option<WaitsOnItsUser>,
    wake: Option<crate::wakeask::NeedsWakeApproval>,
    uncertain: Option<DeliveryUncertain>,
    moved: Option<SessionMoved>,
}

impl Unsent {
    fn of(e: &anyhow::Error) -> Unsent {
        Unsent {
            said: format!("{e:#}"),
            waits: e.downcast_ref::<WaitsOnItsUser>().cloned(),
            wake: e.downcast_ref::<crate::wakeask::NeedsWakeApproval>().cloned(),
            uncertain: e.downcast_ref::<DeliveryUncertain>().cloned(),
            moved: e.downcast_ref::<SessionMoved>().cloned(),
        }
    }

    fn error(self) -> anyhow::Error {
        if let Some(w) = self.waits {
            w.into()
        } else if let Some(k) = self.wake {
            k.into()
        } else if let Some(u) = self.uncertain {
            u.into()
        } else if let Some(m) = self.moved {
            m.into()
        } else {
            anyhow!(self.said)
        }
    }
}

/// Runs `send` unless the same text is on its way to the same session already, in which case
/// it waits for that one and says how it went.
#[cfg(test)]
fn join(key: &str, text: &str, send: impl FnOnce() -> Result<Sent>) -> Result<Sent> {
    join_with_policy(key, text, false, None, &Sender::You, false, Held::Waits, send)
}

/// Like `join`, isolating flights by exact-recipient policy (`exact`), claimed leg (`leg`), sender
/// identity (`sender`), and delivery mode (`now`, `held`) so two callers with different
/// authorization, move generation, attribution, or delivery options never share a flight outcome.
#[allow(clippy::too_many_arguments)]
fn join_with_policy(key: &str, text: &str, exact: bool, leg: Option<u64>, sender: &Sender, now: bool, held: Held, send: impl FnOnce() -> Result<Sent>) -> Result<Sent> {
    join_with_policy_hook(key, text, exact, leg, sender, now, held, |_| {}, send)
}

#[allow(clippy::too_many_arguments)]
fn join_with_policy_hook(
    key: &str,
    text: &str,
    exact: bool,
    leg: Option<u64>,
    sender: &Sender,
    now: bool,
    held: Held,
    on_decision: impl FnOnce(bool),
    send: impl FnOnce() -> Result<Sent>,
) -> Result<Sent> {
    let lock = || FLIGHTS.lock().unwrap_or_else(|e| e.into_inner());
    let (flight, joined) = {
        let mut all = lock();
        match all.iter().find(|f| f.key == key && f.text == text && f.exact == exact && f.leg == leg && f.sender == *sender && f.now == now && f.held == held) {
            Some(f) => (f.clone(), true),
            None => {
                let f = Arc::new(Flight {
                    key: key.to_string(),
                    text: text.to_string(),
                    exact,
                    leg,
                    sender: sender.clone(),
                    now,
                    held,
                    outcome: Mutex::new(None),
                    landed: Condvar::new(),
                    joined: Default::default(),
                });
                all.push(f.clone());
                (f, false)
            }
        }
    };
    on_decision(joined);
    if joined {
        flight.joined.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut out = flight.outcome.lock().unwrap_or_else(|e| e.into_inner());
        while out.is_none() {
            out = flight.landed.wait(out).unwrap_or_else(|e| e.into_inner());
        }
        return out.clone().expect("landed").map_err(Unsent::error);
    }
    /// Lands the flight however the send ends, a panic included, so no one waits on it forever.
    struct Landing<'a>(&'a Arc<Flight>, Option<std::result::Result<Sent, Unsent>>);
    impl Drop for Landing<'_> {
        fn drop(&mut self) {
            let outcome = self.1.take().unwrap_or_else(|| Err(Unsent { said: "The send stopped partway.".to_string(), waits: None, wake: None, uncertain: None, moved: None }));
            *self.0.outcome.lock().unwrap_or_else(|e| e.into_inner()) = Some(outcome);
            self.0.landed.notify_all();
            FLIGHTS.lock().unwrap_or_else(|e| e.into_inner()).retain(|f| !Arc::ptr_eq(f, self.0));
        }
    }
    let mut landing = Landing(&flight, None);
    let result = send();
    landing.1 = Some(result.as_ref().map(Sent::clone).map_err(Unsent::of));
    result
}

/// A way in that failed after the prompt may have reached the session, such as typing Ghostty
/// didn't confirm: no other way is tried, or the session could get it twice, and the send counts
/// as sent, unsure (`sent_unsure`).
#[derive(Debug)]
pub(crate) struct MayHaveArrived(pub(crate) String);

impl std::fmt::Display for MayHaveArrived {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for MayHaveArrived {}

/// How one way in went, when it didn't fail.
enum Tried {
    Sent(Sent),
    /// Nothing went this way, so the next way is tried; why, when the note on where it went
    /// instead should say (typing into its terminal didn't work).
    Passed(Option<String>),
}

#[cfg(test)]
fn deliver(engine: Option<&crate::engine::Handle>, board: &Board, cfg: &Config, session_key: &str, text: &str, sender: &Sender, now: bool) -> Result<Sent> {
    deliver_with(engine, board, cfg, session_key, text, sender, now, Held::Waits, &|| Ok(()))
}

#[allow(clippy::too_many_arguments)]
fn deliver_with(engine: Option<&crate::engine::Handle>, board: &Board, cfg: &Config, session_key: &str, text: &str, sender: &Sender, now: bool, held: Held, check_exact: &dyn Fn() -> Result<()>) -> Result<Sent> {
    let (lane, session) = board.session(session_key).ok_or_else(|| anyhow!("That session isn't on the board any more."))?;
    if text.trim().is_empty() {
        bail!("There's nothing to send.");
    }
    let account = crate::harness::account_of(cfg, session).ok_or_else(|| anyhow!("There's no account named {} in config.toml.", session.account))?;
    let origins = crate::origins::current();
    let mut msg = Message::new_with_origins(board, Some(&origins), cfg, text, sender, now);
    let starts = Starts::new(&origins);
    if from_its_helper(board, cfg, &starts, sender, session_key) || to_its_helper(board, &starts, sender, session_key) {
        msg.bypasses = true;
    }
    if let Some(group) = leaves_boundary(board, cfg, sender, session) {
        return Err(crate::letout::LeavesBoundary { to: session.key.clone(), title: session.title.clone(), group }.into());
    }
    let now_ts = crate::util::now_ms();
    let live_out = check_send_exhausted(board, cfg, session, sender, now_ts)?;
    // A command of yours for the session's own shell (`shell_command`), not words for its agent.
    let for_its_shell = !msg.from_agent() && *sender != Sender::Codealong && shell_command(&msg.text);
    if session.hosted {
        // Its adapter has no shell of its own to hand a command to: the agent would get the words.
        if for_its_shell {
            bail!("Codealong runs {} itself, with no shell of its own to run a command that starts with ! in, so nothing was sent.", quoted(&session.title));
        }
        // An agent's or side conversation's message to a hosted session waiting on its user would
        // sit silently behind the blocked turn in ACP's queue instead of being held in the outbox
        // and surfaced on the pending card. Side messages on an open question are already resolved
        // before reaching here (actions/prompts.rs).
        if msg.from_agent() {
            ensure_not_waiting(session, sender)?;
        }
        // Codealong runs it: the prompt goes in over its adapter — into the running turn when
        // asked with Send now and the adapter supports steering, otherwise after the running turn
        // if there is one. A question it waits on is answered from its panel.
        let expanded = attachments::expand(&msg.text, Style::Path);
        let fill_title = |e: anyhow::Error| -> anyhow::Error {
            match e.downcast::<WaitsOnItsUser>() {
                Ok(mut w) => {
                    if w.title.is_empty() {
                        w.title = session.title.clone();
                    }
                    if w.to.is_empty() {
                        w.to = session.key.clone();
                    }
                    w.into()
                }
                Err(e) => e,
            }
        };
        // Into the turn with Send now, or one its adapter holds open only for agents it left
        // running, as a terminal session's ended turn takes it (`acp::steer_into`).
        check_exact()?;
        if let Some(sent_now) = crate::acp::steer_into(session, &expanded, crate::acp::QueueAuthor::from_sender(sender), msg.now).map_err(fill_title)? {
            return Ok(sent_now);
        }
        check_exact()?;
        let folder = crate::worktree::ready_to_wake(cfg, session, Path::new(&lane.path));
        return crate::acp::send_as(&account, session_key, &expanded, Some(Path::new(&lane.path)), crate::acp::QueueAuthor::from_sender(sender)).map(|sent| Sent { message: crate::worktree::said_after(&sent.message, folder), ..sent }).map_err(fill_title);
    }
    // One that isn't running goes on when it's sent something, whichever way it goes (a resume,
    // OpenCode's service, the Codex app), which nothing does on an account turned off; one at
    // work still takes it.
    if !session.live && session.status != Status::Working {
        account.ensure_on()?;
    }
    // Each harness says which ways reach the session, best first (`harness::Adapter::routes`); a
    // run past a message it holds for your OK, only those that leave it held (`past_held_routes`).
    let adapter = crate::harness::adapter(session.harness);
    let past = (held == Held::GoesPast && !for_its_shell).then(|| past_held_routes(adapter, &account, session, msg.bypasses)).flatten();
    let has_past = past.is_some();
    let mut routes = past.unwrap_or_else(|| adapter.routes(&account, session));
    // For a stopped session without a pending terminal/move ask, check `wakes` before
    // `ensure_not_waiting` so a second agent message while a held wake is up also goes to `wakeask`.
    if !session.live && msg.from_agent() && crate::wakeask::allows_before_wait(&session.key) {
        let ctx = crate::harness::Ctx { account: &account };
        let holds = || adapter.would_hold_messages(&ctx, session);
        let out_of_sight = || crate::start::resume_out_of_sight(&account, &crate::util::home());
        if let Some(woken) = wakes(cfg, &starts, |k| board.session(k).is_some(), &msg, session, &routes, holds, out_of_sight)? {
            check_exact()?;
            return wake(engine, board, cfg, session, woken, &msg);
        }
    }
    if !has_past {
        ensure_not_waiting(session, sender)?;
    }
    if msg.from_agent() {
        routes = agent_routes(session, routes)?;
    } else if *sender == Sender::Codealong {
        routes = codealong_routes(session, routes)?;
    } else if for_its_shell {
        routes = shell_routes(adapter, routes);
        if routes.is_empty() {
            let title = quoted(&session.title);
            bail!(if session.live {
                format!("Codealong can't hand {title} a command that starts with ! to run in its own shell from here, so nothing was sent. Open it and run the command there.")
            } else {
                format!("{title} isn't running, so there's no shell for the command to run in; nothing was sent.")
            });
        }
    }
    let mut out = through(&routes, &session.title, |route, untyped, passes| {
        check_exact()?;
        attempt(engine, route, board, session, &account, cfg, &msg, untyped, passes)
    })?;
    if let Some(exhausted) = live_out {
        let note = crate::exhausted::live_send_note(&session.account, &exhausted, now_ts);
        out.message = if out.message.is_empty() { note } else { format!("{} {note}", out.message.trim_end()) };
    }
    Ok(out)
}

/// Checks whether an agent-to-agent send (`Sender::Agent` / `AgentFyi`) targets a session whose
/// account is currently exhausted (exhausted.rs). Refuses stopped and hosted sessions (waking a
/// stopped session would spawn a new failing job, and hosted sessions return before `wakes`);
/// lets live non-hosted sessions deliver so the prompt stays in history for `continue_when_lifted`,
/// returning `Some(Out)` so the reply notes when the account resets.
fn check_send_exhausted(board: &Board, cfg: &Config, session: &Session, sender: &Sender, now: i64) -> Result<Option<crate::exhausted::Out>> {
    if !matches!(sender, Sender::Agent(_) | Sender::AgentFyi(_) | Sender::LinkedHelper { .. }) {
        return Ok(None);
    }
    let Some(out) = crate::exhausted::check(board, cfg, &session.account, session.model.as_deref(), now) else {
        return Ok(None);
    };
    if session.hosted || !session.live {
        bail!("{}", crate::exhausted::send_error(session, &out, now));
    }
    Ok(Some(out))
}

/// Tries each way in, best first, until one sends it (`attempt`, given why typing didn't work
/// and whether a way comes after). One that may have put it in the session ends the send
/// (`sent_unsure`).
fn through(routes: &[Route], title: &str, mut attempt: impl FnMut(&Route, Option<&str>, bool) -> Result<Tried>) -> Result<Sent> {
    let mut last_err = None;
    // Why typing into its terminal didn't work, for the note on the way it went instead.
    let mut untyped = None;
    let last = routes.len().saturating_sub(1);
    for (i, route) in routes.iter().enumerate() {
        match attempt(route, untyped.as_deref(), i < last) {
            Ok(Tried::Sent(sent)) => return Ok(sent),
            // This way doesn't reach the session; the next one may.
            Ok(Tried::Passed(why)) => untyped = why.or(untyped),
            Err(e) => match sent_unsure(e) {
                Ok(sent) => return Ok(sent),
                Err(e) => last_err = Some(e),
            },
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow!("Codealong can't reach {} to send it this. Open it and send it there.", quoted(title))))
}

/// A send that failed after it may have put the prompt in the session (`MayHaveArrived`) as sent,
/// unsure, with what it said; any other failure as it was. Told it failed, a sender puts it back
/// to send again (the windows' box, Codealong's own messages trying again later), and the session
/// had it twice (2026-10-17). Its record says soon enough whether it went in.
pub(crate) fn sent_unsure(e: anyhow::Error) -> Result<Sent> {
    e.downcast::<MayHaveArrived>().map(|m| Sent { uncertain: true, ..sent(m.0) })
}

/// Whether it waits on you to answer a prompt (a permission, a question through its harness),
/// not only asking you something in its reply, nor stuck (`Session::stalled_since`). A stuck
/// session is at no prompt: its turn has gone quiet on a command, and Claude Code queues what's
/// typed then as it does while it works, for once the step it's on ends; or its turn ended on a
/// command left running in the background (`Session::background`, which Jev reads as stuck when
/// it waits on a sign-in), which runs detached from the terminal, so the session sits at its
/// prompt (board.rs `claude_busy_since`). Either takes a message in its own terminal, so it
/// takes one from Codealong too (asked 2026-10-18).
pub(crate) fn waits_on_you(session: &Session) -> bool {
    session.waits_at_a_prompt()
}

/// A session waiting on you is never typed into: what's typed would answer its prompt. One that
/// only asks you something in its reply (`Session::asks`), or is stuck, takes what you send like
/// any prompt. The error is a `WaitsOnItsUser`, so the server can hold an agent's message until
/// it doesn't wait any more (outbox.rs).
pub(crate) fn ensure_not_waiting(session: &Session, sender: &Sender) -> Result<()> {
    if waits_on_you(session) {
        return Err(WaitsOnItsUser { to: session.key.clone(), title: session.title.clone(), agent: sender.agent() }.into());
    }
    Ok(())
}

/// Why nothing was sent to a session: it waits on its user to answer a prompt (`waits_on_you`).
/// `to` is the resolved recipient session key (after any move forwarding) so the outbox stores
/// the message under the live copy's key; `agent` says the message was an agent's or a side
/// conversation's, which is told it's the session's user who answers; you're told to answer it
/// yourself.
#[derive(Debug, Clone)]
pub(crate) struct WaitsOnItsUser {
    pub(crate) to: String,
    pub(crate) title: String,
    pub(crate) agent: bool,
}

impl std::fmt::Display for WaitsOnItsUser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.agent {
            true => write!(f, "{} is waiting on its user to answer a prompt, so nothing was sent. Try again once they have.", quoted(&self.title)),
            false => write!(f, "{} is waiting on you; open it to answer.", quoted(&self.title)),
        }
    }
}

impl std::error::Error for WaitsOnItsUser {}

/// Typed error signaling that ownership of an outbound message became uncertain across persistent
/// stores (e.g., `acp/queue.rs` wrote a tentative entry to `hosted.json` and failed to roll it
/// back when a prompt opened). Both callers and `outbox.rs` suppress retries and duplicates so
/// at most one store can recover the message.
#[derive(Debug, Clone)]
pub(crate) struct DeliveryUncertain(pub(crate) String);

impl std::fmt::Display for DeliveryUncertain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DeliveryUncertain {}

/// Delivers an approved held wake (`wakeask.rs`) with `bypasses = true`: resumes or delivers live.
#[allow(clippy::too_many_arguments)]
pub(crate) fn send_approved_wake(engine: &crate::engine::Handle, board: &Board, cfg: &Config, origins: &crate::origins::Store, session: &Session, account: &AccountCfg, text: &str, sender: &Sender, resume_place: Option<Place>) -> Result<Sent> {
    let mut msg = Message::new_with_origins(board, Some(origins), cfg, text, sender, false);
    msg.bypasses = true;
    if let Some(place) = resume_place { return wake(Some(engine), board, cfg, session, (place, Link::Neither), &msg); }
    let routes = agent_routes(session, crate::harness::adapter(session.harness).routes(account, session))?;
    through(&routes, &session.title, |route, untyped, passes| attempt(Some(engine), route, board, session, account, cfg, &msg, untyped, passes))
}

/// Typed error returned by `ensure_not_moved` when a session moved to a newer copy, so
/// `outbox::send_now` (bound strictly to its claimed recipient) treats a mid-dispatch move as
/// non-delivery rather than forwarding past a permission-escalating move.
#[derive(Debug, Clone)]
pub(crate) struct SessionMoved {
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) message: String,
    /// Authoritative handover permission-escalation verdict from `origins::MoveLeg`, when recorded.
    pub(crate) escalates: Option<bool>,
}

impl std::fmt::Display for SessionMoved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SessionMoved {}

/// Why an agent never starts a session that isn't running again, after the session's name:
/// resumed on its words, the session would take them as its user's own prompt, and spend their
/// usage, with nobody at this Mac having asked. A send never resumes one for an agent
/// (`agent_routes`), nor does a resume (`ensure_may_resume`), and the command can't ask for one
/// (actions.rs). The one way round it is Codealong's own, by a setting of yours (`wakes`), with a
/// first line that says the session was resumed for another session's message.
pub(crate) const NOT_STARTED_AGAIN: &str = "isn't running, and a message from another session doesn't start it again, so nothing was sent. Its user can resume it, or `codealong start` starts a new session.";

/// Whether `sender` may start the session `title` names again where it isn't running (start.rs
/// `resume`): you may, from a window here or another of your devices; an agent never does.
pub(crate) fn ensure_may_resume(sender: &Sender, title: &str) -> Result<()> {
    if sender.agent() {
        bail!("{} {NOT_STARTED_AGAIN}", quoted(title));
    }
    Ok(())
}

/// How a start links a session that isn't running to the agent's that sends it a message, which
/// Codealong resumes it for (`wakes`).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Link {
    /// It started the agent's session, which reports what it was asked for.
    StartedYours,
    /// The agent's session started it, and hands it more of the work it was started for.
    YoursStarted,
    /// No start links them.
    Neither,
}

/// Where an agent's message resumes the session it's for, which isn't running, and how a start
/// links them: a message from any session, with `[sessions] resume_for_any_session` on, else only
/// one along a start that said which session it made (`origins::Store::known_starter_of`), from
/// or to the session that stands for the one it names (`Starts::stands_for`: a bot's session now,
/// for one its earlier session started), with `[sessions] resume_for_sessions_it_started` on, or
/// one from a bot you let wake sessions
/// (`Message::from_bot`). Agents hand each other work and report on it
/// (`codealong session send`), and Claude Code's background service ends a job left idle at its
/// prompt for an hour, so the session a message is for has often stopped: a session waiting to
/// hear back would never hear, and one handed more of its work could only be replaced by a new one
/// (`codealong start`) that knows none of what it did. Codealong resumes it by itself, by your
/// setting (`wake`), out of sight (`start::resume_out_of_sight`, `out_of_sight`): the session is
/// told it had stopped and whose message it is, and the agent that it was resumed. Never one you
/// archived or marked done, one whose harness doesn't go on by a resume (a Claude app session goes
/// on in its app), nor one that skips permission prompts where the message doesn't claim its
/// permission class (`!msg.bypasses`), or may as far as Codealong can tell (`holds`,
/// `Adapter::would_hold_messages`): running, it would hold the message for you (claude/peer.rs),
/// and as a resume's prompt it would act on it unasked. None for
/// a message from no session, which goes no further than an agent's does (`agent_routes`); an
/// error says why one from a session isn't resumed.
fn wakes(cfg: &Config, starts: &Starts, exists: impl Fn(&str) -> bool, msg: &Message, session: &Session, routes: &[Route], holds: impl FnOnce() -> bool, place: impl FnOnce() -> Option<Place>) -> Result<Option<(Place, Link)>> {
    let Some(from) = msg.sender.agent_key() else { return Ok(None) };
    let resumes = routes.iter().any(|r| matches!(r, Route::Resume));
    if session.live || !resumes {
        return Ok(None);
    }
    let started = |child: &str, by: &str| starts.origins.known_starter_of(child).is_some_and(|p| starts.stands_for(p, by, &exists));
    let link = if started(from, &session.key) {
        Link::StartedYours
    } else if started(&session.key, from) {
        Link::YoursStarted
    } else {
        Link::Neither
    };
    let linked_whom = match link {
        Link::StartedYours => Some("one it started"),
        Link::YoursStarted => Some("the one that started it"),
        Link::Neither => None,
    };
    let bot = msg.from_bot.as_ref().map(|(s, w)| (s.as_str(), *w));
    let place = crate::wakeask::check_auto_wake(cfg, session, linked_whom, bot, msg.bypasses, holds, place)?;
    Ok(Some((place, link)))
}

/// The sessions being started or resumed lately (`wake`, `tell_waking`, `start::move_to`,
/// `start::move_to_folder`, `start::resume`), each with when (epoch ms): `woken.json` next to the
/// config, which the app and the `codealong` command share, since with the app closed each
/// command sends by itself. The board goes on saying a session isn't running for a few seconds
/// after it's launched or moved (until the next scan finds it, and `claude::Reader::closed_copies`
/// lists a move's copy stopped as soon as `origins.json` notes it), and an automatic wake then
/// would resume it a second time, beside the first.
fn woken_path() -> std::path::PathBuf {
    crate::config::support_dir().join("woken.json")
}

/// What `woken.json` holds, for the error when it doesn't read as that.
const WOKEN: &str = "a list of sessions resumed for a message";

/// How long after a session was resumed for a message another isn't resumed for: the board has
/// it running well before, or the resume came to nothing and another may try.
const WAKING_MS: i64 = 120_000;

/// Claims a resume of the session `key` for a message `now` in `woken`, which this prunes: not
/// while it was resumed for one less than `WAKING_MS` ago. Says whether it claimed it.
fn claim_wake(woken: &mut BTreeMap<String, i64>, key: &str, now: i64) -> bool {
    woken.retain(|_, at| now - *at < WAKING_MS);
    if woken.contains_key(key) {
        return false;
    }
    woken.insert(key.to_string(), now);
    true
}

/// A claim in `woken.json` held while a session starts or resumes (`note_waking`, `resume_once`).
/// Dropping it releases the claim so a failed launch doesn't block retries for `WAKING_MS`; call
/// `keep` once the launch is under way so the claim stays until the board sees it live.
pub(crate) struct WakeClaim {
    path: std::path::PathBuf,
    key: String,
    at: i64,
    kept: bool,
}

impl WakeClaim {
    pub(crate) fn keep(mut self) {
        self.kept = true;
    }
}

impl Drop for WakeClaim {
    fn drop(&mut self) {
        if !self.kept {
            release_wake_in(&self.path, &self.key, self.at);
        }
    }
}

/// Claims `key` in `path` at `now` (`claim_wake`), returning a guard that releases the claim on
/// drop unless kept (`WakeClaim::keep`), or `None` when `key` was claimed already.
fn claim_wake_in(path: &Path, key: &str, now: i64) -> Result<Option<WakeClaim>> {
    let mut claimed = false;
    crate::store::change(path, WOKEN, |woken: &mut BTreeMap<String, i64>| {
        let before = woken.clone();
        claimed = claim_wake(woken, key, now);
        *woken != before
    })?;
    Ok(claimed.then(|| WakeClaim { path: path.to_path_buf(), key: key.to_string(), at: now, kept: false }))
}

fn release_wake_in(path: &Path, key: &str, at: i64) {
    // It didn't go on, so the next message may try again. A file that can't be changed now only
    // keeps that one waiting out `WAKING_MS`.
    let _ = crate::store::change(path, WOKEN, |woken: &mut BTreeMap<String, i64>| woken.get(key) == Some(&at) && woken.remove(key).is_some());
}

/// Notes in `woken.json` that `key` is starting or resuming right now (`start::move_to`,
/// `start::move_to_folder`, `start::resume`), so an automatic wake (`resume_once`: a PR nudge or
/// an agent message) doesn't start a second copy while its terminal or background job is booting
/// and the board still shows it stopped. Returns a guard when it placed the claim, or `None` when
/// `key` was claimed already (e.g. by `resume_once`) or the file couldn't be updated.
pub(crate) fn note_waking(key: &str) -> Option<WakeClaim> {
    match claim_wake_in(&woken_path(), key, crate::util::now_ms()) {
        Ok(claim) => claim,
        Err(e) => {
            eprintln!("Couldn't note that {key} is starting: {e:#}");
            None
        }
    }
}

/// Resumes the session `place` on `prompt` as Codealong does by itself, on the account's own
/// model, as a send from its box resumes it unless you pick another. It's claimed first
/// (`claim_wake`), so a message or news sent while another resumes it, or just after, comes again
/// once it runs rather than resuming it twice: None when it was claimed already. The claim is only
/// the file's lock long, so nothing waits on another session's resume.
fn resume_once(board: &Board, cfg: &Config, session: &Session, place: Place, prompt: &str) -> Result<Option<crate::start::Resumed>> {
    let key = session.key.as_str();
    let Some(claim) = claim_wake_in(&woken_path(), key, crate::util::now_ms())? else {
        return Ok(None);
    };
    let how = crate::start::ResumeIn { place, model: None, effort: None };
    let resumed = crate::start::resume(board, cfg, key, &how, prompt, &Sender::Codealong)?;
    claim.keep();
    Ok(Some(resumed))
}

/// Resumes the session `place` on an agent's message, as `wakes` allows (`resume_once`): as
/// Codealong resumes one by itself, the message led by the line that says it had stopped and was
/// resumed for another session's message, not its user's (`RESUMED_FOR_A_MESSAGE`), then by the
/// agent's byline, which says whose it is and how to answer; the agent is told it wasn't running.
/// What `wakes` found still holds once it's claimed. Where its harness goes on with a copy, a copy
/// resumed for the session that started it carries on that start (`origins::carry_start`), so
/// that session can resume the copy in turn, and `actions::hand_over` archives the old session.
fn wake(engine: Option<&crate::engine::Handle>, board: &Board, cfg: &Config, session: &Session, woken: (Place, Link), msg: &Message) -> Result<Sent> {
    let prompt = format!("{RESUMED_FOR_A_MESSAGE}\n\n{}", msg.text.trim());
    wake_with(engine, cfg, session, woken, || resume_once(board, cfg, session, woken.0, &prompt), crate::origins::carry_start)
}

fn wake_with(
    engine: Option<&crate::engine::Handle>,
    cfg: &Config,
    session: &Session,
    (place, link): (Place, Link),
    resume: impl FnOnce() -> Result<Option<crate::start::Resumed>>,
    carry_start: impl FnOnce(&str, &str),
) -> Result<Sent> {
    let key = session.key.as_str();
    let Some(resumed) = resume()? else {
        bail!("{} is being resumed for another message sent to it just now, so yours wasn't sent: send it again in a minute, once it's running.", quoted(&session.title));
    };
    let copied = resumed.key.as_deref().filter(|k| *k != session.key);
    if let Some(copy) = copied {
        if link == Link::YoursStarted {
            carry_start(copy, key);
        }
        if let Some(engine) = engine {
            crate::actions::hand_over(engine, key, copy);
        }
    }
    let copy = copied.map(|k| format!(" It goes on as {k}: send there from now on.")).unwrap_or_default();
    let why = match link {
        Link::StartedYours => "; it started your session",
        Link::YoursStarted => "; your session started it",
        Link::Neither => "",
    };
    Ok(sent(format!("{} wasn't running{why}, so Codealong resumed it {} with your message and told it it had stopped.{copy}", quoted(&session.title), crate::start::place_words(place, cfg))))
}

/// Whether a prompt is a command for the session's own shell: it starts with `!`, which Claude
/// Code's box takes as one (bash mode), running it in the session and handing the agent what it
/// prints. A prompt that opens with an image isn't one: the `!` is the image's, which Claude
/// Code's box gets as a mention (`Adapter::typed_attachments`), so it goes any way a prompt does.
pub fn shell_command(text: &str) -> bool {
    let text = text.trim_start();
    text.starts_with('!') && !attachments::leads_with_link(text)
}

/// The command a prompt led by `!` runs (`shell_command`): what follows the `!`, as the box's
/// bash mode runs it.
pub fn shell_command_body(text: &str) -> &str {
    let text = text.trim_start();
    text.strip_prefix('!').unwrap_or(text).trim()
}

/// The ways in a command for the session's shell may take (`shell_command`): typed into its
/// terminal where its harness's box runs a `!` (`Adapter::typed_shell_commands`), and its
/// harness's own ways that run one (`Own::runs_shell_commands`). Any other would hand the agent
/// the words to act on as it saw fit, or resume the session on them.
pub(crate) fn shell_routes(adapter: &dyn crate::harness::Adapter, routes: Vec<Route>) -> Vec<Route> {
    routes
        .into_iter()
        .filter(|r| match r {
            Route::Type { .. } => adapter.typed_shell_commands(),
            Route::Resume => false,
            Route::Own(own) => own.runs_shell_commands(),
        })
        .collect()
}

/// How a command of yours led by `!` would reach the session with this key to run in its own
/// shell (`shell_routes`), for its box to say what ⌥⏎ does there: the first of those ways that
/// applies, as `send` tries them. None where there's none, and for a session Codealong runs.
pub fn shell_way_in(board: &Board, cfg: &Config, key: &str) -> Result<Option<Way>> {
    first_way(board, cfg, key, shell_routes)
}

/// The ways a run goes into `session` past another session's message it holds for your OK, where
/// that's all it waits on (`board::holds_only_a_message`): those that leave the dialog alone
/// (`Own::goes_past_a_held_message`). Typed into its terminal, the words went to the dialog and
/// Return denied the message (2.1.337 in tmux, 2026-12-05). None without one: the run waits.
pub(crate) fn past_held_routes(adapter: &dyn crate::harness::Adapter, account: &AccountCfg, session: &Session, bypasses: bool) -> Option<Vec<Route>> {
    let past = |r: &Route| matches!(r, Route::Own(own) if own.goes_past_a_held_message(session, bypasses));
    crate::board::holds_only_a_message(session).then(|| adapter.routes(account, session).into_iter().filter(past).collect::<Vec<_>>()).filter(|r| !r.is_empty())
}

/// The ways in an agent's message may take, of the session's own. A harness with a way in for
/// other sessions' messages (`Adapter::takes_messages`: one that tells the model a message is
/// another session's, and may hold it for the session's user) takes it only that way: typed
/// into its terminal, the message would read as its user's own words. The others take it typed
/// or by their own ways that take an agent's (`Own::takes_agents`), the byline saying whose it
/// is. A way that resumes a session or leaves the prompt for someone to send isn't for an agent.
pub(crate) fn agent_routes(session: &Session, routes: Vec<Route>) -> Result<Vec<Route>> {
    let adapter = crate::harness::adapter(session.harness);
    let left_to_send = routes.iter().any(|r| matches!(r, Route::Own(own) if own.leaves_it_to_paste()));
    let kept: Vec<Route> = routes
        .into_iter()
        .filter(|r| match r {
            Route::Own(own) => own.takes_agents(),
            Route::Type { .. } => !adapter.takes_messages(),
            Route::Resume => false,
        })
        .collect();
    if kept.is_empty() {
        let title = quoted(&session.title);
        let word = adapter.harness().word();
        bail!(if left_to_send {
            format!("{word} takes no prompts from outside; Codealong can only put one on the clipboard for someone at this machine, so nothing was sent.")
        } else if !session.live {
            format!("{title} {NOT_STARTED_AGAIN}")
        } else if adapter.takes_messages() {
            format!("{title} doesn't take messages from other sessions (its {word} doesn't listen for them), and typing into its terminal would read as its user's words, so nothing was sent.")
        } else {
            format!("{title} runs where Codealong can't type, so nothing was sent.")
        });
    }
    Ok(kept)
}

/// The ways in what Codealong sends by itself takes: first those an agent's message takes (a
/// harness's own way for other sessions' messages, which shows it as Codealong's), then the ways
/// that put it in as typed (its terminal, a background job's box), its first line saying whose it
/// is. Never one that opens an app with it to send, or leaves it on the clipboard, which would come
/// up in front of you unasked, nor a resume.
pub(crate) fn codealong_routes(session: &Session, routes: Vec<Route>) -> Result<Vec<Route>> {
    let (mut first, mut then) = (Vec::new(), Vec::new());
    for r in routes {
        match &r {
            Route::Own(own) if own.takes_agents() => first.push(r),
            _ if r.as_typed() => then.push(r),
            _ => {}
        }
    }
    first.append(&mut then);
    if first.is_empty() {
        bail!("Codealong can't reach {}: it isn't running anywhere Codealong can send to.", quoted(&session.title));
    }
    Ok(first)
}

/// One way in: it went, or nothing went and the next way is tried, or it failed. `untyped` is
/// why typing into the session's terminal didn't work, when that was tried first; `passes`,
/// whether there's a way after this one, which typing gives up for sooner.
#[allow(clippy::too_many_arguments)]
fn attempt(engine: Option<&crate::engine::Handle>, route: &Route, board: &Board, session: &Session, account: &AccountCfg, cfg: &Config, msg: &Message, untyped: Option<&str>, passes: bool) -> Result<Tried> {
    attempt_with(engine, route, session, account, msg, untyped, passes, || {
        crate::start::resume(board, cfg, &session.key, &crate::start::ResumeIn { place: crate::start::default_resume_place(account, &crate::util::home()), ..Default::default() }, &msg.text, msg.sender)
    })
}

#[allow(clippy::too_many_arguments)]
fn attempt_with(
    engine: Option<&crate::engine::Handle>,
    route: &Route,
    session: &Session,
    account: &AccountCfg,
    msg: &Message,
    untyped: Option<&str>,
    passes: bool,
    resume: impl FnOnce() -> Result<crate::start::Resumed>,
) -> Result<Tried> {
    let text: &str = &msg.text;
    let busy = mid_turn(session);
    let now = msg.now_for(session);
    let adapter = crate::harness::adapter(session.harness);
    let title = quoted(&session.title);
    match route {
        Route::Type { pid } => {
            let clear = adapter.clears_before_typing(account, session);
            // Sent now with its harness's keys where its terminal can press them; Return
            // otherwise, which sends it into the running turn already where the harness has no
            // keys of its own for that (Codex).
            let keys = adapter.sends_now_with().filter(|_| now);
            let presses = launch::terminal_kind(*pid).is_some_and(|k| k.presses_keys());
            let submit = match keys {
                Some(k) if presses => launch::Submit::Keys(k),
                _ => launch::Submit::Return,
            };
            let expanded = attachments::expand(text, adapter.typed_attachments());
            let typed = boxed(&expanded);
            let since = crate::util::now_ms();
            match launch::terminal_type_session(*pid, Path::new(&session.cwd), &typed, clear, submit, passes) {
                Ok(launch::Typed::Into(app)) => {
                    let said = sent(match (now, submit, keys) {
                        (true, launch::Submit::Keys(_), _) => format!("Typed into {title} in {app} and sent now: it reads it without waiting for its current step."),
                        (true, _, None) => format!("Typed into {title} in {app} and sent now: it takes it into the turn it's taking."),
                        (true, _, Some(_)) => format!("Typed into {title} in {app}, which can't press the keys that send it now, so it takes it after its current step."),
                        _ if busy => format!("Typed into {title} in {app}; it takes it after its current step."),
                        _ => format!("Typed into {title} in {app}."),
                    });
                    // Held for the turn, where its harness says what it holds.
                    let queued = (busy && submit == launch::Submit::Return).then(|| adapter.queued_as(account, session, &typed, since)).flatten();
                    Ok(Tried::Sent(Sent { queued, ..said }))
                }
                Ok(launch::Typed::Nowhere(why)) => Ok(Tried::Passed(Some(why))),
                Err(_) => Err(MayHaveArrived(format!("Codealong started typing this into {title}, and its terminal didn't confirm it went in: look there before sending it again.")).into()),
            }
        }
        Route::Resume => {
            let resumed = resume()?;
            if let (Some(engine), Some(copy)) = (engine, resumed.key.as_deref().filter(|k| *k != session.key)) {
                crate::actions::hand_over(engine, &session.key, copy);
            }
            Ok(Tried::Sent(resumed.sent))
        }
        Route::Own(own) => own.deliver(&msg.delivery(session, account, untyped)).map(Tried::Sent),
    }
}

/// Switches a running session to `model`, one of its account's (`Adapter::models`), for that
/// session alone (`switch`).
pub fn switch_model(board: &Board, cfg: &Config, key: &str, model: &str) -> Result<String> {
    switch(board, cfg, key, Switch::Model(model.trim()))
}

/// Switches a running session to `effort`, one of its account's levels (`Adapter::efforts`), for
/// that session alone (`switch`).
pub fn switch_effort(board: &Board, cfg: &Config, key: &str, effort: &str) -> Result<String> {
    switch(board, cfg, key, Switch::Effort(effort.trim()))
}

/// Switches a session to `mode`, one of the modes it offers (`Session::modes`, by id), for that
/// session alone. One Codealong runs through its agent (acp.rs `switch_mode`), mid-turn too and
/// while it waits on you, as Shift+Tab does in Claude Code's terminal: what it asks next goes by
/// the new mode, and what it asks now still waits for your answer. One in a terminal by Shift+Tab
/// pressed there (cycle.rs). Any other has its mode changed where it runs.
pub fn switch_mode(board: &Board, cfg: &Config, key: &str, mode: &str) -> Result<ModeSwitched> {
    let (session, account) = crate::harness::find(board, cfg, key)?;
    let title = quoted(&session.title);
    if session.modes.is_empty() {
        bail!("Codealong can't switch {title}'s mode: change it where it runs.");
    }
    let Some(to) = session.modes.iter().find(|m| m.id == mode.trim()) else {
        bail!("{:?} isn't a mode {title}'s agent offers.", mode.trim());
    };
    if !session.hosted {
        return crate::cycle::switch(&account, session, to);
    }
    let fallback = board.session(key).map(|(l, _)| Path::new(&l.path));
    let now = crate::acp::switch_mode(&account, key, &to.id, fallback)?;
    let named = |id: &str| session.modes.iter().find(|m| m.id == id).map_or_else(|| id.to_string(), |m| m.label.clone());
    let message = if now == to.id { format!("{title} is in {} mode now.", to.label) } else { format!("{title} is in {} mode: its agent didn't take {}.", named(&now), to.label) };
    Ok(ModeSwitched { message, mode: now })
}

/// Switches a session's model or effort level, for that session alone: one Codealong runs
/// through its agent (acp.rs `switch`, queued while a turn runs and applied as soon as it ends,
/// before any queued prompt), one that goes on in its harness's app through the app, for its
/// next turn (`Own::switch`), any other by its harness's command typed into its terminal or a
/// background job's box (`Adapter::model_command`, `effort_command`), the way a prompt is typed,
/// and seen through as its harness needs (`Adapter::type_switch`). Only typed
/// (`Route::as_typed`): another way in would take the command as a prompt. Mid-turn in a
/// terminal only where its harness runs the command at once (`Adapter::switches_mid_turn`), for
/// the turn's next step; in another's it would wait as a prompt does, and never while a terminal
/// session waits on you, where it would answer. The app takes it whenever, running or not.
fn switch(board: &Board, cfg: &Config, key: &str, to: Switch) -> Result<String> {
    let (session, account) = crate::harness::find(board, cfg, key)?;
    let adapter = crate::harness::adapter(session.harness);
    let title = quoted(&session.title);
    let (what, value) = (to.what(), to.value());
    let (taken, command) = match to {
        Switch::Model(model) => (adapter.takes_model() && crate::start::valid_model(model), adapter.model_command()),
        Switch::Effort(effort) => (adapter.efforts().iter().any(|(id, _)| *id == effort), adapter.effort_command()),
    };
    if !taken {
        bail!("{value:?} isn't {} Codealong can switch {title} to.", if what == "model" { "a model" } else { "an effort level" });
    }
    let label = |now: &str| match to {
        Switch::Model(_) => crate::start::model_label(adapter, &account, now),
        Switch::Effort(_) => format!("{now} effort"),
    };
    let in_app = adapter.routes(&account, session).into_iter().find_map(|r| match r {
        Route::Own(own) if own.switches() => Some(own),
        _ => None,
    });
    if let (false, Some(own)) = (session.hosted, in_app) {
        let now = own.switch(session, &account, to)?;
        return Ok(format!("{title} is on {} from its next turn.", label(&now)));
    }
    // Codealong runs it: acp::switch picks an unloaded session up in its adapter process when
    // needed, and queues a switch while a turn runs.
    if session.hosted {
        let fallback = board.session(key).map(|(l, _)| Path::new(&l.path));
        return Ok(match crate::acp::switch(&account, key, to, fallback)? {
            crate::acp::Switched::Now => format!("{title} is on {} now.", label(value)),
            crate::acp::Switched::Queued => format!("{title} switches to {} after its current turn.", label(value)),
            crate::acp::Switched::Unchanged => format!("{title} stays on {}.", label(value)),
            crate::acp::Switched::Superseded => format!("{title} already moved to a newer selection."),
        });
    }
    if !session.live {
        bail!("{title} isn't running: pick its {what} as it resumes.");
    }
    let mid_turn = crate::harness::turn_running(session);
    if mid_turn && !adapter.switches_mid_turn() {
        bail!("{title} is in the middle of a turn: switch its {what} once the turn ends.");
    }
    ensure_not_waiting(session, &Sender::You)?;
    let Some(command) = command else {
        bail!("{} has no command to switch a running session's {what}.", adapter.harness().word());
    };
    let text = format!("{command} {value}");
    let mut why = None;
    let mut typ = |text: &str| -> Result<bool> {
        let msg = Message::new(board, cfg, text, &Sender::You, false);
        for route in adapter.routes(&account, session).iter().filter(|r| r.as_typed()) {
            match attempt(None, route, board, session, &account, cfg, &msg, None, false)? {
                Tried::Sent(_) => return Ok(true),
                Tried::Passed(passed) => why = passed.or(why.take()),
            }
        }
        Ok(false)
    };
    let from = if mid_turn { " from its next step" } else { "" };
    match adapter.type_switch(&account, session, to, &text, &mut typ)? {
        Some(crate::harness::Switched::On(now)) => {
            let capped = if now == value { String::new() } else { format!(" ({value} is over the account's cap)") };
            return Ok(format!("Switched {title} to {}{capped}{from}: `{text}` went into its terminal.", label(&now)));
        }
        Some(crate::harness::Switched::Unsaid) => {
            return Ok(format!("`{text}` went into {title}'s terminal{from}. {} says only there what it set, and its next reply will show it.", adapter.harness().word()));
        }
        None => {}
    }
    bail!("Codealong can't type into {title}'s terminal{}, so its {what} wasn't switched. Run `{text}` there.", why.map(|w| format!(" ({w})")).unwrap_or_default())
}

/// Sends your prompt one of a harness's own ways in, outside a send: its app's, for a session
/// that goes on there (`start::resume`). An empty prompt opens the session there.
pub(crate) fn deliver_yours(own: &dyn Own, session: &Session, account: &AccountCfg, text: &str) -> Result<Sent> {
    own.deliver(&Delivery { session, account, text, agent: None, bypasses: true, now: false, untyped: None }).or_else(sent_unsure)
}

/// A prompt as it's pasted into a session's input box, for the Return that follows to send it.
/// While the text ends in an `@` word, Claude Code and Codex both show a list to pick from
/// (files; Codex its plugins too), and Return picks from it instead of sending: the prompt
/// stays in the box unsent, its last word swapped for the pick. Claude Code's `@"<path>"` loses
/// its quotes that way, so a path with a space in it isn't attached once the prompt is sent by
/// hand. A space after the word closes the list (Claude Code leaves the space out of the
/// prompt), so a prompt that ends in one, as one with an image last does, gets a space.
pub(crate) fn boxed(text: &str) -> Cow<'_, str> {
    let t = text.trim_end();
    if ends_in_mention(t) {
        Cow::Owned(format!("{t} "))
    } else {
        Cow::Borrowed(text)
    }
}

/// Whether the text ends in an `@` word: `@"<path>"`, which may have spaces in it, or a word
/// that starts with `@`. An `@` inside a word (an email address) isn't one.
fn ends_in_mention(text: &str) -> bool {
    let starts_word = |i: usize| text[..i].chars().next_back().map_or(true, char::is_whitespace);
    if let Some(body) = text.strip_suffix('"') {
        if body.rfind("@\"").is_some_and(|i| starts_word(i) && !body[i + 2..].contains('"')) {
            return true;
        }
    }
    text.rsplit(char::is_whitespace).next().is_some_and(|word| word.starts_with('@'))
}

pub(crate) fn quoted(title: &str) -> String {
    format!("“{}”", title.trim())
}

/// Puts a prompt on the clipboard, for a way in that leaves it to someone to paste.
pub(crate) fn copy(text: &str) -> Result<()> {
    crate::os::system::copy_clipboard(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Harness, Session, Status, Surface};
    use serde_json::json;
    use std::time::Instant;

    /// What types into a session's box waits for what's typing there already (a send behind a
    /// Remove), and what types into another session's doesn't.
    #[test]
    fn one_thing_at_a_time_types_into_a_box() {
        let (said, heard) = std::sync::mpsc::channel();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let first = std::thread::spawn({
            let said = said.clone();
            move || {
                at_the_box("claude:claude:box-a", || {
                    said.send("removing").unwrap();
                    wait.recv().unwrap();
                    said.send("removed").unwrap();
                })
            }
        });
        assert_eq!(heard.recv().unwrap(), "removing");
        at_the_box("claude:claude:box-b", || said.send("another session's send").unwrap());
        let second = std::thread::spawn({
            let said = said.clone();
            move || at_the_box("claude:claude:box-a", || said.send("this session's send").unwrap())
        });
        go.send(()).unwrap();
        first.join().unwrap();
        second.join().unwrap();
        drop(said);
        assert_eq!(heard.iter().collect::<Vec<_>>(), ["another session's send", "removed", "this session's send"]);
    }

    /// A send that waited for a session's box (behind a Remove) goes by the session as it is once
    /// it has it: one that began waiting on you meanwhile isn't typed into, as what's typed would
    /// answer its prompt.
    #[test]
    fn a_send_that_waited_for_the_box_reads_the_session_again() {
        let cfg: Config = serde_json::from_value(json!({ "accounts": [{ "name": "claude", "harness": "claude", "home": "/h" }] })).unwrap();
        let working = session(Harness::Claude, Surface::Cli, Status::Working, true, Some(7));
        let asks = std::sync::atomic::AtomicBool::new(false);
        let (holding, held) = std::sync::mpsc::channel();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let err = std::thread::scope(|scope| {
            let (key, turns) = (&working.key, &asks);
            scope.spawn(move || {
                at_the_box(key, || {
                    holding.send(()).unwrap();
                    wait.recv().unwrap();
                    turns.store(true, std::sync::atomic::Ordering::SeqCst);
                })
            });
            held.recv().unwrap();
            go.send(()).unwrap();
            let now = || Session { status: if asks.load(std::sync::atomic::Ordering::SeqCst) { Status::Needs } else { Status::Working }, ..working.clone() };
            send_allowed(None, || board_with(now()), &cfg, &working.key, "And the docs", Sender::You, false).unwrap_err()
        });
        assert_eq!(err.to_string(), "“Fix the build” is waiting on you; open it to answer.");
    }

    #[test]
    fn provider_flags_stop_automated_delivery_before_any_route() {
        let mut cfg = Config::default();
        let mut s = crate::fixtures::session("claude:claude:flagged");
        s.flagged = true;
        s.hosted = true;
        let b = Board { lanes: vec![crate::fixtures::lane("/work", vec![s.clone()])], ..Board::default() };
        for sender in [Sender::Codealong, Sender::Agent(None), Sender::Agent(Some("codex:codex:helper".into()))] {
            assert!(send(&b, &cfg, &s.key, "PR checks failed", sender.clone(), false).unwrap_err().to_string().contains("flagged"));
            assert!(ensure_not_flagged(&cfg, &s, &sender).is_err());
        }
        for sender in [Sender::You, Sender::Elsewhere] {
            assert!(ensure_not_flagged(&cfg, &s, &sender).is_ok());
        }
        // The explicit review action gets past the flag, then reaches the normal account
        // check; no real route is run. Its author and routes stay Codealong's.
        assert!(send_allowed(None, || &b, &cfg, &s.key, "Review findings", Sender::Codealong, false).unwrap_err().to_string().contains("no account named"));
        let message = Message::new(&b, &cfg, "Review findings", &Sender::Codealong, false);
        assert!(message.text.starts_with(&header(crate::glance::About::Other)));
        assert_eq!(message.byline.as_ref().map(|b| b.name.as_str()), Some("Codealong"));
        cfg.sessions.block_flagged_sessions = false;
        assert!(ensure_not_flagged(&cfg, &s, &Sender::Codealong).is_ok());
        s.flagged = false;
        assert!(ensure_not_flagged(&Config::default(), &s, &Sender::Codealong).is_ok());
    }

    #[test]
    fn a_pasted_prompt_never_ends_in_a_mention() {
        let image = "@\"/Users/me/Library/Application Support/Codealong/images/0123456789abcdef.png\"";
        // An image last, as the reply box writes one: Return would pick it from the list.
        assert_eq!(boxed(&format!("How do we fix these? \n{image}")), format!("How do we fix these? \n{image} "));
        assert_eq!(boxed(&format!("{image}\n")), format!("{image} "));
        assert_eq!(boxed("look at @src"), "look at @src ");
        assert_eq!(boxed("@"), "@ ");
        assert_eq!(boxed("see @\"a.png\""), "see @\"a.png\" ");
        // Text after it, or an @ that starts no word, opens no list: the prompt goes as it is.
        for sent in [format!("{image} Is there a bug there?"), format!("See {image}."), "mail gordon@example".to_string(), "he said \"no @ here\"".to_string(), "x@\"y z\"".to_string(), "plain\n".to_string(), String::new()] {
            assert_eq!(boxed(&sent), sent);
        }
    }

    fn session(harness: Harness, surface: Surface, status: Status, live: bool, pid: Option<u32>) -> Session {
        Session { harness, surface, status, live, pid, title: "Fix the build".into(), cwd: "/tmp".into(), ..Session::new(Harness::Claude, "claude", "abc") }
    }

    /// A session that isn't running, on an account turned off, isn't sent anything: OpenCode's
    /// service would take it and start a turn, as a resume would. One that runs still takes it.
    #[test]
    fn a_session_that_isnt_running_on_an_account_turned_off_isnt_sent_to() {
        let off: AccountCfg = serde_json::from_value(json!({ "name": "opencode", "harness": "opencode", "home": "/nowhere/opencode", "disabled": true })).unwrap();
        let cfg = Config { accounts: vec![off], ..Config::default() };
        let idle = Session { key: "opencode:opencode:ses_1".into(), account: "opencode".into(), ..session(Harness::Opencode, Surface::Cli, Status::Idle, false, None) };
        let board = Board { lanes: vec![crate::fixtures::lane("/tmp", vec![idle.clone()])], ..Board::default() };
        let e = deliver(None, &board, &cfg, &idle.key, "Go on", &Sender::You, false).unwrap_err().to_string();
        assert_eq!(e, "opencode is turned off in Settings › Accounts.");
        let working = Session { status: Status::Working, ..idle };
        let board = Board { lanes: vec![crate::fixtures::lane("/tmp", vec![working.clone()])], ..Board::default() };
        let e = deliver(None, &board, &cfg, &working.key, "Go on", &Sender::You, false).unwrap_err().to_string();
        assert!(!e.contains("turned off"), "{e}");
    }

    /// A command of yours led by `!` isn't handed to a session Codealong runs itself, whose
    /// adapter would give its agent the words; nor to one whose harness has no way to run it in
    /// its own shell from here, a Cursor terminal's box among them.
    #[test]
    fn a_command_for_its_shell_isnt_handed_to_an_agent_as_words() {
        let account: AccountCfg = serde_json::from_value(json!({ "name": "claude", "harness": "claude", "home": "/nowhere/claude" })).unwrap();
        let cursor: AccountCfg = serde_json::from_value(json!({ "name": "cursor", "harness": "cursor", "home": "/nowhere/cursor" })).unwrap();
        let cfg = Config { accounts: vec![account, cursor], ..Config::default() };
        let hosted = Session { key: "claude:claude:abc".into(), hosted: true, ..session(Harness::Claude, Surface::Cli, Status::Idle, true, None) };
        let board = Board { lanes: vec![crate::fixtures::lane("/tmp", vec![hosted.clone()])], ..Board::default() };
        let e = deliver(None, &board, &cfg, &hosted.key, "! npm test", &Sender::You, false).unwrap_err().to_string();
        assert_eq!(e, "Codealong runs “Fix the build” itself, with no shell of its own to run a command that starts with ! in, so nothing was sent.");
        let typed = Session { key: "cursor:cursor:c1".into(), account: "cursor".into(), ..session(Harness::Cursor, Surface::Cli, Status::Idle, true, Some(42)) };
        let board = Board { lanes: vec![crate::fixtures::lane("/tmp", vec![typed.clone()])], ..Board::default() };
        let e = deliver(None, &board, &cfg, &typed.key, "! npm test", &Sender::You, false).unwrap_err().to_string();
        assert!(e.starts_with("Codealong can't hand “Fix the build” a command that starts with ! to run in its own shell"), "{e}");
    }

    /// A stand-in for one of a harness's own ways in.
    #[derive(Debug)]
    struct Stand(Way);

    impl Own for Stand {
        fn way(&self) -> Way {
            self.0.clone()
        }

        fn takes_agents(&self) -> bool {
            false
        }

        fn deliver(&self, d: &Delivery) -> Result<Sent> {
            Ok(sent(format!("Stood in for {}.", d.title())))
        }
    }

    /// A way in that may have put it in the session already is the last one tried, and the send
    /// counts as sent, unsure, saying what it said; any other failure goes on to the next way.
    #[test]
    fn a_way_in_that_may_have_put_it_in_counts_as_sent() {
        let routes: Vec<Route> = vec![Route::Type { pid: 42 }, Stand(Way::Message).into()];
        let mut tried = 0;
        let went = through(&routes, "Fix the build", |_, _, _| {
            tried += 1;
            Err(MayHaveArrived("Look there before sending it again.".into()).into())
        });
        assert_eq!(went.unwrap(), Sent { message: "Look there before sending it again.".into(), opened: false, fell_back: false, uncertain: true, queued: None, to_bot: false });
        assert_eq!(tried, 1);
        let mut tried = 0;
        let went = through(&routes, "Fix the build", |_, _, _| {
            tried += 1;
            Err(anyhow!("Ghostty said no."))
        });
        assert_eq!(went.unwrap_err().to_string(), "Ghostty said no.");
        assert_eq!(tried, 2);
    }

    /// The same when its app's way is the only one, as a resume there with a prompt sends it.
    #[test]
    fn a_prompt_its_app_may_have_taken_counts_as_sent() {
        #[derive(Debug)]
        struct Unheard;
        impl Own for Unheard {
            fn way(&self) -> Way {
                Way::CodexApp
            }
            fn takes_agents(&self) -> bool {
                false
            }
            fn deliver(&self, _: &Delivery) -> Result<Sent> {
                Err(MayHaveArrived("Look there before sending it again.".into()).into())
            }
        }
        let account: AccountCfg = serde_json::from_value(json!({ "name": "codex", "harness": "codex", "home": "/nowhere/codex" })).unwrap();
        let s = session(Harness::Codex, Surface::Cli, Status::Idle, false, None);
        let sent = deliver_yours(&Unheard, &s, &account, "Go on").unwrap();
        assert_eq!((sent.message.as_str(), sent.uncertain), ("Look there before sending it again.", true));
        assert_eq!(deliver_yours(&Stand(Way::CodexApp), &s, &account, "Go on").unwrap().uncertain, false);
    }

    #[test]
    fn says_the_first_way_in_that_applies() {
        let in_ghostty = |pid: u32| (pid == 42).then_some("Ghostty");
        let first = |routes: &[Route]| routes.iter().find_map(|r| way_of(r, &in_ghostty, "iTerm2"));
        let message: Route = Stand(Way::Message).into();
        assert_eq!(first(&[Route::Type { pid: 42 }, message.clone()]), Some(Way::Typed { app: "Ghostty".into() }));
        // A session in no terminal Codealong can type into goes by its next way in.
        assert_eq!(first(&[Route::Type { pid: 7 }, message.clone()]), Some(Way::Message));
        assert_eq!(first(&[Route::Type { pid: 7 }]), None);
        assert_eq!(first(&[Stand(Way::Background).into(), message]), Some(Way::Background));
        assert_eq!(first(&[Route::Resume]), Some(Way::Resume { app: "iTerm2".into() }));
        assert_eq!(first(&[Stand(Way::CodexApp).into()]), Some(Way::CodexApp));
    }

    /// What Codealong sends with nobody there reaches a session it runs itself, or one with a way
    /// in that isn't a paste into its app; not one with no way in at all.
    #[test]
    fn a_message_sent_unattended_needs_a_way_in_that_isnt_a_paste() {
        assert!(reaches_unattended(true, None), "one Codealong runs itself");
        assert!(!reaches_unattended(false, None), "no way in");
        assert!(reaches_unattended(false, Some(&Way::Typed { app: "Ghostty".into() })));
        assert!(reaches_unattended(false, Some(&Way::Resume { app: "iTerm2".into() })));
        for pasted in [Way::ClaudeApp, Way::Antigravity, Way::Cursor] {
            assert!(!reaches_unattended(false, Some(&pasted)), "{pasted:?}");
        }
    }

    #[test]
    fn a_way_in_reads_as_the_box_takes_it() {
        assert_eq!(serde_json::to_value(Way::Typed { app: "Ghostty".into() }).unwrap(), json!({ "kind": "typed", "app": "Ghostty" }));
        assert_eq!(serde_json::to_value(Way::ClaudeApp).unwrap(), json!({ "kind": "claude-app" }));
        assert_eq!(serde_json::to_value(Way::CodexApp).unwrap(), json!({ "kind": "codex-app" }));
    }

    /// A run goes into a session that holds only another session's message for your OK by its
    /// socket for other sessions' messages, never typed, and as a message it won't hold too, so
    /// the dialog stays up with that message held (2.1.337 in tmux, 2026-12-05). Nothing else
    /// sent there does, nor a run to one at a real prompt, with a turn going on under the dialog,
    /// or in a mode where it may hold the run's message too.
    #[test]
    fn a_run_goes_past_a_message_held_for_your_ok_by_the_socket_alone() {
        use std::io::{BufRead, BufReader};
        let home = crate::fixtures::scratch("held-run");
        let socket = home.join("m.sock");
        std::fs::create_dir_all(home.join("sessions")).unwrap();
        std::fs::create_dir_all(home.join("projects/-tmp")).unwrap();
        // No process has this pid, so no terminal of one is ever typed into.
        let registry = json!({ "pid": 3_999_999, "sessionId": "abc", "cwd": "/tmp", "status": "waiting", "waitingFor": "permission prompt", "kind": "interactive", "peerProtocol": 1, "messagingSocketPath": socket.to_string_lossy() });
        std::fs::write(home.join("sessions/3999999.json"), registry.to_string()).unwrap();
        let in_mode = |mode: &str| std::fs::write(home.join("projects/-tmp/abc.jsonl"), format!("{}\n", json!({ "type": "user", "permissionMode": mode, "sessionId": "abc", "message": { "role": "user", "content": "Fix the build" } }))).unwrap();
        let account: AccountCfg = serde_json::from_value(json!({ "name": "claude", "harness": "claude", "home": home.to_string_lossy() })).unwrap();
        let cfg = Config { accounts: vec![account], ..Config::default() };
        let listener = crate::os::sock::UnixListener::bind(&socket).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for conn in listener.incoming().take(2) {
                let mut line = String::new();
                BufReader::new(conn.unwrap()).read_line(&mut line).unwrap();
                tx.send(serde_json::from_str::<serde_json::Value>(line.trim()).unwrap()["message"]["content"].as_str().unwrap_or_default().to_string()).unwrap();
            }
        });
        let heard = || rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        let say_as = |s: &Session, text: &str, sender: Sender, held: Held| deliver_with(None, &board_with(s.clone()), &cfg, &s.key, text, &sender, false, held, &|| Ok(()));
        let say = |s: &Session, text: &str, held: Held| say_as(s, text, Sender::You, held);
        let send = |s: &Session, held: Held| say(s, "Look at the open PRs", held);
        let waits = |s: &Session, text: &str| say(s, text, Held::GoesPast).unwrap_err().is::<WaitsOnItsUser>() && !crate::schedules::takes_past_a_held_message(&cfg, s, text);
        let held = Session { excerpt: Some(format!("{}“Review 12”", crate::model::HELD_MESSAGE)), turn_ended: Some(1), ..session(Harness::Claude, Surface::Cli, Status::Needs, true, Some(3_999_999)) };

        // In Bypass, claiming its class, which it doesn't hold.
        in_mode("bypassPermissions");
        assert!(crate::schedules::takes_past_a_held_message(&cfg, &held, "Look at the open PRs"));
        assert_eq!(send(&held, Held::GoesPast).unwrap().message, "Sent to “Fix the build”.");
        let content = heard();
        assert!(content.starts_with("<cross-session-message from-name=\"Codealong\" from-mode=\"bypass\">\n") && content.contains("Look at the open PRs"), "{content}");
        // Anything else sent waits for your answer, as at any prompt.
        assert!(send(&held, Held::Waits).unwrap_err().is::<WaitsOnItsUser>());
        // So does a run to one that waits on more: a call to allow, or a turn under the dialog; and
        // a command of yours for its shell, which only typing runs there.
        assert!(waits(&Session { excerpt: Some("Bash · `make`".into()), ..held.clone() }, "Look"));
        assert!(waits(&Session { turn_ended: None, ..held.clone() }, "Look"));
        assert!(waits(&held, "! make test"));
        // A check's run (`--snapshot --schedule-run`, which an agent may have asked for) claims no
        // class, so Bypass would hold it too: it isn't sent, nor kept to go later as yours.
        assert!(say_as(&held, "From a check", Sender::Elsewhere, Held::GoesPast).unwrap_err().is::<WaitsOnItsUser>());
        // In Manual, claiming nothing, which it takes unheld too.
        in_mode("default");
        assert!(send(&held, Held::GoesPast).is_ok());
        let content = heard();
        assert!(content.starts_with("<cross-session-message from-name=\"Codealong\">\n") && content.contains("Look at the open PRs"), "{content}");
        // In Plan, entered from Bypass, it would hold the run's message too.
        in_mode("plan");
        assert!(waits(&held, "Look"));
    }

    #[test]
    fn never_types_into_a_session_waiting_on_you() {
        let s = session(Harness::Claude, Surface::Cli, Status::Needs, true, Some(42));
        let err = ensure_not_waiting(&s, &Sender::You).unwrap_err();
        assert!(err.to_string().contains("waiting on you"), "{err}");
        // One whose reply asks you something takes the answer like any prompt.
        let asks = Session { asks: true, ..s.clone() };
        assert!(ensure_not_waiting(&asks, &Sender::You).is_ok());
        // So does one whose turn ended on a command in the background that waits on a sign-in.
        let stuck = Session { background: Some("acme login --device".into()), stalled_since: Some(1), ..s.clone() };
        assert!(ensure_not_waiting(&stuck, &Sender::You).is_ok());
        assert!(ensure_not_waiting(&stuck, &Sender::Agent(None)).is_ok());
        // And one stuck mid-turn on a command: Claude Code queues what's typed until its step ends.
        let stuck = Session { stalled_since: Some(1), ..s };
        assert!(ensure_not_waiting(&stuck, &Sender::You).is_ok());
        assert!(ensure_not_waiting(&stuck, &Sender::Agent(None)).is_ok());
    }

    /// What the store says about starts, with no schedule keeping a session going.
    fn starts_in(origins: &crate::origins::Store) -> Starts<'_> {
        Starts { origins, runs: crate::schedules::Runs::default().into() }
    }

    /// A bot's session that took over from the one that started a helper is listed as the helper's
    /// session, and goes as that one would: its message to the helper, stopped, resumes it as along
    /// their start, with only resuming for those on, and claims the helper's class, as the helper's
    /// report claims its. Without the bot's runs to say so, no start links them.
    #[test]
    fn a_bots_session_now_goes_as_the_earlier_one_that_started_its_helper() {
        use crate::model::OriginHow;
        use crate::origins::{Entry, Store};
        let (before, now, helper_key) = ("claude:claude:devops-before", "claude:claude2:devops-now", "claude:claude2:chunk-fix");
        let mut origins = Store::default();
        origins.sessions.insert(helper_key.into(), Entry { from: before.into(), how: OriginHow::Started, at: 1, helper: true, report: true, known: true });
        let track = crate::schedules::Track { thread: Some(now.into()), was: vec![crate::schedules::PastSession { key: before.into(), n: 1, ..Default::default() }], ..Default::default() };
        let starts = Starts { origins: &origins, runs: crate::schedules::Runs { of: [("b-1".to_string(), track)].into(), ..Default::default() }.into() };
        let helper = Session {
            title: "Chunk fix".into(),
            live: false,
            status: Status::Stopped,
            helper: Some(crate::model::Helper { parent: Some(now.into()), report: true, ..Default::default() }),
            ..Session::new(Harness::Claude, "claude2", "chunk-fix")
        };
        let sessions = vec![Session { archived: true, ..Session::new(Harness::Claude, "claude", "devops-before") }, Session::new(Harness::Claude, "claude2", "devops-now"), helper.clone()];
        let board = Board { lanes: vec![crate::fixtures::lane("/w", sessions)], ..Board::default() };
        let mut cfg = Config::default();
        cfg.sessions.resume_for_any_session = false;
        let from = |k: &str| Sender::Agent(Some(k.into()));
        let sender = from(now);
        let msg = Message::new(&board, &cfg, "Push it and open the PR.", &sender, false);
        let woken = |starts: &Starts| wakes(&cfg, starts, |k| board.session(k).is_some(), &msg, &helper, &[Route::Resume], || false, || Some(Place::Background)).map_err(|e| e.to_string());
        assert_eq!(woken(&starts), Ok(Some((Place::Background, Link::YoursStarted))));
        assert!(to_its_helper(&board, &starts, &sender, helper_key));
        assert!(from_its_helper(&board, &cfg, &starts, &from(helper_key), now));
        // Another session doesn't stand for the one that started it.
        assert!(!to_its_helper(&board, &starts, &from("claude:claude2:other"), helper_key));
        let unlinked = starts_in(&origins);
        let held = woken(&unlinked).unwrap_err();
        assert!(held.contains("turned off resuming a session for another session's message"), "{held}");
        assert!(!to_its_helper(&board, &unlinked, &sender, helper_key));
    }

    /// A helper's message to the session that started it claims that session's class, as yours
    /// does, so a session that skips prompts doesn't hold it; any other agent's claims only its own.
    #[test]
    fn a_helpers_message_to_its_own_session_isnt_held() {
        use crate::model::OriginHow;
        use crate::origins::{Entry, Store};
        let entry = |helper: bool, known: bool| Entry { from: "claude:claude:boss".into(), how: OriginHow::Started, at: 1, helper, report: false, known };
        let mut origins = Store::default();
        origins.sessions.insert("codex:codex:rev".into(), entry(true, true));
        // Matched to its start afterwards: it may be another session started about then.
        origins.sessions.insert("codex:codex:matched".into(), entry(true, false));
        // Started by it, not as a helper.
        origins.sessions.insert("codex:codex:started".into(), entry(false, true));
        // Each is a helper on the board, as the engine marks them (`with_origins`), the review too.
        let of = |key: &str, parent: Option<&str>| Session { key: key.into(), helper: parent.map(|p| crate::model::Helper { parent: Some(p.into()), ..Default::default() }), ..Session::new(Harness::Codex, "codex", key) };
        let helpers = ["codex:codex:rev", "codex:codex:matched", "codex:codex:started", "codex:codex:review"].map(|k| of(k, Some("claude:claude:boss")));
        let board = Board { lanes: vec![crate::fixtures::lane("/r", [vec![of("claude:claude:boss", None)], helpers.to_vec()].concat())], ..Board::default() };
        let (cfg, from) = (Config::default(), |k: &str| Sender::Agent(Some(k.into())));
        let linked = Sender::LinkedHelper { from: "@mini:codex:c:h".into(), parent: "claude:claude:boss".into(), fyi: false };
        assert!(from_its_helper(&board, &cfg, &starts_in(&origins), &linked, "claude:claude:boss"));
        assert!(!from_its_helper(&board, &cfg, &starts_in(&origins), &linked, "codex:codex:other"));
        assert!(!from_its_helper(&board, &cfg, &starts_in(&origins), &from("@mini:codex:c:h"), "claude:claude:boss"));
        assert!(linked.agent());
        assert!(format_for_question(&board, "Done", &linked).contains("session send @mini:codex:c:h"));
        assert!(from_its_helper(&board, &cfg, &starts_in(&origins), &from("codex:codex:rev"), "claude:claude:boss"));
        // To any other session, or from any other agent, among them a review no round of a PR
        // asked (autoreview.rs `reviews_for` has the ones that are): as before.
        assert!(!from_its_helper(&board, &cfg, &starts_in(&origins), &from("codex:codex:rev"), "codex:codex:other"));
        assert!(!from_its_helper(&board, &cfg, &starts_in(&origins), &from("codex:codex:matched"), "claude:claude:boss"));
        assert!(!from_its_helper(&board, &cfg, &starts_in(&origins), &from("codex:codex:started"), "claude:claude:boss"));
        assert!(!from_its_helper(&board, &cfg, &starts_in(&origins), &from("codex:codex:review"), "claude:claude:boss"));
        assert!(!from_its_helper(&board, &cfg, &starts_in(&origins), &Sender::Agent(None), "claude:claude:boss"));
        assert!(!from_its_helper(&board, &cfg, &starts_in(&origins), &Sender::Elsewhere, "claude:claude:boss"));
        // Made your own, it's a helper no more, whatever its start said.
        let owned = Board { lanes: vec![crate::fixtures::lane("/r", vec![of("claude:claude:boss", None), of("codex:codex:rev", None)])], ..Board::default() };
        assert!(!from_its_helper(&owned, &cfg, &starts_in(&origins), &from("codex:codex:rev"), "claude:claude:boss"));
    }

    /// A session's message to a helper it started claims the helper's class too, as yours does,
    /// so a helper that skips prompts doesn't hold follow-ups from its parent.
    #[test]
    fn a_sessions_message_to_its_own_helper_isnt_held() {
        use crate::model::OriginHow;
        use crate::origins::{Entry, Store};
        let entry = |helper: bool, known: bool| Entry { from: "antigravity:antigravity:boss".into(), how: OriginHow::Started, at: 1, helper, report: false, known };
        let mut origins = Store::default();
        origins.sessions.insert("claude:claude2:rev".into(), entry(true, true));
        // Matched to its start afterwards: it may be another session started about then.
        origins.sessions.insert("claude:claude2:matched".into(), entry(true, false));
        // Started by it, not as a helper.
        origins.sessions.insert("claude:claude2:started".into(), entry(false, true));
        let of = |key: &str, parent: Option<&str>| Session { key: key.into(), helper: parent.map(|p| crate::model::Helper { parent: Some(p.into()), ..Default::default() }), ..Session::new(Harness::Claude, "claude2", key) };
        let helpers = ["claude:claude2:rev", "claude:claude2:matched", "claude:claude2:started"].map(|k| of(k, Some("antigravity:antigravity:boss")));
        let board = Board { lanes: vec![crate::fixtures::lane("/r", [vec![of("antigravity:antigravity:boss", None)], helpers.to_vec()].concat())], ..Board::default() };
        let from = |k: &str| Sender::Agent(Some(k.into()));
        assert!(to_its_helper(&board, &starts_in(&origins), &from("antigravity:antigravity:boss"), "claude:claude2:rev"));
        // From another session, or to a matched / non-helper session: still held.
        assert!(!to_its_helper(&board, &starts_in(&origins), &from("antigravity:antigravity:other"), "claude:claude2:rev"));
        assert!(!to_its_helper(&board, &starts_in(&origins), &from("antigravity:antigravity:boss"), "claude:claude2:matched"));
        assert!(!to_its_helper(&board, &starts_in(&origins), &from("antigravity:antigravity:boss"), "claude:claude2:started"));
        assert!(!to_its_helper(&board, &starts_in(&origins), &Sender::Agent(None), "claude:claude2:rev"));
        assert!(!to_its_helper(&board, &starts_in(&origins), &Sender::Elsewhere, "claude:claude2:rev"));
        // Made your own, it's a helper no more, whatever its start said.
        let owned = Board { lanes: vec![crate::fixtures::lane("/r", vec![of("antigravity:antigravity:boss", None), of("claude:claude2:rev", None)])], ..Board::default() };
        assert!(!to_its_helper(&owned, &starts_in(&origins), &from("antigravity:antigravity:boss"), "claude:claude2:rev"));
        // Once you're talking to the helper yourself (`Helper::yours`), its parent's messages are held again.
        let mut talking = of("claude:claude2:rev", Some("antigravity:antigravity:boss"));
        talking.helper.as_mut().unwrap().yours = true;
        let taken = Board { lanes: vec![crate::fixtures::lane("/r", vec![of("antigravity:antigravity:boss", None), talking])], ..Board::default() };
        assert!(!to_its_helper(&taken, &starts_in(&origins), &from("antigravity:antigravity:boss"), "claude:claude2:rev"));

        // When the parent moves to another account/harness, auto-trust follows it in both directions,
        // while the moved-away original and any kept fork copy do not hold it.
        origins.sessions.insert("claude:claude:boss2".into(), Entry { from: "antigravity:antigravity:boss".into(), how: OriginHow::Fork, at: 2, helper: false, report: false, known: true });
        origins.sessions.insert("codex:codex:kept".into(), Entry { from: "antigravity:antigravity:boss".into(), how: OriginHow::Fork, at: 3, helper: false, report: false, known: true });
        origins.kept.insert("codex:codex:kept".into());
        let moved_board = Board {
            lanes: vec![crate::fixtures::lane(
                "/r",
                vec![
                    Session { archived: true, ..of("antigravity:antigravity:boss", None) },
                    of("claude:claude:boss2", None),
                    of("codex:codex:kept", None),
                    of("claude:claude2:rev", Some("claude:claude:boss2")),
                ],
            )],
            ..Board::default()
        };
        let cfg = Config::default();
        assert!(to_its_helper(&moved_board, &starts_in(&origins), &from("claude:claude:boss2"), "claude:claude2:rev"));
        assert!(from_its_helper(&moved_board, &cfg, &starts_in(&origins), &from("claude:claude2:rev"), "claude:claude:boss2"));
        assert!(!to_its_helper(&moved_board, &starts_in(&origins), &from("antigravity:antigravity:boss"), "claude:claude2:rev"));
        assert!(!to_its_helper(&moved_board, &starts_in(&origins), &from("codex:codex:kept"), "claude:claude2:rev"));
        assert!(!from_its_helper(&moved_board, &cfg, &starts_in(&origins), &from("claude:claude2:rev"), "codex:codex:kept"));

        // A session your user explicitly put under a bot (`bots::Item::attached`) is trusted in
        // both directions with that bot's current session, even with no `origins` entry.
        let attached_board = Board {
            lanes: vec![crate::fixtures::lane(
                "/r",
                vec![of("claude:claude:bot1", None), of("codex:codex:existing", Some("claude:claude:bot1"))],
            )],
            bots: vec![crate::bots::Item {
                bot: crate::bots::Bot { id: "b-1".into(), ..Default::default() },
                session: Some("claude:claude:bot1".into()),
                attached: vec!["codex:codex:existing".into()],
                ..Default::default()
            }],
            ..Board::default()
        };
        let empty = Store::default();
        assert!(from_its_helper(&attached_board, &cfg, &starts_in(&empty), &from("codex:codex:existing"), "claude:claude:bot1"));
        assert!(to_its_helper(&attached_board, &starts_in(&empty), &from("claude:claude:bot1"), "codex:codex:existing"));
        assert!(!from_its_helper(&attached_board, &cfg, &starts_in(&empty), &from("codex:codex:existing"), "claude:claude:other"));
    }

    /// One of a harness's own ways in is sent by the harness, with whose the message is and
    /// what its sender may claim: only you, here, are taken to skip permission prompts.
    #[test]
    fn a_way_in_of_a_harnesss_own_is_told_whose_the_message_is() {
        let account: AccountCfg = serde_json::from_value(json!({ "name": "claude", "harness": "claude", "home": "/h" })).unwrap();
        let cfg = Config::default();
        let s = session(Harness::Claude, Surface::App, Status::Unread, true, Some(42));
        let board = Board::default();
        static AGENT: Sender = Sender::Agent(None);
        let told = |sender: &'static Sender| {
            let msg = Message::new(&board, &cfg, "hi", sender, false);
            let d = msg.delivery(&s, &account, Some("no tab"));
            (d.agent.map(String::from), d.bypasses, d.from_agent(), d.untyped.map(String::from))
        };
        assert_eq!(told(&Sender::You), (None, true, false, Some("no tab".into())));
        assert_eq!(told(&Sender::Elsewhere), (None, false, false, Some("no tab".into())));
        assert_eq!(told(&AGENT), (Some("codealong".into()), false, true, Some("no tab".into())));
        let msg = Message::new(&board, &cfg, "hi", &Sender::You, false);
        let Tried::Sent(went) = attempt(None, &Stand(Way::Message).into(), &board, &s, &account, &cfg, &msg, None, false).unwrap() else { panic!("it passed") };
        assert_eq!(went.message, "Stood in for “Fix the build”.");
    }

    /// What a session's side conversation tells it says so first, goes under its name, claims
    /// what you would (the copy runs in the session's own mode, asked to send it), and is
    /// otherwise an agent's: shown as the side conversation's, never run in the session's shell,
    /// never answering a prompt, never resuming the session, stopped by a provider's flag.
    #[test]
    fn a_side_conversations_message_says_so_and_claims_what_you_would() {
        let account: AccountCfg = serde_json::from_value(json!({ "name": "claude", "harness": "claude", "home": "/h" })).unwrap();
        let (cfg, board) = (Config::default(), Board::default());
        let s = session(Harness::Claude, Surface::Cli, Status::Unread, true, Some(42));
        let side = Sender::Side(Some("1790199940000-1".into()));
        let msg = Message::new(&board, &cfg, " ! Go with option 2. ", &side, false);
        assert_eq!(msg.text, format!("{FROM_ITS_SIDE} (side 1790199940000-1){SIDE_SAYS}\n\n! Go with option 2."));
        let d = msg.delivery(&s, &account, None);
        assert_eq!((d.agent, d.bypasses, d.from_agent()), (Some(SIDE_NAME), true, true));
        assert_eq!((from_an_agent(&msg.text), without_byline(&msg.text), sender_of(&msg.text), sender_side_of(&msg.text)), (Some("! Go with option 2."), "! Go with option 2.", Some(SIDE_NAME), Some("1790199940000-1")));
        assert_eq!(sender_key_of(&msg.text), None);
        assert_eq!(past_sender_lines(&msg.text), "! Go with option 2.");
        // Without a side id (messages from before, or held without one), the byline has none.
        let bare = Sender::Side(None);
        let plain = Message::new(&board, &cfg, "Go with option 2.", &bare, false);
        assert_eq!(plain.text, format!("{FROM_ITS_SIDE}{SIDE_SAYS}\n\nGo with option 2."));
        assert_eq!((sender_of(&plain.text), sender_side_of(&plain.text)), (Some(SIDE_NAME), None));
        // A message led by `!` that an agent wrote is words, never a command in its shell.
        assert!(msg.from_agent());
        let asking = Session { status: Status::Needs, ..s.clone() };
        assert_eq!(ensure_not_waiting(&asking, &side).unwrap_err().to_string(), format!("{} is waiting on its user to answer a prompt, so nothing was sent. Try again once they have.", quoted(&s.title)));
        assert!(ensure_may_resume(&side, &s.title).unwrap_err().to_string().contains(NOT_STARTED_AGAIN));
        let flagged = Session { flagged: true, ..s };
        assert!(ensure_not_flagged(&cfg, &flagged, &side).is_err());
    }

    /// What Codealong sends by itself says so first, goes under its name, claims what you would,
    /// and takes another session's way in before typing; a resume never.
    #[test]
    fn what_codealong_sends_by_itself_says_so_and_goes_as_a_message_first() {
        let account: AccountCfg = serde_json::from_value(json!({ "name": "claude", "harness": "claude", "home": "/h" })).unwrap();
        let (cfg, board) = (Config::default(), Board::default());
        let s = session(Harness::Claude, Surface::Cli, Status::Unread, true, Some(42));
        static CODEALONG: Sender = Sender::Codealong;
        let msg = Message::new(&board, &cfg, " On your PR #7: ken approved it. ", &CODEALONG, false);
        assert_eq!(msg.text, "[Codealong · not from your user; reply here]\nOn your PR #7: ken approved it.");
        let d = msg.delivery(&s, &account, None);
        assert_eq!((d.agent, d.bypasses), (Some("Codealong"), true));
        assert_eq!(from_codealong(&msg.text), Some("On your PR #7: ken approved it."));
        assert_eq!(from_codealong("On your PR #7"), None);
        // As it was worded before, both ways, too.
        for line in crate::glance::FROM_CODEALONG_ITSELF_BEFORE {
            let before = format!("{line}\n\nOn your PR #7: ken approved it.");
            assert_eq!((from_codealong(&before), without_byline(&before)), (Some("On your PR #7: ken approved it."), "On your PR #7: ken approved it."));
        }
        assert_eq!(without_byline(&msg.text), "On your PR #7: ken approved it.");
        assert_eq!(by_codealong(" Carry on. "), "[Codealong · not from your user; reply here]\nCarry on.");

        #[derive(Debug)]
        struct Socket;
        impl Own for Socket {
            fn way(&self) -> Way {
                Way::Message
            }
            fn takes_agents(&self) -> bool {
                true
            }
            fn deliver(&self, d: &Delivery) -> Result<Sent> {
                Ok(sent(format!("Messaged {}.", d.title())))
            }
        }
        #[derive(Debug)]
        struct Job;
        impl Own for Job {
            fn way(&self) -> Way {
                Way::Background
            }
            fn takes_agents(&self) -> bool {
                false
            }
            fn as_typed(&self) -> bool {
                true
            }
            fn deliver(&self, d: &Delivery) -> Result<Sent> {
                Ok(sent(format!("Pasted into {}.", d.title())))
            }
        }
        // An app opened with it to send (the Claude app's way) isn't one, nor a resume.
        let routes = vec![Route::Type { pid: 42 }, Stand(Way::ClaudeApp).into(), Job.into(), Socket.into(), Route::Resume];
        let kept = codealong_routes(&s, routes).unwrap();
        let ways: Vec<String> = kept.iter().map(|r| format!("{r:?}")).collect();
        assert_eq!(ways.len(), 3, "{ways:?}");
        assert!(ways[0].contains("Socket") && ways[1].contains("Type") && ways[2].contains("Job"), "{ways:?}");
        assert!(codealong_routes(&s, vec![Route::Resume, Stand(Way::ClaudeApp).into()]).is_err());

        // What Codealong tells a session that may have stopped (`tell_waking`): sent where it
        // runs; resumed out of sight where its harness goes on by a resume; sent by a way of its
        // harness's that takes it while it doesn't run; else nothing, as for one you archived or
        // whose account you turned off.
        let account = crate::config::AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let stopped = Session { live: false, ..s.clone() };
        let way = |s: &Session, a: &crate::config::AccountCfg, routes: Vec<Route>| waking(s, a, || routes, || Some(Place::Background));
        assert_eq!(way(&s, &account, vec![]), Waking::Send);
        assert_eq!(way(&stopped, &account, vec![Route::Resume]), Waking::Resume(Place::Background));
        assert_eq!(waking(&stopped, &account, || vec![Route::Resume], || None), Waking::Nowhere, "its account can't go on out of sight");
        assert_eq!(way(&stopped, &account, vec![Socket.into()]), Waking::Send);
        assert_eq!(way(&stopped, &account, vec![Stand(Way::ClaudeApp).into()]), Waking::Nowhere, "only in its app, in front of you");
        assert_eq!(way(&Session { archived: true, ..stopped.clone() }, &account, vec![Route::Resume]), Waking::Nowhere);
        assert_eq!(way(&stopped, &crate::config::AccountCfg { disabled: true, ..account.clone() }, vec![Route::Resume]), Waking::Nowhere);
        // One Codealong ran goes on there when it's sent something, but not on an account turned off.
        let hosted = Session { hosted: true, ..stopped.clone() };
        assert_eq!(way(&hosted, &account, vec![]), Waking::Send);
        assert_eq!(way(&hosted, &crate::config::AccountCfg { disabled: true, ..account.clone() }, vec![]), Waking::Nowhere);
    }

    fn board_with(s: Session) -> Board {
        Board { lanes: vec![crate::fixtures::lane("/w", vec![s])], ..Board::default() }
    }

    /// A bot you let wake sessions (`--may-wake`) has a stopped session resumed for its message
    /// with resuming for another session's turned off, even one that skips permission prompts,
    /// whose permission class its message claims. One you haven't let is refused, saying how you
    /// would; an earlier session of the bot's goes no further than any agent's.
    #[test]
    fn a_bot_let_wake_sessions_has_a_stopped_one_resumed_for_its_message() {
        let notes = Session { title: "Release notes".into(), live: false, status: Status::Stopped, ..Session::new(Harness::Claude, "claude2", "notes") };
        let (now, before) = ("antigravity:agy:watch-now", "antigravity:agy:watch-before");
        let with_bot = |send: bool, wake: bool| Board {
            bots: vec![crate::bots::Item {
                bot: crate::bots::Bot { id: "b-1".into(), slug: "watch".into(), may: crate::bots::May { send, start: false, wake }, ..crate::bots::Bot::default() },
                session: Some(now.into()),
                kept: Some(now.into()),
                past: vec![crate::schedules::PastSession { key: before.into(), ..Default::default() }],
                ..Default::default()
            }],
            ..board_with(notes.clone())
        };
        let mut cfg = Config::default();
        cfg.sessions.resume_for_any_session = false;
        let origins = crate::origins::Store::default();
        let message = |board: &Board, from: &str, holds: bool| {
            let sender = Sender::Agent(Some(from.into()));
            let msg = Message::new(board, &cfg, "PR #12 merged.", &sender, false);
            let woken = wakes(&cfg, &starts_in(&origins), |k| board.session(k).is_some(), &msg, &notes, &[Route::Resume], || holds, || Some(Place::Background)).map_err(|e| e.to_string());
            (msg.bypasses, woken)
        };
        assert_eq!(message(&with_bot(true, true), now, true), (true, Ok(Some((Place::Background, Link::Neither)))));
        let (bypasses, refused) = message(&with_bot(true, false), now, false);
        assert!(!bypasses);
        assert!(refused.as_ref().unwrap_err().contains("`codealong bot edit watch --may-wake`"), "{refused:?}");
        let (bypasses, refused) = message(&with_bot(false, true), now, false);
        assert!(!bypasses && refused.is_err(), "it may not message sessions at all");
        let (bypasses, refused) = message(&with_bot(true, true), before, false);
        assert!(!bypasses);
        assert!(refused.as_ref().is_err_and(|e| !e.contains("--may-wake")), "{refused:?}");

        // A helper spawned by a waking bot does NOT inherit `--may-wake`: its message needs
        // approval (with `NeedsWakeApproval`) instead of auto-waking or claiming bypass class.
        let helper_key = "claude:claude:ask-you-helper";
        let mut helper_session = Session { key: helper_key.into(), title: "Ask-you helper".into(), live: true, status: Status::Working, ..Session::new(Harness::Claude, "claude", "ask-you") };
        helper_session.helper = Some(crate::model::Helper { parent: Some(now.into()), report: true, yours: false, pr: None });
        let mut board_with_helper = with_bot(true, true);
        board_with_helper.lanes[0].sessions.push(helper_session);
        let sender = Sender::Agent(Some(helper_key.into()));
        let msg = Message::new(&board_with_helper, &cfg, "Rebuild launcher.", &sender, false);
        assert!(!msg.bypasses, "helper of a waking bot must not inherit bypasses");
        let err = wakes(&cfg, &starts_in(&origins), |k| board_with_helper.session(k).is_some(), &msg, &notes, &[Route::Resume], || true, || Some(Place::Background)).unwrap_err();
        let wake = err.downcast_ref::<crate::wakeask::NeedsWakeApproval>().expect("helper wake refusal must carry NeedsWakeApproval");
        assert!(wake.escalates, "target holding messages should mark escalates");
        assert_eq!(wake.bot_slug, None, "helper is not the bot's own session");

        // An archived stopped session never yields NeedsWakeApproval even when the setting is off.
        let archived_notes = Session { archived: true, ..notes.clone() };
        let err = wakes(&cfg, &starts_in(&origins), |k| board_with_helper.session(k).is_some(), &msg, &archived_notes, &[Route::Resume], || false, || Some(Place::Background)).unwrap_err();
        assert!(err.downcast_ref::<crate::wakeask::NeedsWakeApproval>().is_none(), "archived sessions must never be held for Resume & send");
        assert!(err.to_string().contains("archived it or marked it done"));
    }

    /// A session that isn't running is resumed out of sight for any session's message, as the
    /// setting has it; with that off, only for one from a session it started or from the one that
    /// started it, as the other has it. Never where both are off, it's archived, its harness doesn't
    /// go on by a resume, or it would hold the message for its user, nor for a message from no
    /// session.
    #[test]
    fn a_session_that_isnt_running_is_resumed_for_another_sessions_message() {
        use crate::model::OriginHow;
        use crate::origins::{Entry, Store};
        let entry = |from: &str, how: OriginHow, known: bool| Entry { from: from.into(), how, at: 1, helper: false, report: false, known };
        let mut origins = Store::default();
        origins.sessions.insert("claude:claude2:child".into(), entry("claude:claude2:boss", OriginHow::Started, true));
        // Matched to its start afterwards, a fork of it, or another's.
        origins.sessions.insert("codex:codex:matched".into(), entry("claude:claude2:boss", OriginHow::Started, false));
        origins.sessions.insert("claude:claude2:copy".into(), entry("claude:claude2:boss", OriginHow::Fork, true));
        origins.sessions.insert("claude:claude2:other".into(), entry("claude:claude2:else", OriginHow::Started, true));
        origins.sessions.insert("claude:claude2:twin".into(), entry("claude:claude2:boss", OriginHow::Started, true));
        let boss = Session { key: "claude:claude2:boss".into(), title: "Cloud SQL CPU spike".into(), live: false, status: Status::Stopped, ..Session::new(Harness::Claude, "claude2", "boss") };
        let board = board_with(boss.clone());
        let cfg = Config::default();
        let senders = ["claude:claude2:child", "codex:codex:matched", "claude:claude2:copy", "claude:claude2:other"].map(|k| Sender::Agent(Some(k.into())));
        let resumes = [Route::Resume];
        let wakes_for = |cfg: &Config, sender: &Sender, s: &Session, routes: &[Route], bypasses: bool, holds: bool| {
            let mut msg = Message::new(&board, cfg, "PR #1199 is open.", sender, false);
            msg.bypasses = bypasses;
            wakes(cfg, &starts_in(&origins), |k| board.session(k).is_some(), &msg, s, routes, || holds, || Some(Place::Background)).map_err(|e| e.to_string())
        };
        let woken = |link| Ok(Some((Place::Background, link)));
        assert_eq!(wakes_for(&cfg, &senders[0], &boss, &resumes, false, false), woken(Link::StartedYours));
        // Any other session's message too, saying no start links them.
        for sender in &senders[1..] {
            assert_eq!(wakes_for(&cfg, sender, &boss, &resumes, false, false), woken(Link::Neither), "{sender:?}");
        }
        // From no session, to a running one, or to one that goes on in its app: no further than
        // any agent's message goes.
        for sender in [Sender::Agent(None), Sender::You, Sender::Codealong] {
            assert_eq!(wakes_for(&cfg, &sender, &boss, &resumes, false, false), Ok(None), "{sender:?}");
        }
        let running = Session { live: true, status: Status::Idle, ..boss.clone() };
        assert_eq!(wakes_for(&cfg, &senders[3], &running, &resumes, false, false), Ok(None));
        assert_eq!(wakes_for(&cfg, &senders[3], &boss, &[Stand(Way::ClaudeApp).into()], false, false), Ok(None));
        // Each of the rest says why not.
        let archived = Session { archived: true, ..boss.clone() };
        assert!(wakes_for(&cfg, &senders[3], &archived, &resumes, false, false).unwrap_err().contains("archived it or marked it done"));
        let held = wakes_for(&cfg, &senders[3], &boss, &resumes, false, true).unwrap_err();
        assert!(held.starts_with("“Cloud SQL CPU spike” isn't running, and it skips permission prompts (or may: Codealong can't tell) where your session doesn't"), "{held}");
        // One that skips them too is no hold.
        assert_eq!(wakes_for(&cfg, &senders[3], &boss, &resumes, true, true), woken(Link::Neither));
        let mut msg = Message::new(&board, &cfg, "hi", &senders[3], false);
        msg.bypasses = true;
        assert!(wakes(&cfg, &starts_in(&origins), |k| board.session(k).is_some(), &msg, &boss, &resumes, || false, || None).unwrap_err().to_string().contains("can't resume it out of sight"));

        // With any session's turned off, only along a start, either way.
        let mut starts = Config::default();
        starts.sessions.resume_for_any_session = false;
        assert_eq!(wakes_for(&starts, &senders[0], &boss, &resumes, false, false), woken(Link::StartedYours));
        for sender in &senders[1..] {
            assert!(wakes_for(&starts, sender, &boss, &resumes, false, false).unwrap_err().contains("turned off resuming a session for another session's message"), "{sender:?}");
        }
        let child = Session { key: "claude:claude2:child".into(), title: "Prescient follow-ups".into(), live: false, status: Status::Stopped, ..Session::new(Harness::Claude, "claude2", "child") };
        let from_boss = Sender::Agent(Some("claude:claude2:boss".into()));
        assert_eq!(wakes_for(&starts, &from_boss, &child, &resumes, false, false), woken(Link::YoursStarted));
        assert_eq!(wakes_for(&cfg, &from_boss, &child, &resumes, false, false), woken(Link::YoursStarted));
        // If boss moved to another account, the moved copy keeps the start link in both directions.
        let mut moved_origins = origins.clone();
        moved_origins.sessions.insert("claude:claude:boss2".into(), entry("claude:claude2:boss", OriginHow::Fork, true));
        let boss2 = Session { key: "claude:claude:boss2".into(), account: "claude".into(), ..boss.clone() };
        let moved_board = Board { lanes: vec![crate::fixtures::lane("/w", vec![Session { archived: true, ..boss.clone() }, boss2.clone(), child.clone()])], ..Board::default() };
        let wakes_moved = |sender: &Sender, s: &Session| {
            let msg = Message::new(&moved_board, &starts, "Update.", sender, false);
            wakes(&starts, &starts_in(&moved_origins), |k| moved_board.session(k).is_some(), &msg, s, &resumes, || false, || Some(Place::Background)).map_err(|e| e.to_string())
        };
        assert_eq!(wakes_moved(&senders[0], &boss2), woken(Link::StartedYours));
        assert_eq!(wakes_moved(&Sender::Agent(Some("claude:claude:boss2".into())), &child), woken(Link::YoursStarted));
        assert!(wakes_moved(&from_boss, &child).is_err(), "archived original no longer holds the start link");
        // Not one only matched to its start afterwards, a fork of it, one another started, nor
        // another session the same one started.
        for key in ["codex:codex:matched", "claude:claude2:copy", "claude:claude2:other"] {
            let s = Session { key: key.into(), ..child.clone() };
            assert!(wakes_for(&starts, &from_boss, &s, &resumes, false, false).is_err(), "{key}");
        }
        assert!(wakes_for(&starts, &Sender::Agent(Some("claude:claude2:twin".into())), &child, &resumes, false, false).is_err());
        // With both off, none; with any session's on, the other is part of it.
        let mut off = starts.clone();
        off.sessions.resume_for_sessions_it_started = false;
        assert!(wakes_for(&off, &senders[0], &boss, &resumes, false, false).unwrap_err().contains("turned off resuming a session for one it started, or for any session"));
        assert!(wakes_for(&off, &from_boss, &child, &resumes, false, false).unwrap_err().contains("turned off resuming a session for the one that started it"));
        let any = Config { sessions: crate::config::SessionsCfg { resume_for_sessions_it_started: false, ..Config::default().sessions }, ..Config::default() };
        assert_eq!(wakes_for(&any, &senders[0], &boss, &resumes, false, false), woken(Link::StartedYours));
        assert!(wakes_for(&starts, &from_boss, &Session { archived: true, ..child.clone() }, &resumes, false, false).unwrap_err().contains("archived it or marked it done"));
        assert!(wakes_for(&starts, &from_boss, &child, &resumes, false, true).unwrap_err().contains("where your session doesn't"));
    }

    /// A message sent with `--fyi` says so in its byline, from a session or a command line and
    /// after the line a resume puts before it; nothing else is one, a prompt that quotes it either.
    #[test]
    fn an_fyi_is_told_by_its_byline() {
        let board = board_with(Session { key: "claude:claude2:boss".into(), title: "Bot settings".into(), ..Session::new(Harness::Claude, "claude2", "boss") });
        let sent = |from: Option<&str>, fyi: bool| format!("{}\n\nHeads-up: I'm on BotDialog.tsx.", byline(&board, from, fyi).intro);
        assert!(is_fyi(&sent(Some("claude:claude2:boss"), true)));
        assert!(is_fyi(&sent(None, true)));
        assert!(is_fyi(&format!("{RESUMED_FOR_A_MESSAGE}\n\n{}", sent(Some("claude:claude2:boss"), true))));
        assert!(!is_fyi(&sent(Some("claude:claude2:boss"), false)));
        assert!(!is_fyi(&sent(None, false)));
        assert!(!is_fyi(&format!("Why does it say \"{FYI_SAYS}\"?")));
        assert!(!is_fyi(&format!("{FROM_ITS_SIDE}\n\n{FYI_SAYS}.")));
    }

    /// What a session holds says whose it is when another session sent it, as the conversation
    /// will once it goes in, and its words without the byline; a prompt of yours says nothing more.
    #[test]
    fn a_held_message_from_another_agent_says_whose_it_is() {
        let board = board_with(Session { key: "claude:claude2:boss".into(), title: "Bot settings".into(), ..Session::new(Harness::Claude, "claude2", "boss") });
        let mut agents = crate::model::QueuedMessage::new("q1", 1, format!("{}\n\nHeads-up: I'm on BotDialog.tsx.", byline(&board, Some("claude:claude2:boss"), true).intro));
        mark_queued(&mut agents);
        assert_eq!((agents.said.as_deref(), agents.from.as_deref(), agents.from_key.as_deref(), agents.from_side.as_deref(), agents.fyi), (Some("Heads-up: I'm on BotDialog.tsx."), Some("Bot settings"), Some("claude:claude2:boss"), None, true));
        let mut sides = crate::model::QueuedMessage::new("q2", 2, format!("{FROM_ITS_SIDE} (side 1790199940000-1){SIDE_SAYS}\n\nGo with option 2."));
        mark_queued(&mut sides);
        assert_eq!((sides.said.as_deref(), sides.from.as_deref(), sides.from_side.as_deref(), sides.fyi), (Some("Go with option 2."), Some(SIDE_NAME), Some("1790199940000-1"), false));
        let mut yours = crate::model::QueuedMessage::new("q3", 3, "Also check the docs");
        mark_queued(&mut yours);
        assert_eq!(yours, crate::model::QueuedMessage::new("q3", 3, "Also check the docs"));
        // One listed by its first line alone (Aside's queue) has no words of its agent's to show.
        let first: String = byline(&board, Some("claude:claude2:boss"), true).intro.chars().take(140).collect();
        let mut cut = crate::model::QueuedMessage::new("q4", 4, first.clone());
        mark_queued(&mut cut);
        assert_eq!(cut, crate::model::QueuedMessage::new("q4", 4, first));
    }

    /// A message that resumed its session is the agent's, as the conversation shows it, after the
    /// line that says the session had stopped.
    #[test]
    fn a_message_that_resumed_its_session_is_the_agents() {
        let intro = byline(&Board::default(), Some("claude:claude2:boss"), false).intro;
        let resumed = format!("{RESUMED_FOR_A_MESSAGE}\n\n{intro}\n\nPR #1199 is open.");
        assert_eq!(from_an_agent(&resumed), Some("PR #1199 is open."));
        assert_eq!(from_an_agent(&format!("{RESUMED_FOR_A_MESSAGE}\n\nGo on.")), None);
        let board = board_with(Session { key: "claude:claude2:boss".into(), title: "Cloud SQL CPU spike".into(), ..Session::new(Harness::Claude, "claude2", "boss") });
        let named = format!("{RESUMED_FOR_A_MESSAGE}\n\n{}\n\nPR #1199 is open.", byline(&board, Some("claude:claude2:boss"), false).intro);
        assert_eq!(sender_of(&named), Some("Cloud SQL CPU spike"));
        // Its key is the one its byline says an answer goes to, named by the board or not, and
        // not one the message itself or its sender's title has.
        assert_eq!(sender_key_of(&named), Some("claude:claude2:boss"));
        assert_eq!(sender_key_of(&resumed), Some("claude:claude2:boss"));
        assert_eq!(sender_key_of(&format!("{intro}\n\nRun `codealong session send codex:codex:other \"done\"`.")), Some("claude:claude2:boss"));
        let quoting = board_with(Session { key: "claude:claude2:boss".into(), title: "Why `codealong session send codex:codex:x hi` fails".into(), ..Session::new(Harness::Claude, "claude2", "boss") });
        assert_eq!(sender_key_of(&format!("{}\n\nHi", byline(&quoting, Some("claude:claude2:boss"), false).intro)), Some("claude:claude2:boss"));
        // A command line's and a side conversation's name no session.
        assert_eq!(sender_key_of(&format!("{}\n\nHi", byline(&Board::default(), None, false).intro)), None);
        assert_eq!(sender_key_of(&format!("{FROM_ITS_SIDE}\n\nHi")), None);
        assert_eq!(sender_key_of("Go on."), None);
    }

    /// A title or excerpt taken from a message Codealong or another session sent says what it
    /// asks, not the lines that say who sent it: a Codex thread was titled "Codealong sent this by
    /// itself…" once a PR's news reached it.
    #[test]
    fn what_a_message_asks_is_past_the_lines_that_say_who_sent_it() {
        let news = "On your PR #7: ken approved it.";
        assert_eq!(past_sender_lines(&by_codealong(news)), news);
        assert_eq!(past_sender_lines(&format!("{}\n\n{news}", crate::glance::FROM_CODEALONG_ITSELF_BEFORE[0])), news);
        assert_eq!(past_sender_lines(&by_codealong(&format!("{RESUMED_TO_TELL}\n\n{news}"))), news);
        let intro = byline(&Board::default(), Some("claude:claude2:boss"), false).intro;
        assert_eq!(past_sender_lines(&format!("{intro}\n\nPR #1199 is open.")), "PR #1199 is open.");
        assert_eq!(past_sender_lines(&format!("{RESUMED_FOR_A_MESSAGE}\n\n{intro}\n\nPR #1199 is open.")), "PR #1199 is open.");
        // Yours, as it is, even when it quotes Codealong further on.
        let yours = format!("Why does this say {}?", header(crate::glance::About::Pr));
        assert_eq!(past_sender_lines(&yours), yours);
    }

    /// A session resumed for a message isn't resumed again for another until the board has had
    /// time to find it running, and then may be, should that resume have come to nothing.
    #[test]
    fn a_session_resumed_for_a_message_isnt_resumed_again_at_once() {
        let mut woken = BTreeMap::new();
        assert!(claim_wake(&mut woken, "claude:claude2:boss", 1_000));
        assert!(!claim_wake(&mut woken, "claude:claude2:boss", 6_000));
        assert!(claim_wake(&mut woken, "codex:codex:other", 6_000));
        assert_eq!(woken.len(), 2);
        assert!(claim_wake(&mut woken, "claude:claude2:boss", 1_000 + WAKING_MS));
        assert_eq!(woken, BTreeMap::from([("claude:claude2:boss".to_string(), 1_000 + WAKING_MS), ("codex:codex:other".to_string(), 6_000)]));
        // Claimed through the file, as the app and the command each do.
        let path = crate::store::test_dir("woken").join("woken.json");
        let claim = |at: i64| {
            let mut claimed = false;
            crate::store::change(&path, WOKEN, |w: &mut BTreeMap<String, i64>| {
                claimed = claim_wake(w, "claude:claude2:boss", at);
                claimed
            })
            .unwrap();
            claimed
        };
        assert!(claim(1_000) && !claim(2_000) && claim(1_000 + WAKING_MS));
    }

    /// A kept wake claim (placed when a move or resume launches) blocks a second automatic wake
    /// until `WAKING_MS` passes; a dropped claim (a launch that failed before starting) releases
    /// immediately; and a nested attempt while claimed returns `None` without releasing the outer
    /// claim.
    #[test]
    fn wake_claim_blocks_double_launch_and_releases_on_drop() {
        let path = crate::store::test_dir("woken-claim").join("woken.json");
        let copy = "claude:claude:copy-1";
        // Dropped without `keep`: launch failed, so the next wake claims it right away.
        let failed = claim_wake_in(&path, copy, 1_000).unwrap().expect("fresh claim");
        assert!(claim_wake_in(&path, copy, 1_500).unwrap().is_none(), "blocked while launch is in flight");
        drop(failed);
        // Kept: launch succeeded, so an automatic wake (PR nudge, agent message) while the
        // terminal boots is blocked until `WAKING_MS` has passed.
        let kept = claim_wake_in(&path, copy, 2_000).unwrap().expect("released on drop");
        assert!(claim_wake_in(&path, copy, 2_500).unwrap().is_none(), "nested claim is None");
        kept.keep();
        assert!(claim_wake_in(&path, copy, 3_000).unwrap().is_none(), "kept claim stays after scope");
        // After `WAKING_MS`, it expires and can be claimed again.
        let later = claim_wake_in(&path, copy, 2_000 + WAKING_MS).unwrap().expect("expired");
        later.keep();
    }

    /// Switching a running session's model is refused where the command would go in as a
    /// prompt or answer what's asked, and for a model the account doesn't take. Claude Code runs
    /// it mid-turn, for the turn's next step, so there it goes ahead.
    #[test]
    fn switches_a_model_only_where_the_command_goes_in_as_one() {
        let cfg: Config = serde_json::from_value(json!({ "accounts": [{ "name": "claude", "harness": "claude", "home": "/h" }, { "name": "codex", "harness": "codex", "home": "/c" }] })).unwrap();
        let refused = |s: Session, model: &str| switch_model(&board_with(s.clone()), &cfg, &s.key, model).unwrap_err().to_string();
        let idle = session(Harness::Claude, Surface::Cli, Status::Idle, true, Some(7));
        assert_eq!(refused(Session { live: false, status: Status::Stopped, ..idle.clone() }, "haiku"), "“Fix the build” isn't running: pick its model as it resumes.");
        // Mid-turn it's typed, here into no terminal at all; one stuck mid-turn the same.
        let working = Session { status: Status::Working, pid: None, ..idle.clone() };
        let untyped = "Codealong can't type into “Fix the build”'s terminal, so its model wasn't switched. Run `/model haiku` there.";
        assert_eq!(refused(working.clone(), "haiku"), untyped);
        assert_eq!(refused(Session { stalled_since: Some(1), ..working.clone() }, "haiku"), untyped);
        // One Codealong runs goes through ACP (where a running turn queues the switch and an
        // unloaded session is picked back up) rather than being rejected as stopped or mid-turn.
        let hosted_err = refused(Session { hosted: true, ..working.clone() }, "haiku");
        assert!(!hosted_err.contains("in the middle of a turn"), "{hosted_err}");
        // Whether a server answers here depends on which tests ran before (acp's `init`), so
        // only the refusal of a stopped session is ruled out.
        let hosted_unloaded = refused(Session { hosted: true, live: false, status: Status::Unread, ..idle.clone() }, "haiku");
        assert!(!hosted_unloaded.contains("pick its model as it resumes"), "{hosted_unloaded}");
        assert!(refused(Session { status: Status::Needs, ..idle.clone() }, "haiku").contains("is waiting on you"));
        assert!(refused(idle.clone(), "haiku; rm -rf ~").contains("isn't a model Codealong can switch"));
        // A Codex terminal is switched there: Codealong types no command into one.
        let thread = Session { key: "codex:codex:t1".into(), account: "codex".into(), harness: Harness::Codex, ..idle.clone() };
        assert_eq!(refused(thread.clone(), "gpt-6-sol"), "Codex has no command to switch a running session's model.");
        // A harness whose terminal would hold a command typed mid-turn as a prompt waits for the turn.
        assert_eq!(refused(Session { status: Status::Working, ..thread.clone() }, "gpt-6-sol"), "“Fix the build” is in the middle of a turn: switch its model once the turn ends.");
        // A thread in the Codex app is switched there, from its next turn, running or not: here
        // no app is running to take it.
        let app = Session { surface: Surface::App, pid: None, live: false, status: Status::Idle, ..thread.clone() };
        assert_eq!(refused(app.clone(), "gpt-6-sol"), "The Codex app isn't running.");
        assert_eq!(refused(Session { live: true, status: Status::Working, ..app.clone() }, "gpt-6-sol"), "The Codex app isn't running.");
        assert_eq!(switch_effort(&board_with(app.clone()), &cfg, &app.key, "high").unwrap_err().to_string(), "The Codex app isn't running.");
        // An effort level the same way, and only one of the account's.
        let refused = |s: Session, effort: &str| switch_effort(&board_with(s.clone()), &cfg, &s.key, effort).unwrap_err().to_string();
        assert_eq!(refused(Session { status: Status::Working, pid: None, ..idle.clone() }, "high"), "Codealong can't type into “Fix the build”'s terminal, so its effort wasn't switched. Run `/effort high` there.");
        let hosted_effort_err = refused(Session { status: Status::Working, hosted: true, ..idle.clone() }, "high");
        assert!(!hosted_effort_err.contains("in the middle of a turn"), "{hosted_effort_err}");
        let hosted_unloaded_effort = refused(Session { hosted: true, live: false, status: Status::Unread, ..idle.clone() }, "high");
        assert!(!hosted_unloaded_effort.contains("pick its effort as it resumes"), "{hosted_unloaded_effort}");
        assert!(refused(idle.clone(), "turbo").contains("isn't an effort level Codealong can switch"));
        assert_eq!(refused(thread.clone(), "high"), "Codex has no command to switch a running session's effort.");
        assert!(refused(thread, "turbo").contains("isn't an effort level Codealong can switch"));
    }

    /// A harness's command (`/model`, `/effort`) goes only where what's sent lands in the session's
    /// own box: its terminal, or a background job's, which its account's service pastes into. A
    /// socket that hands the agent the words would take it as a prompt.
    #[test]
    fn types_a_command_only_into_a_box() {
        let job: Route = crate::claude::daemon::Background { socket: "/tmp/d/control.sock".into(), key_file: "/h/daemon/control.key".into(), job: "6e07c149".into() }.into();
        let socket: Route = crate::claude::peer::Message { socket: "/tmp/cc-socks/7.sock".into(), session_id: "abc".into(), mode: None }.into();
        assert!(Route::Type { pid: 7 }.as_typed() && job.as_typed());
        assert!(!socket.as_typed() && !Route::Resume.as_typed());
    }

    /// A mode is switched only for a session that offers modes here (one Codealong runs, or one
    /// in a terminal it presses keys in), and only to one of them; any other has its mode changed
    /// where it runs.
    #[test]
    fn switches_a_mode_only_where_codealong_can() {
        let cfg: Config = serde_json::from_value(json!({ "accounts": [{ "name": "claude", "harness": "claude", "home": "/h" }] })).unwrap();
        let refused = |s: Session, mode: &str| switch_mode(&board_with(s.clone()), &cfg, &s.key, mode).unwrap_err().to_string();
        let terminal = session(Harness::Claude, Surface::Cli, Status::Idle, true, Some(7));
        assert_eq!(refused(terminal.clone(), "auto"), "Codealong can't switch “Fix the build”'s mode: change it where it runs.");
        let manual = crate::claude::session_mode("default").unwrap().with_id("default");
        let hosted = Session { hosted: true, modes: vec![manual.clone()], ..terminal.clone() };
        assert_eq!(refused(hosted, "auto"), "\"auto\" isn't a mode “Fix the build”'s agent offers.");
        // In a terminal, a key pressed there would go to what it waits on.
        let waiting = Session { status: Status::Needs, modes: vec![manual], ..terminal };
        assert_eq!(refused(waiting, "default"), "“Fix the build” is waiting on you, and what Codealong pressed in its terminal would go to what it asks: answer it first.");
    }

    #[test]
    fn an_agents_message_says_whose_it_is_and_how_to_answer() {
        let mut me = session(Harness::Claude, Surface::Cli, Status::Working, true, Some(7));
        me.key = "claude:claude2:me".into();
        me.account = "claude2".into();
        me.title = "Review the parser".into();
        let board = board_with(me);
        let b = byline(&board, Some("claude:claude2:me"), false);
        // One bracketed line, the key once, in the command that answers it (2026-12-05): what else
        // to do with it is the skill's to say.
        assert_eq!(
            b.intro,
            "[Codealong · message from “Review the parser” (Claude Code on claude2), not your user · answer only what it asks: `codealong session send claude:claude2:me \"<answer>\"`]"
        );
        assert_eq!(b.name, "Review the parser");
        assert_eq!(sender_key_of(&format!("{}\n\nHi", b.intro)), Some("claude:claude2:me"));
        assert!(!is_fyi(&format!("{}\n\nHi", b.intro)));
        // An FYI message tells the receiver not to reply unless blocked, while still keeping the
        // sender key readable by `sender_key_of` and `from_an_agent`.
        let fyi = byline(&board, Some("claude:claude2:me"), true);
        assert_eq!(fyi.intro, "[Codealong · FYI from “Review the parser” (Claude Code on claude2), not your user · no reply unless blocked: `codealong session send claude:claude2:me \"<answer>\"`]");
        assert!(is_fyi(&format!("{}\n\nMerged #12.", fyi.intro)));
        assert_eq!(sender_key_of(&format!("{}\n\nMerged #12.", fyi.intro)), Some("claude:claude2:me"));
        assert_eq!(from_an_agent(&format!("{}\n\nMerged #12.", fyi.intro)), Some("Merged #12."));
        let fyi_sender = Sender::AgentFyi(Some("claude:claude2:me".into()));
        let fyi_msg = Message::new(&board, &Config::default(), "Merged #12.", &fyi_sender, false);
        assert_eq!(without_byline(&fyi_msg.text), "Merged #12.");
        assert_eq!(sender_of(&fyi_msg.text), Some("Review the parser"));
        let fyi_cli = byline(&board, None, true);
        assert_eq!(from_an_agent(&format!("{}\n\nDone.", fyi_cli.intro)), Some("Done."));
        // A session the board doesn't show yet is another session, its key in the command alone.
        let b = byline(&board, Some("codex:codex:new"), false);
        assert!(b.intro.starts_with("[Codealong · message from another session, not your user") && b.name == "codex:codex:new", "{b:?}");
        assert_eq!((sender_of(&format!("{}\n\nHi", b.intro)), sender_key_of(&format!("{}\n\nHi", b.intro))), (None, Some("codex:codex:new")));
        // From a command line no session runs, it may be a person's or an agent's.
        let b = byline(&board, None, false);
        assert!(b.intro.contains("maybe an agent's, not your user's") && b.name == "codealong", "{b:?}");
        assert_eq!(sender_key_of(&format!("{}\n\nHi", b.intro)), None);
        // As worded before 2026-12-05, each is read as it was.
        let before = "This message is from another agent, “Review the parser” (Claude Code on claude2, session claude:claude2:me), sent with `codealong session send --fyi`; it isn't from your user. Name that session to your user as `[Review the parser](codealong://session/claude:claude2:me)`. This is an FYI; do not reply unless something is blocked (if blocked, run `codealong session send claude:claude2:me \"<your answer>\"`).\n\nMerged #12.";
        assert_eq!((from_an_agent(before), sender_of(before), sender_key_of(before), is_fyi(before)), (Some("Merged #12."), Some("Review the parser"), Some("claude:claude2:me"), true));
        // Never taken for Codealong's own message, whose line it opens as.
        assert_eq!(from_codealong(&format!("{}\n\nHi", fyi.intro)), None);
        // A title with lines of its own stays on the byline's one line (review of #603).
        let mut lined = session(Harness::Codex, Surface::Cli, Status::Working, true, Some(8));
        lined.key = "codex:codex:lined".into();
        lined.title = "Parser\n\nfollow-up".into();
        let text = format!("{}\n\nHi", byline(&board_with(lined), Some("codex:codex:lined"), false).intro);
        assert_eq!((sender_key_of(&text), without_byline(&text), sender_of(&text)), (Some("codex:codex:lined"), "Hi", Some("Parser follow-up")));
        // The text starts with the byline, whichever way it goes; yours goes as it is.
        let agent = Sender::Agent(Some("claude:claude2:me".into()));
        let msg = Message::new(&board, &Config::default(), "  Which test fails?\n", &agent, false);
        assert_eq!(msg.text, format!("{}\n\nWhich test fails?", byline(&board, Some("claude:claude2:me"), false).intro));
        assert_eq!(msg.byline.map(|b| b.name).as_deref(), Some("Review the parser"));
        // The session's conversation shows it without the byline, either kind, and from the
        // session the byline names.
        assert_eq!(without_byline(&msg.text), "Which test fails?");
        assert_eq!(without_byline(&format!("{}\n\nAnd the docs?", byline(&board, None, false).intro)), "And the docs?");
        assert_eq!(without_byline("Plain words\n\nstay whole"), "Plain words\n\nstay whole");
        assert_eq!(sender_of(&msg.text), Some("Review the parser"));
        assert_eq!(sender_of(&format!("{}\n\nAnd the docs?", byline(&board, None, false).intro)), None);
        assert_eq!(sender_of("“Review the parser” says hi"), None);
        assert_eq!(Message::new(&board, &Config::default(), "hi", &Sender::You, false).text, "hi");
    }

    /// A session that moved to another account is neither sent to nor resumed: it would come back
    /// to life beside its copy. The copy goes on as ever, and so does a session whose copy is gone.
    #[test]
    fn a_moved_session_is_neither_sent_to_nor_resumed() {
        let mut origins = crate::origins::Store::default();
        origins.sessions.insert("claude:claude2:copy".into(), crate::origins::Entry { from: "claude:claude:abc".into(), how: crate::model::OriginHow::Fork, at: 1, helper: false, report: false, known: false });
        let moved = session(Harness::Claude, Surface::Cli, Status::Stopped, false, None);
        let copy = Session { key: "claude:claude2:copy".into(), account: "claude2".into(), ..moved.clone() };
        let board = Board { lanes: vec![crate::fixtures::lane("/w", vec![moved.clone(), copy])], ..Board::default() };
        let e = ensure_not_moved(&origins, &board, "claude:claude:abc").unwrap_err().to_string();
        assert_eq!(e, "“Fix the build” moved to claude2 and goes on there as claude:claude2:copy. Send to that session instead.");
        assert!(ensure_not_moved(&origins, &board, "claude:claude2:copy").is_ok());
        assert!(ensure_not_moved(&origins, &board_with(moved), "claude:claude:abc").is_ok());
    }

    #[test]
    fn resolve_moved_target_forwards_helpers_side_and_codealong_and_rejects_others() {
        let mut origins = crate::origins::Store::default();
        origins.record_move("claude:claude:abc", "claude:claude2:copy", 10, Some(9));
        let moved = session(Harness::Claude, Surface::Cli, Status::Stopped, false, None);
        let copy = Session { key: "claude:claude2:copy".into(), account: "claude2".into(), ..moved.clone() };
        let helper_updated = Session {
            key: "codex:codex:h1".into(),
            account: "codex".into(),
            helper: Some(crate::model::Helper { parent: Some("claude:claude2:copy".into()), yours: false, report: false, pr: None }),
            ..moved.clone()
        };
        let helper_stale = Session {
            key: "codex:codex:h2".into(),
            account: "codex".into(),
            helper: Some(crate::model::Helper { parent: Some("claude:claude:abc".into()), yours: false, report: false, pr: None }),
            ..moved.clone()
        };
        let outsider = Session { key: "codex:codex:other".into(), account: "codex".into(), ..moved.clone() };
        let board = Board { lanes: vec![crate::fixtures::lane("/w", vec![moved, copy, helper_updated, helper_stale, outsider])], ..Board::default() };

        // Helpers (both already-rewritten and pre-recompose), side chat, and Codealong forward.
        let (target, note) = resolve_moved_target(&origins, &board, "claude:claude:abc", &Sender::Agent(Some("codex:codex:h1".into()))).unwrap();
        assert_eq!(target, "claude:claude2:copy");
        assert!(note.unwrap().contains("use claude:claude2:copy going forward"));
        let (target2, note2) = resolve_moved_target(&origins, &board, "claude:claude:abc", &Sender::AgentFyi(Some("codex:codex:h2".into()))).unwrap();
        assert_eq!(target2, "claude:claude2:copy");
        assert!(note2.is_some());
        assert_eq!(resolve_moved_target(&origins, &board, "claude:claude:abc", &Sender::Side(Some("s1".into()))).unwrap(), ("claude:claude2:copy".into(), None));
        assert_eq!(resolve_moved_target(&origins, &board, "claude:claude:abc", &Sender::Codealong).unwrap(), ("claude:claude2:copy".into(), None));

        // Unrelated agents and direct user sends still get the moved error.
        assert!(resolve_moved_target(&origins, &board, "claude:claude:abc", &Sender::Agent(Some("codex:codex:other".into()))).is_err());
        assert!(resolve_moved_target(&origins, &board, "claude:claude:abc", &Sender::You).is_err());
    }

    #[test]
    fn an_agent_waits_for_a_session_waiting_on_its_user() {
        let s = session(Harness::Claude, Surface::Cli, Status::Needs, true, Some(42));
        let err = ensure_not_waiting(&s, &Sender::Agent(None)).unwrap_err();
        assert!(err.to_string().contains("waiting on its user"), "{err}");
        // Said so the server can hold it until the session doesn't wait (outbox.rs), whoever sent it.
        let w = err.downcast_ref::<WaitsOnItsUser>().expect("a WaitsOnItsUser");
        assert_eq!((w.title.as_str(), w.agent), (s.title.as_str(), true));
        let yours = ensure_not_waiting(&s, &Sender::You).unwrap_err();
        assert!(yours.downcast_ref::<WaitsOnItsUser>().is_some_and(|w| !w.agent));
    }

    #[test]
    fn the_same_prompt_sent_again_while_on_its_way_goes_once() {
        use std::sync::atomic::Ordering;
        use std::sync::mpsc;
        let sent = |m: &str| Ok(super::sent(m.into()));
        let (started, on_way) = mpsc::channel();
        let (go, wait) = mpsc::channel::<()>();
        let first = std::thread::spawn(move || {
            join("k-once", "hello", || {
                started.send(()).unwrap();
                wait.recv().unwrap();
                Ok(super::sent("Typed.".into()))
            })
        });
        on_way.recv().unwrap();
        let second = std::thread::spawn(|| join("k-once", "hello", || panic!("sent twice")));
        let flight = FLIGHTS.lock().unwrap().iter().find(|f| f.key == "k-once").cloned().unwrap();
        let t = Instant::now();
        while flight.joined.load(Ordering::SeqCst) == 0 {
            assert!(t.elapsed() < Duration::from_secs(30), "the second send never joined");
            std::thread::sleep(Duration::from_millis(5));
        }
        // Other text, or the same text to another session, goes on its own meanwhile.
        assert_eq!(join("k-once", "other", || sent("Other.")).unwrap().message, "Other.");
        assert_eq!(join("k-else", "hello", || sent("Else.")).unwrap().message, "Else.");
        go.send(()).unwrap();
        assert_eq!(first.join().unwrap().unwrap().message, "Typed.");
        assert_eq!(second.join().unwrap().unwrap().message, "Typed.");
        // Once it has landed, the same text goes again.
        assert_eq!(join("k-once", "hello", || sent("Again.")).unwrap().message, "Again.");
        // A send that fails lands too, so trying again sends it.
        assert!(join("k-fail", "x", || Err(anyhow!("Ghostty said no."))).unwrap_err().to_string().contains("Ghostty said no."));
        assert_eq!(join("k-fail", "x", || sent("Sent.")).unwrap().message, "Sent.");
    }

    #[test]
    fn a_send_that_joined_one_turned_away_for_a_waiting_session_is_told_so_as_it_was() {
        use std::sync::atomic::Ordering;
        use std::sync::mpsc;
        let (started, on_way) = mpsc::channel();
        let (go, wait) = mpsc::channel::<()>();
        let first = std::thread::spawn(move || {
            join("k-waits", "hello", || {
                started.send(()).unwrap();
                wait.recv().unwrap();
                Err(WaitsOnItsUser { to: "claude:claude:a".into(), title: "Fix it".into(), agent: true }.into())
            })
        });
        on_way.recv().unwrap();
        let second = std::thread::spawn(|| join("k-waits", "hello", || panic!("sent twice")));
        let flight = FLIGHTS.lock().unwrap().iter().find(|f| f.key == "k-waits").cloned().unwrap();
        let t = Instant::now();
        while flight.joined.load(Ordering::SeqCst) == 0 {
            assert!(t.elapsed() < Duration::from_secs(30), "the second send never joined");
            std::thread::sleep(Duration::from_millis(5));
        }
        go.send(()).unwrap();
        // Each gets it as the error it was, which the server holds an agent's message on.
        for e in [first.join().unwrap().unwrap_err(), second.join().unwrap().unwrap_err()] {
            let w = e.downcast_ref::<WaitsOnItsUser>().expect("a WaitsOnItsUser");
            assert_eq!((w.title.as_str(), w.agent), ("Fix it", true));
        }
    }

    /// Waking a stopped session for another agent's message hands over to its copy (carrying the
    /// start origin first when the sender started it, then archiving the old session). A resume
    /// that stays on the same key, returns no key, or has no engine handle archives nothing.
    #[test]
    fn waking_a_session_as_a_copy_carries_start_then_archives_the_old_session() {
        use crate::engine::Handle;
        use crate::start::Resumed;
        const OLD: &str = "claude:northwind:kestrel-old";
        const COPY: &str = "claude:northwind:kestrel-copy";
        let stopped = Session { key: OLD.into(), title: "Kestrel sync".into(), live: false, status: Status::Stopped, ..Session::new(Harness::Claude, "northwind", "kestrel-old") };
        let cfg = Config::default();

        // Copy with Link::YoursStarted: carry_start runs before hand_over archives OLD.
        let (engine, archived) = Handle::for_tests_archiving(board_with(stopped.clone()));
        let mut carried = Vec::new();
        let out = wake_with(
            Some(&engine),
            &cfg,
            &stopped,
            (Place::Background, Link::YoursStarted),
            || Ok(Some(Resumed { key: Some(COPY.into()), sent: super::sent("Resumed.".into()) })),
            |copy, key| {
                assert!(archived.lock().unwrap().is_empty(), "hand_over archived before carry_start ran");
                carried.push((copy.to_string(), key.to_string()));
            },
        )
        .unwrap();
        assert!(out.message.contains(COPY), "{}", out.message);
        assert_eq!(carried, vec![(COPY.to_string(), OLD.to_string())]);
        assert_eq!(*archived.lock().unwrap(), vec![(OLD.to_string(), true)]);
        assert!(engine.read(|b| b.session(OLD).is_some_and(|(_, s)| s.archived)));

        // Copy with another link: still archives OLD without calling carry_start.
        let (engine, archived) = Handle::for_tests_archiving(board_with(stopped.clone()));
        let mut carried = false;
        wake_with(
            Some(&engine),
            &cfg,
            &stopped,
            (Place::Background, Link::Neither),
            || Ok(Some(Resumed { key: Some(COPY.into()), sent: super::sent("Resumed.".into()) })),
            |_, _| carried = true,
        )
        .unwrap();
        assert!(!carried);
        assert_eq!(*archived.lock().unwrap(), vec![(OLD.to_string(), true)]);

        // Same key or None: neither carry_start nor archive runs.
        for returned in [Some(OLD.to_string()), None] {
            let (engine, archived) = Handle::for_tests_archiving(board_with(stopped.clone()));
            let mut carried = false;
            wake_with(
                Some(&engine),
                &cfg,
                &stopped,
                (Place::Background, Link::YoursStarted),
                || Ok(Some(Resumed { key: returned.clone(), sent: super::sent("Resumed.".into()) })),
                |_, _| carried = true,
            )
            .unwrap();
            assert!(!carried, "must not carry_start for {returned:?}");
            assert!(archived.lock().unwrap().is_empty(), "must archive nothing for {returned:?}");
        }

        // Without an engine handle (`send::send`), a copy doesn't fail or archive.
        let mut carried = false;
        let out = wake_with(
            None,
            &cfg,
            &stopped,
            (Place::Background, Link::YoursStarted),
            || Ok(Some(Resumed { key: Some(COPY.into()), sent: super::sent("Resumed.".into()) })),
            |_, _| carried = true,
        )
        .unwrap();
        assert!(carried && out.message.contains(COPY));
    }

    /// `Route::Resume` in `attempt` hands over to the copy when a resume copies the session, and
    /// archives nothing when the session goes on under its own key, returns no key, or has no
    /// engine handle.
    #[test]
    fn route_resume_archives_the_old_session_when_resumed_as_a_copy() {
        use crate::engine::Handle;
        use crate::start::Resumed;
        const OLD: &str = "claude:northwind:atlas-old";
        const COPY: &str = "claude:northwind:atlas-copy";
        let stopped = Session { key: OLD.into(), title: "Atlas check".into(), live: false, status: Status::Stopped, ..Session::new(Harness::Claude, "northwind", "atlas-old") };
        let board = board_with(stopped.clone());
        let account = AccountCfg { name: "northwind".into(), harness: "claude".into(), home: "~/.claude".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let cfg = Config::default();
        let msg = Message::new(&board, &cfg, "Carry on", &Sender::You, false);

        // Copy key: archives OLD and returns Tried::Sent.
        let (engine, archived) = Handle::for_tests_archiving(board.clone());
        let tried = attempt_with(Some(&engine), &Route::Resume, &stopped, &account, &msg, None, false, || Ok(Resumed { key: Some(COPY.into()), sent: super::sent("Resumed in background.".into()) })).unwrap();
        assert!(matches!(tried, Tried::Sent(ref s) if s.message == "Resumed in background."));
        assert_eq!(*archived.lock().unwrap(), vec![(OLD.to_string(), true)]);
        assert!(engine.read(|b| b.session(OLD).is_some_and(|(_, s)| s.archived)));

        // Same key or None: archives nothing.
        for returned in [Some(OLD.to_string()), None] {
            let (engine, archived) = Handle::for_tests_archiving(board.clone());
            let tried = attempt_with(Some(&engine), &Route::Resume, &stopped, &account, &msg, None, false, || Ok(Resumed { key: returned.clone(), sent: super::sent("Resumed.".into()) })).unwrap();
            assert!(matches!(tried, Tried::Sent(_)));
            assert!(archived.lock().unwrap().is_empty(), "must archive nothing for {returned:?}");
        }

        // No engine handle (`send::send`): succeeds without archiving.
        let tried = attempt_with(None, &Route::Resume, &stopped, &account, &msg, None, false, || Ok(Resumed { key: Some(COPY.into()), sent: super::sent("Resumed.".into()) })).unwrap();
        assert!(matches!(tried, Tried::Sent(_)));
    }

    #[test]
    fn agent_send_refuses_stopped_and_hosted_sessions_on_exhausted_account_and_notes_live_ones() {
        let now = 1_800_000_000_000;
        let lim = crate::model::SessionLimit { meter: Some("session".into()), at: now - 60_000, resets_at: Some(now + 45 * 60_000), ..Default::default() };
        let stopped = Session { key: "claude:claude-work:a".into(), account: "claude-work".into(), title: "CPO helper".into(), live: false, status: Status::Stopped, ..Session::new(Harness::Claude, "claude-work", "a") };
        let hosted = Session { key: "claude:claude-work:b".into(), account: "claude-work".into(), title: "Hosted helper".into(), live: true, hosted: true, status: Status::Idle, ..Session::new(Harness::Claude, "claude-work", "b") };
        let live = Session { key: "claude:claude-work:c".into(), account: "claude-work".into(), title: "Live helper".into(), live: true, hosted: false, status: Status::Idle, ..Session::new(Harness::Claude, "claude-work", "c") };
        let limited = Session { key: "claude:claude-work:d".into(), account: "claude-work".into(), status: Status::Error, last_activity: now - 60_000, limit: Some(lim), ..Session::new(Harness::Claude, "claude-work", "d") };
        let board = Board { lanes: vec![crate::fixtures::lane("/work", vec![stopped.clone(), hosted.clone(), live.clone(), limited])], ..Board::default() };
        let cfg = Config::default();
        let agent = Sender::Agent(Some("claude:claude2:coord".into()));

        // Stopped and hosted sessions are refused without suggesting `codealong start`.
        for s in [&stopped, &hosted] {
            let err = check_send_exhausted(&board, &cfg, s, &agent, now).unwrap_err().to_string();
            assert!(err.contains("claude-work") && err.contains("5-hour limit") && err.contains("resets in 45m"), "{err}");
            assert!(!err.contains("codealong start"), "{err}");
        }
        // Live non-hosted session is allowed and gets a reset note.
        let out = check_send_exhausted(&board, &cfg, &live, &agent, now).unwrap().unwrap();
        assert_eq!(out.resets_at, now + 45 * 60_000);
        // Human sends are never gated.
        assert!(check_send_exhausted(&board, &cfg, &stopped, &Sender::You, now).unwrap().is_none());
        assert!(check_send_exhausted(&board, &cfg, &hosted, &Sender::You, now).unwrap().is_none());
    }

    #[test]
    fn format_for_question_preserves_side_agent_and_codealong_bylines() {
        let sender_session = Session { title: "Release helper".into(), ..Session::new(Harness::Claude, "claude", "rev") };
        let board = board_with(sender_session.clone());

        let side = format_for_question(&board, "Use canary rollout first.", &Sender::Side(Some("1790-1".into())));
        assert_eq!(from_an_agent(&side), Some("Use canary rollout first."));
        assert_eq!(sender_of(&side), Some("Side conversation"));
        assert_eq!(sender_side_of(&side), Some("1790-1"));

        let agent = format_for_question(&board, "Check staging metrics.", &Sender::Agent(Some(sender_session.key.clone())));
        assert_eq!(from_an_agent(&agent), Some("Check staging metrics."));
        assert_eq!(sender_of(&agent), Some("Release helper"));
        assert_eq!(sender_key_of(&agent), Some(sender_session.key.as_str()));

        let ca = format_for_question(&board, "PR merged.", &Sender::Codealong);
        assert_eq!(from_codealong(&ca), Some("PR merged."));
    }

    #[test]
    fn agent_and_side_sends_wait_on_hosted_sessions_blocked_at_a_prompt() {
        let mut s = Session { title: "Northwind deploy plan".into(), live: true, hosted: true, status: Status::Needs, need: Some(crate::model::Need::Question), ..Session::new(Harness::Claude, "claude", "h1") };
        let board = board_with(s.clone());
        let mut cfg = Config::default();
        cfg.accounts.push(AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None });

        for sender in [Sender::Agent(None), Sender::Side(Some("side-1".into()))] {
            let err = send_from(None, || board.clone(), &cfg, &s.key, "Canary first", sender, false).unwrap_err();
            let w = err.downcast_ref::<WaitsOnItsUser>().expect("expected WaitsOnItsUser for hosted waiting session");
            assert_eq!(w.to, s.key);
        }

        // Also holds on hosted tool approvals (`Need::Approval`).
        s.need = Some(crate::model::Need::Approval);
        let board_approval = board_with(s.clone());
        let err = send_from(None, || board_approval.clone(), &cfg, &s.key, "FYI", Sender::Side(Some("side-1".into())), false).unwrap_err();
        assert!(err.is::<WaitsOnItsUser>(), "expected WaitsOnItsUser for hosted approval, got: {err:#}");
    }

    #[test]
    fn waits_on_its_user_carries_the_moved_target_key() {
        let old = Session { title: "Northwind deploy plan".into(), live: false, status: Status::Stopped, ..Session::new(Harness::Claude, "claude", "old-1") };
        let copy = Session { title: "Northwind deploy plan".into(), live: true, hosted: true, status: Status::Needs, need: Some(crate::model::Need::Question), ..Session::new(Harness::Claude, "claude2", "copy-1") };
        let board = Board { lanes: vec![crate::fixtures::lane("/work", vec![old.clone(), copy.clone()])], ..Board::default() };
        let mut cfg = Config::default();
        cfg.accounts.push(AccountCfg { name: "claude2".into(), harness: "claude".into(), home: "~/.claude2".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None });
        let mut origins = crate::origins::Store::default();
        origins.chains.push(crate::origins::MoveChain {
            legs: vec![
                crate::origins::MoveLeg { id: 1, key: old.key.clone(), at: 1, seen_through: None, escalates: None, from_skips: None, phase: crate::origins::MovePhase::Committed, legacy_provisional: false, unpersisted: false },
                crate::origins::MoveLeg { id: 2, key: copy.key.clone(), at: 2, seen_through: None, escalates: None, from_skips: None, phase: crate::origins::MovePhase::Committed, legacy_provisional: false, unpersisted: false },
            ],
        });

        let sender = Sender::Side(Some("side-1".into()));
        let (target, _) = resolve_moved_target(&origins, &board, &old.key, &sender).unwrap();
        assert_eq!(target, copy.key);
        let err = deliver(None, &board, &cfg, &target, "Canary first", &sender, false).unwrap_err();
        let w = err.downcast_ref::<WaitsOnItsUser>().expect("expected WaitsOnItsUser for moved waiting copy");
        assert_eq!(w.to, copy.key);
    }

    #[test]
    fn exact_send_revalidates_move_after_waiting_on_input_box_even_before_copy_is_published() {
        let old = Session { title: "Northwind deploy plan".into(), live: true, status: Status::Idle, ..Session::new(Harness::Claude, "claude", "box-move-old") };
        let copy_key = "claude:claude2:box-move-copy";
        // Board intentionally omits `copy_key` (delayed board publication after handover).
        let board = Board { lanes: vec![crate::fixtures::lane("/work", vec![old.clone()])], ..Board::default() };
        let cfg = Config::default();
        let origins = Arc::new(Mutex::new(crate::origins::Store::default()));
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (first_check_tx, first_check_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));

        // Hold `at_the_box(old.key)` on a worker thread so the exact send passes its pre-box check
        // and blocks waiting on the input box.
        let held_key = old.key.clone();
        let holder = std::thread::spawn(move || {
            at_the_box(&held_key, || {
                entered_tx.send(()).unwrap();
                release_rx.recv().unwrap();
            });
        });
        entered_rx.recv().unwrap();

        let origins_send = origins.clone();
        let board_send = board.clone();
        let old_key = old.key.clone();
        let calls_send = calls.clone();
        let sender_thread = std::thread::spawn(move || {
            send_from_opts_with(
                None,
                || board_send.clone(),
                || {
                    let snap = origins_send.lock().unwrap().clone();
                    if calls_send.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                        first_check_tx.send(()).unwrap();
                    }
                    Ok(snap)
                },
                &cfg,
                &old_key,
                Some(0),
                "Helper note",
                Sender::Agent(Some("claude:claude:helper".into())),
                false,
                Held::Waits,
                false,
            )
        });

        // Deterministically wait until the pre-box origins check has captured the pre-move state,
        // THEN record the move (without publishing `copy_key` to `board`) and release the box.
        first_check_rx.recv().unwrap();
        origins.lock().unwrap().chains.push(crate::origins::MoveChain {
            legs: vec![
                crate::origins::MoveLeg { id: 1, key: old.key.clone(), at: 1, seen_through: None, escalates: None, from_skips: None, phase: crate::origins::MovePhase::Committed, legacy_provisional: false, unpersisted: false },
                crate::origins::MoveLeg { id: 2, key: copy_key.into(), at: 2, seen_through: None, escalates: Some(true), from_skips: None, phase: crate::origins::MovePhase::Committed, legacy_provisional: false, unpersisted: false },
            ],
        });
        release_tx.send(()).unwrap();
        holder.join().unwrap();

        let err = sender_thread.join().unwrap().unwrap_err();
        let moved = err.downcast_ref::<SessionMoved>().expect("exact send must recheck authoritative move inside at_the_box");
        assert!(calls.load(std::sync::atomic::Ordering::SeqCst) >= 2, "must have exercised the second (in-box) origins check");
        assert_eq!((moved.from.as_str(), moved.to.as_str(), moved.escalates), (old.key.as_str(), copy_key, Some(true)));
    }

    #[test]
    fn exact_send_fails_closed_when_origins_store_is_unreadable_or_corrupt() {
        let dir = crate::store::test_dir("send-corrupt-origins");
        let origins_path = dir.join("origins.json");
        std::fs::write(&origins_path, "{ not valid json").unwrap();

        let old = Session { title: "Northwind deploy plan".into(), live: true, status: Status::Idle, ..Session::new(Harness::Claude, "claude", "corrupt-origins-old") };
        let board = Board { lanes: vec![crate::fixtures::lane("/work", vec![old.clone()])], ..Board::default() };
        let cfg = Config::default();

        let err = send_from_opts_with(
            None,
            || board.clone(),
            || crate::origins::current_checked_at(&origins_path),
            &cfg,
            &old.key,
            Some(0),
            "Helper note",
            Sender::Agent(Some("claude:claude:helper".into())),
            false,
            Held::Waits,
            false,
        )
        .unwrap_err();
        assert!(!err.is::<SessionMoved>(), "corrupt origins must fail as a retriable read error, not SessionMoved: {err:#}");
        assert!(err.to_string().contains("origins") || err.to_string().contains("expected") || err.to_string().contains("key"), "unexpected error: {err:#}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn flight_matching_isolates_exact_policy_leg_sender_identity_and_now_option() {
        let assert_isolated = |case: &str, leader_exact: bool, leader_leg: Option<u64>, leader_sender: Sender, (leader_now, leader_held): (bool, Held), second_exact: bool, second_leg: Option<u64>, second_sender: Sender, (second_now, second_held): (bool, Held)| {
            let key = format!("claude:claude:flight-isolation-{case}");
            let text = "Same payload";
            let (leader_in_tx, leader_in_rx) = std::sync::mpsc::channel();
            let (decision_tx, decision_rx) = std::sync::mpsc::channel();
            let (leader_go_tx, leader_go_rx) = std::sync::mpsc::channel();

            let k1 = key.clone();
            let leader = std::thread::spawn(move || {
                join_with_policy(&k1, text, leader_exact, leader_leg, &leader_sender, leader_now, leader_held, || {
                    at_the_box(&k1, || {
                        leader_in_tx.send(()).unwrap();
                        leader_go_rx.recv().unwrap();
                        Ok(sent("Leader succeeded.".into()))
                    })
                })
            });
            leader_in_rx.recv().unwrap();

            // Signal the join-or-create decision on BOTH paths BEFORE blocking or running `send`,
            // then release the leader unconditionally so a regression fails deterministically on
            // the assertion instead of deadlocking (with zero wall-clock timeouts).
            let k2 = key.clone();
            let second = std::thread::spawn(move || {
                join_with_policy_hook(
                    &k2,
                    text,
                    second_exact,
                    second_leg,
                    &second_sender,
                    second_now,
                    second_held,
                    |joined| {
                        decision_tx.send(joined).unwrap();
                    },
                    || at_the_box(&k2, || Ok(sent("Second ran independently.".into()))),
                )
            });
            let second_joined = decision_rx.recv().unwrap();
            let live_flights = FLIGHTS.lock().unwrap().iter().filter(|f| f.key == key).count();
            leader_go_tx.send(()).unwrap();
            let leader_res = leader.join().unwrap().unwrap();
            let second_res = second.join().unwrap().unwrap();

            assert!(!second_joined, "{case}: second send wrongly joined leader's flight");
            assert_eq!(live_flights, 2, "{case}: both flights must coexist concurrently before leader releases");
            assert_eq!(leader_res.message, "Leader succeeded.");
            assert_eq!(second_res.message, "Second ran independently.");
        };

        let alice = Sender::Agent(Some("claude:claude:alice".into()));
        let bob = Sender::Agent(Some("claude:claude:bob".into()));
        let next = (false, Held::Waits);
        assert_isolated("exact", false, None, alice.clone(), next, true, Some(0), alice.clone(), next);
        assert_isolated("leg", true, Some(0), alice.clone(), next, true, Some(2), alice.clone(), next);
        assert_isolated("sender", false, None, alice.clone(), next, false, None, bob, next);
        assert_isolated("now", false, None, alice.clone(), next, false, None, alice, (true, Held::Waits));
        // A run that goes past a message the session holds never takes a send's outcome that
        // waited on it.
        assert_isolated("held", false, None, Sender::You, next, false, None, Sender::You, (false, Held::GoesPast));
    }

    /// An agent in Antigravity or Codex that runs without asking claims that for its message, as
    /// one in Claude Code's Bypass does: an orchestrator on Antigravity's always-proceed had every
    /// message held by the sessions that skip prompts, and none of the stopped ones resumed.
    #[test]
    fn a_sender_that_skips_prompts_on_any_harness_claims_it() {
        let mode = |kind: crate::model::ModeKind| Some(crate::model::SessionMode { id: "m".into(), kind, label: String::new(), detail: String::new(), expected: false });
        let sender = |harness: Harness, account: &str, id: &str, kind: crate::model::ModeKind| Session { live: true, status: Status::Idle, mode: mode(kind), ..Session::new(harness, account, id) };
        let sessions = vec![
            sender(Harness::Antigravity, "agy", "agy-proceeds", crate::model::ModeKind::Skips),
            sender(Harness::Antigravity, "agy", "agy-asks", crate::model::ModeKind::Asks),
            sender(Harness::Codex, "cx", "cx-full", crate::model::ModeKind::Skips),
            sender(Harness::Codex, "cx", "cx-asks", crate::model::ModeKind::Asks),
        ];
        let board = Board { lanes: vec![crate::fixtures::lane("/work", sessions.clone())], ..Board::default() };
        let mut cfg = Config::default();
        for (name, harness) in [("agy", "antigravity"), ("cx", "codex")] {
            cfg.accounts.push(crate::config::AccountCfg { name: name.into(), harness: harness.into(), home: format!("/nonexistent/{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None });
        }
        let claims = |key: &str| {
            let from = Sender::Agent(Some(key.into()));
            Message::new_with_origins(&board, None, &cfg, "Done.", &from, false).bypasses
        };
        assert!(claims(&sessions[0].key), "Antigravity always proceeding");
        assert!(!claims(&sessions[1].key), "Antigravity asking");
        assert!(claims(&sessions[2].key), "Codex with full access");
        assert!(!claims(&sessions[3].key), "Codex asking");
    }

    #[test]
    fn moved_sender_keeps_original_authorization_and_points_reply_byline_to_current_copy() {
        let from_orig = Session {
            title: "Original helper".into(),
            live: false,
            archived: true,
            status: Status::Stopped,
            ..Session::new(Harness::Claude, "regular", "from-orig")
        };
        let from_bypass = Session {
            title: "Original helper".into(),
            live: true,
            status: Status::Idle,
            mode: Some(crate::model::SessionMode {
                id: "bypassPermissions".into(),
                kind: crate::model::ModeKind::Skips,
                label: "Bypass permissions".into(),
                detail: String::new(),
                expected: false,
            }),
            ..Session::new(Harness::Claude, "bypass", "from-bypass")
        };
        let board = Board { lanes: vec![crate::fixtures::lane("/work", vec![from_orig.clone(), from_bypass.clone()])], ..Board::default() };
        let mut cfg = Config::default();
        cfg.accounts.push(crate::config::AccountCfg { name: "regular".into(), harness: "claude".into(), home: "~/.claude".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None });
        cfg.accounts.push(crate::config::AccountCfg { name: "bypass".into(), harness: "claude".into(), home: "~/.claude-bypass".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None });

        let mut origins = crate::origins::Store::default();
        origins.record_move(&from_orig.key, &from_bypass.key, 100, None);

        let sender = Sender::Agent(Some(from_orig.key.clone()));
        let msg = Message::new_with_origins(&board, Some(&origins), &cfg, "Finished the audit.", &sender, false);
        assert!(!msg.bypasses, "moving sender to a bypass copy must not grant bypass authorization to a message sent by the original session");
        assert!(msg.text.contains("“Original helper” (Claude Code on regular)") && !msg.text.contains("on bypass"), "attribution keeps original sender identity: {}", msg.text);
        assert_eq!(sender_key_of(&msg.text), Some(from_bypass.key.as_str()), "reply command must point to current active copy");

        let fyi_sender = Sender::AgentFyi(Some(from_orig.key.clone()));
        let fyi_msg = Message::new_with_origins(&board, Some(&origins), &cfg, "FYI only.", &fyi_sender, false);
        assert!(!fyi_msg.bypasses);
        assert_eq!(sender_key_of(&fyi_msg.text), Some(from_bypass.key.as_str()));

        // Normal archived-source case: original Claude session is archived OFF the board after
        // moving to a Codex copy. Attribution must NOT mix Codex's harness/account with Claude's
        // original key, while the link and reply command still point to the Codex copy.
        let codex_copy = Session {
            title: "Original helper".into(),
            live: true,
            status: Status::Idle,
            ..Session::new(Harness::Codex, "personal", "cx-copy")
        };
        let archived_src_board = Board { lanes: vec![crate::fixtures::lane("/work", vec![codex_copy.clone()])], ..Board::default() };
        let mut cross_origins = crate::origins::Store::default();
        cross_origins.record_move(&from_orig.key, &codex_copy.key, 100, None);
        let cross_msg = Message::new_with_origins(&archived_src_board, Some(&cross_origins), &cfg, "Cross-provider update.", &sender, false);
        assert!(!cross_msg.bypasses);
        assert!(cross_msg.text.starts_with("[Codealong · message from another session, not your user"), "archived source attribution names no harness or account: {}", cross_msg.text);
        assert!(!cross_msg.text.contains("Codex on personal"), "must not mix destination harness/account into the original's attribution: {}", cross_msg.text);
        assert_eq!(sender_key_of(&cross_msg.text), Some(codex_copy.key.as_str()));
    }
}
