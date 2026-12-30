use std::cell::RefCell;

use anyhow::anyhow;
use codealong_peer::api::{Choice, Question};
use serde_json::json;

use super::*;
use crate::bots::{apply_locked, change_in, Bot, Item, OpResult};
use crate::fixtures::{lane, session};
use crate::model::{Checks, Merge, PrItem, PrState, Session, SessionBot};

const HEAD: &str = "1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d";

/// The box GitHub's merge box query reads for northwind/web#12, approved and green.
fn ready() -> MergeBox {
    prmerge::parse_box(&json!({"data":{"repository":{"viewerPermission":"WRITE","mergeCommitAllowed":true,"squashMergeAllowed":true,"rebaseMergeAllowed":false,"deleteBranchOnMerge":false,
        "viewerDefaultMergeMethod":"SQUASH","viewerDefaultCommitEmail":null,"viewerPossibleCommitEmails":[],
        "pullRequest":{"id":"PR_12","title":"Add teams","state":"OPEN","isDraft":false,"mergeable":"MERGEABLE","mergeStateStatus":"CLEAN","reviewDecision":"APPROVED",
          "headRefOid":HEAD,"headRefName":"teams","headRef":{"id":"REF_1"},"headRepository":{"viewerPermission":"WRITE"},
          "viewerCanUpdate":true,"viewerCanMergeAsAdmin":true,"viewerCanEnableAutoMerge":false,"viewerCanDisableAutoMerge":false,"viewerCanUpdateBranch":false,
          "isMergeQueueEnabled":false,"isInMergeQueue":false,"mergeQueueEntry":null,"autoMergeRequest":null,
          "mergeTitle":"","mergeBody":"","squashTitle":"","squashBody":"","mergedBy":null}}}}).to_string()).unwrap()
}

/// What the bot wrote: squash northwind/web#12 at the first seven of its head.
fn asked_for() -> AskMerge {
    wanted("Merge now", &json!({ "pr": "northwind/web#12", "head": &HEAD[..7], "method": "squash" })).unwrap()
}

fn offered() -> AskMerge {
    offer(&asked_for(), &ready()).unwrap()
}

#[test]
fn a_bot_names_the_pr_the_head_and_the_method() {
    assert_eq!(asked_for(), AskMerge { option: "Merge now".into(), repo: "northwind/web".into(), number: 12, head: HEAD[..7].into(), method: Some(PeerMethod::Squash), ..AskMerge::default() });
    let by_url = wanted(" Ship it ", &json!({ "pr": "https://github.com/northwind/web/pull/12/files", "head": HEAD.to_uppercase(), "method": "merge" })).unwrap();
    assert_eq!((by_url.option.as_str(), by_url.key().as_str(), by_url.head.as_str(), by_url.method), ("Ship it", "northwind/web#12", HEAD, Some(PeerMethod::Merge)));
    // Through a queue it needs no method; GitHub is asked whether that's so.
    assert_eq!(wanted("Queue it", &json!({ "pr": "northwind/web#12", "head": HEAD })).unwrap().method, None);
    for bad in [json!({ "pr": "#12", "head": HEAD }), json!({ "pr": "northwind/web#12", "head": "1a2b" }), json!({ "pr": "northwind/web#12", "head": "not-a-sha" }), json!({ "pr": "northwind/web#12", "head": HEAD, "method": "fast-forward" })] {
        assert!(wanted("Merge now", &bad).is_err(), "{bad}");
    }
}

