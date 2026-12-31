//! What a session's agent puts in front of you, whichever way its harness has: Claude Code's
//! `SendUserFile` and Antigravity's artifacts, which their readers find (`Item::sent`), and, in
//! every harness, `codealong present <path>… --caption …`, which is found here in the command a
//! call ran (`of_command`), so the call shows the files as those tools' calls do.
//!
//! The command also keeps a note of what it presented (`keep`, `presented.json` next to the
//! config, by session), for what its call can't say: a path the shell wrote out (`$OUT/*.png`),
//! and a script that presents. A call takes its files from the note made as it ran when it has one
//! of the first, and when the note names the same files: the command knew the folder it ran in,
//! which is only worked out here. A note no call accounts for is listed by itself (`api::NOTED`).
//!
//! `of_session` lists all a session presented, for its header and the file preview's list. It
//! reads the session's whole record once, back from its end, and then only what's new.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::Result;
use codealong_peer::api::{FileBundle, SentFiles, NOTED};
use serde::{Deserialize, Serialize};

use crate::bysession::{File, Stamped};
use crate::config::support_dir;
use crate::transcript::{Item, Page};
use crate::util::{resolve, DAY_MS};

/// What the file holds, for the error when it doesn't read as that.
const WHAT: &str = "a list of the files sessions presented";
/// Notes of a session that presented nothing for this long are gone.
const KEEP_MS: i64 = 90 * DAY_MS;
/// At most this many notes for a session, the latest.
const MOST: usize = 200;
/// How long before and after its call a note may have been made: the command reads the clock as
/// it runs, and one at the end of a long build runs well after its call was written.
const BEFORE_MS: i64 = 5_000;
const AFTER_MS: i64 = 60 * 60_000;

/// One run of `codealong present`: its files and folders, each a full path.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Note {
    pub at: i64,
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
}

/// A session's notes, oldest first.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Notes(pub Vec<Note>);

impl Stamped for Notes {
    fn at(&self) -> i64 {
        self.0.last().map_or(0, |n| n.at)
    }
}

static FILE: File<Notes> = File::new(WHAT, KEEP_MS);

fn path() -> PathBuf {
    support_dir().join("presented.json")
}

/// Keeps a note of what the session `key` presented.
pub fn keep(key: &str, note: Note) -> Result<()> {
    keep_in(&path(), key, note)
}

fn keep_in(path: &std::path::Path, key: &str, note: Note) -> Result<()> {
    let now = note.at;
    FILE.update(path, key, now, |was| {
        let mut notes = was.unwrap_or_default();
        notes.0.push(note);
        let extra = notes.0.len().saturating_sub(MOST);
        notes.0.drain(..extra);
        notes
    })
}

/// The notes kept for the session `key`, oldest first.
fn notes_of(key: &str) -> Vec<Note> {
    FILE.current(&path()).sessions.get(key).map(|n| n.0.clone()).unwrap_or_default()
}

/// The files of the note made at `at`, for a request that names them by it (`api::NOTED`).
pub fn noted_at(key: &str, at: u64) -> Vec<String> {
    notes_of(key).into_iter().find(|n| n.at == at as i64).map(|n| n.files).unwrap_or_default()
}

// ---- What a call's command presented ----

/// A `codealong present` found in a command.
#[derive(Debug, Clone, PartialEq, Default)]
struct Found {
    files: Vec<String>,
    caption: Option<String>,
    /// Some of it only the shell could spell out: a variable, a glob, a command in it.
    unsaid: bool,
}

/// A word of a command, and whether the shell would have made something else of it.
struct Word {
    text: String,
    unsaid: bool,
}

/// What a script does next, as `commands` reads it.
enum Step {
    /// A command, as its words.
    Run(Vec<Word>),
    /// A subshell starts (`(`, `$(`): the folder it goes to is its own.
    Open,
    /// It ends, and what comes after runs where the script was before it.
    Close,
}

