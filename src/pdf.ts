// PDF loading and layout helpers for the file preview (ui/filePreview/PdfView.tsx).
//
// pdfjs-dist is loaded lazily the first time a window opens a PDF, so windows that never view one
// pay nothing for it. We use its legacy build (which polyfills newer JS features for Safari 16+
// and WebKitGTK) and spawn its module worker directly from our own origin rather than letting
// PDF.js wrap it in a blob: URL (whose `isSameOrigin` treats `tauri://localhost` as opaque
// "null", which Tauri's CSP blocks). Pure zoom, pagination, error and link helpers live here so
// they are unit-tested without a browser canvas.

import type { PageViewport } from 'pdfjs-dist/types/src/display/page_viewport';
import type { PDFDocumentProxy, PDFPageProxy, TextLayer } from 'pdfjs-dist';
import { countIn, MOST } from './windowFind';

/** The most of a PDF the preview reads into a window at once (matches `PDF_MAX` in
 *  src-tauri/src/sentfiles.rs): past it, opening it in a PDF app is quicker and keeps the window
 *  light. */
export const PDF_MAX_BYTES = 64 * 1024 * 1024;

/** Standard 96 DPI CSS pixels per 72 DPI PDF point (`PixelsPerInch.PDF_TO_CSS_UNITS`). */
export const PDF_TO_CSS_UNITS = 96 / 72;

/** Discrete zoom levels stepped through by the − and + buttons, relative to 100% print size. */
export const ZOOM_STEPS = [0.5, 0.75, 1, 1.25, 1.5, 2, 2.5, 3] as const;

export type PdfZoom = 'fit' | number;

/** Auto-fit caps at 150% so narrow pages (receipts, tall strips) stay comfortable rather than
 *  blowing up to fill a wide preview dialog. */
const FIT_MAX_ZOOM = 1.5;
const FIT_MIN_ZOOM = 0.25;
/** Horizontal breathing room around a fitted page (matches `var(--space-5)` padding on each side
 *  plus a subtle shadow margin). */
const STAGE_GUTTER = 48;
/** Keeps canvas backing stores well below Safari's per-canvas memory limit at high zoom and DPR. */
const CANVAS_MAX_PIXELS = 16_000_000;

/** Fit-to-width zoom factor for a page `pageWidthPt` points wide inside a stage `stageWidthPx`
 *  pixels wide, relative to 100% print size (`PDF_TO_CSS_UNITS`). */
export function fitZoom(pageWidthPt: number, stageWidthPx: number): number {
  if (pageWidthPt <= 0 || stageWidthPx <= 0) return 1;
  const available = Math.max(120, stageWidthPx - STAGE_GUTTER);
  const raw = available / (pageWidthPt * PDF_TO_CSS_UNITS);
  return Math.min(FIT_MAX_ZOOM, Math.max(FIT_MIN_ZOOM, raw));
}

/** Resolved zoom factor for `'fit'` or an explicit multiplier. */
export function effectiveZoom(zoom: PdfZoom, pageWidthPt: number, stageWidthPx: number): number {
  return zoom === 'fit' ? fitZoom(pageWidthPt, stageWidthPx) : zoom;
}

/** A zoom the wheel asks for, kept to what the buttons go to; and to the fitted size where that's
 *  smaller still, which a wheel turned the other way starts from. */
export function keptZoom(zoom: number, fit: number): number {
  return Math.min(ZOOM_STEPS[ZOOM_STEPS.length - 1], Math.max(Math.min(ZOOM_STEPS[0], fit), zoom));
}

/** Next zoom stop above (`1`) or below (`-1`) `current`. */
export function stepZoom(current: number, dir: 1 | -1): number {
  if (dir > 0) return ZOOM_STEPS.find((s) => s > current + 0.01) ?? ZOOM_STEPS[ZOOM_STEPS.length - 1];
  for (let i = ZOOM_STEPS.length - 1; i >= 0; i--) {
    if (ZOOM_STEPS[i] < current - 0.01) return ZOOM_STEPS[i];
  }
  return ZOOM_STEPS[0];
}

/** Backing-store pixel ratio for a page canvas `cssWidth` × `cssHeight`, clamped to `[1, 3]`
 *  before scaling down if needed so `width * height` never exceeds `CANVAS_MAX_PIXELS`. */
