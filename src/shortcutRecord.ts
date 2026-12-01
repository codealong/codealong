// Global shortcuts as config.toml writes them, as each platform labels them, and as Settings
// records a physical key press for one. These are physical desktop keys, not the windows' chords
// (platform.ts): a global shortcut is the desktop's, where `Cmd` is Super on Linux/Windows.

import { platform } from './platform';

/** Modifiers in the order macOS writes them, with each one's sign there and its name on Linux.
 *  These are keys as they are, not the windows' chords (platform.ts): a global shortcut is the
 *  desktop's, where `Cmd` is Super, as the shortcut plugin reads it. */
const MODS: [string, string, string][] = [
  ['Ctrl', '⌃', 'Ctrl'],
  ['Option', '⌥', 'Alt'],
  ['Shift', '⇧', 'Shift'],
  ['Cmd', '⌘', 'Super'],
];

const MOD_ALIASES: Record<string, string> = {
  ctrl: 'Ctrl',
  control: 'Ctrl',
  option: 'Option',
  alt: 'Option',
  shift: 'Shift',
  cmd: 'Cmd',
  command: 'Cmd',
  super: 'Cmd',
  cmdorctrl: 'Cmd',
  commandorcontrol: 'Cmd',
};

/** A modifier's name in config.toml as `MODS` has it. `CmdOrCtrl` is Ctrl off macOS, as the
 *  shortcut plugin reads it. */
function modOf(part: string): string | undefined {
  const m = MOD_ALIASES[part.toLowerCase()];
  return m === 'Cmd' && platform() !== 'mac' && /^c(md|ommand)orc(trl|ontrol)$/i.test(part) ? 'Ctrl' : m;
}

/** Keys whose names read better as symbols. */
const KEY_SYMBOLS: Record<string, string> = {
  space: 'Space',
  enter: '↩',
  tab: '⇥',
  escape: '⎋',
  esc: '⎋',
  backspace: '⌫',
  delete: '⌦',
  up: '↑',
  arrowup: '↑',
  down: '↓',
  arrowdown: '↓',
  left: '←',
  arrowleft: '←',
  right: '→',
  arrowright: '→',
  backquote: '`',
  minus: '-',
  equal: '=',
  bracketleft: '[',
  bracketright: ']',
  backslash: '\\',
  semicolon: ';',
  quote: "'",
  comma: ',',
  period: '.',
  slash: '/',
};

/** The keys Linux names in words where macOS draws a sign. */
const KEY_WORDS: Record<string, string> = { enter: 'Enter', tab: 'Tab', escape: 'Esc', esc: 'Esc', backspace: 'Backspace', delete: 'Delete' };

/** A shortcut as config.toml writes it (`Option+Cmd+/`) the way the platform shows it (⌥⌘/ on
 *  macOS, Alt+Super+/ on Linux), or null when it's off or unreadable. */
export function shortcutLabel(text: string | null | undefined): string | null {
  return shortcutKeys(text)?.join(platform() === 'mac' ? '' : '+') ?? null;
}

/** `shortcutLabel`'s keys one at a time (⌥ ⌘ /), for keycaps (primitives.tsx `Kbd`). */
export function shortcutKeys(text: string | null | undefined): string[] | null {
  const parts = (text ?? '')
    .split('+')
    .map((p) => p.trim())
    .filter(Boolean);
  if (parts.length === 0) return null;
  const mods = new Set<string>();
  let key: string | null = null;
  for (const p of parts) {
    const m = modOf(p);
    if (m) mods.add(m);
    else if (key === null) key = p;
    else return null;
  }
  if (!key) return null;
  const lower = key.toLowerCase();
  const mac = platform() === 'mac';
  const shown = (mac ? undefined : KEY_WORDS[lower]) ?? KEY_SYMBOLS[lower] ?? (/^key[a-z]$/.test(lower) ? lower.slice(3).toUpperCase() : /^digit\d$/.test(lower) ? lower.slice(5) : key.length === 1 ? key.toUpperCase() : key);
  return [...MODS.filter(([name]) => mods.has(name)).map(([, symbol, word]) => (mac ? symbol : word)), shown];
}

/** The modifiers a key event holds, as the platform shows them: ⌃⌥ on macOS, Ctrl+Alt on Linux.
 *  What Settings shows while it records a shortcut. */
export function heldSaid(e: { metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean }): string {
  const on = [e.ctrlKey, e.altKey, e.shiftKey, e.metaKey];
  const mac = platform() === 'mac';
  return MODS.filter((_, i) => on[i])
    .map(([, symbol, word]) => (mac ? symbol : word))
    .join(mac ? '' : '+');
}

/** Key codes (KeyboardEvent.code) as config.toml names them. */
function keyName(code: string): string | null {
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit\d$/.test(code)) return code.slice(5);
  if (/^F([1-9]|1\d|20)$/.test(code)) return code;
  const named: Record<string, string> = {
    Space: 'Space',
    Enter: 'Enter',
    Tab: 'Tab',
    Backspace: 'Backspace',
    Delete: 'Delete',
    ArrowUp: 'Up',
    ArrowDown: 'Down',
    ArrowLeft: 'Left',
    ArrowRight: 'Right',
    Backquote: '`',
    Minus: '-',
    Equal: '=',
    BracketLeft: '[',
    BracketRight: ']',
    Backslash: '\\',
    Semicolon: ';',
    Quote: "'",
    Comma: ',',
    Period: '.',
    Slash: '/',
  };
  return named[code] ?? null;
}

