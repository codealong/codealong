//! The files and folders a session names (sentfile.rs, presented.rs): what `codealong present`
//! keeps, and what another device lists, looks up and reads of them. Every one of those is found
//! again in the session's own record (`transcript::cited_at`) before the disk is looked at, so
//! nothing a device says of a path counts but which of the session's own it means; and one in a
//! folder macOS protects is read only when its user clicked to (`asked`), which is a window's or
//! a phone's to say, never the command's.
//!
//! A file from another Mac comes to a window here a part at a time (`pull`), kept as it comes, so
//! the window says how far along it is, and stops it by asking for no more.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::*;
use crate::sentfile;
use codealong_peer::api::{FileAt, FileEntry, FileKind, SessionFiles};

/// Keeps a note of the files and folders `codealong present` was given for a session.
pub const PRESENT: &str = "session-present";

/// `session-present`: full paths on this machine, and what the agent says of them.
#[derive(Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Present {
    pub files: Vec<String>,
    pub caption: Option<String>,
}

pub(super) fn present(_engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: Present = c.read()?;
    if p.files.is_empty() || p.files.iter().any(|f| !Path::new(f).is_absolute()) {
        return Err("Name each file by its full path.".into());
    }
    crate::presented::keep(c.session()?, crate::presented::Note { at: now_ms(), files: p.files, caption: p.caption }).map_err(words)?;
    Ok(Value::Null)
}

/// Whether the command asks for a file macOS protects: its question comes up on the machine the
/// file is on, for whoever is there, so it's a person's to bring up, with a click.
pub(super) fn unasked(params: &Value) -> Result<(), String> {
    match params.get("asked").and_then(Value::as_bool) {
        Some(true) => Err("A file in a folder macOS protects is shown by its user, in Codealong's windows.".into()),
        _ => Ok(()),
    }
}

pub(super) fn files_known(_: &Value) -> Option<(&'static str, &'static str)> {
    Some((codealong_peer::proto::SESSION_FILES, "to look through its sessions' files from here."))
}

pub(super) fn tree_known(_: &Value) -> Option<(&'static str, &'static str)> {
    Some((codealong_peer::proto::FOLDER_TREE, "to look inside a folder's own folders from here."))
}

/// A Mac from before each addition reads only `file`.
/// Retire with `proto::SENT_PICTURES` and `proto::HTML_ASSETS`, once no linked Mac is without
/// `proto::SESSION_FILES`.
pub(super) fn sent_file_kind(params: &Value) -> Option<(&'static str, &'static str)> {
    let says = |name: &str| params.get(name).and_then(Value::as_str).is_some_and(|p| !p.is_empty());
    if says("entry") || params.get("asked").and_then(Value::as_bool) == Some(true) {
        return files_known(params);
    }
    if says("asset") {
        return Some((codealong_peer::proto::HTML_ASSETS, "to load local files in HTML previews."));
    }
    says("path").then_some((codealong_peer::proto::SENT_PICTURES, "to show the pictures in its sessions' replies here."))
}

/// All a session presented.
pub(super) fn session_files(engine: &Handle, c: &Call) -> Result<Value, String> {
    let (board, archived) = engine.snapshot();
    let cfg = cfg()?;
    let may_read = |key: &str| boundary_may_read_in(&cfg, &board, &archived, c.from, key);
    let bundles = transcript::presented_with(&board, &archived, &cfg, c.session()?, is_restricted(c.from), may_read).map_err(words)?;
    to_value(SessionFiles { bundles })
}

/// The paths a session's items name, each item's record read once, for whoever asks (`from`).
struct Citations<'a> {
    board: Arc<crate::model::Board>,
    archived: Arc<crate::archived::ArchivedIndex>,
    cfg: Arc<config::Config>,
    from: &'a From,
    key: &'a str,
    read: BTreeMap<(u64, u32), Named>,
}

/// The paths an item names, and the folders one it writes without a full path is taken from.
type Named = Result<Arc<(Vec<sentfile::Cited>, Vec<PathBuf>)>, String>;

