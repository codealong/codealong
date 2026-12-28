// What the names, pictures and cards in a conversation need to open a file: whose files they are
// (`FilesHere`, from the session's panel), where the item each is in sits in its conversation, or
// which page it's named in (`NamesAt`), and the one preview they open in (`useOpenFile`). Away
// from a session's panel (a todo's description, a PR), a path on this machine opens all the same,
// in a preview of its own.

import { createContext, useCallback, useContext, useMemo, useState, type ReactNode } from 'react';
import type { FilesFrom } from '../../api';
import { useLooked } from '../../fileLooks';
import { isFullPath, usePathKind } from '../../filePaths';
import { fileView } from '../../filePreview';
import { isTeammateKey } from '../../teammates';
import type { DeviceTag, FileAt, FileBundle, FileEntry, PathKind, SessionFiles } from '../../types';
import { ImagesFrom } from '../DescriptionEditor';
import { FilePreview } from './FilePreview';

export type FilesDevice = Pick<DeviceTag, 'name' | 'short' | 'color' | 'online' | 'lastSeen'>;

/** A file to open: where its session names it, with what's known of it already. */
export interface PreviewAsk {
  at: FileAt;
  entry?: FileEntry;
  /** The line to show it from. */
  line?: number | null;
  /** Open on the session's list beside it. */
  side?: boolean;
  /** The files it was handed over with, to list where the session's list hasn't got them. */
  among?: FileBundle;
  /** What stands in for a picture until it has come from another machine. */
  poster?: string;
}

export interface FilesHere {
  from: FilesFrom;
  /** The machine they're on, when it's another. */
  device: FilesDevice | null;
  /** All the session presented; null until it has said, and for one that can't. */
  presented: SessionFiles | null;
  open: (ask: PreviewAsk) => void;
}

/** A session's files, in its panel (SessionFiles.tsx). */
export const FilesHereContext = createContext<FilesHere | null>(null);

/** Where a path in the text around is named: `(path) => FileAt`, or null for one that can't be
 *  asked for from there. An agent's reply gives its place in the conversation (ThreadRows.tsx),
 *  and a page in the preview itself (FileViews.tsx). */
export const NamesAt = createContext<((path: string) => FileAt | null) | null>(null);

const HERE: FilesFrom = { key: null, away: false, roots: [] };
const byPath = (path: string): FileAt => ({ cursor: 0, n: 0, path });

/** Whose files the text around names, and how; null for a session on another machine with no way
 *  to ask it. */
export function useFilesFrom(): { from: FilesFrom; device: FilesDevice | null } | null {
  const here = useContext(FilesHereContext);
  const away = useContext(ImagesFrom);
  return useMemo(() => (here ? { from: here.from, device: here.device } : away ? null : { from: HERE, device: null }), [here, away]);
}

export interface NamedFile {
  at: FileAt;
  kind: PathKind;
  /** Its full path on its machine. */
  path: string;
  entry?: FileEntry;
  away: boolean;
}

/** The file or folder a path in the text around is, once its machine has said it's there. */
export function useNamedFile(path: string | null): NamedFile | null {
  const files = useFilesFrom();
  const names = useContext(NamesAt);
  const away = files === null || files.from.away;
  // A full path here is only looked for, as paths always were; one from a folder is found from
  // where its session works, and one on another machine by where it's named.
  const plain = path !== null && !away && isFullPath(path);
  const kind = usePathKind(plain ? path : null);
  // Nothing to take one from a folder from, it's just what's written.
  // A teammate shares the pictures a conversation shows and what was handed over, never the other
  // files it names, so those aren't asked for.
  const theirs = isTeammateKey(files?.from.key ?? '');
  const placed = path !== null && (isFullPath(path) || !!names || !!files?.from.roots.length) && !(theirs && fileView(path) !== 'image');
  const at = path === null || !files || !placed ? null : names ? names(path) : away ? null : byPath(path);
  const entry = useLooked(files?.from ?? null, plain ? null : at);
  if (path === null) return null;
  if (plain) return kind && { at: byPath(path), kind, path, away: false };
  if (!entry || entry.kind === 'gone' || !at) return null;
  // Here, it's by its full path from now on, wherever it was named from.
  return { at: away ? at : byPath(entry.path), kind: entry.kind, path: entry.path, entry, away };
}

/** Opens a file in the preview of the panel around, or, away from one, in its own (`dialog`,
 *  which the caller draws). */
export function useOpenFile(): { open: (ask: PreviewAsk) => void; dialog: ReactNode } {
  const here = useContext(FilesHereContext);
  const [ask, setAsk] = useState<PreviewAsk | null>(null);
  const alone = useCallback((a: PreviewAsk) => setAsk(a), []);
  if (here) return { open: here.open, dialog: null };
  return { open: alone, dialog: ask && <FilePreview ask={ask} from={HERE} device={null} presented={null} onClose={() => setAsk(null)} /> };
}
