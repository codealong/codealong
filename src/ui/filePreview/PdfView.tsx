// A PDF in the file preview: pages rendered onto crisp high-DPI canvases with a selectable text
// layer and safe link overlays, lazily drawn only near what's in view so large documents stay
// fast and light. Controls along the foot match ImageView's page counter and CanvasView's zoom
// (usePdfZoom.ts). ⌘F finds words in all its pages (usePdfFind.ts).

import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from 'react';
import { filePdf, openUrl } from '../../api';
import { count } from '../../format';
import { useLatest } from '../../latest';
import {
  isPdfCancelled,
  openPdfDocument,
  pdfErrorKind,
  PDF_MAX_BYTES,
  renderPixelRatio,
  safePdfUrl,
  stepZoom,
  visiblePage,
  ZOOM_STEPS,
  type OpenedPdf,
  type PageViewport,
} from '../../pdf';
import { keysIn } from '../../platform';
import { errorText } from '../../report';
import type { FileEntry } from '../../types';
import { Button } from '../primitives';
import { WindowFind } from '../WindowFind';
import type { FileActs } from './FilePreview';
import { factsOf, FindButton, Foot, Note, type StageProps } from './FileStage';
import { usePdfFind } from './usePdfFind';
import { pageBox, pageRects, usePdfZoom } from './usePdfZoom';

type PdfStageProps = StageProps & { path: string | null };

interface PageSize {
  width: number;
  height: number;
}

/** A link's place on its page, in the page's own points, whatever size that's drawn at. */
interface PdfLink {
  id: string;
  left: number;
  top: number;
  width: number;
  height: number;
  url: string | null;
  dest: unknown;
}

type LoadedPdf =
  | { kind: 'ready'; opened: OpenedPdf; defaultSize: PageSize }
  | { kind: 'error'; error: 'password' | 'invalid' | 'other'; why: string };

/** Pages beyond this count release offscreen canvases so long PDFs stay light on memory. */
const KEEP_ALL_PAGES = 16;

/** How many leading pages render immediately when IntersectionObserver isn't available (static
 *  screenshots and jsdom tests). */
const STATIC_PAGES = 5;

/** Loads a PDF from disk and reads its first page's natural size; null while loading. */
function usePdf(path: string | null, asked: boolean): LoadedPdf | null {
  const [state, setState] = useState<{ path: string; asked: boolean; result: LoadedPdf } | null>(null);
  useEffect(() => {
    if (!path) return;
    const stop = new AbortController();
    let opened: OpenedPdf | null = null;
    filePdf(path, asked)
      .then((bytes) => (stop.signal.aborted ? null : openPdfDocument(bytes, stop.signal)))
      .then(async (pdf) => {
        if (!pdf) return;
        opened = pdf;
        if (pdf.doc.numPages < 1) throw Object.assign(new Error('PDF has no pages.'), { name: 'InvalidPDFException' });
        const first = await pdf.doc.getPage(1);
        const vp = first.getViewport({ scale: 1 });
        if (stop.signal.aborted) {
          pdf.destroy();
          return;
        }
        setState({ path, asked, result: { kind: 'ready', opened: pdf, defaultSize: { width: vp.width, height: vp.height } } });
      })
      .catch((err: unknown) => {
        opened?.destroy();
        opened = null;
        if (stop.signal.aborted) return;
        setState({ path, asked, result: { kind: 'error', error: pdfErrorKind(err), why: errorText(err) } });
      });
    return () => {
      stop.abort();
      opened?.destroy();
    };
  }, [path, asked]);
  return path && state?.path === path && state.asked === asked ? state.result : null;
}

/** Tracks `el`'s inner width so Fit zoom responds to window resizes and toggling the sidebar. */
function useStageWidth(el: RefObject<HTMLDivElement | null>, active: boolean): number {
  const [width, setWidth] = useState(0);
  useEffect(() => {
    if (!active || !el.current) return;
    const node = el.current;
    const measure = () => {
      if (node.clientWidth > 0) setWidth(node.clientWidth);
    };
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const watch = new ResizeObserver(measure);
    watch.observe(node);
    return () => watch.disconnect();
  }, [el, active]);
  return width;
}

