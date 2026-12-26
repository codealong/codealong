// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import '../testing/dom';
import { cutSlide, goToEnd, stillAt } from './slide';

describe('goToEnd', () => {
  let view: HTMLElement;
  let grown = 0;
  const to = (end: number, slides: boolean, rested = () => {}) => {
    grown = end;
    goToEnd(view, slides, rested);
  };
  const ran: { row: number; from: string; cancelled: boolean; end: () => void }[] = [];
  // Five rows of 100 in a view of 300 at its end, under what floats over it.
  beforeEach(() => {
    ran.length = 0;
    view = document.body.appendChild(document.createElement('div'));
    for (let i = 0; i < 6; i++) view.appendChild(document.createElement('div'));
    vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(300);
    vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
      const i = [...view.children].indexOf(this);
      const [top, height] = i < 0 ? [0, 300] : i === 0 ? [0, 0] : [(i - 1) * 100 - 200, 100];
      return { top, height, bottom: top + height } as DOMRect;
    });
    Element.prototype.animate = function (this: Element, frames) {
      const at = { row: [...view.children].indexOf(this), from: String((frames as Keyframe[])[0].transform), cancelled: false, end: () => run.onfinish?.call(run, {} as AnimationPlaybackEvent) };
      const run = { playState: 'running', effect: { target: this }, onfinish: null, cancel: () => (at.cancelled = true) } as unknown as Animation;
      ran.push(at);
      return run;
    };
    // Its end is `grown` further down than it was.
    let top = 0;
    Object.defineProperty(view, 'scrollHeight', { configurable: true, get: () => grown });
    Object.defineProperty(view, 'scrollTop', { configurable: true, get: () => top, set: (v: number) => (top = v) });
    globalThis.DOMMatrixReadOnly = class {
      m42 = 15;
    } as unknown as typeof DOMMatrixReadOnly;
  });
  afterEach(() => {
    view.remove();
    vi.restoreAllMocks();
    delete (Element.prototype as { animate?: unknown }).animate;
  });

  it('slides what’s in view up from where it was, the view at its end at once, and says once it rests', () => {
    const rested = vi.fn();
    to(40, true, rested);
    expect(view.scrollTop).toBe(40);
    expect(ran.map((r) => [r.row, r.from])).toEqual([2, 3, 4, 5].map((row) => [row, 'translateY(40px)']));
    expect(rested).not.toHaveBeenCalled();
    ran[ran.length - 1].end();
    expect(rested).toHaveBeenCalledTimes(1);
    // Rested, there's nothing left of it to go on with.
    to(40, false);
    expect(ran).toHaveLength(4);
  });

  it('goes on from part way through the slide before it, whether or not what came in since slides', () => {
    to(40, true);
    const before = [...ran];
    to(70, true);
    expect(before.every((r) => r.cancelled)).toBe(true);
    expect(ran[ran.length - 1].from).toBe('translateY(45px)');
    to(90, false);
    expect(ran[ran.length - 1].from).toBe('translateY(15px)');
  });

  it('has what’s sliding at rest as you scroll, for the view to be measured by', () => {
    to(40, true);
    expect(cutSlide(view)).toBe(15);
    expect(ran.every((r) => r.cancelled)).toBe(true);
    expect(cutSlide(view)).toBe(0);
    to(80, true);
    const going = ran.slice(4);
    expect(stillAt(view, 80)).toBe(80);
    expect(going.some((r) => r.cancelled)).toBe(false);
    expect(stillAt(view, 120)).toBeNull();
    expect(going.every((r) => r.cancelled)).toBe(true);
  });

  it('is just there where nothing came in, it isn’t to slide, or it went too far to follow', () => {
    to(0, true);
    to(30, false);
    to(300, true);
    expect(ran).toEqual([]);
    expect(view.scrollTop).toBe(300);
  });
});
