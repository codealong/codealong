use super::*;
use crate::bots::{apply_op_in, Bot, Op};
use crate::config::{AccountCfg, BoundaryCfg, Config};
use crate::fixtures::{lane, scratch, session};
use crate::model::{Lane, Origin, Reuse, Session, SessionBot, Status};
use serde_json::json;

const NOW: i64 = 1_800_000_000_000;

fn idle_session(key: &str, title: &str, at: i64) -> Session {
    Session { status: Status::Idle, live: false, title: title.into(), last_activity: at, last_prompt_at: at, ..session(key) }
}

fn bot_session(bot: &Bot) -> Session {
    Session {
        status: Status::Working,
        live: true,
        bot: Some(SessionBot { id: bot.id.clone(), slug: bot.slug.clone(), name: bot.name.clone(), n: 1, current: true, ..Default::default() }),
        ..session("claude:claude:bot")
    }
}

#[test]
fn parses_and_validates_archive_payload_with_strings_or_objects_and_links() {
    let v = json!({
        "sessions": [
            "claude:claude:one",
            { "key": "codealong://session/codex:codex:two/", "reason": "  PR #12  merged  " },
            "claude:claude:one",
        ]
    });
    let got = wanted("Archive ready sessions", &v).unwrap();
    assert_eq!(got.option, "Archive ready sessions");
    assert_eq!(got.sessions.len(), 2);
    assert_eq!(got.sessions[0].key, "claude:claude:one");
    assert_eq!((got.sessions[1].key.as_str(), got.sessions[1].reason.as_str()), ("codex:codex:two", "PR #12 merged"));

    assert!(wanted("Archive", &json!({ "sessions": [] })).unwrap_err().contains("at least one"));
    let too_many: Vec<String> = (0..=MAX_SESSIONS).map(|i| format!("claude:claude:s{i}")).collect();
    assert!(wanted("Archive", &json!({ "sessions": too_many })).unwrap_err().contains("at most"));
    let long = "x".repeat(REASON_LONGEST + 1);
    assert!(wanted("Archive", &json!({ "sessions": [{ "key": "claude:claude:a", "reason": long }] })).unwrap_err().contains("at most"));
}

