//! The files and folders a session's agent put in front of you, as another device lists and
//! opens them (`SESSION_FILES`, `SESSION_FILE_STAT`, `SESSION_FOLDER_LIST`, `SESSION_FOLDER_TREE`;
//! their bytes come through `SENT_FILE`). What a device may ask about is only ever what the session's own record
//! names: a file or folder is asked for by the place of the item that names it (`FileAt`), and
//! the machine asked finds it there again before it looks at the disk.

use serde::{Deserialize, Serialize};

/// The files and folders a session presented to you (`key`): each call's, with what it said of
/// them, oldest first, answering `SessionFiles`. Only of a Mac that says `proto::SESSION_FILES`,
/// as the two below are.
pub const SESSION_FILES: &str = "session-files";
/// What each of some files a session names is on its machine (`params::FileStat`), only looked
/// up: a list of `FileEntry`, null for one its record doesn't name or that isn't there.
pub const SESSION_FILE_STAT: &str = "session-file-stat";
/// What's in a folder a session names, or in one under it (`params::FolderList`), answering
/// `FolderList`. Nothing above the folder it names can be listed, nor anything a link leads out to.
pub const SESSION_FOLDER_LIST: &str = "session-folder-list";
/// All that's in a folder a session names, or in one under it, and in the folders in it
/// (`params::FolderList`), by name, for a filter to go through: answers `FolderTree`. It reaches no
/// further than `SESSION_FOLDER_LIST` does. Only of a Mac that says `proto::FOLDER_TREE`.
pub const SESSION_FOLDER_TREE: &str = "session-folder-tree";
/// The most files one `session-file-stat` answers for.
pub const FILE_STATS_MAX: usize = 200;

/// A file or folder a session names, by where: the item in its conversation (`Item::cursor` and
/// `Item::n`), and the path as that item writes it, or its full path. What a bot said is in no
/// session's record: that's named by when it said it (`BOT_SAID`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default)]
pub struct FileAt {
    #[cfg_attr(feature = "ts-bindings", ts(type = "number"))]
    pub cursor: u64,
    pub n: u32,
    pub path: String,
    /// Inside the folder at `path`: the way there from it, `light/hero.png`.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<String>", optional))]
    pub entry: String,
    /// What a Markdown file or HTML page names in itself, as it writes it (`img/plan.png`): of
    /// the page at `path`, or, where `path` is a folder, of the one at `entry` in it. A folder a
    /// Markdown file at `path` names can be opened too, `entry` being inside that one then.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<String>", optional))]
    pub asset: String,
}

/// What a path is on its machine.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum FileKind {
    File,
    Folder,
    /// It isn't there any more.
    #[default]
    Gone,
}

/// A file or folder, as looking it up says.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct FileEntry {
    /// Its full path on its machine.
    pub path: String,
    /// The path with its machine's home as `~`, to show.
    pub shown: String,
    pub name: String,
    pub kind: FileKind,
    /// A file's bytes.
    #[cfg_attr(feature = "ts-bindings", ts(type = "number"))]
    pub size: u64,
    /// When it last changed, in milliseconds since the epoch.
    #[cfg_attr(feature = "ts-bindings", ts(type = "number"))]
    pub changed: i64,
    /// macOS asks before it's read, on the screen of the machine it's on: it's read only for
    /// someone who said to (`asked`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub protected: bool,
    /// What's in a folder; none for one that wasn't looked into.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub holds: Option<FolderHolds>,
}

/// What a folder holds, in all the folders under it: as far as `more` says it was counted.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct FolderHolds {
    pub images: u32,
    pub others: u32,
    #[cfg_attr(feature = "ts-bindings", ts(type = "number"))]
    pub bytes: u64,
    /// There's more than was counted.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub more: bool,
    /// The first few pictures right in it, by name, for a card to show.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<Vec<String>>", optional))]
    pub peek: Vec<String>,
    /// The first few files right in it, by name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<Vec<String>>", optional))]
    pub names: Vec<String>,
}

/// What a session presented together: a call's files and folders, and what it said of them.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct FileBundle {
    /// The call's place in the conversation (`FileAt`). One Codealong only kept a note of
    /// (`codealong present` run by a script) has no call: `n` is `NOTED`, and `cursor` its time.
    #[cfg_attr(feature = "ts-bindings", ts(type = "number"))]
    pub cursor: u64,
    pub n: u32,
    #[cfg_attr(feature = "ts-bindings", ts(type = "number"))]
    pub at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub caption: Option<String>,
    pub files: Vec<FileEntry>,
}

/// A `FileBundle`'s `n` where no call in the conversation presented it.
pub const NOTED: u32 = u32::MAX;
/// A `FileAt`'s `n` for a path in something a bot said (a reply, a post, an ask), which its own
/// conversation has (`BotEntry`) and no session's record does as it's shown: `cursor` is when it
/// said it (`BotEntry::at`), and the session asked about is the bot, by `@<short>:bot:<id>`, or any
/// session of its. A device asks only a Mac that says `proto::BOT_SAID` for such a file.
pub const BOT_SAID: u32 = u32::MAX - 1;

/// `session-files`' answer.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default)]
pub struct SessionFiles {
    pub bundles: Vec<FileBundle>,
}

/// `session-folder-list`'s answer.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct FolderList {
    pub folder: FileEntry,
    /// What's right in it, by name, its folders among them; none in one macOS asks about first
    /// (`FileEntry::protected`) until it's asked for.
    pub entries: Vec<FileEntry>,
    /// It holds more than were listed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub more: bool,
}

/// `session-folder-tree`'s answer.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct FolderTree {
    /// The folder itself first, then each one under it, the nearest first.
    pub folders: Vec<TreeFolder>,
    /// There's more in it than was gone through.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub more: bool,
}

/// A folder of a `FolderTree`, and the files right in it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct TreeFolder {
    /// The way to it from the folder asked about, `src/ui` (`FileAt::entry`); empty for that one.
    pub way: String,
    pub files: Vec<TreeFile>,
    /// It wasn't looked into: installed packages, a cache, or one macOS asks about first.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub shut: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default)]
pub struct TreeFile {
    pub name: String,
    #[cfg_attr(feature = "ts-bindings", ts(type = "number"))]
    pub size: u64,
}
