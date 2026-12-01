// What a window does for one terminal it shows (TerminalView.tsx): measures the cell in the
// `--type-terminal` font, sizes the grid to the room it has and tells the server, says every few
// seconds that it shows the terminal (terminals.rs `watch`), keeps the screen from the frames that
// come (grid.ts) and draws it (render.ts) once a display frame, and sends what's typed and done
// with the mouse in order, one call at a time with whatever came meanwhile, so a fast typist's
// keys reach the program as typed however long a call takes.
//
// A terminal can show in two windows at once (the main window's panel and a card in the notch,
// say), and has one size and one set of colors: it takes them from the window you're in (as macOS
// says, terminals.ts `hasKeys`), which gives them again whenever you come back to it or to the
// terminal (`give`). The other draws it as it is meanwhile.
// In a card, which a window that floats zooms with CSS `zoom` (zoom.ts), the cell is measured at
// the card's scale, so the text is as sharp and as big as the card's.

import { onTerminalFrame, openUrl, terminalCopy, terminalInput, terminalPaste, terminalResize, terminalText, terminalTheme, terminalWatch } from '../../api';
import { copyText } from '../../clipboard';
import { errorText } from '../../report';
import { hasKeys, onKeysHere, rememberSize, themeOf } from '../../terminals';
import type { TerminalInput, TerminalTheme } from '../../types';
import { TERMINAL_CHORD } from '../../menus';
import { chordPressed, cmd, contextPress } from '../../platform';
import { scaleOf } from '../../zoom';
import { apply, emptyGrid, linkAt, type GridState } from './grid';
import { modsOf, routeKey } from './keys';
import { makeRenderer, type Font, type Renderer } from './render';
import { buildScene, type Metrics } from './scene';

/** How often a window says again that it shows a terminal: well within the server's 20 s. */
const WATCH_EVERY = 8000;
/** How long the cursor shows, and hides, as it blinks. */
const BLINK_MS = 530;

export interface Hooks {
  /** The keyboard goes back to where it came from (⌃`). */
  onLeave: () => void;
  /** Pasted text that could run commands as it's pasted, held for a yes. */
  onUnsafePaste: (text: string) => void;
  /** Something went wrong in the background: said once, quietly. */
  onError: (why: string) => void;
  /** ⌘C didn't copy: said for a moment, as what you just did. */
  onCopyFailed: (why: string) => void;
  /** The pointer is over a link (⌘ held), or isn't. */
  onPointer: (cursor: string) => void;
}

/** What waits to go to the server, in order: inputs that go together, a paste, or a read of the
 *  selection's text (everything's with `all`), whose failure goes to its reader. */
type Sending =
  | { kind: 'inputs'; inputs: TerminalInput[] }
  | { kind: 'paste'; text: string; force: boolean }
  | { kind: 'read'; all: boolean; done: (text: string | null) => void; failed: (e: unknown) => void };

interface Measured extends Metrics {
  font: Font;
  /** Device pixels to the element's own CSS pixel: the window's ratio times its card's zoom. */
  dpr: number;
  /** Device pixels to a CSS pixel on the screen's scale, which rects and the pointer are on. */
  screenDpr: number;
}

/** The device pixels to the element's own CSS pixel, its card's zoom in it. */
function dprOf(el: HTMLElement): number {
  return (window.devicePixelRatio || 1) * scaleOf(el);
}

