// A PR's changed files, its details' Changes tab (PrInspector.tsx `PrDetails`): a row each, its
// name first and its folder after it, quieter, opening to its diff. A filter sits beside the
// heading and stays at the top while the list scrolls under it, on every PR, since it finds what
// the diffs say as well as the files' names: what's typed narrows the list to the paths that hold every word (prFiles.ts), `-word`
// leaving some out, and lists after them the files whose changes mention it, so a name is found
// where the PR changed it as well as where it lives. The words are marked in the paths and in the
// diffs. ↑ ↓ pick a file, ⏎ opens or closes it, Escape clears the filter, then leaves it; while
// it filters, the files it lists open and close together. ⌥⌘F goes to the filter where the
// window says so (`keys`) and it's for the PR's panel or card (findKeys.ts), and so does a click
// on how much the PR changes, beside its tabs (`FilesFinder`), each showing the tab first (`onShow`).
// What's typed is kept for each PR while the window shows another. Where the PR has had commits
// since your last review of it, a switch beside the heading shows only what changed since
// (`SinceScope`, since.ts), which the pill beside the line over its box turns on.
//
// Another switch lists the files in a tree of their folders instead (prFiles.ts `fileTree`), a
// folder that holds only a folder drawn with it, as an editor's tree draws them; it's kept as you
// left it, for every PR. A click on a folder, or ⏎ on it, shuts it or opens it again, and a shut
// folder says how many files it holds; ↑ ↓ go over the folders and files you can see, and Open all
// opens the folders the files it opens are in.
//
// A diff has each line's numbers before and after (prFiles.ts `parsePatch`), one under the other
// (unified) or, where the list is wide enough, side by side (split), its code in its language's
// colors (syntax.ts, by the file's name; prFiles.ts `diffRuns`), and its long lines wrap or
// scroll sideways; both are kept as you left them, for every PR. Where the window can open files
// (`FileOpener`), each row has, at its end, its diff in your editor (the editor's own icon; its
// side before is where the PR's branch began, its side after your copy in the worktree that
// holds the PR, else the PR's) and the file on GitHub, which show as the pointer comes onto the
// row; a right-click gives those and the file at its first change (menus.ts `prFileMenu`), and a
// line's number after opens the file at that line, in the worktree that holds the PR.

import { forwardRef, Fragment, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type MouseEvent as ReactMouseEvent, type ReactNode } from 'react';
import { flushSync } from 'react-dom';
import { filterPressed, findsAt } from '../findKeys';
import { useLatest } from '../latest';
import { diffRuns, drawnFor, fileTree, filterFiles, fileQuery, foldersOf, isShut, marks, parsePatch, pieces, splitPath, splitRows, treeRows, type DiffLine, type FileFolder, type FileHit, type TreeRow } from '../prFiles';
import { flag, oneOf, useStored } from '../stored';
import { paint, useSyntax, type Run } from '../syntax';
import type { PrFile } from '../types';
import { cx, Icon, Kbd, Seg } from './primitives';
import { typed } from '../platform';

/** How diffs are drawn, as you left them, for every PR. */
const LAYOUT_KEY = 'codealong.diffLayout';
const WRAP_KEY = 'codealong.diffWrap';
const LAYOUTS = ['unified', 'split'] as const;
type Layout = (typeof LAYOUTS)[number];
const LAYOUT_CODEC = oneOf(LAYOUTS);

/** Whether the files are listed one after another or in a tree of their folders, as you left it,
 *  for every PR. */
const SHAPE_KEY = 'codealong.prFilesShape';
const SHAPES = ['list', 'tree'] as const;
type Shape = (typeof SHAPES)[number];
const SHAPE_CODEC = oneOf(SHAPES);

/** The rows `hits` are listed as: in a tree of their folders, those in `shut` folded, or one after
 *  another. */
function listRows(hits: FileHit[], shape: Shape, shut: ReadonlySet<string>): TreeRow[] {
  return shape === 'tree' ? treeRows(fileTree(hits), shut) : hits.map((hit) => ({ kind: 'file', hit, depth: 0 }));
}

/** How far in a row of the tree is drawn (`--prfile-depth`, PrFiles.css). */
const indent = (depth: number): CSSProperties | undefined => (depth > 0 ? ({ '--prfile-depth': depth } as CSSProperties) : undefined);

