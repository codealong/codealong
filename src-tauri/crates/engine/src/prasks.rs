//! Which review comments on a PR ask for something: a change, or an answer before it can merge
//! (`[decisions] pull_requests`), asked of the decision model that may read the PR's project
//! (decisions.rs `for_project`). The PR panel shows the comments first and asks here after, so it
//! never waits on the model. Every comment is one yes/no question, all in one request, and each
//! answer is kept by the comment's id and text in `jev-prs.json`, so a PR opened again asks only
//! about what's new or edited.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::jev;

/// Comments asked about at most, newest first.
const MAX: usize = 60;
/// How much of a comment goes in.
const BODY_CHARS: usize = 1200;
/// Answers kept at most; the oldest go first.
const KEEP: usize = 3000;

pub const QUESTION: &str = "Does `comment` ask the pull request's author to change something, or to answer a question before it can merge?";

/// A comment as the PR panel has it.
#[derive(Deserialize, Clone, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PrCommentIn"))]
#[serde(rename_all = "camelCase")]
pub struct CommentIn {
    pub id: String,
    pub author: String,
    pub body: String,
    #[serde(default)]
    pub path: Option<String>,
}

/// A comment's place in the cache: its id and a hash of its text, so an edit asks again.
fn cache_key(c: &CommentIn) -> String {
    let hash = Sha256::digest(c.body.as_bytes());
    format!("{}:{}", c.id, hash.iter().take(8).map(|b| format!("{b:02x}")).collect::<String>())
}

fn cache_path() -> PathBuf {
    crate::config::support_dir().join("jev-prs.json")
}

/// Answers by cache key, in the order they were added.
#[derive(Default, serde::Serialize, Deserialize)]
struct Cache {
    answers: BTreeMap<String, (f64, i64)>,
}

fn load() -> Cache {
    crate::store::read_or_default(&cache_path())
}

fn merge_cache(path: &Path, entries: &[(String, f64)], now: i64) {
    if entries.is_empty() {
        return;
    }
    // Locked read-modify-write so concurrent callers (PR panel + nudge triage) never overwrite
    // each other's cached answers, and a corrupt file is left untouched rather than clobbered.
    let _ = crate::store::change::<Cache>(path, "cached PR comment answers", |cache| {
        for (k, p) in entries {
            cache.answers.insert(k.clone(), (*p, now));
        }
        if cache.answers.len() > KEEP {
            let mut by_age: Vec<(String, i64)> = cache.answers.iter().map(|(k, (_, at))| (k.clone(), *at)).collect();
            by_age.sort_by_key(|(_, at)| *at);
            for (k, _) in by_age.into_iter().take(cache.answers.len() - KEEP) {
                cache.answers.remove(&k);
            }
        }
        true
    });
}

/// The request for comments not answered yet: one noul each, the comment in its instructions.
pub fn request(model: &str, pr_title: &str, comments: &[&CommentIn]) -> Value {
    let mut questions = Map::new();
    for (i, c) in comments.iter().enumerate() {
        let mut comment = Map::new();
        comment.insert("by".into(), json!(c.author));
        if let Some(p) = &c.path {
            comment.insert("on file".into(), json!(p));
        }
        comment.insert("text".into(), json!(crate::util::clip(&c.body, BODY_CHARS)));
        questions.insert(
            format!("c{}", i + 1),
            json!({
                "type": "noul",
                "instructions": { "comment": Value::Object(comment), "question": QUESTION },
                "criteria": {
                    "true": "It asks for a change, a fix, a test, or an answer the author owes before merging.",
                    "false": "Praise, an approval, a note for later, a question already answered, or a reply by the author.",
                },
            }),
        );
    }
    jev::body(model, json!({ "pull request": pr_title }), Value::Object(questions))
}

/// How likely each comment is to ask for something, by comment id. Your own comments and
/// comments on resolved threads aren't passed in; the panel leaves them out.
pub fn asks(decider: &crate::decisions::Decider, pr_title: &str, comments: &[CommentIn]) -> Result<HashMap<String, f64>> {
    let cache = load();
    let mut out = HashMap::new();
    let mut todo: Vec<&CommentIn> = Vec::new();
    for c in comments.iter().take(MAX) {
        match cache.answers.get(&cache_key(c)) {
            Some((p, _)) => {
                out.insert(c.id.clone(), *p);
            }
            None => todo.push(c),
        }
    }
    if todo.is_empty() {
        return Ok(out);
    }
    let answer = crate::decisions::ask(jev::Feature::PullRequests, decider, &request(decider.model(), pr_title, &todo))?;
    let now = crate::util::now_ms();
    let mut added = Vec::new();
    for (i, c) in todo.iter().enumerate() {
        if let Some(p) = jev::noul(&answer, &format!("c{}", i + 1)) {
            out.insert(c.id.clone(), p);
            added.push((cache_key(c), p));
        }
    }
    merge_cache(&cache_path(), &added, now);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(id: &str, body: &str, path: Option<&str>) -> CommentIn {
        CommentIn { id: id.into(), author: "ana".into(), body: body.into(), path: path.map(String::from) }
    }

    #[test]
    fn asks_one_noul_per_comment_with_the_comment_in_the_question() {
        let a = c("C1", "Please add a test", Some("src/a.ts"));
        let b = c("C2", "Looks great", None);
        let req = request("jev-latest", "Fix login", &[&a, &b]);
        assert_eq!(req["state"]["pull request"], "Fix login");
        assert_eq!(req["questions"]["c1"]["type"], "noul");
        assert_eq!(req["questions"]["c1"]["instructions"]["comment"]["on file"], "src/a.ts");
        assert_eq!(req["questions"]["c2"]["instructions"]["comment"]["text"], "Looks great");
        assert_eq!(req["questions"]["c2"]["instructions"]["question"], QUESTION);
        assert!(req["questions"]["c2"]["instructions"]["comment"].get("on file").is_none());
    }

    #[test]
    fn an_edited_comment_is_asked_about_again() {
        assert_eq!(cache_key(&c("C1", "a", None)), cache_key(&c("C1", "a", None)));
        assert_ne!(cache_key(&c("C1", "a", None)), cache_key(&c("C1", "b", None)));
    }

    #[test]
    fn concurrent_cache_merges_preserve_every_writers_entries_and_skip_corrupt_files() {
        let dir = crate::fixtures::scratch("prasks-merge");
        let path = dir.join("jev-prs.json");
        std::thread::scope(|s| {
            for worker in 0..8 {
                let p = path.as_path();
                s.spawn(move || {
                    for i in 0..5 {
                        merge_cache(p, &[(format!("w{worker}:{i}"), 0.75)], 100 + (worker * 10 + i) as i64);
                    }
                });
            }
        });
        let saved: Cache = crate::store::read(&path, "cache").unwrap().unwrap();
        assert_eq!(saved.answers.len(), 40);

        // A corrupt cache file is never overwritten.
        let corrupt = dir.join("corrupt.json");
        std::fs::write(&corrupt, "{not valid json").unwrap();
        merge_cache(&corrupt, &[("k1".into(), 0.5)], 200);
        assert_eq!(std::fs::read_to_string(&corrupt).unwrap(), "{not valid json");
    }
}
