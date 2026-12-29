//! Teammates' shared work as the windows list it beside yours, as they list your other devices'
//! (peers.rs): each publisher's shared worktrees as lanes tagged with whose they are
//! (`Lane::teammate`), each shared session in them a session there, and a shared session's turns
//! as a page of its conversation. Read only: a window comments on them through the team, and
//! nothing Codealong does to a session reaches one, since no key here is any harness's.
//!
//! Only windows read these, through `team_caller` (calls.rs). None goes on the board, to another of
//! your devices or to an agent, whose summary of teammates' work is `team_session_index`.

use std::collections::BTreeMap;

use codealong_peer::sharing::{SharedPage, SharedSession, SharedWork, SharedWorktree};
use serde::Serialize;
use crate::model::{Checks, Emblem, Helper, Lane, Merge, Pr, PrSession, Session, Status, TeammateTag};
use crate::transcript::{WireItem, WirePage};
use super::team::TeamSessions;

/// What every teammate's session and worktree key starts with: no harness's key does, nor another
/// device's (`@<short>:`).
pub const PREFIX: &str = "team:";

/// Where a teammate's session is shared: the team's room, the member whose feed shares it (one of
/// their computers), and its id in that feed. A key is the three after `PREFIX`, each hex.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub room: String,
    pub owner: String,
    pub id: String,
}

impl Key {
    /// The key a window knows a teammate's session or worktree by. This is the one place its form
    /// is written.
    pub fn of(room: &str, owner: &str, id: &str) -> String {
        format!("{PREFIX}{room}:{owner}:{id}")
    }

    /// What an agent knows the session by: a hash, so it names neither the room nor the computer,
    /// and no command takes it for a session's key.
    pub fn told(&self) -> String {
        use sha2::{Digest, Sha256};
        let hash = Sha256::digest(Key::of(&self.room, &self.owner, &self.id).as_bytes());
        format!("teammate:{}", data_encoding::HEXLOWER.encode(&hash[..8]))
    }

    /// A teammate's session key, or none for any other.
    pub fn parse(key: &str) -> Option<Key> {
        let mut parts = key.strip_prefix(PREFIX)?.split(':');
        let (room, owner, id) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() || [room, owner, id].iter().any(|p| p.is_empty()) {
            return None;
        }
        Some(Key { room: room.into(), owner: owner.into(), id: id.into() })
    }
}

/// A teammate the people filter offers, whether or not they share a session now.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct Teammate {
    pub person: String,
    pub name: String,
}

/// Teammates' shared work in the projects asked for (calls.rs `team_lanes`).
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct TeamLanes {
    /// Each person once, by their name, however many computers and projects they share from.
    pub people: Vec<Teammate>,
    pub lanes: Vec<Lane>,
    /// Their sessions that worked on each PR (`worked`), by its key in lowercase, as the devices
    /// view has your other machines' (`DevicesView::pr_sessions`).
    pub prs: BTreeMap<String, Vec<PrSession>>,
}

/// A teammate's session by the id an agent has for it (`Key::told`): the key a window shows it by,
/// and whose it is.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct ToldTeammate {
    pub key: String,
    pub project: String,
    pub name: String,
    pub title: Option<String>,
}

pub fn named(feeds: &[TeamSessions], id: &str) -> Option<ToldTeammate> {
    feeds.iter().find_map(|f| {
        let s = f.worktrees.iter().flat_map(|w| &w.sessions).find(|s| Key { room: f.room.clone(), owner: f.owner.clone(), id: s.id.clone() }.told() == id)?;
        Some(ToldTeammate { key: Key::of(&f.room, &f.owner, &s.id), project: f.project.clone(), name: f.name.clone(), title: s.title.clone() })
    })
}