/// A script's commands, split where one ends (`;`, `&&`, `|`, a newline), and its subshells.
/// Where output goes (`> out.txt`, `2>&1`) isn't among a command's words. Read loosely, unlike
/// `util::only_looks`, which has to be sure: what isn't understood is a word left `unsaid`.
fn commands(script: &str) -> Vec<Step> {
    let mut out = vec![Step::Run(Vec::new())];
    let mut word: Option<Word> = None;
    let mut chars = script.chars().peekable();
    // The next word is where output goes.
    let mut to = false;
    fn end(out: &mut [Step], word: &mut Option<Word>, to: &mut bool) {
        if let Some(w) = word.take() {
            if let (false, Some(Step::Run(words))) = (std::mem::take(to), out.last_mut()) {
                words.push(w);
            }
        }
    }
    while let Some(c) = chars.next() {
        let blank = || Word { text: String::new(), unsaid: false };
        match c {
            '\'' => word.get_or_insert_with(blank).text.extend(chars.by_ref().take_while(|&q| q != '\'')),
            '"' => {
                let w = word.get_or_insert_with(blank);
                while let Some(q) = chars.next().filter(|&q| q != '"') {
                    match q {
                        '\\' if chars.peek().is_some_and(|n| matches!(n, '"' | '\\' | '$' | '`' | '\n')) => w.text.extend(chars.next().filter(|&n| n != '\n')),
                        q => {
                            w.unsaid |= matches!(q, '$' | '`');
                            w.text.push(q);
                        }
                    }
                }
            }
            '\\' => word_after_escape(&mut word, chars.next()),
            ' ' | '\t' => end(&mut out, &mut word, &mut to),
            '#' if word.is_none() => {
                chars.by_ref().take_while(|&q| q != '\n').for_each(drop);
                out.push(Step::Run(Vec::new()));
            }
            '>' | '<' => {
                // The descriptor before it (`2>`) isn't a word.
                if word.as_ref().is_some_and(|w| w.text.chars().all(|d| d.is_ascii_digit() || d == '&')) {
                    word = None;
                }
                end(&mut out, &mut word, &mut to);
                while chars.next_if(|q| matches!(q, '>' | '<' | '&')).is_some() {}
                to = true;
            }
            '&' if chars.peek() == Some(&'>') => word = Some(Word { text: "&".into(), unsaid: false }),
            '\n' | ';' | '&' | '|' | '(' | ')' => {
                end(&mut out, &mut word, &mut to);
                to = false;
                out.extend(match c {
                    '(' => Some(Step::Open),
                    ')' => Some(Step::Close),
                    _ => None,
                });
                out.push(Step::Run(Vec::new()));
            }
            c => {
                let w = word.get_or_insert_with(blank);
                w.unsaid |= matches!(c, '$' | '`' | '*' | '?' | '[' | '{');
                w.text.push(c);
            }
        }
    }
    end(&mut out, &mut word, &mut to);
    out.retain(|step| !matches!(step, Step::Run(words) if words.is_empty()));
    out
}

/// A character written after a backslash; a line carried on is no character.
fn word_after_escape(word: &mut Option<Word>, next: Option<char>) {
    if let Some(next) = next.filter(|&n| n != '\n') {
        word.get_or_insert_with(|| Word { text: String::new(), unsaid: false }).text.push(next);
    }
}

