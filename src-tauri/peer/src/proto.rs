//! What two Codealongs say to each other (the engine's peers.rs, and client.rs here): JSON lines
//! over whatever carries them, a TCP connection on the tailnet (the engine's tailnet.rs) or a QUIC
//! stream through iroh (net.rs).
//!
//! A connection opens with each side's `hello` (its device key, its name and a fresh nonce),
//! then each side's `proof`: its signature over the other side's nonce, both keys and, over TCP, the
//! connection's two ends (`proof_ends`). So each side knows the other holds the key it claims
//! whatever carried the connection, and the rest of the app deals in device keys only. After that,
//! linked devices send their feeds (peerfeed.rs) and ask each other things (`req` and `res`); a
//! device that isn't linked can only ask to link.

use std::collections::HashMap;
use std::io::{self, BufRead};
use std::net::{IpAddr, SocketAddr};

use anyhow::{anyhow, bail, Result};
use data_encoding::HEXLOWER;
use iroh::{PublicKey, SecretKey, Signature};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::digits::LinkStep;
use crate::feed::FeedMsg;
use crate::wire::Ends;

pub const VERSION: u32 = 1;

/// The longest line either side reads. A busy device's whole feed fits with room to spare, and a
/// peer that sends without end can't make the other buffer it.
pub const MAX_LINE: usize = 32 * 1024 * 1024;

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(tag = "t", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum Msg {
    Hello {
        v: u32,
        /// The device key, as hex.
        key: String,
        name: String,
        app: String,
        /// 32 fresh bytes, as hex, for the other side to sign (`hello_nonce`).
        nonce: String,
        /// What kind of device it is (`MAC`, `PHONE`, `TABLET`); devices from before kinds send
        /// none, and they're Macs.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
        /// What it knows beyond version 1 (`KNOWS`), so the other side sends it only what it can
        /// read.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        knows: Vec<String>,
    },
    /// The sender's signature over the receiver's nonce, both keys and the connection's ends
    /// (`proof_message`).
    Proof { sig: String },
    /// Whether the sender has the receiver on its list of linked devices: sent once the proofs
    /// check out, and again whenever that changes.
    Standing { linked: bool },
    Feed(FeedMsg),
    /// Private lists use the authenticated desktop connection in both directions.
    PersonalTodos { update: PersonalTodos },
    Dashboards { update: Box<crate::dashboards::Update> },
    Replica { update: Box<crate::replication::Exchange> },
    Req {
        id: u64,
        method: String,
        #[serde(default)]
        params: Value,
    },
    Res {
        id: u64,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Asks to be linked. `secret` comes from a link code this device made (net.rs); without
    /// one, only a device on the same tailnet account can ask, and you answer on this device.
    LinkAsk {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secret: Option<String>,
        /// Without a secret, the first step of settling the six digits both devices show (digits.rs).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        commit: Option<String>,
    },
    /// The steps after that, between two devices that say `LINK_DIGITS`.
    LinkStep { step: LinkStep },
    LinkAnswer { accepted: bool },
    /// The sender took the receiver off its list; the receiver does the same.
    Unlinked,
    Ping,
    Pong,
    /// The worktrees the sender still has from the receiver's last feed, by id, with the hash that
    /// feed gave each (`FeedMsg::hashes`): the receiver's next feed then carries only what
    /// changed since, not everything. Sent right after the proofs, and only to devices that know
    /// `HAVE`.
    Have { lanes: HashMap<String, u64> },
    /// A session's reply as it's written, for a device watching it (`api::SESSION_WATCH`).
    Stream(crate::api::Stream),
    /// A session's side conversation as it changes, for a device that has asked about that
    /// session's (`api::SIDE_ASK`, `api::SIDE_GET`, `api::SIDE_PAST`, `api::SIDE_CLOSE`) and says
    /// it knows `SIDES`: the same as the sender's own windows are told, in the same order.
    Side(crate::api::Side),
    /// A terminal's screen as it changes, for a device watching it (`api::TERMINAL_WATCH`) that
    /// says it knows `TERMINALS`: a whole frame first, then what changed since the last sent.
    Terminal(crate::terminal::Frame),
    /// A listening heard at one Mac for a session on another (`ears::Ears`): what the first heard,
    /// and what the second's windows are shown of it, in order with what's asked and answered on
    /// the connection. Only to a Mac that says it knows `EARS`.
    Ears(crate::ears::Ears),
    /// A message from a newer device that this one doesn't know. It's skipped; devices from before
    /// this ended the connection on one, so new messages go only to devices that say they know them.
    #[serde(other)]
    Unknown,
}

/// A Mac: it has a board, sends it to the devices it's linked with, and answers their requests.
pub const MAC: &str = "mac";
/// A phone or a tablet running an app that only watches (client.rs): no board, answers nothing,
/// and it dials the devices it's linked with itself, while it's open.
pub const PHONE: &str = "phone";
pub const TABLET: &str = "tablet";

/// What this build knows beyond version 1, as its hello says: `Have` (resuming a feed where the
/// last one left off), watching sessions' replies (`api::SESSION_WATCH`, `Msg::Stream`),
/// Cursor's sessions and accounts (`Harness::Cursor`), which a build from before can't read: one
/// in a message would lose it the whole message, so a device that doesn't say it gets none; and
/// the sender's PR list in its feed (`FeedMsg::prs`, `pr::PrCard`), sent only to a device that
/// says `PRS`. `PR_DRAFTS` is a Mac's word that a review asked of it submits your draft review
/// only when it's the one the asking device showed (`params::PrReview::draft`); a device asks a
/// Mac to review only when it says so, since one from before submits whatever draft is there.
/// `EMBLEM_PICTURES` says its windows draw a session's emblem as an emoji or a picture
/// (`Emblem`); a device that doesn't say it gets none, since the builds before read an emblem
/// only as an icon on colors and would lose the whole message over one. `PEER_ITEMS` says its windows show another session's message in a
/// conversation as an item of its own (`api::Item`'s `peer`, whole, with who sent it); a device
/// that doesn't say it gets the note the builds before sent in its place, the message's first
/// line under who it's from, since one from before would show it as the agent's own words.
/// `SCHEDULES` says it keeps the schedules your machines share (`FeedMsg::schedules`,
/// `schedules::Shared`): only a device that says it is sent them. `SIDES` says it takes a
/// session's side conversations as they change (`Msg::Side`) once it has asked about them.
/// `SIDE_FROM` is a Mac's word that a side question naming the one a window reads
/// (`params::Side::from`) goes on in that one; a device asks one with `from` only when it says
/// so, since one from before asks the open one or a new copy that knows none of it. `SIDE_FORK`
/// is a Mac's word that a fork naming a side conversation (`params::Fork::side`) tells the copy
/// what was said there; a device asks one with `side` only when it says so, since one from before
/// forks without it. `SCHEDULES_ONCE` says a machine keeps a shared schedule's `once` and
/// `finishedAt` (the engine's schedules/mod.rs `Schedule`), so it stops one after its first run: a
/// machine that doesn't say it is sent none that runs once, and told any copy it had is gone
/// (`schedules::for_peer`), since a build from before drops them and runs it on every trigger.
/// `SCHEDULES_COMMAND` says a machine runs command-only schedules (`To::Command`, `Outcome::Ran`):
/// one from before can't read `to: "command"`, so it is sent none and told any copy it had before
/// the switch is gone (`schedules::for_peer`).
/// `SCHEDULES_SPARE` says a machine runs schedules on spare usage (`when.kind` `spare`: once an
/// account has much of its weekly or monthly limit left as that limit is about to reset): one from
/// before can't read the kind, so it is sent none and told any copy it had before the switch is
/// gone (`schedules::for_peer`), which it would otherwise go on running as it was.
/// `SCHEDULES_ASK` says a machine runs none of a shared schedule's shell commands while they wait
/// for you to allow them (`commandAsk`): one from before would pass the field over and run them, so
/// it is sent none that waits and told any copy it had is gone (`schedules::for_peer`), until you
/// allow it.
/// `SESSIONS`
/// says its copy of a feed takes a changed lane with only the sessions that changed in it and
/// every session's key in order (`FeedMsg::keys`); a device that doesn't say it gets the whole
/// lane, as the builds before read it. `ASIDE` says it reads Aside's sessions and accounts
/// (`Harness::Aside`), which a build from before can't read. `ARCHIVED` says this device reads
/// archived sessions on demand (`api::ARCHIVED_SESSIONS`), so the sender keeps archived rows off
/// `FeedMsg::lanes` and sends per-lane counts (`FeedMsg::archived_counts`) instead; a device that
/// doesn't say it still receives archived sessions inline in `FeedMsg::lanes`. `BOTS` says it
/// keeps the sender's bots (`FeedMsg::bots`, `bots::BotCard`): only a device that says it is sent
/// them. The requests about a bot (`api::BOT_CONVERSATION`, `api::BOT_SEND`, `api::BOT_ANSWER`)
/// came with it: a Mac from before refuses them as requests it doesn't know. `BOT_ASKS` says it
/// reads multi-question / multi-open bot asks (`BotCard::asks`, `BotEntryKind::Dismiss`, and
/// structured `BotEntry` / `BotAsk` / `BotAnswer` fields): a device that doesn't say it gets
/// `BotEntryKind::Dismiss` entries omitted and fallback `text`/`choices` filled on `ask` entries
/// when reading `api::BOT_CONVERSATION`. `TERMINALS` says it reads a terminal's frames
/// (`Msg::Terminal`) and, from a Mac, that it answers the requests about its terminals
/// (`api::SESSION_TERMINALS`, `api::TERMINAL_WATCH`, `api::TERMINAL_INPUT`, `api::TERMINAL_OPEN`,
/// `api::TERMINAL_RESIZE`): a device asks only a Mac that says it.
pub const HAVE: &str = "have";
pub const WATCH: &str = "watch";
pub const CURSOR: &str = "cursor";
pub const ASIDE: &str = "aside";
pub const PRS: &str = "prs";
pub const PR_DRAFTS: &str = "pr-drafts";
pub const EMBLEM_PICTURES: &str = "emblem-pictures";
pub const PEER_ITEMS: &str = "peer-items";
pub const SCHEDULES: &str = "schedules";
pub const SIDES: &str = "sides";
pub const SIDE_FROM: &str = "side-from";
pub const SIDE_FORK: &str = "side-fork";
/// Understands the point a conversation fork must stop at. Older peers copy all of it.
pub const FORK_POINT: &str = "fork-point";
/// Supports stopping, steering (sending immediately), and unqueueing side conversation turns
/// (`api::SIDE_STOP`, `api::SIDE_UNQUEUE`, `api::SIDE_STEER`, and `params::Side::now`).
pub const SIDE_CONTROLS: &str = "side-controls";
pub const SESSIONS: &str = "sessions";
pub const SCHEDULES_ONCE: &str = "schedules-once";
pub const SCHEDULES_COMMAND: &str = "schedules-command";
pub const SCHEDULES_SPARE: &str = "schedules-spare";
pub const SCHEDULES_ASK: &str = "schedules-ask-1";
pub const ARCHIVED: &str = "archived";
/// Supports the extended `ArchivedQuery` ranking/project hints (`preferred_lane_ids`,
/// `lane_projects`, and `sort_by`).
/// Retire after v0.40: kept in `KNOWS` only so unreleased v0.40 dev peers skip local reduction.
pub const ARCHIVED_HINTS: &str = "archived-hints";
pub const BOTS: &str = "bots";
pub const BOT_ASKS: &str = "bot-asks";
/// Reads what a bot said along a turn of yours (`bots::BotEntry::along`): a device that doesn't say
/// it is sent the answers as plain replies and none of the updates, which it would show as replies.
pub const BOT_ALONG: &str = "bot-along";
/// This machine answers a phone's todo-list and todo-change requests.
pub const TODO_LIST: &str = "todo-list";
pub const TERMINALS: &str = "terminals";
/// A Mac's word that another of your Macs' windows may use its terminals as your phone does:
/// type into them, open, size, read and close them (`api::TERMINAL_INPUT`, `api::TERMINAL_OPEN`,
/// `api::TERMINAL_RESIZE`, `api::TERMINAL_READ`, `api::TERMINAL_CLOSE`), with remote control on
/// there; and that its own `codealong` command never asks those of another device, where an agent
/// may have typed it. So a Mac takes them only from a Mac that says it too, and asks them only of
/// one that does. A phone doesn't say it: what it asks is its user's own.
pub const MAC_TERMINALS: &str = "mac-terminals";
/// A Mac's word that another of your Macs' windows may run commands for its sessions
/// (`api::SESSION_RUN`) and allow its `Run in your terminal` prompts (`api::SESSION_ANSWER` for a
/// terminal run id with `allow`), with remote control on there; and that its own `codealong`
/// command never asks those of another device, where an agent may have typed it. So a Mac takes
/// them only from a Mac that says it too, and asks them only of one that does. A phone doesn't
/// say it: what it asks is its user's own.
pub const MAC_RUN: &str = "mac-run";
/// A Mac's word that another of your Macs' windows may toggle Accept all for its hosted sessions
/// (`api::SESSION_ACCEPT_ALL`), with remote control on there; and that its own `codealong` command
/// never asks it of another device, where an agent may have typed it. So a Mac takes it only from
/// a Mac that says it too, and asks it only of one that does. A phone doesn't say it: what it asks
/// is its user's own.
pub const MAC_ACCEPT_ALL: &str = "mac-accept-all";
/// A device's word that it puts a session it goes on with in the mode asked for
/// (`api::ResumeIn::mode`). One from before would resume it in another without a word, which may
/// be one that asks about nothing.
pub const RESUME_MODE: &str = "resume-mode";
/// A Mac's word that `byWindow` in a read it asks for (the engine's actions.rs `BY_WINDOW`) is its
/// windows' alone: its own `codealong` command never sends it, where an agent may have typed it. So
/// a Mac goes by it only from one that says this: a build from before passes on whatever params its
/// command is given by hand (`codealong devices ask`). A phone doesn't say it: what it asks is its
/// user's own.
pub const MAC_READS: &str = "mac-reads";
pub const DELEGATION: &str = "delegation";
/// A Mac's word that `letOut` in an `api::AGENT_MESSAGE` it sends is its user's alone: they read that
/// message and let it out of a boundary there (the engine's letout/there.rs), and its `codealong`
/// command never says so, where an agent may have typed it. So a Mac takes such a message into a
/// boundary of its own only from one that says this. It also answers `api::SESSION_BOUNDARY`. One from
/// before turns down any agent's message to a session in its boundaries.
pub const LET_OUT: &str = "let-out-1";
pub const BOT_HOME: &str = "bot-home";
/// A Mac's word that its `api::BOT_HOME` answers a linked window's read and guarded edit of a
/// bot's settings (bots/home.rs `Action::Settings`): one from before reads only moves and wake
/// schedules, and refuses the rest as a request it can't parse.
pub const BOT_SETTINGS: &str = "bot-settings-1";
/// A Mac's word that its `api::BOT_HOME` answers a linked window's read of a bot's notes
/// (bots/home.rs `Action::Notes`): one from before refuses it as a request it can't parse.
pub const BOT_NOTES: &str = "bot-notes-1";
/// A Mac's word that a linked window may archive or delete a bot of its (`api::BOT_HOME`,
/// bots/home.rs `Action::Archive`, `Action::Remove`): one from before refuses either as a request
/// it can't parse.
pub const BOT_PUT_AWAY: &str = "bot-put-away-1";
/// A Mac's word that its `Bot` and `api::BOT_HOME` preserve a bot's quick-panel `takes` routing
/// note across linked settings edits and bot moves: one from before ignores the unknown field and
/// would silently drop it.
pub const BOT_TAKES: &str = "bot-takes-1";
/// It knows Loud, of a session (`api::SESSION_LOUD`) and of a bot (`bots::Heard`): a phone offers it
/// only there, and an edit of a bot's settings that says the bot is Quiet or Loud goes only to one
/// that does, which would drop it otherwise.
pub const HEARD: &str = "heard-1";
/// A Mac's word that its `api::BOT_DESKTOP` accepts starting or registering a quick-panel helper
/// session under a bot across linked machines (`StartHelper`, `RegisterHelper`).
pub const BOT_START_UNDER: &str = "bot-start-under-1";
/// A Mac's word that its `api::BOT_DESKTOP` accepts archiving idle sessions offered on a bot's ask
/// (`ArchiveAsk`, bots/archive.rs `pick_in`) at a linked window's click, and that its own
/// `codealong` command never asks for it.
pub const BOT_ARCHIVE: &str = "bot-archive-1";
/// A Mac's word that it takes your phone's answers to what a PR asks you (`api::PR_ANSWER`,
/// `api::PR_QUESTIONS_AWAY`) and its archiving what a bot's ask offers (`api::BOT_ASK_ARCHIVE`): one
/// from before has no such requests.
pub const PHONE_ASKS: &str = "phone-asks-1";
/// A Mac's word that your phone can merge the PR a bot's ask offers there (`api::BOT_ASK_MERGE`): one
/// from before has no such request.
pub const PHONE_MERGES: &str = "phone-merges-1";
pub const REPLICA: &str = "desktop-replica-1";
pub const DASHBOARDS: &str = "dashboard-replication-1";
pub const TEAM_LINK: &str = "project-computer-1";
pub const LEDGER_REPORT: &str = "ledger-report-1";
/// A machine's word that it answers `api::MACHINE_PULSE` and `api::MACHINE_PULSE_CARD`: one from
/// before has no such requests.
pub const MACHINE_PULSE: &str = "machine-pulse-1";
/// A Mac's word that it answers `api::SENT_FILE` for a picture an agent's reply shows, named by
/// the path the reply writes (`params::SentFile::path`): a device asks one by path only when it
/// says so, since one from before reads only `file` and finds none.
pub const SENT_PICTURES: &str = "sent-pictures";
/// This machine checks a local asset against the HTML page the session handed over.
/// Earlier versions ignore `asset` and would send the HTML itself.
pub const HTML_ASSETS: &str = "html-assets-1";
/// A Mac's word that it lists what its sessions presented and answers for the files they name
/// (`api::SESSION_FILES`, `api::SESSION_FILE_STAT`, `api::SESSION_FOLDER_LIST`), and that its
/// `api::SENT_FILE` reads `entry` and `asked`: one from before ignores those two, so it's never
/// sent them.
pub const SESSION_FILES: &str = "session-files-1";
/// A Mac's word that it answers `api::SESSION_FOLDER_TREE`: one from before has no such request.
/// Retire with `SESSION_FILES`, once no linked Mac is without this.
pub const FOLDER_TREE: &str = "folder-tree-1";
/// A Mac's word that it finds the files in what its bots said (`api::BOT_SAID`): one from before
/// looks for them in a session's record, which hasn't got them.
pub const BOT_SAID: &str = "bot-said-1";
pub const PERSONAL_TODOS: &str = "personal-todos-1";
/// A Mac's word that its sessions can listen with another Mac's ear, and it can lend its own
/// (`api::SESSION_LISTEN`, `api::EAR_START`, `api::EAR_STOP`, `api::LISTENING_TAIL`,
/// `Msg::Ears`): a Mac asks those only of one that says it, and sends it `Msg::Ears` only then.
pub const EARS: &str = "ears-1";
/// A Mac's word that its sessions can talk with you (`listen::Role::Talk`, asked 2026-12-21):
/// one from before reads `api::SESSION_LISTEN`'s role `talk` as no role it knows and refuses the
/// whole request, so a talk is asked only of a Mac that says it; the meeting roles need `EARS`.
pub const LISTEN_TALK: &str = "listen-talk-1";
/// A Mac's word that its sessions can listen with a phone's ear (`api::SESSION_LISTEN` asked by a
/// phone, with only its microphone): one from before says a session hears only with a Mac's.
pub const PHONE_EARS: &str = "phone-ears-1";
/// A Mac's word that a phone can call its sessions and its bots (`api::CALL_PLAN`, `api::CALL_START`,
/// `api::CALL_NOW`, `api::CALL_END`): one from before has no such requests.
pub const PHONE_CALLS: &str = "phone-calls-1";
/// A Mac's word that another Mac's windows can call its sessions and its bots, as a phone can
/// (`PHONE_CALLS`), and that only its own windows ask that of another: its `codealong` command never
/// does, where an agent may have typed it. So a Mac takes a call only from a Mac that says it, and
/// asks for one only of a Mac that does: one from before turns away any but a phone's.
pub const MAC_CALLS: &str = "mac-calls-1";
/// A Mac's word that it can talk with you about everything that waits on you (`calls::QUEUE` in place
/// of a session's key, `api::CALL_QUEUE`): one from before says that session isn't on its board.
pub const QUEUE_TALK: &str = "queue-talk-1";
/// A phone's word that it hears for a Mac's listening (`api::EAR_START`, `api::EAR_STOP`,
/// `Msg::Ears`), which its app says by handing its client an ear (`client::Client::hears`). Phones
/// from before say `EARS` with the rest of what they know, and hear nothing.
pub const HEARS: &str = "phone-hears-1";
/// A Mac's word that it tells your phone itself what asks you something there, once the phone says
/// where (`api::NOTIFY_ME`): one from before has no such request.
pub const PHONE_NOTICES: &str = "phone-notices-1";
/// A Mac's word that it settles the six digits of an ask to link as digits.rs has it. A Mac asks that way
/// only one that says it, and an ask from before, without `LinkAsk`'s `commit`, is answered no: an
/// older Mac is linked once it's updated, or with a link code (asked 2027-01-01). A phone links
/// with a link code alone, and doesn't say it.
pub const LINK_DIGITS: &str = "link-digits-1";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum PersonalTodos {
    Subscribe(bool),
    Snapshot(String),
}

pub const KNOWS: [&str; 62] = [LINK_DIGITS, RESUME_MODE, SCHEDULES_ASK, PHONE_NOTICES, PHONE_ASKS, PHONE_MERGES, SESSION_FILES, FOLDER_TREE, BOT_SAID, HTML_ASSETS, EARS, LISTEN_TALK, PHONE_EARS, PHONE_CALLS, MAC_CALLS, QUEUE_TALK, PERSONAL_TODOS, SENT_PICTURES, TEAM_LINK, LEDGER_REPORT, MACHINE_PULSE, DASHBOARDS, REPLICA, BOT_HOME, BOT_SETTINGS, BOT_NOTES, BOT_PUT_AWAY, BOT_TAKES, HEARD, BOT_START_UNDER, BOT_ARCHIVE, DELEGATION, LET_OUT, HAVE, WATCH, CURSOR, ASIDE, PRS, PR_DRAFTS, EMBLEM_PICTURES, PEER_ITEMS, SCHEDULES, SIDES, SIDE_FROM, SIDE_FORK, FORK_POINT, SIDE_CONTROLS, SESSIONS, SCHEDULES_ONCE, SCHEDULES_COMMAND, SCHEDULES_SPARE, ARCHIVED, ARCHIVED_HINTS, BOTS, BOT_ASKS, BOT_ALONG, TODO_LIST, TERMINALS, MAC_TERMINALS, MAC_RUN, MAC_ACCEPT_ALL, MAC_READS];

/// Whether a device of this kind only watches.
pub fn watches(kind: Option<&str>) -> bool {
    matches!(kind, Some(PHONE | TABLET))
}

impl Msg {
    pub fn line(&self) -> String {
        let mut s = serde_json::to_string(self).unwrap_or_else(|_| r#"{"t":"ping"}"#.to_string());
        s.push('\n');
        s
    }
}

/// A message read off the wire, or why the connection is done.
pub fn read_msg(r: &mut impl BufRead) -> io::Result<Option<Msg>> {
    loop {
        let Some(line) = read_line(r, MAX_LINE)? else { return Ok(None) };
        if line.trim().is_empty() {
            continue;
        }
        return serde_json::from_str(&line).map(Some).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("That isn't a message Codealong knows: {e}")));
    }
}

/// One line without its newline, or None at the end. A line longer than `max` is an error, so
/// nothing reads without end.
pub fn read_line(r: &mut impl BufRead, max: usize) -> io::Result<Option<String>> {
    let mut buf = Vec::new();
    loop {
        let (done, used) = {
            let available = match r.fill_buf() {
                Ok(b) => b,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            if available.is_empty() {
                return if buf.is_empty() { Ok(None) } else { Err(io::Error::new(io::ErrorKind::UnexpectedEof, "The line ended early.")) };
            }
            match memchr::memchr(b'\n', available) {
                Some(i) => {
                    buf.extend_from_slice(&available[..i]);
                    (true, i + 1)
                }
                None => {
                    buf.extend_from_slice(available);
                    (false, available.len())
                }
            }
        };
        r.consume(used);
        if buf.len() > max {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "A message was too long."));
        }
        if done {
            return String::from_utf8(buf).map(Some).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "A message wasn't text."));
        }
    }
}

