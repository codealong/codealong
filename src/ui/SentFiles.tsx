// The files and folders a call presented (`codealong present`, Claude Code's SendUserFile, an
// Antigravity artifact), as a card in its line's place in a session's conversation (ThreadRows.tsx)
// and where a bot handed them over in its own (BotConversation.tsx `Files`): what the agent
// said of them, then the pictures side by side, the folders with a look at what's in them, films
// and recordings in their players, and any other file on a line of its own. The same card whichever
// harness ran it, and whichever machine it ran on: a session on another shows its files' names at
// once, and its pictures as they come. A click opens a file in the preview, on the session's list.
//
// What each is, its session's machine says (fileLooks.ts), each file only looked up: one macOS
// asks about before a read shows a lock, and waits for you to open it, so scrolling past it never
// brings up the prompt; one that's gone (from a scratch folder, as they often are by the time you
// look) is named alone.
//
// Pictures and films take their room as they load, after the conversation placed its view, so
// the block tells the conversation what it grew by (`ThreadGrows`), which keeps you at the end or
// keeps what you're reading where it was, as it does for an image in a prompt.

import { createContext, useCallback, useContext, useEffect, useState, type MouseEvent, type ReactNode } from 'react';
import { sentFileUrl, type FilesFrom } from '../api';
import { heardAt, useLooked } from '../fileLooks';
import { cantShow, fileView, holdsWords } from '../filePreview';
import { count } from '../format';
import { useLatest } from '../latest';
import type { FileAt, FileEntry, TranscriptItem } from '../types';
import { FileWhy, useNamedFileActions } from './fileActions';
import { FileLine, MidCut, Thumb } from './filePreview/FileBits';
import { useFilesFrom, useOpenFile } from './filePreview/filesHere';
import { Button, cx, Icon } from './primitives';

/** What the conversation does when a block of sent files under one of its calls grows by `by`
 *  pixels after it was placed (shrinks, when it's negative). */
export const ThreadGrows = createContext<((el: Element, by: number) => void) | null>(null);

/** The blocks that tell the conversation what they grew by themselves (`useGrowsThread`), so a
 *  picture loading in one isn't counted again (SessionThread.tsx). */
export const GROWS_ITSELF = '.ca-present, .ca-md-img';

/** A ref for a block that tells the conversation each time it grows or shrinks (`ThreadGrows`),
 *  from whenever it's placed: one that shows only once it's been looked up too. */
export function useGrowsThread(): (el: HTMLElement | null) => (() => void) | undefined {
  const grows = useLatest(useContext(ThreadGrows));
  return useCallback(
    (el: HTMLElement | null) => {
      if (!el) return;
      let height = el.offsetHeight;
      const watch = new ResizeObserver(() => {
        const now = el.offsetHeight;
        if (now !== height) grows.current?.(el, now - height);
        height = now;
      });
      watch.observe(el);
      return () => watch.disconnect();
    },
    [grows],
  );
}

interface Sent {
  at: FileAt;
  name: string;
}

const nameOf = (path: string) => {
  const p = path.replace(/[\\/]+$/, '');
  return p.slice(Math.max(p.lastIndexOf('/'), p.lastIndexOf('\\')) + 1) || p;
};

/** `cursor` and `n` are the call's place, by which its session names each file, or for a bot's, that
 *  of the entry that has them (`BOT_SAID`); `at`, when it was made. */
