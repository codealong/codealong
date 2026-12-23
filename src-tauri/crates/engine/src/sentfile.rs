//! The files a session hands you (Claude Code's `SendUserFile`, Antigravity artifacts, or local
//! file links written in an agent's Markdown reply), read for another device that shows its
//! conversation: a part at a time (`part`), since a film or archive can be hundreds of megabytes
//! and an answer is one line. Which file is only ever the session's own record's to say
//! (`transcript::cited_at`), and any kind of file is read, as any opens on a click here. The app
//! serves its own windows theirs (src-tauri/src/sentfiles.rs), which goes by `asks_first` too.
//!
//! `cited` says every path an item names (files handed over, links, pictures, paths written as
//! code, the file a call worked on); `folder` looks a file or folder up, lists one (or all that's
//! under it, for a filter), and finds what's inside a named folder or what a named page names in
//! turn, never past either.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use codealong_peer::api::{FilePart, FILE_PART_BYTES};

use crate::os;

mod cited;
mod folder;
pub mod html;

pub(crate) use cited::{cited, named, shared, Cited};
pub use folder::{entry_of, find, list, look_up, tree, within};

/// Whether macOS asks before Codealong reads a file there: in Desktop, Documents or Downloads, on
/// another volume, in iCloud Drive or a cloud folder, or in another app's container (held.rs,
/// .claude/rules/macos-privacy.md). Asked of where a file really is (`real`): a link into
/// Downloads, or a path through `..`, reads Downloads all the same, and so does one through the
/// data volume's own name for it, which realpath keeps. No other OS asks.
pub fn asks_first(real: &Path) -> bool {
    #[cfg(test)]
    if protects::holds(real) {
        return true;
    }
    if !os::is_macos() {
        return false;
    }
    let real = real.strip_prefix("/System/Volumes/Data").map_or(real.to_path_buf(), |p| Path::new("/").join(p));
    let mut parts = real.components().map(|c| c.as_os_str().to_string_lossy());
    let (Some(_root), Some(top)) = (parts.next(), parts.next()) else { return false };
    if top == "Volumes" {
        return true;
    }
    let (Some(_user), Some(first), second) = (parts.next(), parts.next(), parts.next()) else { return false };
    top == "Users"
        && (matches!(first.as_ref(), "Desktop" | "Documents" | "Downloads")
            || (first == "Library" && second.is_some_and(|s| matches!(s.as_ref(), "Mobile Documents" | "CloudStorage" | "Containers" | "Group Containers"))))
}

/// A folder this thread's tests take for one macOS asks about, since none of its own can be made.
#[cfg(test)]
pub(crate) mod protects {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};

    thread_local!(static HELD: RefCell<Option<PathBuf>> = const { RefCell::new(None) });

    pub struct Held;

    impl Drop for Held {
        fn drop(&mut self) {
            HELD.with(|h| *h.borrow_mut() = None);
        }
    }

    /// `folder` is one until what this gives back is dropped.
    pub fn folder(folder: &Path) -> Held {
        HELD.with(|h| *h.borrow_mut() = dunce::canonicalize(folder).ok());
        Held
    }

    pub fn holds(real: &Path) -> bool {
        HELD.with(|h| h.borrow().as_ref().is_some_and(|f| real.starts_with(f)))
    }
}

/// The part of the file at `path` that starts at `from`, up to `FILE_PART_BYTES` of it, or why it
/// can't be read, said to someone at another device. One where macOS asks first is read only for
/// someone who said to, knowing (`asked`): the prompt comes up on a machine they aren't at, and
/// the read waits on it there.
pub fn part(path: &Path, from: u64, asked: bool) -> Result<FilePart, String> {
    read_part(&readable(path, asked)?, from)
}

/// The file at `path` where its links lead, when it's one that may be read.
fn readable(path: &Path, asked: bool) -> Result<std::path::PathBuf, String> {
    let name = crate::util::file_name(path);
    let gone = || format!("{name} is gone from the machine it was on.");
    // A path written from another folder would be read from the server's.
    if !path.is_absolute() {
        return Err(gone());
    }
    let real = dunce::canonicalize(path).map_err(|_| gone())?;
    if asks_first(&real) && !asked {
        return Err(format!("{name} is in a folder macOS asks about before Codealong reads it, so it opens only on the machine it's on."));
    }
    // Looked up before it's opened: opening a pipe waits for whoever writes to it.
    if !std::fs::metadata(&real).map_err(|_| gone())?.is_file() {
        return Err(format!("{name} isn't a file."));
    }
    Ok(real)
}