/** The narrowest the list is offered side by side at: less leaves each side too little. */
const SPLIT_FROM = 760;

/** An editor a file opens in, as its button shows it: its name and its app's icon. */
export interface FileEditor {
  name: string;
  icon?: string;
}

/** How a window opens a PR's changed files outside it (PrInspector.tsx `PrDetails` builds it). */
export interface FileOpener {
  /** The editor a diff opens in, where one of yours can. */
  diff: FileEditor | null;
  /** Your editor, where a worktree on this Mac holds the PR: a file opens there at a line. */
  file: FileEditor | null;
  /** Where a diff's sides come from, for its button's tooltip: where its branch began, or the
   *  commit you last reviewed while the list shows what changed since. */
  before: string;
  after: string;
  open: (file: PrFile, how: 'diff' | 'file', line?: number | null) => void;
  github: (file: PrFile) => void;
  /** Its right-click menu, with the line it opens at. */
  menu: (file: PrFile) => void;
}

/** The most a filter's files open at once. */
const OPEN_ALL = 30;

const PATCH_LINES = 400;

/** What's typed in each PR's filter, kept while the window goes from one PR to the next. */
const queries = new Map<string, string>();

/** Text with `words` marked where they fall. */
function Marked({ text, ranges, from, to }: { text: string; ranges: [number, number][]; from?: number; to?: number }) {
  return (
    <>
      {pieces(text, ranges, from, to).map((p, i) => (p.hit ? <mark key={i}>{p.text}</mark> : p.text))}
    </>
  );
}

/** A line's code in its colors, where it has them (`Run`s), with what the filter found marked. */
function Code({ text, runs, words }: { text: string; runs?: Run[]; words: string[] }) {
  const ranges = words.length > 0 ? marks(text, words) : [];
  if (!runs) return <Marked text={text} ranges={ranges} />;
  const tone = (r: Run, i: number) => (r.tone ? <span key={i} className={`ca-syn-${r.tone}`}>{r.text}</span> : r.text);
  return (
    <>
      {paint(runs, ranges).map((g, i) => (g.hit ? <mark key={i}>{g.runs.map(tone)}</mark> : <Fragment key={i}>{g.runs.map(tone)}</Fragment>))}
    </>
  );
}

/** How a diff is drawn: one under the other or side by side, and whether long lines wrap. */
interface View {
  layout: Layout;
  wrap: boolean;
}

const SIGN: Record<DiffLine['kind'], string> = { add: '+', del: '−', ctx: '', hunk: '', note: '' };

/** A file's diff, numbered (`parsePatch`), in the colors of the language `path` names. Opened for
 *  what its changes mention (`seek`), the first mention comes into view. With `onLine`, a line's
 *  number after opens the file at that line. */
