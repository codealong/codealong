// A folder in the preview: its pictures as a grid and its other files as lines under them, or all of
// it as lines, under a filter (filePreview.ts `filterEntries`, `filterTree`). The filter goes through
// what's right in the folder at once, and through all the folders in it as soon as its machine has
// said what they hold (`useTree`), which is asked once a word is typed.

import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import { fileView, filterEntries, filterTree, holdsWords, inside, shutWords, sizeWords, spotId, type EntryHit } from '../../filePreview';
import { useLatest } from '../../latest';
import { keysIn, typed } from '../../platform';
import { fileQuery } from '../../prFiles';
import { errorText } from '../../report';
import type { FileEntry, FolderList, FolderTree } from '../../types';
import { useDialogFind } from '../focusTrap';
import { Button, cx, Icon, Seg } from '../primitives';
import { useEscape } from '../useDismiss';
import { FileLine, MidCut, Thumb } from './FileBits';
import { Foot, type StageProps } from './FileStage';

const FOLDER = [
  { id: 'grid', label: 'Grid', icon: 'layout-grid' },
  { id: 'list', label: 'List', icon: 'list' },
] as const;

/** The most the filter's finds in a folder's own folders draw: past it another word is quicker than
 *  reading on. */
const UNDER_MOST = 200;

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
      <label className="ca-listfind-field" title={keysIn('Words in a name or the folders it’s in, any order; -word leaves out what holds it (⌘F)')}>
        <Icon name="search" size={12} />
        <input ref={input} value={value} placeholder="Filter this folder" aria-label="Filter this folder" autoFocus={autoFocus} spellCheck={false} autoCapitalize="off" autoCorrect="off" onChange={(e) => onChange(e.target.value)} onKeyDown={onKeyDown} />
        {value && <Button variant="ghost" size="sm" icon="x" aria-label="Clear the filter" title="Clear the filter (esc)" onMouseDown={(e) => e.preventDefault()} onClick={() => onChange('')} />}
      </label>
    </div>
  );
}

/** What's under a folder, as far as its machine has said. */
type Under = { kind: 'looking' } | { kind: 'tree'; tree: FolderTree } | { kind: 'failed'; why: string };

/** All that's under the folder, asked for once it's `wanted`; null until it is. */
function useTree(look: () => Promise<FolderTree>, wanted: boolean): Under | null {
  const [under, setUnder] = useState<Under>({ kind: 'looking' });
  const ask = useLatest(look);
  useEffect(() => {
    if (!wanted) return;
    let live = true;
    ask.current().then(
      (tree) => live && setUnder({ kind: 'tree', tree }),
      (err: unknown) => live && setUnder({ kind: 'failed', why: errorText(err) }),
    );
    return () => {
      live = false;
    };
  }, [wanted, ask]);
  return wanted ? under : null;
}

const isPicture = (e: FileEntry) => e.kind === 'file' && fileView(e.name) === 'image';
const many = (n: number) => n.toLocaleString('en-US');

/** What the filter says of how far it looked, under what it found. */
function Reach({ under, found }: { under: Under; found: number }) {
  if (under.kind === 'looking') return <Said>Looking in its folders…</Said>;
  if (under.kind === 'failed') return <Said>Its folders weren’t looked in. {under.why}</Said>;
  const shut = shutWords(under.tree);
  return (
    <>
      {found > UNDER_MOST && <Said>These are the first {many(UNDER_MOST)} of {many(found)} in its folders. Another word narrows them.</Said>}
      {under.tree.more && <Said>It holds too much to look through all of it.</Said>}
      {shut && <Said>Not looked in: {shut}. Open one to filter what’s in it.</Said>}
    </>
  );
}

const Said = ({ children }: { children: ReactNode }) => (
  <p className="ca-fileview-more" role="status">
    {children}
  </p>
);

/** What's at the foot: what the folder holds, or how much of it the filter leaves. */
function factsOfFolder(list: FolderList, left: { here: number; under: number } | null, tree: boolean, inner: boolean): string {
  const { holds } = list.folder;
  const said = left
    ? [list.more && tree ? `${many(left.here)} here` : `${many(left.here)} of ${list.more ? 'the first ' : ''}${many(list.entries.length)}`, tree && inner && `${many(left.under)} in its folders`]
    : [holds && holdsWords(holds), holds && holds.bytes > 0 && sizeWords(holds.bytes)];
  return said.filter(Boolean).join(' · ');
}

