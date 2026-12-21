//! What this version of Codealong doesn't know of a schedule it does read: a field a newer version
//! added, at the top of its entry in schedules.json or inside its `when`, `run`, `runsOn` or
//! another object of its own. serde passes such a field over, so **the schedule runs here without
//! it**, as this version would have run it before the field was there; it's only kept, for the
//! version that knows it. (An entry that doesn't read at all is unread.rs's, and doesn't run.)
//!
//! Each entry's text is held as it was read (`AsRead`) beside the schedules, and an entry is
//! written from both (`Entry`):
//! - one nothing changed goes back as its text was, byte for byte, its fields where they were;
//! - one that changed is written as this version has it now, then what it doesn't know of the old
//!   text. What it doesn't know is what its own round trip of that text drops, and only that is
//!   carried: a field it does know and a change cleared stays cleared. A field inside an object
//!   goes when a change takes that object away (`runsOn`, once it's this machine's alone).
//!
//! It goes to your other machines with the schedule as well (`File::as_written`, machines.rs
//! `outgoing`), or a change made here would take the field off the machine that knows it; and
//! another machine's newer copy brings its own (`File::as_theirs`), those it no longer has gone.

use std::sync::Arc;

use serde::de::{MapAccess, Visitor};
use serde::ser::{Error as _, SerializeMap, Serializer};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;
use serde_json::Value;

use super::{File, Schedule};

/// A schedule's entry as it was read.
#[derive(Clone, Debug, PartialEq)]
pub struct AsRead {
    id: String,
    text: Arc<str>,
    /// It's schedules.json's own text, written back as it is while nothing changed; another
    /// machine's copy is laid out as the feed has it, so only its fields are taken.
    here: bool,
}

impl AsRead {
    pub(super) fn here(s: &Schedule, text: Box<RawValue>) -> AsRead {
        AsRead { id: s.id.clone(), text: Box::<str>::from(text).into(), here: true }
    }
}

impl File {
    /// The text a schedule was read from: of several of one id (a hand edit), the one it still is.
    fn text_of(&self, s: &Schedule) -> Option<&AsRead> {
        let of_id: Vec<&AsRead> = self.as_read.iter().filter(|r| r.id == s.id).collect();
        let same = |r: &&&AsRead| serde_json::from_str::<Schedule>(&r.text).is_ok_and(|read| read == *s);
        match of_id.as_slice() {
            [] | [_] => of_id.first().copied(),
            [first, ..] => Some(of_id.iter().find(same).unwrap_or(first)),
        }
    }

    /// A schedule's entry, as it's written.
    pub(super) fn entry<'a>(&'a self, s: &'a Schedule) -> Entry<'a> {
        Entry { schedule: s, was: self.text_of(s) }
    }

    /// A schedule of this file as another machine is told of it: `as_told`, with what this version
    /// doesn't know of it.
    pub fn as_written(&self, s: &Schedule, as_told: &Schedule) -> Value {
        serde_json::to_value(Entry { schedule: as_told, was: self.text_of(s) }).unwrap_or_default()
    }

    /// The schedule of this id is another machine's copy now: what this version doesn't know of it
    /// is what that copy has.
    pub fn as_theirs(&mut self, id: &str, copy: &Value) {
        self.as_read.retain(|r| r.id != id);
        self.as_read.push(AsRead { id: id.into(), text: copy.to_string().into(), here: false });
    }
}

/// A schedule's entry in schedules.json, from the schedule as it is now and its text as it was read.
pub(super) struct Entry<'a> {
    schedule: &'a Schedule,
    was: Option<&'a AsRead>,
}

impl Serialize for Entry<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let Some(was) = self.was else { return self.schedule.serialize(s) };
        let read: Schedule = serde_json::from_str(&was.text).map_err(S::Error::custom)?;
        if was.here && read == *self.schedule {
            return RawValue::from_string(was.text.to_string()).map_err(S::Error::custom)?.serialize(s);
        }
        let now = serde_json::to_string(self.schedule).map_err(S::Error::custom)?;
        let read = serde_json::to_string(&read).map_err(S::Error::custom)?;
        let with = With { now: &now, read: Some(&read), was: Some(&was.text) };
        // What it's written as reads as the schedule it is, whatever is carried: a field that would
        // change what runs here (one a kind it's just been given does know) is left behind.
        let reads_as = |text: String| serde_json::from_str::<Schedule>(&text).and_then(|s| serde_json::to_string(&s));
        if serde_json::to_string(&with).and_then(reads_as).is_ok_and(|text| text == now) {
            with.serialize(s)
        } else {
            self.schedule.serialize(s)
        }
    }
}