impl<'a> Citations<'a> {
    fn new(engine: &Handle, c: &'a Call<'a>) -> Result<Self, String> {
        let (board, archived) = engine.snapshot();
        Ok(Citations { board, archived, cfg: cfg()?, from: c.from, key: c.session()?, read: BTreeMap::new() })
    }

    fn of(&mut self, cursor: u64, n: u32) -> Named {
        if let Some(read) = self.read.get(&(cursor, n)) {
            return read.clone();
        }
        let may_read = |key: &str| boundary_may_read_in(&self.cfg, &self.board, &self.archived, self.from, key);
        let read = transcript::cited_at(&self.board, &self.archived, &self.cfg, self.key, (cursor, n), may_read).map(Arc::new).map_err(words);
        self.read.insert((cursor, n), read.clone());
        read
    }

    /// Where `at` leads, and the folder it may not leave, once its item is found to name it.
    fn find(&mut self, at: &FileAt, asked: bool) -> Result<(PathBuf, PathBuf), String> {
        let read = self.of(at.cursor, at.n)?;
        let (cited, roots) = &*read;
        let named = cited.iter().find(|c| c.written == at.path || c.path == at.path).ok_or(NOT_SENT)?;
        sentfile::within(Path::new(&named.path), at, roots, asked)
    }

    fn stat(&mut self, files: &[FileAt]) -> Result<Vec<Option<FileEntry>>, String> {
        if files.len() > api::FILE_STATS_MAX {
            return Err(format!("At most {} files are looked up at once.", api::FILE_STATS_MAX));
        }
        Ok(files.iter().map(|at| self.find(at, false).ok().map(|(path, _)| sentfile::look_up(&path)).filter(|e| e.kind != FileKind::Gone)).collect())
    }

    fn list(&mut self, at: &FileAt, asked: bool) -> Result<api::FolderList, String> {
        let (path, root) = self.find(at, asked)?;
        sentfile::list(&path, &root, asked)
    }

    fn tree(&mut self, at: &FileAt, asked: bool) -> Result<api::FolderTree, String> {
        let (path, root) = self.find(at, asked)?;
        sentfile::tree(&path, &root, asked)
    }

    fn part(&mut self, p: params::SentFile) -> Result<api::FilePart, String> {
        let path = match p.path.is_empty() {
            true => self.of(p.cursor, p.n)?.0.get(p.file as usize).ok_or(NOT_SENT)?.path.clone(),
            false => p.path,
        };
        let at = FileAt { cursor: p.cursor, n: p.n, path, entry: p.entry, asset: p.asset };
        let (path, _) = self.find(&at, p.asked)?;
        sentfile::part(&path, p.from, p.asked)
    }
}

const NOT_SENT: &str = "That session sent no such file.";

/// What each file is, for a window to make those that are there open on a click.
pub(super) fn file_stat(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::FileStat = c.read()?;
    to_value(Citations::new(engine, c)?.stat(&p.files)?)
}

/// What's in a folder.
pub(super) fn folder_list(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::FolderList = c.read()?;
    to_value(Citations::new(engine, c)?.list(&p.at, p.asked)?)
}

/// What's in a folder and all the folders in it, for a filter over it.
pub(super) fn folder_tree(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::FolderList = c.read()?;
    to_value(Citations::new(engine, c)?.tree(&p.at, p.asked)?)
}

/// A part of a file a session's agent handed you or names, for another device to show: which
/// file, its record says (`transcript::cited_at`). Only that file, one inside a folder it
/// names, or one a page it names does can be read. Asked by its place among them (`file`), or
/// by its path (`path`).
pub(super) fn sent_file(engine: &Handle, c: &Call) -> Result<Value, String> {
    to_value(Citations::new(engine, c)?.part(c.read()?)?)
}

// ---- A file from another Mac, kept here ----

/// How far a file from another Mac has come (`pull`): `path` is the whole of it here, once it has.
#[derive(Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Pulled {
    #[cfg_attr(feature = "ts-bindings", ts(type = "number"))]
    pub got: u64,
    #[cfg_attr(feature = "ts-bindings", ts(type = "number"))]
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub path: Option<String>,
}

