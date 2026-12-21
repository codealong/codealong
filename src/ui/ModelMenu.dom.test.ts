// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { clipTop } from './ModelMenu';

/** A box's field inside `wrappers`, outermost first, each at the given top on the screen. */
function field(wrappers: { top: number; overflow?: string }[]) {
  let parent: HTMLElement = document.body;
  for (const w of wrappers) {
    const el = document.createElement('div');
    if (w.overflow) el.style.overflowY = w.overflow;
    el.getBoundingClientRect = () => ({ top: w.top }) as DOMRect;
    parent.appendChild(el);
    parent = el;
  }
  const f = document.createElement('div');
  f.className = 'ca-composer-field';
  parent.appendChild(f);
  return f;
}

describe('a box menu’s room above its box', () => {
  it('stops at a conversation that scrolls with the box at its foot, as a team’s does', () => {
    expect(clipTop(field([{ top: 40, overflow: 'hidden' }, { top: 120, overflow: 'auto' }, { top: 400 }]))).toBe(120);
  });
  it('is the window’s where nothing around the box clips', () => {
    expect(clipTop(field([{ top: 40 }, { top: 400 }]))).toBe(0);
  });
});