fn read_part(real: &Path, from: u64) -> Result<FilePart, String> {
    let name = crate::util::file_name(real);
    let cant = |e: std::io::Error| format!("{name} couldn't be read: {e}.");
    let mut file = File::open(real).map_err(cant)?;
    let meta = file.metadata().map_err(cant)?;
    let changed = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64);
    file.seek(SeekFrom::Start(from)).map_err(cant)?;
    let mut bytes = Vec::new();
    file.take(FILE_PART_BYTES as u64).read_to_end(&mut bytes).map_err(cant)?;
    Ok(FilePart { data: data_encoding::BASE64.encode(&bytes), size: meta.len(), changed })
}

/// Top-level POSIX directories that identify a bare `/…` Markdown link as a local filesystem path
/// rather than a web application route like `/api/v1/users` or `/settings/profile`.
const POSIX_ROOTS: &[&str] = &[
    "Users",
    "home",
    "tmp",
    "private",
    "var",
    "opt",
    "Volumes",
    "Applications",
    "Library",
    "System",
    "etc",
    "usr",
    "mnt",
    "srv",
    "root",
    "run",
    "workspace",
    "workspaces",
    "data",
];

/// Local file paths linked in Markdown (`[label](</abs/path with spaces>)`, `[label](/Users/…)`,
/// `[label](~/…)`, `[label](file:///…)`), in first-appearance order without duplicates. Skips
/// fenced code blocks, inline code spans, and `![alt](…)` images. Used both when enriching an
/// agent reply's `Item::sent` for remote devices and when `transcript::cited_at` verifies a
/// `session-sent-file` request against the session's own record.
pub fn linked_files(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut fence: Option<(u8, usize)> = None;
    for line in text.lines() {
        if let Some(marker) = fence_marker(line) {
            match fence {
                None => {
                    fence = Some(marker);
                    continue;
                }
                Some((ch, len)) if marker.0 == ch && marker.1 >= len && line.trim_start().bytes().all(|b| b == ch || b.is_ascii_whitespace()) => {
                    fence = None;
                    continue;
                }
                Some(_) => {}
            }
        }
        if fence.is_some() {
            continue;
        }
        scan_line_links(line, &mut out);
    }
    out
}

/// The local pictures Markdown shows (`![alt](/full/path.png)`, `![alt](</a path.png>)`,
/// `![alt](file:///…)`), each a full path, in first-appearance order without duplicates: those the
/// windows draw in place and so ask the session's machine for by path (src/ui/Markdown.tsx `INLINE`,
/// src/filePaths.ts `localImagePath`), which another device may read of a reply. As they draw
/// them: a target is everything up to the first `)`, so a bare path may hold spaces, and one
/// written as a URL is the file its escapes spell; none in a code span or a code fence, but a
/// finished `carousel` fence's slides are drawn, and so read.
pub fn shown_pictures(text: &str) -> Vec<String> {
    pictures(text, picture_path)
}

/// The pictures Markdown shows, `path` reading the path of each that's of the kind asked for off
/// what it's written as.
fn pictures(text: &str, path: fn(&str) -> Option<String>) -> Vec<String> {
    let mut out = Vec::new();
    // The fence a line is in: how many backticks open it, and whether it's a carousel.
    let mut fence: Option<(usize, bool)> = None;
    let mut slides: Vec<&str> = Vec::new();
    for line in text.lines() {
        if let Some((ticks, carousel)) = fence {
            let trimmed = line.trim();
            if trimmed.len() >= ticks && trimmed.bytes().all(|b| b == b'`') {
                for slide in slides.drain(..) {
                    pictures_in_line(slide, path, &mut out);
                }
                fence = None;
            } else if carousel {
                slides.push(line);
            }
            continue;
        }
        let rest = line.trim_start();
        let ticks = rest.bytes().take_while(|&b| b == b'`').count();
        if ticks >= 3 {
            let lang = rest[ticks..].split_whitespace().next().unwrap_or("");
            fence = Some((ticks, lang.eq_ignore_ascii_case("carousel")));
            continue;
        }
        pictures_in_line(line, path, &mut out);
    }
    out
}

