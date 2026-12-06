// @vitest-environment jsdom
import '../testing/dom';
import { act, useState } from 'react';
import { flushSync } from 'react-dom';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import { HoverCard, useHoverCard } from './HoverCard';
import { Dialog } from './primitives';

let cleanup: (() => void) | null = null;
const realResizeObserver = globalThis.ResizeObserver;

afterEach(() => {
  cleanup?.();
  cleanup = null;
  globalThis.ResizeObserver = realResizeObserver;
});

function stubGeometry(anchor: HTMLElement): void {
  anchor.getClientRects = () => [new DOMRect(40, 40, 80, 24)] as unknown as DOMRectList;
  if (typeof globalThis.ResizeObserver === 'undefined') {
    globalThis.ResizeObserver = class {
      observe() {}
      unobserve() {}
      disconnect() {}
    } as unknown as typeof ResizeObserver;
  }
}

describe('HoverCard with a lifted Dialog', () => {
  it('stays open and hidden on a press in the dialog before passive effects flush', () => {
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    cleanup = () => {
      act(() => root.unmount());
      host.remove();
    };

    let openCard!: () => void;
    let openDialog!: () => void;
    let closeDialog!: () => void;

    function Scene() {
      const card = useHoverCard();
      const [dlg, setDlg] = useState(false);
      openCard = () => card.show();
      openDialog = () => setDlg(true);
      closeDialog = () => setDlg(false);
      return (
        <>
          <button
            type="button"
            ref={(el) => {
              card.anchor.current = el;
              if (el) stubGeometry(el);
            }}
          >
            #42
          </button>
          {card.open && (
            <HoverCard card={card} label="repo#42" className="ca-prhover">
              <button type="button" onClick={() => setDlg(true)}>
                Squash and merge
              </button>
              {dlg && (
                <Dialog lifted title="Squash and merge" lede="Press inside the dialog" onClose={() => setDlg(false)} foot={<button type="button">Merge</button>}>
                  <input />
                </Dialog>
              )}
            </HoverCard>
          )}
        </>
      );
    }

    // Mount and open the card (past SHOW_MS) so useDismiss's window listeners are attached.
    act(() => {
      root.render(<Scene />);
    });
    const realSetTimeout = window.setTimeout;
    window.setTimeout = ((fn: TimerHandler) => {
      if (typeof fn === 'function') fn();
      return 0;
    }) as unknown as typeof window.setTimeout;
    try {
      act(() => {
        openCard();
      });
    } finally {
      window.setTimeout = realSetTimeout;
    }
    expect(document.querySelector('.ca-prhover')).not.toBeNull();

    // Commit the lifted Dialog without flushing passive effects yet, as happens between a discrete
    // click's commit and React's passive-effect pass on a busy machine.
    let behindAtCommit = false;
    act(() => {
      flushSync(() => {
        openDialog();
      });
      const card = document.querySelector('.ca-prhover');
      const lede = document.querySelector('.ca-dialog-lede');
      expect(card).not.toBeNull();
      expect(lede).not.toBeNull();
      behindAtCommit = card!.classList.contains('is-behind');

      // A pointerdown inside the portaled dialog must not trigger the card's outside-press dismissal
      // even while useDismiss's passive cleanup has not run yet.
      const down = typeof PointerEvent === 'function' ? new PointerEvent('pointerdown', { bubbles: true, cancelable: true }) : new Event('pointerdown', { bubbles: true, cancelable: true });
      lede!.dispatchEvent(down);
    });

    expect(behindAtCommit).toBe(true);
    expect(document.querySelector('.ca-prhover')).not.toBeNull();
    expect(document.querySelector('.ca-dialog')).not.toBeNull();

    // Closing the dialog brings the card back in sight and restores outside-press dismissal.
    act(() => {
      closeDialog();
    });
    expect(document.querySelector('.ca-prhover')?.classList.contains('is-behind')).toBe(false);
    const outside = typeof PointerEvent === 'function' ? new PointerEvent('pointerdown', { bubbles: true, cancelable: true }) : new Event('pointerdown', { bubbles: true, cancelable: true });
    act(() => {
      document.body.dispatchEvent(outside);
    });
    expect(document.querySelector('.ca-prhover')).toBeNull();
  });
});
