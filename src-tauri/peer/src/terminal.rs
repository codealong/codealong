//! Codealong's own terminals (the engine's codealong-terminals) as another device shows them and
//! types into them: the terminals under a session (`Tab`, `api::SESSION_TERMINALS`), a screen as
//! frames of what changed (`Frame`, as the Mac's windows are sent them: codealong-vt's
//! `screen::Frame`), the screen a device keeps of them (`Screen`), and what it types (`Input`,
//! codealong-vt's `screen::Input`, which the Mac reads these as).
//!
//! A Mac sends a device that watches a terminal (`api::TERMINAL_WATCH`) its frames
//! (`proto::Msg::Terminal`): a whole one first, then what changed, merged into one
//! (`Frame::then`) at most every so often, since a program that prints makes one every 16 ms and
//! a phone may be reaching the Mac through a relay. codealong-vt doesn't build here (it's
//! Ghostty's library, which the phone has no use for), so these mirror its types, and the engine's
//! tests hold the two together.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// How long a device's word that it watches a terminal holds (`api::TERMINAL_WATCH`): it says it
/// again before then, as the Mac's windows do.
pub const WATCH_FOR: Duration = Duration::from_secs(20);

/// A terminal under a session, as its Mac lists it (codealong-terminals' `Glance`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Tab {
    pub id: String,
    /// The title its program set, if any.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// The shell's name (`zsh`), or a command's first word.
    pub shell: String,
    /// The command it runs, when it was opened for one rather than for a shell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Where it started, or where its shell last said it is, as the windows show a path (`~/…`).
    pub folder: String,
    /// The program in front, when it isn't the shell itself (`vim`, `psql`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    pub started_at: i64,
    /// Its process hasn't ended.
    pub running: bool,
    /// How its process ended: its status, or 128 and the signal that ended it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    /// What its program waits on you to type, as it asks it (`Continue? [y/N]`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asks: Option<String>,
    /// It's the one whose question the session waits on you for (`model::Need::Input`): a
    /// command the session waits on stopped there to ask.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub waits: bool,
    /// The session's own process runs in it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hosts: bool,
    /// A shell the session's commands run in one after another (Run and `!` there).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub runner: bool,
    /// A runner that's running a command now.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub busy: bool,
}

/// A screen, or what changed of it since the last (codealong-vt's `screen::Frame`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Frame {
    /// The terminal's id.
    pub id: String,
    /// Counts up with every frame the terminal makes.
    pub seq: u64,
    pub cols: u16,
    pub rows: u16,
    /// Every row is here: a device starts from it rather than from what it showed.
    pub full: bool,
    /// The rows that changed, each drawn over whole.
    pub lines: Vec<Line>,
    /// The looks the runs name, by index.
    pub looks: Vec<Look>,
    /// Where the cursor shows, when it does.
    pub cursor: Option<Caret>,
    /// The default colors, as 0xRRGGBB.
    pub fg: u32,
    pub bg: u32,
    /// Where the view is in the scrollback.
    pub scroll: Scroll,
    /// The program asks for the mouse: the wheel goes to it.
    pub mouse: bool,
}

/// A row's cells that aren't blank, in runs drawn alike.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub y: u16,
    pub runs: Vec<Run>,
}

/// Cells side by side drawn alike, from column `x`: one entry a cell, its text, " " for a blank
/// one and "" for the second half of a wide character before it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub x: u16,
    #[serde(rename = "l")]
    pub look: u16,
    #[serde(rename = "c")]
    pub cells: Vec<String>,
}

/// How cells are drawn: colors as 0xRRGGBB (None for the default), and `flags` (`BOLD`…). The Mac
/// has resolved inverse and invisible cells into their colors already.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(default)]
pub struct Look {
    #[serde(rename = "f", skip_serializing_if = "Option::is_none")]
    pub fg: Option<u32>,
    #[serde(rename = "b", skip_serializing_if = "Option::is_none")]
    pub bg: Option<u32>,
    /// The underline's own color, when it has one.
    #[serde(rename = "u", skip_serializing_if = "Option::is_none")]
    pub ul: Option<u32>,
    #[serde(rename = "a", skip_serializing_if = "is_zero")]
    pub flags: u16,
}

