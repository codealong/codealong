// What the file preview (ui/filePreview/) shows and in what order, as pure functions: what a file
// is shown as and called, what a folder and a session's list come to in words, and the way from one
// file to the next: the rows of the list, the pictures the arrows turn through, a folder's path.
// A file is known by where its session names it (`FileAt`): on whichever machine, the same way.

import { count } from './format';
import { fileQuery, marks, type FileQuery } from './prFiles';
import { mediaKind } from './sentFiles';
import type { FileAt, FileBundle, FileEntry, FolderHolds, FolderList, FolderTree } from './types';

/** What a file is shown as. `binary` is one Codealong can't show; `text` one it takes for text,
 *  until reading it says otherwise. */
export type FileView = 'image' | 'video' | 'audio' | 'markdown' | 'html' | 'pdf' | 'text' | 'binary';

const extOf = (name: string) => {
  const dot = name.lastIndexOf('.');
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : '';
};

/** Kinds of file that aren't text and that Codealong has no view for: what one is, and what
 *  several are, for "Codealong can’t show 3D models". */
const CANT: Record<string, [string, string]> = {
  glb: ['3D model (glTF binary)', '3D models'],
  stl: ['3D model (STL)', '3D models'],
  usdz: ['3D model (USDZ)', '3D models'],
  blend: ['Blender file', 'Blender files'],
  zip: ['ZIP archive', 'archives'],
  gz: ['Gzip archive', 'archives'],
  tgz: ['Gzip archive', 'archives'],
  tar: ['Tar archive', 'archives'],
  dmg: ['Disk image', 'disk images'],
  docx: ['Word document', 'Word documents'],
  xlsx: ['Excel workbook', 'spreadsheets'],
  pptx: ['PowerPoint deck', 'presentations'],
  key: ['Keynote deck', 'presentations'],
  numbers: ['Numbers spreadsheet', 'spreadsheets'],
  pages: ['Pages document', 'Pages documents'],
  psd: ['Photoshop file', 'Photoshop files'],
  sketch: ['Sketch file', 'Sketch files'],
  fig: ['Figma file', 'Figma files'],
  tiff: ['TIFF', 'TIFF images'],
  tif: ['TIFF', 'TIFF images'],
  sqlite: ['SQLite database', 'databases'],
  db: ['Database', 'databases'],
  woff: ['WOFF font', 'fonts'],
  woff2: ['WOFF2 font', 'fonts'],
  ttf: ['TrueType font', 'fonts'],
  otf: ['OpenType font', 'fonts'],
  wasm: ['WebAssembly', 'compiled code'],
};

/** What kinds of text are called, where that isn't their extension in capitals. */
const NAMED: Record<string, string> = {
  md: 'Markdown',
  markdown: 'Markdown',
  htm: 'HTML',
  jpg: 'JPEG',
  webp: 'WebP',
  ts: 'TypeScript',
  tsx: 'TypeScript',
  js: 'JavaScript',
  jsx: 'JavaScript',
  mjs: 'JavaScript',
  py: 'Python',
  rs: 'Rust',
  go: 'Go',
  rb: 'Ruby',
  swift: 'Swift',
  sh: 'Shell script',
  yml: 'YAML',
  txt: 'Text',
  log: 'Log',
  webm: 'WebM',
};

export function fileView(name: string): FileView {
  const media = mediaKind(`/${name}`);
  if (media) return media;
  const ext = extOf(name);
  if (ext === 'md' || ext === 'markdown') return 'markdown';
  if (ext === 'html' || ext === 'htm') return 'html';
  if (ext === 'pdf') return 'pdf';
  return Object.hasOwn(CANT, ext) ? 'binary' : 'text';
}

/** What kind of file it is: `PNG`, `Markdown`, `3D model (glTF binary)`. */
export function typeWord(name: string): string {
  const ext = extOf(name);
  if (Object.hasOwn(CANT, ext)) return CANT[ext][0];
  if (Object.hasOwn(NAMED, ext)) return NAMED[ext];
  return ext && ext.length <= 6 ? ext.toUpperCase() : 'File';
}

