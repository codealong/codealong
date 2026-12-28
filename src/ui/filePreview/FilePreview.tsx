// The file preview: one frame for every kind of file a session presents or names, wherever it is.
// Its head says which file and where, and what can be done with it; the list beside it, all the
// session presented; the stage, the file itself, with its kind's own controls under it
// (FileViews.tsx, FolderView.tsx). A file inside a folder says the way to it from there, and no further up: the
// folder is all the session showed. On another machine it's brought here to be shown, and a copy
// is what opens or is saved. ← and → turn the pictures, ↑ and ↓ go through the list, ⌃- and ⌃⇧- go
// back and forward through the files shown (useFileHistory.ts), and ⌘F filters the folder shown.

import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { copyImage, editFile, folderTree, listFolder, openFile, revealFile, saveCopies, yourEditor, type FilesFrom } from '../../api';
import { bringFile, Stopped } from '../../fileLooks';
import { crumbsOf, fileView, folderOf, inside, listedAt, listedRows, listWith, namedId, nextOf, parentOf, picturesFrom, spotId, type FileRow } from '../../filePreview';
import { middleTruncate } from '../../format';
import { HISTORY_CHORDS, historyChord } from '../../history';
import { chordSigns } from '../../platform';
import { errorText } from '../../report';
import type { FileAt, FileEntry, FolderList, FolderTree, Profile, SessionFiles } from '../../types';
import { CopyButton } from '../CopyButton';
import { DeviceBadge } from '../DeviceBadge';
import { useNow } from '../useNow';
import { Button, cx, Dialog, Icon } from '../primitives';
import type { FilesDevice, PreviewAsk } from './filesHere';
import { FileStage } from './FileStage';
import { PreviewSide } from './PreviewSide';
import { stopId, useFileHistory, useLookedAt, type FileHistory, type FileStop } from './useFileHistory';
import { useShownFile, type ShownFile } from './useShownFile';

const NONE: SessionFiles['bundles'] = [];

interface FilePreviewProps {
  ask: PreviewAsk;
  from: FilesFrom;
  device: FilesDevice | null;
  presented: SessionFiles | null;
  onClose: () => void;
}

/** The most of a session's folders listed as the preview opens, for the arrows to go through. */
const LISTED_AT_ONCE = 12;

/** In the place of a folder that didn't come. */
const NOT_LISTED: FolderList = { folder: { path: '', shown: '', name: '', kind: 'gone', size: 0, changed: 0 }, entries: [] };

/** What's in the folders the list and the arrows go through: each session's folder as the preview
 *  opens, any that's opened in the list, or shown, and the one the picture shown is in (`around`),
 *  which a folder's filter can go straight to. One that doesn't come is only not gone through:
 *  opening it says why. */
function useFolderLists(from: FilesFrom, bundles: SessionFiles['bundles'], open: ReadonlySet<string>, said: ReadonlySet<string>, around: FileAt | null) {
  const [lists, setLists] = useState<ReadonlyMap<string, FolderList>>(new Map());
  const keep = (at: FileAt, list: FolderList) => setLists((was) => (was.get(spotId(at)) === list ? was : new Map(was).set(spotId(at), list)));
  const wanted = useMemo(() => {
    const rows = listedRows(bundles, lists, open).flatMap((b) => b.rows).filter((r) => r.entry.kind === 'folder' && (!r.entry.protected || said.has(namedId(r.at))));
    return rows.filter((r, i) => (open.has(spotId(r.at)) || i < LISTED_AT_ONCE) && !lists.has(spotId(r.at)));
  }, [bundles, lists, open, said]);
  const next = around && !lists.has(spotId(around)) ? around : wanted[0]?.at;
  useEffect(() => {
    if (!next) return;
    let live = true;
    const put = (list: FolderList) => live && keep(next, list);
    listFolder(from, next, said.has(namedId(next))).then(put, () => put(NOT_LISTED));
    return () => {
      live = false;
    };
  }, [from, next, said]);
  return { lists, keep };
}