function measure(el: HTMLElement): Measured {
  const cs = getComputedStyle(el);
  const dpr = dprOf(el);
  const sizeCss = parseFloat(cs.fontSize) || 12;
  const lineCss = parseFloat(cs.lineHeight) || Math.round(sizeCss * 1.35);
  const font: Font = { family: cs.fontFamily, size: Math.round(sizeCss * dpr * 100) / 100 };
  const ctx = document.createElement('canvas').getContext('2d');
  let cellW = Math.round(sizeCss * 0.6 * dpr);
  let ascent = font.size * 0.8;
  let descent = font.size * 0.2;
  if (ctx) {
    ctx.font = `400 ${font.size}px ${font.family}`;
    const m = ctx.measureText('M');
    cellW = Math.max(1, Math.round(m.width));
    ascent = m.fontBoundingBoxAscent || m.actualBoundingBoxAscent || ascent;
    descent = m.fontBoundingBoxDescent || m.actualBoundingBoxDescent || descent;
  }
  const cellH = Math.max(1, Math.round(lineCss * dpr));
  const baseline = Math.round((cellH - (ascent + descent)) / 2 + ascent);
  return { font, dpr, screenDpr: window.devicePixelRatio || 1, cellW, cellH, baseline, line: Math.max(1, Math.round(dpr)) };
}

export class TerminalController {
  private grid: GridState = emptyGrid();
  private renderer: Renderer | null = null;
  private m: Measured | null = null;
  private cols = 0;
  private rows = 0;
  private queue: Sending[] = [];
  private sending = false;
  private drawPending = false;
  private focused = false;
  private blinkOn = true;
  private timers: number[] = [];
  private cleanups: (() => void)[] = [];
  private theme: TerminalTheme | null = null;
  private wheelRest = 0;
  private pressed: { x: number; y: number; link: string | null } | null = null;
  /** Where the pointer is while the left button's down in the terminal: a drag the terminal
   *  takes on past its edge (screen.rs `autoscroll`) until it hears the button let go. */
  private dragging: { x: number; y: number } | null = null;
  /** Whether the left button is down from a press the terminal took (a drag's, or a link's): not
   *  a ⌃-click's, which is the menu's, whose loop takes its release. */
  private leftDown = false;
  private stopped = false;

  constructor(
    readonly id: string,
    private readonly wrap: HTMLElement,
    private readonly canvas: HTMLCanvasElement,
    private readonly hooks: Hooks,
  ) {}

  start(): void {
    try {
      this.renderer = makeRenderer(this.canvas);
      // Which drew it, for whoever looks at the page (a browser check, the web inspector).
      this.canvas.dataset.renderer = this.renderer.kind;
    } catch (e) {
      this.hooks.onError(e instanceof Error ? e.message : String(e));
      return;
    }
    this.cleanups.push(
      onTerminalFrame((f) => {
        if (f.id !== this.id) return;
        const done = apply(this.grid, f);
        // A frame missed (the window was busy): the whole screen again.
        if (done === 'missed') this.watch();
        else this.redraw();
      }),
    );
    const observer = new ResizeObserver(() => this.fit());
    observer.observe(this.wrap);
    this.cleanups.push(() => observer.disconnect());
    // The font may still be loading: measure once it's in.
    void document.fonts?.ready.then(() => {
      if (!this.stopped) this.fit(true);
    });
    const scheme = window.matchMedia('(prefers-color-scheme: dark)');
    const recolor = () => this.sendTheme();
    scheme.addEventListener('change', recolor);
    const themeAttr = new MutationObserver(recolor);
    themeAttr.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme', 'class', 'style'] });
    this.cleanups.push(() => scheme.removeEventListener('change', recolor), () => themeAttr.disconnect());
    // Coming back to this window, it gives the terminal its size and colors again.
    this.cleanups.push(onKeysHere((has) => has && this.give()));
    this.fit(true);
    this.sendTheme();
    this.watch();
    this.timers.push(window.setInterval(() => this.watch(), WATCH_EVERY));
    this.timers.push(
      window.setInterval(() => {
        if (!this.focused || !this.grid.cursor?.blink) return;
        this.blinkOn = !this.blinkOn;
        this.redraw();
      }, BLINK_MS),
    );
  }

  stop(): void {
    // A drag the view goes away in the middle of (the drawer folded with the button down) is let
    // go of, or the terminal would scroll on through its scrollback.
    this.letGo();
    this.stopped = true;
    for (const c of this.cleanups) c();
    for (const t of this.timers) window.clearInterval(t);
    this.renderer?.dispose();
    void terminalWatch(this.id, false).catch(() => {
      // Closed already, or the server went: nothing is sent either way.
    });
  }

