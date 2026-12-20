//! The files a local HTML preview loads. The viewing device can ask by name, but it can't
//! decide which files are shared. Check the page from the conversation on every read, and
//! leave script execution and movie buffering to the viewer.

use std::io::Read;
use std::path::{Path, PathBuf};

use codealong_peer::api::FilePart;
use cssparser::{Parser, Token};
use dom_query::Document;
use url::Url;

const REFUSED: &str = "That HTML page doesn't share that file.";

pub(crate) fn asset(page: &Path, name: &str, from: u64) -> Result<FilePart, String> {
    if !is_page(page) || !local(name) {
        return Err(REFUSED.into());
    }
    let real = super::readable(page)?;
    let root = real.parent().ok_or(REFUSED)?;
    // A link to a page somewhere else must not offer its neighbours too.
    if !is_page(&real) || page.parent().and_then(|p| dunce::canonicalize(p).ok()).as_deref() != Some(root) {
        return Err(REFUSED.into());
    }
    let html = text(&real, 8 << 20).ok_or(REFUSED)?;
    if !references(&Document::from(html), root, name) {
        return Err(REFUSED.into());
    }
    super::read_part(&inside(root, name).ok_or(REFUSED)?, from)
}

fn is_page(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm"))
}

/// Only web assets. Check the decoded components even on a machine where a backslash
/// or a drive letter wouldn't mean anything.
fn local(name: &str) -> bool {
    if name.len() > 2048 || name.contains(['\\', ':', '\0']) || name.split('/').any(|p| p.is_empty() || p.starts_with('.')) {
        return false;
    }
    let path = Path::new(name);
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
    crate::util::media_mime(path).is_some() || matches!(ext.as_str(), "css" | "js" | "mjs" | "svg" | "ico" | "woff" | "woff2" | "otf" | "ttf" | "vtt" | "ogg")
}

/// Even a file symlinked inside the folder could have another extension, or be hidden.
fn inside(root: &Path, name: &str) -> Option<PathBuf> {
    if !local(name) {
        return None;
    }
    let path = root.join(name);
    super::readable(&path).ok().filter(|real| *real == path)
}

/// Bound the work to check a reference even if the page has a film embedded in it.
fn text(path: &Path, limit: u64) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > limit {
        return None;
    }
    let mut text = String::new();
    file.take(limit + 1).read_to_string(&mut text).ok()?;
    (text.len() <= limit as usize).then_some(text)
}

/// Resolve URLs as the viewer does. A stylesheet may use ../ to get back to the page's
/// folder, but nothing outside that folder names a file here.
fn relative(base: &Url, raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 4096 || raw.starts_with(['/', '#', '?']) || raw.contains('\\') || Url::parse(raw).is_ok() {
        return None;
    }
    let url = base.join(raw).ok()?;
    let name = url.path().strip_prefix("/page/")?;
    let decoded = urlencoding::decode(name).ok()?;
    local(&decoded).then(|| decoded.into_owned())
}

fn references(doc: &Document, root: &Path, name: &str) -> bool {
    let base = Url::parse("https://preview.invalid/page/").unwrap();
    let matches = |s: &str| relative(&base, s).as_deref() == Some(name);
    for (selector, attribute) in [
        ("img, video, audio, source, track, script", "src"),
        ("video", "poster"),
        ("link, image, use", "href"),
    ] {
        if doc.select(selector).iter().filter_map(|e| e.attr(attribute)).any(|s| matches(&s)) {
            return true;
        }
    }
    for set in doc.select("img[srcset], source[srcset]").iter().filter_map(|e| e.attr("srcset")) {
        if set.split(',').filter_map(|s| s.split_ascii_whitespace().next()).any(matches) {
            return true;
        }
    }
    let mut inline = doc.select("[style]").iter().filter_map(|e| e.attr("style")).chain(doc.select("style").iter().map(|e| e.text()));
    if inline.any(|css| css_names(&mut Parser::new(&css), &base, name)) {
        return true;
    }
    doc.select("link[rel~=stylesheet]").iter().filter_map(|e| e.attr("href")).take(16).any(|href| {
        let Some(sheet) = relative(&base, &href).filter(|s| s.to_ascii_lowercase().ends_with(".css")) else { return false };
        let Some(css) = inside(root, &sheet).and_then(|p| text(&p, 1 << 20)) else { return false };
        let mut parser = Parser::new(&css);
        css_names(&mut parser, &base.join(href.trim()).unwrap(), name)
    })
}