/// 32 bytes from the system's secure random source, as hex: a key made fresh and thrown away
/// is exactly that, without another dependency.
pub fn nonce() -> String {
    HEXLOWER.encode(&SecretKey::generate().to_bytes())
}

pub fn key_hex(key: &PublicKey) -> String {
    HEXLOWER.encode(key.as_bytes())
}

pub fn parse_key(s: &str) -> Result<PublicKey> {
    s.trim().parse::<PublicKey>().map_err(|_| anyhow!("That isn't a device key."))
}

/// A device's short id: the first five bytes of its key, as hex. Session and lane keys from
/// another device carry it (`@<short>:<key>`); it's unique enough among one person's devices, and
/// trust always goes by the whole key.
pub fn short(key: &PublicKey) -> String {
    key.fmt_short().to_string()
}

/// What the nonce of a hello starts with in a build whose proofs name the connection's ends. It's
/// here and not a word in `knows` because the nonce is what the other side signs: both sides have the
/// same one, or the proof doesn't check out.
const NAMES_ENDS: [u8; 8] = *b"ca-ends1";

/// The nonce a hello carries: the mark above, then 24 fresh bytes.
pub fn hello_nonce() -> String {
    let fresh = SecretKey::generate().to_bytes();
    HEXLOWER.encode(&[&NAMES_ENDS[..], &fresh[NAMES_ENDS.len()..]].concat())
}