  private watch() {
    void terminalWatch(this.id, true).catch((e: unknown) => this.hooks.onError(String(e)));
  }

  private sendTheme() {
    const theme = themeOf();
    if (JSON.stringify(theme) === JSON.stringify(this.theme)) return;
    this.theme = theme;
    if (hasKeys()) void terminalTheme(this.id, theme).catch((e: unknown) => this.hooks.onError(String(e)));
  }

  /** Gives the server this window's size and colors for the terminal, as you come back to the
   *  window or to the terminal: another window that shows it may have given its own meanwhile. */
  give(): void {
    if (!hasKeys() || this.stopped) return;
    if (this.m && this.cols > 0) void terminalResize(this.id, { cols: this.cols, rows: this.rows, cellWidth: this.m.cellW, cellHeight: this.m.cellH }).catch((e: unknown) => this.hooks.onError(String(e)));
    if (this.theme) void terminalTheme(this.id, this.theme).catch((e: unknown) => this.hooks.onError(String(e)));
  }

  /** Sizes the grid to the room the terminal has, and tells the server when it changed. */
  fit(remeasure = false): void {
    if (!this.renderer) return;
    const was = this.m;
    const m = remeasure || !was || was.dpr !== dprOf(this.wrap) ? measure(this.wrap) : was;
    this.m = m;
    // Measured again (the font, or the pixel ratio a zoom changes): the cell and the font are
    // new even where the canvas comes out the same number of pixels.
    const measured = m !== was;
    const rect = this.wrap.getBoundingClientRect();
    const cols = Math.max(2, Math.floor((rect.width * m.screenDpr) / m.cellW));
    const rows = Math.max(1, Math.floor((rect.height * m.screenDpr) / m.cellH));
    const width = cols * m.cellW;
    const height = rows * m.cellH;
    // A canvas given a size, even the one it has, is wiped: only a new size is given, and it's
    // drawn again at once, before the page is painted, rather than on the next frame, so a
    // resize never shows it blank in between.
    if (measured || width !== this.canvas.width || height !== this.canvas.height) {
      this.canvas.style.width = `${width / m.dpr}px`;
      this.canvas.style.height = `${height / m.dpr}px`;
      this.renderer.resize(width, height, m.cellW, m.cellH, m.baseline, m.font);
      this.drawNow();
    }
    if (measured || cols !== this.cols || rows !== this.rows) {
      this.cols = cols;
      this.rows = rows;
      const size = { cols, rows, cellWidth: m.cellW, cellHeight: m.cellH };
      rememberSize(size);
      if (hasKeys()) void terminalResize(this.id, size).catch((e: unknown) => this.hooks.onError(String(e)));
    }
  }

  private redraw() {
    if (this.drawPending) return;
    this.drawPending = true;
    requestAnimationFrame(() => {
      this.drawPending = false;
      this.drawNow();
    });
  }

  private drawNow() {
    if (!this.renderer || !this.m || this.stopped) return;
    const colors = { selection: hexVar('--term-selection', 0xcddcf7), cursor: this.theme?.cursor ?? this.grid.fg };
    this.renderer.draw(buildScene(this.grid, this.m, colors, this.focused, this.blinkOn));
    // The terminal's own background behind and around the canvas: the part of a cell the grid
    // leaves at its edges, and the canvas itself if it's ever shown before it's drawn.
    // Only once a frame has said what it is; till then the theme's.
    if (this.grid.seq === 0) return;
    const bg = `#${this.grid.bg.toString(16).padStart(6, '0')}`;
    if (this.wrap.style.getPropertyValue('--term-shown-bg') !== bg) this.wrap.style.setProperty('--term-shown-bg', bg);
  }

  send(input: TerminalInput): void {
    const last = this.queue[this.queue.length - 1];
    if (last?.kind === 'inputs') last.inputs.push(input);
    else this.queue.push({ kind: 'inputs', inputs: [input] });
    this.flush();
  }