#[test]
fn as_the_bot_asks_github_says_what_it_merges_and_the_bot_hears_what_it_cant() {
    let m = offered();
    // GitHub's title and whole head, and whether the repo asks a review.
    assert_eq!((m.title.as_str(), m.head.as_str(), m.method, m.queue, m.no_review), ("Add teams", HEAD, Some(PeerMethod::Squash), false, false));
    assert_eq!(offer(&asked_for(), &MergeBox { review_decision: None, ..ready() }).unwrap().no_review, true);
    let refused = |b: MergeBox, w: AskMerge| offer(&w, &b).unwrap_err();
    assert_eq!(refused(MergeBox { head: "9f8e7d6c5b".into(), ..ready() }, asked_for()), "northwind/web#12's head is 9f8e7d6 now, not 1a2b3c4: look at it again at that commit before asking to merge it.");
    assert!(refused(MergeBox { state: "MERGED".into(), ..ready() }, asked_for()).contains("merged already"));
    assert!(refused(MergeBox { state: "CLOSED".into(), ..ready() }, asked_for()).contains("closed"));
    assert!(refused(MergeBox { draft: true, ..ready() }, asked_for()).contains("draft"));
    assert!(refused(MergeBox { can_merge: false, ..ready() }, asked_for()).contains("can't write to northwind/web"));
    // The method is one the repo allows, which the bot is told of when it isn't.
    assert_eq!(refused(ready(), AskMerge { method: Some(PeerMethod::Rebase), ..asked_for() }), "northwind/web doesn't allow rebase merges: it allows merge commit, squash.");
    assert_eq!(refused(ready(), AskMerge { method: None, ..asked_for() }), "northwind/web#12 has no merge queue. Ask with plain choices and omit `merge` so your user can answer on any device. Only for an explicit merge card, include `method` (northwind/web allows merge commit, squash).");
    // Through a queue, the queue picks the method, whatever the bot said.
    let queued = offer(&asked_for(), &MergeBox { queue: true, ..ready() }).unwrap();
    assert_eq!((queued.method, queued.queue), (None, true));
    assert_eq!(described(&queued), "Codealong adds northwind/web#12 “Add teams” at 1a2b3c4 to its merge queue under your GitHub sign-in, picked in Codealong on the bot's machine or on your phone.");
    assert_eq!(described(&m), "Codealong squash-merges northwind/web#12 “Add teams” at 1a2b3c4 under your GitHub sign-in, picked in Codealong on the bot's machine or on your phone.");
}

fn question(options: &[&str], multi: bool) -> Question {
    Question { question: "Merge #12 now?".into(), header: None, options: options.iter().map(|l| Choice { label: (*l).into(), description: None, recommended: false, preview: None }).collect(), multi_select: multi, form: None }
}

#[test]
fn a_merge_rides_on_a_choice_of_a_one_question_ask_that_takes_one_pick() {
    let m = asked_for();
    assert!(fits(&m, &[question(&["Merge now", "Wait"], false)], &[]).is_ok());
    assert!(fits(&m, &[], &["Merge now".into(), "Wait".into()]).is_ok());
    assert!(fits(&m, &[question(&["Merge now", "Wait"], true)], &[]).unwrap_err().contains("one pick"));
    assert!(fits(&m, &[question(&["Merge now"], false), Question { question: "And then?".into(), ..question(&["Wait"], false) }], &[]).unwrap_err().contains("one question"));
    assert!(fits(&m, &[question(&["Continue", "Wait"], false)], &[]).unwrap_err().contains("isn't among"));
    // GitHub isn't asked for an ask that doesn't fit.
    let op = Op::Ask { title: String::new(), text: String::new(), question: "Merge?".into(), choices: vec!["Wait".into()], questions: vec![], about: vec![], merge: Some(m), archive: None, helpers: vec![] };
    assert!(resolved_with(op, &|_, _| panic!("asked GitHub")).is_err());
}

