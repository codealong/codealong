use serde_json::json;

use super::*;

const T0: i64 = 1_765_000_000_000;
const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;

fn dir(name: &str) -> PathBuf {
    store::test_dir(&format!("dash-{name}"))
}

fn made(dir: &Path, name: &str) -> String {
    apply_in(dir, Op::Create { name: name.into(), project: "Northwind".into(), keeper: None, pinned: false }, T0).unwrap().id
}

fn session(key: &str) -> Writer {
    Writer::Session { key: key.into(), title: format!("Session {key}"), bot: None }
}

fn note(text: &str) -> Body {
    Body { title: String::new(), width: Width::Auto, source: None, stale_after: None, content: Content::Note { text: text.into() } }
}

fn put(dir: &Path, id: &str, section: &str, body: Body, by: Writer, at: i64) -> Result<Applied> {
    apply_in(dir, Op::Put { id: id.into(), section: section.into(), body, by }, at)
}

fn content_of(dir: &Path, id: &str, section: &str) -> Content {
    get_in(dir, id).unwrap().section(section).unwrap().body.content.clone()
}

#[test]
fn a_dashboard_is_pinned_as_it_was_made_or_by_hand_without_seeming_written() {
    let d = dir("pin");
    let id = made(&d, "Security");
    assert!(!get_in(&d, &id).unwrap().pinned);
    let made_pinned = apply_in(&d, Op::Create { name: "Release".into(), project: "Northwind".into(), keeper: None, pinned: true }, T0).unwrap();
    assert!(made_pinned.dashboard.unwrap().pinned);
    let pin = |pinned: bool, at: i64| apply_in(&d, Op::Pin { id: id.clone(), pinned }, at).unwrap();
    assert!(pin(true, T0 + HOUR).dashboard.unwrap().pinned);
    let kept = get_in(&d, &id).unwrap();
    assert!(kept.pinned && kept.listed(T0).pinned);
    // Pinning it isn't writing it: it's as fresh as it was.
    assert_eq!(kept.updated_at, T0);
    assert!(!pin(false, T0 + 2 * HOUR).dashboard.unwrap().pinned);
    assert!(!std::fs::read_to_string(file_in(&d, &id)).unwrap().contains("pinned"));
    // The command's JSON says it either way.
    assert!(serde_json::to_string(&kept.listed(T0)).unwrap().contains("\"pinned\":true"));
}

#[test]
fn only_create_makes_a_dashboard_and_a_name_is_its_projects_alone() {
    let d = dir("create");
    let id = made(&d, "Security");
    let again = apply_in(&d, Op::Create { name: "security".into(), project: "Northwind".into(), keeper: None, pinned: false }, T0);
    assert!(again.unwrap_err().to_string().contains("has a dashboard called security already"));
    apply_in(&d, Op::Create { name: "Security".into(), project: "Atlas".into(), keeper: None, pinned: false }, T0).unwrap();
    // A write to a dashboard that isn't there is turned down, saying how to make one.
    let missing = put(&d, "d-nothere", "summary", note("hi"), Writer::You, T0).unwrap_err().to_string();
    assert!(missing.contains("There's no dashboard d-nothere") && missing.contains("codealong dashboard new"), "{missing}");
    assert_eq!(get_in(&d, &id).unwrap().name, "Security");
    assert_eq!(all_in(&d).len(), 2);
}

#[test]
fn a_write_over_another_writers_section_says_whose_it_replaced() {
    let d = dir("replaced");
    let id = made(&d, "Security");
    assert_eq!(put(&d, &id, "summary", note("one"), session("a"), T0).unwrap().replaced, None);
    // The same writer again replaces nothing of another's.
    assert_eq!(put(&d, &id, "summary", note("two"), session("a"), T0 + HOUR).unwrap().replaced, None);
    let r = put(&d, &id, "summary", note("three"), Writer::You, T0 + 2 * HOUR).unwrap();
    assert_eq!(r.replaced, Some(Written { by: session("a"), at: T0 + HOUR, rev: 2 }));
    let s = get_in(&d, &id).unwrap().sections[0].clone();
    assert_eq!(s.written, Written { by: Writer::You, at: T0 + 2 * HOUR, rev: 3 });
    assert_eq!(s.history.len(), 2);
    assert_eq!(s.body.title, "Summary");
}

