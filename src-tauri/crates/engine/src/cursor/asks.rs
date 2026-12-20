//! Cursor CLI terminal permission prompts (`Asked`, screen parsing, and skip/answer tracking).

use super::*;
use std::path::Path;
use std::time::Instant;
use super::Cursor;
use crate::harness::Ctx;
use crate::model::{Session, Surface};
use crate::transcript::clip_input;

/* ---- The command line's permission prompt ---- */

/// The questions the terminal UI's permission prompt asks, one a kind of call (2026.11.05's
/// bundle), with the word a session's line names that call by.
pub(super) const ASKS: [(&str, &str); 9] = [
    ("Run this command?", "Shell"),
    ("Run this command outside the sandbox?", "Shell"),
    ("Run this MCP tool?", "MCP"),
    ("Delete this file?", "Delete"),
    ("Write to this file?", "Write"),
    ("Read this file?", "Read"),
    ("Allow this web search?", "Web search"),
    ("Allow this web fetch?", "Web fetch"),
    ("Proceed with this edit?", "Edit"),
];

/// The web search's question, which an automatic review's session has allowed for it
/// (`Adapter::allow_for_review`).
pub(super) const WEB_SEARCH: &str = "Allow this web search?";

/// What the box under a skipped command or write says while it waits for words to go with the
/// skip, which Enter sends (empty, a plain skip).
pub(super) const TELL_INSTEAD: &str = "Tell the agent what to do instead";

/// How long a skip waits for that box to show before Enter is pressed: an Enter that came first
/// would answer the prompt with its highlighted choice, which runs the command.
pub(super) const TELL_WAIT: Duration = Duration::from_secs(3);

/// Held while Codealong reads a prompt, presses its keys and waits for the screen to move off it,
/// so its own answers never cross: an automatic review's allowing of a web search read before
/// your skip of it would otherwise press `y` into the prompt after it, a command's perhaps. Keys
/// typed in the terminal itself can still come between a read and a press, as with every harness
/// answered by keys.
pub(super) static ANSWERING: std::sync::Mutex<Answered> = std::sync::Mutex::new(Answered(Vec::new()));

/// How long an answer waits for the screen to move off the prompt it answered (`Answered`).
pub(super) const SETTLE_WAIT: Duration = Duration::from_secs(2);

/// An answer Codealong pressed into session `session`'s prompt `id`, with `waiting` prompts up
/// together, that wasn't seen taken by the time it was held, `at`.
pub(super) struct Unsettled {
    session: String,
    id: String,
    waiting: usize,
    at: Instant,
}

impl Unsettled {
    /// A screen showing `shown` (None: no prompt) says this answer was taken: the prompt is gone,
    /// another is up, or fewer wait (the next of two alike is up). One more waiting, or the text
    /// reflowed by a resize, says nothing: the command line adds a call to those waiting without
    /// settling the one shown.
    fn settled_by(&self, shown: Option<&Asked>) -> bool {
        shown.is_none_or(|a| a.id() != self.id || a.waiting < self.waiting)
    }
}

/// The answers Codealong pressed that weren't seen taken (`Unsettled`), held with `ANSWERING`. A
/// terminal takes a key in its own time (Codealong's own hands it to a writer, and reads its
/// screen at once), so a prompt can still show after it was answered, and an answer read off that
/// screen would land on the prompt after it. So that chat's prompt isn't answered again until a
/// screen read since shows it settled (`Unsettled::settled_by`), however long that is, since a
/// stalled terminal can take the first key later still: an answer's own wait, an answer or a
/// look at what it waits on after, or the reader's look at a quiet chat's terminal
/// (`Reader::poll`). Nothing else counts: not the time, nor the chat's records, which grow with
/// another call waiting too. A screen that can't be read says nothing. The same request asked
/// again with no look between is held too, and answered in its terminal.
#[derive(Default)]
pub(super) struct Answered(Vec<Unsettled>);

impl Answered {
    /// `session`'s terminal was read from `read_at` on, showing `shown` (None: no prompt): its
    /// answers held before that which that says were taken are let go. One held after the read
    /// began is newer than what it saw.
    pub(super) fn seen(&mut self, session: &str, shown: Option<&Asked>, read_at: Instant) {
        self.0.retain(|u| u.session != session || u.at > read_at || !u.settled_by(shown));
    }