/** What Codealong can't show, as a sentence says it. */
export const cantShow = (name: string) => (Object.hasOwn(CANT, extOf(name)) ? CANT[extOf(name)][1] : 'this kind of file');

const ICONS: Record<FileView, string> = { image: 'photo', video: 'movie', audio: 'music', markdown: 'file-text', html: 'world', pdf: 'file-text', text: 'code', binary: 'box' };
const PROSE = new Set(['', 'txt', 'log', 'rtf']);

export function iconOf(entry: Pick<FileEntry, 'name' | 'kind'>): string {
  if (entry.kind === 'folder') return 'folder';
  const view = fileView(entry.name);
  return view === 'text' && PROSE.has(extOf(entry.name)) ? 'file-text' : ICONS[view];
}

/** A file's size as the Finder says it: `812 bytes`, `2.1 KB`, `214 KB`, `1.8 MB`. */
export function sizeWords(bytes: number): string {
  if (bytes < 1000) return count(bytes, 'byte');
  const units = ['KB', 'MB', 'GB', 'TB'];
  let n = bytes / 1000;
  let unit = 0;
  while (n >= 999.5 && unit < units.length - 1) {
    n /= 1000;
    unit += 1;
  }
  return `${n < 10 || (unit > 0 && n < 100) ? n.toFixed(1) : Math.round(n)} ${units[unit]}`;
}

/** What a transfer has brought of what: `1.1 of 2.6 MB`. */
export function comingWords(got: number, size: number): string {
  const [n, unit] = sizeWords(size).split(' ');
  const per = { byte: 1, bytes: 1, KB: 1e3, MB: 1e6, GB: 1e9, TB: 1e12 }[unit] ?? 1;
  return `${n.includes('.') ? (got / per).toFixed(1) : Math.round(got / per)} of ${n} ${unit}`;
}

/** What a folder holds: `6 images, 1 file`. */
export function holdsWords(holds: FolderHolds): string {
  const parts = [holds.images > 0 && count(holds.images, 'image'), holds.others > 0 && count(holds.others, 'file')].filter(Boolean);
  if (parts.length === 0) return holds.more ? 'Many folders' : 'Empty';
  return `${parts.join(', ')}${holds.more ? ' and more' : ''}`;
}

/** How many a folder holds, for its row in the list. */
export const holdsCount = (holds: FolderHolds) => `${(holds.images + holds.others).toLocaleString('en-US')}${holds.more ? '+' : ''}`;

/** What a session presented, by what it named, however much its folders hold: `4 files, 2
 *  folders`. One presented again counts once. Null for none. */
export function presentedWords(bundles: FileBundle[]): string | null {
  const named = new Map(bundles.flatMap((b) => b.files.map((f) => [f.path, f.kind === 'folder'] as const)));
  const folders = [...named.values()].filter(Boolean).length;
  const files = named.size - folders;
  return [files > 0 && count(files, 'file'), folders > 0 && count(folders, 'folder')].filter(Boolean).join(', ') || null;
}

/** One a folder's filter leaves: `dir` is the way from the folder to the one it's in (`src/ui/`),
 *  empty for the folder's own, and `marks` where the words fall in that and its name together (a
 *  folder's with its slash, as it shows). */
export interface EntryHit {
  dir: string;
  entry: FileEntry;
  marks: [number, number][];
}

/** Whether a filter leaves what's called `name` in `dir`, and where its words fall: the whole way to
 *  it holds every word typed, as a PR's files are filtered (prFiles.ts), and none that comes after a
 *  `-`. One of the words is in its own name, at least in part, or a folder's name would bring up all
 *  that's in it. Null for one it leaves out. */
function hitOf({ want, skip }: FileQuery, dir: string, name: string): [number, number][] | null {
  const way = `${dir}${name}`.toLowerCase();
  if (!want.every((w) => way.includes(w)) || skip.some((w) => way.includes(w))) return null;
  const found = marks(`${dir}${name}`, want);
  return !dir || found.some(([, to]) => to > dir.length) ? found : null;
}

