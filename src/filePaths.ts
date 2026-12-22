// Paths a conversation writes in backticks, which open on a click (Markdown.tsx `PathCode`). A
// full path, one under home (`~/…`), or one from the folder the session works in
// (`drafts/rooms.json`, `relativeIn`) can be one, and only once the engine has said something is
// there (launch.rs `path_kinds`; fileLooks.ts for one from a folder, or on another machine): a route (`/api/v1/users`), a command or a scratch file
// cleared since stays as it's written. A window asks once for each path it shows, the paths that
// come up together in one ask, and keeps what it heard; a path that wasn't there is asked again
// when it next shows, a while later, since an agent often names a file before writing it.

import { useEffect, useReducer } from 'react';
import { pathKinds, sentFiles } from './api';
import { mediaKind } from './sentFiles';
import type { PathKind, SentState } from './types';

/** A path a piece of code names, and the line it points at (`file.rs:12`, `file.rs:12:4`). */
export interface PathAt {
  path: string;
  line: number | null;
}

/** Parses a local `file://` URL (with optional `localhost`, percent-encoding, `#L12` / `#L12-L20`
 *  or `:12` line suffix) into a local path and line. Remote `file://host/…` URLs return null. */
export function fileUrlAt(url: string): PathAt | null {
  if (!/^file:\/\//i.test(url) || url.length > 2048 || url.includes('\n')) return null;
  let rest = url.slice('file://'.length);
  if (/^localhost\//i.test(rest)) rest = rest.slice('localhost'.length);
  if (!rest.startsWith('/')) return null;

  let line: number | null = null;
  const hash = rest.indexOf('#');
  if (hash >= 0) {
    const frag = rest.slice(hash + 1);
    rest = rest.slice(0, hash);
    const lm = /^L?(\d+)(?:-L?\d+)?$/i.exec(frag);
    if (lm) line = Number(lm[1]);
  }
  const q = rest.indexOf('?');
  if (q >= 0) rest = rest.slice(0, q);

  let path: string;
  try {
    path = decodeURIComponent(rest);
  } catch {
    return null;
  }
  // Windows `file:///C:/Users/...` -> `C:/Users/...`.
  if (/^\/[A-Za-z]:[\\/]/.test(path)) path = path.slice(1);
  if (line == null) {
    const colon = /^(.*?):(\d+)(?::\d+)?$/.exec(path);
    if (colon && colon[1]) {
      path = colon[1];
      line = Number(colon[2]);
    }
  }
  if (!path || path === '/' || path.length > 1024 || path.includes('\n')) return null;
  return { path, line };
}

/** Parses a Markdown link target that points to a local file or folder: a `file://` URL, an
 *  absolute POSIX/Windows path, or a `~/…` path (with optional CommonMark `<…>` wrapper, `#L12`
 *  / `#L12-L20` fragment, or `:12` / `:12:4` line suffix). Returns null for web URLs, relative
 *  paths, protocol-relative URLs, and single-segment root routes like `/settings`. */
export function localFileAt(target: string): PathAt | null {
  const trimmed = target.trim();
  const unwrapped = trimmed.startsWith('<') && trimmed.endsWith('>') ? trimmed.slice(1, -1) : trimmed;
  if (!unwrapped || unwrapped.length > 2048 || unwrapped.includes('\n')) return null;
  if (/^file:\/\//i.test(unwrapped)) return fileUrlAt(unwrapped);

  let rest = unwrapped;
  let line: number | null = null;
  const hash = rest.indexOf('#');
  if (hash >= 0) {
    const lm = /^L?(\d+)(?:-L?\d+)?$/i.exec(rest.slice(hash + 1));
    if (lm) {
      line = Number(lm[1]);
      rest = rest.slice(0, hash);
    }
  }
  const win = /^[A-Za-z]:[\\/]/.test(rest);
  if (!win && rest.includes('//')) return null;
  if (line == null) {
    const colon = /^(.*?):(\d+)(?::\d+)?$/.exec(rest);
    if (colon && colon[1] && (!win || colon[1].length > 2)) {
      rest = colon[1];
      line = Number(colon[2]);
    }
  }
  rest = unescaped(rest);
  if (!rest || rest.length > 1024 || rest.includes('\n')) return null;
  if (win) return { path: rest, line };
  if (rest.startsWith('~/')) {
    const parts = rest.slice(2).split('/');
    const named = parts.filter(Boolean);
    return named.length >= 1 && named.length >= parts.length - 1 ? { path: rest, line } : null;
  }
  if (rest.startsWith('/')) {
    const parts = rest.slice(1).split('/');
    const named = parts.filter(Boolean);
    return named.length >= 2 && named.length >= parts.length - 1 ? { path: rest, line } : null;
  }
  return null;
}

/** Local path for an inline Markdown image (`![alt](/abs/path.png)` or `![alt](file:///…)`), when
 *  its extension is an image `sentfiles.rs` serves; null for web URLs, relative paths and non-images. */
export function localImagePath(target: string): string | null {
  const trimmed = target.trim().replace(/^<(.+)>$/, '$1').replace(/\s+(?:"[^"]*"|'[^']*')$/, '');
  let path: string;
  if (/^file:\/\//i.test(trimmed)) {
    const parsed = fileUrlAt(trimmed);
    if (!parsed) return null;
    path = parsed.path;
  } else if ((trimmed.startsWith('/') && !trimmed.startsWith('//')) || /^[A-Za-z]:[\\/]/.test(trimmed)) {
    path = unescaped(trimmed);
  } else {
    return null;
  }
  return mediaKind(path) === 'image' ? path : null;
}

/** A picture written from a folder (`![Plan](img/plan.png)`), by its path from there. */
export function relativeImagePath(target: string): string | null {
  const at = relativeAt(target);
  return at && mediaKind(`/${at.path}`) === 'image' ? at.path : null;
}

/** A path written as a Markdown link's target, which is a URL: there a space, which a bare target
 *  can't hold, is `%20` (`/Users/me/Library/Application%20Support/…`), and the file is the one
 *  the escapes spell. A `%` that starts no escape (`50% off.png`) leaves the path as written. */
function unescaped(path: string): string {
  if (!path.includes('%')) return path;
  try {
    return decodeURIComponent(path);
  } catch {
    return path;
  }
}

/** The path a piece of code may be: full or under home, of two parts at least (`/release` is a
 *  skill), with no protocol's `//`. A line after it is kept apart. Anything else a name can hold
 *  is let through (`Plan - final.md`, `R&D`, `Client's notes.md`): whether it's a file is the
 *  engine's to say, and a command written as code (`/usr/bin/open -R x`) is nothing it finds. */
export function pathIn(code: string): PathAt | null {
  if (code.length > 1024 || code.includes('\n') || code.includes('//') || code !== code.trim()) return null;
  const m = /^(.*?)(?::(\d+)(?::\d+)?)?$/.exec(code);
  const path = m?.[1] ?? '';
  const parts = path.startsWith('~/') ? path.slice(2).split('/') : path.startsWith('/') ? path.slice(1).split('/') : [];
  const named = parts.filter(Boolean);
  if (named.length < (path.startsWith('~/') ? 1 : 2) || named.length < parts.length - 1) return null;
  return { path, line: m?.[2] ? Number(m[2]) : null };
}

/** A path written from a folder (`img/plan.png`, `../notes.md#L4`), as a link's or a picture's
 *  target, with the line it points at: its escapes spelled out, no `./` at its start, and nothing
 *  of a page's `#part` or `?query`. Null for a full path, a web address, or a place in the page
 *  itself. The engine reads one the same way (sentfile/cited.rs `relative_path`). */
export function relativeAt(target: string): PathAt | null {
  const raw = target.trim().replace(/^<(.+)>$/, '$1').replace(/\s+(?:"[^"]*"|'[^']*')$/, '');
  if (!raw || raw.length > 1024 || /^[/~#?]/.test(raw) || /[\\\n]/.test(raw) || raw.includes('//')) return null;
  const [path, ...hash] = raw.split('#');
  const anchor = /^L?(\d+)(?:-L?\d+)?$/i.exec(hash.join('#'));
  const m = /^(.*?)(?::(\d+)(?::\d+)?)?$/.exec(path.split('?')[0]);
  const bare = unescaped(m?.[1] ?? '').replace(/^\.\//, '');
  // `mailto:…`, `C:…`, `crate::module`: something else's name.
  if (!bare || bare === '.' || bare.includes(':')) return null;
  const line = m?.[2] ?? anchor?.[1];
  return { path: bare, line: line ? Number(line) : null };
}

/** The path from a folder a piece of code may be: one with a folder in it, or a name with an
 *  extension; no spaces, and none of what a command or an expression is written with. Whether
 *  it's there is the engine's to say (sentfile/cited.rs `looks_like_a_path` is the same). */
export function relativeIn(code: string): PathAt | null {
  if (code !== code.trim() || /^[-@$]/.test(code) || /[\s*<>|"'$;=,{}`!]/.test(code)) return null;
  const at = relativeAt(code);
  if (!at) return null;
  const ext = /\.([A-Za-z0-9]{1,10})$/.exec(at.path)?.[1];
  return at.path.includes('/') || (ext && /[A-Za-z]/.test(ext) && !at.path.startsWith('.')) ? at : null;
}

/** Whether a path is a full one, or under home, rather than from a folder. */
export const isFullPath = (path: string) => /^(\/|~\/|~$|[A-Za-z]:[\\/]|\\\\)/.test(path);

/** What a path is, as this window last heard, and when. */
const known = new Map<string, { kind: PathKind | null; at: number }>();
/** Who waits to hear about a path. */
const waiting = new Map<string, Set<() => void>>();
/** The paths to ask about next, gathered while the page draws. */
let asking: Set<string> | null = null;

/** How long a path that wasn't there is believed, before showing it again asks again. */
const AGAIN_MS = 30_000;

function flush() {
  const paths = [...(asking ?? [])];
  asking = null;
  const heard = (kinds: (PathKind | null)[]) => {
    const at = Date.now();
    paths.forEach((p, i) => known.set(p, { kind: kinds[i] ?? null, at }));
    paths.forEach((p) => waiting.get(p)?.forEach((cb) => cb()));
  };
  // Not heard is not there: it's asked again as it shows again, a while later.
  pathKinds(paths).then(heard, () => heard([]));
}

function ask(path: string) {
  if (!asking) {
    asking = new Set();
    setTimeout(flush, 0);
  }
  asking.add(path);
}

/** What `path` is on this Mac: a file, a folder, or null while it's being asked and where nothing
 *  is. Null asks nothing. */
export function usePathKind(path: string | null): PathKind | null {
  const [, heard] = useReducer((n: number) => n + 1, 0);
  useEffect(() => {
    if (!path) return;
    let cbs = waiting.get(path);
    if (!cbs) waiting.set(path, (cbs = new Set()));
    cbs.add(heard);
    // A path being asked about is marked as heard just now, as nothing, so another showing it
    // meanwhile waits for the answer rather than ask again.
    const was = known.get(path);
    if (!was || (was.kind === null && Date.now() - was.at > AGAIN_MS)) {
      known.set(path, { kind: null, at: Date.now() });
      ask(path);
    }
    return () => {
      cbs.delete(heard);
      if (cbs.size === 0) waiting.delete(path);
    };
  }, [path]);
  return path ? (known.get(path)?.kind ?? null) : null;
}

/** What a local media file is on this Mac (`sent_files`), batched like `usePathKind` so several
 *  inline images in one reply ask the engine once. */
const knownMedia = new Map<string, { state: SentState; at: number }>();
const waitingMedia = new Map<string, Set<() => void>>();
let askingMedia: Set<string> | null = null;

function flushMedia() {
  const paths = [...(askingMedia ?? [])];
  askingMedia = null;
  const heard = (states: SentState[]) => {
    const at = Date.now();
    paths.forEach((p, i) => knownMedia.set(p, { state: states[i] ?? 'gone', at }));
    paths.forEach((p) => waitingMedia.get(p)?.forEach((cb) => cb()));
  };
  sentFiles(paths).then(heard, () => heard(paths.map(() => 'here')));
}

function askMedia(path: string) {
  if (!askingMedia) {
    askingMedia = new Set();
    setTimeout(flushMedia, 0);
  }
  askingMedia.add(path);
}

/** Whether a local media file can be shown (`here`), needs a click first (`asksFirst`), or isn't
 *  there (`gone`); null while being asked or when `path` is null. */
export function useSentState(path: string | null): SentState | null {
  const [, heard] = useReducer((n: number) => n + 1, 0);
  useEffect(() => {
    if (!path) return;
    let cbs = waitingMedia.get(path);
    if (!cbs) waitingMedia.set(path, (cbs = new Set()));
    cbs.add(heard);
    const was = knownMedia.get(path);
    if (!was || (was.state === 'gone' && Date.now() - was.at > AGAIN_MS)) {
      askMedia(path);
    }
    return () => {
      cbs.delete(heard);
      if (cbs.size === 0) waitingMedia.delete(path);
    };
  }, [path]);
  return path ? (knownMedia.get(path)?.state ?? null) : null;
}

/** A call's line split where it names the file the call read or changed (`TranscriptItem.file`),
 *  by the file's name in backticks, for the name to open the file (SessionThread.tsx `ToolLine`).
 *  A line that doesn't name it (Antigravity's says what the call is for) has it after it. */
export function fileInLine(text: string, file: string): { before: string; name: string; after: string } {
  // A Windows path's name follows its last backslash, where a POSIX name can have one in it.
  const windows = /^([A-Za-z]:[\\/]|\\\\)/.test(file);
  const cut = windows ? Math.max(file.lastIndexOf('/'), file.lastIndexOf('\\')) : file.lastIndexOf('/');
  const name = file.slice(cut + 1) || file;
  // Found as the engine writes it in code (util.rs `code`), a backtick turned to a quote.
  const written = `\`${name.replace(/`/g, "'")}\``;
  const at = text.lastIndexOf(written);
  if (at < 0) return { before: `${text} · `, name, after: '' };
  return { before: text.slice(0, at), name, after: text.slice(at + written.length) };
}
