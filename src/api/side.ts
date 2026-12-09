// Side conversations for sessions and PRs, and their popped-out windows.

import type { Side, SideKept } from '../types';
import { appCall, serverCall, inTauri, onServerEvent } from './core';

/** Asks something about a session on the side (side.rs): a throwaway copy of its conversation
 *  answers, and the session carries on, unaware. Asked as one of its side conversations is read
 *  (`from`, its id), it goes on in that one. Resolves with the side conversation, the question in
 *  it; the answer comes through `onSide`. */
export async function sideAsk(key: string, text: string, from: string | null, seen = false, now = false): Promise<Side> {
  if (!inTauri) throw new Error('A side conversation needs the app.');
  return serverCall('side_ask', { key, text, from, seen, now });
}

/** Stops a session's running side conversation turn (the open one, or `from` when viewing a closed
 *  one still answering), returning any queued question texts that were drained. */
export async function sideStop(key: string, from: string | null = null): Promise<string[]> {
  if (!inTauri) return [];
  return serverCall('side_stop', { key, from });
}

/** Removes a queued question (`id`) from a session's side conversation, returning its text. */
export async function sideUnqueue(key: string, id: string): Promise<string> {
  if (!inTauri) throw new Error('A side conversation needs the app.');
  return serverCall('side_unqueue', { key, id });
}

/** Sends a queued question (`id`) immediately in a session's running side conversation. */
export async function sideSteer(key: string, id: string): Promise<Side> {
  if (!inTauri) throw new Error('A side conversation needs the app.');
  return serverCall('side_steer', { key, id });
}

/** A session's side conversation, if it has one. */
export async function sideGet(key: string): Promise<Side | null> {
  if (!inTauri) return null;
  return serverCall('side_get', { key });
}

/** The side conversations kept for a session, the latest first: the open one too, as far as it's
 *  been answered. */
export async function sidePast(key: string): Promise<SideKept[]> {
  if (!inTauri) return [];
  return serverCall('side_past', { key });
}

/** Forgets a kept side conversation. */
export async function sideForget(key: string, id: string): Promise<void> {
  if (!inTauri) return;
  await serverCall('side_forget', { key, id });
}

/** Closes a session's side conversation: a copy that's answering answers what it was asked and
 *  then ends (side.rs `close`), and what was said is kept to read. */
export async function sideClose(key: string): Promise<void> {
  if (!inTauri) return;
  await serverCall('side_close', { key });
}

/** Asks about a PR (its key, `owner/name#number`) in a conversation of its own on `account`, on
 *  `model` and at `effort` where they're picked (side.rs `ask_pr`): an agent that reads the PR and
 *  its code and changes nothing. Returns the conversation with the question in it; the answer
 *  comes through `onSide`. A conversation that's open goes on on what it was made on, and one read
 *  as it's asked (`from`, its id) goes on in that one. */
export async function prSideAsk(key: string, { account, model, effort }: { account: string; model: string | null; effort: string | null }, text: string, from: string | null): Promise<Side> {
  if (!inTauri) throw new Error('Asking about a PR needs the app.');
  return serverCall('pr_side_ask', { key, account, model, effort, text, from });
}

/** Closes a PR's conversation: an agent that's answering answers what it was asked and then ends,
 *  and what was said is kept to read. */
export async function prSideClose(key: string): Promise<void> {
  if (!inTauri) return;
  await serverCall('pr_side_close', { key });
}

/** Calls `cb` as a side conversation changes: a question, more of its answer, its end (one with
 *  no turns). */
export function onSide(cb: (side: Side) => void): () => void {
  return onServerEvent('side', cb);
}

/** Pops a session's side conversation out into a window of its own beside this one (kept.rs
 *  `pop_side`), or brings the one it has forward; with `keys` it takes the keyboard. */
export async function sideWindow(key: string, keys: boolean): Promise<void> {
  if (!inTauri) throw new Error('A side conversation’s window needs the app.');
  await appCall('side_window', { key, keys });
}

/** The sessions whose side conversations have windows of their own. */
export async function sideWindows(): Promise<string[]> {
  if (!inTauri) return [];
  return appCall('side_windows');
}

/** Calls `cb` with the sessions whose side conversations have windows of their own, as a window
 *  pops out or closes. */
export function onSideWindows(cb: (keys: string[]) => void): () => void {
  return onServerEvent('side-windows', cb);
}