export function SentFiles({ sent, cursor, n, at }: { sent: NonNullable<TranscriptItem['sent']>; cursor: number; n: number; at: number }) {
  const files = useFilesFrom();
  const root = useGrowsThread();
  const preview = useOpenFile();
  const named: Sent[] = sent.files.map((path) => ({ at: { cursor, n, path }, name: nameOf(path) }));
  // Told by its name until its machine has said what it is: a path that ends in a slash is a
  // folder, and one with no extension waits to be told from one.
  const isFolder = (f: Sent) => /[\\/]$/.test(f.at.path);
  const views = named.map((f) => ({ ...f, view: isFolder(f) ? ('folder' as const) : fileView(f.name) }));
  const pictures = views.filter((f) => f.view === 'image');
  const players = views.filter((f) => f.view === 'video' || f.view === 'audio');
  const rest = views.filter((f) => !pictures.includes(f) && !players.includes(f));
  const from = files?.from ?? null;
  // Each as it shows here, for the preview to go through where the session's list hasn't got them.
  const among = () => ({ cursor, n, at, caption: sent.caption ?? undefined, files: from ? named.flatMap((f) => heardAt(from, f.at) ?? []) : [] });
  const open = (f: Sent, entry?: FileEntry | null) => preview.open({ at: f.at, entry: entry ?? undefined, side: true, among: among() });
  return (
    // A click here is the file's, never the card's or the row's it's shown in.
    <section className="ca-present" ref={root} onClick={(e: MouseEvent) => e.stopPropagation()}>
      <header className="ca-present-head">
        <Icon name="paperclip" size={14} />
        <p className="ca-present-caption">{sent.caption ?? count(named.length, 'file')}</p>
        {from && named.length > 1 && (
          <Button variant="ghost" size="sm" icon="maximize" title="Look through them all" onClick={() => open(named[0])}>
            Open all
          </Button>
        )}
      </header>
      <div className="ca-present-body">
        {pictures.length > 0 && (
          <ul className={cx('ca-present-media', pictures.length === 1 && 'is-one')} aria-label="Images it showed you">
            {pictures.map((f) => (
              <li key={f.at.path}>
                <SentPicture file={f} from={from} onOpen={open} />
              </li>
            ))}
          </ul>
        )}
        {rest.length > 0 && <SentRest files={rest} from={from} onOpen={open} beside={players.length > 0 ? <Players files={players} from={from} onOpen={open} /> : null} />}
        {rest.length === 0 && players.length > 0 && <Players files={players} from={from} onOpen={open} />}
      </div>
      {preview.dialog}
    </section>
  );
}

type Opens = (file: Sent, entry?: FileEntry | null) => void;
interface Part {
  file: Sent;
  from: FilesFrom | null;
  onOpen: Opens;
}

/** The menu of a file in the card, and why something in it went wrong. */
function useSentMenu(file: Sent, from: FilesFrom | null, entry: FileEntry | null | undefined) {
  const there = !!from && !!entry && entry.kind !== 'gone';
  return useNamedFileActions(there ? { at: from.away ? file.at : { cursor: 0, n: 0, path: entry.path }, kind: entry.kind as 'file' | 'folder', path: entry.path, entry, away: from.away } : null, null, { side: true });
}

function SentPicture({ file, from, onOpen }: Part) {
  const entry = useLooked(from, file.at);
  const f = useSentMenu(file, from, entry);
  return (
    <>
      <button type="button" className={cx('ca-present-shot', entry?.kind === 'gone' && 'is-gone')} title={entry?.shown ?? file.at.path} disabled={!from} onClick={() => onOpen(file, entry)} onContextMenu={f.pictureMenu}>
        <Thumb from={from} at={file.at} entry={entry ?? null} icon={18} />
        <MidCut name={file.name} />
      </button>
      <FileWhy why={f.why} />
    </>
  );
}

/** What isn't a picture or a player: folders as cards, then a line each, beside a film where there
 *  is one. Which are folders is known once each is looked up. */
function SentRest({ files, from, onOpen, beside }: { files: (Sent & { view: string })[]; from: FilesFrom | null; onOpen: Opens; beside: ReactNode }) {
  const [folders, setFolders] = useState<ReadonlySet<string>>(new Set());
  const onFolder = useCallback((path: string) => setFolders((was) => (was.has(path) ? was : new Set([...was, path]))), []);
  const shown = files.filter((f) => f.view === 'folder' || folders.has(f.at.path));
  const lines = files.filter((f) => !shown.includes(f));
  const list = lines.length > 0 && (
    <ul className="ca-filelines">
      {lines.map((f) => (
        <li key={f.at.path}>
          <SentLine file={f} from={from} onOpen={onOpen} onFolder={onFolder} />
        </li>
      ))}
    </ul>
  );
  return (
    <>
      {shown.length > 0 && (
        <div className="ca-present-folders">
          {shown.map((f) => (
            <FolderCard key={f.at.path} file={f} from={from} onOpen={onOpen} />
          ))}
        </div>
      )}
      {beside ? (
        <div className={cx(list && 'ca-present-split')}>
          {beside}
          {list}
        </div>
      ) : (
        list
      )}
    </>
  );
}

