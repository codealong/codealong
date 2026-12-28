// The file the preview shows, from being named to being here: looked up, asked about where macOS
// protects it, listed when it's a folder, and brought from its machine when that's another one.
// One thing at a time, and each file afresh: `Stage` says which.

import { useCallback, useEffect, useRef, useState } from 'react';
import { listFolder, lookFiles, type FilesFrom } from '../../api';
import { bringFile, Stopped } from '../../fileLooks';
import { fileView, spotId } from '../../filePreview';
import { PDF_MAX_BYTES } from '../../pdf';
import { errorText } from '../../report';
import type { FileAt, FileEntry, FolderList } from '../../types';
import type { FilesDevice } from './filesHere';

export type Stage =
  | { kind: 'looking' }
  /** macOS asks before it's read: it waits for you to say so. */
  | { kind: 'asks' }
  /** Its machine isn't connected. */
  | { kind: 'away' }
  /** It isn't there, or didn't come. */
  | { kind: 'failed'; why: string; gone: boolean }
  /** On its way from its machine. */
  | { kind: 'coming'; got: number; size: number }
  /** You stopped it on its way. */
  | { kind: 'stopped' }
  | { kind: 'folder'; list: FolderList }
  /** Its path here; null for one on another machine that can't be shown, brought only to open or
   *  save. */
  | { kind: 'file'; path: string | null };

export interface ShownFile {
  entry: FileEntry | null;
  stage: Stage;
  /** Its path here, brought first where it's still elsewhere; rejects when that's stopped. */
  get: () => Promise<string>;
  cancel: () => void;
  again: () => void;
}

/** How a file stands once it's been looked up, and looked into where that's a folder. One on
 *  another machine comes here first (`bring`), but for a kind that can't be shown. */
async function stageOf(from: FilesFrom, at: FileAt, hint: FileEntry | undefined, asked: boolean, online: boolean, bring: (entry: FileEntry) => Promise<string>): Promise<{ entry: FileEntry | null; stage: Stage }> {
  if (!online) return { entry: hint ?? null, stage: { kind: 'away' } };
  const entry = hint ?? (await lookFiles(from, [at]))[0] ?? null;
  if (!entry || entry.kind === 'gone') return { entry, stage: { kind: 'failed', why: 'It isn’t there any more.', gone: true } };
  if (entry.protected && !asked) return { entry, stage: { kind: 'asks' } };
  if (entry.kind === 'folder') {
    const list = await listFolder(from, at, asked);
    return { entry: list.folder, stage: list.folder.protected && !asked ? { kind: 'asks' } : { kind: 'folder', list } };
  }
  if (!from.away) return { entry, stage: { kind: 'file', path: entry.path } };
  const view = fileView(entry.name);
  if (view === 'binary' || (view === 'pdf' && entry.size > PDF_MAX_BYTES)) return { entry, stage: { kind: 'file', path: null } };
  return { entry, stage: { kind: 'file', path: await bring(entry) } };
}

export function useShownFile(from: FilesFrom, device: FilesDevice | null, at: FileAt, hint: FileEntry | undefined, asked: boolean): ShownFile {
  const [tries, setTries] = useState(0);
  const id = `${spotId(at)}\n${asked}\n${tries}`;
  const [state, setState] = useState<{ id: string; entry: FileEntry | null; stage: Stage }>({ id, entry: hint ?? null, stage: { kind: 'looking' } });
  const stop = useRef<AbortController | null>(null);
  const online = device?.online ?? true;

  const bring = useCallback(
    (entry: FileEntry, signal: AbortSignal) => {
      const show = (stage: Stage) => !signal.aborted && setState({ id, entry, stage });
      show({ kind: 'coming', got: 0, size: entry.size });
      return bringFile(from.key ?? '', at, asked, signal, (got, size) => show({ kind: 'coming', got, size }));
    },
    // `at` and `asked` are in `id`.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [from.key, id],
  );

  useEffect(() => {
    const mine = new AbortController();
    stop.current = mine;
    const { signal } = mine;
    const show = (stage: Stage, entry = hint ?? null) => !signal.aborted && setState({ id, entry, stage });
    show({ kind: 'looking' });
    stageOf(from, at, hint, asked, online, (entry) => bring(entry, signal)).then(({ stage, entry }) => show(stage, entry), (err: unknown) => {
      // Stopped by you, not by another file taking its place, which has a stage of its own.
      if (err instanceof Stopped) setState((was) => (was.id === id ? { ...was, stage: { kind: 'stopped' } } : was));
      else if (!signal.aborted) setState((was) => ({ id, entry: was.id === id ? was.entry : (hint ?? null), stage: { kind: 'failed', why: errorText(err), gone: false } }));
    });
    return () => mine.abort();
    // `at` and `asked` are in `id`; `online` starts it over once its machine is back, and only
    // then: one shown stays up while its machine goes away.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id, from, bring]);

  const stage: Stage = state.id === id ? state.stage : { kind: 'looking' };
  const waits = stage.kind === 'away';
  useEffect(() => {
    if (waits && online) setTries((n) => n + 1);
  }, [waits, online]);

  const entry = state.id === id ? state.entry : (hint ?? null);
  const get = async () => {
    if (stage.kind === 'file' && stage.path) return stage.path;
    if (!entry || stage.kind !== 'file') throw new Error('It isn’t here yet.');
    const mine = new AbortController();
    stop.current = mine;
    try {
      const path = await bring(entry, mine.signal);
      setState((was) => (was.id === id ? { ...was, stage: { kind: 'file', path } } : was));
      return path;
    } catch (err) {
      setState((was) => (was.id === id ? { ...was, stage } : was));
      throw err;
    }
  };
  return { entry, stage, get, cancel: () => stop.current?.abort(), again: () => setTries((n) => n + 1) };
}
