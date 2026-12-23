//! Looking up a file or folder a session names, and what's inside one: a folder's files (`list`),
//! all that's under it (`tree`), and the way from a named path to something in it (`within`). A
//! named folder is as far as anyone gets: nothing above it, nothing a link in it leads out to, and
//! nothing hidden. What a named Markdown file or HTML page names in turn is found the same way, in
//! its own folder or where the session works.
//!
//! Looking a file up only asks the disk what it is (stat), which macOS lets anyone do; a folder
//! is listed, and a file read, only where macOS doesn't ask first (`asks_first`), or for someone
//! who said to (`asked`).

use std::collections::VecDeque;
use std::path::{Component, Path, PathBuf};

use codealong_peer::api::{FileAt, FileEntry, FileKind, FolderHolds, FolderList, FolderTree, TreeFile, TreeFolder};

use super::{asks_first, cited, html, readable};
use crate::util::{file_name, media_mime, tilde};

/// The most of a folder that's counted, for what it holds, and how deep.
const COUNT_MOST: usize = 2000;
const COUNT_DEEP: usize = 8;
/// The most a folder lists.
const LIST_MOST: usize = 1000;
/// The most files and folders under one that its filter goes through.
const TREE_MOST: usize = 20_000;
/// The pictures and names a folder's card shows.
const PEEKS: usize = 3;
/// The most of a Markdown file read for what it names.
const PAGE_MOST: u64 = 2 << 20;

const NOT_IN_IT: &str = "That isn't in the folder the session showed.";
const NOT_NAMED: &str = "That file doesn't name that one.";

fn is_image(path: &Path) -> bool {
    media_mime(path).is_some_and(|m| m.starts_with("image/"))
}

fn hidden(name: &str) -> bool {
    name.starts_with('.')
}

/// What's at `path`, only looked up; a folder with what it holds, but for one macOS asks about.
pub fn entry_of(path: &Path) -> FileEntry {
    let mut entry = look_up(path);
    if entry.kind == FileKind::Folder && !entry.protected {
        entry.holds = Some(holds(path, false));
    }
    entry
}

/// `entry_of`, without looking into a folder: for a name in a conversation, which may be of a
/// folder with all of a person's work in it.
pub fn look_up(path: &Path) -> FileEntry {
    let gone = FileEntry { path: path.to_string_lossy().into_owned(), shown: tilde(path), name: file_name(path), ..Default::default() };
    // A path written from another folder would be looked up from the server's.
    let Some((real, meta)) = path.is_absolute().then(|| dunce::canonicalize(path).ok()).flatten().and_then(|real| std::fs::metadata(&real).ok().map(|m| (real, m))) else { return gone };
    let changed = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64);
    let kind = if meta.is_dir() { FileKind::Folder } else { FileKind::File };
    FileEntry { kind, size: if meta.is_dir() { 0 } else { meta.len() }, changed, protected: asks_first(&real), ..gone }
}

/// A folder's entries that show, each with whether it's a folder: no hidden ones, and none that
/// a link leads out of `root`.
fn shown_in(folder: &Path, root: &Path) -> Vec<(PathBuf, std::fs::Metadata)> {
    let Ok(read) = std::fs::read_dir(folder) else { return Vec::new() };
    read.flatten()
        .filter(|e| !hidden(&e.file_name().to_string_lossy()))
        .filter_map(|e| {
            let path = e.path();
            let link = e.file_type().ok()?.is_symlink();
            if link && !dunce::canonicalize(&path).ok()?.starts_with(root) {
                return None;
            }
            let meta = std::fs::metadata(&path).ok()?;
            Some((path, meta))
        })
        .collect()
}