/** A note with the standard Open / Reveal (or Open locally / Save copy) actions for PDFs that
 *  cannot be previewed (oversize, encrypted, corrupt, or unreadable). */
function PdfNote({ icon, title, name, entry, away, acts, children }: { icon: string; title: string; name: string; entry: FileEntry | null; away: boolean; acts: FileActs; children: ReactNode }) {
  return (
    <Note
      icon={icon}
      title={title}
      foot={factsOf(name, entry)}
      acts={
        <>
          <Button size="sm" icon="external" onClick={acts.open}>
            {away ? 'Open locally' : 'Open'}
          </Button>
          {away ? (
            <Button size="sm" icon="download" onClick={acts.save}>
              Save copy…
            </Button>
          ) : (
            <Button size="sm" icon="folder" onClick={acts.reveal}>
              Reveal in Finder
            </Button>
          )}
        </>
      }
    >
      {children}
    </Note>
  );
}

/** Resolves a PDF internal link destination (named string or explicit array) to a 1-based page
 *  number, or null when it doesn't point to a page in this document. */
async function resolveDestPage(doc: OpenedPdf['doc'], dest: unknown): Promise<number | null> {
  try {
    const resolved = typeof dest === 'string' ? await doc.getDestination(dest) : Array.isArray(dest) ? dest : null;
    const ref = Array.isArray(resolved) ? resolved[0] : null;
    if (typeof ref === 'number' && Number.isInteger(ref) && ref >= 0 && ref < doc.numPages) return ref + 1;
    if (ref && typeof ref === 'object') {
      const index = await doc.getPageIndex(ref as Parameters<typeof doc.getPageIndex>[0]);
      return index >= 0 && index < doc.numPages ? index + 1 : null;
    }
  } catch {
    // Malformed destinations in untrusted PDFs simply stay inert.
  }
  return null;
}

/** Extracts safe external links and internal page jumps from a page's annotations. */
function linksOf(annotations: unknown[], viewport: Pick<PageViewport, 'convertToViewportPoint'>): PdfLink[] {
  const out: PdfLink[] = [];
  for (let i = 0; i < annotations.length; i++) {
    const a = annotations[i] as { subtype?: string; url?: unknown; dest?: unknown; rect?: unknown; id?: string } | null;
    if (!a || a.subtype !== 'Link' || !Array.isArray(a.rect) || a.rect.length !== 4) continue;
    const url = safePdfUrl(a.url);
    const dest = url ? null : (a.dest ?? null);
    if (!url && !dest) continue;
    const rect = a.rect as number[];
    const [x1, y1] = viewport.convertToViewportPoint(rect[0], rect[1]) as [number, number];
    const [x2, y2] = viewport.convertToViewportPoint(rect[2], rect[3]) as [number, number];
    const left = Math.min(x1, x2);
    const top = Math.min(y1, y2);
    const width = Math.abs(x2 - x1);
    const height = Math.abs(y2 - y1);
    if (width < 1 || height < 1) continue;
    out.push({ id: a.id || `${i}`, left, top, width, height, url, dest });
  }
  return out;
}

/** Whether a page slot is near the stage viewport. Keeps rendered pages hot on short PDFs. */
function usePageNear(box: RefObject<HTMLDivElement | null>, stage: RefObject<HTMLDivElement | null>, pageNumber: number, keepOnceNear: boolean): boolean {
  const staticMode = typeof IntersectionObserver === 'undefined';
  const [near, setNear] = useState(staticMode ? pageNumber <= STATIC_PAGES : pageNumber === 1);
  useEffect(() => {
    if (staticMode || !box.current) return;
    const watch = new IntersectionObserver(
      (entries) => {
        const hit = entries.some((e) => e.isIntersecting);
        setNear((was) => (hit ? true : keepOnceNear ? was : false));
      },
      { root: stage.current, rootMargin: '600px 0px' },
    );
    watch.observe(box.current);
    return () => watch.disconnect();
  }, [box, stage, keepOnceNear, staticMode]);
  return near;
}

/** Gives a canvas's memory back at once, rather than when it's next collected. */
function release(canvas: HTMLCanvasElement) {
  canvas.width = 0;
  canvas.height = 0;
}

