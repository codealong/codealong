// @vitest-environment jsdom
// ⌘F in the file preview: the window's find (WindowFind.tsx) kept to the file shown, a PDF's pages
// out of sight among it (usePdfFind.ts).
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, engine, keyOf, settle } from '../../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import * as pdfMod from '../../pdf';
import type { FileAt, FileEntry } from '../../types';
import { WindowFind } from '../WindowFind';
import { FilePreview } from './FilePreview';

const DIR = '/Users/sam/projects/northwind';
const FILES: FileEntry[] = ['notes.md', 'rooms.json', 'tour.html', 'hero.png', 'brief.pdf'].map((name) => ({ path: `${DIR}/${name}`, shown: `${DIR}/${name}`, name, kind: 'file', size: 2100, changed: 5 }));
const TEXTS: Record<string, string> = {
  'notes.md': '# Lamps\n\nA **la**mp by the door.\n\n- One lamp\n- No light\n',
  'rooms.json': '{\n  "lamp": 2,\n  "light": "lamp"\n}\n',
  'tour.html': '<p>The lamp</p>\n',
};
const HERE = { key: null, away: false, roots: [] };

let root: Root;
const settled = async () => {
  for (let i = 0; i < 6; i++) await settle();
};
/** The preview on a file, over a window that says "lamp" too. */
async function open(name: string) {
  const entry = FILES.find((f) => f.name === name)!;
  act(() =>
    root.render(
      <WindowFind>
        <p>A lamp behind it.</p>
        <FilePreview ask={{ at: { cursor: 0, n: 0, path: entry.path }, entry }} from={HERE} device={null} presented={null} onClose={closed} />
      </WindowFind>,
    ),
  );
  await settled();
}
const closed = vi.fn();
const q = <T extends Element = HTMLElement>(sel: string) => document.querySelector<T>(sel);
const field = () => q<HTMLInputElement>('.ca-fileview .ca-findbar input');
const count = () => q('.ca-findbar-count')?.textContent;
const press = async (chord: string) => {
  const e = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...keyOf(chord) });
  act(() => void (document.activeElement ?? document.body).dispatchEvent(e));
  await settled();
};
const click = async (sel: string) => {
  act(() => void q(sel)!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true })));
  await settled();
};
const type = async (words: string) => {
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(field(), words);
    field()!.dispatchEvent(new Event('input', { bubbles: true }));
  });
  await settled();
};
/** What the count comes to say, once what the page does in its own time is done. */
const counts = (says: string) => vi.waitFor(async () => {
  await settle();
  expect(count()).toBe(says);
});
/** The element the match you're on is in. */
const at = () => [...(marks.get('ca-find-in') ?? [])][0]?.startContainer.parentElement;
let marks: Map<string, Set<Range>>;