fn css_names(input: &mut Parser<'_>, base: &Url, name: &str) -> bool {
    while !input.is_exhausted() {
        if let Ok(raw) = input.try_parse(|i| i.expect_url()) {
            if relative(base, &raw).as_deref() == Some(name) {
                return true;
            }
            continue;
        }
        if let Ok(Token::CurlyBracketBlock | Token::ParenthesisBlock | Token::Function(_)) = input.next() {
            let mut found = false;
            let _ = input.parse_nested_block::<_, _, ()>(|inner| {
                found = css_names(inner, base, name);
                Ok(())
            });
            if found {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_shares_the_media_and_styles_it_uses_in_its_own_folder() {
        let dir = crate::fixtures::scratch("preview-media");
        let page = dir.join("index.HTM");
        std::fs::create_dir_all(dir.join("cuts")).unwrap();
        std::fs::write(&page, r#"<link rel="stylesheet" href="cuts/look.css">
            <style>div { background-image: url('wall.png') }</style>
            <img src="./logo&amp;mark.svg" srcset="small.png 1x, large.png 2x">
            <video poster="poster.jpg"><source src="cuts/take%201.mp4?v=2#t=1"></video>
            <script src="play.js"></script>"#).unwrap();
        std::fs::write(dir.join("cuts/look.css"), "@font-face {src:url(../title.woff2)}").unwrap();
        for name in ["logo&mark.svg", "small.png", "large.png", "poster.jpg", "cuts/take 1.mp4", "wall.png", "play.js", "title.woff2"] {
            std::fs::write(dir.join(name), b"abcdef").unwrap();
            let got = asset(&page, name, 2).unwrap();
            assert_eq!(got.size, 6);
            assert_eq!(data_encoding::BASE64.decode(got.data.as_bytes()).unwrap(), b"cdef", "{name}");
        }
        assert_eq!(asset(&page, "cuts/look.css", 0).unwrap().size, 36);
    }

    #[test]
    fn a_page_cannot_share_other_files_or_follow_links_out() {
        let dir = crate::fixtures::scratch("preview-scope");
        let root = dir.join("web");
        std::fs::create_dir_all(&root).unwrap();
        let page = root.join("index.html");
        std::fs::write(&page, r#"<img src="../away.png"><img src="link.png"><img src=".hidden.png">
            <img src="notes.txt"><img src="https://example.org/off.png"><img src="//example.org/off.png">
            <img src="file:///off.png"><!-- <img src="unused.png"> --><a href="unused.png">link</a>"#).unwrap();
        std::fs::write(dir.join("away.png"), "away").unwrap();
        for file in ["unused.png", "away.png", ".hidden.png", "notes.txt", "off.png"] {
            std::fs::write(root.join(file), "unshared").unwrap();
            assert!(asset(&page, file, 0).is_err(), "{file}");
        }
        if crate::os::files::symlink(dir.join("away.png"), root.join("link.png")).is_ok() {
            assert!(asset(&page, "link.png", 0).is_err());
        }
        for name in ["../away.png", "/away.png", r"..\away.png", "C:/away.png", "x/../../away.png", "x/.hidden/a.js"] {
            assert!(!local(name));
        }
        assert!(asset(&root.join("notes.txt"), "unused.png", 0).is_err());
    }
}