  /** Sends what's waiting, in the order it came: a run of inputs in one call, a paste in one of its
   *  own, never two calls at once. */
  private flush() {
    if (this.sending) return;
    const next = this.queue.shift();
    if (!next) return;
    this.sending = true;
    const sent =
      next.kind === 'inputs'
        ? terminalInput(this.id, next.inputs)
        : next.kind === 'paste'
          ? terminalPaste(this.id, next.text, next.force).then((pasted) => {
              if (!pasted) this.hooks.onUnsafePaste(next.text);
            })
          : (next.all ? terminalText(this.id) : terminalCopy(this.id)).then(next.done, next.failed);
    sent
      .catch((e: unknown) => this.hooks.onError(String(e)))
      .finally(() => {
        this.sending = false;
        this.flush();
      });
  }

  focus(on: boolean): void {
    this.focused = on;
    this.blinkOn = true;
    if (on) this.give();
    this.send({ kind: 'focus', on });
    this.redraw();
  }

  /** A key pressed or let go in the terminal; true when it was taken (and its default kept from
   *  happening). */
  key(e: KeyboardEvent, down: boolean): boolean {
    const route = routeKey(e, down);
    switch (route.to) {
      case 'terminal':
        // A key let go is only for programs that ask for releases; the server drops the rest.
        this.blinkOn = true;
        this.send(route.input);
        return true;
      case 'copy':
        if (down) void this.copy().catch((e: unknown) => this.hooks.onCopyFailed(errorText(e)));
        return true;
      case 'selectAll':
        if (down) this.send({ kind: 'select', all: true });
        return true;
      case 'paste':
        // The paste event that follows has the clipboard (`paste`).
        return false;
      case 'compose':
        return false;
      case 'app':
        if (down && chordPressed(TERMINAL_CHORD, e)) {
          this.hooks.onLeave();
          return true;
        }
        return false;
    }
  }

  /** The selection's text, or with `all` everything the terminal holds, scrollback included: as it
   *  is once what came before (a click, Select all) has reached the terminal. */
  read(all: boolean): Promise<string | null> {
    return new Promise((done, failed) => {
      this.queue.push({ kind: 'read', all, done, failed });
      this.flush();
    });
  }

  /** The selection's text for the terminal's own menu (TerminalView.tsx), once a drag still going
   *  has ended where it is, keeping what it selected: the menu's loop takes the buttons'
   *  releases, and the drag would go on from its old start at the next press after it. */
  readForMenu(): Promise<string | null> {
    this.pressed = null;
    this.letGo();
    return this.read(false);
  }

  /** Copies the selection, or with `all` everything the terminal holds; false when nothing's
   *  selected. It's called while the key or click is handled, which the clipboard needs, and
   *  hands it the text as it's read (clipboard.ts). */
  copy(all = false): Promise<boolean> {
    return copyText(this.read(all));
  }

  selectAll(): void {
    this.send({ kind: 'select', all: true });
  }

  /** A right-click goes to a program that takes the mouse, unless Shift is held. */
  takesRightClick(e: MouseEvent): boolean {
    return this.grid.mouse && !e.shiftKey;
  }

  /** Text pasted, with a yes to text that could run commands as it's pasted. */
  /** Text pasted, in its turn among what's typed: text that could run commands as it's pasted
   *  comes back to `onUnsafePaste` unpasted, and goes with `force` once you say so. */
  paste(text: string, force = false): void {
    if (!text) return;
    this.queue.push({ kind: 'paste', text, force });
    this.flush();
  }

  /** Text an input method or a dead key typed. */
  typed(text: string): void {
    if (text) this.send({ kind: 'text', text });
  }

  private at(e: MouseEvent): { x: number; y: number } {
    const r = this.canvas.getBoundingClientRect();
    const dpr = this.m?.screenDpr ?? 1;
    return { x: (e.clientX - r.left) * dpr, y: (e.clientY - r.top) * dpr };
  }

