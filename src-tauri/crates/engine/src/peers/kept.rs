//! The last page of each conversation on another Mac that a window here has shown, kept on this
//! one (`device-pages/<device>/`), so a session or a bot you've read still opens with what it said
//! while its Mac is away. Only what was shown is kept: nothing is fetched for it.
//!
//! - It's a window's alone. calls.rs hands it over when its Mac can't be asked, and only to one of
//!   Codealong's own windows: the `codealong` command, which an agent runs, still hears that the Mac
//!   isn't connected.
//! - Nothing a boundary group keeps from an agent here is written down. The Mac a conversation is on
//!   says with each page whether one asked from outside the group could have it
//!   (`actions::MAY_KEEP`); a page that doesn't say so isn't kept, one from a build before it said
//!   included, and what was kept of that conversation goes.
//! - It goes with what it's of: when its session or bot leaves what that Mac lists, and at once
//!   when the Mac is unlinked.
//!
//! Files are changed under `Inner::kept`, which is taken before the state's lock and never while
//! it's held: a page that comes in as its Mac is unlinked is either not written or removed after.

use super::*;
use codealong_peer::replication::digest;

const FOLDER: &str = "device-pages";
/// A session's page grows as you follow it. Past this many items it's cut back to the newest
/// `KEPT_ITEMS`, about what opening it afresh reads (actions/prompts.rs `page`).
const MOST_ITEMS: usize = 180;
const KEPT_ITEMS: usize = 60;

/// A conversation on another Mac, by the key or id that Mac knows it by.
#[derive(Clone, Copy, Debug)]
pub enum Talk<'a> {
    Session(&'a str),
    Bot(&'a str),
}

impl Talk<'_> {
    /// Its file's name: a digest, since a session's key can hold what a file's name can't.
    fn file(self) -> String {
        let (kind, id) = match self {
            Talk::Session(key) => ("session", key),
            Talk::Bot(id) => ("bot", id),
        };
        format!("{}.json", digest(format!("{kind} {id}").as_bytes()))
    }
}

impl Peers {
    /// Keeps the newest page a window here was just shown of `talk` on the device `short`, or
    /// forgets what was kept of it where the page doesn't say it may be.
    pub fn keep_page(&self, short: &str, talk: Talk, page: &Value) {
        let _files = self.0.kept_files();
        self.0.put_page(short, talk, page);
    }

    /// Adds what came after `after` of the session `own` to the page kept of it, when it goes on
    /// from there. A window can have two reads out at once, both asked from where its page ended
    /// then, so one that starts before the page's end and goes past it is taken too. One past a gap,
    /// or an older answer that ends before it, is left: the page is still what was said until then.
    pub fn grow_page(&self, short: &str, own: &str, after: u64, newer: &Value) {
        let talk = Talk::Session(own);
        let _files = self.0.kept_files();
        let Some(path) = self.0.page_path(short, talk) else { return };
        // Nothing kept, and nothing new to add while it may be: the usual answer to a window
        // that looks again.
        if !path.exists() || (may_keep(newer) && items(newer).is_empty()) {
            return;
        }
        let Some(mut page) = crate::store::read_or_default::<Option<Value>>(&path) else { return };
        let ends = page["after"].as_u64();
        if may_keep(newer) && (ends.is_none_or(|end| after > end) || newer["after"].as_u64() < ends) {
            return;
        }
        append(&mut page, newer);
        self.0.put_page(short, talk, &page);
    }

    /// The page kept of `talk` on the device `short`, while that device can't be asked for it and
    /// still lists it.
    pub fn kept_page(&self, short: &str, talk: Talk) -> Option<Value> {
        let _files = self.0.kept_files();
        {
            let st = self.0.lock();
            let key = linked_key(&st, short)?;
            if st.conns.get(&key).is_some_and(|c| !c.heard || c.linked_there) || !lists(&st, &key, talk) {
                return None;
            }
        }
        crate::store::read_or_default(&self.0.page_path(short, talk)?)
    }
}