#[test]
fn resolve_populates_titles_and_rejects_active_bot_remote_or_boundary_veiled_sessions() {
    let mut cfg = Config::default();
    let acct = |name: &str| AccountCfg { name: name.into(), harness: "claude".into(), home: format!("/tmp/{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
    cfg.accounts.push(acct("claude"));
    cfg.accounts.push(acct("work"));
    cfg.boundaries.push(BoundaryCfg { name: "corp".into(), accounts: vec!["work".into()], require_commercial: false, decisions: None, emblems: None, session_link: false });

    let caller = session("claude:claude:bot");
    let ready = idle_session("claude:claude:ready", "Cleanup task", NOW - 60_000);
    let busy = Session { status: Status::Working, title: "Still busy".into(), ..session("claude:claude:busy") };
    let archived = Session { archived: true, ..idle_session("claude:claude:arch", "Already done", NOW - 60_000) };
    let other_bot = Session {
        bot: Some(SessionBot { id: "b-other".into(), slug: "ops".into(), name: "Ops".into(), n: 1, current: true, ..Default::default() }),
        ..idle_session("claude:claude:otherbot", "Ops", NOW - 60_000)
    };
    let secret = Session { account: "work".into(), ..idle_session("claude:work:secret", "Corp secret", NOW - 60_000) };
    let snoozed = Session { snoozed_until: Some(NOW + 3_600_000), ..idle_session("claude:claude:snoozed", "Snoozed work", NOW - 60_000) };
    let queued = Session { queued_at: Some(NOW - 10_000), ..idle_session("claude:claude:queued", "Queued reply", NOW - 60_000) };
    let board = Board { lanes: vec![lane("/r/app", vec![caller, ready, busy, archived, other_bot, secret, snoozed, queued])], ..Board::default() };

    let ask = |keys: &[&str]| AskArchive {
        option: "Archive".into(),
        sessions: keys.iter().map(|k| AskArchiveSession { key: (*k).into(), reason: "done".into(), ..Default::default() }).collect(),
    };
    let ok = resolve(&ask(&["claude:claude:ready"]), &board, &cfg, Some("claude:claude:bot"), NOW).unwrap();
    assert_eq!(ok.sessions[0].title, "Cleanup task");
    assert_eq!(ok.sessions[0].at, NOW - 60_000);

    assert!(resolve(&ask(&["claude:claude:busy"]), &board, &cfg, Some("claude:claude:bot"), NOW).unwrap_err().contains("still working"));
    assert!(resolve(&ask(&["claude:claude:arch"]), &board, &cfg, Some("claude:claude:bot"), NOW).unwrap_err().contains("archived already"));
    assert!(resolve(&ask(&["claude:claude:otherbot"]), &board, &cfg, Some("claude:claude:bot"), NOW).unwrap_err().contains("bot's or orchestrator's"));
    assert!(resolve(&ask(&["@mini:claude:claude:ready"]), &board, &cfg, Some("claude:claude:bot"), NOW).unwrap_err().contains("on this machine"));
    assert!(resolve(&ask(&["claude:claude:snoozed"]), &board, &cfg, Some("claude:claude:bot"), NOW).unwrap_err().contains("snoozed"));
    assert!(resolve(&ask(&["claude:claude:queued"]), &board, &cfg, Some("claude:claude:bot"), NOW).unwrap_err().contains("queued"));
    let err = resolve(&ask(&["claude:work:secret"]), &board, &cfg, Some("claude:claude:bot"), NOW).unwrap_err();
    assert!(err.contains("boundary") && !err.contains("Corp secret"), "{err}");
}

/// What the choice says of a worktree, asked of a board with each kind of folder a session can be
/// in: only one made for the session, still there and not reused, may go with it.
#[test]
fn says_a_worktree_may_go_only_of_the_sessions_it_is_true_of() {
    let dir = scratch("bot-archive-worktrees");
    let at = |name: &str| dir.join(name).to_string_lossy().into_owned();
    let (otter, kestrel, reused, gone) = (at(".codealong/worktrees/calm-otter"), at(".claude/worktrees/kestrel"), at(".claude/worktrees/reused"), at(".codealong/worktrees/gone"));
    for worktree in [&otter, &kestrel, &reused] {
        std::fs::create_dir_all(worktree).unwrap();
    }
    let made = |key: &str, title: &str, path: &str| Session { own_worktree: Some(path.into()), cwd: path.into(), ..idle_session(key, title, NOW - 60_000) };
    let linked = |path: &str, sessions: Vec<Session>| Lane { origin: Origin::Script, ..lane(path, sessions) };
    let board = Board {
        lanes: vec![
            Lane { reuse: Some(Reuse::Free), ..lane("/r/app", vec![session("claude:claude:bot"), idle_session("claude:claude:main", "In the main checkout", NOW - 60_000)]) },
            Lane { origin: Origin::Folder, ..lane("/notes", vec![idle_session("claude:claude:notes", "In no repo", NOW - 60_000)]) },
            linked("/r/app-by-hand", vec![idle_session("claude:claude:hand", "Made by hand", NOW - 60_000)]),
            linked(&otter, vec![made("claude:claude:otter", "Calm otter", &otter)]),
            // Its worktree isn't on the board, where its harness's exit could still take it.
            linked("/r/elsewhere", vec![made("claude:claude:kestrel", "Kestrel", &kestrel)]),
            Lane { reuse: Some(Reuse::Free), ..linked(&reused, vec![made("claude:claude:reused", "Reused", &reused)]) },
            // Cleaned up already, though its session's folder still names it (`worktree::attach_own`).
            linked("/r/app-elsewhere", vec![made("claude:claude:gone", "Cleaned up", &gone)]),
        ],
        ..Board::default()
    };
    let said = |keys: &[&str]| {
        let a = AskArchive { option: "Archive".into(), sessions: keys.iter().map(|k| AskArchiveSession { key: format!("claude:claude:{k}"), ..Default::default() }).collect() };
        described(&resolve(&a, &board, &Config::default(), None, NOW).unwrap())
    };
    for (key, title) in [("main", "In the main checkout"), ("notes", "In no repo"), ("hand", "Made by hand"), ("reused", "Reused"), ("gone", "Cleaned up")] {
        assert_eq!(said(&[key]), format!("Codealong archives “{title}”, picked in Codealong on the bot's machine."));
    }
    assert_eq!(said(&["otter"]), "Codealong archives “Calm otter”, picked in Codealong on the bot's machine. Its worktree is removed only if nothing in it would be lost.");
    assert_eq!(said(&["kestrel"]), "Codealong archives “Kestrel”, picked in Codealong on the bot's machine. Its worktree is removed only if nothing in it would be lost.");
    // Several: none, one of them, some and all.
    assert_eq!(said(&["main", "reused"]), "Codealong archives 2 sessions (“In the main checkout”, “Reused”), picked in Codealong on the bot's machine.");
    assert!(said(&["main", "otter"]).ends_with("machine. The worktree of “Calm otter” is removed only if nothing in it would be lost."), "{}", said(&["main", "otter"]));
    assert!(said(&["main", "otter", "hand", "kestrel"]).ends_with(", and 1 more), picked in Codealong on the bot's machine. 2 of them have a worktree made for them, each removed only if nothing in it would be lost."), "{}", said(&["main", "otter", "hand", "kestrel"]));
    assert!(said(&["otter", "kestrel"]).ends_with("machine. Each one's worktree is removed only if nothing in it would be lost."), "{}", said(&["otter", "kestrel"]));
}

#[test]
fn clicking_archives_checked_sessions_rechecks_activity_and_refuses_plain_answer() {
    let dir = scratch("bot-archive-pick");
    let cfg = Config::default();
    let bot = crate::bots::save_in(&dir, Bot { name: "Watch".into(), prompt: "Keep watch.".into(), ..Default::default() }, None, &cfg, 1).unwrap();
    // Use an accountless harness key ("test:a:...") so Handle::over doesn't look up
    // config.toml accounts when archiving in tests (same pattern as agentdone.rs).
    let s1 = idle_session("test:a:one", "Disk cleanup", NOW - 100_000);
    let s2 = idle_session("test:a:two", "Smoke test", NOW - 90_000);
    let s3 = idle_session("test:a:three", "Moved on", NOW - 80_000);
    let s4 = idle_session("test:a:four", "Snoozed later", NOW - 70_000);
    let board = Board { lanes: vec![lane("/r/app", vec![bot_session(&bot), s1.clone(), s2.clone(), s3.clone(), s4.clone()])], ..Board::default() };

    let question = codealong_peer::api::Question {
        question: "Archive these idle sessions?".into(),
        header: None,
        options: vec![
            codealong_peer::api::Choice { label: "Archive ready sessions".into(), description: None, recommended: true, preview: None },
            codealong_peer::api::Choice { label: "Keep open".into(), description: None, recommended: false, preview: None },
        ],
        multi_select: false,
        form: None,
    };
    let archive = AskArchive {
        option: "Archive ready sessions".into(),
        sessions: vec![
            AskArchiveSession { key: s1.key.clone(), reason: "Build moved".into(), ..Default::default() },
            AskArchiveSession { key: s2.key.clone(), reason: "Report sent".into(), ..Default::default() },
            AskArchiveSession { key: s3.key.clone(), reason: "Looks done".into(), ..Default::default() },
            AskArchiveSession { key: s4.key.clone(), reason: "Old branch".into(), ..Default::default() },
        ],
    };
    let asked = match apply_op_in(
        &dir,
        Op::Ask { title: "Idle sessions".into(), text: String::new(), question: String::new(), choices: vec![], questions: vec![question], about: vec![], merge: None, archive: Some(archive), helpers: vec![] },
        Some("claude:claude:bot"),
        Some(&board),
        &cfg,
        NOW,
    )
    .unwrap()
    {
        crate::bots::OpResult::Said(e) => e,
        other => panic!("{other:?}"),
    };
    // Option description is replaced with Codealong's words.
    assert!(asked.questions[0].options[0].description.as_deref().unwrap_or("").contains("Codealong archives 4 sessions"));

    // Plain Op::Answer picking the archive option is refused.
    let err = apply_op_in(
        &dir,
        Op::Answer { id: bot.id.clone(), ask_id: Some(asked.id.clone()), at: asked.at, answers: BTreeMap::from([("Archive these idle sessions?".into(), vec!["Archive ready sessions".into()])]), text: String::new() },
        None,
        Some(&board),
        &cfg,
        NOW + 1,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("picked on the ask's own card"), "{err}");

    // Suppose s3 had new activity since the bot asked, s4 was snoozed after the ask (with its
    // last_activity unchanged), and the user unchecked s2.
    let mut live_s3 = s3.clone();
    live_s3.last_activity = NOW + 500;
    let mut live_s4 = s4.clone();
    live_s4.snoozed_until = Some(NOW + 3_600_000);
    let live_board = Board { lanes: vec![lane("/r/app", vec![bot_session(&bot), s1.clone(), s2.clone(), live_s3, live_s4])], ..Board::default() };
    let engine = Handle::over(live_board);

    // Selecting an unoffered session key is refused.
    assert!(pick_in(&dir, &engine, &bot.id, &asked.id, &["claude:claude:other".into()], NOW + 1000).unwrap_err().contains("wasn't among"));

    // Picking s1, s3, and s4 (leaving s2 unchecked): s1 archives, s3 is kept (moved on), s4 is
    // kept (snoozed even though last_activity didn't move), s2 stays open.
    let picked = pick_in(&dir, &engine, &bot.id, &asked.id, &[s1.key.clone(), s3.key.clone(), s4.key.clone()], NOW + 1000).unwrap();
    assert_eq!(picked.archived, vec![s1.key.clone()]);
    assert_eq!(picked.kept, vec![s3.key.clone(), s4.key.clone()]);
    assert!(picked.message.contains("Archived “Disk cleanup”") && picked.message.contains("2 kept open"), "{}", picked.message);

    // Ask is now closed in conversation.jsonl, and the bot received a Fired message naming kept/unchecked sessions.
    assert!(voice::open_asks(&voice::read_in(&dir, &bot.id)).is_empty());
    let runs = schedules::load_runs_in(&dir).unwrap();
    let fired = runs.fired.last().expect("bot notified");
    assert!(fired.text.contains("Disk cleanup") && fired.text.contains("Smoke test") && fired.text.contains("Moved on") && fired.text.contains("Snoozed later") && fired.text.contains("snoozed"), "{}", fired.text);
}