/// Whether the device whose hello had this nonce names the connection's ends in its proofs.
pub fn names_ends(nonce: &str) -> bool {
    decode_nonce(nonce).is_ok_and(|n| n.starts_with(&NAMES_ENDS))
}

/// The ends both proofs of a connection name, from the nonce in the other side's hello: a TCP
/// connection's own. None through iroh, which has proved both keys by then, and with a build from
/// before proofs named them (0.69.0 and earlier), which signs the nonce and the keys alone. `does`
/// says the other device has named them before (the engine keeps that with its link): then only a
/// proof that does is asked of it or given to it.
pub fn proof_ends(ends: Option<Ends>, their_nonce: &str, does: bool) -> Result<Option<Ends>> {
    if ends.is_none() || names_ends(their_nonce) {
        return Ok(ends);
    }
    if does {
        bail!("It connected as an older Codealong does, and it has been on a newer one. Update Codealong there, or unlink it here and link it again.");
    }
    // Retire once no linked Mac runs 0.69.0 or earlier: a hello over TCP that isn't marked is then
    // refused, and `does` and the engine's `Linked::names_ends` go. iroh's proofs stay as they are.
    Ok(None)
}

/// What a proof signs: a label, the nonce the verifier made, the signer's key and the verifier's,
/// then the signer's end of the connection and the verifier's. A signature made for one
/// connection or one pair of devices is worth nothing on another.
fn proof_message(nonce: &[u8], signer: &PublicKey, verifier: &PublicKey, ends: Option<(SocketAddr, SocketAddr)>) -> Vec<u8> {
    let mut m = if ends.is_some() { b"codealong-peer-proof-v2" } else { b"codealong-peer-proof-v1" }.to_vec();
    m.extend_from_slice(nonce);
    m.extend_from_slice(signer.as_bytes());
    m.extend_from_slice(verifier.as_bytes());
    if let Some((signers, verifiers)) = ends {
        m.extend_from_slice(&end_bytes(signers));
        m.extend_from_slice(&end_bytes(verifiers));
    }
    m
}