/// Each publisher's shared worktrees as lanes, newest work first in each.
pub fn lanes(feeds: &[TeamSessions]) -> TeamLanes {
    let mut people: Vec<Teammate> = Vec::new();
    for f in feeds {
        if !people.iter().any(|p| p.person == f.person) {
            people.push(Teammate { person: f.person.clone(), name: f.name.clone() });
        }
    }
    people.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.person.cmp(&b.person)));
    let lanes = feeds.iter().flat_map(|f| f.worktrees.iter().filter(|w| !w.sessions.is_empty()).map(move |w| lane(f, w))).collect();
    let mut prs: BTreeMap<String, Vec<PrSession>> = BTreeMap::new();
    for f in feeds {
        for w in worked(f) {
            for id in &w.sessions {
                let Some(place) = listed_in(f, &w, id) else { continue };
                let at = prs.entry(format!("{}#{}", w.repo, w.number).to_lowercase()).or_default();
                let key = Key::of(&f.room, &f.owner, id);
                // Two worktrees on one PR can both list it.
                if at.iter().any(|s| s.key == key) { continue; }
                at.push(PrSession { key, lane: Key::of(&f.room, &f.owner, &place.id), pushes: 0, primary: None, via_helper: false });
            }
        }
    }
    TeamLanes { people, lanes, prs }
}

/// The PRs a publisher's sessions worked on, as it says. One from a build that doesn't say goes by
/// its worktrees: a session worked on the PR its worktree is on.
/// Retire once every team's members run v0.66.0 or later, which says.
fn worked(f: &TeamSessions) -> Vec<SharedWork> {
    f.prs.clone().unwrap_or_else(|| f.worktrees.iter().filter(|w| w.repo.contains('/')).filter_map(|w| {
        let sessions = w.sessions.iter().map(|s| s.id.clone()).collect();
        w.pr.as_ref().map(|p| SharedWork { repo: w.repo.clone(), number: p.number, sessions })
    }).collect())
}

/// The worktree a session that worked on a PR shows in: of those that list it, the one on the PR,
/// else the first. None for one its publisher no longer lists.
fn listed_in<'a>(f: &'a TeamSessions, pr: &SharedWork, id: &str) -> Option<&'a SharedWorktree> {
    let on = |w: &SharedWorktree| w.repo == pr.repo && w.pr.as_ref().is_some_and(|p| p.number == pr.number);
    let mut lists = f.worktrees.iter().filter(|w| w.sessions.iter().any(|s| s.id == id));
    lists.clone().find(|w| on(w)).or_else(|| lists.next())
}

fn lane(f: &TeamSessions, w: &SharedWorktree) -> Lane {
    let tag = TeammateTag { name: f.name.clone(), person: f.person.clone(), room: f.room.clone(), owner: f.owner.clone(), offline: f.offline };
    let sessions: Vec<Session> = w.sessions.iter().map(|s| session(f, w, s)).collect();
    let last = sessions.iter().map(|s| s.last_activity).max().unwrap_or(0);
    // Their repo is GitHub's `owner/name`, which is all a window needs to say where it is: they
    // have no folder here, so nothing can be opened, run or cleaned up in it.
    let name = w.repo.rsplit('/').next().unwrap_or(&w.repo).to_string();
    Lane {
        repo_slug: w.repo.contains('/').then(|| w.repo.clone()),
        // ToldTeammate by its repo, as a main checkout is: its branch is said beside it.
        callsign: name.clone(),
        branch: w.branch.clone(),
        glyph: if sessions.iter().any(|s| s.status == Status::Working) { Status::Working } else { Status::Idle },
        pr: w.pr.as_ref().map(|p| Pr {
            number: p.number,
            title: String::new(),
            url: if w.repo.contains('/') { format!("https://github.com/{}/pull/{}", w.repo, p.number) } else { String::new() },
            state: p.state,
            checks: Checks { passed: p.passed, failed: p.failed, pending: p.pending, ..Checks::default() },
            merge: Merge::Unknown,
            updated_at: last,
            merged_at: None,
            closed_at: None,
            stale_approval: None,
        }),
        last_activity: last,
        sessions,
        teammate: Some(tag),
        // No folder of theirs is here: its id is its key alone.
        path: String::new(),
        ..Lane::new(&Key::of(&f.room, &f.owner, &w.id), &f.project, &name)
    }
}