function SentLine({ file, from, onOpen, onFolder }: Part & { onFolder: (path: string) => void }) {
  const entry = useLooked(from, file.at);
  const f = useSentMenu(file, from, entry);
  const folder = entry?.kind === 'folder';
  const { path } = file.at;
  useEffect(() => {
    if (folder) onFolder(path);
  }, [folder, path, onFolder]);
  if (folder) return null;
  return (
    <>
      <FileLine name={file.name} entry={entry} onOpen={() => from && onOpen(file, entry)} onMenu={f.menu} />
      <FileWhy why={f.why} />
    </>
  );
}

/** A folder with a look inside: its first few pictures, or what its files are called. */
function FolderCard({ file, from, onOpen }: Part) {
  const entry = useLooked(from, file.at);
  const f = useSentMenu(file, from, entry);
  const holds = entry?.holds;
  const peek = holds?.peek ?? [];
  const what = entry?.kind === 'gone' ? 'Not there any more' : entry?.protected ? 'macOS protects it' : !holds ? 'Folder' : peek.length > 0 || !holds.names?.length ? holdsWords(holds) : holds.names.join(', ');
  const total = holds ? holds.images + holds.others : 0;
  return (
    <div>
      <button type="button" className={cx('ca-foldercard', entry?.kind === 'gone' && 'is-gone')} title={entry?.shown ?? file.at.path} disabled={!from} onClick={() => onOpen(file, entry)} onContextMenu={f.menu}>
        <Icon name={entry?.protected ? 'lock' : 'folder'} size={18} />
        <span className="ca-foldercard-words">
          <span className="ca-foldercard-name">{file.name}/</span>
          <span className="ca-foldercard-what">{what}</span>
        </span>
        {peek.length > 0 ? (
          <span className="ca-foldercard-peek">
            {peek.map((name) => (
              // Its size isn't said until it's listed: it's one of the folder's, so at most all of it.
              <Thumb key={name} from={from} at={{ ...file.at, entry: name }} entry={{ path: `${entry!.path}/${name}`, shown: name, name, kind: 'file', size: Math.round((holds?.bytes ?? 0) / Math.max(1, total)), changed: entry!.changed }} />
            ))}
          </span>
        ) : (
          total > 0 && <span className="ca-tag">{count(total, 'file')}</span>
        )}
        <Icon name="chevron-right" size={14} />
      </button>
      <FileWhy why={f.why} />
    </div>
  );
}

function Players({ files, from, onOpen }: { files: Sent[]; from: FilesFrom | null; onOpen: Opens }) {
  return (
    <ul className="ca-present-players" aria-label="Videos and audio it showed you">
      {files.map((f) => (
        <li key={f.at.path}>
          <SentPlayer file={f} from={from} onOpen={onOpen} />
        </li>
      ))}
    </ul>
  );
}

/** A film or a recording, played in place where it's on this machine; one that's elsewhere, that
 *  macOS protects or that can't be played here opens in the preview, which brings it, asks or says. */
function SentPlayer({ file, from, onOpen }: Part) {
  const entry = useLooked(from, file.at);
  const f = useSentMenu(file, from, entry);
  const [failed, setFailed] = useState(false);
  const plays = !!from && !from.away && entry?.kind === 'file' && !entry.protected && !failed;
  const video = fileView(file.name) === 'video';
  const src = plays ? sentFileUrl(entry.path, entry.changed, false) : '';
  const name = (
    <button type="button" className="ca-present-playername" title={entry?.shown ?? file.at.path} disabled={!from} onClick={() => onOpen(file, entry)} onContextMenu={f.menu}>
      <MidCut name={file.name} />
    </button>
  );
  return (
    <>
      {!plays ? (
        <button type="button" className="ca-present-player is-still" disabled={!from || entry?.kind === 'gone'} aria-label={`Play ${file.name}`} title={failed ? `Codealong can’t play ${cantShow(file.name)}` : `Play ${file.name}`} onClick={() => onOpen(file, entry)} onContextMenu={f.menu}>
          <Icon name={entry?.protected ? 'lock' : video ? 'movie' : 'music'} size={20} />
        </button>
      ) : video ? (
        // Its first frame stands in for it until it plays: WebKit shows none at its very start.
        <video className="ca-present-player" src={`${src}#t=0.001`} controls preload="metadata" onError={() => setFailed(true)} onContextMenu={f.menu} />
      ) : (
        <audio className="ca-present-player" src={src} controls preload="metadata" onError={() => setFailed(true)} onContextMenu={f.menu} />
      )}
      {name}
      <FileWhy why={f.why} />
    </>
  );
}
