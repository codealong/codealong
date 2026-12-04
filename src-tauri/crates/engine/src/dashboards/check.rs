//! What a dashboard's writer may give it, checked as it's written: names and ids of the shapes
//! they have, links Codealong can show, dates it can read, and no more than a window draws or a
//! file should hold. A write that doesn't fit is turned down whole, saying what to change, so an
//! agent can put it right and write again. Ids left out are made from titles and labels here.

use std::collections::HashSet;

use anyhow::{bail, Result};

use super::{Body, Content, Entry, Item, Stat};

/// The most sections a dashboard has.
pub const MOST_SECTIONS: usize = 30;
const MOST_NAME: usize = 100;
const MOST_TITLE: usize = 120;
const MOST_SOURCE: usize = 300;
const MOST_STATS: usize = 12;
const MOST_ITEMS: usize = 500;
const MOST_LINKS: usize = 10;
const MOST_TAGS: usize = 10;
const MOST_LOG: usize = 50;
const MOST_NOTE: usize = 20_000;
const MOST_DETAIL: usize = 10_000;
const MOST_LINE: usize = 300;
const MOST_ENTRY: usize = 1_000;
/// A custom section's page, and the data it's given, each.
pub const MOST_PAGE: usize = 256 * 1024;

/// A dashboard's id, as `new_id` makes them: nothing that could name another file.
pub fn id(id: &str) -> Result<()> {
    if id.is_empty() || id.len() > 40 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        bail!("{id} isn't a dashboard's id.");
    }
    Ok(())
}

/// A dashboard's name, trimmed.
pub fn name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        bail!("A dashboard needs a name.");
    }
    if name.chars().count() > MOST_NAME {
        bail!("A dashboard's name is {MOST_NAME} characters at most.");
    }
    Ok(name.to_string())
}

/// What a text comes to as an id: lowercase letters, digits and dashes.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out: String = out.trim_end_matches('-').chars().take(40).collect();
    out.trim_end_matches('-').to_string()
}

/// The id a thing left without one takes, from its title or label: its slug, or for one with no
/// letters or digits a slug has (`稼働率`), one made from the words themselves, so the same words
/// always come to the same id.
pub fn id_of(text: &str) -> String {
    let s = slug(text);
    if !s.is_empty() {
        return s;
    }
    let h = text.trim().bytes().fold(0x811c_9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
    format!("x-{h:08x}")
}

/// A section's id: lowercase letters, digits and dashes.
pub fn section_id(id: &str) -> Result<()> {
    if id.is_empty() || id.len() > 40 || !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        let like = Some(slug(id)).filter(|s| !s.is_empty()).unwrap_or_else(|| "vulnerabilities".into());
        bail!("A section's id is lowercase letters, digits and dashes, 40 at most: {id:?} isn't one (`{like}` would be).");
    }
    Ok(())
}

/// A link a dashboard can show: a web page, a PR, a session or a todo.
pub fn link(l: &str) -> Result<()> {
    let ok = if let Some(rest) = l.strip_prefix("https://").or_else(|| l.strip_prefix("http://")) {
        !rest.is_empty() && !l.chars().any(char::is_whitespace)
    } else if let Some(rest) = l.strip_prefix("pr:") {
        rest.split_once('#').is_some_and(|(repo, n)| repo.split('/').filter(|p| !p.is_empty()).count() == 2 && n.parse::<u64>().is_ok())
    } else if let Some(rest) = l.strip_prefix("session:").or_else(|| l.strip_prefix("todo:")) {
        !rest.is_empty() && !rest.chars().any(char::is_whitespace)
    } else {
        false
    };
    if !ok {
        bail!("A link is https://…, pr:owner/name#12, session:<key> or todo:<id>; {l:?} is none of them.");
    }
    Ok(())
}

fn links(links: &[String], what: &str) -> Result<()> {
    if links.len() > MOST_LINKS {
        bail!("{what} has {} links; {MOST_LINKS} at most.", links.len());
    }
    links.iter().try_for_each(|l| link(l))
}

fn most(text: &str, most: usize, what: &str) -> Result<()> {
    let n = text.chars().count();
    if n > most {
        bail!("{what} is {n} characters; {most} at most.");
    }
    Ok(())
}

fn some(text: &Option<String>, n: usize, what: &str) -> Result<()> {
    text.as_deref().map_or(Ok(()), |t| most(t, n, what))
}

/// A day as `YYYY-MM-DD`, one the calendar has (todos.rs `clean_due`, whose spelling it must
/// have already): `2026-02-31` is no day.
pub fn day(text: &str) -> Result<()> {
    if crate::todos::clean_due(text).as_deref() != Some(text) {
        bail!("{text:?} isn't a day written YYYY-MM-DD.");
    }
    Ok(())
}

