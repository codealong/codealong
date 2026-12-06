//! What a message Codealong sent a session by itself comes to, in a line, for its card in the
//! session's conversation, which opens to the whole message. Those messages are written for the
//! agent: session keys, commands to run, what not to do. The line says what the message is about
//! (`About`), the PR it names, as a link, and what happened, in a few words, each helper it names
//! as a link too. The engine reads its own messages back into these (its glance.rs) and sends them
//! on a conversation's items (`api::Item::glance`), so every device draws the same card.
//!
//! A device of another build reads them too: anything a newer Mac adds is optional, and a kind of
//! `About` it doesn't know reads as `Other`.

use serde::{Deserialize, Serialize};

/// A message of Codealong's, in a line.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Glance {
    #[serde(default)]
    pub about: About,
    /// The PR it's about, where it names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<Pr>,
    /// The schedule it came from, where it names one: its card links to it (`ScheduleLink`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<Named>,
    /// What happened, in a few words a part, after the PR or schedule where there's one: each of a
    /// PR's happenings, each helper's news, or why a schedule ran.
    #[serde(default)]
    pub parts: Vec<Part>,
}

/// One thing a message tells of.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "GlancePart"))]
#[serde(rename_all = "camelCase")]
pub struct Part {
    /// The session it's about (a helper of the one it went to, or a recipient), where it names
    /// one: its card names it as a link, before `line`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<Named>,
    /// The schedule this part came from (in a coalesced batch): its card links to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<Named>,
    /// The PR this part is about (in a coalesced batch): its card links to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<Pr>,
    pub line: String,
}

/// What a message of Codealong's is about, for its card's icon.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "GlanceAbout"))]
#[serde(rename_all = "kebab-case")]
pub enum About {
    /// What happened on a PR.
    Pr,
    /// A helper's news.
    Helper,
    /// A schedule's run.
    Schedule,
    /// A review handed back.
    Review,
    /// Carrying on after what stopped its last turn.
    CarryOn,
    /// Anything else, and what a newer Mac says that this build doesn't know.
    #[default]
    #[serde(other)]
    Other,
}

/// A PR a message names: its number and title, and its address where the message gives it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "GlancePr"))]
#[serde(rename_all = "camelCase")]
pub struct Pr {
    pub number: u64,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// A session a message names, by its key on the Mac that sent the message, and its title.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "GlanceNamed"))]
#[serde(rename_all = "camelCase")]
pub struct Named {
    pub key: String,
    pub title: String,
}

impl Glance {
    /// Its parts in words, as its card reads them after the PR: each schedule or PR by its name,
    /// each session by its title in quotes, before its words.
    pub fn words(&self) -> String {
        if self.about == About::Review && self.pr.is_none() && self.parts.len() > 1 && self.parts.iter().all(|p| p.pr.is_some() && p.line.is_empty()) {
            let prs: Vec<&Pr> = self.parts.iter().filter_map(|p| p.pr.as_ref()).collect();
            let labels: Vec<String> = prs.iter().map(|pr| pr_label(pr, &prs)).collect();
            return format!("{} reviews: {}", prs.len(), labels.join(", "));
        }
        let batch_prs: Vec<&Pr> = self.parts.iter().filter_map(|p| p.pr.as_ref()).collect();
        let part = |p: &Part| {
            if let Some(s) = &p.schedule {
                return if p.line.is_empty() { s.title.clone() } else { format!("{} · {}", s.title, p.line) };
            }
            if let Some(pr) = &p.pr {
                let label = pr_label(pr, &batch_prs);
                return if p.line.is_empty() { label } else { format!("{label} {}", p.line) };
            }
            p.session.as_ref().map_or_else(|| p.line.clone(), |n| format!("“{}” {}", n.title, p.line))
        };
        let rest = self.parts.iter().map(part).collect::<Vec<_>>().join(" · ");
        match (&self.schedule, rest.is_empty()) {
            (Some(s), true) => s.title.clone(),
            (Some(s), false) => format!("{} · {rest}", s.title),
            (None, _) => rest,
        }
    }
}

/// Extracts `owner/repo` from a GitHub-style PR URL (`https://host/owner/repo/pull/123`).
fn pr_repo_slug(url: &str) -> Option<&str> {
    let after = url.split("://").nth(1)?;
    let path = after.split_once('/')?.1;
    let (repo, _) = path.rsplit_once("/pull/")?;
    (!repo.is_empty()).then_some(repo)
}

/// Formats `pr` as `#N`, qualifying as `owner/repo#N` when another PR in `all` shares `N` with a
/// different URL.
fn pr_label(pr: &Pr, all: &[&Pr]) -> String {
    let ambiguous = all.iter().any(|other| other.number == pr.number && other.url != pr.url);
    if ambiguous {
        if let Some(repo) = pr.url.as_deref().and_then(pr_repo_slug) {
            return format!("{repo}#{}", pr.number);
        }
    }
    format!("#{}", pr.number)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Mac of another build: one that leaves out what's optional, and one that says what this
    /// build doesn't know.
    #[test]
    fn reads_what_other_builds_write() {
        let bare: Glance = serde_json::from_value(serde_json::json!({ "about": "helper", "parts": [{ "line": "ended its turn" }] })).unwrap();
        assert_eq!(bare, Glance { about: About::Helper, pr: None, schedule: None, parts: vec![Part { session: None, schedule: None, pr: None, line: "ended its turn".into() }] });
        let newer: Glance = serde_json::from_value(serde_json::json!({ "about": "meeting", "parts": [], "later": 1 })).unwrap();
        assert_eq!(newer.about, About::Other);
        let empty: Glance = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(empty, Glance::default());
        let carry: Glance = serde_json::from_value(serde_json::json!({ "about": "carry-on", "parts": [] })).unwrap();
        assert_eq!(carry.about, About::CarryOn);
    }

    #[test]
    fn its_words_are_each_part() {
        let helper = Part { session: Some(Named { key: "claude:work:k".into(), title: "Check staging".into() }), line: "finished".into(), ..Default::default() };
        let news = Part { line: "ana approved it".into(), ..Default::default() };
        assert_eq!(Glance { about: About::Helper, parts: vec![helper, news], ..Default::default() }.words(), "“Check staging” finished · ana approved it");
        let sched = Glance { about: About::Schedule, schedule: Some(Named { key: "s-1".into(), title: "Ops alerts".into() }), parts: vec![Part { line: "new output".into(), ..Default::default() }], ..Default::default() };
        assert_eq!(sched.words(), "Ops alerts · new output");
        let bare_sched = Glance { about: About::Schedule, schedule: Some(Named { key: "s-1".into(), title: "Ops alerts".into() }), ..Default::default() };
        assert_eq!(bare_sched.words(), "Ops alerts");
    }
}