#[test]
fn at_the_click_it_merges_only_within_the_rules() {
    let m = offered();
    let go = |b: MergeBox| decide(&m, &b);
    let squash = prmerge::Op::Merge { commit: Commit { method: Method::Squash, title: None, body: None, email: None }, head: HEAD.into(), delete_branch: None };
    assert_eq!(go(ready()), Decision::Go(squash.clone()));
    // Unstable is failing checks that aren't required; no review needed where the repo asks none.
    assert_eq!(go(MergeBox { merge_state: "UNSTABLE".into(), ..ready() }), Decision::Go(squash.clone()));
    assert_eq!(go(MergeBox { review_decision: None, ..ready() }), Decision::Go(squash));
    assert_eq!(go(MergeBox { state: "MERGED".into(), merged_by: Some("ana".into()), ..ready() }), Decision::Merged { by: Some("ana".into()) });
    let refused = |b: MergeBox| match go(b) {
        Decision::Refused(why) => why,
        other => panic!("{other:?}"),
    };
    assert_eq!(refused(MergeBox { head: "9f8e7d6c5b".into(), ..ready() }), "#12 has moved on to 9f8e7d6 since it was asked about at 1a2b3c4.");
    assert_eq!(refused(MergeBox { state: "CLOSED".into(), ..ready() }), "#12 was closed.");
    assert_eq!(refused(MergeBox { draft: true, ..ready() }), "#12 is a draft.");
    assert_eq!(refused(MergeBox { review_decision: Some("CHANGES_REQUESTED".into()), ..ready() }), "Changes are requested on #12.");
    assert_eq!(refused(MergeBox { review_decision: Some("REVIEW_REQUIRED".into()), ..ready() }), "#12 still needs an approving review.");
    assert_eq!(refused(MergeBox { mergeable: "CONFLICTING".into(), merge_state: "DIRTY".into(), ..ready() }), "#12 conflicts with its base.");
    assert!(refused(MergeBox { merge_state: "BEHIND".into(), ..ready() }).contains("behind its base"));
    assert!(refused(MergeBox { merge_state: "UNKNOWN".into(), ..ready() }).contains("try again"));
    assert!(refused(MergeBox { methods: vec![Method::Merge], ..ready() }).contains("no longer allows squash"));
    assert!(refused(MergeBox { queue: true, ..ready() }).contains("merges through a queue now"));
    assert!(refused(MergeBox { can_merge: false, ..ready() }).contains("can't write"));
    // Blocked is a rule not met: refused, though this sign-in may merge past the rules.
    let blocked = MergeBox { merge_state: "BLOCKED".into(), can_bypass: true, ..ready() };
    assert!(blocked.can_bypass && refused(blocked).contains("blocked"));
}

#[test]
fn through_a_queue_it_asks_for_a_place_for_that_head() {
    let queue = MergeBox { queue: true, ..ready() };
    let m = offer(&asked_for(), &queue).unwrap();
    assert_eq!(decide(&m, &queue), Decision::Go(prmerge::Op::Enqueue { head: HEAD.into() }));
    // The queue brings it up to date and runs the checks itself.
    assert_eq!(decide(&m, &MergeBox { merge_state: "BEHIND".into(), ..queue.clone() }), Decision::Go(prmerge::Op::Enqueue { head: HEAD.into() }));
    let there = MergeBox { queued: Some(prmerge::Queued { position: Some(2), state: Some("QUEUED".into()) }), ..queue.clone() };
    assert_eq!(decide(&m, &there), Decision::Queued);
    // Still no further than its reviews let it.
    assert!(matches!(decide(&m, &MergeBox { review_decision: Some("REVIEW_REQUIRED".into()), ..queue }), Decision::Refused(_)));
}

const BOT_SESSION: &str = "claude:claude:now";
const PRIMARY: &str = "claude:claude:teams";

fn board(primary: &str) -> Board {
    let of = SessionBot { id: "b-1".into(), slug: "release".into(), name: "Release".into(), n: 3, current: true, ..Default::default() };
    Board {
        lanes: vec![lane("/r", vec![Session { bot: Some(of), ..session(BOT_SESSION) }, session(PRIMARY)])],
        bots: vec![Item { bot: Bot { id: "b-1".into(), slug: "release".into(), name: "Release".into(), prompt: "Ship.".into(), ..Bot::default() }, session: Some(BOT_SESSION.into()), ..Item::default() }],
        prs: vec![pr_item(primary)],
        ..Board::default()
    }
}

