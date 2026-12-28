// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import * as pdfMod from '../../pdf';
import type { FileAt, FileEntry } from '../../types';
import { FilesChip, SessionFilesHost } from './SessionFiles';

const file = (path: string, more: Partial<FileEntry> = {}): FileEntry => ({
  path,
  shown: path,
  name: path.slice(path.lastIndexOf('/') + 1),
  kind: 'file',
  size: 117_000,
  changed: 5,
  ...more,
});

const DIR = '/Users/sam/projects/northwind';
const BRIEF = file(`${DIR}/brief.pdf`);
const LOCKED = file('/Users/sam/Documents/policy.pdf', { protected: true, shown: '~/Documents/policy.pdf' });
const HUGE = file(`${DIR}/blueprints.pdf`, { size: pdfMod.PDF_MAX_BYTES + 1 });
const KEY = '@9f8e7d6c5b:claude:claude:northwind-1';
const MINI = { name: 'Kestrel mini', short: 'a1b2c3d4e5', color: 'teal' as const, online: true, lastSeen: null };

let root: Root;
let el: HTMLElement;
const scrollIntoView = vi.fn();

/** Builds a lightweight fake `OpenedPdf` so jsdom tests exercise PdfView's pages, text layer,
 *  links, zoom, pagination, and cleanup without needing a native 2D canvas. */
function fakeOpenedPdf(pages: { width: number; height: number; text: string; annotations?: unknown[] }[]) {
  const destroy = vi.fn();
  class FakeTextLayer {
    container: HTMLElement;
    source: string;
    constructor(opts: { textContentSource: unknown; container: HTMLElement }) {
      this.container = opts.container;
      this.source = String(opts.textContentSource ?? '');
    }
    render() {
      const span = document.createElement('span');
      span.textContent = this.source;
      this.container.appendChild(span);
      return Promise.resolve();
    }
    cancel() {}
  }
  const doc = {
    numPages: pages.length,
    getPage: vi.fn(async (n: number) => {
      const p = pages[n - 1];
      return {
        getViewport: ({ scale }: { scale: number }) => ({
          width: p.width * scale,
          height: p.height * scale,
          scale,
          rotation: 0,
          convertToViewportPoint: (x: number, y: number) => [x * scale, (p.height - y) * scale],
        }),
        render: vi.fn(() => ({ promise: Promise.resolve(), cancel: vi.fn() })),
        streamTextContent: vi.fn(() => p.text),
        getAnnotations: vi.fn(async () => p.annotations ?? []),
      };
    }),
    getDestination: vi.fn(async (name: string) => (name === 'appendix' ? [{ num: 2, gen: 0 }] : null)),
    getPageIndex: vi.fn(async (ref: { num?: number }) => (ref?.num === 2 ? 1 : 0)),
  };
  return {
    opened: { doc, TextLayer: FakeTextLayer, destroy } as unknown as pdfMod.OpenedPdf,
    destroy,
  };
}

const settled = async () => {
  for (let i = 0; i < 6; i++) await settle();
};
const dialog = () => document.querySelector<HTMLElement>('.ca-fileview')!;
const q = (sel: string) => dialog().querySelector<HTMLElement>(sel);
const foot = () => q('.ca-fileview-foot')?.textContent ?? '';
const click = async (target: Element | null | undefined) => {
  act(() => target!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true })));
  await settled();
};

let openSeq = 0;

async function openFiles(files: FileEntry[], device: typeof MINI | null = null) {
  const n = ++openSeq;
  const bundles = [{ cursor: 10, n: 0, at: 1_790_000_000_000, caption: 'Documents', files }];
  const look = (at: FileAt) => files.find((f) => f.path === at.path) ?? null;
  engine.answer('session_files', () => ({ bundles }));
  engine.answer('session_file_stat', (a: Record<string, unknown>) => (a.files as FileAt[]).map(look));
  engine.answer('file_look', (a: Record<string, unknown>) => (a.files as FileAt[]).map(look));
  act(() =>
    root.render(
      <SessionFilesHost sessionKey={device ? `${KEY}-${n}` : `claude:claude:northwind-${n}`} device={device} folder={DIR} worktree={DIR} moved={1}>
        <FilesChip />
      </SessionFilesHost>,
    ),
  );
  await settled();
  await click(el.querySelector('.ca-fileschip'));
}

