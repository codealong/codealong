//! The pictures a PR's description shows from a file in a repo on GitHub:
//! `https://github.com/<owner>/<name>/blob/<ref>/<path>?raw=true`, as an agent writes screenshots it
//! committed, or the same file on raw.githubusercontent.com. In a private repo GitHub gives one
//! only to a browser that's signed in, which Codealong's windows aren't, and answers them 404; so a
//! window that couldn't load one asks here (src/ui/prPictures.ts), where it's read as `gh` is
//! signed in and kept among the kept images (attachments.rs), which the windows show. Pictures
//! dropped into a PR on GitHub need none of this: their addresses come signed in its `bodyHTML`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use anyhow::{anyhow, Result};

use crate::attachments;
use crate::prdiff::from_github;

/// How many ways a ref is told from the path after it (`Named::ways`), each a request.
const WAYS: usize = 4;

/// A file in a repo, as its address on GitHub names it.
#[derive(Debug, PartialEq)]
struct Named {
    /// `owner/name`.
    slug: String,
    /// The ref, then the path, by their slashes: a branch's name can have some of its own, and the
    /// address doesn't say where it ends.
    parts: Vec<String>,
}

impl Named {
    fn of(url: &str) -> Option<Named> {
        let url = url.split(['?', '#']).next()?;
        let site = url.strip_prefix("https://github.com/");
        let mut parts = Vec::new();
        for part in site.or_else(|| url.strip_prefix("https://raw.githubusercontent.com/"))?.split('/') {
            let part = urlencoding::decode(part).ok()?.into_owned();
            // Nothing that would name another file, or another request, once it's asked for.
            if part.is_empty() || part == "." || part == ".." || part.contains(['/', '\\']) {
                return None;
            }
            parts.push(part);
        }
        let name = |s: &String| s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
        if parts.len() < 2 || !parts[..2].iter().all(name) {
            return None;
        }
        let slug = parts.drain(..2).collect::<Vec<_>>().join("/");
        if site.is_some() && !["blob", "raw"].contains(&parts.first()?.as_str()) {
            return None;
        }
        parts.drain(..usize::from(site.is_some()));
        (parts.len() >= 2).then_some(Named { slug, parts })
    }

    /// Whether it's the file as of a commit, which never changes.
    fn at_commit(&self) -> bool {
        self.parts[0].len() == 40 && self.parts[0].bytes().all(|b| b.is_ascii_hexdigit())
    }

    /// The path and ref it may be, the shortest ref first.
    fn ways(&self) -> Vec<(String, String)> {
        // `refs/heads/<branch>`, as GitHub's own raw links write it.
        let from = if self.parts[0] == "refs" { 3 } else { 1 };
        let most = if self.at_commit() { 1 } else { WAYS };
        (from..self.parts.len()).take(most).map(|n| (self.parts[n..].join("/"), self.parts[..n].join("/"))).collect()
    }
}

/// Reads the picture at `url` (`read`: a repo's file, by its slug, path and ref) and keeps it in
/// `images`: its name there.
fn keep_in(images: &Path, url: &str, read: &dyn Fn(&str, &str, &str) -> Result<Vec<u8>>) -> Result<String> {
    let named = Named::of(url).ok_or_else(|| anyhow!("That isn't a file in a repo on GitHub."))?;
    let mut missing = anyhow!("GitHub has no such file.");
    for (path, at) in named.ways() {
        match read(&named.slug, &path, &at) {
            Ok(bytes) => {
                let kept = attachments::keep_image_in(images, &bytes).ok_or_else(|| anyhow!("{path} isn't a picture a window can show."))?;
                return Ok(kept.trim_start_matches(attachments::IMAGES).to_string());
            }
            // Not there: the ref may be longer.
            Err(e) if format!("{e:#}").contains("(HTTP 404)") => missing = e,
            Err(e) => return Err(e),
        }
    }
    Err(missing)
}

