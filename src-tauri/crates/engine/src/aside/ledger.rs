//! Token ledger ingestion for Aside (`~/.aside/u/<id>/sessions/<date>_<id>/messages.jsonl`).
//!
//! Each `assistant` line in `messages.jsonl` carries provider, model, responseId, and `usage`:
//! `input`, `output` (already includes `reasoning`), `cacheRead`, `cacheWrite`, `cacheWrite1h`,
//! and `cost: { total, totalFromProvider }`.
//!
//! Two important Aside-specific rules verified against real `messages.jsonl` files:
//! - `cacheWrite` is the total cache write tokens INCLUDING `cacheWrite1h`
//!   (`input + output + cacheRead + cacheWrite == totalTokens`). In Codealong's `TokenUse`,
//!   `prompt() = input + cache_read + cache_write + cache_write_1h`, so we map
//!   `cache_write = cacheWrite.saturating_sub(cacheWrite1h)` to avoid double-counting 1h writes.
//! - `cost.total` is passed through as `TokenUse::cost` ONLY when `cost.totalFromProvider` is
//!   true (e.g. a pay-per-token API key). OAuth subscriptions emit estimated API equivalents
//!   with `totalFromProvider: false`, which are left `None` so Codealong prices via `prices.rs`.

use serde_json::Value;

use crate::config::AccountCfg;
use crate::ledger::{TokenFile, TokenState, TokenUse};
use crate::model::{Harness, Session};

use super::{db, transcript};
use super::Aside;

/// Lists every `<home>/sessions/*/messages.jsonl` for `account`, seeding `folder` and `parent`
/// from `state.db` so subagent calls roll up to their parent session with `sub: true`.
pub fn token_files(account: &AccountCfg) -> Vec<TokenFile> {
    let home = account.home_path();
    let sessions_dir = home.join("sessions");
    let Ok(entries) = std::fs::read_dir(&sessions_dir) else { return Vec::new() };
    let meta = db::token_meta(&home);
    let fallback_folder = home.to_string_lossy().into_owned();

    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path().join("messages.jsonl");
        if !path.is_file() {
            continue;
        }
        let Some(id) = transcript::id_from_path(&path) else { continue };
        let (folder, parent) = meta
            .get(&id)
            .cloned()
            .unwrap_or_else(|| (fallback_folder.clone(), String::new()));
        out.push(TokenFile {
            path,
            session: Session::key_for(Harness::Aside, &account.name, &id),
            folder,
            parent,
            reading: 0,
        });
    }
    out
}

/// Parses one line from an Aside `messages.jsonl` file into a `TokenUse` record.
pub fn token_use(line: &[u8], st: &mut TokenState) -> Option<TokenUse> {
    if memchr::memmem::find(line, br#""usage""#).is_none() || memchr::memmem::find(line, br#""assistant""#).is_none() {
        return None;
    }
    let v: Value = serde_json::from_slice(line).ok()?;
    if v.get("role").and_then(Value::as_str) != Some("assistant") {
        return None;
    }
    let u = v.get("usage")?;
    let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
    let input = n("input");
    let cache_read = n("cacheRead");
    let cache_write_1h = n("cacheWrite1h");
    let cache_write = n("cacheWrite").saturating_sub(cache_write_1h);
    let output = n("output");
    let reasoning = n("reasoning");
    if input == 0 && cache_read == 0 && cache_write == 0 && cache_write_1h == 0 && output == 0 {
        return None;
    }

    if let Some(m) = v.get("model").and_then(Value::as_str).filter(|m| !m.is_empty()) {
        st.model = m.to_string();
    }
    let at = v
        .get("completedAt")
        .or_else(|| v.get("timestamp"))
        .and_then(Value::as_i64)
        .map(db::to_ms)
        .unwrap_or(0);
    let id = v
        .get("responseId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| {
            let sid = st.session.rsplit(':').next().unwrap_or(&st.session);
            format!("{sid}:{at}")
        });
    let cost = u.get("cost").and_then(|c| {
        let from_provider = c.get("totalFromProvider").and_then(Value::as_bool).unwrap_or(false);
        let total = c.get("total").and_then(Value::as_f64)?;
        (from_provider && total > 0.0 && total.is_finite()).then_some(total)
    });

    Some(TokenUse {
        id,
        at,
        session: st.owner(),
        folder: st.folder.clone(),
        model: st.model.clone(),
        input,
        cache_read,
        cache_write,
        cache_write_1h,
        output,
        reasoning,
        tier: crate::prices::Tier::Standard,
        searches: 0,
        cost,
        sub: !st.parent.is_empty(),
    })
}

impl crate::harness::Ledger for Aside {
    fn records_tokens(&self) -> bool {
        true
    }

    fn token_files(&self, account: &AccountCfg) -> Vec<crate::ledger::TokenFile> {
        crate::aside::ledger::token_files(account)
    }