function copyOnto(target: HTMLCanvasElement, from: HTMLCanvasElement) {
  target.width = from.width;
  target.height = from.height;
  target.getContext('2d')?.drawImage(from, 0, 0);
}

interface PdfPageProps {
  opened: OpenedPdf;
  pageNumber: number;
  defaultSize: PageSize;
  /** What the page is laid out at, in CSS pixels a point, and what it's drawn at: the same but while
   *  it's being zoomed, when what's drawn is stretched to fit. */
  cssScale: number;
  drawScale: number;
  keepOnceNear: boolean;
  /** The find found words on it: its text is laid out wherever it is. */
  found: boolean;
  stage: RefObject<HTMLDivElement | null>;
  onDest: (dest: unknown) => void;
  onText: (page: number, laid: boolean) => void;
}

/** One page. Kept as it is while only others change: a long PDF has hundreds. */
const PdfPage = memo(function PdfPage({ opened, pageNumber, defaultSize, cssScale, drawScale, keepOnceNear, found, stage, onDest, onText }: PdfPageProps) {
  const box = useRef<HTMLDivElement>(null);
  const drawn = useRef(false);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const textRef = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState<PageSize>(defaultSize);
  const [links, setLinks] = useState<PdfLink[]>([]);
  const near = usePageNear(box, stage, pageNumber, keepOnceNear);
  const sized = useCallback((natural: PageSize) => {
    setSize((was) => (Math.abs(was.width - natural.width) < 0.5 && Math.abs(was.height - natural.height) < 0.5 ? was : { width: natural.width, height: natural.height }));
  }, []);

  // Pages are taken for the first one's size until they're read. One above the view that turns out
  // another leaves what's in view where it is.
  const tall = useRef(size.height);
  useLayoutEffect(() => {
    const was = tall.current * cssScale;
    const grew = size.height * cssScale - was;
    tall.current = size.height;
    const el = stage.current;
    if (grew && el && box.current && box.current.offsetTop + was <= el.scrollTop) el.scrollTop += grew;
    // eslint-disable-next-line react-hooks/exhaustive-deps -- a zoom places the view itself (useStageZoom.ts)
  }, [size.height]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!near) {
      if (canvas) release(canvas);
      drawn.current = false;
      setLinks([]);
      return;
    }
    let cancelled = false;
    let renderTask: { cancel: () => void; promise: Promise<unknown> } | null = null;

    opened.doc
      .getPage(pageNumber)
      .then(async (page) => {
        if (cancelled || !canvasRef.current) return;
        const natural = page.getViewport({ scale: 1 });
        sized(natural);

        const viewport = page.getViewport({ scale: drawScale });
        const dpr = renderPixelRatio(viewport.width, viewport.height, typeof window !== 'undefined' ? window.devicePixelRatio || 1 : 1);
        const target = canvasRef.current;
        // Sizing a canvas blanks it, so a page that's drawn already keeps what it has, stretched,
        // until it's drawn at its new size out of sight.
        const onto = drawn.current ? document.createElement('canvas') : target;
        onto.width = Math.max(1, Math.floor(viewport.width * dpr));
        onto.height = Math.max(1, Math.floor(viewport.height * dpr));

        const annotationsTask = page.getAnnotations({ intent: 'display' }).catch(() => []);
        renderTask = page.render({
          canvas: onto,
          viewport,
          transform: dpr === 1 ? undefined : [dpr, 0, 0, dpr, 0, 0],
        });
        try {
          await renderTask.promise;
          if (cancelled) return;
          if (onto !== target) copyOnto(target, onto);
          drawn.current = true;
        } finally {
          if (onto !== target) release(onto);
        }

        const annotations = await annotationsTask;
        if (!cancelled) setLinks(linksOf(annotations, natural));
      })
      .catch((err: unknown) => {
        // Cancellations happen normally on zoom, fast scroll, or unmount; other per-page failures
        // leave the page slot visible without crashing the rest of the document.
        if (!cancelled && !isPdfCancelled(err)) setLinks([]);
      });

    return () => {
      cancelled = true;
      renderTask?.cancel();
    };
  }, [opened, pageNumber, drawScale, near, sized]);

  // Its text, laid out once whatever the zoom: PDF.js places it in percents of the page, at a size
  // that follows `--total-scale-factor`. What's selected and the match a find is on last as it zooms.
  const texts = near || found;
  const scaleNow = useLatest(drawScale);
  useEffect(() => {
    const container = textRef.current;
    if (!texts || !container) return;
    let cancelled = false;
    let layer: { cancel: () => void; render: () => Promise<unknown> } | null = null;
    opened.doc
      .getPage(pageNumber)
      .then(async (page) => {
        if (cancelled) return;
        sized(page.getViewport({ scale: 1 }));
        layer = new opened.TextLayer({ textContentSource: page.streamTextContent(), container, viewport: page.getViewport({ scale: scaleNow.current }) });
        await layer.render();
      })
      // One whose text can't be read has none to select or find; the page still shows.
      .catch(() => {})
      .then(() => !cancelled && onText(pageNumber, true));
    return () => {
      cancelled = true;
      layer?.cancel();
      container.replaceChildren();
      onText(pageNumber, false);
    };
  }, [opened, pageNumber, texts, sized, scaleNow, onText]);

  const cssWidth = Math.max(1, Math.floor(size.width * cssScale));
  const cssHeight = Math.max(1, Math.floor(size.height * cssScale));
  return (
    <div
      ref={box}
      className="ca-pdf-page"
      data-page={pageNumber}
      style={
        {
          width: cssWidth,
          height: cssHeight,
          '--total-scale-factor': cssScale,
          '--scale-round-x': '1px',
          '--scale-round-y': '1px',
        } as CSSProperties
      }
    >
      <canvas ref={canvasRef} className="ca-pdf-canvas" />
      <div ref={textRef} className="ca-pdf-text" />
      {links.length > 0 && (
        <div className="ca-pdf-links">
          {links.map((link) => (
            <a
              key={link.id}
              className="ca-pdf-link"
              href={link.url ?? '#'}
              title={link.url ?? undefined}
              aria-label={link.url ? undefined : 'Jump to section'}
              style={{ left: link.left * cssScale, top: link.top * cssScale, width: link.width * cssScale, height: link.height * cssScale }}
              onClick={(e) => {
                e.preventDefault();
                if (link.url) void openUrl(link.url);
                else if (link.dest) onDest(link.dest);
              }}
            />
          ))}
        </div>
      )}
    </div>
  );
});

