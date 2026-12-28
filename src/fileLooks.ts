// Files looked up for the names in a conversation and the cards of what it presented: what each is
// (`useLooked`), asked once for all that come up together, and a file on another machine brought here
// (`bringFile`). A window keeps what it heard; a file that wasn't there is asked about again when it
// next shows, a while later, since an agent often names one before writing it. Another machine is
// asked in turn, a couple of things at once (awayPictures.ts `inTurn`), as it sends one at a time.

import { useEffect, useReducer } from 'react';
import { LOOKS_AT_ONCE, lookFiles, pullFile, type FilesFrom } from './api';
import { spotId } from './filePreview';
import type { FileAt, FileBundle, FileEntry } from './types';
import { inTurn } from './ui/awayPictures';

const heard = new Map<string, { entry: FileEntry | null; at: number }>();
const KEEP = 4000;
const AGAIN_MS = 30_000;
const waiting = new Map<string, Set<() => void>>();
/** What to ask next, by whose it is, gathered while the page draws. */
let asking: Map<string, { from: FilesFrom; files: Map<string, FileAt> }> | null = null;

const whose = (from: FilesFrom) => [from.away ? from.key : 'here', ...from.roots].join('\n');
const lookKey = (from: FilesFrom, at: FileAt) => `${whose(from)}\n${spotId(from.away ? at : { ...at, cursor: 0, n: 0 })}`;

function hear(key: string, entry: FileEntry | null) {
  heard.delete(key);
  heard.set(key, { entry, at: Date.now() });
  if (heard.size > KEEP) heard.delete(heard.keys().next().value as string);
  waiting.get(key)?.forEach((cb) => cb());
}

function flush() {
  const all = asking;
  asking = null;
  for (const { from, files } of all?.values() ?? []) {
    const each = [...files];
    for (let i = 0; i < each.length; i += LOOKS_AT_ONCE) {
      const some = each.slice(i, i + LOOKS_AT_ONCE);
      const ask = () => lookFiles(from, some.map(([, at]) => at));
      const said = (entries: (FileEntry | null)[]) => some.forEach(([key], j) => hear(key, entries[j] ?? null));
      // Not heard is not there, and asked again later: a machine that's away, or from before it
      // could say, leaves the names in its conversation as they're written.
      (from.away && from.key ? inTurn(from.key, ask) : ask()).then(said, () => said([]));
    }
  }
}

function ask(from: FilesFrom, key: string, at: FileAt) {
  if (!asking) {
    asking = new Map();
    setTimeout(flush, 0);
  }
  const line = asking.get(whose(from)) ?? { from, files: new Map<string, FileAt>() };
  asking.set(whose(from), line);
  line.files.set(key, at);
}

/** What a session's list says of each file, so its cards needn't ask. */
export function heardOf(from: FilesFrom, bundles: FileBundle[]) {
  for (const b of bundles) for (const f of b.files) hear(lookKey(from, { cursor: b.cursor, n: b.n, path: f.path }), f);
}

/** What was heard of the file at `at`, for what's done once it shows: as `useLooked` says it. */
export const heardAt = (from: FilesFrom, at: FileAt): FileEntry | null | undefined => heard.get(lookKey(from, at))?.entry;

/** What the file at `at` is: null for nothing there, undefined until it's heard. */
export function useLooked(from: FilesFrom | null, at: FileAt | null): FileEntry | null | undefined {
  const [, again] = useReducer((n: number) => n + 1, 0);
  const key = from && at ? lookKey(from, at) : null;
  useEffect(() => {
    if (!key || !from || !at) return;
    const cbs = waiting.get(key) ?? new Set();
    waiting.set(key, cbs);
    cbs.add(again);
    const was = heard.get(key);
    if (!was || (was.entry === null && Date.now() - was.at > AGAIN_MS)) ask(from, key, at);
    return () => {
      cbs.delete(again);
      if (cbs.size === 0) waiting.delete(key);
    };
    // `from` and `at` are in the key.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  return key ? heard.get(key)?.entry : undefined;
}

/** What `bringFile` rejects with when it was stopped: nobody needs telling. */
export class Stopped extends Error {}

/** Brings a file here from another machine, saying how far along it is; where it is here. Stopped
 *  (`signal`), it rejects, and what came is gone on from next time. */
export async function bringFile(key: string, at: FileAt, asked: boolean, signal?: AbortSignal, onCome?: (got: number, size: number) => void): Promise<string> {
  // Stopped at once, not when the part on its way is in: that one is kept, and gone on from.
  const over = new Promise<never>((_, reject) => signal?.addEventListener('abort', () => reject(new Stopped()), { once: true }));
  over.catch(() => {});
  for (;;) {
    if (signal?.aborted) throw new Stopped();
    const { got, size, path } = await Promise.race([pullFile(key, at, asked), over]);
    onCome?.(got, size);
    if (path) return path;
  }
}