/// An address and its port, as the same 18 bytes however a system writes it: an IPv4 address is
/// also an IPv6 one on a socket that takes both.
fn end_bytes(end: SocketAddr) -> [u8; 18] {
    let ip = match end.ip().to_canonical() {
        IpAddr::V4(ip) => ip.to_ipv6_mapped(),
        IpAddr::V6(ip) => ip,
    };
    let mut b = [0; 18];
    b[..16].copy_from_slice(&ip.octets());
    b[16..].copy_from_slice(&end.port().to_be_bytes());
    b
}

/// Signs the other side's nonce, with the connection's ends as `proof_ends` has them.
pub fn prove(mine: &SecretKey, their_nonce: &str, theirs: &PublicKey, ends: Option<Ends>) -> Result<String> {
    let nonce = decode_nonce(their_nonce)?;
    let sig = mine.sign(&proof_message(&nonce, &mine.public(), theirs, ends.map(|e| (e.here, e.there))));
    Ok(HEXLOWER.encode(&sig.to_bytes()))
}

/// Checks the other side's proof: its signature over the nonce this side sent and the connection's
/// ends, as `proof_ends` has them.
pub fn check_proof(theirs: &PublicKey, sig: &str, my_nonce: &str, mine: &PublicKey, ends: Option<Ends>) -> Result<()> {
    let nonce = decode_nonce(my_nonce)?;
    let bytes = HEXLOWER.decode(sig.trim().as_bytes()).map_err(|_| anyhow!("The proof isn't hex."))?;
    let bytes: [u8; 64] = bytes.try_into().map_err(|_| anyhow!("The proof is the wrong length."))?;
    let signed = proof_message(&nonce, theirs, mine, ends.map(|e| (e.there, e.here)));
    theirs.verify(&signed, &Signature::from_bytes(&bytes)).map_err(|_| anyhow!("The other device couldn't prove it holds its key on this connection."))
}