fn pr_item(primary: &str) -> PrItem {
    PrItem {
        key: "northwind/web#12".into(),
        repo_slug: "northwind/web".into(),
        repo: "web".into(),
        project: "Northwind".into(),
        number: 12,
        title: "Add teams".into(),
        url: "https://github.com/northwind/web/pull/12".into(),
        state: PrState::Open,
        author: Some("me".into()),
        mine: true,
        review_requested: false,
        requested_by: None,
        requested_at: None,
        reviewers_asked: Vec::new(),
        team_asks: Vec::new(),
        asked: None,
        snoozed_until: None,
        snoozed_wake: None,
        nudge: true,
        nudge_by_default: false,
        watched: false,
        review_first: false,
        waits_to_merge: false,
        taken_over: false,
        primary: Some(primary.into()),
        primary_by: None,
        head: "teams".into(),
        base: Some("main".into()),
        checks: Checks::default(),
        merge: Merge::Unknown,
        additions: 1,
        deletions: 0,
        changed_files: 1,
        created_at: 0,
        updated_at: 0,
        merged_at: None,
        closed_at: None,
        lanes: vec!["/r".into()],
        sessions: Vec::new(),
        head_oid: Some(HEAD.into()),
        authored_by: None,
        labels: Vec::new(),
        auto_review: None,
        last_review: None,
        stale_approval: None,
        turn: None,
        deploy: None,
        shared_review: Default::default(),
    }
}

fn bot_dir(name: &str) -> crate::fixtures::Scratch {
    let dir = crate::fixtures::scratch(&format!("bot-merge-{name}"));
    change_in(&dir, |f| {
        f.bots.push(Bot { id: "b-1".into(), slug: "release".into(), name: "Release".into(), prompt: "Ship.".into(), ..Bot::default() });
        Ok(())
    })
    .unwrap();
    dir
}

/// A folder with the bot, and its ask "Merge #12 now?" open, its first choice merging #12 as
/// GitHub had it (`ready`, or `with`).
fn asking(name: &str, with: MergeBox) -> (crate::fixtures::Scratch, String) {
    let dir = bot_dir(name);
    let op = Op::Ask { title: "Merge #12?".into(), text: String::new(), question: String::new(), choices: vec![], questions: vec![question(&["Merge now", "Wait"], false)], about: vec![], merge: Some(asked_for()), archive: None, helpers: vec![] };
    let op = resolved_with(op, &|repo, n| {
        assert_eq!((repo, n), ("northwind/web", 12));
        Ok(with.clone())
    })
    .unwrap();
    let OpResult::Said(e) = apply_locked(&dir, op, Some(BOT_SESSION), Some(&board(PRIMARY)), &crate::config::Config::default(), 10).unwrap() else { panic!() };
    (dir, e.id)
}

/// Stand-ins for GitHub and the PR's primary session: the box `read` gives, what `act` answers,
/// and what's been acted and told.
struct Stand {
    boxes: RefCell<Vec<MergeBox>>,
    acted: RefCell<Vec<prmerge::Op>>,
    answer: RefCell<Option<Result<Acted, String>>>,
    told: RefCell<Vec<(String, String)>>,
}

impl Stand {
    fn new(boxes: Vec<MergeBox>, answer: Result<Acted, String>) -> Stand {
        Stand { boxes: RefCell::new(boxes), acted: RefCell::default(), answer: RefCell::new(Some(answer)), told: RefCell::default() }
    }

    fn pick(&self, dir: &Path, ask: &str, shown: &str, primary: &str) -> Result<Picked, String> {
        let read = |_: &str, _: u64| -> Result<MergeBox> {
            let mut all = self.boxes.borrow_mut();
            Ok(if all.len() > 1 { all.remove(0) } else { all[0].clone() })
        };
        let act = |_: u64, id: &str, op: &prmerge::Op| -> Result<Acted> {
            assert_eq!(id, "PR_12");
            self.acted.borrow_mut().push(op.clone());
            self.answer.borrow_mut().take().expect("acted twice").map_err(|e| anyhow!(e))
        };
        let tell = |key: &str, text: &str| -> Result<(), String> {
            self.told.borrow_mut().push((key.into(), text.into()));
            Ok(())
        };
        pick_in(dir, &board(primary), &Hands { read: &read, act: &act, tell: &tell }, "release", ask, shown, 50)
    }

