//! The files a session hands you (Claude Code's `SendUserFile`), read for another device that shows
//! its conversation: a part at a time (`part`), since a film can be hundreds of megabytes and an
//! answer is one line. Which file is only ever the session's own record's to say
//! (`transcript::sent_at`), and any kind of file is read, as any opens on a click here. The app
//! serves its own windows theirs (src-tauri/src/sentfiles.rs), which goes by `asks_first` too.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use codealong_peer::api::{FilePart, FILE_PART_BYTES};

use crate::os;

/// Whether macOS asks before Codealong reads a file there: in Desktop, Documents or Downloads, on
/// another volume, in iCloud Drive or a cloud folder, or in another app's container (held.rs,
/// .claude/rules/macos-privacy.md). Asked of where a file really is (`real`): a link into
/// Downloads, or a path through `..`, reads Downloads all the same, and so does one through the
/// data volume's own name for it, which realpath keeps. No other OS asks.
pub fn asks_first(real: &Path) -> bool {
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

/// The part of the file at `path` that starts at `from`, up to `FILE_PART_BYTES` of it, or why it
/// can't be read, said to someone at another device. One where macOS asks first isn't read: the
/// prompt would come up on a machine they aren't at, and the read wait on it there.
pub fn part(path: &Path, from: u64) -> Result<FilePart, String> {
    let name = crate::util::file_name(path);
    let gone = || format!("{name} is gone from the machine it was on.");
    // A path written from another folder would be read from the server's.
    if !path.is_absolute() {
        return Err(gone());
    }
    let real = dunce::canonicalize(path).map_err(|_| gone())?;
    if asks_first(&real) {
        return Err(format!("{name} is in a folder macOS asks about before Codealong reads it, so it opens only on the machine it's on."));
    }
    // Looked up before it's opened: opening a pipe waits for whoever writes to it.
    if !std::fs::metadata(&real).map_err(|_| gone())?.is_file() {
        return Err(format!("{name} isn't a file."));
    }
    let cant = |e: std::io::Error| format!("{name} couldn't be read: {e}.");
    let mut file = File::open(&real).map_err(cant)?;
    let meta = file.metadata().map_err(cant)?;
    let changed = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64);
    file.seek(SeekFrom::Start(from)).map_err(cant)?;
    let mut bytes = Vec::new();
    file.take(FILE_PART_BYTES as u64).read_to_end(&mut bytes).map_err(cant)?;
    Ok(FilePart { data: data_encoding::BASE64.encode(&bytes), size: meta.len(), changed })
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
        let first = part(&film, 0).unwrap();
        let rest = part(&film, FILE_PART_BYTES as u64).unwrap();
        assert_eq!((first.size, bytes(&first).len(), bytes(&rest).len()), (whole.len() as u64, FILE_PART_BYTES, 10));
        assert!(first.changed > 0 && first.changed == rest.changed);
        assert_eq!([bytes(&first), bytes(&rest)].concat(), whole);
        // Past its end there's nothing, and it says how big it is all the same.
        let past = part(&film, whole.len() as u64 + 5).unwrap();
        assert_eq!((past.data.as_str(), past.size), ("", whole.len() as u64));
        std::fs::write(dir.join("empty.txt"), b"").unwrap();
        assert_eq!(part(&dir.join("empty.txt"), 0).unwrap().size, 0);

        assert_eq!(part(&dir.join("gone.png"), 0), Err("gone.png is gone from the machine it was on.".into()));
        assert_eq!(part(Path::new("shots/after.png"), 0), Err("after.png is gone from the machine it was on.".into()));
        assert!(part(&dir, 0).unwrap_err().ends_with(" isn't a file."));
    }
}