export function FilePreview({ ask, from, device, presented, onClose }: FilePreviewProps) {
  const bundles = useMemo(() => listWith(presented?.bundles ?? NONE, ask.among), [presented, ask.among]);
  const way = useFileHistory(() => ({ ...ask, ...listedAt(bundles, ask.at, ask.entry) }));
  const { shown } = way;
  const [side, setSide] = useState(!!ask.side);
  // The folders open in the list, and those macOS protects that you've said to show.
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set());
  const [said, setSaid] = useState<ReadonlySet<string>>(new Set());
  // What's typed in each folder's filter, kept while you go into what it found and back.
  const [filters, setFilters] = useState<ReadonlyMap<string, string>>(new Map());
  // What's under each folder that was filtered, kept for the way back to it too.
  const trees = useRef(new Map<string, Promise<FolderTree>>());
  const file = useShownFile(from, device, shown.at, shown.entry, said.has(namedId(shown.at)));
  useLookedAt(way, file.stage.kind === 'file' || file.stage.kind === 'folder');
  // Where macOS protects a picture its folder is too, and waits for you to say so as it does.
  const turns = !!file.entry && fileView(file.entry.name) === 'image' && (!file.entry.protected || said.has(namedId(shown.at)));
  const around = useMemo(() => (turns ? folderOf(shown.at) : null), [turns, shown.at]);
  const { lists, keep } = useFolderLists(from, bundles, open, said, around);
  const list = file.stage.kind === 'folder' ? file.stage.list : null;
  useEffect(() => {
    if (list) keep(shown.at, list);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only cache a newly read folder list; shown.at matches the list that just resolved
  }, [list]);

  const rows = useMemo(() => listedRows(bundles, lists, open), [bundles, lists, open]);
  const pictures = useMemo(() => picturesFrom(shown.at, bundles, lists), [shown.at, bundles, lists]);
  // What's shown is in view in the list: the folders on the way to it are open.
  const reveal = ({ at, entry }: FileStop) => {
    if (at.entry) setOpen((was) => new Set([...was, ...crumbsOf(at).map((c) => spotId(c.at))]));
    else if (entry?.kind === 'folder') setOpen((was) => new Set([...was, spotId(at)]));
  };
  const show = (stop: FileStop, passing = false) => {
    way.show(stop, passing);
    reveal(stop);
  };
  const travel = (dir: 'back' | 'forward') => {
    const to = way[dir];
    if (!to) return;
    way.travel(dir);
    reveal(to);
  };
  const go = (row: FileRow | null) => row && show(row, true);
  const turn = (by: 1 | -1) => go(nextOf(pictures, shown.at, by, true));
  const step = (by: 1 | -1) => go(nextOf(rows.flatMap((b) => b.rows), shown.at, by));
  const onKeyDown = (e: KeyboardEvent) => {
    // From a folder's filter too, as they go back through the sessions from any field.
    if (historyChord(e) && !e.defaultPrevented) {
      e.preventDefault();
      e.stopPropagation();
      travel(e.shiftKey ? 'forward' : 'back');
      return;
    }
    // A player's own arrows wind it, and a modifier makes it another key.
    if (e.altKey || e.shiftKey || e.defaultPrevented || e.nativeEvent.getModifierState('Meta') || e.nativeEvent.getModifierState('Control')) return;
    if (e.target instanceof Element && e.target.closest('input, textarea, video, audio, [role="radiogroup"]')) return;
    const act = { ArrowLeft: () => turn(-1), ArrowRight: () => turn(1), ArrowUp: () => step(-1), ArrowDown: () => step(1) }[e.key];
    if (!act) return;
    e.preventDefault();
    e.stopPropagation();
    act();
  };

  const name = file.entry?.name ?? nameOf(shown);
  const [why, setWhy] = useState<{ id: string; why: string } | null>(null);
  const id = spotId(shown.at);
  const stop = stopId(shown);
  const mid = useRef<HTMLDivElement>(null);
  useEffect(() => {
    // What had the keyboard can go as what's shown changes: a link in the file before, Show file
    // once it's pressed. The preview takes it back, for its own keys.
    if (document.activeElement === document.body) mid.current?.closest<HTMLElement>('[role="dialog"]')?.focus({ preventScroll: true });
  });
  const tried = (work: Promise<unknown>) => {
    setWhy(null);
    work.catch((err: unknown) => {
      if (!(err instanceof Stopped)) setWhy({ id, why: errorText(err) });
    });
  };
  const treeOf = () => {
    const kept = trees.current.get(id);
    if (kept) return kept;
    const asked = folderTree(from, shown.at, said.has(namedId(shown.at)));
    trees.current.set(id, asked);
    // One that didn't come is asked for again next time; the folder says why.
    asked.catch(() => trees.current.delete(id));
    return asked;
  };
  const acts = actsOf(from, shown.at, said.has(namedId(shown.at)), file, list, tried);
  const hasSide = bundles.length > 0;
  return (
    <Dialog
      className="ca-fileview"
      title={name}
      lifted
      onClose={onClose}
      onKeyDown={onKeyDown}
      head={(titleId) => (
        <header className="ca-fileview-head">
          {hasSide && <Button variant="ghost" size="sm" icon="layout-sidebar" className={cx('ca-fileview-toggle', side && 'is-on')} aria-label={side ? 'Hide the files' : 'Show the files'} title={side ? 'Hide the files this session showed you' : 'Show the files this session showed you'} aria-pressed={side} onClick={() => setSide(!side)} />}
          <Travel way={way} onTravel={travel} />
          <div className="ca-fileview-id">
            <FileName at={shown.at} name={name} folder={file.entry?.kind === 'folder'} titleId={titleId} onUp={(at) => show({ at })} />
            <Where device={device} entry={file.entry} />
          </div>
          <FileTools file={file} name={name} acts={acts} away={from.away} line={shown.line ?? null} onClose={onClose} />
        </header>
      )}
    >
      <div ref={mid} className="ca-fileview-mid">
        {side && hasSide && (
          <PreviewSide
            from={from}
            rows={rows}
            shown={id}
            open={open}
            said={said}
            onShow={show}
            onToggle={(r) => setOpen((was) => (was.has(spotId(r.at)) ? new Set([...was].filter((o) => o !== spotId(r.at))) : new Set([...was, spotId(r.at)])))}
          />
        )}
        <div className="ca-fileview-main">
          {why?.id === id && (
            <p className="ca-fileview-why" role="alert">
              {why.why}
            </p>
          )}
          <FileStage
            key={stop}
            from={from}
            device={device}
            at={shown.at}
            name={name}
            file={file}
            asked={said.has(namedId(shown.at))}
            line={shown.line ?? null}
            poster={shown.poster}
            nth={pictures.findIndex((r) => spotId(r.at) === id)}
            of={pictures.length}
            acts={acts}
            filter={filters.get(id) ?? ''}
            filterFirst={!(side && hasSide)}
            onFilter={(text) => setFilters((was) => new Map(was).set(id, text))}
            onTurn={turn}
            onAsk={() => setSaid((was) => new Set([...was, namedId(shown.at)]))}
            onTree={treeOf}
            onOpenIn={(path, entry) => show({ at: inside(shown.at, path), entry })}
            onOpen={(a) => show({ ...listedAt(bundles, a.at, a.entry), line: a.line })}
          />
        </div>
      </div>
    </Dialog>
  );
}