    fn token_use(&self, line: &[u8], state: &mut crate::ledger::TokenState) -> Option<crate::ledger::TokenUse> {
        crate::aside::ledger::token_use(line, state)
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_aside_usage_without_double_counting_1h_cache_writes() {
        let line = br#"{"role":"assistant","timestamp":1796086602596,"completedAt":1796086604690,"provider":"claude-code","model":"claude-opus-5-5","responseId":"msg_011Cha6YpDXZrYWVU2XnwQJP","usage":{"input":4,"output":212,"cacheRead":1200,"cacheWrite":25723,"cacheWrite1h":21723,"totalTokens":27139,"reasoning":32,"cost":{"total":0.17804,"totalFromProvider":false}}}"#;
        let mut st = TokenState {
            session: "aside:aside:APQy72rC5np0Dye5".into(),
            folder: "/Users/me/.aside/u/0".into(),
            ..Default::default()
        };
        let u = token_use(line, &mut st).unwrap();
        assert_eq!(u.id, "msg_011Cha6YpDXZrYWVU2XnwQJP");
        assert_eq!(u.at, 1_796_086_604_690);
        assert_eq!(u.session, "aside:aside:APQy72rC5np0Dye5");
        assert_eq!(u.model, "claude-opus-5-5");
        assert_eq!((u.input, u.cache_read, u.cache_write, u.cache_write_1h), (4, 1200, 4000, 21723));
        // prompt() + output must equal totalTokens (no 1h cache double-count).
        assert_eq!(u.prompt() + u.output, 27139);
        assert_eq!((u.output, u.reasoning), (212, 32));
        // OAuth subscription estimates (`totalFromProvider: false`) stay None for prices.rs.
        assert_eq!(u.cost, None);
        assert!(!u.sub);
    }

    #[test]
    fn preserves_provider_cost_and_rolls_up_subagent_calls_to_parent() {
        let line = br#"{"role":"assistant","timestamp":1796086700000,"model":"gpt-5.4","usage":{"input":1000,"output":250,"cacheRead":500,"cacheWrite":0,"cacheWrite1h":0,"cost":{"total":0.0125,"totalFromProvider":true}}}"#;
        let mut st = TokenState {
            session: "aside:aside:child12345678901".into(),
            folder: "/code/app".into(),
            parent: "parent1234567890".into(),
            ..Default::default()
        };
        let u = token_use(line, &mut st).unwrap();
        assert_eq!(u.id, "child12345678901:1796086700000");
        assert_eq!(u.session, "aside:aside:parent1234567890");
        assert_eq!(u.cost, Some(0.0125));
        assert!(u.sub);

        // User and toolResult lines are ignored.
        let user = br#"{"role":"user","timestamp":1796086600000,"content":"hello"}"#;
        assert!(token_use(user, &mut st).is_none());
    }

    #[test]
    fn token_files_seeds_folder_and_parent_from_state_db() {
        let dir = std::env::temp_dir().join(format!("ca-aside-ledger-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let u0 = dir.join("u/0");
        std::fs::create_dir_all(u0.join("sessions/2026-11-30_parent1234567890")).unwrap();
        std::fs::create_dir_all(u0.join("sessions/2026-11-30_child12345678901")).unwrap();
        std::fs::write(u0.join("sessions/2026-11-30_parent1234567890/messages.jsonl"), "{}\n").unwrap();
        std::fs::write(u0.join("sessions/2026-11-30_child12345678901/messages.jsonl"), "{}\n").unwrap();

        let db = rusqlite::Connection::open(u0.join("state.db")).unwrap();
        db.execute_batch(
            "CREATE TABLE projects (id TEXT PRIMARY KEY, workspace_path TEXT);
             CREATE TABLE sessions (id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, cwd TEXT NOT NULL);
             INSERT INTO projects VALUES ('p1', '/code/app');
             INSERT INTO sessions VALUES ('parent1234567890', 'p1', NULL, '/Users/me/.aside/u/0');
             INSERT INTO sessions VALUES ('child12345678901', 'p1', 'parent1234567890', '/Users/me/.aside/u/0');",
        )
        .unwrap();
        drop(db);

        let acct = AccountCfg {
            name: "aside".into(),
            harness: "aside".into(),
            home: u0.to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        };
        let mut files = token_files(&acct);
        files.sort_by(|a, b| a.session.cmp(&b.session));
        assert_eq!(files.len(), 2);
        assert_eq!((files[0].session.as_str(), files[0].folder.as_str(), files[0].parent.as_str()), ("aside:aside:child12345678901", "/code/app", "parent1234567890"));
        assert_eq!((files[1].session.as_str(), files[1].folder.as_str(), files[1].parent.as_str()), ("aside:aside:parent1234567890", "/code/app", ""));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
