// Zooming what a stage of the file preview scrolls, a picture (usePictureZoom.ts) or a PDF's pages
// (usePdfZoom.ts), with ⌘-scroll and a pinch, as the canvas does (canvas/useViewport.ts). The stage
// scrolls as any page does, so where things are is read off the page as each step comes, and the
// stage is scrolled after it so that what's under the pointer stays there.

import { useCallback, useMemo, type RefObject } from 'react';
import { flushSync } from 'react-dom';
import { useCanvasWheel } from '../../canvas/useViewport';
import { useLatest } from '../../latest';
import { scaleOf } from '../../zoom';

interface StageZoom {
  /** Where the wheel is heard: the stage, or a box just as big around it. */
  root: RefObject<HTMLDivElement | null>;
  stage: RefObject<HTMLDivElement | null>;
  /** How big it's drawn now. */
  zoomNow: () => number;
  /** What's at a height in the window, or nearest to it, which is held in its place there; none
   *  while there's nothing to zoom. */
  at: (clientY: number) => HTMLElement | null;
  /** Draws it at a zoom, kept to the least and the most it has. */
  draw: (zoom: number) => void;
}

/** How far along something a point is, from 0 to 1, and how far past either end. */
function along(point: number, start: number, size: number): { share: number; past: number } {
  const share = size > 0 ? Math.min(1, Math.max(0, (point - start) / size)) : 0;
  return { share, past: point - start - share * size };
}

export function useStageZoom({ root, stage, ...how }: StageZoom): void {
  const now = useLatest(how);
  const camRef = useMemo(
    () => ({
      get current() {
        return { x: 0, y: 0, zoom: now.current.zoomNow() };
      },
    }),
    [now],
  );
  const zoomAt = useCallback(
    (sx: number, sy: number, next: number) => {
      const box = stage.current;
      if (!box) return;
      const around = box.getBoundingClientRect();
      const [x, y] = [around.left + sx, around.top + sy];
      const held = now.current.at(y);
      if (!held) return;
      const was = held.getBoundingClientRect();
      const [across, down] = [along(x, was.left, was.width), along(y, was.top, was.height)];
      // Drawn at once: the scroll it's to have is only there once it's that big, and the next step
      // reads where this one left it.
      flushSync(() => now.current.draw(next));
      const is = held.getBoundingClientRect();
      const scale = scaleOf(box);
      box.scrollLeft += (is.left + across.share * is.width + across.past - x) / scale;
      box.scrollTop += (is.top + down.share * is.height + down.past - y) / scale;
    },
    [stage, now],
  );
  useCanvasWheel({ rootRef: root, camRef, zoomAt, webkitGestures: true });
}