/** What a stop's file is called, before it's been looked up. */
const nameOf = ({ at, entry }: FileStop) => entry?.name ?? (at.entry || at.asset || at.path).split('/').filter(Boolean).pop() ?? '';

/** Back and forward through the files shown, as the window's bar has them for its sessions. With
 *  nowhere to go they're `aria-disabled`: a disabled one would keep the keys pressed on it. */
function Travel({ way, onTravel }: { way: FileHistory; onTravel: (dir: 'back' | 'forward') => void }) {
  const to = (dir: 'back' | 'forward', word: string, icon: string, none: string) => (
    <Button variant="ghost" size="sm" icon={icon} aria-label={word} aria-disabled={!way[dir]} title={`${way[dir] ? `${word} to ${middleTruncate(nameOf(way[dir]), 60)}` : none} (${chordSigns(HISTORY_CHORDS[dir])})`} onClick={() => onTravel(dir)} />
  );
  return (
    <div className="ca-fileview-travel" role="group" aria-label="Files you looked at">
      {to('back', 'Back', 'chevron-left', 'Back to the file you looked at before')}
      {to('forward', 'Forward', 'chevron-right', 'Forward again, after going back')}
    </div>
  );
}

/** The file's name, after the way to it from the folder its session named. */
function FileName({ at, name, folder, titleId, onUp }: { at: FileAt; name: string; folder: boolean; titleId: string; onUp: (at: FileAt) => void }) {
  return (
    <h2 className="ca-fileview-name" id={titleId}>
      {crumbsOf(at).map((c) => (
        <span key={spotId(c.at)} className="ca-fileview-crumb">
          <button type="button" className="ca-fileview-up" title={`Back to ${c.name}`} onClick={() => onUp(c.at)}>
            {c.name}
          </button>
          <Icon name="chevron-right" size={12} />
        </span>
      ))}
      <span className="ca-fileview-title" title={name}>
        {name}
        {folder && '/'}
      </span>
    </h2>
  );
}