/// The pictures `pictures` finds in a line outside fences.
fn pictures_in_line(line: &str, path: fn(&str) -> Option<String>, out: &mut Vec<String>) {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'`' {
            let ticks = b[i..].iter().take_while(|&&c| c == b'`').count();
            i = skip_code_span(line, i + ticks, ticks);
            continue;
        }
        if line[i..].starts_with("![") {
            let label = &line[i + 2..];
            if let Some(close) = label.find(']') {
                let after = &label[close + 1..];
                if let Some(target) = after.strip_prefix('(').and_then(|t| t.find(')').filter(|&end| end > 0).map(|end| &t[..end])) {
                    if let Some(path) = path(target) {
                        if !out.contains(&path) {
                            out.push(path);
                        }
                    }
                    i += 2 + close + 1 + 1 + target.len() + 1;
                    continue;
                }
            }
        }
        i += line[i..].chars().next().map_or(1, char::len_utf8);
    }
}

/// A picture's target as the windows read it (src/filePaths.ts `localImagePath`): unwrapped from
/// `<…>`, without a quoted title, a `file://` URL's path, or a full path with its escapes spelled
/// out, when it names a picture.
fn picture_path(raw: &str) -> Option<String> {
    let unwrap = |s: &str| s.strip_prefix('<').and_then(|t| t.strip_suffix('>')).filter(|t| !t.is_empty()).map(str::to_string).unwrap_or_else(|| s.to_string());
    let target = unwrap(raw.trim());
    let target = unwrap(without_title(&target));
    let path = if target.get(..7).is_some_and(|h| h.eq_ignore_ascii_case("file://")) {
        local_file_path(&target)?
    } else if (target.starts_with('/') && !target.starts_with("//")) || is_windows_abs(&target) {
        // Spelled with escapes (`%20`) where the target is a URL; a `%` that starts none is a `%`.
        urlencoding::decode(&target).map_or(target.clone(), |d| d.into_owned())
    } else {
        return None;
    };
    crate::util::media_mime(Path::new(&path)).is_some_and(|m| m.starts_with("image/")).then_some(path)
}

/// A target without the quoted title after it (`/a.png "Before"`).
fn without_title(s: &str) -> &str {
    for quote in ['"', '\''] {
        if let Some(open) = s.strip_suffix(quote).and_then(|t| t.rfind(quote)) {
            let head = &s[..open];
            if head.ends_with(char::is_whitespace) {
                return head.trim_end();
            }
        }
    }
    s
}

fn fence_marker(line: &str) -> Option<(u8, usize)> {
    let trimmed = line.trim_start_matches([' ', '\t']);
    let bytes = trimmed.as_bytes();
    let ch = *bytes.first()?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let count = bytes.iter().take_while(|&&b| b == ch).count();
    (count >= 3).then_some((ch, count))
}

fn scan_line_links(line: &str, out: &mut Vec<String>) {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() {
            i += 1 + line[i + 1..].chars().next().map_or(0, char::len_utf8);
            continue;
        }
        if b[i] == b'`' {
            let ticks = b[i..].iter().take_while(|&&c| c == b'`').count();
            i = skip_code_span(line, i + ticks, ticks);
            continue;
        }
        if b[i] == b'!' && i + 1 < b.len() && b[i + 1] == b'[' {
            if let Some((_, len)) = parse_link(&line[i + 1..], true) {
                i += 1 + len;
                continue;
            }
        }
        if b[i] == b'[' {
            if let Some((target, len)) = parse_link(&line[i..], false) {
                if let Some(path) = local_file_path(target) {
                    if !out.contains(&path) {
                        out.push(path);
                    }
                }
                i += len;
                continue;
            }
        }
        i += line[i..].chars().next().map_or(1, char::len_utf8);
    }
}

fn skip_code_span(line: &str, start: usize, ticks: usize) -> usize {
    let b = line.as_bytes();
    let mut j = start;
    while j < b.len() {
        if b[j] == b'`' {
            let run = b[j..].iter().take_while(|&&c| c == b'`').count();
            if run == ticks {
                return j + run;
            }
            j += run;
            continue;
        }
        j += 1;
    }
    start
}

/// Parses `[label](<target> ...)` or `[label](target ...)` at the start of `s`, returning
/// `(raw_target, byte_len)`.
fn parse_link(s: &str, allow_empty_label: bool) -> Option<(&str, usize)> {
    let rest = s.strip_prefix('[')?;
    let close = rest.find(']')?;
    let label = &rest[..close];
    if (label.is_empty() && !allow_empty_label) || label.contains('[') {
        return None;
    }
    let after_open = rest[close + 1..].strip_prefix('(')?;
    let (target, end_in_after) = if let Some(inner) = after_open.strip_prefix('<') {
        let gt = inner.find('>')?;
        let close_paren = close_after_title(&inner[gt + 1..])?;
        (&inner[..gt], 1 + gt + 1 + close_paren + 1)
    } else {
        let (target, close_paren) = parse_bare_dest(after_open)?;
        (target, close_paren + 1)
    };
    Some((target, 1 + close + 1 + 1 + end_in_after))
}