    fn follow(&self, dir: &Path) {
        let read = |_: &str, _: u64| -> Result<MergeBox> { Ok(self.boxes.borrow()[0].clone()) };
        let act = |_: u64, _: &str, _: &prmerge::Op| -> Result<Acted> { panic!("a follow-up never merges") };
        let tell = |key: &str, text: &str| -> Result<(), String> {
            self.told.borrow_mut().push((key.into(), text.into()));
            Ok(())
        };
        follow_up_in(dir, &board(PRIMARY), &Hands { read: &read, act: &act, tell: &tell }, 90);
    }
}

fn fired(dir: &Path) -> Vec<Fired> {
    schedules::load_runs_in(dir).unwrap().fired
}

fn open(dir: &Path) -> Vec<voice::OpenAsk> {
    voice::open_asks(&voice::read_in(dir, "b-1"))
}

fn pending(dir: &Path) -> Vec<Pending> {
    crate::store::read_or_default(&file_in(dir, "b-1"))
}

#[test]
fn the_ask_keeps_githubs_words_and_says_what_its_choice_does() {
    let (dir, id) = asking("kept", ready());
    let a = &open(&dir)[0];
    assert_eq!(a.id, id);
    let m = a.merge.as_ref().unwrap();
    assert_eq!((m.option.as_str(), m.title.as_str(), m.head.as_str()), ("Merge now", "Add teams", HEAD));
    let opts = &a.questions[0].options;
    assert_eq!(opts[0].description.as_deref(), Some(described(m).as_str()));
    assert_eq!(opts[1].description, None);
}

#[test]
fn your_click_merges_once_and_the_bot_and_the_prs_session_hear_of_it() {
    let (dir, id) = asking("merges", ready());
    let stand = Stand::new(vec![ready()], Ok(Acted { merged: true, commit: Some("9f8e7d6c5b4a".into()), note: None }));
    // Only the head the card showed.
    assert!(stand.pick(&dir, &id, "0000000", PRIMARY).unwrap_err().contains("changed since it was shown"));
    let picked = stand.pick(&dir, &id, HEAD, PRIMARY).unwrap();
    assert_eq!(picked, Picked { message: "Merged #12 as 9f8e7d6.".into(), repo: "northwind/web".into(), number: 12, merged: true, queued: false, commit: Some("9f8e7d6c5b4a".into()) });
    assert_eq!(stand.acted.borrow().len(), 1);
    // Your answer is kept, the ask closed, and nothing is left to follow.
    assert!(open(&dir).is_empty() && pending(&dir).is_empty());
    let yours = voice::read_in(&dir, "b-1").pop().unwrap();
    let line = "Codealong merged northwind/web#12 (“Add teams”) at 1a2b3c4 under your user's GitHub sign-in: merge commit 9f8e7d6.";
    assert_eq!((yours.kind, yours.reply_to.as_deref(), yours.text.as_str()), (voice::Kind::You, Some(id.as_str()), line));
    assert_eq!(yours.answers.get("Merge #12 now?"), Some(&vec!["Merge now".to_string()]));
    let to_bot = fired(&dir).pop().unwrap();
    assert!(to_bot.by_hand && !to_bot.codealong);
    assert_eq!(to_bot.text, format!("Your user answered your question “Merge #12 now?” ({id}):\n\nMerge now\n\n{line}"));
    // A bot an agent made is sent it as Codealong's: its reply is still yours, found by what's kept
    // as your answer among the paragraphs of the prompt.
    let items = vec![crate::transcript::item(yours.at + 1_000, "codealong", &to_bot.text), crate::transcript::item(yours.at + 2_000, "agent", "Noted: #12 is in.")];
    let turn = voice::closing(&items, &[(yours.at, yours.text.clone())], &[], BOT_SESSION, 3, false);
    assert_eq!((turn[0].kind, turn[0].heard), (voice::Kind::Reply, Some(yours.at)), "{turn:?}");
    let told = stand.told.borrow();
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].0, PRIMARY);
    assert!(told[0].1.starts_with("Your user merged northwind/web#12 from Release's ask."), "{}", told[0].1);
    drop(told);
    // A second click, from another window or device, finds it answered.
    assert!(stand.pick(&dir, &id, HEAD, PRIMARY).unwrap_err().contains("isn't open any more"));
    assert_eq!(stand.acted.borrow().len(), 1);
}

