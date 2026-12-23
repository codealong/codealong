// The parts a card of presented files (SentFiles.tsx) and the file preview both draw: a file's name
// cut in its middle, a picture's thumbnail, and a file on a line of its own.

import { useEffect, useRef, useState, type MouseEvent, type RefObject } from 'react';
import { sentFileUrl, type FilesFrom } from '../../api';
import { bringFile } from '../../fileLooks';
import { fileView, holdsWords, iconOf, sizeWords, spotId, typeWord } from '../../filePreview';
import type { FileAt, FileEntry } from '../../types';
import { inTurn } from '../awayPictures';
import { cx, Icon, Marked } from '../primitives';

/** Where a filter's words fall in a name, or in the way to it and its name together
 *  (filePreview.ts `EntryHit`); none for no filter. */
type Marks = [number, number][];
const NO_MARKS: Marks = [];

/** The end of a name that always shows: with its start, that's what tells files apart. */
const TAIL = 9;

/** A file's name, which loses its middle where it's too long for its place. */
export function MidCut({ name, marks = NO_MARKS }: { name: string; marks?: Marks }) {
  const cut = name.length - TAIL;
  return (
    <span className="ca-midcut" title={name}>
      {cut > TAIL ? (
        <>
          <span className="ca-midcut-head">
            <Marked text={name} marks={marks} to={cut} />
          </span>
          <span>
            <Marked text={name} marks={marks} from={cut} />
          </span>
        </>
      ) : (
        <span>
          <Marked text={name} marks={marks} />
        </span>
      )}
    </span>
  );
}

/** The biggest picture brought from another machine only for its thumbnail. */
const THUMB_MOST = 12_000_000;

/** Pictures brought here from other machines, by where each is and when it changed, so one shown
 *  in a card, the list and the preview comes once. */
const brought = new Map<string, string>();
const KEEP = 600;

/** Whether `el` has come near what's in view, once: a folder of pictures isn't all fetched as it
 *  opens. Where the page can't say, it has. */
function useNear(el: RefObject<Element | null>): boolean {
  const [near, setNear] = useState(typeof IntersectionObserver === 'undefined');
  useEffect(() => {
    if (near || !el.current) return;
    const watch = new IntersectionObserver((seen) => seen.some((s) => s.isIntersecting) && setNear(true), { rootMargin: '200px' });
    watch.observe(el.current);
    return () => watch.disconnect();
  }, [el, near]);
  return near;
}

/** Where a picture's thumbnail loads from: null while it's on its way, false for none. */
function useThumb(from: FilesFrom | null, at: FileAt, entry: FileEntry | null, asked: boolean, near: boolean): string | null | false {
  const [state, setState] = useState<{ id: string; path: string | false } | null>(null);
  const shows = !!entry && entry.kind === 'file' && fileView(entry.name) === 'image' && (!entry.protected || asked);
  const wants = shows && !!from?.away && !!from.key && entry.size <= THUMB_MOST;
  const id = wants ? `${from.key}\n${spotId(at)}\n${entry.changed}` : null;
  const known = id ? (brought.get(id) ?? (state?.id === id ? state.path : null)) : null;
  useEffect(() => {
    if (!id || known !== null || !near || !from?.key) return;
    const { key } = from;
    const stop = new AbortController();
    // One scrolled past before its turn came isn't asked for.
    inTurn(key, () => bringFile(key, at, asked, stop.signal)).then(
      (path) => {
        brought.set(id, path);
        if (brought.size > KEEP) brought.delete(brought.keys().next().value as string);
        setState({ id, path });
      },
      () => !stop.signal.aborted && setState({ id, path: false }),
    );
    return () => stop.abort();
    // `from`, `at` and `asked` are what `id` was made of.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id, known, near]);
  if (!shows || !from) return entry ? false : null;
  if (!from.away) return sentFileUrl(entry.path, entry.changed, asked);
  if (!wants) return false;
  return known === null ? null : known && sentFileUrl(known, entry.changed, true);
}

/** A picture small, or its kind's icon where it can't show: one macOS protects (a lock) until you
 *  open it, one that's gone or too big, or one that didn't come. */
export function Thumb({ from, at, entry, asked = false, icon = 14, className }: { from: FilesFrom | null; at: FileAt; entry: FileEntry | null; asked?: boolean; icon?: number; className?: string }) {
  const box = useRef<HTMLSpanElement>(null);
  const near = useNear(box);
  const src = useThumb(from, at, entry, asked, near);
  const [failed, setFailed] = useState<string | null>(null);
  const shown = src && failed !== src ? src : null;
  return (
    <span ref={box} className={cx('ca-filethumb', src === null && 'is-coming', className)}>
      {shown ? <img src={shown} alt="" loading="lazy" draggable={false} onError={() => setFailed(shown)} /> : src !== null && <Icon name={entry?.protected && !asked ? 'lock' : entry ? iconOf(entry) : 'photo'} size={icon} />}
    </span>
  );
}

/** What a file is, at its line's end: `Markdown · 2.1 KB`, or what a folder holds. */
export function whatWords(entry: FileEntry | null | undefined): string {
  if (!entry) return '';
  if (entry.kind === 'gone') return 'Not there any more';
  if (entry.kind === 'folder') return entry.protected ? 'macOS protects it' : entry.holds ? holdsWords(entry.holds) : 'Folder';
  const what = fileView(entry.name) === 'binary' ? cantShowWord(entry.name) : typeWord(entry.name);
  return `${what} · ${sizeWords(entry.size)}`;
}

/** `3D model (glTF binary)` is long for a line: it goes without what's in brackets. */
const cantShowWord = (name: string) => typeWord(name).replace(/ \(.*\)$/, '');

interface FileLineProps {
  name: string;
  /** The way to the folder it's in from the one it's listed under, `src/ui/`. */
  dir?: string;
  entry: FileEntry | null | undefined;
  marks?: Marks;
  /** The one Return opens from the filter over it. */
  at?: boolean;
  onOpen: () => void;
  onMenu?: (e: MouseEvent) => void;
}

/** A file on a line of its own: what kind, its name after the way to it, and what it is. */
export function FileLine({ name, dir = '', entry, marks = NO_MARKS, at = false, onOpen, onMenu }: FileLineProps) {
  const way = `${dir}${name}${entry?.kind === 'folder' ? '/' : ''}`;
  return (
    <button type="button" className={cx('ca-fileline', entry?.kind === 'gone' && 'is-gone', at && 'is-at')} title={entry?.shown ?? name} onClick={onOpen} onContextMenu={onMenu}>
      <Icon name={iconOf(entry ?? { name, kind: 'file' })} size={15} />
      <span className="ca-fileline-name">
        {dir && (
          <span className="ca-fileline-dir">
            <Marked text={way} marks={marks} to={dir.length} />
          </span>
        )}
        <span className="ca-fileline-own">
          <Marked text={way} marks={marks} from={dir.length} />
        </span>
      </span>
      <span className="ca-fileline-what">{whatWords(entry)}</span>
    </button>
  );
}
