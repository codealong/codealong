use super::*;
use crate::dashboards::{apply_in, Body, Op, Width};
use crate::fixtures::scratch;
use iroh::SecretKey;

const T0: i64 = 1_800_000_000_000;

/// A computer on the Northwind team, which its person's own project may call something else.
struct Computer {
    key: SecretKey,
    state: State,
    dir: PathBuf,
    path: PathBuf,
    project: &'static str,
    _files: crate::fixtures::Scratch,
}

impl Computer {
    fn new(name: &str, project: &'static str) -> Self {
        let key = SecretKey::generate();
        let files = scratch(name);
        let mut state = State::default();
        state.local.me = peerproto::key_hex(&key.public());
        Self { key, state, dir: files.join("dashboards"), path: files.join("shared.json"), project, _files: files }
    }

    fn id(&self) -> String { self.state.local.me.clone() }
    fn room(&self) -> &Room { &self.state.local.rooms[self.project] }
    fn edit(&mut self) -> &mut Room { self.state.local.rooms.get_mut(self.project).unwrap() }

    fn make(&self, name: &str) -> String {
        apply_in(&self.dir, Op::Create { name: name.into(), project: self.project.into(), keeper: None, pinned: true }, T0).unwrap().id
    }

    fn put(&self, id: &str, section: &str, content: Content, by: Writer) {
        let body = Body { title: section.into(), width: Width::Auto, source: Some("/Users/me/notes".into()), stale_after: Some("1h".into()), content };
        apply_in(&self.dir, Op::Put { id: id.into(), section: section.into(), body, by }, T0).unwrap();
    }

    fn share(&mut self, cfg: &Config, id: &str) -> Result<()> {
        let (d, project) = (dash::find_in(&self.dir, id).unwrap().unwrap(), self.project);
        self.edit().share_dashboard(cfg, project, d)
    }

    /// What a tick does with what this computer shares.
    fn publish(&mut self, cfg: &Config) -> bool {
        let r = self.room();
        let (ours, gone) = read_ours(cfg, self.project, &r.publication, &r.dashboards, |id| dash::find_in(&self.dir, id));
        let read = vec![(r.id.clone(), ours, gone)];
        self.state.publish(read, &self.path).unwrap()
    }

    fn says(&self) -> TeamPresence { self.state.live[&self.room().id].presence(T0) }

    /// Hears what `other` says of itself now, as an exchange with it brings it.
    fn hear(&mut self, other: &Self, presence: TeamPresence, at: i64) {
        let room = self.room().id.clone();
        let activity = TeamActivity { member: other.id(), presence, feed: ProjectFeed::default() };
        self.state.live.entry(room).or_default().present.insert(other.id(), (at, activity));
    }

    /// What a tick asks teammates' computers for, `other` answering.
    fn ask(&mut self, other: &mut Self, now: i64) -> usize {
        let wants = self.state.wanted(now);
        let n = wants.len();
        for w in wants {
            assert_eq!(w.owner, other.id());
            let answer = other.state.dashboard_page(&self.id(), &w.room, &w.id).and_then(|text| read(&w, &text));
            self.state.got(w, answer, now, &self.path);
        }
        n
    }

    fn listed(&self) -> Vec<Listed> { self.state.copied(crate::route::ALL_PROJECTS, T0) }
}

fn on() -> Config {
    let mut cfg = Config::default();
    cfg.experimental.dashboards = true;
    cfg.boundaries.push(crate::config::BoundaryCfg { name: "protected".into(), accounts: vec!["kept".into()], ..Default::default() });
    cfg
}

/// Alex's computer, whose team it is, and Sam's, each on an offline team.
fn team() -> (Computer, Computer) {
    let (mut alex, mut sam) = (Computer::new("dash-alex", "Northwind"), Computer::new("dash-sam", "Client work"));
    let mut r = Room::create("Northwind", &alex.id(), "Alex").unwrap();
    r.history = Some(Default::default());
    r.members.push(ProjectMember { id: sam.id(), name: "Sam".into(), comment: false });
    r.issue(&alex.key).unwrap();
    let policy = r.history.as_ref().unwrap().policy.clone().unwrap();
    let mut theirs = Room::join("Client work", &sam.id(), "Sam", &format!("cap2.{}.{}.{}", alex.id(), r.id, peerproto::nonce())).unwrap();
    theirs.accept_policy(&sam.id(), policy).unwrap();
    alex.state.local.add("Northwind", r).unwrap();
    sam.state.local.add("Client work", theirs).unwrap();
    (alex, sam)
}

