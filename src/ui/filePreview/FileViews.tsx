// Each kind of file in the preview, with its own controls along the foot: a picture (fitted or at its
// own size, and the way to the next), a film or a recording in its player, a Markdown document as a
// reply is drawn or its source, code and text with its lines numbered, an HTML page in a frame that
// reaches nothing (filepage.rs) or its source, and a folder as pictures and lines, under a filter.

import { useContext, useEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent, type ReactNode } from 'react';
import { fileText, pageUrl, sentFileUrl } from '../../api';
import { shortOf } from '../../devices';
import { isFullPath } from '../../filePaths';
import { fileView, filterEntries, holdsWords, inside, sizeWords, spotId } from '../../filePreview';
import { count } from '../../format';
import { keysIn, typed } from '../../platform';
import { errorText } from '../../report';
import { useSyntax, type Run } from '../../syntax';
import type { FileAt, FileEntry, FolderList } from '../../types';
import { CopyButton } from '../CopyButton';
import { ImagesFrom } from '../DescriptionEditor';
import { useDialogFind } from '../focusTrap';
import { Markdown } from '../Markdown';
import { Button, CheckBox, cx, Icon, Seg } from '../primitives';
import { useEscape } from '../useDismiss';
import { FileLine, MidCut, Thumb } from './FileBits';
import { CantShow, factsOf, Foot, Note, type StageProps } from './FileStage';
import { FilesHereContext, NamesAt, type FilesHere } from './filesHere';

type Here = StageProps & { path: string };

const FIT = [
  { id: 'fit', label: 'Fit', title: 'As much as fits' },
  { id: 'full', label: '100%', title: 'At its own size' },
] as const;

export function ImageView({ path, name, file, asked, nth, of, onTurn, from }: Here) {
  const [zoom, setZoom] = useState<'fit' | 'full'>('fit');
  const [dims, setDims] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const turns = nth >= 0 && of > 1;
  const src = sentFileUrl(path, file.entry?.changed ?? 0, asked || from.away);
  return (
    <>
      <div className={cx('ca-fileview-stage is-image', zoom === 'fit' && 'is-fit')}>
        {failed ? (
          <p className="ca-fileview-unshown">This picture doesn’t read as one.</p>
        ) : (
          <img className="ca-fileview-pic" src={src} alt={name} draggable={false} onLoad={(e) => setDims(`${e.currentTarget.naturalWidth} × ${e.currentTarget.naturalHeight}`)} onError={() => setFailed(true)} />
        )}
        {turns && (
          <>
            <button type="button" className="ca-fileview-turn is-prev" tabIndex={-1} aria-hidden="true" onClick={() => onTurn(-1)}>
              <Icon name="chevron-left" size={18} />
            </button>
            <button type="button" className="ca-fileview-turn is-next" tabIndex={-1} aria-hidden="true" onClick={() => onTurn(1)}>
              <Icon name="chevron-right" size={18} />
            </button>
          </>
        )}
      </div>
      <Foot
        facts={factsOf(name, file.entry, dims)}
        middle={
          turns && (
            <span className="ca-fileview-nth">
              <Button variant="ghost" size="sm" icon="chevron-left" aria-label="Previous image" title="Previous image (←)" onClick={() => onTurn(-1)} />
              <span>
                {nth + 1} / {of}
              </span>
              <Button variant="ghost" size="sm" icon="chevron-right" aria-label="Next image" title="Next image (→)" onClick={() => onTurn(1)} />
            </span>
          )
        }
      >
        <Seg options={FIT} value={zoom} onPick={setZoom} label="Size" />
      </Foot>
    </>
  );
}

/** `0:24`, `1:02:09`. */
const lasts = (s: number) => {
  const at = Math.round(s);
  const [h, m, sec] = [Math.floor(at / 3600), Math.floor(at / 60) % 60, at % 60];
  return `${h ? `${h}:${String(m).padStart(2, '0')}` : m}:${String(sec).padStart(2, '0')}`;
};