/// The files `codealong present` was given in a command that ran in `cwd`, each a full path; all
/// of them, where it ran more than once. None for a command that doesn't run it, or that
/// presented to a session other than its own.
fn of_command(command: &str, cwd: &str) -> Option<Found> {
    if !command.contains("present") {
        return None;
    }
    // None once it's a folder only the shell knows.
    let mut cwd = Some(cwd.to_string());
    let mut outer = Vec::new();
    let mut found: Option<Found> = None;
    for step in commands(command) {
        let words = match step {
            Step::Run(words) => words,
            Step::Open => {
                outer.push(cwd.clone());
                continue;
            }
            Step::Close => {
                // One that opened nothing (`case … a)`) changes nothing.
                cwd = outer.pop().unwrap_or(cwd);
                continue;
            }
        };
        let assigns = |w: &Word| w.text.split_once('=').is_some_and(|(name, _)| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
        let mut words = words.into_iter().skip_while(assigns).peekable();
        let Some(program) = words.next() else { continue };
        match program.text.rsplit('/').next() {
            Some("cd") => {
                cwd = words.next().filter(|w| !w.unsaid && w.text != "-").and_then(|to| from(cwd.as_deref(), &to.text));
            }
            Some("codealong" | "codealong.exe") => {
                while words.next_if(|w| w.text == "--json").is_some() {}
                if words.next().is_none_or(|w| w.text != "present") {
                    continue;
                }
                let Some(one) = given(words, cwd.as_deref()) else { continue };
                let all = found.get_or_insert_with(Found::default);
                all.unsaid |= one.unsaid;
                all.caption = all.caption.take().or(one.caption);
                for f in one.files {
                    if !all.files.contains(&f) {
                        all.files.push(f);
                    }
                }
            }
            _ => {}
        }
    }
    found.filter(|f| f.unsaid || !f.files.is_empty())
}

/// `path` as a full path from `cwd`. None where it hangs on a folder that isn't known.
fn from(cwd: Option<&str>, path: &str) -> Option<String> {
    let full = path.starts_with('/') || crate::util::expand(path).is_absolute();
    cwd.or(full.then_some("/")).map(|cwd| resolve(cwd, path))
}

/// What `codealong present`'s own words say, those after it. None where it's for another session,
/// or only asks for its help.
fn given(mut words: impl Iterator<Item = Word>, cwd: Option<&str>) -> Option<Found> {
    let mut found = Found::default();
    let mut flags = true;
    while let Some(w) = words.next() {
        let (flag, value) = match w.text.split_once('=') {
            Some((f, v)) if flags && f.starts_with("--") => (f.to_string(), Some(Word { text: v.to_string(), unsaid: w.unsaid })),
            _ => (w.text.clone(), None),
        };
        match flag.as_str() {
            "--" if flags => flags = false,
            "--json" if flags => {}
            "--help" | "-h" if flags => return None,
            "--caption" if flags => {
                let said = value.or_else(|| words.next())?;
                // A caption the shell wrote is the note's to say.
                found.unsaid |= said.unsaid;
                found.caption = Some(said.text.trim().to_string()).filter(|c| !c.is_empty() && !said.unsaid);
            }
            "--session" if flags => {
                if value.or_else(|| words.next())?.text != "me" {
                    return None;
                }
            }
            _ if w.unsaid => found.unsaid = true,
            _ => match from(cwd, &w.text) {
                Some(file) => found.files.push(file),
                None => found.unsaid = true,
            },
        }
    }
    Some(found)
}

/// The command a call ran, and the folder it ran in, from the input its line keeps: the command
/// itself, or the arguments of a harness whose record has them as they came.
fn command_in(input: &str) -> (String, Option<String>) {
    let args = input.trim_start().starts_with('{').then(|| serde_json::from_str::<serde_json::Value>(input).ok()).flatten();
    let arg = |names: &[&str]| names.iter().find_map(|n| args.as_ref()?.get(n)?.as_str().map(String::from));
    match arg(&["command", "cmd", "CommandLine"]) {
        Some(command) => (command, arg(&["cwd", "workdir", "Cwd", "working_directory"])),
        None => (input.to_string(), None),
    }
}

/// Gives each call that ran `codealong present` the files it presented (`Item::sent`), `key`
/// being its session, whose notes say what the command doesn't, and `folder` where its commands
/// run when their record doesn't say.
pub fn show_in(items: &mut [Item], key: &str, folder: &str) {
    for it in items.iter_mut().filter(|i| i.kind == "tool" && i.sent.is_none()) {
        let Some(input) = it.input.as_deref().filter(|i| i.contains("codealong") && i.contains("present")) else { continue };
        let (command, own) = command_in(input);
        let cwd = it.cwd.clone().or(own).unwrap_or_else(|| folder.to_string());
        let Some(found) = of_command(&command, &cwd) else { continue };
        it.sent = said(found, &notes_of(key), it.at);
    }
}

/// What the call at `at` presented: as the first note made once it was written has it, where the
/// command left some to the shell or the note's files are called the same, else as the command
/// says. A call made about then can have presented others called the same (`light/a.png`,
/// `dark/a.png`), so a note of the very files the command says leaves it at those.
fn said(found: Found, notes: &[Note], at: i64) -> Option<SentFiles> {
    let names = |files: &[String]| files.iter().map(|f| f.rsplit(['/', '\\']).next().map(String::from)).collect::<Vec<_>>();
    let near: Vec<&Note> = notes.iter().filter(|n| n.at >= at - BEFORE_MS && n.at <= at + AFTER_MS).collect();
    let sure = !found.unsaid && near.iter().any(|n| n.files == found.files);
    if let Some(note) = near.iter().find(|n| !sure && (found.unsaid || names(&n.files) == names(&found.files))) {
        return Some(SentFiles { files: note.files.clone(), caption: note.caption.clone() });
    }
    (!found.files.is_empty()).then_some(SentFiles { files: found.files, caption: found.caption })
}

// ---- All a session presented ----

/// How a call came out, as the result its record keeps apart from it says.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Outcome {
    pub failed: bool,
    at: i64,
}