#[test]
fn a_click_while_another_merges_from_the_ask_waits_for_it() {
    let (dir, id) = asking("twice", ready());
    let stand = Stand::new(vec![ready()], Ok(Acted { merged: true, ..Acted::default() }));
    let held = Claim::take("b-1", &id).unwrap();
    assert!(stand.pick(&dir, &id, HEAD, PRIMARY).unwrap_err().contains("merging #12 from this ask already"));
    // Nor is the ask answered or dismissed under it.
    let answer = Op::Answer { id: "b-1".into(), ask_id: Some(id.clone()), at: 0, answers: BTreeMap::new(), text: "Wait".into() };
    assert!(apply_locked(&dir, answer, None, Some(&board(PRIMARY)), &crate::config::Config::default(), 40).unwrap_err().to_string().contains("merging"));
    drop(held);
    assert!(stand.pick(&dir, &id, HEAD, PRIMARY).is_ok());
    assert_eq!(stand.acted.borrow().len(), 1);
}

#[test]
fn a_refusal_merges_nothing_says_why_and_leaves_the_ask_open() {
    let (dir, id) = asking("refused", ready());
    let stand = Stand::new(vec![MergeBox { review_decision: Some("REVIEW_REQUIRED".into()), ..ready() }], Ok(Acted::default()));
    assert_eq!(stand.pick(&dir, &id, HEAD, PRIMARY).unwrap_err(), "#12 still needs an approving review. Nothing was merged.");
    assert!(stand.acted.borrow().is_empty());
    assert_eq!(open(&dir).len(), 1);
    assert!(pending(&dir).is_empty());
    let to_bot = fired(&dir).pop().unwrap();
    assert!(to_bot.codealong && to_bot.text.contains("didn't merge northwind/web#12: #12 still needs an approving review.") && to_bot.text.contains("the ask stays open"), "{}", to_bot.text);
    assert!(stand.told.borrow()[0].1.contains("didn't merge it: #12 still needs an approving review."));
    // GitHub refusing it is a refusal too, in GitHub's words.
    let stand = Stand::new(vec![ready()], Err("Couldn't merge #12: Head branch was modified. Review and try the merge again.".into()));
    assert_eq!(stand.pick(&dir, &id, HEAD, PRIMARY).unwrap_err(), "GitHub refused it: Head branch was modified. Review and try the merge again. Nothing was merged.");
    assert_eq!((open(&dir).len(), stand.acted.borrow().len()), (1, 1));
}

#[test]
fn a_merge_whose_outcome_isnt_known_yet_says_so_and_the_next_look_settles_it() {
    let timed_out = || Err("Couldn't merge #12: gh timed out after 60s".to_string());
    let merged = MergeBox { state: "MERGED".into(), merged_by: Some("me".into()), ..ready() };
    // `gh` gave up waiting, and GitHub's box still says open: neither merged nor refused, so nobody
    // is told either, the ask stays open, and the note stays for the next look.
    let (dir, id) = asking("unknown", ready());
    let stand = Stand::new(vec![ready(), ready()], timed_out());
    let why = stand.pick(&dir, &id, HEAD, PRIMARY).unwrap_err();
    assert!(why.starts_with("Couldn't tell yet whether GitHub merged #12 (gh timed out after 60s)"), "{why}");
    assert_eq!((open(&dir).len(), pending(&dir).len(), pending(&dir)[0].answered), (1, 1, false));
    assert!(fired(&dir).is_empty() && stand.told.borrow().is_empty());
    // The next look finds it merged, and keeps it as yours.
    Stand::new(vec![merged.clone()], Ok(Acted::default())).follow(&dir);
    assert!(open(&dir).is_empty() && pending(&dir).is_empty());
    assert!(fired(&dir).pop().unwrap().text.ends_with("northwind/web#12 has merged, by me."));

    // Gave up waiting, and the box says merged: it's merged.
    let (dir, id) = asking("unknown-merged", ready());
    let picked = Stand::new(vec![ready(), merged.clone()], timed_out()).pick(&dir, &id, HEAD, PRIMARY).unwrap();
    assert!(picked.merged && open(&dir).is_empty() && pending(&dir).is_empty(), "{picked:?}");

    // GitHub took it without saying it merged: the box says which.
    let (dir, id) = asking("untold", ready());
    let picked = Stand::new(vec![ready(), merged], Ok(Acted { merged: false, commit: None, note: None })).pick(&dir, &id, HEAD, PRIMARY).unwrap();
    assert_eq!(picked.message, "Merged #12.");
    let (dir, id) = asking("untold-open", ready());
    let why = Stand::new(vec![ready(), ready()], Ok(Acted::default())).pick(&dir, &id, HEAD, PRIMARY).unwrap_err();
    assert!(why.contains("GitHub took it without saying it merged") && pending(&dir).len() == 1 && open(&dir).len() == 1, "{why}");
}