impl Inner {
    fn kept_files(&self) -> MutexGuard<'_, ()> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn page_path(&self, short: &str, talk: Talk) -> Option<PathBuf> {
        // `Peers::for_tests` has no folder of its own to write in.
        (!self.dir.as_os_str().is_empty()).then(|| self.dir.join(FOLDER).join(short).join(talk.file()))
    }

    /// Writes `page` for `talk`, or removes what's there where it may not be kept.
    fn put_page(&self, short: &str, talk: Talk, page: &Value) {
        let Some(path) = self.page_path(short, talk) else { return };
        let listed = {
            let st = self.lock();
            linked_key(&st, short).is_some_and(|key| lists(&st, &key, talk))
        };
        // A page that can't be written is one that isn't there while its Mac is away, as before it
        // was read: nothing to tell anyone.
        if listed && may_keep(page) {
            let _ = crate::store::write_private(&path, page.to_string());
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }

    /// Removes the pages of devices that aren't linked any more, and of sessions and bots their
    /// device doesn't list any more. Not to be called with the state locked.
    pub(super) fn prune_pages(&self) {
        let _files = self.kept_files();
        let folder = self.dir.join(FOLDER);
        for device in entries(&folder) {
            let keeps = {
                let st = self.lock();
                linked_key(&st, &name_of_file(&device)).map(|key| files_of(&st, &key))
            };
            match keeps {
                None => {
                    let _ = std::fs::remove_dir_all(&device);
                }
                // It hasn't read its own sessions since it started: what it lists says nothing yet.
                Some(None) => {}
                Some(Some(keeps)) => {
                    for page in entries(&device).into_iter().filter(|p| !keeps.contains(&name_of_file(p))) {
                        let _ = std::fs::remove_file(page);
                    }
                }
            }
        }
    }
}

fn entries(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).collect()
}