/** What a folder's filter leaves of `entries`, those right in it, in their order. */
export function filterEntries(entries: FileEntry[], text: string): EntryHit[] {
  const query = fileQuery(text);
  return entries.flatMap((entry) => {
    const found = hitOf(query, '', entry.kind === 'folder' ? `${entry.name}/` : entry.name);
    return found ? [{ dir: '', entry, marks: found }] : [];
  });
}

/** What a folder's filter leaves of all that's under it (`tree`), the nearest first, but for what
 *  its own list has. Nothing until there's a word to find: all that's under it isn't an answer. */
export function filterTree({ folder, entries }: FolderList, tree: FolderTree, text: string): EntryHit[] {
  const query = fileQuery(text);
  if (query.want.length === 0) return [];
  const listed = new Set(entries.map((e) => e.name));
  const under = (dir: string, name: string, kind: 'file' | 'folder', size: number): EntryHit[] => {
    if (!dir && listed.has(name)) return [];
    const found = hitOf(query, dir, kind === 'folder' ? `${name}/` : name);
    const way = `${dir}${name}`;
    return found ? [{ dir, entry: { path: `${folder.path}/${way}`, shown: `${folder.shown}/${way}`, name, kind, size, changed: 0 }, marks: found }] : [];
  };
  return tree.folders.flatMap(({ way, files }) => {
    const cut = way.lastIndexOf('/') + 1;
    return [...(way ? under(way.slice(0, cut), way.slice(cut), 'folder', 0) : []), ...files.flatMap((f) => under(way && `${way}/`, f.name, 'file', f.size))];
  });
}

/** The folders a tree names and doesn't go into, by name, each once: `node_modules/, target/`. */
export function shutWords(tree: FolderTree): string | null {
  return [...new Set(tree.folders.filter((f) => f.shut).map((f) => `${lastOf(f.way)}/`))].join(', ') || null;
}

// ---- Where a file is ----

/** A file's place, to tell it from the others by. */
export const spotId = (at: FileAt): string => [at.cursor, at.n, at.path, at.asset ?? '', at.entry ?? ''].join('\n');

/** The folder or file its session names, which it's in or of: what you say to show once is all
 *  that's in it. */
export const namedId = (at: FileAt): string => spotId({ ...at, entry: undefined });

/** `name` in the folder at `at`. */
export const inside = (at: FileAt, name: string): FileAt => ({ ...at, entry: at.entry ? `${at.entry.replace(/\/$/, '')}/${name}` : name });

/** The folder one inside a folder is in; null for one its session named by itself. */
export function folderOf(at: FileAt): FileAt | null {
  if (!at.entry) return null;
  const cut = at.entry.lastIndexOf('/');
  return { ...at, entry: cut > 0 ? at.entry.slice(0, cut) : undefined };
}

const lastOf = (path: string) => {
  const p = path.replace(/[\\/]+$/, '');
  return p.slice(Math.max(p.lastIndexOf('/'), p.lastIndexOf('\\')) + 1) || p;
};

/** The way to a file from the folder its session names, which is as far up as there is: each
 *  folder on it, that one first. None for a file named by itself. */
export function crumbsOf(at: FileAt): { name: string; at: FileAt }[] {
  if (!at.entry) return [];
  const parts = at.entry.split('/').filter(Boolean);
  const root = { ...at, entry: undefined };
  return [{ name: lastOf(at.asset || at.path), at: root }, ...parts.slice(0, -1).map((name, i) => ({ name, at: { ...at, entry: parts.slice(0, i + 1).join('/') } }))];
}

/** The folder a file is in, short enough for a line under its name: the first two parts and the
 *  last two of a long one. */
export function parentOf(shown: string): string {
  const cut = Math.max(shown.lastIndexOf('/'), shown.lastIndexOf('\\'));
  const folder = cut > 0 ? shown.slice(0, cut) : shown.slice(0, cut + 1);
  const parts = folder.split('/');
  return parts.length > 6 ? [...parts.slice(0, 3), '…', ...parts.slice(-2)].join('/') : folder;
}