/// What a folder holds, counted through the folders under it as far as `COUNT_MOST` files.
/// Subfolders macOS protects (`asks_first`) are skipped until `asked`, so counting an unprotected
/// parent never brings up a prompt.
fn holds(folder: &Path, asked: bool) -> FolderHolds {
    let mut out = FolderHolds::default();
    let Ok(root) = dunce::canonicalize(folder) else { return out };
    let mut seen = 0;
    let mut next = vec![(root.clone(), 0)];
    while let Some((dir, deep)) = next.pop() {
        let mut inside = shown_in(&dir, &root);
        inside.sort_by(|a, b| by_name(&a.0, &b.0));
        for (path, meta) in inside {
            seen += 1;
            if seen > COUNT_MOST {
                out.more = true;
                return out;
            }
            if meta.is_dir() {
                // A folder a link leads to inside it would be counted twice, or without end.
                let linked = is_link(&path);
                if deep + 1 < COUNT_DEEP && !linked && !waits(&path, asked) {
                    next.push((path, deep + 1));
                } else {
                    out.more |= !linked;
                }
                continue;
            }
            out.bytes += meta.len();
            let name = file_name(&path);
            if is_image(&path) {
                out.images += 1;
                if deep == 0 && out.peek.len() < PEEKS {
                    out.peek.push(name.clone());
                }
            } else {
                out.others += 1;
            }
            if deep == 0 && out.names.len() < PEEKS {
                out.names.push(name);
            }
        }
    }
    out
}

fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink())
}

/// Whether macOS asks before the folder at `path` is read, and nobody said to (`asked`).
fn waits(path: &Path, asked: bool) -> bool {
    !asked && dunce::canonicalize(path).ok().is_some_and(|real| asks_first(&real))
}

/// By name as a person reads them: `shot 2` before `shot 10`, whatever the case.
fn by_name(a: &Path, b: &Path) -> std::cmp::Ordering {
    let key = |p: &Path| -> Vec<(u64, String)> {
        let name = file_name(p).to_lowercase();
        let mut parts: Vec<(u64, String)> = Vec::new();
        for c in name.chars() {
            match (c.to_digit(10), parts.last_mut()) {
                (Some(d), Some((n, s))) if s.is_empty() => *n = n.saturating_mul(10).saturating_add(d.into()),
                (Some(d), _) => parts.push((d.into(), String::new())),
                (None, Some((_, s))) if !s.is_empty() => s.push(c),
                (None, _) => parts.push((u64::MAX, c.to_string())),
            }
        }
        parts
    };
    key(a).cmp(&key(b)).then_with(|| a.cmp(b))
}

/// The folder at `path`, looked up.
fn folder_at(path: &Path) -> Result<FileEntry, String> {
    let folder = look_up(path);
    match folder.kind {
        FileKind::Gone => Err(format!("{} is gone from the machine it was on.", folder.name)),
        FileKind::File => Err(format!("{} isn't a folder.", folder.name)),
        FileKind::Folder => Ok(folder),
    }
}

/// Where `root` really is, once `folder` is found to open: asked for, or where macOS doesn't ask, a
/// refusal of its own reads as an empty folder without this.
fn open_in(path: &Path, folder: &FileEntry, root: &Path) -> Result<PathBuf, String> {
    let root = dunce::canonicalize(root).map_err(|_| NOT_IN_IT.to_string())?;
    std::fs::read_dir(path).map_err(|e| format!("{} couldn't be read: {e}.", folder.name))?;
    Ok(root)
}

/// All that's under the folder at `path`, by name, for a filter to go through (`TREE_MOST` at most,
/// the nearest first): what `list` shows in it and in each folder under it. A folder of installed
/// packages or a cache is named and not gone into, as it would drown what's the session's own; opened
/// itself, it's gone through as any is. So is one macOS asks about first, until it's `asked` for.
pub fn tree(path: &Path, root: &Path, asked: bool) -> Result<FolderTree, String> {
    tree_of(path, root, asked, TREE_MOST)
}