export function renderPixelRatio(cssWidth: number, cssHeight: number, dpr: number): number {
  const capped = Math.min(3, Math.max(1, Number.isFinite(dpr) ? dpr : 1));
  const area = cssWidth * cssHeight;
  if (area <= 0) return capped;
  const maxForArea = Math.sqrt(CANVAS_MAX_PIXELS / area);
  return Math.min(capped, maxForArea);
}

/** Whether a PDF link annotation's URL is a web link `open_url` accepts (`http` or `https`). */
export function safePdfUrl(raw: unknown): string | null {
  if (typeof raw !== 'string') return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === 'http:' || parsed.protocol === 'https:' ? parsed.href : null;
  } catch {
    return null;
  }
}

/** Classifies a PDF.js load error so the preview can say what happened in plain words. */
export function pdfErrorKind(err: unknown): 'password' | 'invalid' | 'other' {
  const name = err && typeof err === 'object' && 'name' in err ? String((err as { name: unknown }).name) : '';
  if (name === 'PasswordException') return 'password';
  if (name === 'InvalidPDFException' || name === 'MissingPDFException' || name === 'UnexpectedResponseException' || name === 'FormatError') return 'invalid';
  return 'other';
}

/** Whether a PDF.js render or text-layer error is only a cancellation we asked for. */
export function isPdfCancelled(err: unknown): boolean {
  const name = err && typeof err === 'object' && 'name' in err ? String((err as { name: unknown }).name) : '';
  return name === 'RenderingCancelledException' || name === 'AbortException';
}

/** The 1-based page occupying `targetY` (or nearest to it) in viewport coordinates, or the last
 *  page when `atEnd` is true (scrolled to the end of the stage, where a short final page can sit
 *  below `targetY`). */
export function visiblePage(rects: { page: number; top: number; bottom: number }[], targetY: number, atEnd = false): number {
  if (rects.length === 0) return 1;
  if (atEnd) return rects[rects.length - 1].page;
  let best = rects[0].page;
  let bestDist = Infinity;
  for (const r of rects) {
    if (r.top <= targetY && r.bottom >= targetY) return r.page;
    const dist = r.top > targetY ? r.top - targetY : targetY - r.bottom;
    if (dist < bestDist) {
      bestDist = dist;
      best = r.page;
    }
  }
  return best;
}

/** Every page of `count`, from `page` on and round to the one before it: a find reads a PDF from
 *  where you are in it. */
export function pagesFrom(page: number, count: number): number[] {
  return Array.from({ length: count }, (_, i) => ((page - 1 + i) % count) + 1);
}

/** A page's words as its text layer reads them, with a break where each line of it ends. */
export function wordsOf(content: { items: readonly object[] }): string {
  return content.items.map((item) => ('str' in item ? `${item.str as string}${'hasEOL' in item && item.hasEOL ? '\n' : ''}` : '')).join('');
}

/** The pages that say it, of those in `words` (each page's, as far as they've been read), from
 *  `page` on and round: no more of them than hold the matches a find marks (`MOST`). */
export function pagesFound(pattern: RegExp, words: ReadonlyMap<number, string>, page: number, count: number): number[] {
  const found: number[] = [];
  let hits = 0;
  for (const n of pagesFrom(page, count)) {
    if (hits > MOST) break;
    const here = countIn(pattern, words.get(n) ?? '');
    if (here > 0) found.push(n);
    hits += here;
  }
  return found;
}

export type PdfJsModule = typeof import('pdfjs-dist');
export type { PageViewport, PDFDocumentProxy, PDFPageProxy, TextLayer };

export interface OpenedPdf {
  doc: PDFDocumentProxy;
  TextLayer: PdfJsModule['TextLayer'];
  destroy: () => void;
}

interface LoadedPdfJs {
  pdfjs: PdfJsModule;
  workerUrl: string;
}

let loaded: Promise<LoadedPdfJs> | null = null;