beforeEach(() => {
  vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
  vi.stubGlobal('IntersectionObserver', undefined);
  Element.prototype.scrollIntoView = scrollIntoView;
  scrollIntoView.mockClear();
  el = document.body.appendChild(document.createElement('div'));
  root = createRoot(el);
  engine.answer('your_editor', () => ({ id: 'zed', name: 'Zed' }));
  engine.answer('open_file', () => null);
  engine.answer('open_url', () => null);
  engine.answer('save_copies', () => '~/Downloads');
  engine.answer('session_file_pull', (a: Record<string, unknown>) => ({
    got: 117_000,
    size: 117_000,
    path: `/fetched/${(a.at as FileAt).path.split('/').pop()}`,
  }));
  engine.answer('file_pdf', () => new Uint8Array([0x25, 0x50, 0x44, 0x46]).buffer);
});

afterEach(() => {
  act(() => root.unmount());
  el.remove();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe('PDF preview', () => {
  it('renders pages with text, safe links, pagination, and zoom controls, and cleans up on close', async () => {
    const fake = fakeOpenedPdf([
      {
        width: 612,
        height: 792,
        text: 'Interior Lighting Schedule',
        annotations: [
          { subtype: 'Link', id: 'ext', url: 'https://www.codealong.com', rect: [56, 314, 300, 332] },
          { subtype: 'Link', id: 'bad', url: 'javascript:alert(1)', rect: [56, 290, 200, 308] },
          { subtype: 'Link', id: 'mail', url: 'mailto:team@example.com', rect: [56, 266, 200, 284] },
          { subtype: 'Link', id: 'int', dest: 'appendix', rect: [56, 338, 260, 356] },
        ],
      },
      { width: 612, height: 792, text: 'Appendix A: Material Notes' },
    ]);
    vi.spyOn(pdfMod, 'openPdfDocument').mockResolvedValue(fake.opened);

    await openFiles([BRIEF]);
    expect(engine.sent('file_pdf')).toEqual([{ path: BRIEF.path, asked: false }]);
    expect(dialog().querySelectorAll('.ca-pdf-page')).toHaveLength(2);
    expect(dialog().querySelector('.ca-pdf-text')?.textContent).toContain('Interior Lighting Schedule');
    expect(foot()).toContain('2 pages · PDF · 117 KB');
    expect(q('.ca-fileview-nth')?.textContent).toBe('1 / 2');

    // Only safe web links and internal page jumps render; javascript: links are dropped.
    const links = [...dialog().querySelectorAll<HTMLAnchorElement>('.ca-pdf-link')];
    expect(links).toHaveLength(2);
    await click(links[0]);
    expect(engine.sent('open_url')).toEqual([{ url: 'https://www.codealong.com/' }]);

    // Internal destination jumps to page 2.
    await click(links[1]);
    expect(q('.ca-fileview-nth')?.textContent).toBe('2 / 2');
    expect(scrollIntoView).toHaveBeenCalled();

    // Previous/Next page buttons step cleanly.
    await click(q('button[aria-label="Previous page"]'));
    expect(q('.ca-fileview-nth')?.textContent).toBe('1 / 2');
    await click(q('button[aria-label="Next page"]'));
    expect(q('.ca-fileview-nth')?.textContent).toBe('2 / 2');

    // Zoom toggles between Fit and 100%, and + / - step through stops.
    const pct = q('.ca-fileview-zoompct')!;
    expect(pct.textContent).toBe('Fit');
    await click(pct);
    expect(pct.textContent).toBe('100%');
    await click(q('button[aria-label="Zoom in"]'));
    expect(pct.textContent).toBe('125%');
    await click(q('button[aria-label="Zoom out"]'));
    expect(pct.textContent).toBe('100%');
    await click(pct);
    expect(pct.textContent).toBe('Fit');

    await click(q('button[aria-label="Close"]'));
    expect(fake.destroy).toHaveBeenCalledTimes(1);
  });

  it('zooms with ⌘-scroll about the pointer, drawing the pages again only once it stops', async () => {
    const drawImage = vi.fn();
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({ drawImage } as unknown as null);
    const fake = fakeOpenedPdf([
      { width: 600, height: 750, text: 'Page one', annotations: [{ subtype: 'Link', id: 'ext', url: 'https://www.codealong.com', rect: [60, 300, 300, 330] }] },
      { width: 600, height: 750, text: 'Page two' },
    ]);
    vi.spyOn(pdfMod, 'openPdfDocument').mockResolvedValue(fake.opened);
    await openFiles([BRIEF]);
    await click(q('.ca-fileview-zoompct'));
    expect(q('.ca-fileview-zoompct')?.textContent).toBe('100%');

    // A stage at 100, 50 with the two pages down it, 20 around them and 16 between.
    const stage = q('.ca-fileview-stage.is-pdf')!;
    const pages = [...dialog().querySelectorAll<HTMLElement>('.ca-pdf-page')];
    const size = (el: HTMLElement) => ({ w: parseFloat(el.style.width), h: parseFloat(el.style.height) });
    const box = (left: number, top: number, width: number, height: number) => ({ left, top, width, height, right: left + width, bottom: top + height, x: left, y: top, toJSON: () => ({}) });
    stage.getBoundingClientRect = () => box(100, 50, 840, 700);
    pages.forEach((p, i) => {
      p.getBoundingClientRect = () => box(120 - stage.scrollLeft, 70 - stage.scrollTop + i * (size(pages[0]).h + 16), size(p).w, size(p).h);
    });
    const [first, second] = pages;
    const canvas = second.querySelector('canvas')!;
    const wheel = (deltaY: number, metaKey = true) => {
      const e = new WheelEvent('wheel', { deltaY, metaKey, clientX: 520, clientY: 400, bubbles: true, cancelable: true });
      act(() => void second.dispatchEvent(e));
      return e.defaultPrevented;
    };
    const pct = () => q('.ca-fileview-zoompct')?.textContent;
    const link = () => parseFloat(q('.ca-pdf-link')!.style.width);

    expect([wheel(-120, false), pct()]).toEqual([false, '100%']);
    stage.scrollTop = 1200;
    const was = { along: (520 - second.getBoundingClientRect().left) / size(second).w, down: (400 - second.getBoundingClientRect().top) / size(second).h };
    const drawnAt = canvas.width;
    expect(link()).toBeCloseTo(320);
    vi.useFakeTimers();
    try {
      expect(wheel(-Math.log(2) / 0.0025)).toBe(true);
      expect([pct(), size(second).w]).toEqual(['200%', 1600]);
      // What was under the pointer is still there, on the second page.
      expect((520 - second.getBoundingClientRect().left) / 1600).toBeCloseTo(was.along);
      expect((400 - second.getBoundingClientRect().top) / 2000).toBeCloseTo(was.down);
      // Its links are where they were on it, and it's as it was drawn, only bigger.
      expect(link()).toBeCloseTo(640);
      expect([canvas.width, drawImage.mock.calls.length]).toEqual([drawnAt, 0]);
      act(() => void vi.advanceTimersByTime(1000));
    } finally {
      vi.useRealTimers();
    }
    await settled();
    expect([canvas.width, drawImage.mock.calls.length]).toEqual([drawnAt * 2, 2]);

    wheel(-10_000);
    expect(pct()).toBe('300%');
    wheel(10_000);
    expect(pct()).toBe('50%');
    expect(size(first).w).toBe(400);
  });

  it('brings a remote PDF and skips auto-pulling one larger than the preview limit', async () => {
    const fake = fakeOpenedPdf([{ width: 612, height: 792, text: 'Remote brief' }]);
    vi.spyOn(pdfMod, 'openPdfDocument').mockResolvedValue(fake.opened);

    await openFiles([BRIEF], MINI);
    expect(engine.sent('session_file_pull')).toHaveLength(1);
    expect(engine.sent('file_pdf')).toEqual([{ path: '/fetched/brief.pdf', asked: true }]);
    expect(foot()).toContain('1 page · PDF · 117 KB');
    expect(q('.ca-fileview-nth')).toBeNull();
    await click(q('button[aria-label="Close"]'));

    // An oversize remote PDF never pulls until the user explicitly opens or saves a copy.
    const pullsBefore = engine.sent('session_file_pull').length;
    await openFiles([HUGE], MINI);
    expect(engine.sent('session_file_pull')).toHaveLength(pullsBefore);
    expect(q('.ca-fileview-note')?.textContent).toContain('too large to preview here');
    await click([...dialog().querySelectorAll('.ca-fileview-acts button')][1]);
    expect(engine.sent('save_copies')).toEqual([{ files: ['/fetched/blueprints.pdf'] }]);
  });

  it('waits for consent on a protected PDF before reading it', async () => {
    const fake = fakeOpenedPdf([{ width: 612, height: 792, text: 'Protected policy' }]);
    vi.spyOn(pdfMod, 'openPdfDocument').mockResolvedValue(fake.opened);

    await openFiles([LOCKED]);
    expect(engine.sent('file_pdf')).toEqual([]);
    expect(q('.ca-fileview-note')?.textContent).toContain('It’s in Documents.');
    await click(q('.ca-fileview-acts button'));
    expect(engine.sent('file_pdf')).toEqual([{ path: LOCKED.path, asked: true }]);
    expect(dialog().querySelectorAll('.ca-pdf-page')).toHaveLength(1);
  });

  it('explains password-protected and corrupt PDFs with fallback actions', async () => {
    const err = Object.assign(new Error('No password given'), { name: 'PasswordException' });
    const spy = vi.spyOn(pdfMod, 'openPdfDocument').mockRejectedValueOnce(err);
    await openFiles([BRIEF]);
    expect(q('.ca-fileview-note')?.textContent).toContain('Password-protected PDF');
    expect(q('.ca-fileview-note')?.textContent).toContain('Open it in an app that can unlock it.');
    await click(q('.ca-fileview-acts button'));
    expect(engine.sent('open_file')).toEqual([{ path: BRIEF.path }]);
    await click(q('button[aria-label="Close"]'));

    spy.mockRejectedValueOnce(Object.assign(new Error('Invalid PDF structure'), { name: 'InvalidPDFException' }));
    await openFiles([BRIEF]);
    expect(q('.ca-fileview-note')?.textContent).toContain('This file doesn’t read as a PDF.');
  });

  it('keeps the last page current when scrolling to the end of short landscape pages', async () => {
    const fake = fakeOpenedPdf([
      { width: 720, height: 405, text: 'Slide 1' },
      { width: 720, height: 405, text: 'Slide 2' },
    ]);
    vi.spyOn(pdfMod, 'openPdfDocument').mockResolvedValue(fake.opened);

    await openFiles([BRIEF]);
    const stage = q('.ca-fileview-stage.is-pdf')!;
    const [p1, p2] = [...dialog().querySelectorAll<HTMLElement>('.ca-pdf-page')];
    const rect = (top: number, height: number) => ({ top, bottom: top + height, left: 0, right: 720, width: 720, height, x: 0, y: top, toJSON: () => ({}) }) as DOMRect;
    let scrollTop = 0;
    Object.defineProperty(stage, 'clientHeight', { value: 724, configurable: true });
    Object.defineProperty(stage, 'scrollHeight', { value: 866, configurable: true });
    Object.defineProperty(stage, 'scrollTop', { get: () => scrollTop, set: (v: number) => { scrollTop = v; }, configurable: true });
    stage.getBoundingClientRect = () => rect(0, 724);
    p1.getBoundingClientRect = () => rect(20 - scrollTop, 405);
    p2.getBoundingClientRect = () => rect(441 - scrollTop, 405);

    // Clicking Next scrolls to the bottom of the stage, where slide 2's top (299px) still sits
    // below the 30% probe (~217px). The scroll handler must keep page 2 selected.
    scrollIntoView.mockImplementation(() => {
      scrollTop = 142;
      stage.dispatchEvent(new Event('scroll'));
    });
    const nextBtn = () => q('button[aria-label="Next page"]') as HTMLButtonElement;
    await click(nextBtn());
    expect(q('.ca-fileview-nth')?.textContent).toBe('2 / 2');
    expect(nextBtn().disabled).toBe(true);

    // Scrolling back to the top returns to page 1.
    act(() => {
      scrollTop = 0;
      stage.dispatchEvent(new Event('scroll'));
    });
    await settled();
    expect(q('.ca-fileview-nth')?.textContent).toBe('1 / 2');
    expect(nextBtn().disabled).toBe(false);
  });
});