/// Where files from other Macs are kept while they're looked at: a folder a file, a folder in it
/// for the version that came, and the file in that, `.part` after its name until it's whole.
fn fetched_dir() -> PathBuf {
    config::support_dir().join("fetched")
}
/// A file from another Mac nobody opened for this long is cleared.
const FETCHED_KEEP: Duration = Duration::from_secs(3 * 24 * 60 * 60);

/// What of a file is here.
struct Here {
    file: PathBuf,
    size: u64,
    changed: i64,
    got: u64,
}

/// Asks for the next part of a file another Mac's session names, and adds it to what came: each
/// ask brings `api::FILE_PART_BYTES` at most, so a window shows how it goes and stops by not asking
/// again. A file that's whole here is asked about once, for whether it has changed there since.
pub fn pull(engine: &Handle, peers: &Peers, key: &str, at: &FileAt, asked: bool) -> Result<Pulled, String> {
    static CLEARED: std::sync::Once = std::sync::Once::new();
    let dir = fetched_dir();
    CLEARED.call_once(|| clear_fetched(&dir, FETCHED_KEEP));
    pull_to(&dir, engine, peers, key, at, asked)
}

/// `pull`, into `dir`.
pub(crate) fn pull_to(dir: &Path, engine: &Handle, peers: &Peers, key: &str, at: &FileAt, asked: bool) -> Result<Pulled, String> {
    let Some((device, _)) = peerfeed::split_remote(key) else {
        return Err("That session's files are on this machine already.".into());
    };
    // Two windows showing one file add to it in turn; a device sends one part at a time anyway.
    let turn = one_at_a_time(device);
    let _one = turn.lock().unwrap_or_else(|e| e.into_inner());
    let slot = dir.join(slot_of(key, at));
    pull_in(&slot, &name_of(at), |from| {
        let part = params::SentFile { cursor: at.cursor, n: at.n, file: u32::MAX, from, path: at.path.clone(), entry: at.entry.clone(), asset: at.asset.clone(), asked, ..Default::default() };
        typed(run(engine, peers, api::SENT_FILE, key, part)?)
    })
}

fn slot_of(key: &str, at: &FileAt) -> String {
    use sha2::{Digest, Sha256};
    let named = json!([key, at]).to_string();
    data_encoding::HEXLOWER.encode(&Sha256::digest(named.as_bytes())[..12])
}

/// What the file is called here: its own name, where that's a plain one. When both `entry` and
/// `asset` are set, `within` resolves a folder's `entry` page first and then its `asset`, while a
/// document's `asset` folder comes first and then its `entry`.
fn name_of(at: &FileAt) -> String {
    let chosen = match (at.entry.is_empty(), at.asset.is_empty()) {
        (false, false) => {
            let page = !at.path.ends_with('/') && is_document(Path::new(&at.path));
            if page { &at.entry } else { &at.asset }
        }
        (false, true) => &at.entry,
        (true, false) => &at.asset,
        (true, true) => &at.path,
    };
    let last = chosen.trim_end_matches('/');
    let name = last.rsplit(['/', '\\']).next().unwrap_or_default();
    if crate::util::is_file_name(name) { name.to_string() } else { "file".into() }
}

fn is_document(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "md" | "markdown" | "html" | "htm"))
}

