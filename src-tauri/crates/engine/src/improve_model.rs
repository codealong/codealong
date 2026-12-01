//! Headless model and engine-side lookup for Improve Codealong (improve.rs): recognizing
//! checkouts of Codealong's source, marking their worktrees on the board, picking the target
//! checkout/worktree, and finding a live session's terminal tab for a screenshot.
//! Window snapshot capture and quick-panel launch stay in `improve.rs` (desktop app crate).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use codealong_peer::model::{Lane, Origin};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::Board;

/// The app's identifier in `src-tauri/tauri.conf.json`. The dev build's (`….dev`) is in
/// `tauri.dev.conf.json`, laid over this file from the same checkout, so this one is in every
/// checkout of the source.
pub const IDENTIFIER: &str = "app.codealong.desktop";

/// How long the server looks for a session's tab (calls.rs `improve_tab`): what's left of
/// `TAB_WAIT` once the windows have said what they show, less the picture.
pub const TAB_FIND_WAIT: Duration = Duration::from_millis(2500);

/// Whether `root` is a checkout of Codealong's source.
pub fn is_source(root: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(root.join("src-tauri").join("tauri.conf.json")) else { return false };
    is_source_conf(&text)
}

fn is_source_conf(text: &str) -> bool {
    serde_json::from_str::<Value>(text).ok().and_then(|v| v.get("identifier")?.as_str().map(|id| id == IDENTIFIER)).unwrap_or(false)
}

/// Where a session that improves Codealong goes, on the board.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Improve {
    /// The project Codealong's source is in, when it's in one of yours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The worktree the session starts in: the source's main checkout, or another of its
    /// worktrees when the main checkout isn't on the board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane_id: Option<String>,
    /// Codealong's source, found in a folder Codealong searches but in none of your projects: a
    /// project can be made for it. None when the source is in a project, or isn't on this Mac.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    /// This app is the Codealong people install (a release, `updates::enabled`), not a build of
    /// the source: a change made to the source never shows in it, so the panel suggests setting
    /// up Codealong Dev first, which an agent can do (agentTasks.ts `devSetupTask`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub installed: bool,
}

/// A checkout of Codealong's source in none of your projects.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ImproveSource"))]
#[serde(rename_all = "camelCase")]
pub struct Source {
    /// Its main checkout's folder.
    pub root: String,
    /// `github.com/owner/name`, as `[[projects]] repos` name repos, when it has a remote; a
    /// project for a checkout with none lists its folder instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
}

/// Marks the lanes that are worktrees of Codealong's source: `checkout_of` is each lane's main
/// checkout (the engine's `lane_checkout`), `sources` the checkouts that are the source. A lane
/// that is a source's main checkout itself is one too: a project's `folders` entry makes a lane
/// of a checkout with no remote, which `checkout_of` doesn't list.
pub fn mark(lanes: &mut [Lane], checkout_of: &HashMap<PathBuf, PathBuf>, sources: &HashSet<PathBuf>) {
    for lane in lanes {
        let path = Path::new(&lane.id);
        lane.codealong = sources.contains(path) || checkout_of.get(path).is_some_and(|root| sources.contains(root));
    }
}

/// Where a session that improves Codealong goes: the source's main checkout when it's on the
/// board, else another of its worktrees; with none, the first source found (`root`, its
/// identity) for a project to be made for. The board has only this device's lanes; the quick
/// panel looks through your other Macs' worktrees itself (improve.ts).
pub fn target(lanes: &[Lane], sources: &[(PathBuf, Option<String>)]) -> Improve {
    // An Elsewhere lane (a session ran in a source checkout that's in none of your projects) is
    // no place to start: the source is offered for a project instead.
    let here: Vec<&Lane> = lanes.iter().filter(|l| l.codealong && !l.starts_chats && l.device.is_none() && l.project != crate::board::ELSEWHERE).collect();
    let pick = here.iter().find(|l| l.origin == Origin::Main && !l.hidden).or_else(|| here.iter().find(|l| !l.hidden)).or_else(|| here.first());
    if let Some(lane) = pick {
        return Improve { project: Some(lane.project.clone()), lane_id: Some(lane.id.clone()), ..Improve::default() };
    }
    let source = sources.first().map(|(root, repo)| Source { root: root.to_string_lossy().into_owned(), repo: repo.clone() });
    Improve { source, ..Improve::default() }
}

/// A session a window shows, in a terminal tab whose window can be pictured: what the server
/// finds (calls.rs `improve_tab`), and the app pictures, since macOS's Screen Recording
/// permission is the app's.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ImproveTab"))]
#[serde(rename_all = "camelCase")]
pub struct Tab {
    /// The session's title, which names the picture.
    pub session: String,
    #[serde(flatten)]
    pub window: crate::launch::TabWindow,
}