#[test]
fn a_burst_of_writes_by_one_writer_is_one_version_and_versions_are_capped() {
    let d = dir("burst");
    let id = made(&d, "Security");
    put(&d, &id, "summary", note("v1"), session("a"), T0).unwrap();
    put(&d, &id, "summary", note("v1b"), session("a"), T0 + MIN).unwrap();
    assert!(get_in(&d, &id).unwrap().sections[0].history.is_empty(), "moments apart, the same writer's writes are one version");
    for n in 0..10 {
        put(&d, &id, "summary", note(&format!("v{n}")), session("a"), T0 + (n + 1) * HOUR).unwrap();
    }
    assert_eq!(get_in(&d, &id).unwrap().sections[0].history.len(), KEEP_VERSIONS);
}

#[test]
fn restoring_puts_an_earlier_version_back_and_keeps_the_one_it_replaced() {
    let d = dir("restore");
    let id = made(&d, "Security");
    put(&d, &id, "summary", note("by the script"), session("script"), T0).unwrap();
    put(&d, &id, "summary", note("by hand"), session("other"), T0 + HOUR).unwrap();
    apply_in(&d, Op::Restore { id: id.clone(), section: "summary".into(), version: None }, T0 + 2 * HOUR).unwrap();
    assert_eq!(content_of(&d, &id, "summary"), Content::Note { text: "by the script".into() });
    let s = get_in(&d, &id).unwrap().sections[0].clone();
    assert_eq!(s.written.by, session("script"), "it's the earlier writer's again");
    assert_eq!(s.history.last().map(|v| v.written.by.clone()), Some(session("other")));
    // Undo again goes back to what was undone.
    apply_in(&d, Op::Restore { id: id.clone(), section: "summary".into(), version: None }, T0 + 3 * HOUR).unwrap();
    assert_eq!(content_of(&d, &id, "summary"), Content::Note { text: "by hand".into() });
    // A version is named by its number: one rolled out of the history meanwhile is turned down
    // rather than another put back in its place.
    let gone = apply_in(&d, Op::Restore { id: id.clone(), section: "summary".into(), version: Some(99) }, T0).unwrap_err();
    assert!(gone.to_string().contains("keeps no version 99"), "{gone}");
    apply_in(&d, Op::Restore { id: id.clone(), section: "summary".into(), version: Some(1) }, T0 + 4 * HOUR).unwrap();
    assert_eq!(content_of(&d, &id, "summary"), Content::Note { text: "by the script".into() });
}

#[test]
fn headline_numbers_are_set_one_at_a_time_and_keep_their_history() {
    let d = dir("stats");
    let id = made(&d, "Security");
    let stat = |label: &str, value: &str| Stat { id: String::new(), label: label.into(), value: value.into(), tone: None, detail: None, link: None, trend: vec![], by: None };
    for (n, v) in ["7", "7", "9"].iter().enumerate() {
        apply_in(&d, Op::Stat { id: id.clone(), section: "headline".into(), title: None, stat: stat("Open vulnerabilities", v), by: session("bot") }, T0 + n as i64 * 7 * HOUR).unwrap();
    }
    apply_in(&d, Op::Stat { id: id.clone(), section: "headline".into(), title: None, stat: stat("Next deadline", "Dec 15"), by: session("bot") }, T0 + 22 * HOUR).unwrap();
    let s = get_in(&d, &id).unwrap().sections[0].clone();
    let Content::Stats { stats } = &s.body.content else { panic!("not stats: {:?}", s.body.content) };
    assert_eq!(stats.iter().map(|s| (s.id.as_str(), s.value.as_str())).collect::<Vec<_>>(), [("open-vulnerabilities", "9"), ("next-deadline", "Dec 15")]);
    assert_eq!(s.trends["open-vulnerabilities"].iter().map(|p| p.value).collect::<Vec<_>>(), [7.0, 7.0, 9.0], "the same value six hours on is a point of its own");
    assert!(!s.trends.contains_key("next-deadline"), "a value that isn't a number has no history");
    let note_there = put(&d, &id, "summary", note("x"), Writer::You, T0).map(|_| ());
    assert!(note_there.is_ok());
    let wrong = apply_in(&d, Op::Stat { id: id.clone(), section: "summary".into(), title: None, stat: stat("A", "1"), by: Writer::You }, T0).unwrap_err();
    assert!(wrong.to_string().contains("is a section of note"));
}

