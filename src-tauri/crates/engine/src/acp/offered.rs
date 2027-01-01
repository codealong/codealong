//! The modes each account's agent offers, as it listed them for the last session it opened, for
//! the sessions it doesn't hold: one Codealong closed while it sat idle, or whose agent or server
//! has ended since (Codex's agent ends after 15 idle minutes, `Acp::retire_idle_after`). An agent
//! lists its modes only as it opens a session, so such a session had none to switch to, and its
//! box offered only Accept all (2027-01-01), where its model could be picked as ever. A pick
//! picks the session up in that mode (`options::switch_mode`), and one its agent doesn't offer
//! after all fails as it says so, its own list showing from then on.
//!
//! Kept by account in hosted-modes.json next to hosted.json, since every relaunch on a new engine
//! starts with no session held but those handed over.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::options::modes_offered;
use super::{current_option, offered_option, slot, start_mode, state, Agent};
use crate::model::{Harness, Session};
use crate::{config, store};

/// What hosted-modes.json holds, for the error when it doesn't read as that.
const WHAT: &str = "the modes each account's agent offers";

/// By account.
pub(super) type ByAccount = BTreeMap<String, Offered>;

/// What an account's agent offered the last session it opened.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(super) struct Offered {
    harness: Harness,
    /// The account's folder, whose settings name some modes (`Acp::mode`) and say the one a
    /// session starts in (`Acp::start_mode`).
    pub(super) home: PathBuf,
    /// Its config option in the category `mode`, in a list as an agent gives its options. Its
    /// `currentValue` is the mode the agent opens every session in, and none where that's each
    /// session's own (`Acp::resumes_in_mode`).
    options: Value,
}

/// Keeps what `ag` offers, from its `answer` as it opened a session (`session/new`,
/// `session/resume`, `session/load`), before Codealong puts that in a mode of its own.
pub(super) fn heard(ag: &Agent, answer: &Value) {
    let Some((harness, home)) = &ag.who else { return };
    let listed = answer.get("configOptions").and_then(Value::as_array).into_iter().flatten().find(|o| o.get("category").and_then(Value::as_str) == Some("mode"));
    let Some(mut mode) = listed.cloned() else { return };
    if slot::above().acp(*harness).is_some_and(|a| a.resumes_in_mode()) {
        mode["currentValue"] = Value::Null;
    }
    let now = Offered { harness: *harness, home: home.clone(), options: json!([mode]) };
    let changed = state().offered.insert(ag.account.clone(), now.clone()).as_ref() != Some(&now);
    if let (true, Some(path)) = (changed, path()) {
        let account = ag.account.clone();
        crate::throttle::spawn_worker("acp-modes-offered", move || write(&path, &account));
    }
}

fn path() -> Option<PathBuf> {
    (!crate::os::in_tests()).then(|| config::support_dir().join("hosted-modes.json"))
}

/// Read again as the server starts. One that doesn't parse gives none, and is left as it is.
pub(super) fn load() -> ByAccount {
    path().map(|p| store::read_or_default(&p)).unwrap_or_default()
}

/// Writes what `account`'s agent offers now, whichever of two sessions opened at once wrote first.
fn write(path: &Path, account: &str) {
    let _ = store::noted(path, store::change(path, WHAT, |all: &mut ByAccount| {
        let Some(now) = state().offered.get(account).cloned() else { return false };
        all.insert(account.to_string(), now.clone()).as_ref() != Some(&now)
    }).map(|_| ()));
}