    /// Whether `session`'s prompt `asked`, as its terminal shows it in a read made holding
    /// `ANSWERING`, may be answered: no answer pressed into it is unaccounted for. Every answer
    /// held was held before that lock was taken, so before that read.
    pub(super) fn open(&mut self, session: &str, asked: &Asked) -> bool {
        self.seen(session, Some(asked), Instant::now());
        !self.0.iter().any(|u| u.session == session)
    }

    /// `session`'s prompt `asked` was answered: waits up to `wait` for `read` to show it settled
    /// (None: it couldn't be read, which says nothing), and holds it from another answer if it
    /// never does.
    pub(super) fn answered(&mut self, session: &str, asked: &Asked, read: impl Fn() -> Option<String>, wait: Duration) {
        let started = Instant::now();
        loop {
            let shown = read();
            let held = Unsettled { session: session.to_string(), id: asked.id(), waiting: asked.waiting, at: Instant::now() };
            if shown.is_some_and(|text| held.settled_by(asked_on(&text).as_ref())) {
                return;
            }
            if started.elapsed() >= wait {
                self.0.push(held);
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// `session`'s terminal was read from `read_at` on, showing `text`: what it says of answers held
/// for it (`Answered::seen`).
pub(super) fn seen(session: &str, text: &str, read_at: Instant) {
    ANSWERING.lock().unwrap_or_else(|e| e.into_inner()).seen(session, asked_on(text).as_ref(), read_at);
}

/// The text a chat's terminal shows at its foot now (`launch::screen_of`), if it can be read.
pub(super) fn screen_in(pid: u32, cwd: &Path) -> Option<String> {
    crate::launch::screen_of(pid, cwd).ok().flatten()
}

/// How many lines at a screen's foot a prompt's question is looked for in.
pub(super) const PROMPT_LINES: usize = 40;

/// A permission prompt the command line's terminal UI has up, read off its terminal
/// (`launch::screen_of`), since the command line writes nothing down while it waits: the call
/// isn't in the transcript or the chat's store until it's answered. Seen in tmux on 2026.11.05
/// (2026-11-09): a rule of `─` across the terminal, what it asks about (`$  <command> in .`,
/// `🔍 Web Search: <words>`), an `Approval 1 of 2` over it when two wait, the question, a
/// `⚠  Auto-review: …` reason that can wrap, then its choices, each with its keys in brackets
/// (`→ Run (once) (y)`, `Add Shell(rm) to allowlist? (tab)`, `Run Everything (shift+tab)`,
/// `Skip & tell the agent what to do instead (esc or n)`), and `←/→ to switch approval` under
/// them when two wait. Nothing else is under it, so a question with anything else below is an
/// old one scrolled up. The choices by kind, from the bundle: `n` on a command's or a write's
/// (`Reject & propose changes (esc or n or p)`) opens a box for what to do instead, and on an MCP
/// tool's, a delete's (`Keep (n)`) or a web search's skips it at once.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    /// The question its box asks: "Run this command?".
    pub question: String,
    /// What it asks about, as the box shows it: "$  rm -rf build in .".
    pub what: String,
    /// Why it asks, when it says: "Auto-review: The command deletes files…".
    pub why: Option<String>,
    /// Its choice that allows calls like this one from now on (Tab), as the box words it:
    /// "Add Shell(rm) to allowlist?". A web search's has none.
    pub always: Option<String>,
    /// Its skip (`n`) asks what to do instead, in a box Enter sends (a command's, a write's),
    /// where a web search's skips at once.
    pub tells: bool,
    /// How many prompts wait together, this one among them: 2 under "Approval 1 of 2", else 1.
    pub waiting: usize,
}

impl Asked {
    /// A stable id for it, the same across builds for as long as it's up: what it asks and about what.
    pub fn id(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        for p in [&self.question, &self.what] {
            h.update((p.len() as u64).to_le_bytes());
            h.update(p.as_bytes());
        }
        let hex: String = h.finalize()[..8].iter().map(|b| format!("{b:02x}")).collect();
        format!("cursor-prompt-{hex}")
    }

    /// The call as a session's line names it: "Shell · `rm -rf build`", "Web search · rust
    /// enums".
    pub fn label(&self) -> String {
        let word = ASKS.iter().find(|(q, _)| *q == self.question).map_or("Call", |(_, w)| w);
        let what = self.what.as_str();
        match what.strip_prefix('$') {
            Some(command) => format!("{word} · {}", code(command.trim().strip_suffix(" in .").unwrap_or(command.trim()))),
            None => format!("{word} · {}", what.split_once(": ").map_or(what, |(_, rest)| rest).trim()),
        }
    }

    pub fn searches(&self) -> bool {
        self.question == WEB_SEARCH
    }

    pub fn pending(&self) -> crate::harness::Pending {
        let input = [Some(self.what.as_str()), self.why.as_deref()].into_iter().flatten().collect::<Vec<_>>().join("\n\n");
        // "Add Shell(rm), Shell(echo) to allowlist?" says what Always adds.
        let always_rule = self.always.as_deref().map(|a| match a.strip_prefix("Add ").and_then(|a| a.strip_suffix(" to allowlist?")) {
            Some(rules) => format!("Adds {rules} to Cursor's allowlist, for every chat of yours."),
            None => a.trim_end_matches('?').to_string(),
        });
        crate::harness::Pending { id: self.id(), label: self.label(), input: Some(input), always: self.always.is_some(), always_rule, ..Default::default() }
    }
}

/// The prompt up at the foot of a terminal UI's `screen`, if one is (`Asked`).
pub fn asked_on(screen: &str) -> Option<Asked> {
    let lines: Vec<&str> = screen.lines().map(str::trim).collect();
    let end = lines.iter().rposition(|l| !l.is_empty())? + 1;
    let start = end.saturating_sub(PROMPT_LINES);
    let q = (start..end).rev().find(|&i| ASKS.iter().any(|(ask, _)| lines[i] == *ask))?;
    let (mut why, mut choices) = (Vec::new(), Vec::new());
    for line in lines[q + 1..end].iter().filter(|l| !l.is_empty() && !key_hint(l)) {
        match choice(line) {
            Some(c) => choices.push(c),
            None if choices.is_empty() => why.push(line.trim_start_matches('⚠').trim()),
            None => return None,
        }
    }
    choices.iter().find(|(_, keys)| keys == "y")?;
    let top = (start..q).rev().find(|&i| lines[i].chars().count() >= 10 && lines[i].chars().all(|c| c == '─'))?;
    let counter = |l: &&&str| l.starts_with("Approval ") && l.contains(" of ");
    let what: Vec<&str> = lines[top + 1..q].iter().filter(|l| !l.is_empty() && !counter(l)).copied().collect();
    Some(Asked {
        waiting: lines[top + 1..q].iter().find(counter).and_then(|l| l.rsplit(" of ").next()?.trim().parse().ok()).unwrap_or(1),
        question: lines[q].to_string(),
        what: what.join(" "),
        why: Some(why.join(" ")).filter(|w| !w.is_empty()),
        always: choices.iter().find(|(_, keys)| keys == "tab").map(|(label, _)| label.clone()),
        tells: choices.iter().find(|(_, keys)| keys.split(" or ").any(|k| k == "n")).is_some_and(|(label, _)| {
            let label = label.to_lowercase();
            label.contains("tell the agent") || label.contains("propose")
        }),
    })
}

/// A line the terminal UI draws to say what a key does, under a prompt's choices too: `←/→ to
/// switch approval` when two wait, `ctrl+r to review changed files` once the chat has edited a
/// file (seen under a command's prompt, 2026-11-09), `ctrl+o to expand`.
pub(super) fn key_hint(line: &str) -> bool {
    let first = line.split_whitespace().next().unwrap_or_default();
    let keyed = first == "←/→" || first == "esc" || first == "tab" || ["ctrl+", "shift+", "alt+", "cmd+"].iter().any(|k| first.starts_with(k));
    keyed && line.contains(" to ")
}

/// A choice's words and the keys in brackets at its end: "→ Run (once) (y)" is ("Run (once)",
/// "y"); "Reject & propose changes (esc or n or p)" is ("Reject & propose changes", "esc or n or
/// p").
pub(super) fn choice(line: &str) -> Option<(String, String)> {
    let line = line.trim_start_matches('→').trim();
    let open = line.rfind(" (")?;
    let keys = line[open + 2..].strip_suffix(')')?;
    let keyish = !keys.is_empty() && keys.len() <= 24 && keys.chars().all(|c| c.is_ascii_lowercase() || c == '+' || c == ' ');
    keyish.then(|| (line[..open].trim().to_string(), keys.to_string()))
}

/// The box asking what to do instead of `asked`'s call is up, at the screen's foot, and its prompt
/// gone: only then does Enter send a skip rather than answer the prompt with its highlighted
/// choice. Seen for a command: the call in a box of its own (`┌`, `│ $  <command> in . │`, `└`),
/// then `→ Tell the agent what to do instead (Enter to send, empty to skip, Esc to cancel)` with
/// `ctrl+c to stop` at the line's end. Where that box is there, it must hold the call.
pub(super) fn telling(screen: &str, asked: &Asked) -> bool {
    let lines: Vec<&str> = screen.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let Some((last, above)) = lines.split_last() else { return false };
    if !last.trim_start_matches('→').trim().starts_with(TELL_INSTEAD) || asked_on(screen).is_some() {
        return false;
    }
    let squash = |t: &str| t.chars().filter(|c| !c.is_whitespace() && !"│┌┐└┘─".contains(*c)).collect::<String>();
    let boxed: Vec<&str> = above.iter().rev().take_while(|l| l.starts_with(['┌', '│', '└'])).copied().collect();
    let call: String = squash(&asked.what).chars().take(40).collect();
    boxed.is_empty() || squash(&boxed.into_iter().rev().collect::<Vec<_>>().join("")).contains(&call)
}

/// The prompt a command line chat's terminal shows now, if it can be read (`launch::screen_of`).
pub(super) fn asked_in(pid: u32, cwd: &Path) -> Option<Asked> {
    screen_in(pid, cwd).as_deref().and_then(asked_on)
}

/// The prompt `id` the chat's terminal shows now, with the terminal's process: an error once it
/// isn't the one up.
pub(super) fn asked_now(s: &Session, id: &str) -> anyhow::Result<(u32, Asked)> {
    let Some(pid) = s.pid.filter(|_| s.surface == Surface::Cli) else { anyhow::bail!("It isn't in a terminal Codealong can read.") };
    match asked_in(pid, Path::new(&s.cwd)) {
        Some(a) if a.id() == id => Ok((pid, a)),
        Some(_) => anyhow::bail!("It asks something else now: look again."),
        None => anyhow::bail!("It no longer waits on that."),
    }
}

/// Skips the prompt, with `words` for what to do instead where it takes them: `n`, then, for a
/// prompt that asks what to do instead, Enter once that box shows, the words typed first.
pub(super) fn skip(pid: u32, cwd: &Path, asked: &Asked, words: Option<&str>) -> anyhow::Result<()> {
    use crate::launch::{press_all, terminal_type_session, Key, Press, Submit, Typed};
    press_all(pid, cwd, &[Press::Key(Key::Keys("n"))])?;
    if !asked.tells {
        return Ok(());
    }
    let started = Instant::now();
    while !crate::launch::screen_of(pid, cwd).ok().flatten().is_some_and(|t| telling(&t, asked)) {
        if started.elapsed() >= TELL_WAIT {
            anyhow::bail!("Cursor didn't ask what to do instead, so nothing more was pressed: finish it in its terminal.");
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    match words.map(str::trim).filter(|w| !w.is_empty()) {
        Some(w) => match terminal_type_session(pid, cwd, w, false, Submit::Return, false)? {
            Typed::Nowhere(why) => anyhow::bail!("Your words couldn't be typed into it: {why}. Finish it in its terminal."),
            _ => Ok(()),
        },
        None => press_all(pid, cwd, &[Press::Key(Key::Return)]),
    }
}

impl crate::harness::Approvals for Cursor {
    /// What a chat waits on you to allow or answer. An app chat's is answered in the app:
    /// nothing outside takes an answer. The command line writes nothing down while its prompt is
    /// up, so a command line chat's is read off its terminal (`Asked`), and answered there with
    /// its keys (`answer`).
    fn pending(&self, ctx: &Ctx, s: &Session) -> Option<crate::harness::Pending> {
        if s.surface == Surface::Cli {
            let read_at = Instant::now();
            let text = screen_in(s.pid?, Path::new(&s.cwd))?;
            seen(&s.key, &text, read_at);
            return asked_on(&text).map(|a| a.pending());
        }
        let open = self.app_open(ctx.account, s);
        let c = open.iter().find(|c| c.waits).or(open.first())?.clone();
        Some(crate::harness::Pending { id: c.id, label: c.label, input: Some(clip_input(&c.input)).filter(|i| !i.is_empty()), cannot: Some("Cursor asks in its own window; answer it there.".into()), ..Default::default() })
    }

    /// The command line's prompt, with its keys, once it's still the one up: `y` runs it once,
    /// Tab adds it to the allowlist where the prompt offers that, and `n` skips it
    /// (`skip`). The turn goes on after a skip, the agent told the call was rejected.
    fn answer(&self, _ctx: &Ctx, s: &Session, id: &str, answer: crate::harness::Answer) -> anyhow::Result<String> {
        use crate::harness::Answer;
        use crate::launch::{press_all, Key, Press};
        let mut answered = ANSWERING.lock().unwrap_or_else(|e| e.into_inner());
        let (pid, asked) = asked_now(s, id)?;
        if !answered.open(&s.key, &asked) {
            anyhow::bail!("It's still taking the answer it was just given: look again in a moment.");
        }
        let cwd = Path::new(&s.cwd);
        match answer {
            Answer::Allow => press_all(pid, cwd, &[Press::Key(Key::Keys("y"))])?,
            Answer::Always if asked.always.is_some() => press_all(pid, cwd, &[Press::Key(Key::Tab)])?,
            Answer::Always => anyhow::bail!("Cursor's prompt offers no allowing from now on for this: allow it once."),
            Answer::Deny => skip(pid, cwd, &asked, None)?,
        }
        answered.answered(&s.key, &asked, || screen_in(pid, cwd), SETTLE_WAIT);
        Ok(match answer {
            Answer::Deny => format!("Skipped {}; it goes on without it.", asked.label()),
            Answer::Always => format!("Allowed {}, and calls like it from now on.", asked.label()),
            Answer::Allow => format!("Allowed {}.", asked.label()),
        })
    }

    /// A skip goes on with its turn, the agent told the call was rejected.
    fn deny_stops(&self, _id: &str) -> bool {
        false
    }

    /// A command's prompt takes words with its skip; a web search's skips at once, so words for
    /// it are sent after.
    fn deny_saying(&self, _ctx: &Ctx, s: &Session, id: &str, words: &str) -> anyhow::Result<Option<String>> {
        let mut answered = ANSWERING.lock().unwrap_or_else(|e| e.into_inner());
        let (pid, asked) = asked_now(s, id)?;
        if !asked.tells {
            return Ok(None);
        }
        if !answered.open(&s.key, &asked) {
            anyhow::bail!("It's still taking the answer it was just given: look again in a moment.");
        }
        let cwd = Path::new(&s.cwd);
        skip(pid, cwd, &asked, Some(words))?;
        answered.answered(&s.key, &asked, || screen_in(pid, cwd), SETTLE_WAIT);
        Ok(Some(format!("Skipped {} and told it what to do instead.", asked.label())))
    }

    /// A web search, which reviews look things up with: the command line asks before each,
    /// whatever its approval mode short of Run Everything.
    fn allow_for_review(&self, _ctx: &Ctx, s: &Session) -> anyhow::Result<Option<String>> {
        let mut answered = ANSWERING.lock().unwrap_or_else(|e| e.into_inner());
        let Some(pid) = s.pid.filter(|_| s.surface == Surface::Cli) else { return Ok(None) };
        let cwd = Path::new(&s.cwd);
        let Some(asked) = asked_in(pid, cwd).filter(|a| a.searches() && answered.open(&s.key, a)) else { return Ok(None) };
        crate::launch::press_all(pid, cwd, &[crate::launch::Press::Key(crate::launch::Key::Keys("y"))])?;
        answered.answered(&s.key, &asked, || screen_in(pid, cwd), SETTLE_WAIT);
        Ok(Some(format!("Allowed {}.", asked.label())))
    }
}