#[test]
fn a_pr_merged_since_it_asked_is_merged_without_another_try() {
    let (dir, id) = asking("already", ready());
    let stand = Stand::new(vec![MergeBox { state: "MERGED".into(), merged_by: Some("ana".into()), ..ready() }], Ok(Acted::default()));
    assert_eq!(stand.pick(&dir, &id, HEAD, PRIMARY).unwrap().message, "#12 had merged already.");
    assert!(stand.acted.borrow().is_empty() && open(&dir).is_empty());
    assert!(fired(&dir).pop().unwrap().text.ends_with("northwind/web#12 had merged already, by ana: Codealong did nothing more."));
    // The PR's session isn't told what it had already.
    assert!(stand.told.borrow().is_empty());
}

#[test]
fn the_bots_own_session_isnt_told_twice() {
    let (dir, id) = asking("own", ready());
    let stand = Stand::new(vec![ready()], Ok(Acted { merged: true, ..Acted::default() }));
    stand.pick(&dir, &id, HEAD, BOT_SESSION).unwrap();
    assert!(stand.told.borrow().is_empty(), "the bot's session is the PR's primary, and the bot is told");
}

#[test]
fn a_plain_merge_choice_sends_the_question_and_commit_back_to_the_bot() {
    let dir = bot_dir("plain");
    let ask = "Squash and merge northwind/web#12 at 1a2b3c4?";
    let op = Op::Ask { title: String::new(), text: String::new(), question: ask.into(), choices: vec!["Merge now".into(), "Wait".into()], questions: vec![], about: vec![], merge: None, archive: None, helpers: vec![] };
    let op = resolved_with(op, &|_, _| panic!("a plain question doesn't read the merge box")).unwrap();
    let cfg = crate::config::Config::default();
    let OpResult::Said(e) = apply_locked(&dir, op, Some(BOT_SESSION), Some(&board(PRIMARY)), &cfg, 10).unwrap() else { panic!() };
    assert!(open(&dir)[0].merge.is_none());
    let answer = Op::Answer { id: "b-1".into(), ask_id: Some(e.id.clone()), at: 0, answers: BTreeMap::from([(ask.into(), vec!["Merge now".into()])]), text: String::new() };
    let OpResult::Sent(sent) = apply_locked(&dir, answer, None, Some(&board(PRIMARY)), &cfg, 40).unwrap() else { panic!() };
    assert_eq!(sent.text, format!("Your user answered your question “{ask}” ({}):\n\nMerge now", e.id));
    assert!(sent.by_hand && open(&dir).is_empty() && pending(&dir).is_empty());
}