function Patch({ path, text, words, seek, view, onLine }: { path: string; text: string; words: string[]; seek: boolean; view: View; onLine?: { title: (line: number) => string; run: (line: number) => void } }) {
  const [all, setAll] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (seek) box.current?.querySelector('mark')?.scrollIntoView({ block: 'center' });
    // eslint-disable-next-line react-hooks/exhaustive-deps -- seek is read only as the diff opens; scrolling again as search words change would jump away from where you scrolled
  }, []);
  const lines = useMemo(() => parsePatch(text), [text]);
  // A file opened for what its changes mention shows them all, so none of it is below a fold.
  const mentions = words.length > 0 && lines.slice(PATCH_LINES).some((l) => marks(l.text, words).length > 0);
  const whole = all || mentions;
  const shown = useMemo(() => (whole ? lines : lines.slice(0, PATCH_LINES)), [lines, whole]);
  // Only what's shown is colored, so a long diff costs no more than its first lines until it's all
  // shown.
  const syntax = useSyntax();
  const language = useMemo(() => syntax?.language(path) ?? null, [syntax, path]);
  const runs = useMemo(() => (syntax && language ? diffRuns(shown, (code) => syntax.lines(code, language)) : null), [syntax, language, shown]);
  // A line on the side before, or after: a line kept is colored as the file was on the left of a
  // split diff, and as it is everywhere else.
  const code = (l: DiffLine, after: boolean) => <Code text={l.text} runs={(after ? runs?.after : runs?.before)?.get(l)} words={words} />;
  const num = (n: number | null, after: boolean) =>
    n !== null && after && onLine ? (
      <button type="button" className="ca-patch-num is-link" title={onLine.title(n)} onClick={() => onLine.run(n)}>
        {n}
      </button>
    ) : (
      <span className="ca-patch-num">{n}</span>
    );
  // A line across the whole diff: a hunk's header (with the function it's in, which the filter
  // finds too), or git's note about a newline.
  const across = (l: DiffLine, key: number) => (
    <div key={key} className={`ca-patch-row is-${l.kind}`}>
      <span className="ca-patch-across">{code(l, true)}</span>
    </div>
  );
  const side = (l: DiffLine | null, after: boolean): ReactNode =>
    l ? (
      <>
        {num(after ? l.new : l.old, after)}
        <span className="ca-patch-sign">{SIGN[l.kind]}</span>
        <span className="ca-patch-code">{code(l, after)}</span>
      </>
    ) : (
      <span className="ca-patch-none" />
    );
  const split = view.layout === 'split';
  // Split, a selection keeps to the side it begins on (PrFiles.css), so what's copied is that
  // side's code rather than both sides' lines in turn. It's an attribute on the box, which React
  // leaves alone when the diff renders again. A press on the other side lets go of what was
  // selected first: the lines go one side then the other, so a selection on one side spans the
  // other's in between, and a press inside a selection drags it rather than beginning a new one.
  // A right-click changes nothing, nor a Shift-click, which takes the selection on to where it's
  // pressed, on the side it began on.
  const from = (e: ReactMouseEvent<HTMLDivElement>) => {
    if (e.button !== 0 || e.shiftKey) return;
    const half = e.target instanceof Element ? e.target.closest('.ca-patch-half') : null;
    const side = half ? (half.previousElementSibling ? 'after' : 'before') : undefined;
    const el = e.currentTarget;
    if (side === el.dataset.from) return;
    window.getSelection()?.removeAllRanges();
    if (side) el.dataset.from = side;
    else delete el.dataset.from;
  };
  return (
    <>
      <div className={cx('ca-patch', split ? 'is-split' : 'is-unified', (split || view.wrap) && 'is-wrap')} ref={box} onMouseDown={split ? from : undefined}>
        {split
          ? splitRows(shown).map((r, i) =>
              r.kind === 'pair' ? (
                <div key={i} className={cx('ca-patch-row', r.left === r.right ? 'is-ctx' : 'is-change')}>
                  <span className={cx('ca-patch-half', r.left && `is-${r.left.kind}`)}>{side(r.left, false)}</span>
                  <span className={cx('ca-patch-half', r.right && `is-${r.right.kind}`)}>{side(r.right, true)}</span>
                </div>
              ) : (
                across(r.line, i)
              ),
            )
          : shown.map((l, i) =>
              l.kind === 'hunk' || l.kind === 'note' ? (
                across(l, i)
              ) : (
                <div key={i} className={`ca-patch-row is-${l.kind}`}>
                  {num(l.old, false)}
                  {num(l.new, true)}
                  <span className="ca-patch-sign">{SIGN[l.kind]}</span>
                  <span className="ca-patch-code">{code(l, l.kind !== 'del')}</span>
                </div>
              ),
            )}
      </div>
      {shown.length < lines.length && (
        <button type="button" className="ca-more-btn" onClick={() => setAll(true)}>
          Show all {lines.length.toLocaleString('en-US')} lines
        </button>
      )}
    </>
  );
}

const STATUS_LETTER: Record<string, string> = { added: 'A', removed: 'D', modified: 'M', renamed: 'R', copied: 'C', changed: 'M' };
const STATUS_WORD: Record<string, string> = { added: 'Added', removed: 'Deleted', modified: 'Changed', renamed: 'Renamed', copied: 'Copied', changed: 'Changed' };

/** An editor's own icon, else a line icon in its place. */
function EditorMark({ editor, icon }: { editor: FileEditor; icon: string }) {
  return editor.icon ? <img className="ca-appicon" src={editor.icon} alt="" /> : <Icon name={icon} size={14} />;
}