/// A value as this version writes it now, with what its text had (`was`) that this version's own
/// round trip of that text (`read`) dropped, at every level both are objects.
struct With<'a> {
    now: &'a str,
    read: Option<&'a str>,
    was: Option<&'a str>,
}

impl Serialize for With<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let Some(now) = Fields::of(Some(self.now)) else {
            return serde_json::from_str::<Value>(self.now).map_err(S::Error::custom)?.serialize(s);
        };
        let (read, was) = (Fields::of(self.read).unwrap_or_default(), Fields::of(self.was).unwrap_or_default());
        let mut map = s.serialize_map(None)?;
        for (key, value) in &now.0 {
            map.serialize_entry(key, &With { now: value.get(), read: read.get(key), was: was.get(key) })?;
        }
        for (key, value) in was.0.iter().filter(|(key, _)| read.get(key).is_none() && now.get(key).is_none()) {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

/// An object's fields in the order they're written, each value as its own text: serde_json's own
/// map sorts them.
#[derive(Default)]
struct Fields<'a>(Vec<(String, &'a RawValue)>);

impl<'a> Fields<'a> {
    /// None for what isn't an object.
    fn of(text: Option<&'a str>) -> Option<Fields<'a>> {
        text.and_then(|t| serde_json::from_str(t).ok())
    }

    fn get(&self, key: &str) -> Option<&'a str> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v.get())
    }
}