fn note(text: &str) -> Content { Content::Note { text: text.into() } }

fn session(account: &str) -> Writer { Writer::Session { key: format!("claude:{account}:1"), title: "Private title".into(), bot: None } }

fn items(json: serde_json::Value) -> Content { serde_json::from_value(serde_json::json!({ "kind": "items", "items": json })).unwrap() }

#[test]
fn a_teammate_reads_a_shared_dashboard_in_their_own_project_and_follows_its_changes() {
    let (cfg, (mut alex, mut sam)) = (on(), team());
    let (shared, private) = (alex.make("Security"), alex.make("Hiring"));
    alex.put(&shared, "open", items(serde_json::json!([{ "title": "Webhooks are unsigned", "flag": true, "links": ["session:claude:claude:1", "pr:northwind/api#57"] }])), session("claude"));
    alex.put(&private, "plan", note("Nobody else’s"), Writer::You);
    assert_eq!(alex.state.stands("Northwind", &shared), Some(InTeam::Yours));
    alex.share(&cfg, &shared).unwrap();
    alex.publish(&cfg);
    assert_eq!(alex.state.stands("Northwind", &shared), Some(InTeam::Shared { trouble: None }));
    assert_eq!(alex.state.stands("Elsewhere", &shared), None, "a project with no team");

    sam.hear(&alex, alex.says(), T0);
    assert_eq!(sam.ask(&mut alex, T0), 1);
    let [d] = &sam.listed()[..] else { panic!("one dashboard: {:?}", sam.listed()) };
    assert_eq!((d.name.as_str(), d.project.as_str(), d.flagged, d.pinned), ("Security · Alex", "Client work", 0, false));
    assert_eq!(d.team, Some(InTeam::Theirs { by: "Alex".into() }));
    assert!(is_copy(&d.id) && dash::check::id(&d.id).is_err(), "it names no file of this computer's");
    let whole = sam.state.copy(&d.id).unwrap();
    assert_eq!(whole.sections[0].written.by, Writer::Teammate { name: "Alex".into() });
    let json = serde_json::to_string(&whole).unwrap();
    assert!(json.contains("Webhooks are unsigned") && json.contains("pr:northwind/api#57"));
    for own in ["Private title", "claude:claude", "/Users/me", &shared, "Northwind", "Hiring"] { assert!(!json.contains(own), "{own} in {json}"); }

    // Nothing to ask for until it changes.
    assert_eq!(sam.ask(&mut alex, T0), 0);
    alex.put(&shared, "summary", note("Two are fixed."), Writer::You);
    alex.publish(&cfg);
    sam.hear(&alex, alex.says(), T0);
    assert_eq!(sam.ask(&mut alex, T0), 1);
    assert_eq!(sam.state.copy(&sam.listed()[0].id).unwrap().sections.len(), 2);
    // It's kept across a restart, and read while Alex's computer is away.
    sam.state.dashboards = Shares::load(&sam.path);
    sam.state.live.clear();
    assert!(!sam.state.let_go(T0, &sam.path));
    assert_eq!(sam.listed().len(), 1);
}

#[test]
fn one_no_longer_shared_goes_from_teammates_once_its_computer_says_so() {
    let (cfg, (mut alex, mut sam)) = (on(), team());
    let ids = [alex.make("Security"), alex.make("Release health"), alex.make("Costs")];
    for id in &ids { alex.share(&cfg, id).unwrap(); }
    alex.publish(&cfg);
    sam.hear(&alex, alex.says(), T0);
    while sam.ask(&mut alex, T0) > 0 {}
    assert_eq!(sam.listed().len(), 3);

    // One stopped is handed out no more, before the team is even told.
    let mut stopped = alex.room().clone();
    stopped.publication.options.activity = true;
    stopped.share_nothing();
    assert!(stopped.dashboards.is_empty() && !stopped.publication.options.activity, "Stop sharing is all of it");
    assert_eq!((alex.room().view(&alex.id(), &Live::default(), T0).dashboards, stopped.view(&alex.id(), &Live::default(), T0).dashboards), (3, 0));
    let room = alex.room().id.clone();
    let known = alex.room().publication.dashboard_id(&ids[0]);
    assert!(alex.state.dashboard_page(&sam.id(), &room, &known).is_ok());
    alex.edit().dashboards.remove(&ids[0]);
    assert!(alex.state.dashboard_page(&sam.id(), &room, &known).is_err());
    // One moved to another project isn't shared, there or once it's back; nor is one that's gone.
    apply_in(&alex.dir, Op::Project { id: ids[1].clone(), project: "Atlas".into() }, T0).unwrap();
    apply_in(&alex.dir, Op::Delete { id: ids[2].clone() }, T0).unwrap();
    assert!(alex.publish(&cfg));
    assert!(alex.room().dashboards.is_empty());
    apply_in(&alex.dir, Op::Project { id: ids[1].clone(), project: "Northwind".into() }, T0).unwrap();
    alex.publish(&cfg);
    assert_eq!(alex.says().dashboards, Some(vec![]));

    // A computer that doesn't say, as one just started or an older one, takes nothing back.
    sam.hear(&alex, TeamPresence::default(), T0);
    assert!(!sam.state.let_go(T0, &sam.path));
    sam.hear(&alex, alex.says(), T0);
    assert!(sam.state.let_go(T0, &sam.path));
    assert!(sam.listed().is_empty());
    assert!(Shares::load(&sam.path).copies.is_empty(), "nor is it kept on disk");
}