/// How the calls whose results are among `items` came out, by the calls' ids.
pub(crate) fn outcomes(items: &[Item]) -> BTreeMap<String, Outcome> {
    let results = items.iter().filter(|i| i.kind == "result");
    results.filter_map(|i| Some((i.id.clone()?, Outcome { failed: i.failed, at: i.at }))).collect()
}

/// When a call was over, for one that did what it was for: once its result is in the record, or, for
/// a harness that keeps the output on the call, once that's there. None while it runs or waits to be
/// allowed, and for one refused or gone wrong. What a teammate may open of a call's files goes by it.
pub(crate) fn finished(call: &Item, result: Option<&Outcome>) -> Option<i64> {
    match result {
        _ if call.failed => None,
        Some(r) => (!r.failed).then_some(r.at),
        None => call.output.as_ref().map(|_| call.at),
    }
}

/// A call that presented files, as its session's record has it.
#[derive(Clone, Debug)]
pub(crate) struct Call {
    id: Option<String>,
    pub cursor: u64,
    pub n: u32,
    at: i64,
    pub sent: SentFiles,
    /// When it was over (`finished`).
    done: Option<i64>,
}

/// What's been read of a session's record: its calls that presented files, oldest first, and
/// where reading on starts.
#[derive(Clone, Default)]
struct Read {
    calls: Vec<Call>,
    after: u64,
    /// How calls not read yet came out: a record is first read back from its end.
    outcomes: BTreeMap<String, Outcome>,
}

impl Read {
    /// Takes a page in: its calls that presented files, but for those that failed, a call read
    /// before among them whose result came since. `older`: it comes before what's been read.
    fn take(&mut self, page: Page, older: bool) {
        for (id, came) in outcomes(&page.items) {
            // The latest is what counts, and going back, that one was read first.
            if older {
                self.outcomes.entry(id).or_insert(came);
            } else {
                self.outcomes.insert(id, came);
            }
        }
        let outcome = |id: &Option<String>| id.as_ref().and_then(|id| self.outcomes.get(id));
        self.calls.retain_mut(|c| {
            let came = outcome(&c.id);
            c.done = c.done.or_else(|| came.filter(|o| !o.failed).map(|o| o.at));
            !came.is_some_and(|o| o.failed)
        });
        let calls = page.items.iter().filter(|i| i.kind == "tool" && !i.failed && !outcome(&i.id).is_some_and(|o| o.failed));
        let calls: Vec<Call> = calls.filter_map(|i| Some(Call { id: i.id.clone(), cursor: i.cursor, n: i.n, at: i.at, sent: i.sent.clone()?, done: finished(i, outcome(&i.id)) })).collect();
        // A message still being written is read again, its calls as they are now.
        self.calls.retain(|c| !page.items.iter().any(|i| (i.cursor, i.n) == (c.cursor, c.n)));
        if older {
            self.calls.splice(0..0, calls);
        } else {
            self.calls.extend(calls);
        }
    }
}