/** Which machine it's on, when that's another, and the folder it's in. */
function Where({ device, entry }: { device: FilesDevice | null; entry: FileEntry | null }) {
  const now = useNow(60_000);
  return (
    <div className="ca-fileview-where">
      {device && <DeviceBadge device={device} now={now} />}
      {entry && (
        <span className="ca-fileview-path" title={entry.shown}>
          {parentOf(entry.shown)}
        </span>
      )}
    </div>
  );
}

export interface FileActs {
  open: () => void;
  save: () => void;
  copyImage: () => void;
  reveal: () => void;
  edit: (line: number | null) => void;
}

/** What the head's and a note's buttons do, each saying what goes wrong (`tried`). A file on another
 *  machine comes here first, and its copy is what's opened, saved or copied. */
function actsOf(from: FilesFrom, at: FileAt, asked: boolean, file: ShownFile, list: FolderList | null, tried: (work: Promise<unknown>) => void): FileActs {
  const here = file.entry?.path ?? '';
  const copies = async () => {
    const files = (list?.entries ?? []).filter((e) => e.kind === 'file');
    const paths: string[] = [];
    for (const f of files) paths.push(from.away && from.key ? await bringFile(from.key, inside(at, f.name), asked) : f.path);
    return paths;
  };
  return {
    // Something opening would run is shown in the Finder instead (launch.rs `open_file`).
    open: () => tried(file.get().then(openFile)),
    save: () => tried((list ? copies() : file.get().then((p) => [p])).then(saveCopies)),
    copyImage: () => tried(file.get().then(copyImage)),
    reveal: () => tried(revealFile(here)),
    edit: (line) => tried(editFile(here, line)),
  };
}

/** What can be done with the file: short of room, each is its icon, but the one that opens it. */
function FileTools({ file, name, acts, away, line, onClose }: { file: ShownFile; name: string; acts: FileActs; away: boolean; line: number | null; onClose: () => void }) {
  const [editor, setEditor] = useState<Profile | null>(null);
  useEffect(() => {
    let live = true;
    // Unsaid, the button is only not there: the file's menu still offers it.
    if (!away) yourEditor().then((e) => live && setEditor(e), () => {});
    return () => {
      live = false;
    };
  }, [away]);
  const { entry, stage } = file;
  const folder = entry?.kind === 'folder';
  const off = stage.kind !== 'file' && stage.kind !== 'folder';
  const there = !!entry && entry.kind !== 'gone';
  const tool = (label: string, icon: string, run: () => void, can: boolean, main = false) => (
    <Button key={label} variant="ghost" size="sm" icon={icon} className={main ? 'is-main' : undefined} title={label} aria-label={label} disabled={!can} onClick={run}>
      {label}
    </Button>
  );
  const image = !folder && fileView(name) === 'image';
  return (
    <div className="ca-fileview-tools">
      {image && tool('Copy image', 'photo', acts.copyImage, !off)}
      {!away && editor && tool(`Open in ${editor.name}`, 'code', () => acts.edit(line), there)}
      {!folder && tool(away ? 'Open locally' : 'Open', 'external', acts.open, away ? !off : there, true)}
      {!away && tool('Reveal in Finder', 'folder', acts.reveal, there)}
      {away && tool(folder ? 'Save copies…' : 'Save copy…', 'download', acts.save, !off)}
      <CopyButton text={entry?.path ?? ''} label="Copy path" title="Copy path" icon="link" disabled={!entry} />
      <span className="ca-fileview-rule" aria-hidden="true" />
      <Button variant="ghost" size="sm" icon="x" aria-label="Close" title="Close (esc)" onClick={onClose} />
    </div>
  );
}