/** Brings the row the keyboard is on into view. */
function useInView(active: boolean) {
  const row = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (active) row.current?.scrollIntoView({ block: 'nearest' });
  }, [active]);
  return row;
}

/** A folder of the tree: a click shuts it or opens it again, and shut, it says how many files it
 *  holds. */
function FolderRow({ folder, depth, open, active, words, onToggle }: { folder: FileFolder; depth: number; open: boolean; active: boolean; words: string[]; onToggle: () => void }) {
  const row = useInView(active);
  const { path, name, count } = folder;
  return (
    <div ref={row} className={cx('ca-prfile', 'is-folder', open && 'is-open', active && 'is-active')} style={indent(depth)}>
      <div className="ca-prfile-bar">
        <button type="button" className="ca-prfile-head" aria-expanded={open} onClick={onToggle} title={path}>
          <Icon name="chevron-right" size={12} stroke={2} />
          <Icon name="folder" size={12} />
          <span className="ca-prfolder-name">
            <Marked text={path} ranges={words.length > 0 ? marks(path, words) : []} from={path.length - name.length} />
          </span>
          {!open && <span className="ca-prfolder-count">{count === 1 ? '1 file' : `${count} files`}</span>}
        </button>
      </div>
    </div>
  );
}

/** A file: in the list, its name, then its folder; in the tree (`depth`), its name alone, under
 *  its folder. */
function FileRow({ hit, depth, open, active, words, view, opener, onToggle }: { hit: FileHit; depth: number | null; open: boolean; active: boolean; words: string[]; view: View; opener?: FileOpener; onToggle: () => void }) {
  const { file, inPath, lines } = hit;
  const { dir, name } = splitPath(file.path);
  const row = useInView(active);
  const editor = opener?.file;
  const onLine = opener && editor ? { title: (n: number) => `Open in ${editor.name} at line ${n}`, run: (n: number) => opener.open(file, 'file', n) } : undefined;
  const diffTitle = opener?.diff && `Open the diff in ${opener.diff.name}: ${opener.before}, beside ${opener.after}`;
  return (
    <div ref={row} className={cx('ca-prfile', open && 'is-open', active && 'is-active')} style={indent(depth ?? 0)}>
      <div
        className="ca-prfile-bar"
        onContextMenu={
          opener &&
          ((e) => {
            e.preventDefault();
            opener.menu(file);
          })
        }
      >
        <button type="button" className="ca-prfile-head" aria-expanded={open} onClick={onToggle} title={file.previous ? `${file.previous} → ${file.path}` : file.path}>
          <Icon name="chevron-right" size={12} stroke={2} />
          <span className={`ca-prfile-status is-${file.status}`} title={STATUS_WORD[file.status]}>
            {STATUS_LETTER[file.status] ?? '·'}
          </span>
          <span className="ca-prfile-path">
            <span className="ca-prfile-name">
              <Marked text={file.path} ranges={inPath} from={file.path.length - name.length} />
            </span>
            {dir && depth === null && (
              <span className="ca-prfile-dir">
                <bdi>
                  <Marked text={file.path} ranges={inPath} to={dir.length} />
                </bdi>
              </span>
            )}
          </span>
          {lines > 0 && <span className="ca-prfile-mentions">{lines === 1 ? '1 line' : `${lines} lines`}</span>}
          <span className="ca-diff">
            +{file.additions} −{file.deletions}
          </span>
        </button>
        {opener && (
          <span className="ca-prfile-acts">
            {opener.diff && (
              <button type="button" className="ca-prfile-act" aria-label={`Open diff in ${opener.diff.name}`} title={diffTitle || undefined} onClick={() => opener.open(file, 'diff')}>
                <EditorMark editor={opener.diff} icon="git-compare" />
              </button>
            )}
            <button type="button" className="ca-prfile-act" aria-label="Open on GitHub" title="Open on GitHub" onClick={() => opener.github(file)}>
              <Icon name="external" size={13} />
            </button>
          </span>
        )}
      </div>
      {open &&
        (file.patch ? (
          <Patch path={file.path} text={file.patch} words={words} seek={lines > 0} view={view} onLine={onLine} />
        ) : (
          <p className="ca-empty ca-prfile-nodiff">
            GitHub doesn’t show a diff for this file here.
            {opener?.diff && (
              <button type="button" className="ca-linkbtn" onClick={() => opener.open(file, 'diff')}>
                Open diff in {opener.diff.name}
              </button>
            )}
            {opener && (
              <button type="button" className="ca-linkbtn" onClick={() => opener.github(file)}>
                Open on GitHub
              </button>
            )}
          </p>
        ))}
    </div>
  );
}