fn decode_nonce(s: &str) -> Result<Vec<u8>> {
    let n = HEXLOWER.decode(s.trim().as_bytes()).map_err(|_| anyhow!("The nonce isn't hex."))?;
    if n.len() != 32 {
        bail!("The nonce is the wrong length.");
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip_as_lines() {
        let msgs = [
            Msg::Hello { v: 1, key: "ab".into(), name: "Mac mini".into(), app: "0.1.0".into(), nonce: "00".into(), kind: None, knows: vec![] },
            Msg::Hello { v: 1, key: "cd".into(), name: "iPhone".into(), app: "0.1.0".into(), nonce: "01".into(), kind: Some(PHONE.into()), knows: KNOWS.map(String::from).to_vec() },
            Msg::Have { lanes: HashMap::from([("/a".to_string(), 7u64)]) },
            Msg::Stream(crate::api::Stream { key: "claude:claude:9f".into(), text: "Looking at".into(), tool: None }),
            Msg::Side(crate::api::Side { id: "1-1".into(), key: "claude:claude:9f".into(), turns: vec![crate::api::SideTurn { question: "Why?".into(), answer: "Because".into(), ..Default::default() }], running: true, ..Default::default() }),
            Msg::Terminal(crate::terminal::Frame { id: "t-1".into(), seq: 3, cols: 80, rows: 24, full: true, lines: vec![crate::terminal::Line { y: 0, runs: vec![crate::terminal::Run { x: 0, look: 0, cells: vec!["$".into()] }] }], looks: vec![Default::default()], ..Default::default() }),
            Msg::Req { id: 7, method: "search".into(), params: serde_json::json!({"words": ["webhook"]}) },
            Msg::Res { id: 7, ok: false, result: None, error: Some("no".into()) },
            Msg::LinkAsk { secret: None, commit: Some("ab".into()) },
            Msg::LinkStep { step: LinkStep::Commit("cd".into()) },
            Msg::LinkStep { step: LinkStep::Asking("01".into()) },
            Msg::LinkStep { step: LinkStep::Asked("02".into()) },
            Msg::Standing { linked: true },
            Msg::Unlinked,
        ];
        for m in msgs {
            let line = m.line();
            assert!(line.ends_with('\n') && !line[..line.len() - 1].contains('\n'), "{line}");
            let back: Msg = serde_json::from_str(line.trim()).unwrap();
            assert_eq!(serde_json::to_value(&back).unwrap(), serde_json::to_value(&m).unwrap());
        }
        // An ask with a link code is the same line as before the digits had steps.
        assert_eq!(Msg::LinkAsk { secret: Some("5e".into()), commit: None }.line(), "{\"t\":\"link-ask\",\"secret\":\"5e\"}\n");
        assert!(Msg::LinkAnswer { accepted: true }.line().contains(r#""t":"link-answer""#));
        assert!(Msg::Ping.line().contains(r#"{"t":"ping"}"#));
    }

    #[test]
    fn messages_from_newer_devices_are_skipped() {
        let mut r = std::io::BufReader::new("{\"t\":\"hologram\",\"key\":\"k\"}\n{\"t\":\"ping\"}\n".as_bytes());
        assert!(matches!(read_msg(&mut r).unwrap(), Some(Msg::Unknown)));
        assert!(matches!(read_msg(&mut r).unwrap(), Some(Msg::Ping)));
        // A hello from before kinds is a Mac's.
        let old: Msg = serde_json::from_str(r#"{"t":"hello","v":1,"key":"ab","name":"Mini","app":"0.1.0","nonce":"00"}"#).unwrap();
        assert!(matches!(old, Msg::Hello { kind: None, .. }));
        assert!(watches(Some(PHONE)) && watches(Some(TABLET)) && !watches(Some(MAC)) && !watches(None) && !watches(Some("linux")));
    }

    /// The two sides' view of one connection, from their ports on a tailnet.
    fn ends(a: &str, b: &str) -> (Option<Ends>, Option<Ends>) {
        let (a, b): (SocketAddr, SocketAddr) = (a.parse().unwrap(), b.parse().unwrap());
        (Some(Ends { here: a, there: b }), Some(Ends { here: b, there: a }))
    }

    #[test]
    fn proofs_hold_only_for_their_own_pair_nonce_and_connection() {
        let (a, b, c) = (SecretKey::generate(), SecretKey::generate(), SecretKey::generate());
        let nonce_b = hello_nonce();
        let (at_a, at_b) = ends("100.64.0.1:50100", "100.64.0.2:7433");
        // A proves itself to B by signing B's nonce and the connection's ends.
        let sig = prove(&a, &nonce_b, &b.public(), at_a).unwrap();
        check_proof(&a.public(), &sig, &nonce_b, &b.public(), at_b).unwrap();
        // Checked against another verifier, nonce or key, it fails.
        assert!(check_proof(&a.public(), &sig, &nonce_b, &c.public(), at_b).is_err());
        assert!(check_proof(&a.public(), &sig, &hello_nonce(), &b.public(), at_b).is_err());
        assert!(check_proof(&c.public(), &sig, &nonce_b, &b.public(), at_b).is_err());
        assert!(check_proof(&a.public(), "zz", &nonce_b, &b.public(), at_b).is_err());
        // And on any other connection: from another machine, from another port of the same one, to
        // another of B's ports, or with its ends the other way round.
        for (from, to) in [("100.64.0.3:50100", "100.64.0.2:7433"), ("100.64.0.1:50101", "100.64.0.2:7433"), ("100.64.0.1:50100", "100.64.0.2:7434"), ("100.64.0.2:7433", "100.64.0.1:50100")] {
            assert!(check_proof(&a.public(), &sig, &nonce_b, &b.public(), ends(from, to).1).is_err(), "{from} to {to}");
        }
        assert!(check_proof(&a.public(), &sig, &nonce_b, &b.public(), None).is_err());
        // One without the ends isn't taken for one with them.
        let without = prove(&a, &nonce_b, &b.public(), None).unwrap();
        check_proof(&a.public(), &without, &nonce_b, &b.public(), None).unwrap();
        assert!(check_proof(&a.public(), &without, &nonce_b, &b.public(), at_b).is_err());
        // The same end, as a socket that takes IPv6 too writes an IPv4 address.
        check_proof(&a.public(), &sig, &nonce_b, &b.public(), ends("[::ffff:100.64.0.1]:50100", "100.64.0.2:7433").1).unwrap();
    }

    #[test]
    fn a_proof_names_the_ends_unless_iroh_or_an_older_build_is_on_the_other_side() {
        let (on, _) = ends("100.64.0.1:50100", "100.64.0.2:7433");
        let (newer, older) = (hello_nonce(), nonce());
        assert!(names_ends(&newer) && !names_ends(&older) && !names_ends("zz"));
        assert_ne!(newer, hello_nonce());
        assert_eq!(decode_nonce(&newer).unwrap().len(), 32, "a build from before reads it as any nonce");
        assert_eq!(proof_ends(on, &newer, false).unwrap(), on);
        assert_eq!(proof_ends(on, &newer, true).unwrap(), on);
        assert_eq!(proof_ends(on, &older, false).unwrap(), None);
        assert!(proof_ends(on, &older, true).is_err(), "it has named them before");
        for (nonce, does) in [(&newer, false), (&newer, true), (&older, false), (&older, true)] {
            assert_eq!(proof_ends(None, nonce, does).unwrap(), None, "iroh proved both keys");
        }
    }

    #[test]
    fn keys_print_and_parse_back() {
        let k = SecretKey::generate().public();
        assert_eq!(parse_key(&key_hex(&k)).unwrap(), k);
        assert_eq!(short(&k).len(), 10);
        assert!(parse_key("nope").is_err());
    }

    #[test]
    fn lines_have_a_limit() {
        let text = format!("{}\n{{\"t\":\"ping\"}}\n", "x".repeat(100));
        let mut r = std::io::BufReader::with_capacity(8, text.as_bytes());
        assert!(read_line(&mut r, 50).is_err());
        let mut r = std::io::BufReader::with_capacity(8, "{\"t\":\"ping\"}\n\n{\"t\":\"pong\"}".as_bytes());
        assert!(matches!(read_msg(&mut r).unwrap(), Some(Msg::Ping)));
        // The last line has no newline: the connection ended mid-message.
        assert!(read_msg(&mut r).is_err());
    }
}
