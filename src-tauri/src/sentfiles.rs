//! The pictures, films and recordings a session sent you (Claude Code's `SendUserFile`), served to
//! the windows at `codealong-file://localhost/<the full path, percent-encoded>` so a conversation
//! shows them in place (src/ui/SentFiles.tsx). Only a file whose name says it's one of those
//! (`mime`, which src/sentFiles.ts `mediaKind` mirrors), and whose links lead to one too, is read,
//! so nothing else on the machine can be read through it; every other file a session sends stays a
//! link that opens it in its app.
//!
//! A file where macOS asks before Codealong reads it (`asks_first`) is served only once you've
//! asked for it (`?asked=1`), so a conversation scrolled past never brings up the prompt. A window
//! learns which files those are, and which are gone, from `states`, which only looks each up.
//!
//! WebKit asks for a film a range of bytes at a time: two bytes first, then a few here and there
//! as it reads the film's index, a dozen asks before it can show a frame (macOS 26.6, an offscreen
//! WKWebView, 2026-11-16). Each answered with the whole file it still plays, but reads all of a
//! long film for every ask. So a request with a range is answered with that part, at most `PART`
//! of it (WebKit asks on for the rest), and a picture, asked for without one, whole.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::http::{header, Response, StatusCode};

use codealong_engine::sentfile::asks_first;

/// The most of a file one ranged request is answered with.
const PART: u64 = 4 << 20;

/// What a file is served as, by its name; `None` for anything that isn't a picture, a film or a
/// recording a window can show, which isn't served at all.
pub use crate::util::media_mime as mime;

/// The file a request names: the full path its URL carries, percent-encoded as one piece.
fn requested(path: &str) -> Option<PathBuf> {
    let decoded = urlencoding::decode(path.strip_prefix('/')?).ok()?;
    let path = PathBuf::from(decoded.into_owned());
    path.is_absolute().then_some(path)
}

/// What a window can do with a file a session sent you, found by looking it up, never reading it,
/// which macOS doesn't hold (held.rs).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "SentState"))]
#[serde(rename_all = "camelCase")]
pub enum State {
    /// Show it.
    Here,
    /// Show it once you ask: macOS asks before it can be read (`asks_first`).
    AsksFirst,
    /// Name it alone: it isn't there, isn't a file, or isn't a picture, film or recording once its
    /// links are followed.
    Gone,
}

/// Where a file is once its links are followed, and that it's a picture, film or recording both
/// as named and there.
fn real_media(path: &Path) -> Option<PathBuf> {
    mime(path)?;
    let real = dunce::canonicalize(path).ok()?;
    mime(&real)?;
    Some(real)
}

fn state(path: &str) -> State {
    let path = Path::new(path);
    match path.is_absolute().then(|| real_media(path)).flatten() {
        Some(real) if std::fs::metadata(&real).is_ok_and(|m| m.is_file()) => if asks_first(&real) { State::AsksFirst } else { State::Here },
        _ => State::Gone,
    }
}

/// `state` for each of `paths`, in their order.
pub fn states(paths: &[String]) -> Vec<State> {
    paths.iter().map(|p| state(p)).collect()
}

/// What a `Range` header asks of a file `len` bytes long.
#[derive(Debug, PartialEq)]
enum Asked {
    /// All of it: no range, one that can't be read, or several at once, which a server may
    /// answer with the whole file.
    Whole,
    /// From the first byte to the last, both included, already cut to `PART`.
    Part(u64, u64),
    /// A range that starts past its end.
    Past,
}

fn asked(range: Option<&str>, len: u64) -> Asked {
    let Some(spec) = range.and_then(|r| r.trim().strip_prefix("bytes=")) else { return Asked::Whole };
    if spec.contains(',') || len == 0 {
        return Asked::Whole;
    }
    let Some((from, to)) = spec.split_once('-') else { return Asked::Whole };
    let (from, to) = (from.trim(), to.trim());
    let (first, last) = if from.is_empty() {
        // The last `to` bytes.
        let Ok(n) = to.parse::<u64>() else { return Asked::Whole };
        if n == 0 {
            return Asked::Past;
        }
        (len.saturating_sub(n), len - 1)
    } else {
        let Ok(first) = from.parse::<u64>() else { return Asked::Whole };
        let last = if to.is_empty() {
            len - 1
        } else {
            match to.parse::<u64>() {
                Ok(last) if last >= first => last.min(len - 1),
                _ => return Asked::Whole,
            }
        };
        if first >= len {
            return Asked::Past;
        }
        (first, last)
    };
    Asked::Part(first, last.min(first + PART - 1))
}