fn pull_in(slot: &Path, name: &str, mut ask: impl FnMut(u64) -> Result<api::FilePart, String>) -> Result<Pulled, String> {
    let cant = |e: std::io::Error| format!("Couldn't keep {name} here: {e}.");
    let mut here = here_in(slot, name);
    let mut part = ask(here.as_ref().map_or(0, |h| h.got))?;
    // Changed there since, or cut short here: it comes again from its start, in a folder of its own.
    let stale = here.as_ref().is_some_and(|h| (h.size, h.changed) != (part.size, part.changed) || h.got > part.size);
    if stale {
        here = None;
        part = ask(0)?;
    }
    let version = slot.join(format!("{}-{}", part.size, part.changed));
    let whole = version.join(name);
    if let Some(h) = here.as_ref().filter(|h| h.got == h.size && h.file == whole) {
        return Ok(Pulled { got: h.size, size: h.size, path: Some(whole.to_string_lossy().into_owned()) });
    }
    let bytes = data_encoding::BASE64.decode(part.data.as_bytes()).map_err(|_| format!("{name} didn't arrive whole."))?;
    let got = here.as_ref().map_or(0, |h| h.got) + bytes.len() as u64;
    if bytes.is_empty() && got < part.size {
        return Err(format!("{name} didn't arrive whole."));
    }
    std::fs::create_dir_all(&version).map_err(cant)?;
    let coming = version.join(format!("{name}.part"));
    let mut file = std::fs::OpenOptions::new().create(true).write(true).append(here.is_some()).truncate(here.is_none()).open(&coming).map_err(cant)?;
    std::io::Write::write_all(&mut file, &bytes).map_err(cant)?;
    drop(file);
    if got < part.size {
        return Ok(Pulled { got, size: part.size, path: None });
    }
    std::fs::rename(&coming, &whole).map_err(cant)?;
    Ok(Pulled { got, size: part.size, path: Some(whole.to_string_lossy().into_owned()) })
}

/// The version of a file that last came, or was coming.
fn here_in(slot: &Path, name: &str) -> Option<Here> {
    let versions = std::fs::read_dir(slot).ok()?.flatten();
    let latest = versions.filter_map(|v| {
        let (size, changed) = v.file_name().to_str()?.split_once('-').and_then(|(s, c)| Some((s.parse::<u64>().ok()?, c.parse::<i64>().ok()?)))?;
        let file = v.path().join(name);
        if let Ok(whole) = std::fs::metadata(&file) {
            return Some((whole.modified().ok()?, Here { got: whole.len(), file, size, changed })).filter(|(_, h)| h.got == h.size);
        }
        let part = std::fs::metadata(v.path().join(format!("{name}.part"))).ok()?;
        Some((part.modified().ok()?, Here { got: part.len(), file, size, changed }))
    });
    // Two written in one tick of the disk's clock (4 ms on Linux) go by which is the later version.
    latest.max_by_key(|(at, h)| (*at, h.changed)).map(|(_, h)| h)
}

