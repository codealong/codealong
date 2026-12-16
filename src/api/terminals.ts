// Codealong's own embedded terminals and popped-out terminal windows (terminals.rs).

import type { TerminalFrame, TerminalGlance, TerminalInput, TerminalSize, TerminalTheme } from '../types';
import { appCall, serverCall, inTauri, onServerEvent } from './core';

/** A session's terminals of Codealong's own: for one on another Mac, as that Mac lists them, by
 *  their ids here (remote_terminals.rs). This Mac's are on the board (`Board.terminals`). */
export async function sessionTerminals(key: string): Promise<TerminalGlance[]> {
  if (!inTauri) return [];
  return serverCall('session_terminals', { key });
}

/** Opens a terminal of Codealong's own for a session (terminals.rs), in `folder`: a shell, or
 *  `command` run in one, at the size the window measured and in its colors. */
export async function terminalOpen(key: string, folder: string, command: string | null, size: TerminalSize | null, theme: TerminalTheme | null): Promise<TerminalGlance> {
  if (!inTauri) throw new Error('A terminal needs the app.');
  return serverCall('terminal_open', { key, folder, command, size, theme });
}

/** This window shows a terminal (`on`), which sends it its frames while it says so again every
 *  few seconds; or it stops. */
export async function terminalWatch(id: string, on: boolean): Promise<void> {
  if (!inTauri) return;
  await serverCall('terminal_watch', { id, on });
}

/** What was typed or done with the mouse in a terminal, in order. */
export async function terminalInput(id: string, inputs: TerminalInput[]): Promise<void> {
  if (!inTauri) return;
  await serverCall('terminal_input', { id, inputs });
}

/** Pastes into a terminal: false when the text could run commands as it's pasted and `force`
 *  wasn't given. */
export async function terminalPaste(id: string, text: string, force: boolean): Promise<boolean> {
  if (!inTauri) return true;
  return serverCall('terminal_paste', { id, text, force });
}

export async function terminalResize(id: string, size: TerminalSize): Promise<void> {
  if (!inTauri) return;
  await serverCall('terminal_resize', { id, size });
}

export async function terminalTheme(id: string, theme: TerminalTheme): Promise<void> {
  if (!inTauri) return;
  await serverCall('terminal_theme', { id, theme });
}

/** The text selected in a terminal. */
export async function terminalCopy(id: string): Promise<string | null> {
  if (!inTauri) return null;
  return serverCall('terminal_copy', { id });
}

/** Pops a session's terminal out of the drawer into a window of its own beside this one (kept.rs
 *  `pop_terminal`), or brings the one it has forward; with `keys` it takes the keyboard. */
export async function terminalWindow(key: string, id: string, keys: boolean): Promise<void> {
  if (!inTauri) return;
  await appCall('terminal_window', { key, id, keys });
}

/** Puts a popped-out terminal back in its drawer: its window closes. */
export async function terminalPutBack(id: string): Promise<void> {
  if (!inTauri) return;
  await appCall('terminal_put_back', { id });
}

/** The terminals that have windows of their own. */
export async function terminalWindows(): Promise<string[]> {
  if (!inTauri) return [];
  return appCall('terminal_windows');
}

/** Calls `cb` with the terminals that have windows of their own, as that changes. */
export function onTerminalWindows(cb: (ids: string[]) => void): () => void {
  return onServerEvent('terminal-windows', cb);
}

/** The terminal a kept window shows, for its page. */
export async function keptTerminal(): Promise<string | null> {
  if (!inTauri) return null;
  return appCall('kept_terminal');
}

/** Everything a terminal holds as text, scrollback included. */
export async function terminalText(id: string): Promise<string> {
  if (!inTauri) return '';
  return serverCall('terminal_text', { id });
}

/** Closes a terminal, hanging up on what runs in it. */
export async function terminalClose(id: string): Promise<void> {
  if (!inTauri) return;
  await serverCall('terminal_close', { id });
}

/** Calls `cb` with each frame of the terminals this window shows. */
export function onTerminalFrame(cb: (frame: TerminalFrame) => void): () => void {
  return onServerEvent('terminal-frame', cb);
}
