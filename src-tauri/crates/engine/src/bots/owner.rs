//! Whose a PR or a todo is among your bots, so you're asked about it by one of them. Two bots that
//! both come on the same PR (one keeps watch over the project, another looks after its deploys)
//! would each put a card to you about it.
//!
//! It's the bot it was handed to, while that hand-over is open (handover.rs). Else, while the PR is
//! open or the todo isn't done, it's the bot whose work it is: the one whose session, or whose
//! helper, is its primary one (`PrItem::primary`, `Todo::primary`). One that has merged is
//! nobody's by that, since whoever asks about it then (a deploy to roll back) isn't who wrote it.
//! A helper you've taken over is yours, so what it works on is no bot's; nor does a bot that's
//! archived, which can't ask, keep anything from the others.
//!
//! An ask that says it's about a PR or a todo that's another bot's is turned down, naming that bot
//! (`refuses`, mod.rs `ask_in`). What a bot says to you (`bot say`) isn't: it's news, and asks
//! nothing of you.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use super::handover::{self, HandOver};
use super::{had, Item, PrBot};
use crate::model::Board;

/// The bot a PR or a todo is with, and the open hand-over it has it by; none where it's the bot's
/// own work.
pub(crate) struct Owner<'a> {
    pub item: &'a Item,
    pub handed: Option<&'a HandOver>,
}

/// Whose `about` is (as `handover::named` writes it) on `board`, `handed` being the hand-overs.
pub(crate) fn of<'a>(board: &'a Board, handed: &'a [HandOver], about: &str) -> Option<Owner<'a>> {
    let there = |item: &&Item| item.bot.archived_at.is_none();
    if let Some((h, _)) = handover::taken(handed, &[about.to_string()]) {
        if let Some(item) = board.bots.iter().filter(there).find(|i| i.bot.id == h.to) {
            return Some(Owner { item, handed: Some(h) });
        }
    }
    let same = |key: &str| crate::prlinks::pr_key(key) == crate::prlinks::pr_key(about);
    let pr = board.prs.iter().filter(|p| p.state.is_open() && same(&p.key)).find_map(|p| p.primary.as_deref());
    let todo = || board.todos.iter().filter(|t| crate::todos::is_open(t) && t.id == about).find_map(|t| Some(t.primary.as_ref()?.session.as_str()));
    let item = working_on(board, pr.or_else(todo)?)?;
    there(&item).then_some(Owner { item, handed: None })
}

/// The bot that session `key` works for: its own session, now or before, or a helper of its, or of
/// one of its helpers, but for one you've taken over and what that one started.
fn working_on<'a>(board: &'a Board, key: &str) -> Option<&'a Item> {
    let (mut at, mut seen) = (key, HashSet::new());
    while seen.insert(at) {
        // One you put under a bot with no session has the bot itself for its parent (`bot:<id>`).
        if let Some(item) = had(board, at) {
            return Some(item);
        }
        let helper = board.session(at)?.1.helper.as_ref().filter(|h| !h.yours)?;
        at = helper.parent.as_deref()?;
    }
    None
}

/// Why bot `id` can't ask you about `about` (each as the bot named it): the first PR or todo of
/// them that's another bot's, and what to do instead. One that doesn't read as either is passed
/// over: it's a link on the card and no more.
pub(crate) fn refuses<'s>(board: &Board, handed: &[HandOver], id: &str, about: impl Iterator<Item = &'s str>) -> Option<String> {
    about.filter_map(|a| handover::named(a).ok()).find_map(|a| {
        let owner = of(board, handed, &a).filter(|o| o.item.bot.id != id)?;
        let bot = &owner.item.bot;
        let how = match owner.handed {
            Some(h) => format!("it was handed that ({})", h.id),
            None => "its session or its helper works on it".into(),
        };
        Some(format!("{a} is with {}: {how}, and one bot asks your user about a PR or a todo, so nothing was asked. Tell that bot what needs deciding (`codealong bot send {} \"<what>\"`), or have it hand you the work. Leave {a} out of `about` only where your question isn't about it.", handover::link(bot), bot.slug))
    })
}