/// Serves one request, on a thread of its own: a read on a slow volume shouldn't hold the others.
pub fn serve(request: tauri::http::Request<Vec<u8>>, responder: tauri::UriSchemeResponder) {
    let path = request.uri().path().to_string();
    let you_asked = request.uri().query().is_some_and(|q| q.split('&').any(|p| p == "asked=1"));
    let range = request.headers().get(header::RANGE).and_then(|v| v.to_str().ok()).map(String::from);
    std::thread::spawn(move || {
        let response = respond(&path, you_asked, range.as_deref()).unwrap_or_else(|status| status_only(status));
        responder.respond(response);
    });
}

fn respond(path: &str, you_asked: bool, range: Option<&str>) -> Result<Response<Vec<u8>>, StatusCode> {
    let path = requested(path).ok_or(StatusCode::BAD_REQUEST)?;
    mime(&path).ok_or(StatusCode::FORBIDDEN)?;
    let real = match dunce::canonicalize(&path) {
        Ok(real) => real,
        Err(_) => return Err(StatusCode::NOT_FOUND),
    };
    let mime = mime(&real).ok_or(StatusCode::FORBIDDEN)?;
    if asks_first(&real) && !you_asked {
        return Err(StatusCode::FORBIDDEN);
    }
    answer(&real, mime, range, Response::builder())
}

/// The file at `real`, or the part of it `range` asks for, on `built`, which has any headers of
/// its asker's own.
pub(crate) fn answer(real: &Path, mime: &str, range: Option<&str>, built: tauri::http::response::Builder) -> Result<Response<Vec<u8>>, StatusCode> {
    let mut file = File::open(real).map_err(|_| StatusCode::NOT_FOUND)?;
    let meta = file.metadata().map_err(|_| StatusCode::NOT_FOUND)?;
    if !meta.is_file() {
        return Err(StatusCode::NOT_FOUND);
    }
    let len = meta.len();
    let built = built
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        // An agent often sends a file again once it's changed it, under the same name.
        .header(header::CACHE_CONTROL, "no-cache");
    let built = match asked(range, len) {
        Asked::Whole => {
            let mut body = Vec::with_capacity(len as usize);
            file.read_to_end(&mut body).map_err(|_| StatusCode::NOT_FOUND)?;
            built.header(header::CONTENT_LENGTH, body.len()).body(body)
        }
        Asked::Part(first, last) => {
            let mut body = vec![0; (last - first + 1) as usize];
            file.seek(SeekFrom::Start(first)).and_then(|_| file.read_exact(&mut body)).map_err(|_| StatusCode::NOT_FOUND)?;
            built
                .status(StatusCode::PARTIAL_CONTENT)
                .header(header::CONTENT_RANGE, format!("bytes {first}-{last}/{len}"))
                .header(header::CONTENT_LENGTH, body.len())
                .body(body)
        }
        Asked::Past => built.status(StatusCode::RANGE_NOT_SATISFIABLE).header(header::CONTENT_RANGE, format!("bytes */{len}")).body(Vec::new()),
    };
    built.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

/// What a file's text reads as, for the file preview (`read_text`).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FileText {
    /// Its contents, UTF-8: the first `TEXT_MAX` bytes of a longer one, `clipped`.
    Text { text: String, clipped: bool },
    /// It isn't text.
    Binary,
    /// macOS asks before Codealong reads this folder (`asks_first`); ask again once you've clicked
    /// to show it.
    AsksFirst,
}

/// The most of a file the preview reads as text: past it a window is slow to lay it out.
const TEXT_MAX: u64 = 2 << 20;

/// The most of a PDF the preview reads into a window at once (matches `PDF_MAX_BYTES` in
/// src/pdf.ts): past it, opening it in a PDF app is quicker and keeps the window light.
const PDF_MAX: u64 = 64 << 20;