/// Matches optional whitespace, an optional quoted title (`"..."` or `'...'`), optional
/// whitespace, and the closing `)` at the start of `s`, returning the byte offset of `)`.
/// Rejects unquoted trailing words so `[report](/tmp/report draft.pdf)` does not silently resolve
/// to `/tmp/report`.
fn close_after_title(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
        let quote = b[i];
        i += 1;
        let mut closed = false;
        while i < b.len() {
            if b[i] == b'\\' && i + 1 < b.len() {
                i += 1 + s[i + 1..].chars().next().map_or(0, char::len_utf8);
                continue;
            }
            if b[i] == quote {
                i += 1;
                closed = true;
                break;
            }
            if b[i] == b'\n' {
                return None;
            }
            i += 1;
        }
        if !closed {
            return None;
        }
        while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
            i += 1;
        }
    }
    (i < b.len() && b[i] == b')').then_some(i)
}

/// Parses a bare link destination (allowing balanced `(...)` in the destination) followed by
/// optional whitespace + quoted title + `)`. Rejects unquoted spaces and unbalanced `(`.
fn parse_bare_dest(s: &str) -> Option<(&str, usize)> {
    let b = s.as_bytes();
    let mut depth = 0usize;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'(' => depth += 1,
            b')' if depth == 0 => return (!s[..i].is_empty()).then_some((&s[..i], i)),
            b')' => depth -= 1,
            b' ' | b'\t' => {
                if depth > 0 || i == 0 {
                    return None;
                }
                let close = close_after_title(&s[i..])?;
                return Some((&s[..i], i + close));
            }
            b'\n' => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

fn is_line_anchor(frag: &str) -> bool {
    let s = frag.strip_prefix('L').or_else(|| frag.strip_prefix('l')).unwrap_or(frag);
    match s.split_once('-') {
        Some((a, b)) => {
            let b = b.strip_prefix('L').or_else(|| b.strip_prefix('l')).unwrap_or(b);
            !a.is_empty() && !b.is_empty() && a.bytes().all(|c| c.is_ascii_digit()) && b.bytes().all(|c| c.is_ascii_digit())
        }
        None => !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()),
    }
}

fn strip_line_suffix(path: &str, win: bool) -> &str {
    let min_prefix = if win { 3 } else { 1 };
    let Some((head, tail)) = path.rsplit_once(':') else { return path };
    if head.len() < min_prefix || tail.is_empty() || !tail.bytes().all(|c| c.is_ascii_digit()) {
        return path;
    }
    if let Some((head2, line)) = head.rsplit_once(':') {
        if head2.len() >= min_prefix && !line.is_empty() && line.bytes().all(|c| c.is_ascii_digit()) {
            return head2;
        }
    }
    head
}

fn is_windows_abs(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'/' || b[2] == b'\\')
}

