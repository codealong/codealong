// Shared spatial viewport controller for CanvasView and WorkingSetCanvas, and a picture in the file
// preview (ui/filePreview/usePictureZoom.ts), for the same wheel and pinch: camera clamping,
// zoom-about-cursor math, screen-to-world projection, wheel/pinch/WebKit gesture zoom and pan,
// and Space-bar pan state (clearing cleanly on keyup or window blur).

import { useCallback, useEffect, useRef, useState, type RefObject } from 'react';
import { pinch, zoomWheel } from '../platform';
import type { Camera } from './model';

export function clampZoom(zoom: number, minZoom: number, maxZoom: number): number {
  return Math.min(maxZoom, Math.max(minZoom, zoom));
}

export function zoomCameraAt(cam: Camera, sx: number, sy: number, nextZoom: number, minZoom: number, maxZoom: number): Camera {
  const zoom = clampZoom(nextZoom, minZoom, maxZoom);
  const wx = (sx - cam.x) / cam.zoom;
  const wy = (sy - cam.y) / cam.zoom;
  return { zoom, x: sx - wx * zoom, y: sy - wy * zoom };
}

export function screenToWorld(cam: Camera, clientX: number, clientY: number, rect?: Pick<DOMRect, 'left' | 'top'> | null): { x: number; y: number } {
  const sx = clientX - (rect?.left ?? 0);
  const sy = clientY - (rect?.top ?? 0);
  return { x: (sx - cam.x) / cam.zoom, y: (sy - cam.y) / cam.zoom };
}

export function wheelZoomFactor(e: Pick<WheelEvent, 'deltaY' | 'deltaMode' | 'ctrlKey' | 'metaKey'>): number {
  const line = e.deltaMode === 1 ? 16 : 1;
  return Math.exp(-e.deltaY * line * (pinch(e as WheelEvent) ? 0.01 : 0.0025));
}

/** Tracks whether the Space bar is held for canvas panning, clearing on keyup or window blur. */
export function useSpacePan(): [boolean, (held: boolean) => void] {
  const [spaceHeld, setSpaceHeld] = useState(false);
  useEffect(() => {
    const up = (e: KeyboardEvent) => {
      if (e.key === ' ') setSpaceHeld(false);
    };
    const blur = () => setSpaceHeld(false);
    window.addEventListener('keyup', up);
    window.addEventListener('blur', blur);
    return () => {
      window.removeEventListener('keyup', up);
      window.removeEventListener('blur', blur);
    };
  }, []);
  return [spaceHeld, setSpaceHeld];
}

export interface CanvasWheelOptions {
  rootRef: RefObject<HTMLDivElement | null>;
  camRef: RefObject<Camera>;
  ignoreSelector?: string;
  zoomAt: (sx: number, sy: number, nextZoom: number) => void;
  /** Without it a plain wheel is left to the root's own scrolling. */
  onPan?: (next: Camera) => void;
  /** Also listen to WebKit gesturestart/gesturechange/gestureend pinch events. */
  webkitGestures?: boolean;
}

/** Attaches non-passive wheel pan/zoom (and optional WebKit gesture pinch) listeners to a canvas root. */
export function useCanvasWheel({ rootRef, camRef, ignoreSelector, zoomAt, onPan, webkitGestures = false }: CanvasWheelOptions): void {
  const gestureZoom = useRef<{ zoom: number; x: number; y: number } | null>(null);
  useEffect(() => {
    const el = rootRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (ignoreSelector && (e.target as HTMLElement).closest(ignoreSelector)) return;
      const zooms = zoomWheel(e);
      if (!zooms && !onPan) return;
      e.preventDefault();
      const line = e.deltaMode === 1 ? 16 : 1;
      if (zooms) {
        if (webkitGestures && gestureZoom.current) return;
        const rect = el.getBoundingClientRect();
        zoomAt(e.clientX - rect.left, e.clientY - rect.top, camRef.current.zoom * wheelZoomFactor(e));
        return;
      }
      const c = camRef.current;
      onPan?.({ ...c, x: c.x - e.deltaX * line, y: c.y - e.deltaY * line });
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    if (!webkitGestures) return () => el.removeEventListener('wheel', onWheel);

    type Gesture = Event & { scale: number; clientX: number; clientY: number };
    const onGestureStart = (e: Event) => {
      e.preventDefault();
      const g = e as Gesture;
      const box = el.getBoundingClientRect();
      gestureZoom.current = { zoom: camRef.current.zoom, x: g.clientX - box.left, y: g.clientY - box.top };
    };
    const onGestureChange = (e: Event) => {
      e.preventDefault();
      const g = gestureZoom.current;
      if (g) zoomAt(g.x, g.y, g.zoom * (e as Gesture).scale);
    };
    const onGestureEnd = (e: Event) => {
      e.preventDefault();
      gestureZoom.current = null;
    };
    el.addEventListener('gesturestart', onGestureStart);
    el.addEventListener('gesturechange', onGestureChange);
    el.addEventListener('gestureend', onGestureEnd);
    return () => {
      el.removeEventListener('wheel', onWheel);
      el.removeEventListener('gesturestart', onGestureStart);
      el.removeEventListener('gesturechange', onGestureChange);
      el.removeEventListener('gestureend', onGestureEnd);
    };
  }, [rootRef, camRef, ignoreSelector, zoomAt, onPan, webkitGestures]);
}

/** Captures a pointer on an element, ignoring NotFoundError for synthetic test PointerEvents. */
export function tryPointerCapture(el: Element | null | undefined, pointerId: number): void {
  try {
    el?.setPointerCapture?.(pointerId);
  } catch {
    // Synthetic PointerEvent in unit/browser checks has no active pointer id.
  }
}

/** Projects client coordinates into canvas world coordinates through `rootRef` and `camRef`. */
export function useToWorld(rootRef: RefObject<HTMLDivElement | null>, camRef: RefObject<Camera>) {
  return useCallback(
    (clientX: number, clientY: number) => screenToWorld(camRef.current, clientX, clientY, rootRef.current?.getBoundingClientRect()),
    [rootRef, camRef],
  );
}