#[test]
fn a_feed_adds_entries_by_whoever_wrote_them_and_keeps_the_latest() {
    let d = dir("feed");
    let id = made(&d, "Security");
    for n in 0..(KEEP_ENTRIES + 3) {
        let entry = Entry { at: 0, text: format!("entry {n}"), tone: None, links: vec![], by: None };
        apply_in(&d, Op::Log { id: id.clone(), section: "recent".into(), title: Some("Recent work".into()), entry, by: session("bot") }, T0 + n as i64).unwrap();
    }
    let s = get_in(&d, &id).unwrap().sections[0].clone();
    let Content::Feed { entries } = &s.body.content else { panic!("not a feed") };
    assert_eq!(entries.len(), KEEP_ENTRIES);
    assert_eq!(entries.last().map(|e| (e.text.as_str(), e.at, e.by.clone())), Some(("entry 202", T0 + 202, Some(session("bot")))));
    assert_eq!(s.body.title, "Recent work");
}

#[test]
fn what_doesnt_fit_is_turned_down_saying_what_to_change() {
    let d = dir("check");
    let id = made(&d, "Security");
    let items = |links: Vec<&str>, due: Option<&str>| Body {
        title: "Vulnerabilities".into(),
        width: Width::Half,
        source: None,
        stale_after: None,
        content: Content::Items { items: vec![Item { id: String::new(), title: "Unsigned webhooks".into(), sub: None, detail: None, severity: Some(Severity::Critical), status: None, tone: None, due: due.map(String::from), since: None, group: None, tags: vec![], links: links.into_iter().map(String::from).collect(), flag: true, log: vec![] }], group_by: GroupBy::Severity },
    };
    let bad_link = put(&d, &id, "vulns", items(vec!["javascript:alert(1)"], None), Writer::You, T0).unwrap_err().to_string();
    assert!(bad_link.contains("A link is https://"), "{bad_link}");
    let bad_day = put(&d, &id, "vulns", items(vec![], Some("Dec 15")), Writer::You, T0).unwrap_err().to_string();
    assert!(bad_day.contains("YYYY-MM-DD"), "{bad_day}");
    assert!(put(&d, &id, "vulns", items(vec![], Some("2026-02-31")), Writer::You, T0).is_err(), "a day the calendar doesn't have");
    put(&d, &id, "vulns", items(vec![], Some("2028-02-29")), Writer::You, T0).expect("a leap day");
    let bad_id = put(&d, &id, "Vulns!", items(vec![], None), Writer::You, T0).unwrap_err().to_string();
    assert!(bad_id.contains("`vulns` would be"), "{bad_id}");
    let mut stale = note("x");
    stale.stale_after = Some("daily".into());
    assert!(put(&d, &id, "summary", stale, Writer::You, T0).unwrap_err().to_string().contains("staleAfter"));
    put(&d, &id, "vulns", items(vec!["https://github.com/advisories/GHSA-x", "pr:northwind/api#57", "session:claude:claude:abc", "todo:t1"], Some("2026-12-15")), Writer::You, T0).unwrap();
    let Content::Items { items, .. } = content_of(&d, &id, "vulns") else { panic!() };
    assert_eq!(items[0].id, "unsigned-webhooks", "an id left out is made from the title");
    assert!(get_in(&d, &id).unwrap().section("nothing").is_none());
    assert!(apply_in(&d, Op::Delete { id: "../boards".into() }, T0).unwrap_err().to_string().contains("isn't a dashboard's id"));
}

#[test]
fn the_list_counts_flagged_items_and_stale_sections_and_all_projects_lists_every_one() {
    let d = dir("list");
    let id = made(&d, "Security");
    apply_in(&d, Op::Create { name: "Release health".into(), project: "Atlas".into(), keeper: None, pinned: false }, T0).unwrap();
    let flagged = |flag| Item { id: String::new(), title: "A".into(), sub: None, detail: None, severity: None, status: None, tone: None, due: None, since: None, group: None, tags: vec![], links: vec![], flag, log: vec![] };
    let body = Body { title: String::new(), width: Width::Auto, source: None, stale_after: Some("26h".into()), content: Content::Items { items: vec![flagged(true), flagged(true), flagged(false)], group_by: GroupBy::None } };
    put(&d, &id, "vulns", body, Writer::You, T0).unwrap();
    let all = all_in(&d);
    let here = listed_in(&all, "Northwind", T0 + HOUR);
    assert_eq!(here.iter().map(|l| (l.name.as_str(), l.flagged, l.stale)).collect::<Vec<_>>(), [("Security", 2, 0)]);
    assert_eq!(listed_in(&all, "Northwind", T0 + 27 * HOUR)[0].stale, 1);
    assert_eq!(listed_in(&all, crate::route::ALL_PROJECTS, T0).len(), 2);
}