#[test]
fn only_a_teammate_is_given_one_and_leaving_the_team_ends_it() {
    let (cfg, (mut alex, mut sam)) = (on(), team());
    let id = alex.make("Security");
    alex.share(&cfg, &id).unwrap();
    alex.publish(&cfg);
    let room = alex.room().id.clone();
    let known = alex.room().publication.dashboard_id(&id);
    let stranger = peerproto::key_hex(&SecretKey::generate().public());
    assert!(alex.state.dashboard_page(&stranger, &room, &known).is_err());
    assert!(alex.state.dashboard_page(&sam.id(), &room, &id).is_err(), "nor by its own id");
    sam.hear(&alex, alex.says(), T0);
    sam.ask(&mut alex, T0);
    assert_eq!(sam.listed().len(), 1);
    sam.edit().revoked = true;
    assert!(sam.listed().is_empty() && sam.state.copy(&copy_id(&room, &alex.id(), &known)).is_none());
    assert!(sam.state.let_go(T0, &sam.path));
    let sam_id = sam.id();
    alex.edit().members.retain(|m| m.id != sam_id);
    assert!(alex.state.dashboard_page(&sam_id, &room, &known).is_err());
    // What's shared is the membership's: gone with it, and none of it in a team joined again.
    alex.state.local.rooms.remove("Northwind");
    alex.state.local.add("Northwind", Room::create("Northwind", &alex.id(), "Alex").unwrap()).unwrap();
    assert!(alex.room().dashboards.is_empty());
}

