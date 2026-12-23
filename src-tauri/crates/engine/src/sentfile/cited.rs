//! Every path an item of a conversation names, which is all another device may read of this
//! one's files: the files a call handed you, a reply's links and pictures, the paths it writes as
//! code (`` `drafts/rooms.json` ``), and the file a call read or changed. A path written from a
//! folder is taken from where the session works. The windows make the same ones open on a click
//! (src/filePaths.ts `pathIn`, `relativeIn`), so what they ask for is found here.
//!
//! And what a Markdown file names in turn (`in_markdown`), for the pictures and paths in one
//! that's shown: only what it writes from a folder, since a full path in it is the file's word,
//! not the session's.

use std::path::{Path, PathBuf};

use crate::transcript::Item;

/// A path an item names: as it writes it, and in full.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Cited {
    pub written: String,
    pub path: String,
}

/// The paths `it` names, `roots` being the folders one it writes without a full path is taken
/// from, the likeliest first. `handed` are those it names in full (transcript.rs `handed`),
/// which come first, in the places an older device asks for them by.
pub(crate) fn cited(it: &Item, handed: Vec<String>, roots: &[PathBuf]) -> Vec<Cited> {
    let mut out: Vec<Cited> = handed.into_iter().map(|path| Cited { written: path.clone(), path }).collect();
    let mut add = |c: Cited| {
        if !out.contains(&c) {
            out.push(c);
        }
    };
    if it.kind == "agent" {
        for code in code_spans(&it.text) {
            if let Some(path) = full_in_code(&code) {
                add(Cited { path: crate::util::expand(path).to_string_lossy().into_owned(), written: path.to_string() });
            } else if let Some(path) = relative_path(&code).filter(|p| looks_like_a_path(p)) {
                add(Cited { path: found_from(roots, &path).to_string_lossy().into_owned(), written: path });
            }
        }
        for target in targets(&it.text) {
            if let Some(path) = relative_path(&target) {
                add(Cited { path: found_from(roots, &path).to_string_lossy().into_owned(), written: path });
            }
        }
    }
    if let Some(file) = &it.file {
        add(Cited { written: file.clone(), path: file.clone() });
    }
    out
}

/// What of an item a teammate may open, `roots` as `cited` has them: the files a call handed over, by
/// name (`named`), and the pictures your prompt or the agent's reply shows, by the path it's written
/// with, which they read there. Never the rest `cited` finds: a reply can name any file there is.
pub(crate) fn shared(it: &Item, roots: &[PathBuf]) -> Vec<Cited> {
    if it.kind == "tool" {
        return it.sent.as_ref().filter(|_| !it.failed).map(|sent| named(&sent.files)).unwrap_or_default();
    }
    if !crate::transcript::said(it) {
        return Vec::new();
    }
    if it.kind == "you" {
        let kept = crate::attachments::referenced(&it.text).into_iter().filter(|r| r.starts_with(crate::attachments::IMAGES));
        return kept.filter_map(|r| Some(Cited { path: crate::attachments::locate(&r)?.to_string_lossy().into_owned(), written: r })).collect();
    }
    let full = super::shown_pictures(&it.text).into_iter().map(|path| Cited { written: path.clone(), path });
    let from_a_folder = super::pictures(&it.text, relative_picture).into_iter().map(|written| Cited { path: found_from(roots, &written).to_string_lossy().into_owned(), written });
    full.chain(from_a_folder).collect()
}

/// A picture written from a folder (`![…](img/plan.png)`).
fn relative_picture(raw: &str) -> Option<String> {
    relative_path(super::without_title(raw)).filter(|p| crate::util::media_mime(Path::new(p)).is_some_and(|m| m.starts_with("image/")))
}

/// Files by their names alone, for someone who isn't told where they are: with as much of the way
/// to each as tells it from another of the same name (`light/hero.png`, `dark/hero.png`). A folder
/// keeps its slash.
pub(crate) fn named(files: &[String]) -> Vec<Cited> {
    let ways: Vec<Vec<&str>> = files.iter().map(|f| f.split(['/', '\\']).filter(|p| !p.is_empty()).collect()).collect();
    let last = |way: &[&str], n: usize| way[way.len().saturating_sub(n)..].join("/");
    files.iter().zip(&ways).filter(|(_, way)| !way.is_empty()).map(|(file, way)| {
        let alone = |n: &usize| ways.iter().all(|other| other == way || last(other, *n) != last(way, *n));
        let mut written = last(way, (1..way.len()).find(alone).unwrap_or(way.len()));
        if file.ends_with(['/', '\\']) {
            written.push('/');
        }
        Cited { written, path: crate::util::expand(file).to_string_lossy().into_owned() }
    }).collect()
}

/// `path` from the first of `roots` it's there in, else from the first.
fn found_from(roots: &[PathBuf], path: &str) -> PathBuf {
    let from = |root: &PathBuf| PathBuf::from(crate::util::resolve(&root.to_string_lossy(), path));
    roots.iter().map(from).find(|p| p.exists()).or_else(|| roots.first().map(from)).unwrap_or_else(|| PathBuf::from(path))
}