export function MediaView({ path, name, file, asked, from, kind }: Here & { kind: 'video' | 'audio' }) {
  const [facts, setFacts] = useState<string[]>([]);
  const [failed, setFailed] = useState(false);
  const src = sentFileUrl(path, file.entry?.changed ?? 0, asked || from.away);
  const said = (el: HTMLVideoElement | HTMLAudioElement) => setFacts([Number.isFinite(el.duration) ? lasts(el.duration) : '', 'videoWidth' in el && el.videoWidth ? `${el.videoWidth} × ${el.videoHeight}` : '']);
  return (
    <>
      <div className="ca-fileview-stage is-media">
        {failed ? (
          <p className="ca-fileview-unshown">It can’t be played here. Open it in an app that can.</p>
        ) : kind === 'video' ? (
          <video src={src} controls preload="metadata" onLoadedMetadata={(e) => said(e.currentTarget)} onError={() => setFailed(true)} />
        ) : (
          <audio src={src} controls preload="metadata" onLoadedMetadata={(e) => said(e.currentTarget)} onError={() => setFailed(true)} />
        )}
      </div>
      <Foot facts={factsOf(name, file.entry, ...facts)} />
    </>
  );
}

type Read = { kind: 'text'; text: string; clipped: boolean } | { kind: 'binary' } | { kind: 'failed'; why: string };

/** A file's text; null until it's read. */
function useText(path: string, asked: boolean): Read | null {
  const [read, setRead] = useState<{ path: string; read: Read } | null>(null);
  useEffect(() => {
    let live = true;
    const said = (r: Read) => live && setRead({ path, read: r });
    fileText(path, asked).then(
      (r) => said(r.kind === 'asksFirst' ? { kind: 'failed', why: 'macOS asks before Codealong reads it.' } : r),
      (err: unknown) => said({ kind: 'failed', why: errorText(err) }),
    );
    return () => {
      live = false;
    };
  }, [path, asked]);
  return read?.path === path ? read.read : null;
}

const DOC = [
  { id: 'rendered', label: 'Rendered' },
  { id: 'source', label: 'Source' },
] as const;

export function TextView(props: Here & { markdown: boolean }) {
  const { path, name, file, from, asked, line, acts, markdown } = props;
  const read = useText(path, asked || from.away);
  const [as, setAs] = useState<'rendered' | 'source'>(markdown && line == null ? 'rendered' : 'source');
  const [wrap, setWrap] = useState(true);
  if (!read) return <Foot facts={factsOf(name, file.entry)} />;
  if (read.kind === 'binary') return <CantShow name={name} entry={file.entry} away={from.away} acts={acts} />;
  if (read.kind === 'failed')
    return (
      <Note icon="alert" title="Couldn’t read it" foot={factsOf(name, file.entry)}>
        {read.why}
      </Note>
    );
  const drawn = markdown && as === 'rendered';
  const lines = markdown ? null : count(read.text.replace(/\n$/, '').split('\n').length, 'line');
  return (
    <>
      <div className="ca-fileview-stage">{drawn ? <Doc {...props} text={read.text} /> : <Source name={name} text={read.text} clipped={read.clipped} wrap={wrap || markdown} line={line} />}</div>
      <Foot facts={factsOfText(name, lines, file.entry?.size ?? 0)}>
        {!markdown && (
          <label className="ca-fileview-wrap">
            <CheckBox checked={wrap} onChange={setWrap} />
            Wrap lines
          </label>
        )}
        <CopyButton text={read.text} label="Copy content" title={read.clipped ? 'Copy what’s shown' : 'Copy all of it'} />
        {markdown && <Seg options={DOC} value={as} onPick={setAs} label="Shown as" />}
      </Foot>
    </>
  );
}

const factsOfText = (name: string, lines: string | null, size: number) => {
  const [kind, bytes] = factsOf(name, { name, size } as Parameters<typeof factsOf>[1]).split(' · ');
  return [kind, lines, bytes].filter(Boolean).join(' · ');
};

