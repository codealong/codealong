//! The files of a shared conversation, between its publisher and whoever on the team reads it: the
//! ones its agent handed over, and the pictures its turns show. A teammate's computer asks its
//! publisher directly, as it does for the turns (`page`), and the publisher answers only while it
//! shares files with that conversation (sharing.rs `files_of`), of what actions/files.rs
//! `for_a_teammate` finds in the session's own record.

use codealong_peer::api::{FileAt, FileEntry, FilePart, FolderList, FolderTree, SessionFiles};

use super::super::teamlanes::Key;
use super::*;

/// What `ask` says of a teammate's session's files, or why not in words a window shows.
fn asked(engine: &Handle, key: &Key, ask: FilesAsk) -> Result<FilesAnswer, String> {
    let said = online(engine, key).and_then(|s| s.ask(&key.owner, ProjectRequest::Files { room: key.room.clone(), session: key.id.clone(), ask }));
    match said.map_err(crate::util::words)? {
        ProjectReply::Files(answer) => match *answer {
            FilesAnswer::No(why) => Err(why),
            answer => Ok(answer),
        },
        _ => Err("Its files aren’t shared with the team.".into()),
    }
}

/// Has the answer be the one its ask has.
macro_rules! answered {
    ($said:expr, $kind:ident) => {
        match $said? {
            FilesAnswer::$kind(answer) => Ok(answer),
            _ => Err("Their computer answered something else.".into()),
        }
    };
}

pub fn all(engine: &Handle, key: &Key) -> Result<SessionFiles, String> {
    answered!(asked(engine, key, FilesAsk::All), All)
}

pub fn look(engine: &Handle, key: &Key, files: Vec<FileAt>) -> Result<Vec<Option<FileEntry>>, String> {
    answered!(asked(engine, key, FilesAsk::Look(files)), Look)
}

pub fn folder(engine: &Handle, key: &Key, at: FileAt) -> Result<FolderList, String> {
    answered!(asked(engine, key, FilesAsk::Folder(at)), Folder)
}

pub fn tree(engine: &Handle, key: &Key, at: FileAt) -> Result<FolderTree, String> {
    answered!(asked(engine, key, FilesAsk::Tree(at)), Tree)
}

pub fn part(engine: &Handle, key: &Key, at: FileAt, from: u64) -> Result<FilePart, String> {
    answered!(asked(engine, key, FilesAsk::Part { at, from }), Part)
}

impl Service {
    /// What a member is told of a session's files. Whether they may be is asked again once it's read:
    /// a film's part or a long record takes a moment, and sharing can stop in it.
    pub(super) fn files(&self, actor: &str, id: &str, session: &str, ask: FilesAsk) -> Result<FilesAnswer> {
        let theirs = || -> Result<_> {
            let p = {
                let mut state = self.lock();
                let (_, r, _) = state.lookup(id, actor)?;
                r.publication.clone()
            };
            let (cfg, board) = (config::current()?, self.engine.board());
            let key = p.files_of(&cfg, &board, session).ok_or_else(|| anyhow!("Its files aren't shared."))?;
            Ok((key, cfg, board))
        };
        let (key, cfg, board) = theirs()?;
        let answer = crate::actions::for_a_teammate(&board, &cfg, &key, ask);
        ensure!(theirs()?.0 == key, "Sharing changed.");
        Ok(answer)
    }
}