fn name_of_file(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn linked_key(st: &State, short: &str) -> Option<String> {
    st.linked.iter().find(|l| short_of(&l.key) == short).map(|l| l.key.clone())
}

/// Whether the device `key`, as this one shows it, still has `talk`.
fn lists(st: &State, key: &str, talk: Talk) -> bool {
    let Some(c) = st.replicas.get(key) else { return false };
    match talk {
        Talk::Session(own) => c.display().lanes.iter().any(|l| l.sessions.iter().any(|s| s.key == own)),
        Talk::Bot(id) => c.replica.bots.iter().any(|b| b.id == id),
    }
}

/// The names of the files that may be kept of the device `key`; none while it's still reading its
/// sessions.
fn files_of(st: &State, key: &str) -> Option<HashSet<String>> {
    let c = st.replicas.get(key).filter(|c| !c.replica.device.loading)?;
    let sessions = c.display().lanes.iter().flat_map(|l| &l.sessions).map(|s| Talk::Session(&s.key).file());
    Some(sessions.chain(c.replica.bots.iter().map(|b| Talk::Bot(&b.id).file())).collect())
}

fn may_keep(page: &Value) -> bool {
    page.get(crate::actions::MAY_KEEP).and_then(Value::as_bool) == Some(true)
}

fn items(page: &Value) -> &[Value] {
    page["items"].as_array().map_or(&[], Vec::as_slice)
}

/// Adds `newer`'s items to `page` and takes on where it ends and whether it may be kept. What the
/// page has of the same places goes, as in the window (SessionThread.tsx `askNewer`): a harness
/// reads a prompt that has no reply yet, or a reply still being written, again with what follows.
/// The places of what an earlier session said are in that one's record, so those stay.
fn append(page: &mut Value, newer: &Value) {
    let again: HashSet<u64> = items(newer).iter().filter_map(|i| i["cursor"].as_u64()).collect();
    let stays = |i: &&Value| i["earlier"] == true || i["cursor"].as_u64().is_none_or(|c| !again.contains(&c));
    let mut all: Vec<Value> = items(page).iter().filter(stays).cloned().collect();
    all.extend(items(newer).iter().cloned());
    if all.len() > MOST_ITEMS {
        // Cut where a line of its own record starts, which is where a page back can end
        // (`PageOf::before`): not within a line's items, nor among those of a session it was
        // copied from, whose places are in that one's record.
        let cut = (all.len() - KEPT_ITEMS..all.len()).find(|&i| all[i]["earlier"] != true && all[i]["cursor"] != all[i - 1]["cursor"]);
        if let Some(cut) = cut {
            page["before"] = all[cut]["cursor"].clone();
            all.drain(..cut);
        }
    }
    page["items"] = Value::Array(all);
    page["after"] = newer["after"].clone();
    page[crate::actions::MAY_KEEP] = Value::Bool(may_keep(newer));
}

#[cfg(test)]
mod tests {
    use crate::peers::tests::{device, join, key_of, lane, link, session, until, Device};
    use super::*;
    use crate::model::Status;
    use serde_json::json;

    fn page(text: &str, after: u64) -> Value {
        json!({ "items": [{ "at": 1, "kind": "agent", "text": text, "cursor": after - 1, "n": 0 }], "before": 7, "after": after, "mayKeep": true })
    }

    fn texts(page: &Value) -> Vec<String> {
        items(page).iter().map(|i| i["text"].as_str().unwrap().to_string()).collect()
    }

    /// Two linked Macs, the Mini with two sessions, and its short id as the Book has it.
    fn linked_pair() -> (Device, Device, String) {
        let mini = device("Mini", vec![lane("/Users/sam/app", vec![session("claude:claude:s1", Status::Idle), session("claude:claude:s2", Status::Idle)])]);
        let book = device("Book", vec![]);
        join(&book, &mini);
        link(&book, &mini);
        let short = short_of(&key_of(&mini)).to_string();
        until("the Mini's sessions", || lists(&book.peers.0.lock(), &key_of(&mini), Talk::Session("claude:claude:s2")));
        (mini, book, short)
    }

    fn leaves(book: &Device, mini: &Device) {
        let key = key_of(mini);
        book.peers.0.lock().conns[&key].close.close("sleep");
        until("the Mini to be away", || !book.peers.0.lock().conns.contains_key(&key));
    }

    fn files(book: &Device, short: &str) -> usize {
        entries(&book.dir.join(FOLDER).join(short)).len()
    }

    #[test]
    fn a_page_read_here_is_there_while_its_mac_is_away_and_only_then() {
        let (mini, book, short) = linked_pair();
        let s1 = Talk::Session("claude:claude:s1");
        book.peers.keep_page(&short, s1, &page("The build is green", 10));
        assert_eq!(book.peers.kept_page(&short, s1), None, "its Mac is here to ask");
        leaves(&book, &mini);
        assert_eq!(texts(&book.peers.kept_page(&short, s1).unwrap()), ["The build is green"]);
        assert_eq!(book.peers.kept_page(&short, Talk::Session("claude:claude:s2")), None, "never read here");
        assert_eq!(book.peers.kept_page(&short, Talk::Bot("claude:claude:s1")), None, "a bot isn't the session of its name");
        assert_eq!(book.peers.kept_page("0000000000", s1), None);
        // A Mac that's connected and forgot this one can't be asked either.
        join(&book, &mini);
        until("the Mini to be back", || book.peers.0.lock().conns.get(&key_of(&mini)).is_some_and(|c| c.linked_there));
        book.peers.0.lock().conns.get_mut(&key_of(&mini)).unwrap().linked_there = false;
        assert!(book.peers.kept_page(&short, s1).is_some());
    }

    #[test]
    fn what_a_boundary_group_keeps_is_never_written_and_what_was_kept_of_it_goes() {
        let (mini, book, short) = linked_pair();
        let s1 = Talk::Session("claude:claude:s1");
        // The group's, and one from a Mac on a build that doesn't say.
        for said in [json!(false), Value::Null] {
            book.peers.keep_page(&short, s1, &page("Read before", 10));
            assert_eq!(files(&book, &short), 1);
            let mut held = page("The group's words", 10);
            held["mayKeep"] = said;
            book.peers.keep_page(&short, s1, &held);
            assert_eq!(files(&book, &short), 0);
        }
        // Its account joins a group while you follow it.
        book.peers.keep_page(&short, s1, &page("Read before", 10));
        book.peers.grow_page(&short, "claude:claude:s1", 10, &json!({ "items": [], "after": 10, "mayKeep": false }));
        assert_eq!(files(&book, &short), 0);
        leaves(&book, &mini);
        assert_eq!(book.peers.kept_page(&short, s1), None);
    }

    /// An agent is refused a session on a Mac that's away, as before pages were kept, and what one
    /// reads isn't kept.
    #[test]
    fn a_kept_page_is_for_the_windows_and_no_agent() {
        use crate::calls::{newest_there, Caller, Ctx};
        let (mini, book, short) = linked_pair();
        let s1 = Talk::Session("claude:claude:s1");
        let ctx = |caller: Caller| Ctx { engine: crate::engine::Handle::over(Board::default()), peers: book.peers.clone(), reviews: Default::default(), caller };
        let agent = || ctx(Caller::Agent("claude:claude:other".into()));
        let read = page("The build is green", 10);
        assert_eq!(newest_there(&agent(), &short, s1, Ok(read.clone())), Ok(read.clone()));
        assert_eq!(files(&book, &short), 0);
        assert_eq!(newest_there(&ctx(Caller::User), &short, s1, Ok(read.clone())), Ok(read));
        assert_eq!(files(&book, &short), 1);
        leaves(&book, &mini);
        let away = || Err("Mini isn't connected".to_string());
        assert_eq!(texts(&newest_there(&ctx(Caller::User), &short, s1, away()).unwrap()), ["The build is green"]);
        for caller in [Caller::Agent("claude:claude:other".into()), Caller::Unverified, Caller::Pid(std::process::id())] {
            assert_eq!(newest_there(&ctx(caller), &short, s1, away()), away());
        }
        assert_eq!(newest_there(&ctx(Caller::User), &short, Talk::Session("claude:claude:s2"), away()), away(), "never read here");
    }

    #[test]
    fn a_kept_page_grows_with_what_you_follow() {
        let (mini, book, short) = linked_pair();
        let (own, s1) = ("claude:claude:s1", Talk::Session("claude:claude:s1"));
        book.peers.grow_page(&short, own, 10, &page("Nothing to go on from", 12));
        assert_eq!(files(&book, &short), 0, "a page is kept once it's opened, not from its middle");
        book.peers.keep_page(&short, s1, &page("One", 10));
        book.peers.grow_page(&short, own, 10, &page("Two", 20));
        // Another window's answer, of what's there already, and one past a gap.
        book.peers.grow_page(&short, own, 10, &page("Two", 20));
        book.peers.grow_page(&short, own, 30, &page("Four", 40));
        leaves(&book, &mini);
        let kept = book.peers.kept_page(&short, s1).unwrap();
        assert_eq!((texts(&kept), &kept["before"], &kept["after"]), (vec!["One".to_string(), "Two".into()], &json!(7), &json!(20)));
    }

    /// What a read says again takes the place of what the page has of it: a prompt read again until
    /// it has a reply (Claude Code), a reply read again as it's written (OpenCode).
    #[test]
    fn what_is_read_again_is_kept_once_as_it_was_last_read() {
        let (mini, book, short) = linked_pair();
        let (own, s1) = ("claude:claude:s1", Talk::Session("claude:claude:s1"));
        let of = |said: &[(u64, &str)], after: u64| json!({ "items": said.iter().map(|(cursor, text)| json!({ "at": 1, "kind": "agent", "text": text, "cursor": cursor, "n": 0 })).collect::<Vec<_>>(), "before": null, "after": after, "mayKeep": true });
        let mut first = of(&[(3, "Before it was copied"), (9, "Fix the retry")], 10);
        first["items"][0]["earlier"] = json!(true);
        book.peers.keep_page(&short, s1, &first);
        book.peers.grow_page(&short, own, 10, &of(&[(9, "Fix the retry"), (10, "The lock")], 10));
        book.peers.grow_page(&short, own, 10, &of(&[(9, "Fix the retry"), (10, "The lock is taken")], 10));
        book.peers.grow_page(&short, own, 10, &of(&[(10, "The lock is taken twice."), (3, "Its own third line")], 20));
        leaves(&book, &mini);
        assert_eq!(texts(&book.peers.kept_page(&short, s1).unwrap()), ["Before it was copied", "Fix the retry", "The lock is taken twice.", "Its own third line"]);
    }

    /// Two reads out at once from the same place each land, as the window takes them, and the page
    /// goes on from the later.
    #[test]
    fn a_kept_page_goes_on_through_reads_that_overlap() {
        let (mini, book, short) = linked_pair();
        let (own, s1) = ("claude:claude:s1", Talk::Session("claude:claude:s1"));
        let of = |ends: &[u64]| json!({ "items": ends.iter().map(|e| page(&e.to_string(), *e)["items"][0].clone()).collect::<Vec<_>>(), "after": ends.last(), "mayKeep": true });
        book.peers.keep_page(&short, s1, &page("10", 10));
        book.peers.grow_page(&short, own, 10, &of(&[20]));
        book.peers.grow_page(&short, own, 10, &of(&[20, 30]));
        book.peers.grow_page(&short, own, 30, &of(&[40]));
        // An answer that took longer, with less, and one past a gap.
        book.peers.grow_page(&short, own, 10, &of(&[20, 30]));
        book.peers.grow_page(&short, own, 50, &of(&[60]));
        leaves(&book, &mini);
        let kept = book.peers.kept_page(&short, s1).unwrap();
        assert_eq!((texts(&kept), &kept["after"]), (["10", "20", "30", "40"].map(String::from).to_vec(), &json!(40)));
    }

    #[test]
    fn a_long_page_is_cut_where_a_page_back_can_end() {
        let item = |cursor: u64, n: u32, earlier: bool| json!({ "at": 1, "kind": "tool", "text": format!("{cursor}.{n}"), "cursor": cursor, "n": n, "earlier": earlier });
        // Three items a line, so the cut by count falls within one.
        let line = |cursor: u64| (0..3).map(move |n| item(cursor, n, false));
        let mut kept = json!({ "items": (0..59).flat_map(line).collect::<Vec<_>>(), "before": null, "after": 59, "mayKeep": true });
        append(&mut kept, &json!({ "items": [item(59, 0, false)], "after": 60, "mayKeep": true }));
        assert_eq!((items(&kept).len(), &kept["before"]), (178, &Value::Null), "not long yet");
        append(&mut kept, &json!({ "items": (60..63).flat_map(line).collect::<Vec<_>>(), "after": 63, "mayKeep": true }));
        let first = &items(&kept)[0];
        assert_eq!((&first["n"], &first["cursor"], &kept["after"]), (&json!(0), &kept["before"], &json!(63)));
        assert!((KEPT_ITEMS - 2..=KEPT_ITEMS).contains(&items(&kept).len()), "{}", items(&kept).len());

        // Of a copy, it's cut in its own record, whatever is nearer in the one it was made from.
        let old = (0..170).map(|c| item(c, 0, true));
        let mut copy = json!({ "items": old.collect::<Vec<_>>(), "before": 3, "after": 1, "mayKeep": true });
        append(&mut copy, &json!({ "items": (1..12).map(|c| item(c, 0, false)).collect::<Vec<_>>(), "after": 12, "mayKeep": true }));
        assert_eq!((items(&copy).len(), &copy["before"]), (11, &json!(1)));
    }

    #[test]
    fn a_page_goes_with_its_session_its_bot_and_its_mac() {
        let (mini, book, short) = linked_pair();
        let bot = |id: &str| crate::bots::Item { bot: crate::bots::Bot { id: id.into(), slug: id.into(), name: id.into(), ..Default::default() }, ..Default::default() };
        mini.board.lock().unwrap().bots = vec![bot("b-1"), bot("b-2")];
        mini.peers.publish(&mini.board.lock().unwrap());
        let key = key_of(&mini);
        until("the Mini's bots", || lists(&book.peers.0.lock(), &key, Talk::Bot("b-2")));
        let all = [Talk::Session("claude:claude:s1"), Talk::Session("claude:claude:s2"), Talk::Bot("b-1"), Talk::Bot("b-2")];
        for talk in all {
            book.peers.keep_page(&short, talk, &page("Said", 10));
        }
        book.peers.0.prune_pages();
        assert_eq!(files(&book, &short), 4, "all still listed");

        // One of each leaves its list. A Mac that's still reading its sessions takes nothing away.
        {
            let mut b = mini.board.lock().unwrap();
            b.lanes[0].sessions.remove(0);
            b.bots.remove(0);
            mini.peers.publish(&b);
        }
        until("them to leave", || !lists(&book.peers.0.lock(), &key, all[0]) && !lists(&book.peers.0.lock(), &key, all[2]));
        book.peers.0.lock().replicas.get_mut(&key).unwrap().replica.device.loading = true;
        book.peers.0.prune_pages();
        assert_eq!(files(&book, &short), 4);
        book.peers.0.lock().replicas.get_mut(&key).unwrap().replica.device.loading = false;
        book.peers.0.prune_pages();
        assert_eq!(files(&book, &short), 2);
        // What comes in late of one that left isn't kept.
        book.peers.keep_page(&short, all[0], &page("Late", 10));
        assert_eq!(files(&book, &short), 2);

        leaves(&book, &mini);
        assert!(book.peers.kept_page(&short, all[0]).is_none() && book.peers.kept_page(&short, all[1]).is_some());
        book.peers.unlink(&key).unwrap();
        assert!(!book.dir.join(FOLDER).join(&short).exists(), "unlinked, its pages go at once");
        book.peers.keep_page(&short, all[1], &page("Late", 10));
        assert!(!book.dir.join(FOLDER).join(&short).exists());
    }

    /// The other side unlinks: this one forgets it, and its pages, as it's told.
    #[test]
    fn a_mac_that_unlinks_this_one_takes_its_pages_with_it() {
        let (mini, book, short) = linked_pair();
        book.peers.keep_page(&short, Talk::Session("claude:claude:s1"), &page("Said", 10));
        mini.peers.unlink(&key_of(&book)).unwrap();
        until("its pages to go", || !book.dir.join(FOLDER).join(&short).exists());
    }
}
