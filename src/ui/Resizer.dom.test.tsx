// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { act } from '../testing/dom';
import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { Resizer } from './Resizer';

describe('Resizer', () => {
  it('coalesces pointermove writes to one animation frame and flushes the final width on pointerup', () => {
    const frames: FrameRequestCallback[] = [];
    const raf = vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
      frames.push(cb);
      return frames.length;
    });
    const caf = vi.spyOn(window, 'cancelAnimationFrame').mockImplementation(() => {});

    const onResize = vi.fn();
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => {
      root.render(
        createElement(
          'div',
          { className: 'ca-win-body' },
          createElement('aside', { style: { minWidth: '220px' } }),
          createElement(Resizer, { panel: 'before', cssVar: '--sidebar-w', onResize }),
          createElement('main', { style: { minWidth: '400px' } }),
        ),
      );
    });

    const grid = host.firstElementChild as HTMLDivElement;
    const [side, handle, board] = [...grid.children] as HTMLElement[];
    vi.spyOn(side, 'getBoundingClientRect').mockReturnValue({ width: 264 } as DOMRect);
    vi.spyOn(board, 'getBoundingClientRect').mockReturnValue({ width: 800 } as DOMRect);
    const setProp = vi.spyOn(grid.style, 'setProperty');

    act(() => {
      handle.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true, button: 0, clientX: 264 }));
      window.dispatchEvent(new MouseEvent('pointermove', { bubbles: true, clientX: 280 }));
      window.dispatchEvent(new MouseEvent('pointermove', { bubbles: true, clientX: 300 }));
      window.dispatchEvent(new MouseEvent('pointermove', { bubbles: true, clientX: 324 }));
    });

    // Three moves in one frame schedule a single rAF and don't thrash style before it fires.
    expect(document.body.classList.contains('is-resizing')).toBe(true);
    expect(frames).toHaveLength(1);
    expect(setProp).not.toHaveBeenCalled();

    // Firing the frame writes the latest width once.
    act(() => frames[0](16));
    expect(setProp).toHaveBeenCalledTimes(1);
    expect(setProp).toHaveBeenLastCalledWith('--sidebar-w', '324px');

    // Another move followed immediately by pointerup cancels the pending rAF and flushes the final width.
    act(() => {
      window.dispatchEvent(new MouseEvent('pointermove', { bubbles: true, clientX: 344 }));
      window.dispatchEvent(new MouseEvent('pointerup', { bubbles: true, clientX: 344 }));
    });
    expect(caf).toHaveBeenCalledTimes(1);
    expect(setProp).toHaveBeenLastCalledWith('--sidebar-w', '344px');
    expect(document.body.classList.contains('is-resizing')).toBe(false);
    expect(onResize).toHaveBeenCalledWith(344);

    act(() => root.unmount());
    raf.mockRestore();
    caf.mockRestore();
  });
});