/// Gives `s`, which its agent doesn't hold, the modes it can be switched to, and the mode it will
/// be picked up in when it was never switched to one (`modes::overlay` has that): the one that
/// asks for a bot that `asks_first`, the one its last prompt ran in where its agent goes by that,
/// else the one its settings or its agent start every session in, whatever its record says it ran
/// in last (a Codex session goes on in Auto review after a turn in a terminal's Read Only).
pub(super) fn overlay(offered: &Offered, s: &mut Session, asks_first: bool) {
    if offered.harness != s.harness {
        return;
    }
    let Offered { home, options, .. } = offered;
    s.modes = modes_offered(options, s.harness, (!asks_first).then_some(home));
    let acp = slot::above().acp(s.harness);
    let goes_on_in = if asks_first {
        start_mode::asking_mode(s.harness, options).ok()
    } else if acp.is_some_and(|a| a.resumes_in_mode()) {
        // Its record names the mode as its harness does, with no id: nothing switches it there.
        s.mode.as_ref().and_then(|ran| s.modes.iter().find(|m| m.label == ran.label)).map(|m| m.id.clone())
    } else {
        acp.and_then(|a| a.start_mode(home)).filter(|m| offered_option(options, "mode", m).is_some()).or_else(|| current_option(options, "mode"))
    };
    if let Some(mode) = goes_on_in.and_then(|id| s.modes.iter().find(|m| m.id == id)) {
        s.mode = Some(mode.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::super::lost::tests::asked;
    use super::super::tests::{cleanup_session, stand_in_sh, test_account};
    use super::super::{connect_as, init, key_of, overlay_at_defer_wake, switch_mode, Hosted, OverlayWakes};
    use super::*;
    use crate::model::{ModeKind, SessionMode};
    use crate::util::now_ms;

    /// codex-acp 2.14.1's modes, for a session it has in `now`.
    fn codex(now: &str) -> Value {
        json!([{ "id": "mode", "category": "mode", "currentValue": now, "options": [
            { "value": "read-only", "name": "Read-only" },
            { "value": "workspace-write", "name": "Workspace access" },
            { "value": "agent", "name": "Auto review" },
            { "value": "agent-full-access", "name": "Full access" },
        ] }])
    }

    fn claude(now: &str) -> Value {
        json!([{ "id": "mode", "category": "mode", "currentValue": now, "options": [{ "value": "default" }, { "value": "plan" }, { "value": "bypassPermissions" }] }])
    }

    /// An agent of `harness` that picks sessions up with `resumed` and, asked to switch one, says
    /// `switched`.
    fn agent(harness: Harness, account: &str, resumed: &Value, switched: &Value) -> (PathBuf, std::sync::Arc<Agent>) {
        init(|_| {});
        let dir = store::test_dir(account);
        let mut cmd = stand_in_sh(&format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) r='{{"configOptions":{resumed}}}' ;; *'"method":"session/set_config_option"'*) r='{{"configOptions":{switched}}}' ;; *) r='{{}}' ;; esac; printf '{{"jsonrpc":"2.0","id":%s,"result":%s}}\n' "$id" "$r"; done"#
        ));
        cmd.arg(dir.join("heard"));
        let ag = connect_as(account, Some((harness, dir.clone())), None, cmd, std::fs::File::create(dir.join("log")).unwrap()).unwrap();
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        state().agents.insert(account.into(), ag.clone());
        (dir, ag)
    }

    /// A session of `account`'s its agent doesn't hold, as it is after the server restarts.
    fn let_go(harness: Harness, account: &str, id: &str, dir: &Path) -> String {
        let key = key_of(harness, account, id);
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: id.into(), cwd: dir.to_string_lossy().into_owned(), ..Default::default() });
        key
    }

    fn shown(harness: Harness, account: &str, key: &str, ran_in: Option<SessionMode>, archived: bool, asks_first: bool) -> Session {
        let mut s = Session { harness, account: account.into(), live: false, archived, mode: ran_in, ..crate::fixtures::session(key) };
        overlay_at_defer_wake(&mut s, 0, now_ms(), asks_first, &mut OverlayWakes::default());
        s
    }

    fn in_mode(s: &Session) -> Option<&str> {
        s.mode.as_ref().map(|m| m.id.as_str())
    }

    /// A Codex session had no modes to switch to once its agent was let go of, which is after 15
    /// idle minutes, or the server had restarted: its box offered only Accept all (2027-01-01).
    #[test]
    fn a_session_its_agent_let_go_of_is_switched_among_the_modes_its_account_offers() {
        let (codex_id, account) = (Harness::Codex, "test-offered-codex");
        let (dir, ag) = agent(codex_id, account, &codex("agent"), &codex("agent-full-access"));
        let key = let_go(codex_id, account, "s1", &dir);
        let full_access = || Some(SessionMode::new(ModeKind::Skips, "Full Access", "").with_id("full-access"));
        assert!(shown(codex_id, account, &key, full_access(), false, false).modes.is_empty(), "its agent has opened none yet");

        // What it says as it opens one session goes for the account's others.
        heard(&ag, &json!({ "configOptions": codex("agent") }));
        let s = shown(codex_id, account, &key, full_access(), false, false);
        assert_eq!(s.modes.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["read-only", "workspace-write", "agent", "agent-full-access"]);
        assert_eq!(in_mode(&s), Some("agent"), "codex-acp picks every session up in Auto review, whatever it ran in");
        assert!(shown(codex_id, account, &key, None, true, false).modes.is_empty(), "an archived one carries none");
        assert_eq!(in_mode(&shown(codex_id, account, &key, None, false, true)), Some("read-only"), "a bot that asks first is put in the one that asks");

        // A pick picks it up and switches it, and it's shown in that mode once let go of again.
        assert_eq!(switch_mode(&test_account(account, "codex"), &key, "agent-full-access", None).unwrap(), "agent-full-access");
        assert_eq!(asked(&dir)[..2], ["resume", "set_config_option"]);
        state().sessions.get_mut(&key).unwrap().loaded = false;
        assert_eq!(in_mode(&shown(codex_id, account, &key, None, false, false)), Some("agent-full-access"));
        state().sessions.get_mut(&key).unwrap().options = Value::Null;
        assert_eq!(in_mode(&shown(codex_id, account, &key, None, false, false)), Some("agent-full-access"), "the server restarted since");

        // One a terminal runs by now isn't its agent's to switch.
        let mut live = Session { harness: codex_id, account: account.into(), live: true, ..crate::fixtures::session(&key) };
        overlay_at_defer_wake(&mut live, 0, now_ms(), false, &mut OverlayWakes::default());
        assert!(live.modes.is_empty());
        cleanup_session(account, &key, &dir);
    }

    /// Claude Code's agent picks a session up in its last prompt's mode, which its record names.
    #[test]
    fn a_session_its_agent_picks_up_as_it_ran_is_shown_in_that_mode() {
        let account = "test-offered-claude";
        let (dir, ag) = agent(Harness::Claude, account, &claude("plan"), &claude("plan"));
        let key = let_go(Harness::Claude, account, "s1", &dir);
        heard(&ag, &json!({ "configOptions": claude("plan") }));
        let ran_in = |id: &str| slot::above().mode(Harness::Claude, id);
        assert_eq!(in_mode(&shown(Harness::Claude, account, &key, ran_in("bypassPermissions"), false, false)), Some("bypassPermissions"));
        assert_eq!(shown(Harness::Claude, account, &key, None, false, false).mode, None, "its record doesn't say, and another session's mode isn't its own");
        cleanup_session(account, &key, &dir);
    }

    /// It's there again after the server restarts, each account's own.
    #[test]
    fn what_an_account_offers_is_written_by_account() {
        let (one, two) = ("test-offered-one", "test-offered-two");
        let dir = store::test_dir("test-offered-file");
        let path = dir.join("hosted-modes.json");
        let offers = |now: &str| Offered { harness: Harness::Codex, home: dir.clone(), options: codex(now) };
        for (account, now) in [(one, "agent"), (two, "read-only"), (one, "workspace-write")] {
            state().offered.insert(account.into(), offers(now));
            write(&path, account);
        }
        let all: ByAccount = store::read_or_default(&path);
        assert_eq!(all, ByAccount::from([(one.to_string(), offers("workspace-write")), (two.to_string(), offers("read-only"))]));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