/// The hand-overs, none where hand-overs.json doesn't read, which is said on stderr: whose a PR is
/// by its sessions still holds, and a file gone wrong keeps no bot from asking you something.
pub(crate) fn handed_in(support: &Path) -> Vec<HandOver> {
    handover::load_in(support).unwrap_or_else(|e| {
        eprintln!("codealong: couldn't tell what's handed over among the bots: {e:#}");
        Vec::new()
    })
}

/// The bot each PR of `board` is with (`Board::pr_bots`), once the board has its bots: one that has
/// merged or closed is with a bot only while it's handed over (`of`).
pub(crate) fn of_prs(board: &Board, handed: &[HandOver]) -> BTreeMap<String, PrBot> {
    let named = |id: &str| board.bots.iter().find(|i| i.bot.id == id).map(|i| i.bot.name.clone());
    let with = |o: Owner| PrBot {
        id: o.item.bot.id.clone(),
        slug: o.item.bot.slug.clone(),
        name: o.item.bot.name.clone(),
        face: o.item.face.clone(),
        hand_over: o.handed.map(|h| h.id.clone()),
        from: o.handed.and_then(|h| named(&h.from)),
    };
    board.prs.iter().filter_map(|p| Some((p.key.clone(), with(of(board, handed, &p.key)?)))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::handover::{Back, State};
    use crate::bots::{apply_op_in, change_in, Bot, Op};
    use crate::fixtures::{lane, session};
    use crate::model::{Helper, PrItem, PrState, Session, SessionBot};
    use crate::todos::{Primary, Todo, TodoStatus};

    const PR: &str = "northwind/web#12";

    fn item(id: &str, slug: &str, key: &str) -> Item {
        Item { bot: Bot { id: id.into(), slug: slug.into(), name: slug.to_uppercase(), ..Bot::default() }, session: Some(key.into()), kept: Some(key.into()), n: 1, ..Item::default() }
    }

    fn helper(key: &str, parent: &str) -> Session {
        Session { helper: Some(Helper { parent: Some(parent.into()), report: true, ..Default::default() }), ..session(key) }
    }

    /// Two bots, the first's helper being the primary session of a PR and of a todo.
    fn board() -> Board {
        let bot = |id: &str, slug: &str, key: &str| Session { bot: Some(SessionBot { id: id.into(), slug: slug.into(), current: true, ..Default::default() }), ..session(key) };
        let sessions = vec![bot("b-1", "lead", "c:a:lead"), bot("b-2", "ops", "c:a:ops"), helper("c:a:h", "c:a:lead"), session("c:a:mine")];
        let pr: PrItem = serde_json::from_value(serde_json::json!({
            "key": PR, "repoSlug": "northwind/web", "repo": "web", "project": "Northwind", "number": 12, "title": "Ship it",
            "url": "https://github.com/northwind/web/pull/12", "state": "open", "author": "ana", "mine": true, "primary": "c:a:h",
            "reviewRequested": false, "head": "ship", "checks": crate::model::Checks::default(), "merge": crate::model::Merge::default(), "additions": 1, "deletions": 0,
            "changedFiles": 1, "createdAt": 1, "updatedAt": 2, "lanes": [], "sessions": [], "labels": []
        }))
        .unwrap();
        let todo = Todo { id: "t-1".into(), status: TodoStatus::InProgress, primary: Some(Primary { session: "c:a:h".into(), since: 1 }), ..Todo::default() };
        Board { lanes: vec![lane("/r", sessions)], bots: vec![item("b-1", "lead", "c:a:lead"), item("b-2", "ops", "c:a:ops")], prs: vec![pr], todos: vec![todo], ..Board::default() }
    }

    fn handed(to: &str, about: &str) -> HandOver {
        HandOver { id: "ho-1".into(), to: to.into(), from: "b-1".into(), about: vec![about.into()], ..HandOver::default() }
    }

    fn whose(board: &Board, handed: &[HandOver], about: &str) -> Option<(String, bool)> {
        of(board, handed, about).map(|o| (o.item.bot.id.clone(), o.handed.is_some()))
    }

    #[test]
    fn a_pr_is_the_bots_whose_helper_works_on_it_until_its_handed_to_another() {
        let mut b = board();
        let lead = Some(("b-1".to_string(), false));
        assert_eq!((whose(&b, &[], PR), whose(&b, &[], "Northwind/Web#12"), whose(&b, &[], "t-1")), (lead.clone(), lead.clone(), lead.clone()));
        assert_eq!(whose(&b, &[handed("b-2", PR)], PR), Some(("b-2".into(), true)));
        // Back, it's the first's again; and one about something else says nothing of it.
        let back = HandOver { state: State::Done, back: Some(Back::default()), ..handed("b-2", PR) };
        assert_eq!((whose(&b, &[back], PR), whose(&b, &[handed("b-2", "northwind/web#13")], PR)), (lead.clone(), lead.clone()));
        // The bot's own session, one it had before, a helper of its helper's, one that an earlier
        // session of its started, and one you put under it while it had no session.
        b.bots[0].past = vec![crate::schedules::PastSession { key: "c:a:earlier".into(), ..Default::default() }];
        b.lanes[0].sessions.extend([helper("c:a:h2", "c:a:h"), helper("c:a:h3", "c:a:earlier"), helper("c:a:h4", "bot:b-1")]);
        for key in ["c:a:lead", "c:a:earlier", "c:a:h2", "c:a:h3", "c:a:h4"] {
            b.prs[0].primary = Some(key.into());
            assert_eq!(whose(&b, &[], PR), lead, "{key}");
        }
        // One that started itself, in a list gone wrong, is nobody's rather than looked for forever.
        b.lanes[0].sessions.push(helper("c:a:loop", "c:a:loop"));
        b.prs[0].primary = Some("c:a:loop".into());
        assert_eq!(whose(&b, &[], PR), None);
    }

    #[test]
    fn a_pr_thats_yours_merged_or_an_archived_bots_is_no_bots() {
        let with = |f: &dyn Fn(&mut Board)| {
            let mut b = board();
            f(&mut b);
            b
        };
        assert_eq!(whose(&with(&|b| b.prs[0].primary = Some("c:a:mine".into())), &[], PR), None);
        assert_eq!(whose(&with(&|b| b.prs[0].primary = None), &[], PR), None);
        assert_eq!(whose(&with(&|b| b.lanes[0].sessions[2].helper.as_mut().unwrap().yours = true), &[], PR), None, "a helper you took over");
        assert_eq!(whose(&with(&|b| b.todos[0].status = TodoStatus::Done), &[], "t-1"), None);
        assert_eq!(whose(&with(&|b| b.todos[0].archived_at = Some(1)), &[], "t-1"), None);
        assert_eq!(whose(&board(), &[], "northwind/web#99"), None);
        // Merged, it's only whoever has the work on it now.
        let merged = with(&|b| b.prs[0].state = PrState::Merged);
        assert_eq!((whose(&merged, &[], PR), whose(&merged, &[handed("b-2", PR)], PR)), (None, Some(("b-2".into(), true))));
        // The board says the same of it (`codealong pr show` reads that), till it's handed back.
        let back = HandOver { state: State::Done, back: Some(Back::default()), ..handed("b-2", PR) };
        assert_eq!(of_prs(&merged, &[handed("b-2", PR)]).get(PR).map(|b| b.slug.as_str()), Some("ops"));
        assert!(of_prs(&merged, &[back]).is_empty());
        // An archived bot can't ask, so it keeps no other from it.
        let away = with(&|b| b.bots[1].bot.archived_at = Some(1));
        assert_eq!(whose(&away, &[handed("b-2", PR)], PR), Some(("b-1".into(), false)));
        assert_eq!(whose(&with(&|b| b.bots[0].bot.archived_at = Some(1)), &[], PR), None);
    }

    #[test]
    fn another_bots_ask_about_it_is_turned_down_and_its_own_isnt() {
        let b = board();
        let why = |id: &str, handed: &[HandOver], about: &[&str]| refuses(&b, handed, id, about.iter().copied());
        assert_eq!(why("b-1", &[], &[PR, "t-1"]), None);
        let said = why("b-2", &[], &["c:a:h", "https://github.com/northwind/web/pull/12"]).unwrap();
        assert!(said.starts_with("northwind/web#12 is with [LEAD](codealong://bot/lead): its session or its helper works on it") && said.contains("`codealong bot send lead"), "{said}");
        assert!(why("b-2", &[], &["codealong://todo/t-1"]).is_some());
        // Handed over, it's the other way round.
        let over = [handed("b-2", PR)];
        assert!(why("b-1", &over, &[PR]).unwrap().contains("it was handed that (ho-1)"));
        assert_eq!(why("b-2", &over, &[PR]), None);
        // The board says both: whose it is, and who handed it over.
        let with = |handed: &[HandOver]| of_prs(&b, handed).remove(PR).unwrap();
        assert_eq!(with(&over), PrBot { id: "b-2".into(), slug: "ops".into(), name: "OPS".into(), hand_over: Some("ho-1".into()), from: Some("LEAD".into()), ..PrBot::default() });
        assert_eq!(with(&[]), PrBot { id: "b-1".into(), slug: "lead".into(), name: "LEAD".into(), ..PrBot::default() });
        // What nobody has, and what isn't a PR or a todo, anyone asks about.
        assert_eq!(why("b-2", &[], &["northwind/web#99", "c:a:h", "s-1", "#12", ""]), None);
    }

    /// As a bot's session asks it: the ask isn't in its conversation, what it says is, and the bot
    /// the PR is with asks.
    #[test]
    fn a_bots_session_asks_only_about_what_its_bot_has() {
        let (dir, b) = (crate::fixtures::scratch("owner-asks"), board());
        change_in(&dir, |f| {
            f.bots.extend(b.bots.iter().map(|i| i.bot.clone()));
            Ok(())
        })
        .unwrap();
        let ask = || Op::Ask { title: String::new(), text: String::new(), question: "Ship it now?".into(), choices: vec!["Now".into(), "Later".into()], questions: vec![], about: vec![PR.into()], merge: None, archive: None, helpers: vec![] };
        let run = |by: &str, op: Op| apply_op_in(&dir, op, Some(by), Some(&b), &crate::config::Config::default(), 1);
        assert!(run("c:a:ops", ask()).unwrap_err().to_string().contains("nothing was asked"));
        // Nor one that only offers to merge it, past the look at GitHub that asks where it stands.
        let head = "1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d";
        let merge = codealong_peer::bots::AskMerge { option: "Now".into(), repo: "northwind/web".into(), number: 12, head: head.into(), ..Default::default() };
        let offers = Op::Ask { title: String::new(), text: String::new(), question: "Merge it?".into(), choices: vec!["Now".into(), "Later".into()], questions: vec![], about: vec![], merge: Some(merge), archive: None, helpers: vec![] };
        let said = crate::bots::apply_locked(&dir, offers, Some("c:a:ops"), Some(&b), &crate::config::Config::default(), 1).unwrap_err().to_string();
        assert!(said.contains("northwind/web#12 is with [LEAD]"), "{said}");
        assert!(crate::bots::voice::read_in(&dir, "b-2").is_empty());
        run("c:a:ops", Op::Say { text: "The rollout is done.".into(), about: vec![PR.into()] }).unwrap();
        run("c:a:lead", ask()).unwrap();
        // Handed over, the other bot asks about it, and the first doesn't.
        let give = handover::Do::Give { to: "ops".into(), brief: "Ship it.".into(), about: vec![PR.into()], yours: None };
        run("c:a:lead", Op::HandOver { hand: give }).unwrap();
        assert!(run("c:a:lead", ask()).unwrap_err().to_string().contains("it was handed that (ho-"));
        run("c:a:ops", ask()).unwrap();
        // A file that doesn't read keeps no bot from asking.
        std::fs::write(dir.join(handover::FILE), "{").unwrap();
        run("c:a:lead", ask()).unwrap();
    }
}