/** A Markdown document as a reply is drawn, its own pictures and the paths it names among it, each
 *  found from the document and opening in this same preview. */
function Doc({ text, at, from, file, onOpen }: Here & { text: string }) {
  const here = useContext(FilesHereContext);
  const files = useMemo<FilesHere>(() => ({ from, device: here?.device ?? null, presented: here?.presented ?? null, open: onOpen }), [from, here, onOpen]);
  const path = file.entry?.path ?? at.path;
  const names = useMemo(() => {
    const page: FileAt = from.away ? at : { cursor: 0, n: 0, path };
    return (named: string): FileAt | null => {
      // A full path in it is one its machine may show only where the session named it too.
      if (isFullPath(named)) return { cursor: at.cursor, n: at.n, path: named };
      // What a page named by another page names in turn is further than its session's word goes.
      return page.asset ? null : { ...page, asset: named };
    };
  }, [from.away, at, path]);
  return (
    <ImagesFrom.Provider value={from.away ? shortOf(from.key ?? '') : null}>
      <FilesHereContext.Provider value={files}>
        <NamesAt.Provider value={names}>
          <div className="ca-fileview-doc">
            <Markdown text={text} />
          </div>
        </NamesAt.Provider>
      </FilesHereContext.Provider>
    </ImagesFrom.Provider>
  );
}

/** The most lines drawn: past it a window is slow to lay them out. Copy content has the rest. */
const LINES_MOST = 10_000;
/** The longest text colored: highlight.js holds the window up on a longer one. */
const COLORS_MOST = 200_000;

/** A file's text, its lines numbered; the numbers stay out of what's selected and copied. */
function Source({ name, text, clipped, wrap, line }: { name: string; text: string; clipped: boolean; wrap: boolean; line: number | null }) {
  const syntax = useSyntax(text.length <= COLORS_MOST);
  const box = useRef<HTMLDivElement>(null);
  const plain = useMemo(() => text.replace(/\r\n/g, '\n').replace(/\n$/, '').split('\n'), [text]);
  const lines = useMemo(() => {
    const language = syntax && text.length <= COLORS_MOST ? syntax.language(name) : null;
    const runs = syntax && language ? syntax.lines(plain.join('\n'), language) : null;
    return plain.slice(0, LINES_MOST).map((l, i): ReactNode => (runs?.[i] ? toned(runs[i]) : l) || ' ');
  }, [syntax, name, plain, text.length]);
  useEffect(() => {
    if (line != null) box.current?.querySelector(`[data-line="${line}"]`)?.scrollIntoView?.({ block: 'center' });
  }, [line, lines.length]);
  const more = plain.length > LINES_MOST || clipped;
  return (
    <>
      <div ref={box} className={cx('ca-fileview-code', wrap && 'is-wrap')} style={{ '--ca-digits': Math.max(2, String(lines.length).length) } as CSSProperties}>
        {lines.map((l, i) => (
          <div key={i} className={cx('ca-fileview-ln', line === i + 1 && 'is-at')} data-line={i + 1}>
            <span className="ca-fileview-no" aria-hidden="true">
              {i + 1}
            </span>
            <code>{l}</code>
          </div>
        ))}
      </div>
      {more && <p className="ca-fileview-more">It goes on: this is the first {count(lines.length, 'line')}. Open it to see the rest.</p>}
    </>
  );
}

const toned = (runs: Run[]): ReactNode =>
  runs.length > 0 &&
  runs.map((r, i) =>
    r.tone ? (
      <span key={i} className={`ca-syn-${r.tone}`}>
        {r.text}
      </span>
    ) : (
      r.text
    ),
  );

const PAGE = [
  { id: 'preview', label: 'Preview' },
  { id: 'source', label: 'Source' },
] as const;

