//! Headless parser and validator for `[shortcuts]` in config.toml (`Option+Cmd+/`, `Ctrl+Alt+K`),
//! matching `tauri_plugin_global_shortcut::Shortcut::from_str` without depending on Tauri or
//! `global-hotkey` so config validation stays in the headless engine crate. Parity with
//! `tauri_plugin_global_shortcut` is pinned by `quick::tests::headless_shortcut_parser_matches_tauri`.

pub const MOD_SHIFT: u8 = 1 << 0;
pub const MOD_CONTROL: u8 = 1 << 1;
pub const MOD_ALT: u8 = 1 << 2;
pub const MOD_SUPER: u8 = 1 << 3;

/// A canonical global shortcut: modifier bitmask + main key code. Two strings that name the same
/// physical shortcut (`Option+Cmd+/` and `Alt+Command+Slash`) compare equal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Shortcut {
    pub mods: u8,
    pub key: KeyCode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyCode {
    Backquote,
    Backslash,
    BracketLeft,
    BracketRight,
    Pause,
    Comma,
    Digit0,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    Equal,
    KeyA,
    KeyB,
    KeyC,
    KeyD,
    KeyE,
    KeyF,
    KeyG,
    KeyH,
    KeyI,
    KeyJ,
    KeyK,
    KeyL,
    KeyM,
    KeyN,
    KeyO,
    KeyP,
    KeyQ,
    KeyR,
    KeyS,
    KeyT,
    KeyU,
    KeyV,
    KeyW,
    KeyX,
    KeyY,
    KeyZ,
    Minus,
    Period,
    Quote,
    Semicolon,
    Slash,
    Backspace,
    CapsLock,
    Enter,
    Space,
    Tab,
    Delete,
    End,
    Home,
    Insert,
    PageDown,
    PageUp,
    PrintScreen,
    ScrollLock,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    NumLock,
    Numpad0,
    Numpad1,
    Numpad2,
    Numpad3,
    Numpad4,
    Numpad5,
    Numpad6,
    Numpad7,
    Numpad8,
    Numpad9,
    NumpadAdd,
    NumpadDecimal,
    NumpadDivide,
    NumpadEnter,
    NumpadEqual,
    NumpadMultiply,
    NumpadSubtract,
    Escape,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    F13,
    F14,
    F15,
    F16,
    F17,
    F18,
    F19,
    F20,
    F21,
    F22,
    F23,
    F24,
    AudioVolumeDown,
    AudioVolumeUp,
    AudioVolumeMute,
    MediaPlay,
    MediaPause,
    MediaPlayPause,
    MediaStop,
    MediaTrackNext,
    MediaTrackPrevious,
}

impl KeyCode {
    fn is_function_key(self) -> bool {
        matches!(
            self,
            KeyCode::F1
                | KeyCode::F2
                | KeyCode::F3
                | KeyCode::F4
                | KeyCode::F5
                | KeyCode::F6
                | KeyCode::F7
                | KeyCode::F8
                | KeyCode::F9
                | KeyCode::F10
                | KeyCode::F11
                | KeyCode::F12
                | KeyCode::F13
                | KeyCode::F14
                | KeyCode::F15
                | KeyCode::F16
                | KeyCode::F17
                | KeyCode::F18
                | KeyCode::F19
                | KeyCode::F20
        )
    }
}

fn parse_raw(hotkey: &str, macos: bool) -> Option<Shortcut> {
    let tokens: Vec<&str> = hotkey.split('+').collect();
    let mut mods = 0u8;
    let mut key = None;
    if tokens.len() == 1 {
        key = Some(parse_key(tokens[0])?);
    } else {
        for raw in tokens {
            let token = raw.trim();
            if token.is_empty() || key.is_some() {
                return None;
            }
            match token.to_ascii_uppercase().as_str() {
                "OPTION" | "ALT" => mods |= MOD_ALT,
                "CONTROL" | "CTRL" => mods |= MOD_CONTROL,
                "COMMAND" | "CMD" | "SUPER" => mods |= MOD_SUPER,
                "SHIFT" => mods |= MOD_SHIFT,
                "COMMANDORCONTROL" | "COMMANDORCTRL" | "CMDORCTRL" | "CMDORCONTROL" => {
                    mods |= if macos { MOD_SUPER } else { MOD_CONTROL };
                }
                _ => key = Some(parse_key(token)?),
            }
        }
    }
    Some(Shortcut { mods, key: key? })
}

