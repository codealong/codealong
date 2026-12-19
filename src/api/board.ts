// Board state, pins, worktree actions, custom boards/canvases, and full-text search.

import { listen } from '@tauri-apps/api/event';
import { Pushes, type BoardPush } from '../boardPush';
import type { BoardDoc, BoardOp } from '../boards/model';
import type { Board, EditorIcon, Lost, ServerWait, TextFound } from '../types';
import type { JsonValue } from '../wire/types';
import { appCall, serverCall, inTauri, onServerEvent, onWindowEvent } from './core';

/** Who in this window hears of each board, and the pushes put together into boards for them
 *  (boardPush.ts): one listener for every `onBoard` here, so each push is put together once. */
const boardTakers = new Set<(board: Board) => void>();
const boardPushes = new Pushes(
  () => appCall('get_board'),
  (board) => boardTakers.forEach((take) => take(board)),
);
let boardListener: Promise<(() => void) | null> | null = null;

export async function getBoard(): Promise<Board> {
  if (inTauri) {
    const board: Board = await appCall('get_board');
    boardPushes.saw(board);
    return board;
  }
  const res = await fetch('./board.json');
  if (!res.ok) throw new Error('No board.json next to the page. Run the app with `npm run tauri dev`.');
  return (await res.json()) as Board;
}

/** What the app's start waits on while the windows have no board yet (view.rs `ServerWait`), with
 *  this machine's load read now: null once the server's board is in, and outside the app. */
export async function serverWait(): Promise<ServerWait | null> {
  if (!inTauri) return null;
  return appCall('server_wait');
}

/** Stops waiting on Codealong's server switching builds: it's ended, with the agents and terminals
 *  it carries over, and a fresh one starts (serve.rs `start_fresh`). */
export async function startServerFresh(): Promise<void> {
  if (!inTauri) return;
  await appCall('start_server_fresh');
}

/** Rechecks the Mac's DNS notice and asks macOS to flush the cache if still needed. */
export async function flushDns(): Promise<string> {
  return appCall('flush_dns');
}

/** Calls `cb` as what the start waits on changes, null once the board is in; `listening` once
 *  it's heard, so a read made then misses no change. */
export function onServerWait(cb: (wait: ServerWait | null) => void, listening?: () => void): () => void {
  return onServerEvent('server-wait', cb, listening);
}

/** A board this window was handed whole (the quick panel's open): what the next push changes. */
export function boardSeen(board: Board): void {
  boardPushes.saw(board);
}

/** Calls `cb` with every board the engine publishes. Returns an unsubscribe function. Tauri
 *  takes a moment to start listening; `listening` is called once it has, so a board read then
 *  can't miss a push that came before the listening began (followBoard.ts). */
export function onBoard(cb: (board: Board) => void, listening?: () => void): () => void {
  if (!inTauri) {
    listening?.();
    return () => {};
  }
  let cancelled = false;
  boardTakers.add(cb);
  // Failing, it hears no pushes, but the window still reads the board once.
  const started = (boardListener ??= listen<BoardPush>('board', (e) => boardPushes.take(e.payload)).catch(() => null));
  void started.then(() => {
    if (!cancelled) listening?.();
  });
  return () => {
    cancelled = true;
    boardTakers.delete(cb);
    // The last one here stops listening, so a window that isn't following isn't sent the pushes.
    if (boardTakers.size === 0 && boardListener === started) {
      boardListener = null;
      void started.then((unlisten) => unlisten?.());
    }
  };
}

export async function refresh(): Promise<void> {
  if (!inTauri) return;
  await serverCall('refresh');
}

/** The installed editors' app icons (editors.rs), drawn once a run. */
export async function editorIcons(): Promise<EditorIcon[]> {
  if (!inTauri) return [];
  return appCall('editor_icons');
}

export async function openTarget(laneId: string, targetId: string): Promise<void> {
  if (!inTauri) return;
  await appCall('open_target', { laneId, targetId });
}

/** Saves the whole pinned list, in order. */
export async function setPinned(keys: string[]): Promise<void> {
  if (!inTauri) return;
  await serverCall('set_pinned', { keys });
}

/** Saves the whole list of pinned worktrees (lane ids), in order. */
export async function setPinnedWorktrees(ids: string[]): Promise<void> {
  if (!inTauri) return;
  await serverCall('set_pinned_worktrees', { ids });
}

/** Saves the whole list of pinned PRs (`owner/name#number`), in order. */
export async function setPinnedPrs(keys: string[]): Promise<void> {
  if (!inTauri) return;
  await serverCall('set_pinned_prs', { keys });
}

/** Sets a worktree's preview URL and the Chrome profile it opens in over its project's (null
 *  for the project's), or clears them with a null URL. Resolves with the time of the board that
 *  shows it, or null when the engine didn't say in time. */
export async function setPreview(laneId: string, url: string | null, port: number | null, chromeProfile: string | null): Promise<number | null> {
  if (!inTauri) return null;
  return serverCall('set_preview', { laneId, url, port, chromeProfile });
}