export function HtmlView({ path, name, at, from, asked, file }: Here) {
  const [as, setAs] = useState<'preview' | 'source'>('preview');
  const [page, setPage] = useState<{ url: string } | { why: string } | null>(null);
  const read = useText(path, asked || from.away);
  const { key, away } = from;
  useEffect(() => {
    let live = true;
    pageUrl(path, asked, away && key ? { key, at } : null).then(
      (url) => live && setPage({ url }),
      (err: unknown) => live && setPage({ why: errorText(err) }),
    );
    return () => {
      live = false;
    };
    // A page is opened to a frame once; `at` is what `path` came of.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [path, asked, away, key]);
  const source = as === 'source';
  return (
    <>
      <div className="ca-fileview-stage">
        {source ? (
          read?.kind === 'text' && <Source name={name} text={read.text} clipped={read.clipped} wrap line={null} />
        ) : page && 'why' in page ? (
          <p className="ca-fileview-unshown">{page.why}</p>
        ) : (
          page && <iframe className="ca-fileview-html" title={name} sandbox="allow-scripts" src={page.url} />
        )}
      </div>
      <Foot
        facts={
          source ? (
            factsOf(name, file.entry)
          ) : (
            <>
              <span className="ca-tag" title="It runs apart from Codealong: its scripts work, but it can’t reach the network, your files or your sign-ins">
                <Icon name="shield-check" size={12} />
                Sandboxed
              </span>
              <span>Scripts run, without the network</span>
            </>
          )
        }
      >
        {source && read?.kind === 'text' && <CopyButton text={read.text} label="Copy content" title="Copy all of it" />}
        <Seg options={PAGE} value={as} onPick={setAs} label="Shown as" />
      </Foot>
    </>
  );
}

const FOLDER = [
  { id: 'grid', label: 'Grid', icon: 'layout-grid' },
  { id: 'list', label: 'List', icon: 'list' },
] as const;

interface FolderFilterProps {
  value: string;
  autoFocus: boolean;
  onChange: (text: string) => void;
  /** ↓ and ↑, through what it leaves. */
  onMove: (by: 1 | -1) => void;
  /** Return, which opens the one they're on. */
  onPick: () => void;
}

/** The field over what's in a folder. ⌘F anywhere in the preview brings the keyboard to it. */
function FolderFilter({ value, autoFocus, onChange, onMove, onPick }: FolderFilterProps) {
  const input = useRef<HTMLInputElement>(null);
  useDialogFind(input);
  // Escape clears it wherever the keyboard is, and closes the preview the next time.
  useEscape(() => onChange(''), value !== '');
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.nativeEvent.isComposing || !typed(e)) return;
    const act = { ArrowDown: () => onMove(1), ArrowUp: () => onMove(-1), Enter: onPick }[e.key];
    if (!act) return;
    e.preventDefault();
    act();
  };
  return (
    <div className="ca-fileview-find" role="search">
      <label className="ca-listfind-field" title={keysIn('Words a name holds, any order; -word leaves out the names that hold it (⌘F)')}>
        <Icon name="search" size={12} />
        <input ref={input} value={value} placeholder="Filter this folder" aria-label="Filter this folder" autoFocus={autoFocus} spellCheck={false} autoCapitalize="off" autoCorrect="off" onChange={(e) => onChange(e.target.value)} onKeyDown={onKeyDown} />
        {value && <Button variant="ghost" size="sm" icon="x" aria-label="Clear the filter" title="Clear the filter (esc)" onMouseDown={(e) => e.preventDefault()} onClick={() => onChange('')} />}
      </label>
    </div>
  );
}

const isPicture = (e: FileEntry) => e.kind === 'file' && fileView(e.name) === 'image';

