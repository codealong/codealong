//! Schedules in schedules.json this version of Codealong can't read: of a kind a newer version
//! made, or a hand edit that went wrong. Each entry of the file is read by itself, so one that
//! doesn't read stops only itself. It's kept as it was read, byte for byte, and every write puts it
//! back where it was; it isn't run, and nothing that reads the schedules sees it but what lists them
//! (the board's `unread_schedules`, `codealong schedule list` and `show`) and removing it, the one
//! change made to it. Its id still counts where what's noted of a schedule is kept by id
//! (`File::holds`), so its runs, and the windows and lines it ran for, are there for the version
//! that reads it. It isn't in this machine's feed: this machine can't say it could run it, so it's
//! never in line for it, and another that reads it runs it (machines.rs). A field this version
//! doesn't know, on a schedule it does read, is kept.rs's.
//!
//! The file as a whole still doesn't read when it isn't a list of schedules (store.rs): only an
//! entry is taken on its own. Each is held as its own text (`RawValue`), at the list's own level,
//! since serde's buffered paths (`flatten`, tagged and untagged enums) would lose it; serde_json's
//! indented writer puts it back as it is, so a file Codealong wrote comes back as it was.

use std::collections::HashSet;

use serde::de::Deserializer;
use serde::ser::{Error as _, SerializeStruct, Serializer};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::Value;

use super::{kept, File, Schedule};
pub use codealong_model::schedules::UnreadSchedule;

/// An entry of schedules.json that doesn't read as a schedule here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Unread {
    /// Its text, as read: what's written back.
    pub raw: String,
    /// The id of the schedule it came after, which it's written back after; none when it came first.
    pub after: Option<String>,
    /// Where it was in the list, from 0: where it's written back once the one it came after is gone.
    pub at: usize,
    /// Why it doesn't read, in a sentence.
    pub why: String,
    /// What reads of it on its own: its id, its name, when it was last changed.
    pub id: Option<String>,
    pub name: Option<String>,
    pub updated_at: Option<i64>,
    /// It runs on your machines rather than on one alone (`runsOn` one or every).
    pub shared: bool,
    /// The bot it wakes, by id.
    pub bot: Option<String>,
}

impl Unread {
    fn of(raw: &RawValue, after: Option<String>, at: usize, e: &serde_json::Error) -> Unread {
        let v: Value = serde_json::from_str(raw.get()).unwrap_or_default();
        let text = |v: Option<&Value>| v.and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
        let run = v.get("run");
        let wakes = run.and_then(|r| r.get("to")).and_then(Value::as_str) == Some("bot");
        Unread {
            raw: raw.get().to_string(),
            after,
            at,
            why: why(e),
            id: text(v.get("id")),
            name: text(v.get("name")),
            updated_at: v.get("updatedAt").and_then(Value::as_i64),
            shared: matches!(v.get("runsOn").and_then(|r| r.get("kind")).and_then(Value::as_str), Some("one" | "every")),
            bot: if wakes { text(run.and_then(|r| r.get("bot"))) } else { None },
        }
    }

    /// As the windows and the command list it.
    pub fn shown(&self) -> UnreadSchedule {
        UnreadSchedule { entry: self.at + 1, id: self.id.clone(), name: self.name.clone(), why: self.why.clone(), bot: self.bot.clone() }
    }

    /// What it's called, for words about it: its name, else its id, else where it is.
    pub fn called(&self) -> String {
        match (&self.name, &self.id) {
            (None, None) => format!("entry {} of schedules.json", self.at + 1),
            _ => self.short(),
        }
    }

    /// `called`, where what's said goes on to name schedules.json.
    fn short(&self) -> String {
        match (&self.name, &self.id) {
            (Some(name), _) => format!("“{name}”"),
            (None, Some(id)) => id.clone(),
            (None, None) => format!("entry {}", self.at + 1),
        }
    }

    /// Why it can't be changed here, for a change asked of it: all but removing it.
    pub fn refusal(&self) -> String {
        format!("This version of Codealong can't read {}. Change it in a version that does, or remove it.", self.called())
    }
}