beforeEach(() => {
  vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
  vi.stubGlobal('IntersectionObserver', undefined);
  // jsdom has no highlights and lays nothing out: everything has a box, all of it in sight.
  marks = new Map();
  vi.stubGlobal('CSS', { highlights: marks });
  vi.stubGlobal('Highlight', class extends Set<Range> { constructor(r: Range) { super([r]); } });
  const box = new DOMRect(10, 10, 100, 20);
  const boxes = [box] as unknown as DOMRectList;
  vi.spyOn(Element.prototype, 'getClientRects').mockReturnValue(boxes);
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockReturnValue(box);
  Range.prototype.getBoundingClientRect = () => box;
  Range.prototype.getClientRects = () => boxes;
  document.elementFromPoint = () => null;
  Element.prototype.scrollIntoView = vi.fn();
  const look = (a: Record<string, unknown>) => (a.files as FileAt[]).map((f) => FILES.find((e) => e.path === f.path) ?? null);
  engine.answer('file_look', look);
  engine.answer('path_kinds', (a: Record<string, unknown>) => (a.paths as string[]).map(() => 'file'));
  engine.answer('file_text', (a: Record<string, unknown>) => ({ kind: 'text', text: TEXTS[(a.path as string).split('/').pop()!], clipped: false }));
  engine.answer('file_page', () => 'tok');
  engine.answer('file_pdf', () => new Uint8Array([0x25, 0x50, 0x44, 0x46]).buffer);
  engine.answer('your_editor', () => null);
  closed.mockClear();
  root = createRoot(document.body.appendChild(document.createElement('div')));
});
afterEach(() => {
  act(() => root.unmount());
  document.body.replaceChildren();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe('⌘F in the file preview', () => {
  it('finds in the document shown and nowhere else, ⏎ and ⌘G going on through it', async () => {
    await open('notes.md');
    await press('Cmd+F');
    expect(document.activeElement).toBe(field());
    expect(document.querySelectorAll('.ca-findbar')).toHaveLength(1);
    await type('lamp');
    // The heading, one half in bold, and the list's: not the window's behind it.
    await counts('1 of 3');
    await press('Enter');
    expect([count(), at()?.tagName]).toEqual(['2 of 3', 'STRONG']);
    await press('Cmd+G');
    await press('Enter');
    expect(count()).toBe('1 of 3');
    await press('Shift+Cmd+G');
    expect([count(), at()?.textContent]).toEqual(['3 of 3', 'One lamp']);
  });

  it('closes on Escape before the preview does, wherever the keyboard is', async () => {
    await open('notes.md');
    await press('Cmd+F');
    await type('lamp');
    await press('Esc');
    expect([field(), marks.size]).toEqual([null, 0]);
    expect(document.activeElement).toBe(q('.ca-fileview'));
    await press('Cmd+F');
    expect(field()?.value).toBe('lamp');
    act(() => q('.ca-fileview')!.focus());
    await press('Esc');
    expect([field(), closed.mock.calls.length]).toEqual([null, 0]);
    await press('Esc');
    expect(closed).toHaveBeenCalledTimes(1);
  });

  it('goes on in a document’s source, and opens from the foot', async () => {
    await open('notes.md');
    await click('.ca-fileview-foot [aria-label="Find in the file"]');
    expect(document.activeElement).toBe(field());
    await type('**');
    await counts('No matches');
    await click('.ca-fileview-foot [role="radio"]:last-child');
    await counts('1 of 2');
    expect(at()?.closest('[data-line]')?.getAttribute('data-line')).toBe('3');
  });

  it('marks the words where they’ve gone once a picture comes in above them', async () => {
    await open('notes.md');
    await press('Cmd+F');
    await type('lamp');
    await counts('1 of 3');
    const top = () => q('.ca-findmarks > span')?.style.top;
    expect(top()).toBe('0px');
    const lower = new DOMRect(10, 50, 100, 20);
    Range.prototype.getBoundingClientRect = () => lower;
    Range.prototype.getClientRects = () => [lower] as unknown as DOMRectList;
    // A picture's load changes nothing in the page, and doesn't bubble.
    act(() => void q('.ca-fileview-doc')!.dispatchEvent(new Event('load')));
    await vi.waitFor(() => expect(top()).toBe('40px'));
  });

  it('leaves the lines’ numbers out of it', async () => {
    await open('rooms.json');
    await press('Cmd+F');
    await type('2');
    await counts('1 of 1');
    expect(at()?.closest('[data-line]')?.getAttribute('data-line')).toBe('2');
  });

  it('finds in a page’s source, not in its frame, and not in a picture', async () => {
    await open('tour.html');
    await press('Cmd+F');
    expect(q('.ca-findbar')).toBeNull();
    await click('.ca-fileview-foot [role="radio"]:last-child');
    await press('Cmd+F');
    await type('lamp');
    await counts('1 of 1');
    await click('.ca-fileview-foot [role="radio"]:first-child');
    expect(q('.ca-findbar')).toBeNull();
    act(() => root.unmount());
    root = createRoot(document.body.appendChild(document.createElement('div')));
    await open('hero.png');
    await press('Cmd+F');
    expect(q('.ca-findbar')).toBeNull();
  });
});

describe('⌘F in a PDF', () => {
  /** A PDF of these pages, each of some lines, the text of the first few laid out as it opens. */
  function pdf(pages: string[][], tall = (_page: number) => 750) {
    const laid: number[] = [];
    const items = (n: number) => pages[n - 1].map((str) => ({ str, hasEOL: true }));
    class TextLayer {
      constructor(private opts: { textContentSource: number; container: HTMLElement }) {}
      async render() {
        laid.push(this.opts.textContentSource);
        for (const { str } of items(this.opts.textContentSource)) {
          const span = document.createElement('span');
          span.textContent = str;
          this.opts.container.append(span, document.createElement('br'));
        }
      }
      cancel() {}
    }
    const getPage = async (n: number) => ({
      getViewport: ({ scale }: { scale: number }) => ({ width: 600 * scale, height: tall(n) * scale, scale, rotation: 0, convertToViewportPoint: () => [0, 0] }),
      render: () => ({ promise: Promise.resolve(), cancel: () => {} }),
      streamTextContent: () => n,
      getTextContent: async () => ({ items: items(n) }),
      getAnnotations: async () => [],
    });
    vi.spyOn(pdfMod, 'openPdfDocument').mockResolvedValue({ doc: { numPages: pages.length, getPage }, TextLayer, destroy: () => {} } as unknown as pdfMod.OpenedPdf);
    return laid;
  }
  const page = () => at()?.closest('[data-page]')?.getAttribute('data-page');

  it('finds on every page, laying out the text of those that say it and no others', async () => {
    const pages = Array.from({ length: 40 }, (_, i) => [`Page ${i + 1}`, 'Nothing of note.']);
    pages[1] = ['A lamp', 'post by the door'];
    pages[19] = ['Two lamps', 'and a lamp post'];
    pages[38] = ['The last lamp'];
    const laid = pdf(pages);
    await open('brief.pdf');
    expect(laid).toEqual([1, 2, 3, 4, 5]);
    await press('Cmd+F');
    await type('lamp');
    await counts('1 of 4');
    expect([page(), laid]).toEqual(['2', [1, 2, 3, 4, 5, 20, 39]]);
    await press('Shift+Enter');
    expect([count(), page()]).toEqual(['4 of 4', '39']);
    // From one line of a page into the next, as the words read, but not from word into word.
    await type('lamp post');
    await counts('1 of 2');
    await type('lamppost');
    await counts('No matches');
  });

  it('never says there are none, nor counts short, as the last of them are laid out', async () => {
    const pages = Array.from({ length: 30 }, (_, i) => (i < 20 ? ['Nothing.'] : ['A lamp here.']));
    pdf(pages);
    await open('brief.pdf');
    await press('Cmd+F');
    const said: string[] = [];
    new MutationObserver(() => count() && said.at(-1) !== count() && said.push(count()!)).observe(q('.ca-fileview')!, { childList: true, characterData: true, subtree: true });
    await type('lamp');
    await counts('1 of 10');
    await type('here');
    await counts('1 of 10');
    // Until they're all in, it's looking, or says how many so far.
    expect(said.filter((c) => c !== 'Looking…' && !c.endsWith(' so far') && c !== '1 of 10')).toEqual([]);
  });

  it('leaves the view where it is as a page found above it turns out another size', async () => {
    pdf(Array.from({ length: 30 }, (_, i) => (i === 9 ? ['A lamp here.'] : ['Nothing.'])), (n) => (n === 10 ? 1500 : 750));
    await open('brief.pdf');
    const stage = q('.ca-fileview-stage')!;
    const tenth = q('[data-page="10"]')!;
    const was = parseFloat(tenth.style.height);
    Object.defineProperty(tenth, 'offsetTop', { value: 9000 });
    stage.scrollTop = 20_000;
    await press('Cmd+F');
    await type('lamp');
    await counts('1 of 1');
    const grew = parseFloat(tenth.style.height) - was;
    expect(grew).toBeGreaterThan(was - 5);
    expect(Math.abs(stage.scrollTop - 20_000 - grew)).toBeLessThan(2);
  });

  it('goes to the first match once its page is read, and lays out many a few at a time', async () => {
    const pages = Array.from({ length: 30 }, (_, i) => (i < 6 ? ['Nothing.'] : ['A lamp here.']));
    const laid = pdf(pages);
    await open('brief.pdf');
    await press('Cmd+F');
    await type('lamp');
    await counts('1 of 24');
    expect(page()).toBe('7');
    expect(laid).toHaveLength(5 + 24);
  });
});