fn tree_of(path: &Path, root: &Path, asked: bool, most: usize) -> Result<FolderTree, String> {
    let folder = folder_at(path)?;
    if folder.protected && !asked {
        return Err(format!("{} is a folder macOS asks about before Codealong reads it.", folder.name));
    }
    let root = open_in(path, &folder, root)?;
    let mut out = FolderTree::default();
    let mut seen = 0;
    let mut next = VecDeque::from([(path.to_path_buf(), String::new())]);
    while let Some((dir, way)) = next.pop_front() {
        let mut here = TreeFolder { way, ..Default::default() };
        let under = !here.way.is_empty();
        here.shut = under && (is_store(&dir) || waits(&dir, asked));
        // Past the most, what's left is only named; so is a folder a link leads to, gone through
        // where it is.
        let mut inside = if out.more || here.shut || (under && is_link(&dir)) { Vec::new() } else { shown_in(&dir, &root) };
        inside.sort_by(|a, b| by_name(&a.0, &b.0));
        for (path, meta) in inside {
            seen += 1;
            if seen > most {
                out.more = true;
                break;
            }
            let name = file_name(&path);
            if meta.is_dir() {
                let way = if here.way.is_empty() { name } else { format!("{}/{name}", here.way) };
                next.push_back((path, way));
            } else {
                here.files.push(TreeFile { name, size: meta.len() });
            }
        }
        out.folders.push(here);
    }
    Ok(out)
}

/// A folder of packages a project installed, or of what a tool made and can make again, which it
/// marks (https://bford.info/cachedir/, as Cargo does its `target`).
fn is_store(dir: &Path) -> bool {
    dir.file_name().is_some_and(|n| n == "node_modules") || dir.join("CACHEDIR.TAG").is_file()
}

/// What's right in the folder at `path`: its files, then its folders with what they hold. One
/// macOS asks about first says only that until it's `asked` for. `root` is the folder the
/// session named, which nothing listed leads out of.
pub fn list(path: &Path, root: &Path, asked: bool) -> Result<FolderList, String> {
    let folder = folder_at(path)?;
    if folder.protected && !asked {
        return Ok(FolderList { folder, ..Default::default() });
    }
    let root = open_in(path, &folder, root)?;
    let mut inside = shown_in(path, &root);
    inside.sort_by(|a, b| a.1.is_dir().cmp(&b.1.is_dir()).then_with(|| by_name(&a.0, &b.0)));
    let more = inside.len() > LIST_MOST;
    let entries = inside
        .into_iter()
        .take(LIST_MOST)
        .map(|(path, _)| {
            let mut entry = look_up(&path);
            if entry.kind == FileKind::Folder && (!entry.protected || asked) {
                entry.holds = Some(holds(&path, asked));
            }
            entry
        })
        .collect();
    let folder = FileEntry { holds: Some(holds(path, asked)), ..folder };
    Ok(FolderList { folder, entries, more })
}

/// `entry` inside `folder`, neither out of it, by `..` or a link, nor hidden.
fn step_in(folder: &Path, entry: &str) -> Result<PathBuf, String> {
    let entry = entry.trim_end_matches('/');
    if entry.is_empty() {
        return Ok(folder.to_path_buf());
    }
    let way = Path::new(entry);
    let plain = entry.len() <= 2048 && !entry.contains(['\\', '\0']) && way.components().all(|c| matches!(c, Component::Normal(n) if !hidden(&n.to_string_lossy())));
    if !plain {
        return Err(NOT_IN_IT.into());
    }
    let root = dunce::canonicalize(folder).map_err(|_| NOT_IN_IT.to_string())?;
    let path = folder.join(way);
    let real = dunce::canonicalize(&path).map_err(|_| format!("{} is gone from the machine it was on.", file_name(&path)))?;
    (root.is_dir() && real.starts_with(&root)).then_some(path).ok_or_else(|| NOT_IN_IT.into())
}