/// The terminal tab the session `key` runs in, when it's live in a terminal app whose tabs'
/// windows Codealong can find (`launch::tab_window`). On the server.
pub fn tab_of(board: &Board, key: &str, within: Duration) -> anyhow::Result<Option<Tab>> {
    let Some((_, s)) = board.session(key) else { return Ok(None) };
    let (true, Some(pid), Some(_)) = (s.live, s.pid, s.terminal.as_ref()) else { return Ok(None) };
    Ok(crate::launch::tab_window(pid, Path::new(&s.cwd), within)?.map(|window| Tab { session: s.title.clone(), window }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::lane;
    use codealong_peer::model::DeviceTag;
    use serde_json::json;

    #[test]
    fn source_is_known_by_its_identifier() {
        assert!(is_source_conf(r#"{ "productName": "Codealong", "identifier": "app.codealong.desktop", "build": {} }"#));
        assert!(!is_source_conf(r#"{ "productName": "Other", "identifier": "com.example.other" }"#));
        assert!(!is_source_conf("not json"));
        let scratch = crate::fixtures::scratch("improve-source");
        let root: &Path = scratch.as_ref();
        assert!(!is_source(root));
        std::fs::create_dir_all(root.join("src-tauri")).unwrap();
        std::fs::write(root.join("src-tauri/tauri.conf.json"), r#"{"identifier":"app.codealong.desktop"}"#).unwrap();
        assert!(is_source(root));
    }

    #[test]
    fn marks_the_sources_worktrees() {
        // A clone with no remote is a lane through a project's `folders`, with no checkout entry.
        let mut lanes = vec![lane("/p/codealong", vec![]), lane("/p/codealong/.claude/worktrees/x", vec![]), lane("/p/other", vec![]), lane("/p/clone", vec![])];
        let checkout_of: HashMap<PathBuf, PathBuf> = [("/p/codealong", "/p/codealong"), ("/p/codealong/.claude/worktrees/x", "/p/codealong"), ("/p/other", "/p/other")]
            .into_iter()
            .map(|(a, b)| (PathBuf::from(a), PathBuf::from(b)))
            .collect();
        mark(&mut lanes, &checkout_of, &HashSet::from([PathBuf::from("/p/codealong"), PathBuf::from("/p/clone")]));
        assert_eq!(lanes.iter().map(|l| l.codealong).collect::<Vec<_>>(), vec![true, true, false, true]);
    }

    #[test]
    fn target_prefers_the_main_checkout_here() {
        let mut wt = lane("/p/codealong/.claude/worktrees/x", vec![]);
        wt.codealong = true;
        wt.origin = Origin::ClaudeApp;
        wt.project = "Codealong".into();
        let mut main = lane("/p/codealong", vec![]);
        main.codealong = true;
        main.project = "Codealong".into();
        // Another device's lane on a board is never this device's target: the panel looks there itself.
        let mut remote = lane("/elsewhere/codealong", vec![]);
        remote.codealong = true;
        remote.device = Some(DeviceTag { name: "Mini".into(), short: "abc".into(), color: "blue".into(), online: true, last_seen: None });
        let other = lane("/p/other", vec![]);
        // The main checkout wins over a worktree, whichever is listed first.
        let t = target(&[other.clone(), remote.clone(), wt.clone(), main.clone()], &[]);
        assert_eq!(t, Improve { project: Some("Codealong".into()), lane_id: Some("/p/codealong".into()), ..Improve::default() });
        // Without the main checkout, a worktree; without one here, nothing.
        assert_eq!(target(&[wt.clone(), remote.clone()], &[]).lane_id.as_deref(), Some("/p/codealong/.claude/worktrees/x"));
        assert_eq!(target(&[other.clone(), remote.clone()], &[]), Improve::default());
        // A hidden main checkout still wins over nothing, but a shown worktree over it.
        main.hidden = true;
        assert_eq!(target(&[main.clone(), wt.clone()], &[]).lane_id.as_deref(), Some("/p/codealong/.claude/worktrees/x"));
        assert_eq!(target(&[main.clone()], &[]).lane_id.as_deref(), Some("/p/codealong"));
    }

    #[test]
    fn target_offers_a_source_in_no_project() {
        let sources = vec![(PathBuf::from("/p/codealong"), Some("github.com/me/codealong".to_string()))];
        let offer = Improve { source: Some(Source { root: "/p/codealong".into(), repo: Some("github.com/me/codealong".into()) }), ..Improve::default() };
        assert_eq!(target(&[lane("/p/other", vec![])], &sources), offer);
        // A session ran there: its Elsewhere lane is marked, but the source is still offered.
        let mut elsewhere = lane("/p/codealong", vec![]);
        elsewhere.codealong = true;
        elsewhere.project = crate::board::ELSEWHERE.into();
        assert_eq!(target(&[elsewhere], &sources), offer);
        assert_eq!(target(&[], &[]), Improve::default());
    }

    #[test]
    fn the_installed_app_says_so_and_a_build_of_the_source_says_nothing() {
        // The panel suggests Codealong Dev only when the board says `installed` (improve.ts).
        assert_eq!(serde_json::to_value(Improve::default()).unwrap(), json!({}));
        assert_eq!(serde_json::to_value(Improve { installed: true, ..Improve::default() }).unwrap(), json!({ "installed": true }));
    }
}