/// What a writer gives a section, put right where it can be (a title made from the section's id,
/// ids from titles and labels, a feed's times) and checked.
pub fn body(b: &mut Body, section: &str, now: i64) -> Result<()> {
    b.title = b.title.trim().to_string();
    if b.title.is_empty() {
        b.title = title_of(section);
    }
    most(&b.title, MOST_TITLE, "A section's title")?;
    some(&b.source, MOST_SOURCE, "A section's source")?;
    if let Some(after) = b.stale_after.as_deref() {
        if crate::schedules::duration_ms(after).is_none() {
            bail!("staleAfter is a length of time: 26h, 8d, 90m; not {after:?}.");
        }
    }
    match &mut b.content {
        Content::Stats { stats } => check_stats(stats),
        Content::Items { items, .. } => check_items(items),
        Content::Feed { entries } => check_entries(entries, now),
        Content::Note { text } => most(text, MOST_NOTE, "A note"),
        Content::Live { board, since } => {
            if board.trim().is_empty() {
                bail!("A live section names a board of the project, by its name or id.");
            }
            match since.as_deref() {
                Some(s) if crate::schedules::duration_ms(s).is_none() => bail!("A live section's since is a length of time: 7d, 24h; not {s:?}."),
                _ => Ok(()),
            }
        }
        Content::Custom { html, data } => {
            if html.trim().is_empty() {
                bail!("A custom section needs its page's HTML.");
            }
            if html.len() > MOST_PAGE {
                bail!("A custom section's page is {} KB; {} KB at most.", html.len() / 1024, MOST_PAGE / 1024);
            }
            let data_len = serde_json::to_string(data).map(|s| s.len()).unwrap_or(0);
            if data_len > MOST_PAGE {
                bail!("A custom section's data is {} KB; {} KB at most.", data_len / 1024, MOST_PAGE / 1024);
            }
            Ok(())
        }
    }
}

/// A section's title made from its id: `upcoming-obligations` is Upcoming obligations.
pub fn title_of(id: &str) -> String {
    let words = id.replace('-', " ");
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Gives each thing without an id one made from `name`, kept apart from the others'.
fn give_ids<T>(things: &mut [T], id: fn(&mut T) -> &mut String, name: fn(&T) -> &str) {
    let mut seen = HashSet::new();
    for t in things.iter_mut() {
        let base = if id(t).trim().is_empty() { id_of(name(t)) } else { id(t).trim().to_string() };
        let mut candidate = base.clone();
        let mut n = 2;
        while !seen.insert(candidate.clone()) {
            candidate = format!("{base}-{n}");
            n += 1;
        }
        *id(t) = candidate;
    }
}

fn check_stats(stats: &mut [Stat]) -> Result<()> {
    if stats.is_empty() || stats.len() > MOST_STATS {
        bail!("A section of headline numbers has 1 to {MOST_STATS} of them; this one has {}.", stats.len());
    }
    give_ids(stats, |s| &mut s.id, |s| &s.label);
    for s in stats.iter() {
        if s.label.trim().is_empty() {
            bail!("Each headline number needs a label.");
        }
        most(&s.label, 60, "A headline number's label")?;
        most(&s.value, 40, "A headline number's value")?;
        some(&s.detail, 160, "A headline number's detail")?;
        if let Some(l) = &s.link {
            link(l)?;
        }
        if s.trend.len() > super::KEEP_POINTS || s.trend.iter().any(|v| !v.is_finite()) {
            bail!("A headline number's trend is {} numbers at most.", super::KEEP_POINTS);
        }
    }
    Ok(())
}

fn check_items(items: &mut [Item]) -> Result<()> {
    if items.len() > MOST_ITEMS {
        bail!("A section lists {MOST_ITEMS} items at most; this one has {}.", items.len());
    }
    give_ids(items, |i| &mut i.id, |i| &i.title);
    items.iter().try_for_each(check_item)
}

fn check_item(i: &Item) -> Result<()> {
    if i.title.trim().is_empty() {
        bail!("Each item needs a title.");
    }
    most(&i.title, MOST_LINE, "An item's title")?;
    some(&i.sub, MOST_LINE, "An item's sub")?;
    some(&i.detail, MOST_DETAIL, "An item's detail")?;
    some(&i.group, 60, "An item's group")?;
    if let Some(d) = &i.due {
        day(d)?;
    }
    if let Some(s) = &i.since {
        if day(s).is_err() && crate::util::parse_rfc3339_ms(s).is_none() {
            bail!("An item's since is a day (YYYY-MM-DD) or a time in RFC 3339; not {s:?}.");
        }
    }
    if i.tags.len() > MOST_TAGS || i.tags.iter().any(|t| t.chars().count() > 40) {
        bail!("An item has {MOST_TAGS} tags at most, each 40 characters at most.");
    }
    if i.log.len() > MOST_LOG {
        bail!("An item's log is {MOST_LOG} lines at most.");
    }
    for l in &i.log {
        most(&l.at, 40, "A log line's time")?;
        most(&l.text, MOST_LINE, "A log line")?;
    }
    links(&i.links, &format!("The item {:?}", i.title))
}

fn check_entries(entries: &mut [Entry], now: i64) -> Result<()> {
    if entries.len() > super::KEEP_ENTRIES {
        bail!("A feed keeps {} entries at most; this one has {}.", super::KEEP_ENTRIES, entries.len());
    }
    for e in entries.iter_mut() {
        if e.at <= 0 {
            e.at = now;
        }
        if e.text.trim().is_empty() {
            bail!("Each entry of a feed needs its text.");
        }
        most(&e.text, MOST_ENTRY, "A feed's entry")?;
        links(&e.links, "An entry")?;
    }
    Ok(())
}