export function FolderView({ list, at, from, asked, filter, filterFirst, onFilter, onOpenIn }: StageProps & { list: FolderList }) {
  const [as, setAs] = useState<'grid' | 'list'>('grid');
  const filtering = filter.trim() !== '';
  // The one Return opens, by its place among those shown; none until you type or move to one.
  const [active, setActive] = useState(filtering ? 0 : -1);
  const stage = useRef<HTMLDivElement>(null);
  const { entries, more } = list;
  const hits = useMemo(() => filterEntries(entries, filter), [entries, filter]);
  const pictured = entries.some(isPicture);
  const grid = as === 'grid' && pictured;
  const pictures = grid ? hits.filter((h) => isPicture(h.entry)) : [];
  const lines = grid ? hits.filter((h) => !isPicture(h.entry)) : hits;
  const shown = [...pictures, ...lines];
  const on = Math.min(active, shown.length - 1);
  useEffect(() => {
    if (on >= 0) stage.current?.querySelector('.is-at')?.scrollIntoView?.({ block: 'nearest' });
  }, [on, filter]);
  const type = (text: string) => {
    onFilter(text);
    setActive(text.trim() ? 0 : -1);
  };
  const pick = () => {
    if (on < 0) return;
    // The field goes as the folder does: the preview takes the keyboard back, for its arrows.
    stage.current?.closest<HTMLElement>('[role="dialog"]')?.focus({ preventScroll: true });
    onOpenIn(shown[on].entry);
  };
  const listed = entries.length.toLocaleString('en-US');
  const holds = list.folder.holds;
  const facts = filtering ? `${hits.length.toLocaleString('en-US')} of ${more ? `the first ${listed}` : listed}` : holds && [holdsWords(holds), holds.bytes > 0 && sizeWords(holds.bytes)].filter(Boolean).join(' · ');
  return (
    <>
      {entries.length > 1 && <FolderFilter value={filter} autoFocus={filterFirst} onChange={type} onMove={(by) => setActive(Math.max(0, Math.min(shown.length - 1, on + by)))} onPick={pick} />}
      <div ref={stage} className="ca-fileview-stage">
        <div className="ca-fileview-folder">
          {pictures.length > 0 && (
            <div className="ca-fileview-grid">
              {pictures.map(({ entry: e, marks }, i) => (
                <button key={e.name} type="button" className={cx('ca-fileview-tile', i === on && 'is-at')} title={e.name} onClick={() => onOpenIn(e)}>
                  <Thumb key={spotId(inside(at, e.name))} from={from} at={inside(at, e.name)} entry={e} asked={asked} icon={20} />
                  <span className="ca-fileview-tilename">
                    <MidCut name={e.name} marks={marks} />
                    <span className="ca-fileview-size">{sizeWords(e.size)}</span>
                  </span>
                </button>
              ))}
            </div>
          )}
          {lines.length > 0 && (
            <ul className={cx('ca-filelines', pictures.length === 0 && 'is-list')}>
              {lines.map(({ entry: e, marks }, i) => (
                <li key={e.name}>
                  <FileLine name={e.name} entry={e} marks={marks} at={pictures.length + i === on} onOpen={() => onOpenIn(e)} />
                </li>
              ))}
            </ul>
          )}
          {entries.length === 0 && <p className="ca-fileview-unshown">There’s nothing in it.</p>}
          {filtering && hits.length === 0 && (
            <p className="ca-fileview-unshown">
              Nothing in this folder has that in its name.{entries.some((e) => e.kind === 'folder') && ' The filter doesn’t look inside its folders.'}{' '}
              <button type="button" className="ca-linkbtn" onClick={() => type('')}>
                Clear the filter
              </button>
            </p>
          )}
          {more && <p className="ca-fileview-more">{filtering ? `It holds more than the filter looks through: the first ${listed}.` : `It holds more than this: these are the first ${listed}.`}</p>}
        </div>
      </div>
      <Foot facts={facts}>
        {pictured && (
          <Seg
            options={FOLDER}
            value={as}
            onPick={(to) => {
              setAs(to);
              // The other look has them in an order of its own.
              setActive(filtering ? 0 : -1);
            }}
            label="Shown as"
            look="icon"
            iconSize={13}
          />
        )}
      </Foot>
    </>
  );
}
