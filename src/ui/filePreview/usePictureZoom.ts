// How big a picture in the file preview draws: as much of it as fits, or a size of its own, which
// ⌘-scroll and a pinch change about the pointer (useStageZoom.ts).

import { useRef, useState, type SyntheticEvent } from 'react';
import { scaleOf } from '../../zoom';
import { useStageZoom } from './useStageZoom';

/** As much as fits, or times its own size: 1 is 100%. */
export type PictureSize = 'fit' | number;

/** How big the picture is by itself. */
const ownOf = (pic: HTMLImageElement) => ({ w: pic.naturalWidth, h: pic.naturalHeight });

/** The most a picture is zoomed: enough to tell its pixels apart. */
const MOST = 8;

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
  useStageZoom({
    root: frame,
    stage,
    zoomNow: () => {
      const [box, img] = [stage.current, pic.current];
      return box && img?.naturalWidth ? img.getBoundingClientRect().width / scaleOf(box) / img.naturalWidth : 1;
    },
    at: () => (pic.current?.naturalWidth ? pic.current : null),
    draw: (zoom) => {
      const [box, img] = [stage.current, pic.current];
      if (!box || !img) return;
      // It can show, and be zoomed, before its load is heard.
      setOwn(ownOf(img));
      setSize(zoom > fitOf(box, img) ? Math.min(MOST, zoom) : 'fit');
    },
  });
  const onLoad = (e: SyntheticEvent<HTMLImageElement>) => setOwn(ownOf(e.currentTarget));
  return { frame, stage, pic, size, setSize, own, onLoad, width: size === 'fit' || !own ? undefined : own.w * size };
}