/// What the windows are told while there are schedules this version can't read: that they aren't
/// running, which unless the Schedules view is open nothing else would say. One notice for them
/// all; its title counts them, so one more shows it again after it's put away.
pub fn notice(file: &File) -> Option<crate::model::Notice> {
    let names: Vec<String> = file.unread.iter().map(Unread::short).collect();
    let (title, them, are) = match names.len() {
        0 => return None,
        1 => ("A schedule isn't running".to_string(), "it", "it is"),
        n => (format!("{n} schedules aren't running"), "them", "they are"),
    };
    let named = match names.as_slice() {
        [one] => one.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} others", rest.len()),
        [] => String::new(),
    };
    let text = format!("This version of Codealong can't read {named} in schedules.json. It keeps {them} as {are} and runs your other schedules. Update Codealong to run {them}, or delete {them} in Schedules.");
    Some(crate::model::Notice { key: "schedules-unread".into(), title, text, ..Default::default() })
}

/// Why an entry doesn't read, from serde's word for it: a kind this version doesn't know, where it's
/// that. Where in the entry is left out, as it's no help in the file.
fn why(e: &serde_json::Error) -> String {
    let said = e.to_string();
    let said = said.rsplit_once(" at line ").map_or(said.as_str(), |(s, _)| s);
    match said.strip_prefix("unknown variant `").and_then(|r| r.split_once('`')) {
        Some((kind, _)) => format!("It's a kind this version doesn't know ({kind})."),
        None => format!("It doesn't read: {said}."),
    }
}

/// Removes the one a name or id names that this version can't read, with what's noted of its runs
/// unless another in the file has its id. Its id.
pub(super) fn remove_in(support: &std::path::Path, name: &str, now: i64) -> anyhow::Result<String> {
    let (removed, held) = super::change_in(support, |file| {
        let removed = file.remove_unread(name, now).ok_or_else(|| file.missing(name))?;
        let held = file.holds(&removed);
        Ok((removed, held))
    })?;
    if !held {
        super::change_runs_in(support, |r| {
            r.of.remove(&removed);
            r.fired.retain(|f| f.schedule != removed);
        })?;
    }
    Ok(removed)
}

impl File {
    /// Whether a schedule of this id is in the file, read or not: what's noted of it stays.
    pub fn holds(&self, id: &str) -> bool {
        self.schedules.iter().any(|s| s.id == id) || self.unread.iter().any(|u| u.id.as_deref() == Some(id))
    }

    /// The one this version can't read that a name or id names, as `find` looks for one it can.
    pub fn find_unread(&self, name: &str) -> Option<&Unread> {
        self.unread_at(name).map(|i| &self.unread[i])
    }

    /// Takes out the one a name or id names that this version can't read.
    fn take_unread(&mut self, name: &str) -> Option<Unread> {
        self.unread_at(name).map(|i| self.unread.remove(i))
    }

    /// Removes the one a name or id names that this version can't read, the one change made to it,
    /// as one it can read is removed: your other machines are told it went, if they share it, unless
    /// one this version reads has its id too (a copy made by hand), which stays. Its id, for what's
    /// noted of it to go too; none when there's none of that name.
    pub fn remove_unread(&mut self, name: &str, now: i64) -> Option<String> {
        let u = self.take_unread(name)?;
        let id = u.id.unwrap_or_default();
        if u.shared && !id.is_empty() && !self.holds(&id) {
            self.gone.push(codealong_peer::schedules::Gone { id: id.clone(), at: now });
        }
        Some(id)
    }

