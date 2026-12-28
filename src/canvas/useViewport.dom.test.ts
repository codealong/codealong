// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { act, mountHook } from '../testing/dom';
import { useRef } from 'react';
import { clampZoom, screenToWorld, useCanvasWheel, useSpacePan, zoomCameraAt } from './useViewport';
import type { Camera } from './model';

describe('canvas viewport math', () => {
  it('clamps zoom and keeps the world point under the cursor stationary', () => {
    const start: Camera = { x: 100, y: 50, zoom: 1 };
    // World point at screen (200, 150) is (100, 100).
    const zoomed = zoomCameraAt(start, 200, 150, 2, 0.25, 4);
    expect(zoomed.zoom).toBe(2);
    expect(screenToWorld(zoomed, 200, 150, { left: 0, top: 0 })).toEqual({ x: 100, y: 100 });

    const capped = zoomCameraAt(start, 200, 150, 10, 0.25, 4);
    expect(capped.zoom).toBe(4);
    expect(clampZoom(0.01, 0.25, 4)).toBe(0.25);
  });

  it('converts client coordinates to world coordinates relative to container rect', () => {
    const cam: Camera = { x: 40, y: -20, zoom: 2 };
    expect(screenToWorld(cam, 150, 90, { left: 10, top: 10 })).toEqual({ x: 50, y: 50 });
  });
});

describe('useSpacePan', () => {
  it('clears spaceHeld on keyup and window blur', () => {
    const h = mountHook(() => useSpacePan());
    expect(h.current[0]).toBe(false);
    act(() => h.current[1](true));
    expect(h.current[0]).toBe(true);
    act(() => {
      window.dispatchEvent(new KeyboardEvent('keyup', { key: ' ' }));
    });
    expect(h.current[0]).toBe(false);

    act(() => h.current[1](true));
    expect(h.current[0]).toBe(true);
    act(() => {
      window.dispatchEvent(new Event('blur'));
    });
    expect(h.current[0]).toBe(false);
    h.unmount();
  });
});

describe('useCanvasWheel', () => {
  it('pans on plain wheel, zooms on ctrl+wheel, and ignores wheel inside excluded selectors', () => {
    const el = document.createElement('div');
    const panel = document.createElement('div');
    panel.className = 'ca-ignored';
    el.appendChild(panel);
    document.body.appendChild(el);
    el.getBoundingClientRect = () => ({ left: 10, top: 20, right: 510, bottom: 420, width: 500, height: 400, x: 10, y: 20, toJSON: () => ({}) });

    const onPan = vi.fn();
    const zoomAt = vi.fn();
    const h = mountHook(() => {
      const rootRef = useRef<HTMLDivElement | null>(el);
      const camRef = useRef<Camera>({ x: 0, y: 0, zoom: 1 });
      useCanvasWheel({ rootRef, camRef, ignoreSelector: '.ca-ignored', zoomAt, onPan });
      return camRef;
    });

    // Ignored descendant does not trigger pan/zoom.
    panel.dispatchEvent(new WheelEvent('wheel', { deltaX: 10, deltaY: 20, bubbles: true, cancelable: true }));
    expect(onPan).not.toHaveBeenCalled();
    expect(zoomAt).not.toHaveBeenCalled();

    // Plain wheel pans.
    el.dispatchEvent(new WheelEvent('wheel', { deltaX: 12, deltaY: -8, bubbles: true, cancelable: true }));
    expect(onPan).toHaveBeenCalledWith({ x: -12, y: 8, zoom: 1 });

    // Pinch (ctrl+wheel) zooms at cursor offset inside root rect.
    el.dispatchEvent(new WheelEvent('wheel', { deltaY: -10, ctrlKey: true, clientX: 110, clientY: 120, bubbles: true, cancelable: true }));
    expect(zoomAt).toHaveBeenCalledTimes(1);
    expect(zoomAt.mock.calls[0][0]).toBe(100);
    expect(zoomAt.mock.calls[0][1]).toBe(100);
    expect(zoomAt.mock.calls[0][2]).toBeGreaterThan(1);

    h.unmount();
    el.remove();
  });

  it('leaves a plain wheel to the page’s own scrolling where nothing pans, and still zooms', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const zoomAt = vi.fn();
    const h = mountHook(() => {
      const rootRef = useRef<HTMLDivElement | null>(el);
      const camRef = useRef<Camera>({ x: 0, y: 0, zoom: 1 });
      useCanvasWheel({ rootRef, camRef, zoomAt });
    });
    const plain = new WheelEvent('wheel', { deltaY: 20, bubbles: true, cancelable: true });
    el.dispatchEvent(plain);
    expect([plain.defaultPrevented, zoomAt.mock.calls.length]).toEqual([false, 0]);
    const zooming = new WheelEvent('wheel', { deltaY: 20, metaKey: true, bubbles: true, cancelable: true });
    el.dispatchEvent(zooming);
    expect([zooming.defaultPrevented, zoomAt.mock.calls.length]).toEqual([true, 1]);
    h.unmount();
    el.remove();
  });
});