/// What the Markdown file or HTML page at `page` names as `name`: a page's as html.rs has it,
/// and a Markdown file's from its own folder, else from one its session works in (`roots`).
fn named_by(page: &Path, name: &str, roots: &[PathBuf], folder: Option<&Path>, asked: bool) -> Result<PathBuf, String> {
    if html::is_page(page) {
        let scope = folder.map_or(html::Scope::Session(roots), html::Scope::Folder);
        return html::shared(page, name, asked, scope);
    }
    let real = readable(page, asked)?;
    if !is_markdown(page) || !is_markdown(&real) {
        return Err(NOT_NAMED.into());
    }
    let text = std::fs::metadata(&real).ok().filter(|m| m.len() <= PAGE_MOST).and_then(|_| std::fs::read(&real).ok()).ok_or(NOT_NAMED)?;
    let name = cited::relative_path(name).ok_or(NOT_NAMED)?;
    if !cited::in_markdown(&String::from_utf8_lossy(&text)).contains(&name) {
        return Err(NOT_NAMED.into());
    }
    if name.split('/').any(|p| hidden(p) && p != "." && p != "..") {
        return Err(NOT_NAMED.into());
    }
    // From its own folder first, as Markdown means it, then from where the session works, as an
    // agent often writes one; inside either, wherever its links lead.
    let mut keeps: Vec<PathBuf> = real.parent().map(Path::to_path_buf).into_iter().collect();
    keeps.extend(roots.iter().filter_map(|r| dunce::canonicalize(r).ok()).filter(|r| !holds_home(r)));
    let inside = |from: &PathBuf| dunce::canonicalize(from.join(&name)).ok().filter(|to| keeps.iter().any(|k| to.starts_with(k)));
    keeps.iter().find_map(inside).ok_or_else(|| NOT_NAMED.into())
}

/// Whether a folder is your home or holds it: a file a session showed doesn't open all of that.
pub(super) fn holds_home(root: &Path) -> bool {
    crate::util::home().starts_with(root)
}

fn is_markdown(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
}

/// Where `at` leads from `named`, the path its session names: into it by `entry`, and to what
/// the page there names as `asset`. Answers the path and the folder it may not leave, which a
/// listing of it goes by. In a folder the way in comes first; from a page, what it names does.
pub fn within(named: &Path, at: &FileAt, roots: &[PathBuf], asked: bool) -> Result<(PathBuf, PathBuf), String> {
    let folder = std::fs::metadata(named).is_ok_and(|m| m.is_dir());
    if at.asset.is_empty() {
        return Ok((if at.entry.is_empty() { named.to_path_buf() } else { step_in(named, &at.entry)? }, named.to_path_buf()));
    }
    if folder {
        let shown = named_by(&step_in(named, &at.entry)?, &at.asset, roots, Some(named), asked)?;
        return Ok((shown.clone(), shown));
    }
    let shown = named_by(named, &at.asset, roots, None, asked)?;
    Ok((step_in(&shown, &at.entry)?, shown))
}