/** The element `el` scrolls in. */
function scroller(el: Element | null): Element | null {
  for (let p = el?.parentElement; p; p = p.parentElement) {
    if (/(auto|scroll)/.test(getComputedStyle(p).overflowY)) return p;
  }
  return null;
}

/** Whether `el` has scrolled out of sight, above what shows. */
export function scrolledPast(el: Element | null): boolean {
  const view = scroller(el);
  return !!el && !!view && el.getBoundingClientRect().bottom <= view.getBoundingClientRect().top;
}

/** Takes the cursor to the filter, from outside the list. */
export interface FilesFinder {
  find: () => void;
}

/** The changes since your last review of the PR (since.ts), which the list shows in place of all
 *  of them while `on`, its caller handing it their files: the commit your review was of, what the
 *  switch says of them, and what's said under the heading meanwhile (being read, why they can't
 *  be told apart, or that no file changed). */
export interface SinceScope {
  commit: string;
  on: boolean;
  onPick: (on: boolean) => void;
  title: string;
  note: ReactNode | null;
}

interface PrFilesProps {
  /** The PR's key, for what's typed in its filter. */
  prKey: string;
  files: PrFile[];
  /** How many files the PR changes, of which `files` may be the first. */
  total: number;
  more: boolean;
  /** ⌥⌘F goes to the filter. */
  keys?: boolean;
  /** Shows the tab the files are on, before the filter's gone to. */
  onShow?: () => void;
  /** Where the window can open the files outside it. */
  opener?: FileOpener;
  /** A switch between all its changes and those since your review, where it's had commits since. */
  since?: SinceScope;
}

/** Whether `el` is at least `px` wide, as it's drawn and as it changes. It's measured again as it
 *  draws, too: a list drawn while its tab was hidden is nothing wide until the tab shows, and
 *  WebKit holds back a resize's word while a window is hidden. */
function useWide(el: { readonly current: Element | null }, px: number): boolean {
  const [wide, setWide] = useState(false);
  // eslint-disable-next-line react-hooks/exhaustive-deps -- intentionally runs after every render so a tab shown from hidden remeasures when WebKit withheld ResizeObserver; setWide bails out on equal booleans
  useLayoutEffect(() => {
    const at = el.current;
    if (at) setWide(at.getBoundingClientRect().width >= px);
  });
  useLayoutEffect(() => {
    const at = el.current;
    if (!at) return;
    const watch = new ResizeObserver(([entry]) => setWide(entry.contentRect.width >= px));
    watch.observe(at);
    return () => watch.disconnect();
  }, [el, px]);
  return wide;
}