#[test]
fn sections_are_ordered_removed_and_a_dashboard_moved_and_deleted() {
    let d = dir("order");
    let id = made(&d, "Security");
    for s in ["a", "b", "c"] {
        put(&d, &id, s, note(s), Writer::You, T0).unwrap();
    }
    apply_in(&d, Op::Order { id: id.clone(), sections: vec!["c".into(), "a".into()] }, T0).unwrap();
    assert_eq!(get_in(&d, &id).unwrap().sections.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["c", "a", "b"]);
    apply_in(&d, Op::Remove { id: id.clone(), section: "a".into() }, T0).unwrap();
    assert!(apply_in(&d, Op::Remove { id: id.clone(), section: "a".into() }, T0).is_err());
    let moved = apply_in(&d, Op::Project { id: id.clone(), project: "Atlas".into() }, T0).unwrap();
    assert_eq!((moved.project.as_str(), moved.left.as_deref()), ("Atlas", Some("Northwind")));
    let gone = apply_in(&d, Op::Delete { id: id.clone() }, T0).unwrap();
    assert!(gone.dashboard.is_none());
    assert!(get_in(&d, &id).is_err());
}

#[test]
fn reads_what_agents_write_and_writes_what_the_windows_read() {
    // A stat's value as a number or as text; a feed entry's time in RFC 3339.
    let stat: Stat = serde_json::from_value(json!({ "label": "Open", "value": 7, "tone": "bad" })).unwrap();
    assert_eq!((stat.value.as_str(), stat.tone), ("7", Some(Tone::Bad)));
    let entry: Entry = serde_json::from_value(json!({ "text": "Rotated keys", "at": "2026-12-04T09:00:00Z" })).unwrap();
    assert_eq!(entry.at, crate::util::parse_rfc3339_ms("2026-12-04T09:00:00Z").unwrap());
    let body: Body = serde_json::from_value(json!({ "title": "Vulnerabilities", "staleAfter": "26h", "content": { "kind": "items", "groupBy": "severity", "items": [{ "title": "A", "severity": "critical", "status": "inProgress" }] } })).unwrap();
    assert!(matches!(body.content, Content::Items { group_by: GroupBy::Severity, .. }));
    let section = Section { id: "vulns".into(), body, written: Written { by: Writer::You, at: T0, rev: 1 }, history: vec![], trends: BTreeMap::new() };
    let v = serde_json::to_value(&section).unwrap();
    assert_eq!(v["content"]["kind"], "items");
    assert_eq!(v["written"]["by"], json!({ "kind": "you" }));
    assert_eq!(v["staleAfter"], "26h");
    assert_eq!(number_in("1,204"), Some(1204.0));
    assert_eq!(number_in("98%"), Some(98.0));
    assert_eq!(number_in("Dec 15"), None);
}

#[test]
fn a_headline_numbers_history_is_kept_only_while_a_version_holds_it() {
    let d = dir("trends");
    let id = made(&d, "Security");
    // A writer that names its number anew each time: only the ones a kept version holds keep
    // their history.
    for n in 0..20 {
        let stat = Stat { id: format!("run-{n}"), label: format!("Run {n}"), value: n.to_string(), tone: None, detail: None, link: None, trend: vec![], by: None };
        let body = Body { title: String::new(), width: Width::Auto, source: None, stale_after: None, content: Content::Stats { stats: vec![stat] } };
        put(&d, &id, "headline", body, session("bot"), T0 + n * HOUR).unwrap();
    }
    let s = get_in(&d, &id).unwrap().sections[0].clone();
    assert_eq!(s.trends.len(), KEEP_VERSIONS + 1, "{:?}", s.trends.keys().collect::<Vec<_>>());
    assert!(s.trends.contains_key("run-19") && !s.trends.contains_key("run-0"));
}