export function FolderView({ list, at, from, asked, filter, filterFirst, onFilter, onTree, onOpenIn }: StageProps & { list: FolderList }) {
  const [as, setAs] = useState<'grid' | 'list'>('grid');
  const filtering = filter.trim() !== '';
  // The one Return opens, by its place among those shown; none until you type or move to one.
  const [active, setActive] = useState(filtering ? 0 : -1);
  const stage = useRef<HTMLDivElement>(null);
  const { entries, more } = list;
  const inner = entries.some((e) => e.kind === 'folder');
  const hits = useMemo(() => filterEntries(entries, filter), [entries, filter]);
  // Words that only leave names out find nothing further in.
  const under = useTree(onTree, (inner || !!more) && fileQuery(filter).want.length > 0);
  const tree = under?.kind === 'tree' ? under.tree : null;
  const found = useMemo(() => (tree ? filterTree(list, tree, filter) : []), [list, tree, filter]);
  const drawn = found.slice(0, UNDER_MOST);
  const pictured = entries.some(isPicture);
  const grid = as === 'grid' && pictured;
  const pictures = grid ? hits.filter((h) => isPicture(h.entry)) : [];
  // Past the most a folder lists, the rest of its own come with what's under it.
  const lines = [...(grid ? hits.filter((h) => !isPicture(h.entry)) : hits), ...drawn.filter((h) => !h.dir)];
  const further = drawn.filter((h) => h.dir);
  const shown = [...pictures, ...lines, ...further];
  const on = Math.min(active, shown.length - 1);
  useEffect(() => {
    if (on >= 0) stage.current?.querySelector('.is-at')?.scrollIntoView?.({ block: 'nearest' });
  }, [on, filter]);
  const type = (text: string) => {
    onFilter(text);
    setActive(text.trim() ? 0 : -1);
  };
  // What only its name is known of is looked up as it opens.
  const open = ({ dir, entry }: EntryHit) => onOpenIn(`${dir}${entry.name}`, entries.includes(entry) ? entry : undefined);
  const pick = () => {
    if (on < 0) return;
    // The field goes as the folder does: the preview takes the keyboard back, for its arrows.
    stage.current?.closest<HTMLElement>('[role="dialog"]')?.focus({ preventScroll: true });
    open(shown[on]);
  };
  const row = (h: EntryHit, i: number) => (
    <li key={`${h.dir}${h.entry.name}`}>
      <FileLine name={h.entry.name} dir={h.dir} entry={h.entry} marks={h.marks} at={i === on} onOpen={() => open(h)} />
    </li>
  );
  const beyond = found.filter((h) => !h.dir).length;
  return (
    <>
      {(entries.length > 1 || inner) && <FolderFilter value={filter} autoFocus={filterFirst} onChange={type} onMove={(by) => setActive(Math.max(0, Math.min(shown.length - 1, on + by)))} onPick={pick} />}
      <div ref={stage} className="ca-fileview-stage">
        <div className="ca-fileview-folder">
          {pictures.length > 0 && (
            <div className="ca-fileview-grid">
              {pictures.map((h, i) => (
                <button key={h.entry.name} type="button" className={cx('ca-fileview-tile', i === on && 'is-at')} title={h.entry.name} onClick={() => open(h)}>
                  <Thumb key={spotId(inside(at, h.entry.name))} from={from} at={inside(at, h.entry.name)} entry={h.entry} asked={asked} icon={20} />
                  <span className="ca-fileview-tilename">
                    <MidCut name={h.entry.name} marks={h.marks} />
                    <span className="ca-fileview-size">{sizeWords(h.entry.size)}</span>
                  </span>
                </button>
              ))}
            </div>
          )}
          {lines.length > 0 && <ul className={cx('ca-filelines', pictures.length === 0 && 'is-list')}>{lines.map((h, i) => row(h, pictures.length + i))}</ul>}
          {further.length > 0 && (
            <>
              <h3 className="ca-fileview-further">In its folders</h3>
              <ul className="ca-filelines">{further.map((h, i) => row(h, pictures.length + lines.length + i))}</ul>
            </>
          )}
          {entries.length === 0 && <p className="ca-fileview-unshown">There’s nothing in it.</p>}
          {filtering && shown.length === 0 && under?.kind !== 'looking' && (
            <p className="ca-fileview-unshown">
              Nothing in this folder{tree && inner && ' or the folders in it'} has that in its name.{' '}
              <button type="button" className="ca-linkbtn" onClick={() => type('')}>
                Clear the filter
              </button>
            </p>
          )}
          {under && <Reach under={under} found={found.length} />}
          {more && !under && <p className="ca-fileview-more">It holds more than this: these are the first {many(entries.length)}.</p>}
        </div>
      </div>
      <Foot facts={factsOfFolder(list, filtering ? { here: hits.length + beyond, under: found.length - beyond } : null, !!tree, inner)}>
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