/** Shows the loaded PDF: scrollable stack of pages, page counter, and zoom controls. */
function LoadedPdfView({ name, file, opened, defaultSize, stage }: { name: string; file: StageProps['file']; opened: OpenedPdf; defaultSize: PageSize; stage: RefObject<HTMLDivElement | null> }) {
  const [page, setPage] = useState(1);
  const stageWidth = useStageWidth(stage, true);
  const pageCount = opened.doc.numPages;
  const pages = useMemo(() => Array.from({ length: pageCount }, (_, i) => i + 1), [pageCount]);
  const { zoom, setZoom, times, scale, drawScale } = usePdfZoom(stage, defaultSize.width, stageWidth);
  const find = usePdfFind(opened.doc, stage, page);

  const syncPage = useCallback(() => {
    const el = stage.current;
    if (!el || pageCount <= 1) return;
    const box = el.getBoundingClientRect();
    const targetY = box.top + box.height * 0.3;
    const atEnd = el.scrollTop > 0 && el.scrollTop + el.clientHeight >= el.scrollHeight - 2;
    setPage(visiblePage(pageRects(el), targetY, atEnd));
  }, [pageCount, stage]);

  const goTo = useCallback(
    (next: number) => {
      const clamped = Math.max(1, Math.min(pageCount, next));
      setPage(clamped);
      pageBox(stage.current, clamped)?.scrollIntoView?.({ block: 'start' });
    },
    [pageCount, stage],
  );

  const onDest = useCallback(
    (dest: unknown) => {
      void resolveDestPage(opened.doc, dest).then((target) => {
        if (target !== null) goTo(target);
      });
    },
    [opened.doc, goTo],
  );

  const keepOnceNear = pageCount <= KEEP_ALL_PAGES;
  return (
    <>
      <div ref={stage} className="ca-fileview-stage is-pdf" tabIndex={-1} data-find-skip onScroll={syncPage}>
        <div className="ca-pdf-pages">
          {pages.map((n) => (
            <PdfPage key={n} opened={opened} pageNumber={n} defaultSize={defaultSize} cssScale={scale} drawScale={drawScale} keepOnceNear={keepOnceNear} found={find.pages.has(n)} stage={stage} onDest={onDest} onText={find.onText} />
          ))}
        </div>
      </div>
      <Foot
        facts={factsOf(name, file.entry, count(pageCount, 'page'))}
        middle={
          pageCount > 1 && (
            <span className="ca-fileview-nth">
              <Button variant="ghost" size="sm" icon="chevron-left" aria-label="Previous page" title="Previous page" disabled={page <= 1} onClick={() => goTo(page - 1)} />
              <span>
                {page} / {pageCount}
              </span>
              <Button variant="ghost" size="sm" icon="chevron-right" aria-label="Next page" title="Next page" disabled={page >= pageCount} onClick={() => goTo(page + 1)} />
            </span>
          )
        }
      >
        <FindButton />
        {/* Apart from the zoom's two magnifiers. */}
        <span className="ca-fileview-rule" aria-hidden="true" />
        <span className="ca-fileview-zoom">
          <Button variant="ghost" size="sm" icon="zoom-out" aria-label="Zoom out" title={keysIn('Zoom out (⌘-scroll or pinch)')} disabled={times <= ZOOM_STEPS[0] + 0.001} onClick={() => setZoom(stepZoom(times, -1))} />
          <button type="button" className="ca-quiet ca-fileview-zoompct" title={zoom === 'fit' ? 'Fitted to width; click for 100%' : 'Fit to width'} onClick={() => setZoom(zoom === 'fit' ? 1 : 'fit')}>
            {zoom === 'fit' ? 'Fit' : `${Math.round(zoom * 100)}%`}
          </button>
          <Button variant="ghost" size="sm" icon="zoom-in" aria-label="Zoom in" title={keysIn('Zoom in (⌘-scroll or pinch)')} disabled={times >= ZOOM_STEPS[ZOOM_STEPS.length - 1] - 0.001} onClick={() => setZoom(stepZoom(times, 1))} />
        </span>
      </Foot>
    </>
  );
}