/** Lazily loads PDF.js (legacy build) and resolves its standalone worker asset URL once. */
function loadPdfJs(): Promise<LoadedPdfJs> {
  loaded ??= Promise.all([
    import('pdfjs-dist/legacy/build/pdf.mjs'),
    import('pdfjs-dist/legacy/build/pdf.worker.min.mjs?url'),
  ]).then(([pdfjs, workerAsset]) => {
    const base = typeof window !== 'undefined' ? window.location.href : undefined;
    const workerUrl = base ? new URL(workerAsset.default, base).href : workerAsset.default;
    // Outside a browser (Node/Vitest), leave PDF.js's built-in relative worker path so its fake
    // worker imports the file beside pdf.mjs without duplicating the worker in the Vite bundle.
    if (base) pdfjs.GlobalWorkerOptions.workerSrc = workerUrl;
    return { pdfjs: pdfjs as unknown as PdfJsModule, workerUrl };
  });
  return loaded;
}

/** Starts a same-origin module worker and waits for PDF.js's initial `ready` handshake. Returns
 *  null when Workers are unavailable or fail to load so the caller can fall back cleanly. */
function startWorker(url: string, signal?: AbortSignal): Promise<Worker | null> {
  if (typeof Worker === 'undefined' || signal?.aborted) return Promise.resolve(null);
  return new Promise((resolve) => {
    let worker: Worker;
    try {
      worker = new Worker(url, { type: 'module' });
    } catch {
      resolve(null);
      return;
    }
    const finish = (ready: Worker | null) => {
      clearTimeout(timer);
      worker.removeEventListener('message', onMessage);
      worker.removeEventListener('error', onError);
      signal?.removeEventListener('abort', onAbort);
      if (!ready) worker.terminate();
      resolve(ready);
    };
    const onMessage = () => finish(worker);
    const onError = () => finish(null);
    const onAbort = () => finish(null);
    const timer = setTimeout(() => finish(null), 5_000);
    worker.addEventListener('message', onMessage, { once: true });
    worker.addEventListener('error', onError, { once: true });
    signal?.addEventListener('abort', onAbort, { once: true });
  });
}

/** Opens a PDF from raw bytes in a dedicated worker (falling back to in-process parsing if a
 *  worker cannot start). Caller must call `destroy()` when done to release worker memory. */
export async function openPdfDocument(bytes: Uint8Array, signal?: AbortSignal): Promise<OpenedPdf> {
  const { pdfjs, workerUrl } = await loadPdfJs();
  if (signal?.aborted) throw new DOMException('Aborted', 'AbortError');
  const rawWorker = await startWorker(workerUrl, signal);
  if (signal?.aborted) {
    rawWorker?.terminate();
    throw new DOMException('Aborted', 'AbortError');
  }
  const pdfWorker = rawWorker ? pdfjs.PDFWorker.create({ port: rawWorker }) : undefined;
  if (!rawWorker && typeof window !== 'undefined' && !(globalThis as { pdfjsWorker?: unknown }).pdfjsWorker) {
    // Load the standalone worker asset directly so PDF.js's fake-worker path never wraps it in a
    // blob: URL (which Tauri's CSP blocks on `tauri://localhost`).
    await import(/* @vite-ignore */ workerUrl).catch(() => {});
    if (signal?.aborted) throw new DOMException('Aborted', 'AbortError');
  }
  // Copy slice because PDF.js transfers the underlying ArrayBuffer into the worker.
  const data = bytes.slice();
  const task = pdfjs.getDocument({
    data,
    worker: pdfWorker,
    useWasm: false,
    disableWorkerRendering: true,
    enableXfa: false,
    useSystemFonts: true,
    verbosity: pdfjs.VerbosityLevel.ERRORS,
    // `isEvalSupported` is supported by pdfjs-dist at runtime even when omitted from its v6 TS type.
    ...({ isEvalSupported: false } as Record<string, unknown>),
  });
  let cleaned = false;
  const destroy = () => {
    if (cleaned) return;
    cleaned = true;
    void task.destroy().catch(() => {});
    pdfWorker?.destroy();
    rawWorker?.terminate();
  };
  const onAbort = () => destroy();
  signal?.addEventListener('abort', onAbort, { once: true });
  try {
    const doc = await task.promise;
    signal?.removeEventListener('abort', onAbort);
    if (signal?.aborted) {
      destroy();
      throw new DOMException('Aborted', 'AbortError');
    }
    return { doc, TextLayer: pdfjs.TextLayer, destroy };
  } catch (err) {
    signal?.removeEventListener('abort', onAbort);
    destroy();
    throw err;
  }
}