/// The picture at `url`, a file in a repo on GitHub, kept here: its name in the images folder. One
/// as of a commit is read once.
pub fn keep(url: &str) -> Result<String> {
    static KEPT: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
    let kept = || KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let known = kept().get(url).cloned();
    if let Some(name) = known.filter(|name| attachments::locate(&format!("{}{name}", attachments::IMAGES)).is_some_and(|f| f.is_file())) {
        return Ok(name);
    }
    let name = keep_in(&attachments::images_dir(), url, &from_github)?;
    if Named::of(url).is_some_and(|n| n.at_commit()) {
        kept().insert(url.to_string(), name.clone());
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

    /// What's asked of GitHub for `url`, in a repo that has a picture at `path` as of `at` alone,
    /// and what came of it.
    fn asked(url: &str, path: &str, at: &str) -> (Vec<String>, Result<String>) {
        let images = crate::fixtures::scratch("prpictures");
        let asks = RefCell::new(Vec::new());
        let got = keep_in(&images, url, &|slug, p, r| {
            asks.borrow_mut().push(format!("{slug} {p} @ {r}"));
            if (p, r) == (path, at) { Ok(PNG.to_vec()) } else { Err(anyhow!("gh: Not Found (HTTP 404)").context(format!("Reading {p} from GitHub"))) }
        });
        if let Ok(name) = &got {
            assert_eq!(std::fs::read(images.join(name)).unwrap(), PNG, "kept under the name it gives");
            assert!(attachments::valid_image(name), "{name}");
        }
        (asks.into_inner(), got)
    }

    #[test]
    fn a_picture_committed_to_a_repo_is_read_from_it_and_kept() {
        for url in [
            format!("https://github.com/northwind/app/blob/{COMMIT}/shots/after%20light.png?raw=true"),
            format!("https://github.com/northwind/app/raw/{COMMIT}/shots/after%20light.png"),
            format!("https://raw.githubusercontent.com/northwind/app/{COMMIT}/shots/after%20light.png"),
        ] {
            let (asks, got) = asked(&url, "shots/after light.png", COMMIT);
            assert_eq!(asks, [format!("northwind/app shots/after light.png @ {COMMIT}")], "{url}");
            got.unwrap();
        }
    }

    #[test]
    fn a_branch_with_slashes_in_its_name_is_found() {
        let (asks, got) = asked("https://github.com/northwind/app/blob/ana/shots/after.png?raw=true", "after.png", "ana/shots");
        assert_eq!(asks, ["northwind/app shots/after.png @ ana", "northwind/app after.png @ ana/shots"]);
        got.unwrap();
        let (asks, got) = asked("https://raw.githubusercontent.com/northwind/app/refs/heads/main/after.png", "after.png", "refs/heads/main");
        assert_eq!(asks, ["northwind/app after.png @ refs/heads/main"]);
        got.unwrap();
    }

    #[test]
    fn one_that_isnt_there_is_looked_for_a_few_times_and_a_commit_once() {
        let (asks, got) = asked("https://github.com/northwind/app/blob/a/b/c/d/e/f/g.png", "", "");
        assert_eq!(asks.len(), WAYS);
        assert!(format!("{:#}", got.unwrap_err()).contains("Not Found"));
        assert_eq!(asked(&format!("https://github.com/northwind/app/blob/{COMMIT}/a/b.png"), "", "").0.len(), 1);
    }

    #[test]
    fn github_not_answering_isnt_asked_again_another_way() {
        let asks = RefCell::new(0);
        let got = keep_in(Path::new("/nowhere"), "https://github.com/northwind/app/blob/ana/shots/a.png", &|_, _, _| {
            *asks.borrow_mut() += 1;
            Err(anyhow!("gh: API rate limit exceeded (HTTP 403)"))
        });
        assert!(got.is_err());
        assert_eq!(asks.into_inner(), 1);
    }

    #[test]
    fn what_isnt_a_picture_isnt_kept() {
        let images = crate::fixtures::scratch("prpictures-words");
        let got = keep_in(&images, &format!("https://github.com/northwind/app/blob/{COMMIT}/notes.md"), &|_, _, _| Ok(b"# Notes".to_vec()));
        assert_eq!(got.unwrap_err().to_string(), "notes.md isn't a picture a window can show.");
        assert_eq!(std::fs::read_dir(&images).unwrap().count(), 0);
    }

    #[test]
    fn only_a_file_in_a_repo_on_github_is_asked_for() {
        for url in [
            "https://example.com/northwind/app/blob/main/a.png",
            "https://github.com.example.com/northwind/app/blob/main/a.png",
            "http://github.com/northwind/app/blob/main/a.png",
            "https://github.com/northwind/app/pull/7",
            "https://github.com/northwind/app/blob/main",
            "https://github.com/northwind/app/blob/main/../../x/a.png",
            "https://github.com/northwind/app/blob/main/%2e%2e/a.png",
            "https://github.com/northwind/app/blob/main/a%2Fb.png",
            "https://github.com/north%3Fwind/app/blob/main/a.png",
            "https://github.com/user-attachments/assets/0b1c",
            "",
        ] {
            assert_eq!(Named::of(url), None, "{url}");
        }
    }

    /// Reads a real picture from GitHub: `PR_PICTURE=<its address> cargo test prpictures_reads_github -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn prpictures_reads_github() {
        let images = crate::fixtures::scratch("prpictures-real");
        let name = keep_in(&images, &std::env::var("PR_PICTURE").expect("PR_PICTURE"), &from_github).unwrap();
        println!("{} ({} bytes)", images.join(&name).display(), std::fs::metadata(images.join(&name)).unwrap().len());
    }
}