export function PdfView({ path, name, file, asked, from, acts }: PdfStageProps) {
  const tooLarge = path === null || (file.entry !== null && file.entry.size > PDF_MAX_BYTES);
  const loaded = usePdf(tooLarge ? null : path, asked || from.away);
  const stage = useRef<HTMLDivElement>(null);

  if (tooLarge) {
    return (
      <PdfNote icon="file-text" title={name} name={name} entry={file.entry} away={from.away} acts={acts}>
        This PDF is too large to preview here. {from.away ? 'Open a copy in an app on this machine.' : 'Open it in an app that can.'}
      </PdfNote>
    );
  }
  if (!loaded) {
    return (
      <>
        <div className="ca-fileview-stage is-pdf" aria-busy="true" />
        <Foot facts={factsOf(name, file.entry)} />
      </>
    );
  }
  if (loaded.kind === 'error') {
    if (loaded.error === 'password') {
      return (
        <PdfNote icon="lock" title="Password-protected PDF" name={name} entry={file.entry} away={from.away} acts={acts}>
          This PDF asks for a password. {from.away ? 'Open a copy in an app on this machine.' : 'Open it in an app that can unlock it.'}
        </PdfNote>
      );
    }
    if (loaded.error === 'invalid') {
      return (
        <PdfNote icon="alert" title="Couldn’t show this PDF" name={name} entry={file.entry} away={from.away} acts={acts}>
          This file doesn’t read as a PDF. {from.away ? 'Open a copy in an app on this machine.' : 'Open it in an app that can.'}
        </PdfNote>
      );
    }
    return (
      <PdfNote icon="alert" title="Couldn’t show this PDF" name={name} entry={file.entry} away={from.away} acts={acts}>
        {loaded.why}
      </PdfNote>
    );
  }
  return (
    <WindowFind key={path} within={stage}>
      <LoadedPdfView name={name} file={file} opened={loaded.opened} defaultSize={loaded.defaultSize} stage={stage} />
    </WindowFind>
  );
}