/// A teammate's session as yours are listed: by its title and how it stands, which is about them,
/// never about you. So none of theirs waits on you: their agent at work is Working, one stopped
/// Stopped, and the rest idle, with what it waits on said in words where yours say what they did.
fn session(f: &TeamSessions, w: &SharedWorktree, s: &SharedSession) -> Session {
    let key = Key::of(&f.room, &f.owner, &s.id);
    let status = match s.status {
        Status::Working => Status::Working,
        Status::Stopped => Status::Stopped,
        _ => Status::Idle,
    };
    let said = match s.status {
        Status::Needs => Some(format!("Waiting on {}", f.name)),
        Status::Error => Some("Stopped on an error".to_string()),
        Status::Unread => Some(format!("Finished, for {} to look at", f.name)),
        _ => None,
    };
    Session {
        title: s.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "Shared session".to_string()),
        status,
        last_activity: s.at,
        last_prompt_at: s.at,
        status_since: Some(s.at),
        excerpt: if f.offline { Some(match said { Some(said) => format!("{said} · offline"), None => format!("{} is offline", f.name) }) } else { said },
        branch: w.branch.clone(),
        emblem: s.emblem.as_ref().and_then(emblem),
        helper: s.parent.as_ref().map(|p| Helper { parent: Some(Key::of(&f.room, &f.owner, p)), ..Helper::default() }),
        // The key isn't a harness's (`Session::key_for`), so nothing that acts on a session finds it.
        ..Session::shared(&key, &s.id)
    }
}

/// What of an emblem from another person's computer is one: an emoji, a picture by a name Codealong
/// keeps pictures under, and a few words for its tooltip.
fn emblem(e: &Emblem) -> Option<Emblem> {
    let emoji = e.emoji.as_deref().and_then(|e| crate::emblems::one_emoji(e).ok());
    let picture = e.picture.clone().filter(|p| crate::attachments::valid_image(p));
    (emoji.is_some() || picture.is_some()).then(|| Emblem { emoji, picture, name: crate::util::clip(&e.name, 60) })
}