impl<'de> Deserialize<'de> for Fields<'de> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Read;
        impl<'de> Visitor<'de> for Read {
            type Value = Fields<'de>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut fields = Vec::new();
                while let Some(field) = map.next_entry()? {
                    fields.push(field);
                }
                Ok(Fields(fields))
            }
        }
        d.deserialize_map(Read)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{change_in, load_in, rule, save_in, Run, RunsOn, When};
    use super::*;

    /// A file as Codealong writes it, its first schedule with a field from a later version at the
    /// end of each of its objects.
    fn from_the_future() -> String {
        let s = |id: &str, name: &str| Schedule {
            id: id.into(),
            name: name.into(),
            when: When::Time { rule: "daily 9:00".into() },
            only_if: "./ready".into(),
            run: Run { prompt: "Look".into(), model: Some("opus".into()), ..Run::default() },
            per_day: Some(3),
            runs_on: RunsOn::One { prefer: "mini".into() },
            created_at: 1,
            updated_at: 2,
            ..Schedule::default()
        };
        let file = File { schedules: vec![s("s-1", "Morning"), s("s-2", "Evening")], ..File::default() };
        let text = serde_json::to_string_pretty(&file).unwrap();
        let (first, rest) = text.split_once("    },\n    {").unwrap();
        let mut first = first.to_string();
        for (last, field) in [
            (r#"        "rule": "daily 9:00""#, r#""skip": { "days": ["sat"],   "until": 1.10 }"#),
            (r#"        "freshAfter": """#, r#""budget": 12345678901234567890123"#),
            (r#"        "prefer": "mini""#, r#""avoid": ["studio"]"#),
        ] {
            assert_eq!(first.matches(last).count(), 1, "{first}");
            first = first.replace(last, &format!("{last},\n        {field}"));
        }
        format!("{},\n      \"stars\": {{\n        \"right\": true\n      }}\n    }},\n    {{{rest}", first.trim_end())
    }

    fn written(file: &File) -> String {
        serde_json::to_string_pretty(file).unwrap()
    }

    const FIELDS: [&str; 4] = [r#""skip": { "days": ["sat"],   "until": 1.10 }"#, r#""budget": 12345678901234567890123"#, r#""avoid": ["studio"]"#, "\"stars\": {\n        \"right\": true\n      }"];

    /// Through the file's own lock and writer: written back unchanged, with that schedule paused, and
    /// with another edited, each field is where it was and as it was; and what runs is the schedule
    /// without them.
    #[test]
    fn a_field_from_the_future_survives_every_write_at_every_level() {
        let dir = crate::store::test_dir("schedules-kept");
        let path = dir.join("schedules.json");
        let read = || std::fs::read_to_string(&path).unwrap();
        let text = from_the_future();
        std::fs::write(&path, &text).unwrap();
        let file = load_in(&dir).unwrap();
        assert_eq!((file.schedules.len(), file.unread.len()), (2, 0));
        assert_eq!(file.schedules[0], Schedule { id: "s-1".into(), name: "Morning".into(), ..file.schedules[1].clone() }, "it runs as one without them does");

        change_in(&dir, |_| Ok(())).unwrap();
        assert_eq!(read(), text);
        let paused = |on: bool| change_in(&dir, |f| { f.schedules[0].paused = on; Ok(()) }).unwrap();
        paused(true);
        assert_eq!(read(), text.replacen("\"paused\": false", "\"paused\": true", 1));
        change_in(&dir, |f| { f.schedules[1].name = "Night".into(); Ok(()) }).unwrap();
        paused(false);
        assert_eq!(read(), text.replace("Evening", "Night"));

        // As the window and the command save it: the whole schedule, as this version knows it.
        let edited = Schedule { name: "Early".into(), when: When::Time { rule: "daily 7:00".into() }, runs_on: RunsOn::Every, ..load_in(&dir).unwrap().schedules[0].clone() };
        let edited: Schedule = serde_json::from_str(&serde_json::to_string(&edited).unwrap()).unwrap();
        save_in(&dir, edited, None, None, &crate::config::Config::default(), 5, &rule::Local).unwrap();
        let after = read();
        assert!(after.contains("daily 7:00") && FIELDS.iter().all(|f| after.contains(f)), "{after}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Only what this version doesn't know is carried: what an edit cleared of what it does isn't
    /// brought back from the old text, whether it's written when it's empty (`onlyIf`) or left out.
    #[test]
    fn a_field_this_version_knows_stays_cleared() {
        let mut file: File = serde_json::from_str(&from_the_future()).unwrap();
        let s = &mut file.schedules[0];
        (s.only_if, s.per_day, s.run.model) = (String::new(), None, None);
        s.runs_on = RunsOn::One { prefer: String::new() };
        let cleared = s.clone();
        let text = written(&file);
        let back: File = serde_json::from_str(&text).unwrap();
        assert_eq!(back.schedules[0], cleared);
        assert!(FIELDS.iter().all(|f| text.contains(f)), "{text}");
        let entry = &text[..text.find("\"s-2\"").unwrap()];
        assert!(!entry.contains("perDay") && !entry.contains("model") && !entry.contains("prefer") && entry.contains("\"onlyIf\": \"\""), "{entry}");

        // One inside an object goes when the object does; the rest stay.
        file.schedules[0].runs_on = RunsOn::This;
        let text = written(&file);
        assert!(!text[..text.find("\"s-2\"").unwrap()].contains("runsOn") && !text.contains(FIELDS[2]), "{text}");
        assert!([0, 1, 3].iter().all(|&i| text.contains(FIELDS[i])), "{text}");
    }

    /// What's carried never changes what runs: a field its old kind didn't know and its new one does
    /// is left behind. An entry written by hand stays as it was written until it's changed.
    #[test]
    fn what_is_carried_never_changes_what_runs() {
        let text = r#"{"schedules": [{"id": "s-1", "runsOn": {"kind": "this", "prefer": "studio"}}, {"id": "s-2","name":"Mine",  "stars": 1}]}"#;
        let mut file: File = serde_json::from_str(text).unwrap();
        assert!(written(&file).contains(r#"{"id": "s-1", "runsOn": {"kind": "this", "prefer": "studio"}}"#));
        file.schedules[0].runs_on = RunsOn::One { prefer: String::new() };
        let text = written(&file);
        assert!(text.contains(r#"{"id": "s-2","name":"Mine",  "stars": 1}"#), "{text}");
        assert_eq!(serde_json::from_str::<File>(&text).unwrap().schedules, file.schedules);
        // Two of one id, by a hand edit: each keeps its own.
        let twice = r#"{"schedules": [{"id": "s-1", "name": "A", "stars": 1}, {"id": "s-1", "name": "B", "stars": 2}]}"#;
        let twice: File = serde_json::from_str(twice).unwrap();
        assert!(written(&twice).contains(r#""name": "A", "stars": 1"#) && written(&twice).contains(r#""name": "B", "stars": 2"#));
        // A schedule that goes takes its fields with it.
        file.schedules.retain(|s| s.id != "s-2");
        assert!(!written(&file).contains("stars"));
    }
}