/// The paths a Markdown file names from its own folder or the session's: its links, pictures
/// and paths written as code, each as `relative_path` has it.
pub(super) fn in_markdown(text: &str) -> Vec<String> {
    let code = code_spans(text).into_iter().filter_map(|c| relative_path(&c).filter(|p| looks_like_a_path(p)));
    code.chain(targets(text).iter().filter_map(|t| relative_path(t))).collect()
}

/// The lines of `text` outside its fenced blocks.
fn unfenced(text: &str) -> Vec<&str> {
    let mut fence: Option<(u8, usize)> = None;
    let mut out = Vec::new();
    for line in text.lines() {
        match (fence, super::fence_marker(line)) {
            (None, Some(open)) => fence = Some(open),
            (Some((ch, len)), Some((c, l))) if c == ch && l >= len => fence = None,
            (None, None) => out.push(line),
            _ => {}
        }
    }
    out
}

/// What's written as code in a line (`` `…` ``), one backtick each side, as the windows read it.
fn code_spans(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in unfenced(text) {
        let mut rest = line;
        while let Some(open) = rest.find('`') {
            let after = &rest[open + 1..];
            let Some(close) = after.find('`') else { break };
            if close == 0 {
                // An empty pair starts nothing.
                rest = after;
                continue;
            }
            out.push(after[..close].to_string());
            rest = &after[close + 1..];
        }
    }
    out
}

/// Where a text's links and pictures point (`[…](target)`, `![…](target)`), as written.
fn targets(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in unfenced(text) {
        let mut rest = line;
        while let Some(at) = rest.find("](") {
            let after = &rest[at + 2..];
            let end = match after.strip_prefix('<') {
                Some(inner) => inner.find('>').map(|e| e + 2),
                None => super::parse_bare_dest(after).map(|(dest, _)| dest.len()).or_else(|| after.find(')')),
            };
            let Some(end) = end else { break };
            out.push(super::without_title(&after[..end]).to_string());
            rest = &after[end..];
        }
    }
    out
}

/// The full path or one under home (`~/…`) that code is, without the line it points at.
fn full_in_code(code: &str) -> Option<&str> {
    if code.len() > 1024 || code.contains("//") || code != code.trim() {
        return None;
    }
    let path = super::strip_line_suffix(code, false);
    let (under, least) = match path.strip_prefix("~/") {
        Some(under) => (under, 1),
        None => (path.strip_prefix('/')?, 2),
    };
    let parts = under.split('/').count();
    let named = under.split('/').filter(|p| !p.is_empty()).count();
    (named >= least && named + 1 >= parts).then_some(path)
}

/// A path written from a folder (`img/plan.png`, `../notes.md#L4`), without what follows it (a
/// line, a page's `#part` or `?query`), its escapes spelled out and no `./` at its start. None
/// for a full path, a web address, or a place in the page itself.
pub(super) fn relative_path(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let raw = raw.strip_prefix('<').and_then(|s| s.strip_suffix('>')).unwrap_or(raw);
    if raw.is_empty() || raw.len() > 1024 || raw.starts_with(['/', '~', '#', '?']) || raw.contains(['\\', '\n', '\0']) || raw.contains("//") {
        return None;
    }
    let raw = raw.split(['#', '?']).next()?;
    let path = super::strip_line_suffix(raw, false);
    // `mailto:…`, `C:…`, `crate::module`: something else's name.
    if path.contains(':') {
        return None;
    }
    let path = urlencoding::decode(path).map_or_else(|_| path.to_string(), |d| d.into_owned());
    let path = path.strip_prefix("./").unwrap_or(&path);
    (!path.is_empty() && path != "." && !path.contains('\0')).then(|| path.to_string())
}