/// Reads a file on this machine as text, for a window to preview (src/ui/filePreview/). Any file
/// you open: only the app's own windows can ask (no page in a frame can, dashpage.rs), and only
/// for one you clicked. One where macOS asks first waits until `you_asked`.
pub fn read_text(path: &Path, you_asked: bool) -> Result<FileText, String> {
    if !path.is_absolute() {
        return Err("Only a full path on this machine can be previewed.".into());
    }
    let name = crate::util::file_name(path);
    let gone = |_| format!("{name} isn’t on this machine any more.");
    let real = dunce::canonicalize(path).map_err(gone)?;
    // Looked up before it's opened: opening a pipe waits for whoever writes to it.
    if !std::fs::metadata(&real).map_err(gone)?.is_file() {
        return Err(format!("{name} isn’t a file."));
    }
    if asks_first(&real) && !you_asked {
        return Ok(FileText::AsksFirst);
    }
    let cant = |e: std::io::Error| format!("Couldn’t read {name}: {e}");
    let mut bytes = Vec::new();
    File::open(&real).map_err(cant)?.take(TEXT_MAX + 1).read_to_end(&mut bytes).map_err(cant)?;
    let clipped = bytes.len() as u64 > TEXT_MAX;
    bytes.truncate(TEXT_MAX as usize);
    Ok(text_of(bytes, clipped))
}

/// Reads a PDF on this machine as bytes, for a window to preview (src/ui/filePreview/PdfView.tsx).
/// Any PDF you open: only the app's own windows can ask (no page in a frame can, dashpage.rs),
/// and only for one you clicked. One where macOS asks first waits until `you_asked`.
pub fn read_pdf(path: &Path, you_asked: bool) -> Result<Vec<u8>, String> {
    read_pdf_with(path, you_asked, PDF_MAX, asks_first)
}

fn read_pdf_with(path: &Path, you_asked: bool, limit: u64, protected: impl FnOnce(&Path) -> bool) -> Result<Vec<u8>, String> {
    if !path.is_absolute() {
        return Err("Only a full path on this machine can be previewed.".into());
    }
    let name = crate::util::file_name(path);
    let gone = |_| format!("{name} isn’t on this machine any more.");
    let real = dunce::canonicalize(path).map_err(gone)?;
    // Looked up before it's opened: opening a pipe waits for whoever writes to it.
    let meta = std::fs::metadata(&real).map_err(gone)?;
    if !meta.is_file() {
        return Err(format!("{name} isn’t a file."));
    }
    if protected(&real) && !you_asked {
        return Err("macOS asks before Codealong reads it.".into());
    }
    if meta.len() > limit {
        return Err(format!("{name} is too large to preview here. Open it in an app that can."));
    }
    let cant = |e: std::io::Error| format!("Couldn’t read {name}: {e}");
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    File::open(&real).map_err(cant)?.take(limit + 1).read_to_end(&mut bytes).map_err(cant)?;
    if bytes.len() as u64 > limit {
        return Err(format!("{name} is too large to preview here. Open it in an app that can."));
    }
    Ok(bytes)
}

/// Bytes as text, where they're UTF-8: the last character of a `clipped` file may be cut.
fn text_of(mut bytes: Vec<u8>, clipped: bool) -> FileText {
    if bytes.contains(&0) {
        return FileText::Binary;
    }
    if let Err(e) = std::str::from_utf8(&bytes) {
        if !clipped || e.error_len().is_some() {
            return FileText::Binary;
        }
        bytes.truncate(e.valid_up_to());
    }
    String::from_utf8(bytes).map_or(FileText::Binary, |text| FileText::Text { text, clipped })
}

/// Copies `files` into `folder`, each under its own name, or that with a number where the name is
/// taken, as the Finder does; where each went.
pub fn save_in(folder: &Path, files: &[String]) -> Result<Vec<PathBuf>, String> {
    let mut saved = Vec::new();
    for file in files.iter().map(Path::new) {
        let name = crate::util::file_name(file);
        let cant = |e: std::io::Error| format!("Couldn’t save {name}: {e}");
        let mut from = File::open(file).map_err(cant)?;
        let (to, mut into) = (1..1000)
            .find_map(|n| {
                let to = folder.join(numbered(&name, n));
                match File::create_new(&to) {
                    Ok(f) => Some(Ok((to, f))),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
                    Err(e) => Some(Err(cant(e))),
                }
            })
            .unwrap_or_else(|| Err(format!("There are too many copies of {name} there already.")))?;
        if let Err(e) = std::io::copy(&mut from, &mut into) {
            drop(into);
            // Half a file under its own name would pass for the whole of it.
            let _ = std::fs::remove_file(&to);
            return Err(cant(e));
        }
        saved.push(to);
    }
    Ok(saved)
}