    fn unread_at(&self, name: &str) -> Option<usize> {
        let name = super::wanted(name)?;
        self.unread.iter().position(|u| u.id.as_deref() == Some(name)).or_else(|| self.unread.iter().position(|u| u.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(name))))
    }

    /// Why a name names no schedule this version can change: one it can't read, or none at all.
    pub fn missing(&self, name: &str) -> anyhow::Error {
        match self.find_unread(name) {
            Some(u) => anyhow::anyhow!(u.refusal()),
            None => anyhow::anyhow!("There's no schedule named {}. `codealong schedule list` lists them.", name.trim()),
        }
    }

    /// A word from another machine that a schedule your machines share went: a copy of it here this
    /// version can't read goes too, if it's from before then, as one it can read would.
    pub fn drop_unread_gone(&mut self, g: &codealong_peer::schedules::Gone) {
        self.unread.retain(|u| !(u.id.as_deref() == Some(g.id.as_str()) && u.shared && u.updated_at.unwrap_or_default() < g.at));
    }

    /// Whether one of this id this version can't read was changed at `than` or later (and is shared,
    /// when that's asked).
    pub fn unread_newer(&self, id: &str, than: i64, shared: bool) -> bool {
        self.unread.iter().any(|u| u.id.as_deref() == Some(id) && (u.shared || !shared) && u.updated_at.unwrap_or_default() >= than)
    }

    /// Another machine's copy of a schedule this version reads, of the id of one here it can't (that
    /// machine changed it back to what this version knows, say): in its place when it's newer, and
    /// dropped when it isn't. Given back when there's none of its id here.
    pub fn in_place_of_unread(&mut self, theirs: Schedule) -> Option<Schedule> {
        let Some(i) = self.unread.iter().position(|u| u.id.as_deref() == Some(theirs.id.as_str())) else { return Some(theirs) };
        if theirs.updated_at > self.unread[i].updated_at.unwrap_or_default() {
            let u = self.unread.remove(i);
            let at = match &u.after {
                None => 0,
                Some(after) => self.schedules.iter().position(|s| &s.id == after).map_or(self.schedules.len(), |p| p + 1),
            };
            self.schedules.insert(at, theirs);
        }
        None
    }

    /// The entries as they're written: each this version can't read after the schedule it came after
    /// (the first of that id), at the start when it came first, and where it was in the list when
    /// the one it came after has gone.
    fn entries(&self) -> Vec<Entry<'_>> {
        let ids: HashSet<&str> = self.schedules.iter().map(|s| s.id.as_str()).collect();
        let mut out: Vec<Entry> = self.unread.iter().filter(|u| u.after.is_none()).map(Entry::Unread).collect();
        let mut placed = HashSet::new();
        for s in &self.schedules {
            out.push(Entry::Read(self.entry(s)));
            if placed.insert(s.id.as_str()) {
                out.extend(self.unread.iter().filter(|u| u.after.as_deref() == Some(s.id.as_str())).map(Entry::Unread));
            }
        }
        for u in self.unread.iter().filter(|u| u.after.as_deref().is_some_and(|a| !ids.contains(a))) {
            out.insert(u.at.min(out.len()), Entry::Unread(u));
        }
        out
    }
}

enum Entry<'a> {
    Read(kept::Entry<'a>),
    Unread(&'a Unread),
}

impl Serialize for Entry<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Entry::Read(entry) => entry.serialize(s),
            Entry::Unread(u) => RawValue::from_string(u.raw.clone()).map_err(S::Error::custom)?.serialize(s),
        }
    }
}

impl Serialize for File {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut file = s.serialize_struct("File", 2)?;
        file.serialize_field("schedules", &self.entries())?;
        if self.gone.is_empty() {
            file.skip_field("gone")?;
        } else {
            file.serialize_field("gone", &self.gone)?;
        }
        file.end()
    }
}