#[test]
fn only_its_own_click_picks_the_merges_choice() {
    let (dir, id) = asking("answer", ready());
    let answer = |picked: &str| Op::Answer { id: "b-1".into(), ask_id: Some(id.clone()), at: 0, answers: BTreeMap::from([("Merge #12 now?".to_string(), vec![picked.to_string()])]), text: String::new() };
    // A plain answer naming it (an older phone's, an agent's through the server) merges nothing.
    let why = apply_locked(&dir, answer("Merge now"), None, Some(&board(PRIMARY)), &crate::config::Config::default(), 40).unwrap_err().to_string();
    assert!(why.contains("“Merge now” merges northwind/web#12") && why.contains("Nothing else picks it"), "{why}");
    assert_eq!(open(&dir).len(), 1);
    // The other choices answer as any ask's do.
    assert!(apply_locked(&dir, answer("Wait"), None, Some(&board(PRIMARY)), &crate::config::Config::default(), 41).is_ok());
    assert!(open(&dir).is_empty());
}

#[test]
fn through_a_queue_the_bot_hears_when_it_merges_or_is_put_out() {
    let queue = MergeBox { queue: true, ..ready() };
    let (dir, id) = asking("queue", queue.clone());
    let stand = Stand::new(vec![queue.clone()], Ok(Acted::default()));
    let picked = stand.pick(&dir, &id, HEAD, PRIMARY).unwrap();
    assert_eq!((picked.message.as_str(), picked.queued, picked.merged), ("Added #12 to the merge queue.", true, false));
    assert_eq!(stand.acted.borrow()[0], prmerge::Op::Enqueue { head: HEAD.into() });
    assert!(open(&dir).is_empty());
    assert!(pending(&dir)[0].answered, "followed");
    // Still in the queue: nothing to say.
    let waiting = Stand::new(vec![MergeBox { queued: Some(prmerge::Queued { position: Some(1), state: Some("AWAITING_CHECKS".into()) }), ..queue.clone() }], Ok(Acted::default()));
    let before = fired(&dir).len();
    waiting.follow(&dir);
    assert_eq!((fired(&dir).len(), pending(&dir).len()), (before, 1));
    // Merged by the queue: the bot and the PR's session are told, once.
    let merged = Stand::new(vec![MergeBox { state: "MERGED".into(), ..queue.clone() }], Ok(Acted::default()));
    merged.follow(&dir);
    assert!(fired(&dir).pop().unwrap().text.contains("has merged"));
    assert_eq!(merged.told.borrow().len(), 1);
    assert!(pending(&dir).is_empty());
    merged.follow(&dir);
    assert_eq!(merged.told.borrow().len(), 1);

    // Put out of the queue.
    let (dir, id) = asking("queue-out", queue.clone());
    Stand::new(vec![queue.clone()], Ok(Acted::default())).pick(&dir, &id, HEAD, PRIMARY).unwrap();
    Stand::new(vec![queue], Ok(Acted::default())).follow(&dir);
    assert!(fired(&dir).pop().unwrap().text.contains("put out of the queue without merging"));
    assert!(pending(&dir).is_empty());
}

#[test]
fn a_server_that_stopped_mid_merge_finds_it_merged_rather_than_trying_again() {
    let (dir, id) = asking("stopped", ready());
    // As a click leaves it before GitHub's answer is kept.
    note(&dir, "b-1", Pending { ask: id.clone(), merge: offered(), at: 20, answered: false }).unwrap();
    let merged = Stand::new(vec![MergeBox { state: "MERGED".into(), merged_by: Some("me".into()), ..ready() }], Ok(Acted::default()));
    merged.follow(&dir);
    assert!(open(&dir).is_empty() && pending(&dir).is_empty());
    let to_bot = fired(&dir).pop().unwrap();
    assert!(to_bot.text.contains("Merge now") && to_bot.text.ends_with("northwind/web#12 has merged, by me."), "{}", to_bot.text);

    // One that didn't get as far: the note goes, and the ask stays open to pick again.
    let (dir, id) = asking("stopped-early", ready());
    note(&dir, "b-1", Pending { ask: id.clone(), merge: offered(), at: 20, answered: false }).unwrap();
    Stand::new(vec![ready()], Ok(Acted::default())).follow(&dir);
    assert!(pending(&dir).is_empty());
    assert_eq!(open(&dir).len(), 1);
    assert!(fired(&dir).is_empty());
}