/// Who a session's list is read for, each seeing as far back into the sessions it was copied from as
/// they may (transcript.rs `presented_with`, `handed_over`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reader {
    You,
    /// One a boundary group keeps from some of them.
    Restricted,
    /// Who sees none but the session's own.
    Teammate,
}

/// The records read of late, by session and who for, so a session's list costs only what's new in
/// it.
static READS: Mutex<BTreeMap<(String, Reader), Read>> = Mutex::new(BTreeMap::new());
const READS_KEPT: usize = 64;
/// How many items a page back through a record has.
const PAGE: usize = 400;

/// All the session `key` presented, oldest first: `back` reads a page of its record before a
/// place (its end with none), and `newer` what came after one.
pub fn of_session(key: &str, reader: Reader, back: impl Fn(Option<u64>, usize) -> Result<Page>, newer: impl Fn(u64) -> Result<Page>) -> Result<Vec<FileBundle>> {
    Ok(bundles(calls_of(key, reader, back, newer)?, &notes_of(key)))
}

/// The calls that handed files over, for a teammate: only those that are over and went right, each
/// at the time it was.
pub(crate) fn handed_over(key: &str, back: impl Fn(Option<u64>, usize) -> Result<Page>, newer: impl Fn(u64) -> Result<Page>) -> Result<Vec<Call>> {
    let calls = calls_of(key, Reader::Teammate, back, newer)?;
    Ok(calls.into_iter().filter_map(|c| Some(Call { at: c.done?, ..c })).collect())
}

/// `calls` (`handed_over`) as a list, with what a script presented: its note was made as it ran.
pub(crate) fn listed(key: &str, calls: Vec<Call>) -> Vec<FileBundle> {
    bundles(calls, &notes_of(key))
}

/// The calls of the session `key` that presented files, as `of_session` reads them.
fn calls_of(key: &str, reader: Reader, back: impl Fn(Option<u64>, usize) -> Result<Page>, newer: impl Fn(u64) -> Result<Page>) -> Result<Vec<Call>> {
    let slot = (key.to_string(), reader);
    let was = READS.lock().unwrap_or_else(|e| e.into_inner()).get(&slot).cloned();
    let mut read = was.clone().unwrap_or_default();
    if was.is_some() {
        let page = newer(read.after)?;
        read.after = page.after;
        read.take(page, false);
    } else {
        let mut page = back(None, PAGE)?;
        read.after = page.after;
        loop {
            let before = page.before;
            read.take(page, true);
            match before {
                Some(at) => page = back(Some(at), PAGE)?,
                None => break,
            }
        }
    }
    // Every call there is has been read: one still to come has its result after it.
    read.outcomes.clear();
    let mut kept = READS.lock().unwrap_or_else(|e| e.into_inner());
    if kept.len() >= READS_KEPT && !kept.contains_key(&slot) {
        kept.pop_first();
    }
    kept.insert(slot, read.clone());
    drop(kept);
    Ok(read.calls)
}