/// A teammate's shared turns as a page of a conversation, their prompts and their agent's
/// replies, with the files it handed over between them; with `after`, a time, only what came after
/// it, for reading on, and what came at it, which takes its own place again: parts of one message have
/// one time, and can come in later than others. A turn's place is the one its publisher gives, by which its files are asked
/// for, and where it gives none, as it does only with files, its time.
pub fn page(p: SharedPage, after: Option<u64>) -> WirePage {
    let time = |at: i64| at.max(0) as u64;
    let turns = p.turns.iter().enumerate().map(|(n, t)| {
        let place = t.place.unwrap_or((time(t.at), n as u32));
        (t.at, place, t.place.is_some(), serde_json::json!({ "kind": if t.agent { "agent" } else { "you" }, "text": t.text, "id": t.id }))
    });
    // A call that's over: its files show in place of its line (ThreadRows.tsx `presentsFiles`).
    let files = p.files.iter().map(|f| (f.at, f.place, true, serde_json::json!({ "kind": "tool", "text": "Showed files", "output": "", "sent": f.sent })));
    let mut said: Vec<_> = turns.chain(files).filter(|(at, _, placed, _)| after.is_none_or(|a| time(*at) > a || *placed && time(*at) == a)).collect();
    if !p.files.is_empty() { said.sort_by_key(|(_, place, ..)| *place); }
    let newest = said.iter().map(|(at, ..)| time(*at)).max();
    let items = said.into_iter().filter_map(|(at, (cursor, n), _, mut item)| {
        for (name, value) in [("at", at.into()), ("cursor", cursor.into()), ("n", n.into())] { item[name] = value; }
        Some(WireItem { item: serde_json::from_value(item).ok()?, shell: false, cwd: None, file: None })
    }).collect();
    WirePage { items, before: if after.is_some() { None } else { p.before }, after: newest.unwrap_or(0).max(after.unwrap_or(0)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PrState;
    use codealong_peer::sharing::{SharedPull, SharedTurn};

    fn shared(id: &str, status: Status, at: i64) -> SharedSession {
        SharedSession { id: id.into(), title: Some(format!("Work {id}")), status, at, parent: None, conversation: true, emblem: None }
    }

    fn feed(owner: &str, person: &str, name: &str, sessions: Vec<SharedSession>) -> TeamSessions {
        TeamSessions {
            project: "Northwind".into(), room: "r1".into(), owner: owner.into(), person: person.into(), name: name.into(), offline: false,
            worktrees: vec![SharedWorktree { id: "w1".into(), repo: "northwind/shop".into(), branch: Some("billing".into()),
                pr: Some(SharedPull { number: 7, state: PrState::Open, passed: 3, failed: 1, pending: 0 }), sessions }],
            prs: None,
        }
    }

    #[test]
    fn a_key_names_the_room_the_publisher_and_the_session() {
        let k = Key::of("r1", "laptop", "s1");
        assert_eq!(k, "team:r1:laptop:s1");
        assert_eq!(Key::parse(&k), Some(Key { room: "r1".into(), owner: "laptop".into(), id: "s1".into() }));
        for other in ["claude:claude:abc", "@mini:claude:claude:abc", "team:r1:laptop", "team:r1::s1", "team:r1:a:b:c"] {
            assert_eq!(Key::parse(other), None, "{other}");
        }
    }

    #[test]
    fn an_agents_id_for_a_session_finds_it_for_a_window_and_no_other() {
        let feeds = [feed("laptop", "sam", "Sam", vec![shared("s1", Status::Working, 5), shared("s2", Status::Idle, 4)])];
        let told: Vec<String> = super::super::team::summaries(feeds.to_vec()).into_iter().map(|t| t.id).collect();
        assert_eq!(named(&feeds, &told[1]), Some(ToldTeammate { key: "team:r1:laptop:s2".into(), project: "Northwind".into(), name: "Sam".into(), title: Some("Work s2".into()) }));
        assert_eq!(named(&feeds, "teammate:0000000000000000"), None);
        assert_eq!(named(&feeds, "team:r1:laptop:s2"), None);
    }

    #[test]
    fn shared_worktrees_are_lanes_tagged_with_whose_they_are() {
        let got = lanes(&[feed("laptop", "sam", "Sam", vec![shared("s1", Status::Working, 5)])]);
        let l = &got.lanes[0];
        assert_eq!((l.id.as_str(), l.path.as_str(), l.project.as_str(), l.repo.as_str(), l.branch.as_deref()), ("team:r1:laptop:w1", "", "Northwind", "shop", Some("billing")));
        assert_eq!(l.teammate.as_ref().map(|t| (t.name.as_str(), t.person.as_str(), t.owner.as_str())), Some(("Sam", "sam", "laptop")));
        let pr = l.pr.as_ref().unwrap();
        assert_eq!((pr.number, pr.url.as_str(), pr.checks.failed), (7, "https://github.com/northwind/shop/pull/7", 1));
        assert_eq!((l.sessions[0].key.as_str(), l.sessions[0].title.as_str(), l.last_activity), ("team:r1:laptop:s1", "Work s1", 5));
        assert_eq!(got.people, vec![Teammate { person: "sam".into(), name: "Sam".into() }]);
    }

    #[test]
    fn none_of_a_teammates_sessions_waits_on_you() {
        let got = lanes(&[feed("m", "maya", "Maya", vec![
            shared("a", Status::Needs, 1), shared("b", Status::Unread, 2), shared("c", Status::Error, 3), shared("d", Status::Working, 4), shared("e", Status::Stopped, 5),
        ])]);
        let said: Vec<_> = got.lanes[0].sessions.iter().map(|s| (s.status, s.excerpt.clone())).collect();
        assert_eq!(said, vec![
            (Status::Idle, Some("Waiting on Maya".into())),
            (Status::Idle, Some("Finished, for Maya to look at".into())),
            (Status::Idle, Some("Stopped on an error".into())),
            (Status::Working, None),
            (Status::Stopped, None),
        ]);
    }

    #[test]
    fn a_helper_goes_under_its_session_and_an_offline_one_says_so() {
        let mut f = feed("m", "maya", "Maya", vec![shared("a", Status::Idle, 1), SharedSession { parent: Some("a".into()), ..shared("h", Status::Needs, 2) }]);
        f.offline = true;
        let got = lanes(&[f]);
        let s = &got.lanes[0].sessions;
        assert_eq!(s[1].helper.as_ref().and_then(|h| h.parent.as_deref()), Some("team:r1:m:a"));
        assert_eq!(s[0].excerpt.as_deref(), Some("Maya is offline"));
        assert_eq!(s[1].excerpt.as_deref(), Some("Waiting on Maya · offline"));
    }

    #[test]
    fn a_session_shows_the_emblem_its_owner_sees_and_nothing_that_isnt_one() {
        let emblem = |emoji: Option<&str>, picture: Option<&str>| Some(Emblem { emoji: emoji.map(String::from), picture: picture.map(String::from), name: "t rex".into() });
        let whole = emblem(Some("🦖"), Some("0123456789abcdef.png"));
        let given = [whole.clone(), emblem(Some("🦖"), Some("../config.toml")), emblem(Some("Not an emoji"), Some("0123456789abcdef.png")), emblem(Some("Not an emoji"), None), None];
        let got = lanes(&[feed("m", "maya", "Maya", given.iter().enumerate().map(|(n, e)| SharedSession { emblem: e.clone(), ..shared(&format!("s{n}"), Status::Idle, 1) }).collect())]);
        let shown: Vec<_> = got.lanes[0].sessions.iter().map(|s| s.emblem.clone()).collect();
        assert_eq!(shown, [whole, emblem(Some("🦖"), None), emblem(None, Some("0123456789abcdef.png")), None, None]);
    }

    #[test]
    fn a_pr_lists_the_sessions_a_teammate_says_worked_on_it_wherever_they_are_now() {
        let work = |repo: &str, number: u64, sessions: &[&str]| SharedWork { repo: repo.into(), number, sessions: sessions.iter().map(|s| s.to_string()).collect() };
        let mut f = feed("laptop", "sam", "Sam", vec![shared("on-it", Status::Working, 5), shared("looked-in", Status::Idle, 4)]);
        let main = SharedWorktree { id: "main".into(), branch: Some("main".into()), pr: None, sessions: vec![shared("opened", Status::Idle, 3), shared("on-it", Status::Working, 5)], ..f.worktrees[0].clone() };
        f.worktrees.insert(0, main);
        // One no longer shared is listed nowhere, and a PR only it worked on isn't either.
        f.prs = Some(vec![work("Northwind/Shop", 6, &["gone"]), work("northwind/shop", 7, &["opened", "on-it", "gone"])]);
        let at = |f: &TeamSessions| lanes(std::slice::from_ref(f)).prs.into_iter().map(|(pr, s)| (pr, s.into_iter().map(|s| (s.key, s.lane)).collect::<Vec<_>>())).collect::<Vec<_>>();
        let is = |id: &str, lane: &str| (format!("team:r1:laptop:{id}"), format!("team:r1:laptop:{lane}"));
        assert_eq!(at(&f), [("northwind/shop#7".to_string(), vec![is("opened", "main"), is("on-it", "w1")])], "in the worktree on the PR, where it's in two");
        // Another person's sessions are beside them.
        let both = lanes(&[f.clone(), feed("m", "maya", "Maya", vec![shared("a", Status::Idle, 1)])]);
        assert_eq!(both.prs["northwind/shop#7"].iter().map(|s| s.key.as_str()).collect::<Vec<_>>(), ["team:r1:laptop:opened", "team:r1:laptop:on-it", "team:r1:m:a"]);

        // One from a build that doesn't say goes by the PR its worktree is on, each session once.
        f.prs = None;
        f.worktrees.push(SharedWorktree { id: "w2".into(), ..f.worktrees[1].clone() });
        assert_eq!(at(&f), [("northwind/shop#7".to_string(), vec![is("on-it", "w1"), is("looked-in", "w1")])]);
        // And one that says none has none.
        f.prs = Some(vec![]);
        assert!(at(&f).is_empty());
    }

    #[test]
    fn a_person_on_two_computers_is_offered_once() {
        let got = lanes(&[feed("laptop", "sam", "Sam", vec![shared("a", Status::Idle, 1)]), feed("desk", "sam", "Sam", vec![]), feed("m", "maya", "Maya", vec![])]);
        assert_eq!(got.people.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Maya", "Sam"]);
        // A worktree with no shared session isn't listed.
        assert_eq!(got.lanes.len(), 1);
    }

    #[test]
    fn files_handed_over_come_between_the_turns_by_their_place() {
        use codealong_peer::{api::SentFiles, sharing::SharedFiles};
        let turn = |agent: bool, at: i64, cursor: u64| SharedTurn { id: format!("t{cursor}"), agent, text: "said".into(), at, place: Some((cursor, 0)) };
        let sent = SentFiles { files: vec!["hero.png".into()], caption: Some("The new page".into()) };
        let p = SharedPage { turns: vec![turn(false, 10, 100), turn(true, 30, 300)], before: None, files: vec![SharedFiles { at: 20, place: (200, 1), sent: sent.clone() }] };
        let all = page(p.clone(), None);
        assert_eq!(all.items.iter().map(|i| (i.item.kind.as_str(), i.item.cursor, i.item.n)).collect::<Vec<_>>(), [("you", 100, 0), ("tool", 200, 1), ("agent", 300, 0)]);
        assert_eq!((all.items[1].item.sent.as_ref(), all.items[1].item.output.as_deref(), all.after), (Some(&sent), Some(""), 30));
        // Reading on goes by time, whatever the places are: a call that waited comes once it's over,
        // though what came after it was read, and so does the rest of a message read in part.
        let cursors = |p: SharedPage, after: u64| page(p, Some(after)).items.iter().map(|i| i.item.cursor).collect::<Vec<_>>();
        assert_eq!((cursors(p.clone(), 11), cursors(p.clone(), 30)), (vec![200, 300], vec![300]));
        let waited = SharedPage { files: vec![SharedFiles { at: 40, ..p.files[0].clone() }], ..p };
        assert_eq!(cursors(waited, 31), [200]);
    }

    #[test]
    fn shared_turns_read_as_their_prompts_and_their_agents_replies() {
        let turn = |id: &str, agent: bool, at: i64| SharedTurn { id: id.into(), agent, text: format!("said {id}"), at, place: None };
        let p = SharedPage { turns: vec![turn("t1", false, 10), turn("t2", true, 20), turn("t3", false, 30)], before: Some(99), files: vec![] };
        let all = page(p.clone(), None);
        let kinds: Vec<_> = all.items.iter().map(|i| (i.item.kind.as_str(), i.item.text.as_str())).collect();
        assert_eq!(kinds, [("you", "said t1"), ("agent", "said t2"), ("you", "said t3")]);
        assert_eq!((all.before, all.after), (Some(99), 30));
        let newer = page(p, Some(20));
        assert_eq!(newer.items.iter().map(|i| i.item.text.as_str()).collect::<Vec<_>>(), ["said t3"]);
        assert_eq!((newer.before, newer.after), (None, 30));
    }
}