#[test]
fn a_file_that_doesnt_read_is_never_written_over_and_stops_names_being_given_out() {
    let d = dir("unread");
    made(&d, "Security");
    std::fs::write(d.join("d-broken.json"), "{ not json").unwrap();
    let scan = scan_in(&d);
    assert_eq!((scan.dashboards.len(), scan.unread.len()), (1, 1));
    let refused = apply_in(&d, Op::Create { name: "Release".into(), project: "Northwind".into(), keeper: None, pinned: false }, T0).unwrap_err().to_string();
    assert!(refused.contains("dashboards/d-broken.json doesn't read"), "{refused}");
    assert_eq!(std::fs::read_to_string(d.join("d-broken.json")).unwrap(), "{ not json");
    let notices = notices_of(&seen_in(scan_in(&d), Ok(keepers::Asks::default()), T0), &crate::bots::File::default(), T0);
    assert!(notices[0].text.contains("d-broken.json doesn't read"), "{:?}", notices);
}

#[test]
fn the_notice_names_each_section_written_less_often_than_it_says() {
    let d = dir("notices");
    let id = made(&d, "Security");
    let mut late = note("x");
    late.stale_after = Some("26h".into());
    put(&d, &id, "scan", late.clone(), Writer::Schedule { id: "s-1".into(), name: "Scan for secrets".into() }, T0).unwrap();
    put(&d, &id, "summary", note("y"), Writer::You, T0).unwrap();
    assert!(notices_of(&seen_in(scan_in(&d), Ok(keepers::Asks::default()), T0), &crate::bots::File::default(), T0 + HOUR).is_empty());
    let notices = notices_of(&seen_in(scan_in(&d), Ok(keepers::Asks::default()), T0), &crate::bots::File::default(), T0 + 27 * HOUR);
    assert_eq!(notices.len(), 1);
    assert!(notices[0].text.contains("Scan in Security (Northwind), last written by the schedule Scan for secrets yesterday"), "{}", notices[0].text);
}

#[test]
fn two_versions_written_in_the_same_millisecond_are_each_put_back_as_picked() {
    let d = dir("same-ms");
    let id = made(&d, "Security");
    put(&d, &id, "summary", note("one"), session("a"), T0).unwrap();
    put(&d, &id, "summary", note("two"), session("b"), T0).unwrap();
    put(&d, &id, "summary", note("three"), session("c"), T0).unwrap();
    let s = get_in(&d, &id).unwrap().sections[0].clone();
    assert_eq!(s.history.iter().map(|v| v.written.rev).collect::<Vec<_>>(), [1, 2]);
    apply_in(&d, Op::Restore { id: id.clone(), section: "summary".into(), version: Some(2) }, T0).unwrap();
    assert_eq!(content_of(&d, &id, "summary"), Content::Note { text: "two".into() });
}

#[test]
fn a_headline_number_with_a_label_no_slug_has_keeps_one_tile_and_its_history() {
    let d = dir("non-latin");
    let id = made(&d, "Security");
    for (n, v) in ["97", "98"].iter().enumerate() {
        let stat = Stat { id: String::new(), label: "稼働率".into(), value: v.to_string(), tone: None, detail: None, link: None, trend: vec![], by: None };
        apply_in(&d, Op::Stat { id: id.clone(), section: "headline".into(), title: None, stat, by: session("bot") }, T0 + n as i64 * HOUR).unwrap();
    }
    let s = get_in(&d, &id).unwrap().sections[0].clone();
    let Content::Stats { stats } = &s.body.content else { panic!() };
    assert_eq!(stats.len(), 1, "{stats:?}");
    assert_eq!(s.trends[&stats[0].id].iter().map(|p| p.value).collect::<Vec<_>>(), [97.0, 98.0]);
}

#[test]
fn a_file_whose_id_isnt_its_name_doesnt_read_so_a_change_to_it_cant_reach_the_other() {
    let d = dir("copied");
    let id = made(&d, "Security");
    std::fs::copy(file_in(&d, &id), d.join("d-copy.json")).unwrap();
    let scan = scan_in(&d);
    assert_eq!(scan.dashboards.len(), 1);
    assert!(scan.unread.iter().any(|(f, why)| f == "d-copy.json" && why.contains(&format!("its id is {id}"))), "{:?}", scan.unread);
    assert!(apply_in(&d, Op::Delete { id: "d-copy".into() }, T0).is_err());
    assert!(file_in(&d, &id).exists() && d.join("d-copy.json").exists());
}