impl<'de> Deserialize<'de> for File {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Written {
            schedules: Vec<Box<RawValue>>,
            gone: Vec<codealong_peer::schedules::Gone>,
        }
        let written = Written::deserialize(d)?;
        let mut file = File { gone: written.gone, ..File::default() };
        let mut after = None;
        for (at, raw) in written.schedules.into_iter().enumerate() {
            match serde_json::from_str::<Schedule>(raw.get()) {
                Ok(s) => {
                    after = Some(s.id.clone());
                    file.as_read.push(kept::AsRead::here(&s, raw));
                    file.schedules.push(s);
                }
                Err(e) => file.unread.push(Unread::of(&raw, after.clone(), at, &e)),
            }
        }
        Ok(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file as Codealong writes it today, with the second of three schedules a kind from a later
    /// version, with a field of its own.
    fn from_the_future() -> (String, File) {
        use super::super::{WatchMode, When};
        let s = |id: &str, name: &str, when: When| Schedule { id: id.into(), name: name.into(), when, created_at: 1, updated_at: 2, ..Schedule::default() };
        let daily = When::Time { rule: "daily 9:00".into() };
        let watch = When::Watch { command: "./sky".into(), every: "1h".into(), mode: WatchMode::Lines };
        let written = File { schedules: vec![s("s-1", "Morning", daily.clone()), s("s-2", "Later", watch), s("s-3", "Evening", daily)], ..File::default() };
        let text = String::from_utf8(serde_json::to_vec_pretty(&written).unwrap()).unwrap();
        let id = text.lines().find(|l| l.contains("\"s-2\"")).unwrap();
        let indent = &id[..id.len() - id.trim_start().len()];
        let text = text.replace("\"watch\"", "\"someday\"").replace(id, &format!("{id}\n{indent}\"stars\": \"right\","));
        (text.clone(), serde_json::from_str(&text).unwrap())
    }

    #[test]
    fn a_schedule_of_a_kind_from_the_future_is_kept_as_it_is_and_the_rest_read() {
        let (text, file) = from_the_future();
        assert!(text.contains("\"someday\"") && text.contains("\"stars\": \"right\",\n"), "{text}");
        assert_eq!(file.schedules.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["s-1", "s-3"]);
        let u = &file.unread[0];
        assert_eq!((u.id.as_deref(), u.name.as_deref(), u.updated_at, u.after.as_deref(), u.at), (Some("s-2"), Some("Later"), Some(2), Some("s-1"), 1));
        assert_eq!(u.why, "It's a kind this version doesn't know (someday).");
        assert!(file.holds("s-2") && file.find("s-2").is_none() && file.find_unread("later").is_some());
        assert_eq!(file.missing("Later").to_string(), "This version of Codealong can't read “Later”. Change it in a version that does, or remove it.");
        assert!(file.missing("Nope").to_string().starts_with("There's no schedule named Nope."));

        // Written again unchanged, it's byte for byte what was read.
        assert_eq!(String::from_utf8(serde_json::to_vec_pretty(&file).unwrap()).unwrap(), text);
        // With the others changed, its own text is as it was, still second.
        let mut changed = file.clone();
        changed.schedules[0].paused = true;
        changed.schedules[1].name = "Night".into();
        let after = String::from_utf8(serde_json::to_vec_pretty(&changed).unwrap()).unwrap();
        assert!(after.contains(&u.raw) && after.contains("\"paused\": true") && after.contains("Night"), "{after}");
        let back: File = serde_json::from_str(&after).unwrap();
        assert_eq!((back.schedules[0].id.as_str(), back.unread[0].after.as_deref(), back.schedules[1].id.as_str()), ("s-1", Some("s-1"), "s-3"));
        // The one it came after gone, it keeps its place in the list; first, it stays first.
        changed.schedules.remove(0);
        let back: File = serde_json::from_str(&serde_json::to_string(&changed).unwrap()).unwrap();
        assert_eq!((back.unread[0].at, back.unread[0].after.as_deref()), (1, Some("s-3")));
        let first = File { unread: vec![Unread { after: None, ..u.clone() }], ..changed.clone() };
        let back: File = serde_json::from_str(&serde_json::to_string(&first).unwrap()).unwrap();
        assert_eq!((back.unread[0].at, back.unread[0].after.as_deref()), (0, None));
    }

    /// As the file is changed under its lock (`change_in`): written back unchanged it's byte for byte
    /// as it was; a change to another leaves its text as it was; a save can't take its id; removing
    /// it is the one change made to it, and your other machines are told, if they share it.
    #[test]
    fn written_under_its_lock_it_comes_back_as_it_was_and_only_goes_when_removed() {
        let dir = crate::store::test_dir("schedules-unread");
        let path = dir.join("schedules.json");
        let (text, _) = from_the_future();
        std::fs::write(&path, &text).unwrap();
        super::super::change_in(&dir, |_| Ok(())).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        super::super::change_in(&dir, |f| {
            f.schedules[0].paused = true;
            Ok(())
        })
        .unwrap();
        let file = super::super::load_in(&dir).unwrap();
        assert!(file.schedules[0].paused && std::fs::read_to_string(&path).unwrap().contains(&file.unread[0].raw));
        let cfg = crate::config::Config::default();
        let taken = Schedule { id: "s-2".into(), name: "Mine now".into(), ..file.schedules[0].clone() };
        let refused = super::super::save_in(&dir, taken, None, None, &cfg, 5, &super::super::rule::Local).unwrap_err();
        assert!(refused.to_string().starts_with("This version of Codealong can't read “Later”"), "{refused}");
        let named = Schedule { id: String::new(), name: "later".into(), ..file.schedules[0].clone() };
        assert!(super::super::save_in(&dir, named, None, None, &cfg, 5, &super::super::rule::Local).unwrap_err().to_string().contains("named later already"));

        let mut shared = file.clone();
        shared.unread[0].shared = true;
        assert_eq!(shared.remove_unread("codealong://schedule/s-2", 9), Some("s-2".into()));
        assert_eq!((shared.unread.len(), shared.gone.len(), shared.gone[0].at), (0, 1, 9));
        let mut mine = file;
        assert_eq!((mine.remove_unread("Later", 9), mine.gone.len()), (Some("s-2".into()), 0));
        assert_eq!(mine.remove_unread("Later", 9), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn removing_one_leaves_the_one_that_reads_with_its_id() {
        let dir = crate::store::test_dir("schedules-unread-twin");
        // A copy made by hand and broken, its id left as it was.
        let (_, mut file) = from_the_future();
        file.schedules[1].id = "s-2".into();
        // Shared by its own text, which is all that's written of it.
        file.unread[0].raw = file.unread[0].raw.replacen('{', r#"{"runsOn": {"kind": "every"},"#, 1);
        std::fs::write(dir.join("schedules.json"), serde_json::to_vec_pretty(&file).unwrap()).unwrap();
        super::super::change_runs_in(&dir, |r| {
            r.of.insert("s-2".into(), Default::default());
        })
        .unwrap();
        assert!(super::super::load_in(&dir).unwrap().unread[0].shared);
        assert_eq!(remove_in(&dir, "s-2", 9).unwrap(), "s-2");
        let left = super::super::load_in(&dir).unwrap();
        assert_eq!(left.schedules.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Morning", "Evening"]);
        assert!(left.unread.is_empty() && left.gone.is_empty(), "your other machines keep the one that reads");
        assert!(super::super::load_runs_in(&dir).unwrap().of.contains_key("s-2"), "what's noted is the other's too");
        // None of it left to remove, the one that reads still stays.
        assert!(remove_in(&dir, "s-2", 10).is_err());
        assert_eq!(super::super::load_in(&dir).unwrap().schedules.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_notice_says_which_arent_running() {
        let (_, file) = from_the_future();
        assert_eq!(notice(&File::default()), None);
        let one = notice(&file).unwrap();
        assert_eq!((one.key.as_str(), one.title.as_str()), ("schedules-unread", "A schedule isn't running"));
        assert_eq!(one.text, "This version of Codealong can't read “Later” in schedules.json. It keeps it as it is and runs your other schedules. Update Codealong to run it, or delete it in Schedules.");
        let unread = |name: Option<&str>, id: Option<&str>, at| Unread { name: name.map(String::from), id: id.map(String::from), at, ..Unread::default() };
        let many = File { unread: vec![unread(Some("Later"), Some("s-2"), 1), unread(None, Some("s-5"), 4), unread(None, None, 6), unread(Some("Soon"), None, 7)], ..File::default() };
        let n = notice(&many).unwrap();
        assert_eq!(n.title, "4 schedules aren't running");
        assert!(n.text.starts_with("This version of Codealong can't read “Later”, s-5 and 2 others in schedules.json. It keeps them as they are"), "{}", n.text);
        let three = File { unread: many.unread[..3].to_vec(), ..File::default() };
        assert!(notice(&three).unwrap().text.contains("“Later”, s-5 and entry 7 in schedules.json"));
    }

    #[test]
    fn any_entry_that_doesnt_read_is_kept_and_a_file_that_isnt_a_list_doesnt_read() {
        let file: File = serde_json::from_str(r#"{"schedules": [
            {"id": "s-1", "name": "Sends", "run": {"to": "carrier-pigeon"}},
            {"id": "s-2", "perDay": "twice"},
            {"id": "s-3", "name": "Wakes", "run": {"to": "bot", "bot": "b-1"}, "runsOn": {"kind": "one"}, "when": {"kind": "spare-time"}},
            7,
            {"id": "s-4"}
        ], "gone": [{"id": "s-0", "at": 5}]}"#).unwrap();
        assert_eq!(file.schedules.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["s-4"]);
        assert_eq!(file.gone.len(), 1);
        let whys: Vec<&str> = file.unread.iter().map(|u| u.why.as_str()).collect();
        assert_eq!(whys[0], "It's a kind this version doesn't know (carrier-pigeon).");
        assert!(whys[1].starts_with("It doesn't read: invalid type: string \"twice\""), "{}", whys[1]);
        let wakes = &file.unread[2];
        assert_eq!((wakes.bot.as_deref(), wakes.shared), (Some("b-1"), true));
        let nothing = &file.unread[3];
        assert_eq!((nothing.id.as_deref(), nothing.called(), nothing.shown().entry), (None, "entry 4 of schedules.json".to_string(), 4));
        assert_eq!(file.unread[1].called(), "s-2");
        // Written back, each is where it was.
        let back: File = serde_json::from_str(&serde_json::to_string(&file).unwrap()).unwrap();
        assert_eq!(back, file);

        for whole in [r#"{"schedules": {"id": "s-1"}}"#, r#"{"schedules": [], "gone": "yesterday"}"#, "[1, 2]", "{"] {
            assert!(serde_json::from_str::<File>(whole).is_err(), "{whole}");
        }
    }
}