export const PrFiles = forwardRef<FilesFinder, PrFilesProps>(function PrFiles({ prKey, files, total, more, keys = false, onShow, opener, since }, ref) {
  const [query, setQuery] = useState(() => queries.get(prKey) ?? '');
  const [open, setOpen] = useState<ReadonlySet<string>>(() => new Set());
  const [active, setActive] = useState(-1);
  const [focused, setFocused] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const top = useRef<HTMLDivElement>(null);
  const [layout, setLayout] = useStored<Layout>(LAYOUT_KEY, LAYOUT_CODEC, 'unified');
  const [wrap, setWrap] = useStored(WRAP_KEY, flag, false);
  const [shape, setShape] = useStored<Shape>(SHAPE_KEY, SHAPE_CODEC, 'list');
  // The tree's folders you've shut, by path.
  const [shut, setShut] = useState<ReadonlySet<string>>(() => new Set());

  useEffect(() => {
    queries.set(prKey, query);
  }, [prKey, query]);

  const words = useMemo(() => fileQuery(query).want, [query]);
  const filtering = query.trim().length > 0;
  const { named, mentioned } = useMemo(() => filterFiles(files, query), [files, query]);
  const hits = useMemo(() => [...named, ...mentioned], [named, mentioned]);
  // What's drawn, and what ↑ ↓ go over: the files, and in the tree their folders, the named ones'
  // then the mentioned ones'.
  const namedRows = useMemo(() => listRows(named, shape, shut), [named, shape, shut]);
  const mentionedRows = useMemo(() => listRows(mentioned, shape, shut), [mentioned, shape, shut]);
  const rows = useMemo(() => [...namedRows, ...mentionedRows], [namedRows, mentionedRows]);
  // The row the keyboard is on, among those drawn: shutting a folder can leave fewer.
  const at = Math.min(active, rows.length - 1);

  const section = useRef<HTMLElement>(null);
  // Side by side only where there's room for both sides; your choice is kept for when there is.
  const wide = useWide(section, SPLIT_FROM);
  const view: View = { layout: wide ? layout : 'unified', wrap };
  const find = () => {
    // Shown at once, so what follows finds the list where it's drawn.
    if (onShow) flushSync(onShow);
    // The list comes into view at its heading, unless the heading's in view already: stuck at
    // the top over the files, it stays where you'd scrolled to.
    const at = top.current?.getBoundingClientRect();
    const view = scroller(section.current)?.getBoundingClientRect();
    if (at && view && (at.top < view.top || at.bottom > view.bottom)) section.current?.scrollIntoView({ block: 'start' });
    input.current?.focus();
    input.current?.select();
  };
  useImperativeHandle(ref, () => ({ find }));

  // Ahead of the window's own keys, which filter the list with ⌥⌘F that no files took.
  const finding = useLatest(find);
  useEffect(() => {
    if (!keys) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing) return;
      if (!filterPressed(e)) return;
      if (!findsAt(section.current)) return;
      e.preventDefault();
      finding.current();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [keys, finding]);

  const toggle = (path: string) =>
    setOpen((was) => {
      const next = new Set(was);
      if (!next.delete(path)) next.add(path);
      return next;
    });
  // A folder's row opens by opening every folder it's drawn for, and shuts as itself.
  const fold = (folder: FileFolder) =>
    setShut((was) => {
      const next = new Set(was);
      if (isShut(folder, was)) for (const p of drawnFor(folder)) next.delete(p);
      else next.add(folder.path);
      return next;
    });
  const pick = (r: TreeRow) => (r.kind === 'folder' ? fold(r.folder) : toggle(r.hit.file.path));
  const allOpen = hits.length > 0 && hits.every((h) => open.has(h.file.path));
  const openAll = () => {
    // What opens shows, in the folders it's in.
    if (!allOpen)
      setShut((was) => {
        const next = new Set(was);
        for (const h of hits) for (const f of foldersOf(h.file.path)) next.delete(f);
        return next;
      });
    setOpen((was) => {
      const next = new Set(was);
      for (const h of hits) {
        if (allOpen) next.delete(h.file.path);
        else next.add(h.file.path);
      }
      return next;
    });
  };

  const type = (text: string) => {
    setQuery(text);
    setActive(text.trim() ? 0 : -1);
  };

  // What the filter found is counted against the files it looked through, which can be fewer than
  // the PR's (the first hundred) or, read later than the board, more.
  const count = filtering ? `${hits.length} of ${files.length}` : `${total}${more ? ` (first ${files.length} shown)` : ''}`;
  const row = (r: TreeRow, i: number) =>
    r.kind === 'folder' ? (
      <FolderRow key={`folder:${r.folder.path}`} folder={r.folder} depth={r.depth} open={!isShut(r.folder, shut)} active={focused && i === at} words={words} onToggle={() => fold(r.folder)} />
    ) : (
      <FileRow key={r.hit.file.path} hit={r.hit} depth={shape === 'tree' ? r.depth : null} open={open.has(r.hit.file.path)} active={focused && i === at} words={words} view={view} opener={opener} onToggle={() => toggle(r.hit.file.path)} />
    );

  return (
    <section className="ca-insp-sec ca-prfiles-sec" aria-label="Files changed" ref={section}>
      <div className="ca-prfiles-top" ref={top}>
        <h4 className="ca-label">Files changed · {count}</h4>
        {since && (
          <Seg<'all' | 'since'>
            label="Which changes"
            value={since.on ? 'since' : 'all'}
            onPick={(v) => since.onPick(v === 'since')}
            options={[
              { id: 'all', label: 'All', title: 'Every change the PR makes' },
              { id: 'since', label: `Since ${since.commit.slice(0, 7)}`, title: since.title },
            ]}
          />
        )}
        {filtering && hits.length > 1 && hits.length <= OPEN_ALL && (
          <button type="button" className="ca-linkbtn" onClick={openAll}>
            {allOpen ? 'Close all' : 'Open all'}
          </button>
        )}
        <span className="ca-prfiles-view">
          {files.length > 1 && (
            <Seg<Shape>
              look="icon"
              label="How files are listed"
              value={shape}
              onPick={(s) => {
                // The keyboard's row is a place in the other shape's rows: it starts again.
                setShape(s);
                setActive(filtering ? 0 : -1);
              }}
              options={[
                { id: 'list', label: 'List', icon: 'list', title: 'List: each file, its folder after its name' },
                { id: 'tree', label: 'Tree', icon: 'list-tree', title: 'Tree: the files in their folders' },
              ]}
            />
          )}
          {wide && (
            <Seg<Layout>
              look="icon"
              label="How diffs are drawn"
              value={layout}
              onPick={setLayout}
              options={[
                { id: 'unified', label: 'Unified', icon: 'layout-rows', title: 'Unified: what it removed over what it added' },
                { id: 'split', label: 'Split', icon: 'layout-columns', title: 'Split: before on the left, after on the right' },
              ]}
            />
          )}
          {view.layout === 'unified' && (
            <Seg<'wrap'> look="icon" toggles label="Long lines" value={wrap ? 'wrap' : null} onPick={() => setWrap((w) => !w)} options={[{ id: 'wrap', label: 'Wrap long lines', icon: 'text-wrap', title: wrap ? 'Long lines wrap. Click to scroll them sideways' : 'Long lines scroll sideways. Click to wrap them' }]} />
          )}
        </span>
        <label className="ca-prfiles-filter" title="Words a file’s path holds, any order; -word leaves out the paths that hold it. Files whose changes mention them come after.">
          <Icon name="search" size={12} />
          <input
            ref={input}
            value={query}
            placeholder="Filter files"
            aria-label="Filter the files changed"
            spellCheck={false}
            onChange={(e) => type(e.target.value)}
            onFocus={() => setFocused(true)}
            onBlur={() => setFocused(false)}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing || !typed(e)) return;
              if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
                e.preventDefault();
                const step = e.key === 'ArrowDown' ? 1 : -1;
                setActive(Math.max(0, Math.min(rows.length - 1, at + step)));
              } else if (e.key === 'Enter') {
                const r = rows[Math.max(0, at)];
                if (!r) return;
                e.preventDefault();
                setActive(Math.max(0, at));
                pick(r);
              } else if (e.key === 'Escape') {
                // Clears the filter, then leaves it; the window's own Escape waits for the next.
                e.preventDefault();
                if (query) type('');
                else input.current?.blur();
              }
            }}
          />
          {query ? (
            <button
              type="button"
              className="ca-prfiles-clear"
              aria-label="Clear the filter"
              title="Clear the filter"
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => {
                type('');
                input.current?.focus();
              }}
            >
              <Icon name="x" size={11} />
            </button>
          ) : (
            keys && !focused && <Kbd keys={['⌘', 'F']} />
          )}
        </label>
      </div>
      {since?.on && since.note && <p className="ca-prfiles-since">{since.note}</p>}
      <div className="ca-prfiles">{namedRows.map((r, i) => row(r, i))}</div>
      {mentioned.length > 0 && (
        <>
          <h5 className="ca-prfiles-sub">Mentioned in the changes</h5>
          <div className="ca-prfiles">{mentionedRows.map((r, i) => row(r, namedRows.length + i))}</div>
        </>
      )}
      {filtering && hits.length === 0 && (
        <p className="ca-empty">
          No file’s path or changes hold that.{' '}
          <button type="button" className="ca-linkbtn" onClick={() => type('')}>
            Clear the filter
          </button>
        </p>
      )}
    </section>
  );
});
