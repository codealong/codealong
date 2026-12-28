// How big a PDF's pages draw in the file preview: fitted to its width, at a step the foot's buttons
// go to, or wherever ⌘-scroll and a pinch leave it (useStageZoom.ts). Drawing a page takes a moment,
// so while the wheel is turning the pages as drawn are stretched, and drawn again once it stops.

import { useEffect, useRef, useState, type RefObject } from 'react';
import { effectiveZoom, fitZoom, keptZoom, PDF_TO_CSS_UNITS, visiblePage, type PdfZoom } from '../../pdf';
import { useStageZoom } from './useStageZoom';

/** How long after the last step of the wheel the pages are drawn again. */
const SETTLES_MS = 160;

/** Where each page is in the window. */
export function pageRects(stage: HTMLElement): { page: number; top: number; bottom: number }[] {
  return [...stage.querySelectorAll<HTMLElement>('.ca-pdf-page')].map((node) => {
    const { top, bottom } = node.getBoundingClientRect();
    return { page: Number(node.dataset.page || 1), top, bottom };
  });
}

export const pageBox = (stage: HTMLElement | null, page: number) => stage?.querySelector<HTMLElement>(`[data-page="${page}"]`) ?? null;

/** The zoom, how many times its print size that is (`times`), and the scale the pages are laid out
 *  at and the one to draw them at, in CSS pixels a point. */
export function usePdfZoom(stage: RefObject<HTMLDivElement | null>, pageWidth: number, stageWidth: number) {
  const [zoom, setZoom] = useState<PdfZoom>('fit');
  // The scale the pages were drawn at as the wheel began to turn; none when it isn't turning.
  const [kept, setKept] = useState<number | null>(null);
  const settles = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(settles.current), []);
  const times = effectiveZoom(zoom, pageWidth, stageWidth);
  const scale = times * PDF_TO_CSS_UNITS;
  useStageZoom({
    root: stage,
    stage,
    zoomNow: () => times,
    at: (y) => (stage.current ? pageBox(stage.current, visiblePage(pageRects(stage.current), y)) : null),
    draw: (next) => {
      setZoom(keptZoom(next, fitZoom(pageWidth, stageWidth)));
      setKept((was) => was ?? scale);
      clearTimeout(settles.current);
      settles.current = setTimeout(() => setKept(null), SETTLES_MS);
    },
  });
  return { zoom, setZoom, times, scale, drawScale: kept ?? scale };
}