fn parse_key(key: &str) -> Option<KeyCode> {
    use KeyCode::*;
    Some(match key.to_ascii_uppercase().as_str() {
        "BACKQUOTE" | "`" => Backquote,
        "BACKSLASH" | "\\" => Backslash,
        "BRACKETLEFT" | "[" => BracketLeft,
        "BRACKETRIGHT" | "]" => BracketRight,
        "PAUSE" | "PAUSEBREAK" => Pause,
        "COMMA" | "," => Comma,
        "DIGIT0" | "0" => Digit0,
        "DIGIT1" | "1" => Digit1,
        "DIGIT2" | "2" => Digit2,
        "DIGIT3" | "3" => Digit3,
        "DIGIT4" | "4" => Digit4,
        "DIGIT5" | "5" => Digit5,
        "DIGIT6" | "6" => Digit6,
        "DIGIT7" | "7" => Digit7,
        "DIGIT8" | "8" => Digit8,
        "DIGIT9" | "9" => Digit9,
        "EQUAL" | "=" => Equal,
        "KEYA" | "A" => KeyA,
        "KEYB" | "B" => KeyB,
        "KEYC" | "C" => KeyC,
        "KEYD" | "D" => KeyD,
        "KEYE" | "E" => KeyE,
        "KEYF" | "F" => KeyF,
        "KEYG" | "G" => KeyG,
        "KEYH" | "H" => KeyH,
        "KEYI" | "I" => KeyI,
        "KEYJ" | "J" => KeyJ,
        "KEYK" | "K" => KeyK,
        "KEYL" | "L" => KeyL,
        "KEYM" | "M" => KeyM,
        "KEYN" | "N" => KeyN,
        "KEYO" | "O" => KeyO,
        "KEYP" | "P" => KeyP,
        "KEYQ" | "Q" => KeyQ,
        "KEYR" | "R" => KeyR,
        "KEYS" | "S" => KeyS,
        "KEYT" | "T" => KeyT,
        "KEYU" | "U" => KeyU,
        "KEYV" | "V" => KeyV,
        "KEYW" | "W" => KeyW,
        "KEYX" | "X" => KeyX,
        "KEYY" | "Y" => KeyY,
        "KEYZ" | "Z" => KeyZ,
        "MINUS" | "-" => Minus,
        "PERIOD" | "." => Period,
        "QUOTE" | "'" => Quote,
        "SEMICOLON" | ";" => Semicolon,
        "SLASH" | "/" => Slash,
        "BACKSPACE" => Backspace,
        "CAPSLOCK" => CapsLock,
        "ENTER" => Enter,
        "SPACE" => Space,
        "TAB" => Tab,
        "DELETE" => Delete,
        "END" => End,
        "HOME" => Home,
        "INSERT" => Insert,
        "PAGEDOWN" => PageDown,
        "PAGEUP" => PageUp,
        "PRINTSCREEN" => PrintScreen,
        "SCROLLLOCK" => ScrollLock,
        "ARROWDOWN" | "DOWN" => ArrowDown,
        "ARROWLEFT" | "LEFT" => ArrowLeft,
        "ARROWRIGHT" | "RIGHT" => ArrowRight,
        "ARROWUP" | "UP" => ArrowUp,
        "NUMLOCK" => NumLock,
        "NUMPAD0" | "NUM0" => Numpad0,
        "NUMPAD1" | "NUM1" => Numpad1,
        "NUMPAD2" | "NUM2" => Numpad2,
        "NUMPAD3" | "NUM3" => Numpad3,
        "NUMPAD4" | "NUM4" => Numpad4,
        "NUMPAD5" | "NUM5" => Numpad5,
        "NUMPAD6" | "NUM6" => Numpad6,
        "NUMPAD7" | "NUM7" => Numpad7,
        "NUMPAD8" | "NUM8" => Numpad8,
        "NUMPAD9" | "NUM9" => Numpad9,
        "NUMPADADD" | "NUMADD" | "NUMPADPLUS" | "NUMPLUS" => NumpadAdd,
        "NUMPADDECIMAL" | "NUMDECIMAL" => NumpadDecimal,
        "NUMPADDIVIDE" | "NUMDIVIDE" => NumpadDivide,
        "NUMPADENTER" | "NUMENTER" => NumpadEnter,
        "NUMPADEQUAL" | "NUMEQUAL" => NumpadEqual,
        "NUMPADMULTIPLY" | "NUMMULTIPLY" => NumpadMultiply,
        "NUMPADSUBTRACT" | "NUMSUBTRACT" => NumpadSubtract,
        "ESCAPE" | "ESC" => Escape,
        "F1" => F1,
        "F2" => F2,
        "F3" => F3,
        "F4" => F4,
        "F5" => F5,
        "F6" => F6,
        "F7" => F7,
        "F8" => F8,
        "F9" => F9,
        "F10" => F10,
        "F11" => F11,
        "F12" => F12,
        "F13" => F13,
        "F14" => F14,
        "F15" => F15,
        "F16" => F16,
        "F17" => F17,
        "F18" => F18,
        "F19" => F19,
        "F20" => F20,
        "F21" => F21,
        "F22" => F22,
        "F23" => F23,
        "F24" => F24,
        "AUDIOVOLUMEDOWN" | "VOLUMEDOWN" => AudioVolumeDown,
        "AUDIOVOLUMEUP" | "VOLUMEUP" => AudioVolumeUp,
        "AUDIOVOLUMEMUTE" | "VOLUMEMUTE" => AudioVolumeMute,
        "MEDIAPLAY" => MediaPlay,
        "MEDIAPAUSE" => MediaPause,
        "MEDIAPLAYPAUSE" => MediaPlayPause,
        "MEDIASTOP" => MediaStop,
        "MEDIATRACKNEXT" => MediaTrackNext,
        "MEDIATRACKPREV" | "MEDIATRACKPREVIOUS" => MediaTrackPrevious,
        _ => return None,
    })
}