fn is_zero(n: &u16) -> bool {
    *n == 0
}

pub const BOLD: u16 = 1;
pub const ITALIC: u16 = 1 << 1;
pub const FAINT: u16 = 1 << 2;
pub const BLINK: u16 = 1 << 3;
pub const STRIKE: u16 = 1 << 4;
pub const OVERLINE: u16 = 1 << 5;
pub const SELECTED: u16 = 1 << 6;
pub const LINK: u16 = 1 << 7;
/// The underline's kind, in three bits from here: 1 single, 2 double, 3 curly, 4 dotted, 5 dashed.
pub const UNDERLINE_SHIFT: u16 = 8;

/// The cursor, where it shows.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Caret {
    pub x: u16,
    pub y: u16,
    /// "block", "bar", "underline" or "hollow".
    pub shape: String,
    pub blink: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
    /// A password is being typed (the terminal's echo is off).
    pub password: bool,
}

/// Where the view is in the scrollback, in rows: `offset` from the top of `total`, `len` shown.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Scroll {
    pub total: u64,
    pub offset: u64,
    pub len: u64,
}

impl Frame {
    /// This frame and `next` after it as one, so a device sent only the second still draws what
    /// both changed: `next`'s rows over this one's, every look the rows name in one list, and the
    /// rest as `next` has it. One that's whole needs nothing before it. A frame of another size
    /// keeps only the rows that are still on it, and isn't whole.
    pub fn then(self, next: Frame) -> Frame {
        if next.full {
            return next;
        }
        let same = self.cols == next.cols && self.rows == next.rows;
        // Each row as the later frame has it, with the looks of the frame it's from.
        let mut rows: BTreeMap<u16, (Vec<Run>, &[Look])> = BTreeMap::new();
        for line in self.lines.into_iter().filter(|l| l.y < next.rows) {
            rows.insert(line.y, (line.runs, &self.looks));
        }
        for line in next.lines {
            rows.insert(line.y, (line.runs, &next.looks));
        }
        let mut looks = Looks::default();
        let lines = rows.into_iter().map(|(y, (runs, of))| Line { y, runs: looks.take(runs, of) }).collect();
        Frame { full: self.full && same, lines, looks: looks.list, id: next.id, seq: next.seq, cols: next.cols, rows: next.rows, cursor: next.cursor, fg: next.fg, bg: next.bg, scroll: next.scroll, mouse: next.mouse }
    }
}

/// The looks of frames being merged, each once, by its index in the merged frame.
#[derive(Default)]
struct Looks {
    list: Vec<Look>,
    at: HashMap<Look, u16>,
}

impl Looks {
    /// A frame's runs with their looks as `of` names them, named by this list instead.
    fn take(&mut self, runs: Vec<Run>, of: &[Look]) -> Vec<Run> {
        runs.into_iter().map(|r| Run { look: self.index(of.get(r.look as usize).copied().unwrap_or_default()), ..r }).collect()
    }

    fn index(&mut self, look: Look) -> u16 {
        if let Some(&i) = self.at.get(&look) {
            return i;
        }
        let i = self.list.len() as u16;
        self.list.push(look);
        self.at.insert(look, i);
        i
    }
}

/// Cells drawn alike in a kept screen, from column `x`, with their look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cells {
    pub x: u16,
    pub look: Look,
    /// One a cell, as `Run::cells`.
    pub cells: Vec<String>,
}