/** Marks a worktree reusable or not (reusable.rs). Resolves with the time of the board that
 *  shows it, or null when the engine didn't say in time. */
export async function setReusable(laneId: string, on: boolean): Promise<number | null> {
  if (!inTauri) return null;
  return serverCall('set_reusable', { laneId, on });
}

/** What removing a worktree came to, or with `dryRun` would (actions.rs `remove_worktree`):
 *  whether it's gone (or can go), what happened in a sentence, and what ran (or would), in order.
 *  `noted` when it went but not all as asked (the rest of the repo's teardown failed), which the
 *  message says. `lost` names what only it has: what keeps it, or what Delete would throw away. */
export interface Removal {
  removed: boolean;
  message: string;
  steps: string[];
  noted?: boolean;
  lost?: Lost | null;
  /** A dry run's: when it was last used, its archived sessions and its folder's making counted. */
  used?: number | null;
}

/** Removes a worktree when nothing in it would be lost, through the repo's own WorktreeRemove
 *  hook when it has one (the engine's cleanup.rs), on the device it's on; with `dryRun`, only
 *  says whether it can go and what would run. One that stays answers why, `removed` false. */
export async function removeWorktree(laneId: string, dryRun: boolean): Promise<Removal> {
  if (!inTauri) return { removed: false, message: '', steps: [] };
  return serverCall('remove_worktree', { laneId, dryRun });
}

/** Calls `cb` when File › Clean up worktrees… asks this window to show its dialog. */
export function onCleanUpWorktrees(cb: () => void): () => void {
  return onWindowEvent('clean-up-worktrees', () => cb());
}

/** Delete worktree: removes a worktree with what only it has, forced, and its branch (the
 *  engine's cleanup.rs `discard`), once you've been shown what it would lose: `seen` is that
 *  answer's `lost.stamp`, and one that changed since stays. With `dryRun`, says what it would lose
 *  and what would run, `removed` false where it can't be deleted (a main checkout, a reusable
 *  worktree, one a session runs in). */
export async function deleteWorktree(laneId: string, dryRun: boolean, seen = ''): Promise<Removal> {
  if (!inTauri) return { removed: false, message: '', steps: [] };
  return serverCall('delete_worktree', { laneId, dryRun, seen });
}

/** A project's boards as they were made, without their canvases (boards.rs `list`). */
export async function boardsList(project: string): Promise<BoardDoc[]> {
  if (!inTauri) return [];
  return (await serverCall('boards_list', { project })) ?? [];
}

/** What a change to a board did: the board as it is now, or null once it's deleted. */
export interface BoardApplied {
  board: BoardDoc | null;
  id: string;
  project: string;
  /** The project it left, when it moved to this one. */
  left?: string | null;
}

/** A change to a board (boards.rs `apply`). Every window then reads its project's boards again. */
export async function boardOp(op: BoardOp): Promise<BoardApplied | null> {
  if (!inTauri) return null;
  return serverCall('board_op', { op });
}

/** Calls `cb` when a board changed (boards.rs `changed`): from another window, the command, or
 *  this window (`from` names it; null for the command). */
export function onBoardsChanged(cb: (changed: { project: string; id: string; from: string | null }) => void): () => void {
  return onWindowEvent('boards-changed', cb);
}

/** A board's canvas as last saved (src/canvas/model.ts), or null when it has none yet. */
export async function canvasLoad(board: string): Promise<unknown> {
  if (!inTauri) return null;
  return serverCall('canvas_load', { board });
}

/** Saves a board's canvas. */
export async function canvasSave(board: string, doc: unknown): Promise<void> {
  if (!inTauri) return;
  await serverCall('canvas_save', { board, doc: doc as never });
}

/** Calls `cb` when another window saved a board's canvas (calls.rs `canvas_save`), so one showing
 *  the same board reads it again. */
export function onCanvasSaved(cb: (saved: { board: string; from: string }) => void): () => void {
  return onWindowEvent('canvas-saved', cb);
}

/** A `codealong board show|move|arrange` request, which the engine hands the main window
 *  (boards.rs `ask`), about a board by id, in its project. */
export interface BoardAsk {
  id: number;
  board: string;
  project: string;
  ask: unknown;
}

/** Calls `cb` with each `codealong board …` request the engine hands this window. */
export function onBoardAsk(cb: (ask: BoardAsk) => void): () => void {
  return onWindowEvent('board-ask', cb);
}

/** Answers a `codealong board …` request: its result, or why there's none. */
export async function boardAnswer(id: number, answer: { result: unknown } | { error: string }): Promise<void> {
  if (!inTauri) return;
  await appCall('board_answer', {
    id,
    ...('error' in answer ? { result: null, error: answer.error } : { result: (answer.result ?? null) as JsonValue, error: null }),
  });
}

/** Sessions whose prompts and replies have every word (search.rs). */
export async function searchText(words: string[]): Promise<TextFound> {
  if (!inTauri) return { hits: [], building: false, off: true };
  return serverCall('search_text', { words });
}
