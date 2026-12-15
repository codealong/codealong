//! The harnesses' SQLite databases, as their readers have them: opened to read without writing
//! beside them (`open_database`), and looked at for changes the watcher never hears of
//! (`DatabaseMarks`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Opens a harness's SQLite database to read, without writing beside it where that can be
/// helped. The harnesses keep theirs in WAL mode, which a read-only connection can only open
/// while the `-shm` file is there: once the harness has closed the database cleanly it's gone,
/// and the plain open fails. So with no WAL to read, the file is all there is and it's read as
/// immutable, which makes nothing in a folder that isn't ours; a WAL with something in it is a
/// writer's, and SQLite has to read it too.
pub fn open_database(path: &Path) -> Option<rusqlite::Connection> {
    use rusqlite::{Connection, OpenFlags};
    if !path.is_file() {
        return None;
    }
    let wal = PathBuf::from(format!("{}-wal", path.to_string_lossy()));
    let written = std::fs::metadata(wal).is_ok_and(|m| m.len() > 0);
    // Opening is lazy: a database that can't be read only says so at the first read.
    let readable = |db: &Connection| db.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(())).is_ok();
    let plain = || Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok().filter(readable);
    let immutable = || {
        let uri = format!("file:{}?immutable=1", urlencoding::encode(&path.to_string_lossy()).replace("%2F", "/"));
        Connection::open_with_flags(uri, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok().filter(readable)
    };
    let db = if written { plain().or_else(immutable) } else { immutable().or_else(plain) }?;
    // A harness writes constantly while a session runs; a short wait beats an empty read.
    let _ = db.busy_timeout(std::time::Duration::from_millis(500));
    Some(db)
}

/// A database's size and time and its WAL's, by a name, at the last look. A running session
/// writes only to the WAL, through a file SQLite holds open, and FSEvents doesn't report those
/// writes (checked on this Mac), so watching the folder doesn't hear them: a stat of two files
/// every couple of seconds does (`Reader::glance`).
#[derive(Default, Clone)]
pub struct DatabaseMarks(HashMap<String, [Option<(u64, Option<SystemTime>)>; 2]>);

impl DatabaseMarks {
    /// Whether the database changed since the last look under this name. The first look only
    /// notes how it stands.
    pub fn changed(&mut self, name: &str, db: &Path) -> bool {
        let wal = PathBuf::from(format!("{}-wal", db.to_string_lossy()));
        let mark = [db, wal.as_path()].map(|p| std::fs::metadata(p).ok().map(|m| (m.len(), m.modified().ok())));
        let changed = self.0.get(name).is_some_and(|before| *before != mark);
        self.0.insert(name.to_string(), mark);
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SQLite takes a WAL database's `-shm` and `-wal` away when its last connection closes, and
    /// a read-only connection can't make them: the database must still open.
    #[test]
    fn reads_a_wal_database_whether_or_not_its_writer_is_there() {
        let dir = crate::fixtures::scratch("wal");
        let path = dir.join("it's a db.db");
        let count = |db: &rusqlite::Connection| db.query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0)).unwrap();
        let writer = rusqlite::Connection::open(&path).unwrap();
        writer.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE t (x); INSERT INTO t VALUES (1);").unwrap();
        // While it's being written, what's still only in the WAL is read too.
        writer.execute_batch("PRAGMA wal_autocheckpoint=0; INSERT INTO t VALUES (2);").unwrap();
        assert_eq!(count(&open_database(&path).unwrap()), 2);
        drop(writer);
        assert!(!dir.join("it's a db.db-shm").exists(), "SQLite took the shared memory file with the last connection");
        assert_eq!(count(&open_database(&path).unwrap()), 2);
        assert!(!dir.join("it's a db.db-shm").exists() && !dir.join("it's a db.db-wal").exists(), "reading it left nothing beside it");
        assert!(open_database(&dir.join("missing.db")).is_none());
    }
}