/// `plan.pdf` the first time, `plan 2.pdf` the second.
fn numbered(name: &str, n: u32) -> String {
    if n == 1 {
        return name.to_string();
    }
    match name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()) {
        Some((stem, ext)) => format!("{stem} {n}.{ext}"),
        None => format!("{name} {n}"),
    }
}

pub(crate) fn status_only(status: StatusCode) -> Response<Vec<u8>> {
    let mut r = Response::new(Vec::new());
    *r.status_mut() = status;
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_films_and_recordings_are_served() {
        assert_eq!(mime(Path::new("/tmp/teaser.MP4")), Some("video/mp4"));
        assert_eq!(mime(Path::new("/tmp/shot.jpeg")), Some("image/jpeg"));
        assert_eq!(mime(Path::new("/tmp/voice.m4a")), Some("audio/mp4"));
        assert_eq!(mime(Path::new("/Users/me/.ssh/id_ed25519")), None);
        assert_eq!(mime(Path::new("/Users/me/notes.md")), None);
        assert_eq!(mime(Path::new("/Users/me/logo.svg")), None);
    }

    #[test]
    fn a_request_names_a_full_path() {
        assert_eq!(requested("/%2FUsers%2Fme%2Fsome%20film.mp4"), Some(PathBuf::from("/Users/me/some film.mp4")));
        assert_eq!(requested("/shots%2Fafter.png"), None);
        assert_eq!(requested(""), None);
    }

    #[test]
    fn ranges_are_read_as_webkit_asks_them() {
        assert_eq!(asked(None, 100), Asked::Whole);
        // WebKit's first ask of a film.
        assert_eq!(asked(Some("bytes=0-1"), 100), Asked::Part(0, 1));
        assert_eq!(asked(Some("bytes=10-"), 100), Asked::Part(10, 99));
        assert_eq!(asked(Some("bytes=90-500"), 100), Asked::Part(90, 99));
        assert_eq!(asked(Some("bytes=-30"), 100), Asked::Part(70, 99));
        assert_eq!(asked(Some("bytes=-300"), 100), Asked::Part(0, 99));
        assert_eq!(asked(Some("bytes=100-"), 100), Asked::Past);
        assert_eq!(asked(Some("bytes=-0"), 100), Asked::Past);
        assert_eq!(asked(Some("bytes=5-2"), 100), Asked::Whole);
        assert_eq!(asked(Some("bytes=0-1,5-6"), 100), Asked::Whole);
        assert_eq!(asked(Some("items=0-1"), 100), Asked::Whole);
        assert_eq!(asked(Some("bytes=0-1"), 0), Asked::Whole);
    }

    #[test]
    fn a_long_film_comes_in_parts() {
        let len = 100 * PART;
        assert_eq!(asked(Some("bytes=0-"), len), Asked::Part(0, PART - 1));
        assert_eq!(asked(Some(&format!("bytes={PART}-")), len), Asked::Part(PART, 2 * PART - 1));
    }

    #[test]
    fn a_file_is_answered_in_part_or_whole() {
        let dir = std::env::temp_dir().join(format!("codealong-sentfiles-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let film = dir.join("teaser.mp4");
        std::fs::write(&film, b"0123456789").unwrap();
        let url = format!("/{}", urlencoding::encode(film.to_str().unwrap()));

        let part = respond(&url, false, Some("bytes=2-5")).unwrap();
        assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(part.headers()[header::CONTENT_RANGE], "bytes 2-5/10");
        assert_eq!(part.headers()[header::CONTENT_TYPE], "video/mp4");
        assert_eq!(part.body(), b"2345");

        let whole = respond(&url, false, None).unwrap();
        assert_eq!(whole.status(), StatusCode::OK);
        assert_eq!(whole.body(), b"0123456789");

        assert_eq!(respond(&url, false, Some("bytes=10-")).unwrap().status(), StatusCode::RANGE_NOT_SATISFIABLE);

        let notes = dir.join("notes.txt");
        std::fs::write(&notes, b"secret").unwrap();
        assert_eq!(respond(&format!("/{}", urlencoding::encode(notes.to_str().unwrap())), false, None).unwrap_err(), StatusCode::FORBIDDEN);
        let gone = format!("/{}", urlencoding::encode(dir.join("gone.png").to_str().unwrap()));
        assert_eq!(respond(&gone, false, None).unwrap_err(), StatusCode::NOT_FOUND);

        // A link named as a picture to a file that isn't one is neither shown nor served.
        let link = dir.join("preview.png");
        crate::os::files::symlink(&notes, &link).unwrap();
        assert_eq!(respond(&format!("/{}", urlencoding::encode(link.to_str().unwrap())), false, None).unwrap_err(), StatusCode::FORBIDDEN);
        let states = states(&[film.to_str().unwrap().into(), link.to_str().unwrap().into(), notes.to_str().unwrap().into(), dir.join("gone.png").to_str().unwrap().into(), "shots/after.png".into()]);
        assert_eq!(states, [State::Here, State::Gone, State::Gone, State::Gone, State::Gone]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_reads_as_text_or_says_it_isnt() {
        let dir = std::env::temp_dir().join(format!("codealong-textread-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let read = |name: &str, bytes: &[u8]| {
            std::fs::write(dir.join(name), bytes).unwrap();
            read_text(&dir.join(name), false)
        };
        assert_eq!(read("rooms.json", b"{}"), Ok(FileText::Text { text: "{}".into(), clipped: false }));
        assert_eq!(read("model.glb", b"glTF\0\x02"), Ok(FileText::Binary));
        assert_eq!(read("latin.txt", b"caf\xe9 au lait"), Ok(FileText::Binary));
        // Cut in the middle of a character, it's text up to there.
        assert_eq!(text_of("né".as_bytes()[..2].to_vec(), true), FileText::Text { text: "n".into(), clipped: true });
        let long = vec![b'a'; TEXT_MAX as usize + 10];
        assert!(matches!(read("long.log", &long), Ok(FileText::Text { text, clipped: true }) if text.len() == TEXT_MAX as usize));
        assert!(read_text(Path::new("relative.md"), false).is_err());
        assert!(read_text(&dir.join("missing.md"), false).is_err());
        assert!(read_text(&dir, false).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_pdf_reads_as_bytes_within_its_limit() {
        let dir = std::env::temp_dir().join(format!("codealong-pdfread-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pdf = dir.join("brief.pdf");
        std::fs::write(&pdf, b"%PDF-1.4\nhello").unwrap();
        assert_eq!(read_pdf_with(&pdf, false, 64, |_| false).unwrap(), b"%PDF-1.4\nhello");
        assert!(read_pdf_with(&pdf, false, 64, |_| true).unwrap_err().contains("macOS asks"));
        assert_eq!(read_pdf_with(&pdf, true, 64, |_| true).unwrap(), b"%PDF-1.4\nhello");
        assert!(read_pdf_with(&pdf, false, 8, |_| false).unwrap_err().contains("too large"));
        assert!(read_pdf(Path::new("relative.pdf"), false).is_err());
        assert!(read_pdf(&dir.join("missing.pdf"), false).is_err());
        assert!(read_pdf(&dir, false).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_copy_never_replaces_whats_there() {
        let dir = std::env::temp_dir().join(format!("codealong-savecopy-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("to")).unwrap();
        std::fs::write(dir.join("plan.pdf"), "new").unwrap();
        std::fs::write(dir.join("to/plan.pdf"), "yours").unwrap();
        let from = dir.join("plan.pdf").to_string_lossy().into_owned();
        assert_eq!(save_in(&dir.join("to"), &[from.clone(), from]).unwrap(), [dir.join("to/plan 2.pdf"), dir.join("to/plan 3.pdf")]);
        assert_eq!(std::fs::read_to_string(dir.join("to/plan.pdf")).unwrap(), "yours");
        assert_eq!(std::fs::read_to_string(dir.join("to/plan 2.pdf")).unwrap(), "new");
        assert!(save_in(&dir.join("to"), &[dir.join("gone.txt").to_string_lossy().into_owned()]).is_err());
        assert_eq!((numbered("LICENSE", 2), numbered(".env", 2), numbered("a.tar.gz", 2)), ("LICENSE 2".into(), ".env 2".into(), "a.tar 2.gz".into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