/**
 * The shortcut a key press makes, as config.toml writes it, or why it can't be one. Keys are
 * read by where they sit (`code`), so ⌥ turning letters into symbols doesn't matter. The same
 * rules as the engine's: ⌃, ⌥ or ⌘ unless it's a function key, and not ⌘ alone with a key. On
 * Linux and Windows those are Ctrl, Alt and Super (Windows' Windows key), and Ctrl alone is every
 * app's; a page on Linux never sees Super (platform.ts), so a shortcut with it is written in
 * config.toml.
 */
export function shortcutFromKey(e: { code: string; metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean }): { shortcut: string } | { error: string } | null {
  if (['MetaLeft', 'MetaRight', 'OSLeft', 'OSRight', 'ControlLeft', 'ControlRight', 'AltLeft', 'AltRight', 'ShiftLeft', 'ShiftRight', 'CapsLock', 'Fn'].includes(e.code)) return null;
  const key = keyName(e.code);
  if (!key) return { error: 'That key can’t be part of a shortcut.' };
  const fn = /^F\d+$/.test(key);
  if (platform() !== 'mac') {
    if (!fn && !e.ctrlKey && !e.altKey && !e.metaKey) return { error: 'Use Ctrl or Alt with it, or it would take a key you type.' };
    if (e.altKey && !e.ctrlKey && !e.metaKey && key === 'Tab') return { error: 'The desktop keeps Alt+Tab for switching windows.' };
    if (e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey && key !== 'Space' && !fn) return { error: `Ctrl+${shortcutLabel(key)} is a shortcut in most apps. Add Alt.` };
    const mods = [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', e.metaKey && 'Super'].filter(Boolean);
    return { shortcut: [...mods, key].join('+') };
  }
  if (!fn && !e.ctrlKey && !e.altKey && !e.metaKey) return { error: 'Use Control, Option or Command with it, or it would take a key you type.' };
  if (e.metaKey && !e.ctrlKey && !e.altKey && key === 'Tab') return { error: 'macOS keeps ⌘⇥ for switching apps.' };
  if (e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey && key !== 'Space' && !fn) return { error: `⌘${shortcutLabel(key)} is a menu shortcut in most apps. Add ⌃ or ⌥.` };
  const mods = [e.ctrlKey && 'Ctrl', e.altKey && 'Option', e.shiftKey && 'Shift', e.metaKey && 'Cmd'].filter(Boolean);
  return { shortcut: [...mods, key].join('+') };
}

/** Shortcuts macOS or common apps already use, so Settings can say what a new one would take
 *  over. Keyed by shortcutLabel's form. */
export const TAKEN: Record<string, string> = {
  '⌘Space': 'Spotlight',
  '⌥⌘Space': 'the Finder’s search window',
  '⌃Space': 'macOS’s input source switching, where it’s on',
  '⌃⌥Space': 'macOS’s input source switching, where it’s on',
  '⌃⌘Space': 'Emoji & Symbols',
  '⌥Space': 'the ChatGPT, Raycast and Alfred launchers, by default',
  // 1Password's own default moved with macOS: its keyboard shortcuts page gives ⌥⌘\ and says
  // ⇧⌘Space "on macOS 26 or earlier" (support.1password.com/keyboard-shortcuts, read 2026-11-11).
  '⇧⌘Space': '1Password’s Quick Access, by default on macOS 26 and earlier',
  '⌥⌘\\': '1Password’s Quick Access, by default on macOS after 26',
  '⇧⌘3': 'screenshots',
  '⇧⌘4': 'screenshots',
  '⇧⌘5': 'screenshots',
  '⌃↑': 'Mission Control',
  '⌃↓': 'App Exposé',
  '⌃←': 'moving between Spaces',
  '⌃→': 'moving between Spaces',
};

/** The same on Linux, as GNOME and KDE have them by default. */
export const LINUX_TAKEN: Record<string, string> = {
  'Super+Space': 'GNOME’s input source switching',
  'Alt+Space': 'the window menu',
  'Alt+F2': 'the run dialog',
  'Alt+F4': 'closing windows',
  'Ctrl+Alt+T': 'a terminal, on Ubuntu',
  'Ctrl+Alt+L': 'locking the screen, on some desktops',
  'Ctrl+Alt+Delete': 'logging out',
  'Ctrl+Alt+↑': 'moving between workspaces',
  'Ctrl+Alt+↓': 'moving between workspaces',
  'Ctrl+Alt+←': 'moving between workspaces',
  'Ctrl+Alt+→': 'moving between workspaces',
  'Super+L': 'locking the screen',
  'Super+A': 'GNOME’s app grid',
  'Super+V': 'GNOME’s notifications',
};

/** What a shortcut (as `shortcutLabel` shows it) would take over on this platform. */
export function takenFor(label: string): string | undefined {
  return (platform() === 'mac' ? TAKEN : LINUX_TAKEN)[label];
}