/// A terminal's screen as a device keeps it, from the frames its Mac sends (`apply`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Screen {
    pub id: String,
    pub cols: u16,
    pub rows: u16,
    /// Each row's runs, top to bottom.
    pub lines: Vec<Vec<Cells>>,
    pub cursor: Option<Caret>,
    pub fg: u32,
    pub bg: u32,
    pub scroll: Scroll,
    pub mouse: bool,
    /// A whole frame has come: until then there's nothing to draw.
    pub whole: bool,
    /// Goes up with every frame taken in, so a view knows to draw again.
    pub rev: u64,
}

impl Screen {
    /// Takes in a frame of the terminal: a whole one starts it over, one of what changed draws
    /// those rows over what was there.
    pub fn apply(&mut self, f: Frame) {
        if f.full {
            self.lines.clear();
            self.whole = true;
        }
        self.lines.resize(f.rows as usize, Vec::new());
        for line in f.lines {
            let Some(row) = self.lines.get_mut(line.y as usize) else { continue };
            *row = line.runs.into_iter().map(|r| Cells { x: r.x, look: f.looks.get(r.look as usize).copied().unwrap_or_default(), cells: r.cells }).collect();
        }
        (self.id, self.cols, self.rows, self.cursor, self.fg, self.bg, self.scroll, self.mouse) = (f.id, f.cols, f.rows, f.cursor, f.fg, f.bg, f.scroll, f.mouse);
        self.rev += 1;
    }

    /// Each row as text, with what's after its last cell that isn't blank left off.
    pub fn text(&self) -> Vec<String> {
        self.lines
            .iter()
            .map(|row| {
                let mut s = String::new();
                for c in row {
                    let at = s.chars().count();
                    s.extend(std::iter::repeat_n(' ', (c.x as usize).saturating_sub(at)));
                    c.cells.iter().for_each(|t| s.push_str(t));
                }
                s.trim_end().to_string()
            })
            .collect()
    }
}

/// What a device types into a terminal, read on the Mac as codealong-vt's `screen::Input`, which
/// encodes it for the modes its program set (application cursor keys, the Kitty keyboard
/// protocol, mouse reporting). A phone sends keys, text, the wheel and scrolls; another Mac's
/// window sends what its drawer sends its own terminals (`Mouse`, `Focus`, `Select`, a key let
/// go), which only a Mac that says `proto::MAC_TERMINALS` is sent. Pixels are from the grid's top
/// left, in cells of the size the device last said (`Cell`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Input {
    /// A key, by the name `KeyboardEvent.code` gives it (`Enter`, `Escape`, `ArrowUp`, `KeyC`),
    /// with the text it typed; from a Mac's window, with the character it gives with no modifiers
    /// on your layout (what Ctrl and a letter go by), and whether it was pressed, held or let go.
    Key {
        code: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unshifted: Option<String>,
        #[serde(default)]
        mods: Mods,
        #[serde(default, skip_serializing_if = "KeyAction::is_press")]
        action: KeyAction,
    },
    /// Text typed some other way: the phone's keyboard, dictation.
    Text { text: String },
    /// A mouse button, or the pointer moving, at a point on the grid in pixels.
    Mouse {
        action: MouseAction,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        button: Option<MouseButton>,
        x: f64,
        y: f64,
        #[serde(default)]
        mods: Mods,
    },
    /// The wheel, in rows (up is negative), at a point on the grid in pixels.
    Wheel {
        rows: f64,
        x: f64,
        y: f64,
        #[serde(default, skip_serializing_if = "Mods::none")]
        mods: Mods,
    },
    /// The window showing it took or lost the keyboard.
    Focus { on: bool },
    /// The view moved in the scrollback.
    Scroll { to: ScrollTo },
    /// Selects everything, or nothing.
    Select { all: bool },
}

/// A key pressed, held down so it repeats, or let go.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum KeyAction {
    #[default]
    Press,
    Repeat,
    Release,
}

