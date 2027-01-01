//! What was said in its sessions, for search and analytics. Asked by search.rs, turns.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{Base, Said};
use crate::config::AccountCfg;

/// What was said in its sessions, for search and analytics.
pub trait Search: Base {
    /// An account's session records that are files of lines, each with its session's key and
    /// when it last wrote: search reads them whole once, then on from where it stopped.
    fn search_files(&self, _account: &AccountCfg, _since: i64) -> Vec<(PathBuf, String, i64)> {
        Vec::new()
    }

    /// The prose on one line of such a record, if it has any: when, whether it's yours, and
    /// the text. Tool calls and their output stay out: they're most of a record and would match
    /// nearly anything, so a line that can hold no prose is passed over before it's parsed.
    fn prose(&self, _line: &[u8]) -> Option<(i64, bool, String)> {
        None
    }

    /// Its records of what came in to each session, for turns.rs: files of lines that only
    /// grow, written since `since`, each with its session's key. The ones search reads, unless
    /// the harness keeps some of its sessions' records where search doesn't look.
    fn turn_files(&self, account: &AccountCfg, since: i64) -> Vec<(PathBuf, String)> {
        self.search_files(account, since).into_iter().map(|(path, key, _)| (path, key)).collect()
    }

    /// What one line of a record `turn_files` lists says came in to its session from outside
    /// its agent, and who from, for turns.rs; `state` carries what earlier lines said (what the
    /// agent last said, a stop, a turn under way) from line to line and from one read to the
    /// next. Without a reader of its own a harness is read through its `prose`, where the line
    /// Codealong leads a message with tells an agent's and its own from yours
    /// (`turns::from_prose`).
    fn turn_step(&self, line: &[u8], state: &mut State) -> Option<Came> {
        let (at, you, text) = self.prose(line)?;
        from_prose(state, at, you, &text)
    }

    /// What was said, in sessions active since `since`, in the messages written after
    /// `after`, where the harness keeps them in a database rather than files.
    fn said(&self, _account: &AccountCfg, _since: i64, _after: i64) -> Vec<Said> {
        Vec::new()
    }

    /// What was said in the messages written after `after`, each message once, for turns.rs:
    /// `said` over every session, unless the harness keeps a message in more than one place (a
    /// fork's copies), where it's the session's that had it first.
    fn said_once(&self, account: &AccountCfg, after: i64) -> Vec<Said> {
        self.said(account, 0, after)
    }
}

/// How much of the end of what the agent said is kept: what the next prompt of yours answers.
pub const BEFORE_MOST: usize = 1500;

/// Who something that came in was from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// You typed it, in the session's terminal or app or in Codealong.
    You,
    /// Another session's agent sent it.
    Agent,
    /// Codealong sent it by itself, as you set it up to.
    Codealong,
    /// The session's own doing: a background task reporting back, a wakeup it set, a loop's tick.
    Itself,
}

impl Source {
    pub fn word(self) -> &'static str {
        match self {
            Source::You => "you",
            Source::Agent => "agent",
            Source::Codealong => "codealong",
            Source::Itself => "itself",
        }
    }

    pub fn from_word(word: &str) -> Option<Source> {
        [Source::You, Source::Agent, Source::Codealong, Source::Itself].into_iter().find(|s| s.word() == word)
    }
}

/// What an answer to a question the agent put to you picked of what it offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picked {
    /// The first choice, which is the one an agent recommends when it recommends one.
    First,
    /// Another of the choices.
    Offered,
    /// Words of your own.
    Own,
}

impl Picked {
    pub fn word(self) -> &'static str {
        match self {
            Picked::First => "first",
            Picked::Offered => "offered",
            Picked::Own => "own",
        }
    }
}

/// Something that came in to a session, as its record has it (`Adapter::turn_step`).
#[derive(Clone, Debug, PartialEq)]
pub struct Came {
    /// The harness's own name for it, the same in every record that copies it.
    pub id: String,
    pub at: i64,
    pub source: Source,
    /// `prompt` (typed), `message` (sent by a session or Codealong), `answer` (to a question the
    /// agent asked), `task` (a background task or subagent reporting back) or `wakeup`.
    pub kind: &'static str,
    /// The session an agent's message came from: its key where the record gives it, else its name.
    pub sender: Option<String>,
    /// It came while the agent worked, into the turn it was taking.
    pub mid: bool,
    /// What it said, without the line Codealong leads a message with.
    pub text: String,
    pub picked: Option<Picked>,
}

/// What a record's earlier lines said, carried from line to line and from one read to the next.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct State {
    /// The file's session, from the listing each read.
    #[serde(skip)]
    pub session: String,
    /// The end of what the agent last said: what the next prompt of yours answers.
    #[serde(default)]
    pub said: String,
    /// You stopped its turn since anything last came in.
    #[serde(default)]
    pub stopped: bool,
    /// The next prompt is a wakeup's, not yours, where the record marks that on a line before it.
    #[serde(default)]
    pub wakeup: bool,
    /// A turn is running, where the record says when one starts and ends.
    #[serde(default)]
    pub open: bool,
    /// How many things have come in.
    #[serde(default)]
    pub n: u64,
    /// The prompts of the turn that's running, hashed: a record that writes one twice.
    #[serde(default)]
    pub seen: Vec<u64>,
    /// The record is a subagent's: what comes in there is its parent agent's doing.
    #[serde(default)]
    pub sub: bool,
    /// When the last thing with a time of its own came in, for a record whose lines don't all
    /// have one (`from_prose`).
    #[serde(default)]
    pub at: i64,
}

impl State {
    /// Notes what the agent said: its end is kept.
    pub fn say(&mut self, text: &str) {
        let t = text.trim();
        if !t.is_empty() {
            self.said = crate::util::tail(t, BEFORE_MOST);
        }
    }

    /// A name for the next thing to come in, for a record whose lines have none of their own
    /// and that no other record copies.
    pub fn name(&self) -> String {
        format!("{}#{}", self.session, self.n)
    }
}

/// Whose a message typed into a session is, by the line Codealong leads one with: its own
/// (`send::by_codealong`), an agent's (`codealong session send`, with its session's key where the
/// line gives it, else its title), or else yours.
pub fn whose(text: &str) -> (Source, Option<String>) {
    if crate::send::from_codealong(text).is_some() {
        (Source::Codealong, None)
    } else if crate::send::from_an_agent(text).is_some() {
        (Source::Agent, crate::send::sender_key_of(text).or_else(|| crate::send::sender_of(text)).map(String::from))
    } else {
        (Source::You, None)
    }
}

/// What a line of prose adds (`Adapter::prose`: when, whether it's yours, the text), for a
/// harness with no reader of its own: the agent's is noted for the prompt that follows, and
/// yours came in, as whoever its leading line says wrote it.
pub fn from_prose(state: &mut State, at: i64, you: bool, text: &str) -> Option<Came> {
    if !you {
        state.say(text);
        return None;
    }
    // A line with no time of its own came no earlier than the last that had one.
    if at > 0 {
        state.at = at;
    }
    let (source, sender) = whose(text);
    let kind = if source == Source::You { "prompt" } else { "message" };
    Some(Came { id: state.name(), at: state.at, source, kind, sender, mid: false, text: crate::send::past_sender_lines(text).trim().to_string(), picked: None })
}