/// A session's calls and the notes none of them accounts for, by time, each file looked up.
fn bundles(calls: Vec<Call>, notes: &[Note]) -> Vec<FileBundle> {
    let told = |n: &Note| calls.iter().any(|c| n.at >= c.at - BEFORE_MS && n.at <= c.at + AFTER_MS && n.files.iter().all(|f| c.sent.files.contains(f)));
    let alone: Vec<&Note> = notes.iter().filter(|n| !told(n)).collect();
    let entries = |files: &[String]| files.iter().map(|f| crate::sentfile::entry_of(&crate::util::expand(f))).collect();
    let mut out: Vec<FileBundle> = calls.iter().map(|c| FileBundle { cursor: c.cursor, n: c.n, at: c.at, caption: c.sent.caption.clone(), files: entries(&c.sent.files) }).collect();
    out.extend(alone.iter().map(|n| FileBundle { cursor: n.at.max(0) as u64, n: NOTED, at: n.at, caption: n.caption.clone(), files: entries(&n.files) }));
    out.sort_by_key(|b| b.at);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::item;

    fn of(command: &str) -> Option<(Vec<String>, Option<String>, bool)> {
        of_command(command, "/w/app").map(|f| (f.files, f.caption, f.unsaid))
    }

    #[test]
    fn a_command_says_what_it_presented() {
        let files = |f: &[&str]| f.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(of("codealong present out/a.png ./renders/ --caption \"The two views\""), Some((files(&["/w/app/out/a.png", "/w/app/renders"]), Some("The two views".into()), false)));
        assert_eq!(of("npm run render && cd site; FOO=1 /usr/local/bin/codealong --json present --caption='It'\\''s done' 'my shot.png' /tmp/x.mp4 2>&1 | tail -3"), Some((files(&["/w/app/site/my shot.png", "/tmp/x.mp4"]), Some("It's done".into()), false)));
        assert_eq!(of("codealong present a.png \\\n  b.png > /dev/null\ncodealong present c.png --session me"), Some((files(&["/w/app/a.png", "/w/app/b.png", "/w/app/c.png"]), None, false)));
        // What only the shell could spell out is left to the note.
        assert_eq!(of("codealong present out/*.png index.html"), Some((files(&["/w/app/index.html"]), None, true)));
        assert_eq!(of("codealong present \"$OUT/a.png\" --caption \"$N views\""), Some((Vec::new(), None, true)));
        for none in ["codealong present --help", "echo codealong present a.png", "codealong present a.png --session claude:claude:other", "codealong session show me # codealong present a.png", "git commit -m 'codealong present a.png'", "codealong present"] {
            assert_eq!(of(none), None, "{none}");
        }
    }

    /// The card said its files weren't there any more: it looked for them in the folder a command
    /// before had gone to in parentheses.
    #[test]
    fn a_folder_gone_to_in_a_subshell_ends_with_it() {
        let files = |command: &str| of(command).map(|(files, _, unsaid)| (files.join(" "), unsaid));
        let said = |files: &str| Some((files.to_string(), false));
        assert_eq!(files("(cd site && npm run render >/dev/null); N=2\ncodealong present \"out/floor plan.png\" out | tail -3"), said("/w/app/out/floor plan.png /w/app/out"));
        assert_eq!(files("(cd out && codealong present a.png .) | head -c 700; codealong present b.png"), said("/w/app/out/a.png /w/app/out /w/app/b.png"));
        assert_eq!(files("cd site; (cd a; (cd b); codealong present 1.png); codealong present 2.png"), said("/w/app/site/a/1.png /w/app/site/2.png"));
        assert_eq!(files("ROOT=$(cd .. && pwd); codealong present a.png"), said("/w/app/a.png"));
        assert_eq!(files("case $1 in a) cd site;; esac; codealong present a.png"), said("/w/app/site/a.png"));
        // A folder only the shell knows leaves what hangs on it to the note.
        assert_eq!(files("cd \"$OUT\" && codealong present a.png /tmp/x.mp4"), Some(("/tmp/x.mp4".into(), true)));
        assert_eq!(files("cd \"$OUT\"; cd /w/site && codealong present a.png"), said("/w/site/a.png"));
        assert_eq!(files("(cd \"$OUT\"; make); codealong present a.png"), said("/w/app/a.png"));
    }

    #[test]
    fn a_call_shows_what_it_presented_in_every_harness() {
        let call = |input: &str| Item { input: Some(input.into()), ..item(1_000, "tool", "Bash") };
        let mut items = vec![
            Item { cwd: Some("/w/app/site".into()), shell: true, ..call("codealong present a.png --caption Done") },
            call("{\n  \"command\": \"codealong present b/\",\n  \"workdir\": \"/w/other\"\n}"),
            call("codealong present c.md"),
            call("npm test"),
            Item { sent: Some(SentFiles { files: vec!["/x".into()], caption: None }), ..call("codealong present y") },
        ];
        show_in(&mut items, "claude:northwind:none-kept", "/w/app");
        let sent: Vec<Option<Vec<String>>> = items.iter().map(|i| i.sent.as_ref().map(|s| s.files.clone())).collect();
        assert_eq!(sent, [Some(vec!["/w/app/site/a.png".to_string()]), Some(vec!["/w/other/b".into()]), Some(vec!["/w/app/c.md".into()]), None, Some(vec!["/x".into()])]);
        assert_eq!(items[0].sent.as_ref().unwrap().caption.as_deref(), Some("Done"));
    }

    #[test]
    fn a_note_says_what_a_command_left_to_the_shell() {
        let dir = crate::fixtures::scratch("presented");
        let file = dir.join("presented.json");
        let note = |at: i64, f: &str| Note { at, files: vec![f.into()], caption: None };
        keep_in(&file, "k", note(1_000, "/w/early.png")).unwrap();
        keep_in(&file, "k", note(90_000, "/w/out/a.png")).unwrap();
        let notes = FILE.current(&file).sessions["k"].0.clone();
        assert_eq!(notes.len(), 2);
        let found = of_command("codealong present out/*.png", "/w").unwrap();
        assert_eq!(said(found.clone(), &notes, 60_000).unwrap().files, ["/w/out/a.png"]);
        assert_eq!(said(found, &notes, 9_000_000), None);
        // The note knew the folder, where the command was read as run in another; one of other
        // files is another call's.
        let of = |command: &str| said(of_command(command, "/w").unwrap(), &notes, 500).unwrap().files;
        assert_eq!(of("pushd out; codealong present a.png"), ["/w/out/a.png"]);
        assert_eq!(of("codealong present b.png"), ["/w/b.png"]);
        // Two calls at once, their files called the same: each shows its own.
        let both = [note(1_000, "/w/light/a.png"), note(1_200, "/w/dark/a.png")];
        for file in ["light/a.png", "dark/a.png"] {
            let found = of_command(&format!("codealong present {file} --caption {file}"), "/w").unwrap();
            assert_eq!(said(found, &both, 900), Some(SentFiles { files: vec![format!("/w/{file}")], caption: Some(file.into()) }));
        }
        for i in 0..MOST as i64 {
            keep_in(&file, "k", note(100_000 + i, "/w/more.png")).unwrap();
        }
        assert_eq!(FILE.current(&file).sessions["k"].0.len(), MOST);
        std::fs::write(&file, "not json").unwrap();
        assert!(keep_in(&file, "k", note(1, "/w/x")).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "not json", "a file that doesn't parse is left as it is");
    }

    #[test]
    fn a_session_lists_all_it_presented_and_then_only_reads_on() {
        let sent = |id: &str, at: i64, file: &str| Item { id: Some(id.into()), cursor: at as u64, sent: Some(SentFiles { files: vec![file.into()], caption: Some(id.into()) }), ..item(at, "tool", "SendUserFile") };
        let result = |id: &str, failed: bool| Item { id: Some(id.into()), failed, ..item(0, "result", "") };
        // A reply's links are `sent` too, for other devices, and aren't presented.
        let linked = Item { kind: "agent", ..sent("said", 40, "/w/linked.md") };
        let pages = |before: Option<u64>, _: usize| {
            Ok(match before {
                None => Page { items: vec![sent("two", 30, "/w/two.png"), result("two", false), linked.clone()], before: Some(20), after: 50 },
                Some(20) => Page { items: vec![sent("one", 10, "/w/one.png"), sent("bad", 15, "/w/bad.png"), result("bad", true)], before: None, after: 0 },
                Some(at) => panic!("read again from {at}"),
            })
        };
        let key = "claude:northwind:lists-all";
        let captions = |b: Vec<FileBundle>| b.into_iter().filter_map(|b| b.caption).collect::<Vec<_>>();
        assert_eq!(captions(of_session(key, Reader::You, pages, |_| panic!("not read yet")).unwrap()), ["one", "two"]);
        let on = |after: u64| {
            assert_eq!(after, 50);
            Ok(Page { items: vec![sent("three", 60, "/w/three.png")], before: None, after: 70 })
        };
        assert_eq!(captions(of_session(key, Reader::You, |_, _| panic!("read already"), on).unwrap()), ["one", "two", "three"]);
        // Its result came since, and it failed.
        let then = |_: u64| Ok(Page { items: vec![result("three", true)], before: None, after: 80 });
        assert_eq!(captions(of_session(key, Reader::You, |_, _| panic!("read already"), then).unwrap()), ["one", "two"]);
    }

    /// Read back over pages that part calls from their results, then on as results come in.
    #[test]
    fn a_teammate_is_told_of_a_call_only_once_its_over_and_went_right() {
        let sent = |id: &str, cursor: u64| Item { id: Some(id.into()), cursor, sent: Some(SentFiles { files: vec![format!("/w/{id}.png")], caption: Some(id.into()) }), ..item(cursor as i64, "tool", "SendUserFile") };
        let result = |id: &str, cursor: u64, failed: bool| Item { id: Some(id.into()), cursor, failed, ..item(cursor as i64, "result", "") };
        // One whose harness keeps its output on the call, as it is before and after.
        let own = |output: Option<&str>| Item { id: None, output: output.map(String::from), ..sent("own", 50) };
        let pages = |before: Option<u64>, _: usize| Ok(match before {
            None => Page { items: vec![result("done", 30, false), result("refused", 31, true), sent("waits", 40), own(None)], before: Some(30), after: 60 },
            Some(_) => Page { items: vec![sent("done", 10), sent("refused", 11)], before: None, after: 0 },
        });
        let key = "claude:northwind:tells-a-teammate";
        let told = |calls: Vec<Call>| calls.into_iter().map(|c| (c.sent.caption.unwrap(), c.at)).collect::<Vec<_>>();
        let said = |id: &str, at: i64| (id.to_string(), at);
        assert_eq!(told(handed_over(key, pages, |_| panic!("not read yet")).unwrap()), [said("done", 30)]);
        let on = |items: Vec<Item>| told(handed_over(key, |_, _| panic!("read already"), move |after| Ok(Page { items: items.clone(), before: None, after })).unwrap());
        assert_eq!(on(vec![own(Some("Shown"))]), [said("done", 30), said("own", 50)]);
        assert_eq!(on(vec![result("waits", 70, true)]), [said("done", 30), said("own", 50)], "refused");
        assert_eq!(on(vec![sent("later", 80)]).len(), 2);
        assert_eq!(on(vec![result("later", 90, false)]).last(), Some(&said("later", 90)), "at the time it was over");
    }

    #[test]
    fn a_note_no_call_accounts_for_is_listed_by_itself() {
        let call = Call { id: None, cursor: 7, n: 1, at: 100_000, sent: SentFiles { files: vec!["/w/a.png".into(), "/w/b.png".into()], caption: None }, done: None };
        let note = |at: i64, f: &str| Note { at, files: vec![f.into()], caption: Some("From a script".into()) };
        let got = bundles(vec![call], &[note(50_000, "/w/early.png"), note(101_000, "/w/b.png")]);
        assert_eq!(got.iter().map(|b| (b.cursor, b.n)).collect::<Vec<_>>(), [(50_000, NOTED), (7, 1)]);
    }
}