impl KeyAction {
    fn is_press(&self) -> bool {
        *self == KeyAction::Press
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MouseAction {
    Down,
    Up,
    Move,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

/// The modifiers held with a key.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Mods {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub shift: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ctrl: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub alt: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub meta: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ScrollTo {
    Top,
    Bottom,
    PageUp,
    PageDown,
}

impl Mods {
    fn none(&self) -> bool {
        *self == Mods::default()
    }
}

/// A terminal's size in cells.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

/// A cell's size in the pixels of the window that shows the terminal: what the Mac reads its
/// mouse's places by. A Mac's window says it as it sizes a terminal; a phone, which sends no
/// mouse, doesn't, and the Mac takes its own windows' then.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub width: u16,
    pub height: u16,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(x: u16, look: u16, text: &str) -> Run {
        Run { x, look, cells: text.chars().map(String::from).collect() }
    }

    fn frame(full: bool, lines: Vec<Line>, looks: Vec<Look>) -> Frame {
        Frame { id: "t1".into(), cols: 20, rows: 4, full, lines, looks, fg: 0xffffff, bg: 0, ..Default::default() }
    }

    const RED: Look = Look { fg: Some(0xff0000), bg: None, ul: None, flags: 0 };
    const BOLD_GREEN: Look = Look { fg: Some(0x00ff00), bg: None, ul: None, flags: BOLD };

    #[test]
    fn frames_merge_into_one_that_draws_what_both_changed() {
        let first = frame(true, vec![Line { y: 0, runs: vec![run(0, 1, "$ ls")] }, Line { y: 1, runs: vec![run(0, 0, "a.txt")] }], vec![Look::default(), RED]);
        let second = Frame { seq: 2, cursor: Some(Caret { x: 2, y: 2, shape: "block".into(), ..Default::default() }), ..frame(false, vec![Line { y: 1, runs: vec![run(0, 0, "b.txt")] }, Line { y: 2, runs: vec![run(0, 0, "$ ")] }], vec![BOLD_GREEN]) };
        let both = first.then(second);
        // Whole still, since the first was; the second's rows over the first's; its cursor.
        assert!(both.full);
        assert_eq!(both.seq, 2);
        assert_eq!(both.cursor.as_ref().map(|c| (c.x, c.y)), Some((2, 2)));
        let mut screen = Screen::default();
        screen.apply(both.clone());
        assert_eq!(screen.text(), ["$ ls", "b.txt", "$", ""]);
        // Each look once, named again by the merged list.
        assert_eq!(both.looks, vec![RED, BOLD_GREEN]);
        assert_eq!(screen.lines[0][0].look, RED);
        assert_eq!(screen.lines[1][0].look, BOLD_GREEN);
    }

    #[test]
    fn a_whole_frame_needs_nothing_before_it() {
        let first = frame(false, vec![Line { y: 3, runs: vec![run(0, 0, "old")] }], vec![Look::default()]);
        let whole = frame(true, vec![Line { y: 0, runs: vec![run(0, 0, "new")] }], vec![Look::default()]);
        assert_eq!(first.then(whole.clone()), whole);
        // Two of what changed aren't whole.
        let a = frame(false, vec![Line { y: 0, runs: vec![run(0, 0, "a")] }], vec![Look::default()]);
        let b = frame(false, vec![Line { y: 1, runs: vec![run(0, 0, "b")] }], vec![Look::default()]);
        let ab = a.then(b);
        assert!(!ab.full);
        assert_eq!(ab.lines.iter().map(|l| l.y).collect::<Vec<_>>(), [0, 1]);
    }

    #[test]
    fn a_frame_of_another_size_keeps_only_the_rows_still_on_it() {
        let tall = frame(true, vec![Line { y: 0, runs: vec![run(0, 0, "top")] }, Line { y: 3, runs: vec![run(0, 0, "gone")] }], vec![Look::default()]);
        let short = Frame { rows: 2, ..frame(false, vec![], vec![]) };
        let merged = tall.then(short);
        assert!(!merged.full, "a whole frame of the old size isn't one of the new");
        assert_eq!(merged.lines.iter().map(|l| l.y).collect::<Vec<_>>(), [0]);
    }

    #[test]
    fn a_kept_screen_draws_rows_over_what_was_there() {
        let mut s = Screen::default();
        s.apply(frame(false, vec![Line { y: 0, runs: vec![run(0, 0, "early")] }], vec![Look::default()]));
        assert!(!s.whole, "nothing to draw before a whole frame");
        s.apply(frame(true, vec![Line { y: 0, runs: vec![run(0, 0, "Continue?"), run(10, 0, "[y/N]")] }], vec![Look::default()]));
        s.apply(frame(false, vec![Line { y: 1, runs: vec![run(2, 0, "y")] }], vec![Look::default()]));
        assert!(s.whole);
        assert_eq!(s.rev, 3);
        assert_eq!(s.text(), ["Continue? [y/N]", "  y", "", ""]);
    }

    fn key(code: &str, text: Option<&str>, mods: Mods) -> Input {
        Input::Key { code: code.into(), text: text.map(String::from), unshifted: None, mods, action: KeyAction::Press }
    }

    #[test]
    fn inputs_read_as_the_macs_windows_send_them() {
        let typed = [
            key("Enter", None, Mods::default()),
            key("KeyC", Some("c"), Mods { ctrl: true, ..Default::default() }),
            Input::Text { text: "y".into() },
            Input::Wheel { rows: -3.0, x: 0.0, y: 0.0, mods: Mods::default() },
            Input::Scroll { to: ScrollTo::PageUp },
        ];
        // What a phone sends reads as it always has: nothing it leaves out is written.
        let json = serde_json::to_value(&typed).unwrap();
        assert_eq!(
            json,
            serde_json::json!([
                { "kind": "key", "code": "Enter", "mods": {} },
                { "kind": "key", "code": "KeyC", "text": "c", "mods": { "ctrl": true } },
                { "kind": "text", "text": "y" },
                { "kind": "wheel", "rows": -3.0, "x": 0.0, "y": 0.0 },
                { "kind": "scroll", "to": "pageUp" },
            ])
        );
        assert_eq!(serde_json::from_value::<Vec<Input>>(json).unwrap(), typed);
    }

    /// What another Mac's window sends reads back whole, as its drawer writes it (src/ui/terminal/
    /// keys.ts, controller.ts), so the Mac asked encodes it as its own window's.
    #[test]
    fn a_macs_window_sends_what_its_drawer_does() {
        let window = serde_json::json!([
            { "kind": "key", "code": "KeyQ", "text": "a", "unshifted": "a", "mods": {}, "action": "press" },
            { "kind": "key", "code": "KeyQ", "unshifted": "a", "mods": {}, "action": "release" },
            { "kind": "mouse", "action": "down", "button": "left", "x": 14.5, "y": 30.0, "mods": { "shift": true } },
            { "kind": "mouse", "action": "move", "x": 80.0, "y": 30.0, "mods": {} },
            { "kind": "wheel", "rows": 2.0, "x": 1.0, "y": 2.0, "mods": { "alt": true } },
            { "kind": "focus", "on": true },
            { "kind": "select", "all": true },
        ]);
        let read: Vec<Input> = serde_json::from_value(window).unwrap();
        assert_eq!(read[1], Input::Key { code: "KeyQ".into(), text: None, unshifted: Some("a".into()), mods: Mods::default(), action: KeyAction::Release });
        assert_eq!(read[2], Input::Mouse { action: MouseAction::Down, button: Some(MouseButton::Left), x: 14.5, y: 30.0, mods: Mods { shift: true, ..Default::default() } });
        assert_eq!(read[6], Input::Select { all: true });
        let again: Vec<Input> = serde_json::from_value(serde_json::to_value(&read).unwrap()).unwrap();
        assert_eq!(again, read, "it goes on as it came");
    }
}
