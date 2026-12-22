//! `present`: puts files and folders in front of the user, in the session's conversation and its
//! list of files, on whichever of their machines they read it. The session's record has the
//! command, which is what shows them (presented.rs); the server keeps a note of them too, for a
//! path the shell spelled out and for a script that presents.

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use serde::Serialize;

use codealong_peer::api::{FileEntry, FileKind};

use super::*;
use crate::actions::{Present, PRESENT};
use crate::sentfile::entry_of;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Presented {
    presented: bool,
    session: String,
    files: Vec<PresentedFile>,
    caption: Option<String>,
    /// What to know of them, though they're presented.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PresentedFile {
    path: String,
    name: String,
    /// `file` or `folder`.
    kind: FileKind,
    /// A file's bytes, or a folder's in all.
    size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    images: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    others: Option<u32>,
    /// In a folder macOS protects: a click shows it, and may bring up macOS's question.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    protected: bool,
}

impl From<FileEntry> for PresentedFile {
    fn from(e: FileEntry) -> Self {
        let holds = e.holds.as_ref();
        PresentedFile { size: holds.map_or(e.size, |h| h.bytes), images: holds.map(|h| h.images), others: holds.map(|h| h.others), path: e.path, name: e.name, kind: e.kind, protected: e.protected }
    }
}

/// Each path from the folder the command runs in, looked up; an error names every one that isn't
/// there, so nothing is presented by half.
fn looked_up(paths: &[String], cwd: &Path) -> Result<Vec<FileEntry>> {
    let mut found: Vec<FileEntry> = Vec::new();
    let mut gone = Vec::new();
    for p in paths {
        let path = PathBuf::from(crate::util::resolve(&cwd.to_string_lossy(), p));
        match entry_of(&path) {
            e if e.kind == FileKind::Gone => gone.push(p.clone()),
            e if found.iter().any(|f| f.path == e.path) => {}
            e => found.push(e),
        }
    }
    if !gone.is_empty() {
        bail!("{} there: {}. Nothing was presented.", if gone.len() == 1 { "Nothing is" } else { "These aren't" }, crate::util::listed(&gone, "and"));
    }
    Ok(found)
}

fn warnings(files: &[FileEntry]) -> Vec<String> {
    let shut: Vec<String> = files.iter().filter(|f| f.protected).map(|f| f.shown.clone()).collect();
    if shut.is_empty() {
        return Vec::new();
    }
    let it = if shut.len() == 1 { "It shows" } else { "They show" };
    vec![format!("macOS protects the folder {} is in. {it} once your user clicks to, which may bring up a question from macOS on this machine's screen, even when they're at another. A copy in the session's worktree or a temporary folder shows right away.", crate::util::listed(&shut, "and"))]
}

pub(super) fn present(c: &mut Client, a: PresentArgs, json: bool) -> Result<()> {
    let files = looked_up(&a.paths, &std::env::current_dir()?)?;
    let caption = a.caption.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let key = resolve_any_session(c, &a.session)?;
    if crate::peerfeed::split_remote(&key).is_some() {
        bail!("That session is on another machine, and these files are on this one. Present them from a session here, and it shows them on both.");
    }
    let mut warnings = warnings(&files);
    let me = find_me(c)?.0;
    let note = Present { files: files.iter().map(|f| f.path.clone()).collect(), caption: caption.clone() };
    if let Err(e) = c.act(PRESENT, &key, note, me.clone()) {
        // The session's own record shows them all the same; without a note, one it presents to
        // another session wouldn't show at all.
        if me.as_deref() != Some(key.as_str()) {
            return Err(e);
        }
        warnings.push(format!("Codealong couldn't keep a note of them ({e:#}): they show where this command does, but not if a script ran it."));
    }
    let out = Presented { presented: true, session: key, files: files.into_iter().map(PresentedFile::from).collect(), caption, warnings };
    if json {
        for w in &out.warnings {
            eprintln!("{w}");
        }
        return print_json(&out);
    }
    for f in &out.files {
        println!("{}{}", f.path, if f.kind == FileKind::Folder { "/" } else { "" });
    }
    println!("Presented{}.", out.caption.as_deref().map(|c| format!(": {c}")).unwrap_or_default());
    for w in &out.warnings {
        println!("{w}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{lane, session};

    #[test]
    fn paths_are_taken_from_where_it_runs_and_all_have_to_be_there() {
        let dir = crate::fixtures::scratch("present");
        std::fs::create_dir_all(dir.join("renders")).unwrap();
        std::fs::write(dir.join("renders/a.png"), "abc").unwrap();
        std::fs::write(dir.join("notes.md"), "# Notes").unwrap();
        let named = |paths: &[&str]| looked_up(&paths.iter().map(|p| p.to_string()).collect::<Vec<_>>(), &dir);
        let got = named(&["renders/", "./notes.md", "notes.md"]).unwrap();
        assert_eq!(got.iter().map(|f| (f.name.as_str(), f.kind)).collect::<Vec<_>>(), [("renders", FileKind::Folder), ("notes.md", FileKind::File)]);
        assert_eq!(got[0].path, crate::util::resolve(&dir.to_string_lossy(), "renders"));
        let said = PresentedFile::from(got[0].clone());
        assert_eq!((said.size, said.images, said.others), (3, Some(1), Some(0)));
        assert_eq!(named(&["notes.md", "gone.png"]).unwrap_err().to_string(), "Nothing is there: gone.png. Nothing was presented.");
        assert!(named(&["a", "b"]).unwrap_err().to_string().starts_with("These aren't there: a and b."));
        assert!(warnings(&got).is_empty());
        let _held = crate::sentfile::protects::folder(&dir.join("renders"));
        let said = warnings(&named(&["renders", "notes.md"]).unwrap());
        assert!(said.len() == 1 && said[0].contains("renders") && !said[0].contains("notes.md"), "{said:?}");
    }

    #[test]
    fn it_reads_as_its_help_says() {
        let read = |args: &[&str]| Cli::try_parse_from(["codealong", "present"].iter().chain(args)).map(|c| c.cmd);
        let Ok(Cmd::Present(a)) = read(&["out/a.png", "renders/", "--caption", "Two views"]) else { panic!() };
        assert_eq!((a.paths.len(), a.caption.as_deref(), a.session.as_str()), (2, Some("Two views"), "me"));
        assert!(read(&[]).is_err());
    }

    /// Presented to another session, it's the note that shows them, on the machine they're on.
    #[test]
    fn a_session_on_another_machine_isnt_given_files_from_this_one() {
        let board = crate::model::Board { lanes: vec![lane("/r/app", vec![session("claude:claude:here")])], ..Default::default() };
        let engine = crate::engine::Handle::over(board);
        assert!(crate::actions::local(&engine, &crate::actions::From::Command(None), PRESENT, "claude:claude:here", Present { files: vec!["a.png".into()], caption: None }).unwrap_err().contains("full path"));
        assert!(crate::actions::local(&engine, &crate::actions::From::Command(None), PRESENT, "claude:claude:here", Present::default()).is_err());
    }
}