/// `within`, for this machine's own windows: `at.path` as written, from `roots` where it isn't a
/// full path, and `at.asset` from its page's folder or `roots`, whatever the page names. The
/// folder a listing keeps to is the same.
pub fn find(at: &FileAt, roots: &[PathBuf]) -> Option<(PathBuf, PathBuf)> {
    let from = |dirs: &[PathBuf], path: &str| -> Option<PathBuf> {
        let full = crate::util::expand(path);
        if full.is_absolute() {
            return full.exists().then_some(full);
        }
        dirs.iter().map(|d| PathBuf::from(crate::util::resolve(&d.to_string_lossy(), path))).find(|p| p.is_absolute() && p.exists())
    };
    let named = from(roots, &at.path)?;
    if at.asset.is_empty() {
        return Some((step_in(&named, &at.entry).ok()?, named));
    }
    let folder = named.is_dir();
    let page = if folder { step_in(&named, &at.entry).ok()? } else { named };
    let dirs: Vec<PathBuf> = page.parent().map(Path::to_path_buf).into_iter().chain(roots.iter().cloned()).collect();
    let shown = from(&dirs, &at.asset)?;
    Some((if folder { shown.clone() } else { step_in(&shown, &at.entry).ok()? }, shown))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(entry: &str, asset: &str) -> FileAt {
        FileAt { entry: entry.into(), asset: asset.into(), ..Default::default() }
    }

    fn renders(tag: &str) -> crate::fixtures::Scratch {
        let dir = crate::fixtures::scratch(tag);
        std::fs::create_dir_all(dir.join("renders/light")).unwrap();
        for (name, bytes) in [("shot 10.png", 4), ("shot 2.png", 3), ("cameras.json", 2), (".env", 9), ("light/hero.png", 5)] {
            std::fs::write(dir.join("renders").join(name), vec![0; bytes]).unwrap();
        }
        std::fs::write(dir.join("secret.txt"), "no").unwrap();
        dir
    }

    #[test]
    fn a_folder_says_what_it_holds_and_lists_what_shows() {
        let dir = renders("folder-list");
        let folder = dir.join("renders");
        let entry = entry_of(&folder);
        let holds = entry.holds.clone().unwrap();
        assert_eq!((entry.kind, entry.name.as_str()), (FileKind::Folder, "renders"));
        assert_eq!((holds.images, holds.others, holds.bytes, holds.more), (3, 1, 14, false));
        assert_eq!((holds.peek, holds.names), (vec!["shot 2.png".to_string(), "shot 10.png".into()], vec!["cameras.json".to_string(), "shot 2.png".into(), "shot 10.png".into()]));
        let listed = list(&folder, &folder, false).unwrap();
        assert_eq!(listed.entries.iter().map(|e| (e.name.as_str(), e.kind, e.size)).collect::<Vec<_>>(), [("cameras.json", FileKind::File, 2), ("shot 2.png", FileKind::File, 3), ("shot 10.png", FileKind::File, 4), ("light", FileKind::Folder, 0)]);
        assert_eq!(listed.entries[3].holds.as_ref().map(|h| h.images), Some(1));
        assert_eq!(entry_of(&dir.join("gone.png")).kind, FileKind::Gone);
        assert_eq!(entry_of(Path::new("renders")).kind, FileKind::Gone, "only a full path is looked up");
        assert!(list(&dir.join("secret.txt"), &dir, false).is_err());
    }

    #[test]
    fn a_folders_tree_is_all_thats_under_it_the_nearest_first() {
        let dir = renders("folder-tree");
        let folder = dir.join("renders");
        for (name, text) in [("light/late/dusk.png", "dusk"), ("node_modules/pad/index.js", "pad"), ("target/CACHEDIR.TAG", ""), ("target/app.o", "o"), ("light/.cache/x", "x")] {
            let file = folder.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let said = |t: &FolderTree| t.folders.iter().map(|f| (f.way.clone(), f.files.iter().map(|f| f.name.clone()).collect::<Vec<_>>().join(", "), f.shut)).collect::<Vec<_>>();
        let row = |way: &str, files: &str, shut: bool| (way.to_string(), files.to_string(), shut);
        let all = tree(&folder, &folder, false).unwrap();
        assert_eq!(said(&all), [
            row("", "cameras.json, shot 2.png, shot 10.png", false),
            row("light", "hero.png", false),
            row("node_modules", "", true),
            row("target", "", true),
            row("light/late", "dusk.png", false),
        ]);
        assert!(!all.more);
        assert_eq!(all.folders[1].files[0].size, 5);
        // Opened itself, a folder of packages is gone through.
        let packages = folder.join("node_modules");
        assert_eq!(said(&tree(&packages, &folder, false).unwrap()), [row("", "", false), row("pad", "index.js", false)]);

        // Past the most, it says so, and still names the folders it had come to.
        let some = tree_of(&folder, &folder, false, 5).unwrap();
        assert_eq!((said(&some), some.more), (vec![row("", "cameras.json, shot 2.png, shot 10.png", false), row("light", "", false), row("node_modules", "", true)], true));
        assert!(!tree_of(&folder, &folder, false, 9).unwrap().more, "all of it is no more than all of it");

        let held = super::super::protects::folder(&folder.join("light"));
        let kept = tree(&folder, &folder, false).unwrap();
        assert_eq!(said(&kept)[1], row("light", "", true));
        assert!(kept.folders.iter().all(|f| f.way != "light/late"));
        assert_eq!(said(&tree(&folder, &folder, true).unwrap()), said(&all));
        assert!(tree(&folder.join("light"), &folder, false).unwrap_err().contains("macOS asks"));
        drop(held);

        assert!(tree(&folder.join("cameras.json"), &folder, false).is_err());
        if crate::os::files::symlink(dir.to_path_buf(), folder.join("up")).is_ok() {
            crate::os::files::symlink(folder.join("light"), folder.join("again")).unwrap();
            let linked = said(&tree(&folder, &folder, false).unwrap());
            assert!(linked.contains(&row("again", "", false)), "named, and not gone round: {linked:?}");
            assert!(linked.iter().all(|(way, ..)| way != "up" && !way.starts_with("again/")), "{linked:?}");
        }
    }

    #[test]
    fn nothing_leads_out_of_a_named_folder() {
        let dir = renders("folder-scope");
        let folder = dir.join("renders");
        let step = |entry: &str| within(&folder, &at(entry, ""), &[], false).map(|(p, _)| p);
        assert_eq!(step("light/hero.png").unwrap(), folder.join("light/hero.png"));
        assert_eq!(step("light/").unwrap(), folder.join("light"));
        assert_eq!(step("").unwrap(), folder);
        for out in ["../secret.txt", "light/../../secret.txt", "/etc/hosts", ".env", "light/.hidden", "..", "gone.png"] {
            assert!(step(out).is_err(), "{out}");
        }
        // A file named by itself has nothing inside it.
        assert!(within(&dir.join("secret.txt"), &at("x", ""), &[], false).is_err());
        if crate::os::files::symlink(dir.join("secret.txt"), folder.join("out.txt")).is_ok() {
            crate::os::files::symlink(folder.join("cameras.json"), folder.join("in.json")).unwrap();
            assert!(step("out.txt").is_err());
            assert!(step("in.json").is_ok(), "a link that stays inside is one of its files");
            let names: Vec<String> = list(&folder, &folder, false).unwrap().entries.into_iter().map(|e| e.name).collect();
            assert!(names.contains(&"in.json".to_string()) && !names.contains(&"out.txt".to_string()), "{names:?}");
        }
    }

    #[test]
    fn a_page_opens_what_it_names_and_nothing_else() {
        let dir = renders("folder-page");
        let root = dunce::canonicalize(&dir).unwrap();
        let docs = root.join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::write(docs.join("plan.md"), "![Hero](../renders/light/hero.png) `renders/` [env](../renders/.env) [up](../../away.txt)").unwrap();
        std::fs::write(docs.join("other.md"), "nothing").unwrap();
        let from = |asset: &str, entry: &str, roots: &[PathBuf]| within(&docs.join("plan.md"), &at(entry, asset), roots, false).map(|(p, _)| p);
        let roots = [root.clone()];
        assert_eq!(from("../renders/light/hero.png", "", &roots).unwrap(), root.join("renders/light/hero.png"));
        assert!(from("../renders/light/hero.png", "", &[]).is_err(), "out of its own folder only where its session works");
        assert!(from("../../away.txt", "", &roots).is_err());
        assert_eq!(from("renders/", "", &roots).unwrap(), root.join("renders"));
        assert_eq!(from("renders", "light/hero.png", &roots).unwrap_err(), NOT_NAMED, "as it writes it");
        assert_eq!(from("renders/", "light/hero.png", &roots).unwrap(), root.join("renders/light/hero.png"));
        assert!(from("renders/", "", &[]).is_err(), "only from where its session works");
        assert!(from("other.md", "", &roots).is_err());
        assert!(from("../renders/.env", "", &roots).is_err());
        // In a named folder, the page is found first and then what it names.
        std::fs::write(docs.join("index.html"), "<img src='pic.png'>").unwrap();
        std::fs::write(docs.join("pic.png"), "x").unwrap();
        assert_eq!(within(&docs, &at("index.html", "pic.png"), &[], false).unwrap().0, docs.join("pic.png"));
        assert!(within(&docs, &at("index.html", "other.md"), &[], false).is_err());
    }

    #[test]
    fn a_gallery_can_use_the_pictures_it_names_in_a_sibling_folder() {
        let dir = renders("gallery");
        let root = dunce::canonicalize(&dir).unwrap();
        let pages = root.join("pages");
        std::fs::create_dir_all(&pages).unwrap();
        let page = pages.join("index.html");
        std::fs::write(&page, r#"<a href="../renders/light/hero.png"><img loading="lazy" src="../renders/light/hero.png"></a>
            <img src="../renders/.hidden.png"><img src="../../other.png"><img src="../renders/link.png">"#).unwrap();
        let hero = "../renders/light/hero.png";
        let roots = [root.clone()];
        let from = |asset: &str| within(&page, &at("", asset), &roots, false);
        assert_eq!(from(hero).unwrap().0, root.join("renders/light/hero.png"));
        assert_eq!(within(&root, &at("pages/index.html", hero), &[], false).unwrap().0, root.join("renders/light/hero.png"));
        assert!(within(&pages, &at("index.html", hero), &roots, false).is_err(), "the folder the session named stops there");
        assert!(within(&page, &at("", hero), &[], false).is_err(), "outside the session's folders");
        assert!(from("../renders/shot 2.png").is_err(), "the page never named it");
        std::fs::write(root.join("renders/.hidden.png"), "hidden").unwrap();
        assert!(from("../renders/.hidden.png").is_err());
        assert!(from("../../other.png").is_err());
        if crate::os::files::symlink(root.join("renders/light/hero.png"), root.join("renders/link.png")).is_ok() {
            assert!(from("../renders/link.png").is_err());
        }
        let _held = super::super::protects::folder(&root.join("renders"));
        assert!(from(hero).is_err(), "the picture still needs a click");
    }

    #[test]
    fn this_machines_windows_find_a_path_from_where_its_session_works() {
        let dir = renders("folder-find");
        let roots = [dir.join("none"), dir.to_path_buf()];
        let find = |path: &str, entry: &str, asset: &str| find(&FileAt { path: path.into(), ..at(entry, asset) }, &roots).map(|(p, _)| p);
        assert_eq!(find("renders/shot 2.png", "", ""), Some(dir.join("renders/shot 2.png")));
        assert_eq!(find("renders/", "light/hero.png", ""), Some(dir.join("renders/light/hero.png")));
        assert_eq!(find("renders/", "../secret.txt", ""), None);
        assert_eq!(find("renders/cameras.json", "", "light/hero.png"), Some(dir.join("renders/light/hero.png")));
        assert_eq!(find("gone.png", "", ""), None);
    }

    #[test]
    fn a_folder_macos_protects_is_only_named_until_its_asked_for() {
        let dir = renders("folder-protected");
        let folder = dir.join("renders");
        let _held = super::super::protects::folder(&folder);
        let entry = entry_of(&folder);
        assert!(entry.protected && entry.holds.is_none(), "{entry:?}");
        let shut = list(&folder, &folder, false).unwrap();
        assert!(shut.folder.protected && shut.entries.is_empty() && shut.folder.holds.is_none());
        assert_eq!(list(&folder, &folder, true).unwrap().entries.len(), 4);
        let page = folder.join("plan.md");
        std::fs::write(&page, "![Hero](light/hero.png)").unwrap();
        assert!(within(&page, &at("", "light/hero.png"), &[], false).is_err(), "what it names is read from it");
        assert!(within(&page, &at("", "light/hero.png"), &[], true).is_ok());
        assert!(super::super::part(&folder.join("cameras.json"), 0, false).unwrap_err().contains("macOS asks"));
        drop(_held);

        // A protected child under an unprotected parent isn't walked into until asked.
        let _child = super::super::protects::folder(&folder.join("light"));
        let parent = entry_of(&folder);
        let h = parent.holds.as_ref().unwrap();
        assert!(!parent.protected && h.images == 2 && h.others == 2 && h.more, "{h:?}");
        let unasked = list(&folder, &folder, false).unwrap();
        assert_eq!(unasked.folder.holds.as_ref().map(|h| (h.images, h.more)), Some((2, true)));
        let child_row = unasked.entries.iter().find(|e| e.name == "light").unwrap();
        assert!(child_row.protected && child_row.holds.is_none());
        let shown = list(&folder, &folder, true).unwrap();
        assert_eq!(shown.folder.holds.as_ref().map(|h| (h.images, h.more)), Some((3, false)));
        let child_shown = shown.entries.iter().find(|e| e.name == "light").unwrap();
        assert_eq!(child_shown.holds.as_ref().map(|h| h.images), Some(1));
        assert_eq!(super::super::part(&folder.join("cameras.json"), 0, true).unwrap().size, 2);
    }
}