  private linkUnder(p: { x: number; y: number }): string | null {
    if (!this.m) return null;
    const col = Math.floor(p.x / this.m.cellW);
    const row = Math.floor(p.y / this.m.cellH);
    return linkAt(this.grid.lines[row] ?? [], this.grid.cols, col);
  }

  pointer(e: PointerEvent, how: 'down' | 'up' | 'move'): void {
    // A move that names the left button is its press or release while another is held (the
    // Pointer Events' chorded presses). WebKit takes the right button as held still after a
    // right-click's menu, whose loop took its release, so the next left press comes as a move,
    // and every move of its drag names the button too: the press is the first while the button
    // isn't down here. Not taken for one, the first drag after a menu selected nothing.
    const named = how === 'move' && e.button === 0 ? (e.buttons & 1) !== 0 : null;
    const action = named === true && !this.leftDown ? 'down' : named === false && this.leftDown ? 'up' : how;
    const p = this.at(e);
    const button = e.button === 0 ? 'left' : e.button === 1 ? 'middle' : e.button === 2 ? 'right' : undefined;
    // ⌘ and a click opens a link, as in Ghostty; the program doesn't get the click.
    const link = cmd(e) ? this.linkUnder(p) : null;
    if (action === 'move') this.hooks.onPointer(link ? 'pointer' : this.grid.mouse && !e.shiftKey ? 'default' : 'text');
    if (action === 'down') {
      // ⌃ and a click is macOS's right-click: it asks for the menu (TerminalView.tsx), and
      // isn't a press, which would clear the selection the menu is for. A program that takes
      // the mouse gets it as it is, as in Ghostty.
      if (contextPress(e) && !this.takesRightClick(e)) return;
      if (button === 'left') this.leftDown = true;
      this.pressed = { ...p, link };
      if (link) return;
    }
    if (action === 'up' && button === 'left') this.leftDown = false;
    if (action === 'up' && this.pressed?.link) {
      const { link: opened, x, y } = this.pressed;
      this.pressed = null;
      // A press that turned into a drag isn't a click on the link.
      if (Math.hypot(p.x - x, p.y - y) < 6) void openUrl(opened);
      return;
    }
    if (action === 'up') this.pressed = null;
    if (button === 'left' && action !== 'move') this.dragging = action === 'down' ? p : null;
    else if (action === 'move' && this.dragging) this.dragging = p;
    // Moves only matter while a button is held, or to a program that follows the pointer.
    if (action === 'move' && !e.buttons && !this.grid.mouse) return;
    if (button === 'right' && action !== 'move' && !(this.grid.mouse && !e.shiftKey)) return;
    this.send({ kind: 'mouse', action, button: action === 'move' ? undefined : button, x: p.x, y: p.y, mods: modsOf(e) });
  }

  /** The page lost the drag the left button began (the pointer cancelled, or the view going): the
   *  terminal is told the button went up where the pointer last was, as it would be. */
  letGo(): void {
    this.leftDown = false;
    const at = this.dragging;
    if (!at) return;
    this.dragging = null;
    this.send({ kind: 'mouse', action: 'up', button: 'left', x: at.x, y: at.y, mods: {} });
  }

  wheel(e: WheelEvent): void {
    if (!this.m) return;
    const rowCss = this.m.cellH / this.m.screenDpr;
    const rows = e.deltaMode === 1 ? e.deltaY : e.deltaMode === 2 ? e.deltaY * this.rows : e.deltaY / rowCss;
    this.wheelRest += rows;
    const whole = Math.trunc(this.wheelRest);
    if (!whole) return;
    this.wheelRest -= whole;
    const p = this.at(e);
    this.send({ kind: 'wheel', rows: whole, x: p.x, y: p.y, mods: modsOf(e) });
  }

  /** The view's place in the scrollback, for a scroll bar: rows above, shown, in all. */
  scroll(): GridState['scroll'] {
    return this.grid.scroll;
  }
}

function hexVar(name: string, fallback: number): number {
  const v = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  const m = /^#([0-9a-f]{6})$/i.exec(v);
  return m ? parseInt(m[1], 16) : fallback;
}