/// Whether a piece of code could be a path from a folder: one with a folder in it, or a name
/// with an extension; no spaces, and none of what a command or an expression is written with.
/// Whether it's there is the disk's to say.
fn looks_like_a_path(code: &str) -> bool {
    if code.starts_with(['-', '@', '$']) || code.contains(|c: char| c.is_whitespace() || "*<>|\"'$;=,{}`!".contains(c)) {
        return false;
    }
    let extension = Path::new(code).extension().and_then(|e| e.to_str()).unwrap_or("");
    code.contains('/') || (!extension.is_empty() && extension.len() <= 10 && extension.chars().all(|c| c.is_ascii_alphanumeric()) && extension.chars().any(|c| c.is_ascii_alphabetic()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_teammate_may_open_what_was_handed_over_and_what_shows_and_nothing_else_named() {
        let written = |it: &Item| shared(it, &[PathBuf::from("/w/shop")]).into_iter().map(|c| (c.written, c.path)).collect::<Vec<_>>();
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        let say = |kind: &'static str, text: &str| crate::transcript::item(1, kind, text);

        // Names tell two apart with no more of the way there than that takes, and a folder keeps its slash.
        let files = ["/w/shop/out/light/hero.png", "/w/shop/out/dark/hero.png", "/w/shop/out/tour.mp4", "/w/shop/renders/"].map(String::from).to_vec();
        let call = Item { sent: Some(codealong_peer::api::SentFiles { files: files.clone(), caption: None }), file: Some("/w/shop/.env".into()), ..say("tool", "Bash") };
        assert_eq!(written(&call), [
            pair("light/hero.png", "/w/shop/out/light/hero.png"), pair("dark/hero.png", "/w/shop/out/dark/hero.png"),
            pair("tour.mp4", "/w/shop/out/tour.mp4"), pair("renders/", "/w/shop/renders/"),
        ]);
        assert!(shared(&Item { failed: true, ..call.clone() }, &[]).is_empty());
        assert!(shared(&Item { sent: None, ..call }, &[]).is_empty(), "nor the file a call worked on");

        let reply = say("agent", "Done: ![before](/w/shop/a.png) and ![after](img/b.png). The key is in `/w/shop/.env`, see [the config](/w/shop/config.toml), `src/pay.rs` and [notes](notes.md).");
        assert_eq!(written(&reply), [pair("/w/shop/a.png", "/w/shop/a.png"), pair("img/b.png", "/w/shop/img/b.png")]);
        assert!(!cited(&reply, Vec::new(), &[]).is_empty(), "which your own machines open");

        let prompt = say("you", "Like this ![Pasted image](images/0123456789abcdef.png), with [crash.log](files/0123456789abcdef/crash.log) and /w/shop/secret.txt");
        assert_eq!(shared(&prompt, &[]).into_iter().map(|c| c.written).collect::<Vec<_>>(), ["images/0123456789abcdef.png"]);
        assert!(shared(&Item { withdrawn: true, ..prompt }, &[]).is_empty(), "nor of one they don't read");
        assert!(shared(&say("peer", "![x](/w/shop/a.png)"), &[]).is_empty());
    }
    use crate::transcript::item;

    #[test]
    fn a_reply_names_paths_in_code_and_links_from_where_its_session_works() {
        let dir = crate::fixtures::scratch("cited");
        let (work, lane) = (dir.join("app/web"), dir.join("app"));
        std::fs::create_dir_all(work.join("drafts")).unwrap();
        std::fs::write(work.join("drafts/rooms.json"), "{}").unwrap();
        std::fs::write(lane.join("README.md"), "# Northwind").unwrap();
        let text = [
            "Sizes are in `drafts/rooms.json:12`, and `README.md` says how. See `eye-level/` and `/tmp/kestrel/tour.html`.",
            "| [plan](docs/plan%20b.md#L4) | ![Hero](./shots/hero.png \"Hero\") |",
            "Not paths: `npm run build`, `origin`, `-v`, `a = b/c`, `https://example.com/a.md`, `v1.5`, `crate::sentfile`, `/release`.",
            "```",
            "`in/a/fence.txt`",
            "```",
        ]
        .join("\n");
        let got = cited(&item(0, "agent", text.as_str()), vec!["/tmp/handed.png".into()], &[work.clone(), lane.clone()]);
        let at = |c: &Cited| (c.written.clone(), c.path.clone());
        let full = |root: &Path, p: &str| crate::util::resolve(&root.to_string_lossy(), p);
        assert_eq!(
            got.iter().map(at).collect::<Vec<_>>(),
            [
                ("/tmp/handed.png".to_string(), "/tmp/handed.png".to_string()),
                ("drafts/rooms.json".into(), full(&work, "drafts/rooms.json")),
                // It isn't in the folder it works in, but at the worktree's top.
                ("README.md".into(), full(&lane, "README.md")),
                ("eye-level/".into(), full(&work, "eye-level")),
                ("/tmp/kestrel/tour.html".into(), "/tmp/kestrel/tour.html".into()),
                ("docs/plan b.md".into(), full(&work, "docs/plan b.md")),
                ("shots/hero.png".into(), full(&work, "shots/hero.png")),
            ]
        );
        // Your own words, or a tool's label, name nothing another device may read.
        assert!(cited(&item(0, "you", text.as_str()), Vec::new(), &[work.clone()]).is_empty());
        let edit = Item { file: Some("/w/app/src/main.rs".into()), ..item(0, "tool", "Edit · `main.rs`") };
        assert_eq!(cited(&edit, Vec::new(), &[]).iter().map(|c| c.path.as_str()).collect::<Vec<_>>(), ["/w/app/src/main.rs"]);
    }

    #[test]
    fn a_markdown_file_names_only_what_it_writes_from_a_folder() {
        let named = in_markdown("![Plan](img/plan.png) [up](../notes.md) [web](https://example.com/a.png) [root](/etc/hosts) [part](#top) `drafts/rooms.json` `~/.ssh/id`");
        assert_eq!(named, ["drafts/rooms.json", "img/plan.png", "../notes.md"]);
    }
}