#[test]
fn what_stays_here_is_left_out_and_said_before_its_shared() {
    let (cfg, (mut alex, sam)) = (on(), team());
    let id = alex.make("Security");
    let stat = |label: &str, by: Writer| Op::Stat { id: id.clone(), section: "numbers".into(), title: None, stat: serde_json::from_value(serde_json::json!({ "label": label, "value": 7 })).unwrap(), by };
    let entry = |text: &str, by: Writer| Op::Log { id: id.clone(), section: "activity".into(), title: None, entry: serde_json::from_value(serde_json::json!({ "at": T0, "text": text })).unwrap(), by };
    alex.put(&id, "summary", note("For everyone"), session("claude"));
    alex.put(&id, "work", Content::Live { board: "Private board".into(), since: None }, Writer::You);
    alex.put(&id, "chart", Content::Custom { html: "<script>secret()</script>".into(), data: serde_json::json!({ "secret": 1 }) }, Writer::You);
    alex.put(&id, "findings", note("secret finding"), session("kept"));
    for op in [stat("secret number", session("kept")), stat("Open", session("claude")), entry("secret entry", session("kept")), entry("Rotated the keys", session("claude"))] { apply_in(&alex.dir, op, T0).unwrap(); }

    let d = dash::find_in(&alex.dir, &id).unwrap().unwrap();
    let s = sharing_in(&cfg, alex.room(), &alex.id(), &d);
    assert_eq!((s.project.as_str(), &s.room, &s.people[..], s.shared), ("Northwind", &alex.room().id, &["Sam".to_string()][..], false));
    assert_eq!(s.goes, ["summary", "Numbers", "Activity"]);
    let stay = |title: &str, why, some| Stays { title: title.into(), why, some };
    assert_eq!(s.stays, [stay("work", Why::Live, false), stay("chart", Why::Custom, false), stay("findings", Why::Boundary, false), stay("Numbers", Why::Boundary, true), stay("Activity", Why::Boundary, true)]);

    alex.share(&cfg, &id).unwrap();
    alex.publish(&cfg);
    let room = alex.room().id.clone();
    let known = alex.room().publication.dashboard_id(&id);
    let text = alex.state.dashboard_page(&sam.id(), &room, &known).unwrap();
    assert!(text.contains("For everyone") && text.contains("Rotated the keys") && text.contains(r#""label":"Open""#));
    assert!(!text.contains("secret") && !text.contains("Private board") && !text.contains("claude:"), "{text}");
}

#[test]
fn what_an_incognito_session_wrote_stays() {
    let mut cfg = on();
    let incognito = |key: &str| matches!(session("claude"), Writer::Session { key: of, .. } if of == key);
    assert_eq!(why_kept(&cfg, "Northwind", &session("claude"), incognito), Some(Why::Incognito));
    assert_eq!(why_kept(&cfg, "Northwind", &session("claude"), |_| false), None);
    assert_eq!(why_kept(&cfg, "Northwind", &session("kept"), |_| true), Some(Why::Boundary));
    assert_eq!(why_kept(&cfg, "Northwind", &Writer::You, |_| true), None);
    cfg.boundaries[0].share_teams = vec!["Northwind".into()];
    assert_eq!(why_kept(&cfg, "Northwind", &session("kept"), |_| true), Some(Why::Incognito));
}

#[test]
fn what_a_boundary_group_keeps_stays_however_long_others_go_on_writing_beside_it() {
    let (cfg, (alex, _)) = (on(), team());
    let id = alex.make("Security");
    let at = |n: i64| T0 + n * 3_600_000;
    let stat = |label: &str, value: i64, by: Writer, n| { apply_in(&alex.dir, Op::Stat { id: id.clone(), section: "numbers".into(), title: None, stat: serde_json::from_value(serde_json::json!({ "label": label, "value": value })).unwrap(), by }, at(n)).unwrap(); };
    let log = |text: &str, by: Writer, n| { apply_in(&alex.dir, Op::Log { id: id.clone(), section: "activity".into(), title: None, entry: serde_json::from_value(serde_json::json!({ "at": at(n), "text": text })).unwrap(), by }, at(n)).unwrap(); };
    let sent = || page(&cfg, dash::find_in(&alex.dir, &id).unwrap().unwrap(), &"a".repeat(32)).unwrap().1;
    // A feed written whole says nothing of whose each entry is, until another writer adds to it.
    alex.put(&id, "activity", serde_json::from_value(serde_json::json!({ "kind": "feed", "entries": [{ "at": T0, "text": "secret entry" }] })).unwrap(), session("kept"));
    stat("Secret number", 1, session("kept"), 0);
    assert_eq!(stays(&cfg, "Northwind", &dash::find_in(&alex.dir, &id).unwrap().unwrap().sections[0]), Some((Why::Boundary, false)));
    // Past every version either keeps, a different writer each time.
    for n in 1..=2 * dash::KEEP_VERSIONS as i64 {
        let by = if n % 2 == 0 { session("claude") } else { Writer::You };
        stat("Open", n, by.clone(), n);
        log(&format!("Entry {n}"), by, n);
        let text = sent();
        assert!(text.contains(&format!("Entry {n}")) && text.contains(r#""label":"Open""#), "{text}");
        assert!(!text.to_lowercase().contains("secret"), "after {n}: {text}");
    }
    let d = dash::find_in(&alex.dir, &id).unwrap().unwrap();
    assert!(d.sections.iter().all(|s| s.history.iter().all(|v| kept_inside(&cfg, "Northwind", &v.written.by).is_none())), "no version left says so");
    assert!(d.sections.iter().all(|s| stays(&cfg, "Northwind", s) == Some((Why::Boundary, true))));
    // The feed read and written whole again, by one outside, says no more of whose it is than it did.
    let mut feed = d.section("activity").unwrap().body.content.clone();
    if let Content::Feed { entries } = &mut feed { entries.iter_mut().for_each(|e| e.by = None); }
    alex.put(&id, "activity", feed, Writer::You);
    assert!(!sent().contains("secret entry"));
    // Numbers written whole are their writer's: what was kept is gone with them.
    alex.put(&id, "numbers", serde_json::from_value(serde_json::json!({ "kind": "stats", "stats": [{ "label": "Open", "value": 2 }] })).unwrap(), Writer::You);
    assert_eq!(stays(&cfg, "Northwind", dash::find_in(&alex.dir, &id).unwrap().unwrap().section("numbers").unwrap()), None);

    // Allowing Northwind in the boundary's share_teams lets its sections travel to Northwind's team
    // while still keeping them from any other project's team.
    let mut shared_cfg = cfg.clone();
    shared_cfg.boundaries[0].share_teams = vec!["Northwind".into()];
    let d = dash::find_in(&alex.dir, &id).unwrap().unwrap();
    assert_eq!(stays(&shared_cfg, "Northwind", d.section("activity").unwrap()), None);
    assert_eq!(stays(&shared_cfg, "Other", d.section("activity").unwrap()), Some((Why::Boundary, true)));
    let shared_text = page(&shared_cfg, d, &"a".repeat(32)).unwrap().1;
    assert!(shared_text.contains("secret entry"), "{shared_text}");
}

#[test]
fn numbers_and_entries_from_before_each_said_whose_it_is_go_by_the_versions_kept() {
    let cfg = on();
    let part = |content: serde_json::Value, account: &str, rev: u64| serde_json::json!({ "title": "Part", "content": content, "written": { "by": { "kind": "session", "key": format!("claude:{account}:1"), "title": "" }, "at": T0, "rev": rev } });
    let stats = |list: &[&str]| serde_json::json!({ "kind": "stats", "stats": list.iter().map(|l| serde_json::json!({ "id": l, "label": l, "value": 1 })).collect::<Vec<_>>() });
    let feed = |list: &[&str]| serde_json::json!({ "kind": "feed", "entries": list.iter().map(|l| serde_json::json!({ "at": T0, "text": l })).collect::<Vec<_>>() });
    for (one, both) in [(stats(&["theirs"]), stats(&["theirs", "ours"])), (feed(&["theirs"]), feed(&["theirs", "ours"]))] {
        let mut s = part(both, "claude", 2);
        s["id"] = "part".into();
        s["history"] = serde_json::json!([part(one, "kept", 1)]);
        let s: Section = serde_json::from_value(s).unwrap();
        assert_eq!(kept_parts(&cfg, "Northwind", &s), [Some(Why::Boundary), None]);
    }
}

#[test]
fn a_copy_is_what_its_computer_said_and_nothing_that_runs() {
    let mut d: Dashboard = serde_json::from_value(serde_json::json!({ "id": "a".repeat(32), "name": "Security", "project": "", "sections": [{
        "id": "chart", "title": "Chart", "content": { "kind": "custom", "html": "<script>x</script>", "data": null }, "written": { "by": { "kind": "you" }, "at": T0 }
    }] })).unwrap();
    let want = |text: &str| Want { room: "r".into(), owner: "o".into(), id: "a".repeat(32), hash: replication::digest(text.as_bytes()) };
    let text = serde_json::to_string(&d).unwrap();
    assert!(!serde_json::to_string(&read(&want(&text), &text).unwrap()).unwrap().contains("script"));
    assert!(read(&want("another"), &text).is_err());
    d.id = "b".repeat(32);
    let other = serde_json::to_string(&d).unwrap();
    assert!(read(&want(&other), &other).is_err());
}

#[test]
fn one_that_doesnt_come_is_asked_for_again_later_and_holds_up_no_other() {
    let (cfg, (mut alex, mut sam)) = (on(), team());
    for name in ["Security", "Costs"] { let id = alex.make(name); alex.share(&cfg, &id).unwrap(); }
    alex.publish(&cfg);
    sam.hear(&alex, alex.says(), T0);
    let first = sam.state.wanted(T0);
    assert_eq!(first.len(), 1);
    assert!(sam.state.wanted(T0).is_empty(), "one at a time of each computer");
    let failed = first[0].id.clone();
    sam.state.got(first.into_iter().next().unwrap(), Err(anyhow!("Away")), T0, &sam.path);
    assert_eq!(sam.ask(&mut alex, T0), 1);
    assert_eq!(sam.ask(&mut alex, T0 + 1_000), 0);
    sam.hear(&alex, alex.says(), T0 + 5_000);
    assert_eq!(sam.state.wanted(T0 + 5_000).iter().map(|w| w.id.clone()).collect::<Vec<_>>(), [failed]);
    assert!(sam.state.wanted(T0 + LEASE + 60_000).is_empty(), "nor of a computer that's away");
}

#[test]
fn your_own_other_computer_isnt_a_teammate() {
    use crate::sharing::account::Keys;
    let (cfg, (mut alex, mut sam)) = (on(), team());
    let id = alex.make("Security");
    alex.share(&cfg, &id).unwrap();
    alex.publish(&cfg);
    sam.hear(&alex, alex.says(), T0);
    sam.ask(&mut alex, T0);
    // Sam's turns out to be the same person's: the devices' own sync is how it has theirs.
    let (me, other, key) = (alex.id(), sam.id(), alex.key.clone());
    for computer in [&me, &other] {
        let claim = alex.room().claim(computer, &Keys::new([7; 32])).unwrap();
        alex.edit().witness(&key, computer, *claim).unwrap();
    }
    let people = alex.room().people.clone().unwrap();
    sam.edit().accept_people(people).unwrap();
    assert!(sam.state.let_go(T0, &sam.path));
    assert!(sam.state.wanted(T0).is_empty() && sam.listed().is_empty());
}

#[test]
fn one_that_cant_be_shared_as_it_is_says_why_and_the_team_keeps_the_last() {
    let (cfg, (mut alex, mut sam)) = (on(), team());
    let id = alex.make("Security");
    alex.put(&id, "summary", note("As it was"), Writer::You);
    alex.share(&cfg, &id).unwrap();
    alex.publish(&cfg);
    let before = alex.says();
    let long = serde_json::json!({ "title": "x", "detail": "y".repeat(9_000) });
    alex.put(&id, "list", items(serde_json::Value::Array(vec![long; 130])), Writer::You);
    assert!(alex.publish(&cfg), "the windows are told");
    let Some(InTeam::Shared { trouble: Some(why) }) = alex.state.stands("Northwind", &id) else { panic!() };
    assert!(why.contains("over 1 MB"), "{why}");
    assert_eq!(alex.says(), before);
    sam.hear(&alex, before, T0);
    sam.ask(&mut alex, T0);
    assert!(serde_json::to_string(&sam.state.copy(&sam.listed()[0].id)).unwrap().contains("As it was"));
    assert!(alex.share(&cfg, &id).unwrap_err().to_string().contains("over 1 MB"));
    // Nor is one of another project's, or any while dashboards are off.
    let mut d = dash::find_in(&alex.dir, &alex.make("Costs")).unwrap().unwrap();
    assert!(alex.edit().share_dashboard(&Config::default(), "Northwind", d.clone()).is_err());
    d.project = "All projects".into();
    assert!(alex.edit().share_dashboard(&cfg, "Northwind", d).is_err());
}

#[test]
fn in_a_hosted_team_the_host_says_who_shares_what_and_hands_out_none_of_it() {
    let (cfg, (mut alex, mut sam)) = (on(), team());
    for c in [&mut alex, &mut sam] { c.edit().history = None; }
    let id = sam.make("Security");
    sam.share(&cfg, &id).unwrap();
    sam.publish(&cfg);
    let room = alex.room().id.clone();
    let sync = ProjectRequest::Sync { room: room.clone(), people: None, claim: None, presence: sam.says(), feed: Some(Default::default()), known: String::new(), posts: vec![], after: 0, identity: None, accepts_identities: true };
    assert!(matches!(alex.state.handle(&sam.id(), sync, T0, &alex.path).unwrap(), ProjectReply::Synced { active: Some(all), .. } if all[0].presence.dashboards.as_ref().is_some_and(|d| d.len() == 1)));
    sam.hear(&alex, TeamPresence::default(), now_ms());
    assert_eq!(alex.ask(&mut sam, T0), 1);
    assert_eq!(alex.listed()[0].name, "Security · Sam");
    let known = sam.room().publication.dashboard_id(&id);
    assert!(alex.state.dashboard_page(&sam.id(), &room, &known).is_err());
}

#[test]
fn the_share_travels_in_a_change_and_an_older_computers_presence_says_nothing() {
    let change = serde_json::from_str::<TeamChange>(r#"{"kind":"dashboard","id":"d-1","shared":true}"#).unwrap();
    assert!(matches!(change, TeamChange::Dashboard { shared: true, .. }));
    let older = serde_json::from_str::<TeamPresence>(r#"{"looking":null,"typing":false}"#).unwrap();
    assert_eq!(older.dashboards, None);
    assert!(!serde_json::to_string(&older).unwrap().contains("dashboards"));
}
