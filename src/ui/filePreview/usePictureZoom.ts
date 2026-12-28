// How big a picture in the file preview draws: as much of it as fits, or a size of its own, which
// ⌘-scroll and a pinch change about the pointer as they do on the canvas (canvas/useViewport.ts).
// The stage scrolls it as any page does, so where it is is read off the page as each step comes,
// and the stage is scrolled after it so that what's under the pointer stays there.

import { useCallback, useMemo, useRef, useState, type SyntheticEvent } from 'react';
import { flushSync } from 'react-dom';
import type { Camera } from '../../canvas/model';
import { useCanvasWheel, zoomCameraAt } from '../../canvas/useViewport';
import { scaleOf } from '../../zoom';

/** As much as fits, or times its own size: 1 is 100%. */
export type PictureSize = 'fit' | number;

/** How big the picture is by itself. */
const ownOf = (pic: HTMLImageElement) => ({ w: pic.naturalWidth, h: pic.naturalHeight });

/** The most a picture is zoomed: enough to tell its pixels apart. */
const MOST = 8;

/** Where the picture is in its stage, and how big, in the stage's own pixels. */
function cameraOf(stage: HTMLElement | null, pic: HTMLImageElement | null): Camera {
  if (!stage || !pic?.naturalWidth) return { x: 0, y: 0, zoom: 1 };
  const scale = scaleOf(stage);
  const [box, at] = [stage.getBoundingClientRect(), pic.getBoundingClientRect()];
  return { x: (at.left - box.left) / scale, y: (at.top - box.top) / scale, zoom: at.width / scale / pic.naturalWidth };
}

/** The size it's fitted at (FilePreview.css `.is-fit`): never over its own. By the stage's outer
 *  size, as a scrollbar that's there while it's bigger is gone once it fits. */
function fitOf(stage: HTMLElement, pic: HTMLImageElement): number {
  const room = 2 * (parseFloat(getComputedStyle(stage).getPropertyValue('--space-5')) || 0);
  return Math.min(1, (stage.offsetWidth - room) / pic.naturalWidth, (stage.offsetHeight - room) / pic.naturalHeight);
}

/** A picture's size, how big it is by itself (`own`, once `onLoad` or a zoom has read it) and the
 *  width it draws at, none while it's fitted; and the refs it's zoomed by: `frame`, the box the wheel
 *  is heard in, which is as big as `stage`, the box that scrolls the picture. */
export function usePictureZoom() {
  const frame = useRef<HTMLDivElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const pic = useRef<HTMLImageElement>(null);
  const [size, setSize] = useState<PictureSize>('fit');
  const [own, setOwn] = useState<{ w: number; h: number } | null>(null);
  const camRef = useMemo(
    () => ({
      get current() {
        return cameraOf(stage.current, pic.current);
      },
    }),
    [],
  );
  const zoomAt = useCallback(
    (sx: number, sy: number, next: number) => {
      const [box, img] = [stage.current, pic.current];
      if (!box || !img?.naturalWidth) return;
      const fit = fitOf(box, img);
      const scale = scaleOf(box);
      const to = zoomCameraAt(camRef.current, sx / scale, sy / scale, next, fit, MOST);
      // Drawn at once: the scroll it's to have is only there once it's that big, and the next step
      // reads where this one left it.
      flushSync(() => {
        // It can show, and be zoomed, before its load is heard.
        setOwn(ownOf(img));
        setSize(to.zoom > fit ? to.zoom : 'fit');
      });
      box.scrollLeft = -to.x;
      box.scrollTop = -to.y;
    },
    [camRef],
  );
  useCanvasWheel({ rootRef: frame, camRef, zoomAt, webkitGestures: true });
  const onLoad = (e: SyntheticEvent<HTMLImageElement>) => setOwn(ownOf(e.currentTarget));
  return { frame, stage, pic, size, setSize, own, onLoad, width: size === 'fit' || !own ? undefined : own.w * size };
}