/// Normalizes a Markdown link destination to an absolute local file path on this machine, or
/// `None` if it is a web URL, relative path, or non-filesystem root route.
pub fn local_file_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let unwrapped = trimmed.strip_prefix('<').and_then(|s| s.strip_suffix('>')).unwrap_or(trimmed);
    if unwrapped.is_empty() || unwrapped.len() > 2048 || unwrapped.contains('\n') {
        return None;
    }
    if unwrapped.get(..7).is_some_and(|h| h.eq_ignore_ascii_case("file://")) {
        let mut rest = &unwrapped[7..];
        if rest.get(..10).is_some_and(|h| h.eq_ignore_ascii_case("localhost/")) {
            rest = &rest[9..];
        }
        if !rest.starts_with('/') {
            return None;
        }
        if let Some((head, _)) = rest.split_once('#') {
            rest = head;
        }
        if let Some((head, _)) = rest.split_once('?') {
            rest = head;
        }
        let decoded = urlencoding::decode(rest).ok()?;
        let mut path = decoded.as_ref();
        if path.starts_with('/') && is_windows_abs(&path[1..]) {
            path = &path[1..];
        }
        let win = is_windows_abs(path);
        let path = strip_line_suffix(path, win);
        if path.is_empty() || path == "/" || path.len() > 1024 || path.contains('\n') {
            return None;
        }
        return Some(path.to_string());
    }

    let mut rest = unwrapped;
    if let Some((head, frag)) = rest.split_once('#') {
        if is_line_anchor(frag) {
            rest = head;
        }
    }
    let win = is_windows_abs(rest);
    if !win && rest.contains("//") {
        return None;
    }
    let path = strip_line_suffix(rest, win);
    if path.is_empty() || path.len() > 1024 {
        return None;
    }
    if win {
        return (path.len() > 3).then(|| path.to_string());
    }
    if let Some(under_home) = path.strip_prefix("~/") {
        let parts: Vec<&str> = under_home.split('/').collect();
        let named = parts.iter().filter(|p| !p.is_empty()).count();
        if named >= 1 && named + 1 >= parts.len() {
            return Some(crate::util::expand(path).to_string_lossy().into_owned());
        }
        return None;
    }
    if let Some(after_slash) = path.strip_prefix('/') {
        let parts: Vec<&str> = after_slash.split('/').collect();
        let named = parts.iter().filter(|p| !p.is_empty()).count();
        if named >= 2 && named + 1 >= parts.len() && POSIX_ROOTS.contains(&parts[0]) {
            return Some(path.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_asks_first_in_its_protected_places() {
        let _mac = os::AsIf::new(os::Os::MacOs);
        let asks = |p: &str| asks_first(Path::new(p));
        assert!(asks("/Users/me/Downloads/clip.mp4"));
        assert!(asks("/Users/me/Desktop/shot.png"));
        assert!(asks("/Users/me/Documents/northwind/after.png"));
        assert!(asks("/Users/me/Library/Mobile Documents/com~apple~CloudDocs/a.png"));
        assert!(asks("/Users/me/Library/Containers/com.example.atlas/Data/a.png"));
        assert!(asks("/Volumes/Atlas/renders/b.mov"));
        assert!(asks("/System/Volumes/Data/Users/me/Downloads/clip.mp4"));
        assert!(!asks("/System/Volumes/Data/private/tmp/clip.mp4"));
        assert!(!asks("/private/tmp/scratchpad/teaser.mp4"));
        assert!(!asks("/Users/me/Library/Application Support/Codealong/chats/videos/a.mp4"));
        assert!(!asks("/Users/me/projects/kestrel/Downloads/a.png"));
        assert!(!asks("/Users/me/DownloadsArchive/a.png"));
        assert!(!asks("/Users/me"));
        os::as_if(os::Os::Linux, || assert!(!asks("/Users/me/Downloads/clip.mp4")));
    }

    #[test]
    fn a_file_comes_a_part_at_a_time() {
        let dir = crate::fixtures::scratch("sent-file");
        let film = dir.join("teaser.mp4");
        let whole: Vec<u8> = (0..FILE_PART_BYTES + 10).map(|i| i as u8).collect();
        std::fs::write(&film, &whole).unwrap();
        let bytes = |p: &FilePart| data_encoding::BASE64.decode(p.data.as_bytes()).unwrap();
        let first = part(&film, 0, false).unwrap();
        let rest = part(&film, FILE_PART_BYTES as u64, false).unwrap();
        assert_eq!((first.size, bytes(&first).len(), bytes(&rest).len()), (whole.len() as u64, FILE_PART_BYTES, 10));
        assert!(first.changed > 0 && first.changed == rest.changed);
        assert_eq!([bytes(&first), bytes(&rest)].concat(), whole);
        // Past its end there's nothing, and it says how big it is all the same.
        let past = part(&film, whole.len() as u64 + 5, false).unwrap();
        assert_eq!((past.data.as_str(), past.size), ("", whole.len() as u64));
        std::fs::write(dir.join("empty.txt"), b"").unwrap();
        assert_eq!(part(&dir.join("empty.txt"), 0, false).unwrap().size, 0);

        assert_eq!(part(&dir.join("gone.png"), 0, false), Err("gone.png is gone from the machine it was on.".into()));
        assert_eq!(part(Path::new("shots/after.png"), 0, false), Err("after.png is gone from the machine it was on.".into()));
        assert!(part(&dir, 0, false).unwrap_err().ends_with(" isn't a file."));
    }

    #[test]
    fn linked_files_extracts_local_markdown_links_and_skips_code_images_and_routes() {
        let md = [
            "**[View the side-by-side comparison](</Users/me/Library/Application Support/Codealong/files/demo/brief (final).pdf>)**",
            "[Download datasets](</Users/me/Library/Application Support/Codealong/files/demo/datasets.zip> \"Datasets\")",
            "Duplicate [again](</Users/me/Library/Application Support/Codealong/files/demo/brief (final).pdf>).",
            "| Name | Link |",
            "| --- | --- |",
            "| Notes | [notes.md](file:///Users/me/My%20Docs/notes.md#L12) |",
            "| Code | [main.rs](/Users/me/projects/northwind/src/main.rs:42:7) |",
            "| Draft | [draft #2](</tmp/draft #2.pdf>) |",
            "| Home | [home guide](~/guides/setup.md) |",
            "| Unicode | [doc](/tmp/日本.pdf) and [accent](</tmp/aé.pdf> \"Data (v2)\") and [pct](file:///tmp/100%.pdf) |",
            "| Balanced | [page](/Users/me/app/(auth)/page.tsx#L10) |",
            "Backslash before multibyte must not panic: C:\\日本語 and [after](/tmp/after.txt).",
            "Ignored: ![inline](/Users/me/shot.png) [web](https://example.com/a.pdf) [route](/api/v1/users) [rel](docs/日本語.md) [unquoted](/tmp/report draft.pdf) `[code](/tmp/in-code.pdf)`",
            "```markdown",
            "[fenced](/tmp/in-fence.pdf)",
            "```",
            "- List item with indented fenced example:",
            "    ```markdown",
            "    [indented-fenced](/tmp/in-indented-fence.pdf)",
            "    ```",
            "After fence: [ok](/var/log/report.txt)",
        ]
        .join("\n");

        let home_guide = crate::util::expand("~/guides/setup.md").to_string_lossy().into_owned();
        assert_eq!(
            linked_files(&md),
            vec![
                "/Users/me/Library/Application Support/Codealong/files/demo/brief (final).pdf",
                "/Users/me/Library/Application Support/Codealong/files/demo/datasets.zip",
                "/Users/me/My Docs/notes.md",
                "/Users/me/projects/northwind/src/main.rs",
                "/tmp/draft #2.pdf",
                home_guide.as_str(),
                "/tmp/日本.pdf",
                "/tmp/aé.pdf",
                "/tmp/100%.pdf",
                "/Users/me/app/(auth)/page.tsx",
                "/tmp/after.txt",
                "/var/log/report.txt",
            ]
        );
    }

    #[test]
    fn shown_pictures_are_those_a_window_draws_and_asks_for() {
        let files = "/Users/me/Library/Application Support/Codealong/files";
        let md = [
            format!("[**Open the interactive mockup**](<{files}/Team.html>)"),
            format!("![Team channel](<{files}/Team-Channel.png>)"),
            // A bare target may hold spaces, as the window reads one: up to the first `)`.
            format!("![Bare]({files}/Team Setup.png) and ![titled]({files}/Team Titled.png \"In light\")"),
            "![](/Users/me/Library/Application%20Support/Codealong/files/Team-DM.png 'In the dark')".to_string(),
            format!("![again](<{files}/Team-Channel.png>) ![web](https://example.com/a.png) ![rel](shots/a.png) ![page]({files}/Team.html)"),
            "![url](file:///tmp/kestrel%20after.png) `![code](/tmp/in-code.png)` ![root](/before.png)".to_string(),
            "```".to_string(),
            "![fenced](/tmp/in-fence.png)".to_string(),
            "```".to_string(),
            // A finished carousel's slides are drawn; an unfinished one is code as it's written.
            "````carousel".to_string(),
            "![Light](/tmp/kestrel/light.png)".to_string(),
            "<!-- slide -->".to_string(),
            "![Dark](/tmp/kestrel/dark.png)".to_string(),
            "````".to_string(),
            "```carousel".to_string(),
            "![Streaming](/tmp/kestrel/streaming.png)".to_string(),
        ]
        .join("\n");
        assert_eq!(
            shown_pictures(&md),
            vec![
                format!("{files}/Team-Channel.png"),
                format!("{files}/Team Setup.png"),
                format!("{files}/Team Titled.png"),
                format!("{files}/Team-DM.png"),
                "/tmp/kestrel after.png".to_string(),
                "/before.png".to_string(),
                "/tmp/kestrel/light.png".to_string(),
                "/tmp/kestrel/dark.png".to_string(),
            ]
        );
        assert_eq!(linked_files(&md), vec![format!("{files}/Team.html")]);
    }
}