/** A session's list, with the files the one opened is `among` where the list hasn't got them all: a
 *  card of an earlier session of a bot's, in its conversation, or of a machine that can't list them. */
export function listWith(bundles: FileBundle[], among?: FileBundle): FileBundle[] {
  const has = (path: string) => bundles.some((b) => b.files.some((f) => f.path === path));
  if (!among || among.files.every((f) => has(f.path))) return bundles;
  return [...bundles, among].sort((a, b) => a.at - b.at);
}

/** Where a file is in a session's list, when it's one it presented, however it was named: a path in
 *  a reply, or in a document. So the list says it's the one shown, and the arrows go on from it. */
export function listedAt(bundles: FileBundle[], at: FileAt, entry?: FileEntry): { at: FileAt; entry?: FileEntry } {
  const path = entry?.path ?? (at.entry || at.asset ? null : at.path);
  const named = bundles.flatMap((b) => b.files.filter((f) => f.path === path).map((f) => ({ at: { cursor: b.cursor, n: b.n, path: f.path }, entry: f })));
  // Presented more than once, it's where it was opened from, else the latest.
  return named.find((f) => spotId(f.at) === spotId(at)) ?? named.pop() ?? { at, entry };
}

// ---- From one file to the next ----

export interface FileRow {
  at: FileAt;
  entry: FileEntry;
  /** How far in it is: 0 for what a session named. */
  depth: number;
}

/** What's in a folder that was listed, as rows; its own folders' too, where they're open. */
function rowsIn(at: FileAt, lists: ReadonlyMap<string, FolderList>, open: ReadonlySet<string>, depth: number): FileRow[] {
  return (lists.get(spotId(at))?.entries ?? []).flatMap((entry) => rowOf(inside(at, entry.name), entry, lists, open, depth));
}

function rowOf(at: FileAt, entry: FileEntry, lists: ReadonlyMap<string, FolderList>, open: ReadonlySet<string>, depth: number): FileRow[] {
  return [{ at, entry, depth }, ...(entry.kind === 'folder' && open.has(spotId(at)) ? rowsIn(at, lists, open, depth + 1) : [])];
}

/** A session's list: each bundle with its rows, what's in an open folder under it. */
export function listedRows(bundles: FileBundle[], lists: ReadonlyMap<string, FolderList>, open: ReadonlySet<string>): { bundle: FileBundle; rows: FileRow[] }[] {
  return bundles.map((bundle) => ({ bundle, rows: bundle.files.flatMap((f) => rowOf({ cursor: bundle.cursor, n: bundle.n, path: f.path }, f, lists, open, 0)) }));
}

const isImage = (r: FileRow) => r.entry.kind === 'file' && fileView(r.entry.name) === 'image';

/** The pictures the arrows turn through from `at`: all a session presented, those right in its
 *  folders among them, where it's one of them; else those in its folder; else none but itself. */
export function picturesFrom(at: FileAt, bundles: FileBundle[], lists: ReadonlyMap<string, FolderList>): FileRow[] {
  const all = bundles.flatMap((b) => b.files.flatMap((f) => {
    const named = { cursor: b.cursor, n: b.n, path: f.path };
    return [{ at: named, entry: f, depth: 0 }, ...rowsIn(named, lists, new Set(), 1)];
  })).filter(isImage);
  const here = (rows: FileRow[]) => rows.some((r) => spotId(r.at) === spotId(at));
  if (here(all)) return all;
  const folder = folderOf(at);
  const beside = folder ? rowsIn(folder, lists, new Set(), 1).filter(isImage) : [];
  return here(beside) ? beside : [];
}

/** The one `by` on from `at` in `rows`: round from the last to the first where they `turn`. Null
 *  where there's none, or `at` isn't among them. */
export function nextOf(rows: FileRow[], at: FileAt, by: 1 | -1, turn = false): FileRow | null {
  const i = rows.findIndex((r) => spotId(r.at) === spotId(at));
  if (i < 0) return null;
  const to = turn ? (i + by + rows.length) % rows.length : i + by;
  return to === i ? null : (rows[to] ?? null);
}