/// Clears the files nobody opened within `keep`: a folder's time is its last version's.
fn clear_fetched(dir: &Path, keep: Duration) {
    let old = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > keep);
    for slot in std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|s| old(&s.path())) {
        // One that won't go is tried again when the server next starts.
        let _ = std::fs::remove_dir_all(slot.path());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codealong_peer::proto;

    fn part(bytes: &[u8], from: u64, most: usize, changed: i64) -> api::FilePart {
        let from = (from as usize).min(bytes.len());
        api::FilePart { data: data_encoding::BASE64.encode(&bytes[from..(from + most).min(bytes.len())]), size: bytes.len() as u64, changed }
    }

    #[test]
    fn a_file_comes_a_part_at_a_time_and_is_kept_whole() {
        let slot = crate::fixtures::scratch("pulled");
        let film: Vec<u8> = (0..25).collect();
        let next = |changed: i64| pull_in(&slot, "tour.mp4", |from| Ok(part(&film, from, 10, changed)));
        assert_eq!(next(5).unwrap(), Pulled { got: 10, size: 25, path: None });
        // Stopped there, and gone on with later: it picks up where it was.
        assert_eq!(next(5).unwrap().got, 20);
        let whole = next(5).unwrap();
        let path = whole.path.clone().unwrap();
        assert_eq!((whole.got, std::fs::read(&path).unwrap()), (25, film.clone()));
        assert!(path.ends_with("tour.mp4"));
        // Asked for again, it's only asked whether it changed.
        let mut asks = Vec::new();
        let again = pull_in(&slot, "tour.mp4", |from| {
            asks.push(from);
            Ok(part(&film, from, 10, 5))
        });
        assert_eq!((again.unwrap(), asks), (whole, vec![25]));
        // Changed there since: from its start, beside the one a window may still be showing.
        assert_eq!(next(6).unwrap(), Pulled { got: 10, size: 25, path: None });
        assert!(Path::new(&path).is_file());
        assert_eq!((next(6).unwrap().got, next(6).unwrap().got), (20, 25));
        // An empty file is whole as it is, and one that stops short says so.
        let none = crate::fixtures::scratch("pulled-none");
        assert!(pull_in(&none, "empty.txt", |from| Ok(part(b"", from, 10, 1))).unwrap().path.is_some());
        let short = pull_in(&none, "short.txt", |_| Ok(api::FilePart { data: String::new(), size: 9, changed: 1 }));
        assert_eq!(short, Err("short.txt didn't arrive whole.".into()));
    }

    #[test]
    fn versions_written_at_one_time_go_by_which_changed_later() {
        let slot = crate::fixtures::scratch("pulled-together");
        let at = std::time::SystemTime::now();
        for changed in [6, 5] {
            let version = slot.join(format!("25-{changed}"));
            std::fs::create_dir_all(&version).unwrap();
            let part = std::fs::File::create(version.join("tour.mp4.part")).unwrap();
            part.set_modified(at).unwrap();
        }
        assert_eq!(here_in(&slot, "tour.mp4").unwrap().changed, 6);
    }

    #[test]
    fn a_file_from_elsewhere_keeps_a_plain_name() {
        let name = |path: &str, entry: &str, asset: &str| name_of(&FileAt { path: path.into(), entry: entry.into(), asset: asset.into(), ..Default::default() });
        assert_eq!(name("/w/renders/", "", ""), "renders");
        assert_eq!(name("/w/renders/", "light/hero.png", ""), "hero.png");
        assert_eq!(name("/w/plan.md", "", "img/a.png"), "a.png");
        // Folder -> page -> asset: `asset` is the leaf (so stylesheets keep `.css`, not `.html`).
        assert_eq!(name("/w/renders", "index.html", "css/styles.css"), "styles.css");
        assert_eq!(name("/w/renders/", "docs/README.md", "img/shot.png"), "shot.png");
        assert_eq!(name("/w/notes.md/", "index.html", "styles.css"), "styles.css");
        // Document -> folder -> entry: `entry` is the leaf.
        assert_eq!(name("/w/README.md", "01-entry.png", "renders/eye-level/"), "01-entry.png");
        assert_eq!(name("/w/plan.markdown", "sub/a.json", "data"), "a.json");
        assert_eq!((name("/w/..", "", ""), name("", "", "")), ("file".into(), "file".into()));
    }

    #[test]
    fn a_mac_from_before_isnt_asked_for_what_it_cant_read() {
        let word = |v: Value| sent_file_kind(&v).map(|(word, _)| word);
        assert_eq!(word(json!({ "file": 0 })), None);
        assert_eq!(word(json!({ "path": "/a.png" })), Some(proto::SENT_PICTURES));
        assert_eq!(word(json!({ "path": "/a/", "entry": "b.png" })), Some(proto::SESSION_FILES));
        assert_eq!(word(json!({ "path": "/a.png", "asked": true })), Some(proto::SESSION_FILES));
        for name in [api::SESSION_FILES, api::SESSION_FILE_STAT, api::SESSION_FOLDER_LIST] {
            assert_eq!((find(name).unwrap().knows)(&json!({})).map(|(word, _)| word), Some(proto::SESSION_FILES), "{name}");
            assert!(READS_TEXT.contains(&name), "{name} hands over what a session said");
            assert_eq!(api::reach(name), Some(Reach::Read));
        }
        assert!(proto::KNOWS.contains(&proto::SESSION_FILES));
        assert_eq!((find(api::SESSION_FOLDER_TREE).unwrap().knows)(&json!({})).map(|(word, _)| word), Some(proto::FOLDER_TREE), "a Mac that lists folders may be from before this");
        assert!(READS_TEXT.contains(&api::SESSION_FOLDER_TREE) && proto::KNOWS.contains(&proto::FOLDER_TREE));
        assert_eq!(api::reach(api::SESSION_FOLDER_TREE), Some(Reach::Read));
    }

    #[test]
    fn only_a_person_has_a_protected_file_read() {
        for name in [api::SENT_FILE, api::SESSION_FOLDER_LIST, api::SESSION_FOLDER_TREE] {
            for from in [From::Command(None), From::Command(Some("claude:claude:agent".into()))] {
                assert!(asked(&from, name, &json!({ "asked": true })).is_err(), "{name} {from:?}");
                assert!(asked(&from, name, &json!({})).is_ok());
            }
            assert!(asked(&From::Here, name, &json!({ "asked": true })).is_ok());
        }
    }

    /// A session of Aside's, whose record is a plain file, with one reply saying `text`: its
    /// board, its settings and its key.
    fn aside_session(home: &Path, work: &Path, text: &str) -> (crate::model::Board, config::Config, String) {
        use crate::model::{Board, Harness, Lane, Session};
        let id = "aside-named-1";
        let dir = home.join("sessions").join(format!("2026-12-12_{id}"));
        std::fs::create_dir_all(&dir).unwrap();
        let said = json!({ "timestamp": 1_797_112_000_000i64, "role": "assistant", "content": [{ "type": "text", "text": text }] });
        std::fs::write(dir.join("messages.jsonl"), format!("{said}\n")).unwrap();
        let session = Session { cwd: work.to_string_lossy().into_owned(), ..Session::new(Harness::Aside, "northwind", id) };
        let key = session.key.clone();
        let lane = Lane { sessions: vec![session], ..Lane::new(&work.to_string_lossy(), "Northwind", "app") };
        let account = format!("[[accounts]]\nname = \"northwind\"\nharness = \"aside\"\nhome = {:?}\n", home.to_string_lossy());
        (Board { lanes: vec![lane], ..Board::default() }, toml::from_str(&account).unwrap(), key)
    }

    #[test]
    fn a_device_can_pull_an_image_named_by_a_gallery_in_the_same_project() {
        let dir = crate::fixtures::scratch("gallery-remote");
        let work = dir.join("app");
        std::fs::create_dir_all(work.join("pages")).unwrap();
        std::fs::create_dir_all(work.join("views")).unwrap();
        std::fs::write(work.join("pages/index.html"), r#"<img loading="lazy" src="../views/day.webp">"#).unwrap();
        std::fs::write(work.join("views/day.webp"), b"day").unwrap();
        std::fs::write(work.join("views/night.webp"), b"night").unwrap();
        let (board, cfg, key) = aside_session(&dir.join("aside"), &work, "See `pages/index.html`.");
        let page = transcript::page_with(&board, &Default::default(), &cfg, &key, None, 20, |_| Ok(())).unwrap();
        let item = &page.items[0];
        let mut files = Citations { board: Arc::new(board), archived: Default::default(), cfg: Arc::new(cfg), from: &From::Device, key: &key, read: BTreeMap::new() };
        let mut pull = |asset: &str| files.part(params::SentFile {
            cursor: item.cursor, n: item.n, file: u32::MAX, path: "pages/index.html".into(), asset: asset.into(), ..Default::default()
        });
        let part = pull("../views/day.webp").unwrap();
        assert_eq!(data_encoding::BASE64.decode(part.data.as_bytes()).unwrap(), b"day");
        assert!(pull("../views/night.webp").is_err());
    }

    #[test]
    fn a_device_reads_only_what_a_sessions_record_names() {
        let dir = crate::fixtures::scratch("named-files");
        let root = dunce::canonicalize(&dir).unwrap();
        let work = root.join("app");
        std::fs::create_dir_all(work.join("renders/light")).unwrap();
        for (name, text) in [("README.md", "![Hero](renders/light/hero.png)"), ("renders/light/hero.png", "hero"), ("renders/cameras.json", "{}"), ("private.txt", "no")] {
            std::fs::write(work.join(name), text).unwrap();
        }
        let (board, cfg, key) = aside_session(&root.join("aside"), &work, "See `README.md`, and all of `renders/`.");
        let page = transcript::page_with(&board, &Default::default(), &cfg, &key, None, 20, |_| Ok(())).unwrap();
        let (cursor, n) = (page.items[0].cursor, page.items[0].n);
        let at = |path: &str, entry: &str, asset: &str| FileAt { cursor, n, path: path.into(), entry: entry.into(), asset: asset.into() };
        let named = |cfg: &config::Config| Citations { board: Arc::new(board.clone()), archived: Default::default(), cfg: Arc::new(cfg.clone()), from: &From::Device, key: &key, read: BTreeMap::new() };
        let mut files = named(&cfg);
        let found = files.stat(&[at("README.md", "", ""), at("renders/", "", ""), at("private.txt", "", ""), at("renders/", "light/hero.png", ""), at("README.md", "", "renders/light/hero.png"), at("README.md", "", "private.txt")]).unwrap();
        assert_eq!(found.iter().map(|f| f.as_ref().map(|f| f.name.as_str())).collect::<Vec<_>>(), [Some("README.md"), Some("renders"), None, Some("hero.png"), Some("hero.png"), None]);
        assert!(found[1].as_ref().unwrap().holds.is_none(), "looked up, not into");

        let mut read = |at: FileAt, asked: bool| {
            let p = params::SentFile { cursor: at.cursor, n: at.n, file: u32::MAX, path: at.path, entry: at.entry, asset: at.asset, asked, ..Default::default() };
            files.part(p).map(|p| data_encoding::BASE64.decode(p.data.as_bytes()).unwrap())
        };
        assert_eq!(read(at("renders/", "light/hero.png", ""), false).unwrap(), b"hero");
        assert!(read(at("renders/", "../private.txt", ""), false).is_err());
        assert_eq!(read(at(&work.join("private.txt").to_string_lossy(), "", ""), false).unwrap_err(), NOT_SENT);
        assert_eq!(files.list(&at("renders/", "", ""), false).unwrap().folder.holds.map(|h| (h.images, h.others)), Some((1, 1)));
        assert_eq!(files.list(&at("renders/", "", ""), false).unwrap().entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["cameras.json", "light"]);
        assert!(files.list(&at("README.md", "", ""), false).is_err());
        assert_eq!(files.tree(&at("renders/", "", ""), false).unwrap().folders.iter().map(|f| f.way.as_str()).collect::<Vec<_>>(), ["", "light"]);
        assert!(files.tree(&at("renders/", "..", ""), false).is_err());
        assert_eq!(files.tree(&at(&work.to_string_lossy(), "", ""), false).unwrap_err(), NOT_SENT, "nor all it works in");
        assert!(files.stat(&vec![at("README.md", "", ""); api::FILE_STATS_MAX + 1]).is_err());

        // In a folder macOS protects, it's named, and read only once it's asked for.
        let held = sentfile::protects::folder(&work.join("renders"));
        assert!(files.stat(&[at("renders/", "", "")]).unwrap()[0].as_ref().unwrap().protected);
        assert!(files.list(&at("renders/", "", ""), false).unwrap().entries.is_empty());
        assert!(files.tree(&at("renders/", "", ""), false).unwrap_err().contains("macOS asks"));
        assert_eq!(files.list(&at("renders/", "", ""), true).unwrap().entries.len(), 2);
        let cameras = |asked| params::SentFile { cursor, n, path: "renders/".into(), entry: "cameras.json".into(), asked, ..Default::default() };
        assert!(files.part(cameras(false)).unwrap_err().contains("macOS asks"));
        assert_eq!(files.part(cameras(true)).unwrap().size, 2);
        drop(held);

        // In a boundary group, another Mac reads none of it, by any of these.
        let mut kept = cfg.clone();
        kept.routing.groups.push(toml::from_str("name = \"Northwind\"\nmembers = [{ account = \"northwind\" }]\nboundary = true\n").unwrap());
        let mut files = named(&kept);
        assert!(files.stat(&[at("README.md", "", "")]).unwrap()[0].is_none());
        assert!(files.list(&at("renders/", "", ""), false).unwrap_err().contains("boundary group"));
        assert!(files.tree(&at("renders/", "", ""), false).unwrap_err().contains("boundary group"));
        assert!(files.part(cameras(false)).unwrap_err().contains("boundary group"));
    }
}