/// A shortcut as config.toml writes it (`Option+Cmd+/`), or None when it's off (empty).
/// It needs ⌃, ⌥ or ⌘ unless it's a function key, since the panel would otherwise take a key
/// you type; and ⌘ alone with a key is a menu shortcut in every app.
pub fn parse(text: &str) -> Result<Option<Shortcut>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let macos = crate::os::is_macos();
    let like = if macos { "\"Option+Cmd+/\" or \"Cmd+Ctrl+K\"" } else { "\"Ctrl+Alt+/\" or \"Ctrl+Shift+K\"" };
    let shortcut = parse_raw(text, macos).ok_or_else(|| format!("\"{text}\" isn't a shortcut Codealong can read. Write it like {like}."))?;
    let function_key = shortcut.key.is_function_key();
    let mods = shortcut.mods;
    if !function_key && (mods & (MOD_CONTROL | MOD_ALT | MOD_SUPER)) == 0 {
        let held = if macos { "Control, Option or Command" } else { "Ctrl, Alt or Super" };
        return Err(format!("\"{text}\" needs {held}, or it would take a key you type."));
    }
    let (switcher, menus) = if macos { (MOD_SUPER, MOD_SUPER) } else { (MOD_ALT, MOD_CONTROL) };
    if (mods & !MOD_SHIFT) == switcher && shortcut.key == KeyCode::Tab {
        return Err(if macos { "macOS keeps Cmd+Tab for switching apps." } else { "The desktop keeps Alt+Tab for switching windows." }.into());
    }
    if mods == menus && shortcut.key != KeyCode::Space && !function_key {
        let add = if macos { "Control or Option" } else { "Alt" };
        return Err(format!("\"{text}\" is a menu shortcut in most apps. Add {add}."));
    }
    Ok(Some(shortcut))
}
