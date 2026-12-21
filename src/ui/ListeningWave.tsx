// The wave under a listening strip's captions (Listening.tsx): what's being said now, and the
// second before. What's heard is a column of dots standing as tall as the louder of you and
// everyone else is, in the color the transcript says each in (blue for you, the green of hearing
// for them); the latest stands by the buttons in the middle and moves out both ways, fading, as
// the next comes (listening.ts `waveAcross`). A line of dots lies along its middle while nothing
// is heard (asked 2026-12-21: not a history that scrolls).
//
// It's drawn on a canvas outside React, for as long as a meeting lasts, so it's kept cheap:
//
// - the field of unlit dots, most of them, is drawn once and copied under each frame;
// - the lit ones are drawn a color and a strength at a time (`BRIGHTNESSES`), not one by one;
// - the colors and where the buttons are, which cost the page a layout to ask, are read as the
//   strip changes size and once a second, not every frame;
// - and it draws thirty frames a second while it moves, and none while it lies flat or the window
//   is hidden.
//
// Asked for less motion, it swells in place as each column comes, and nothing slides.

import { useEffect, useRef } from 'react';
import { onHearingLevel } from '../api';
import { dotLit, WAVE_KEPT, WAVE_TICK_MS, waveAcross, waveColumn, waveEased, waveWith, type WaveColumn } from '../listening';

/** The dots: their pitch and their radius. */
const DOT_PITCH = 5;
const DOT_R = 1.1;
/** The least time between two frames: thirty a second, with room for a display's own beat. */
const FRAME_MS = 30;
/** How many strengths a lit dot is drawn at: as many as the eye tells apart in one this small. */
const BRIGHTNESSES = 16;
/** Colors and the buttons' place are read again after this many columns. */
const READ_EVERY = 1000 / WAVE_TICK_MS;

/** How far the strip's buttons reach out from the middle of the wave, in pixels, and a little
 *  more, so the wave starts out from beside them. */
function buttonsReach(el: HTMLCanvasElement): number {
  const box = el.getBoundingClientRect();
  const mid = box.left + box.width / 2;
  let reach = 0;
  for (const b of el.parentElement?.querySelectorAll('.ca-live-btn') ?? []) {
    const r = b.getBoundingClientRect();
    reach = Math.max(reach, Math.abs(r.left - mid), Math.abs(r.right - mid));
  }
  return reach > 0 ? reach + DOT_PITCH : 0;
}

function addDot(ctx: CanvasRenderingContext2D, x: number, y: number) {
  ctx.moveTo(x + DOT_R, y);
  ctx.arc(x, y, DOT_R, 0, Math.PI * 2);
}

/** Draws the wave on `el`. `read` takes the colors, the size and the buttons' place as they are
 *  now, and draws the field again when any of what it's made of changed. */
function painter(el: HTMLCanvasElement) {
  const ctx = el.getContext('2d');
  const field = document.createElement('canvas');
  let made = '';
  let dpr = 1;
  let [w, h, mid, rows, across, left, hole] = [0, 0, 0, 0, 0, 0, 0];
  let [yours, theirs] = ['', ''];

  const read = () => {
    const style = getComputedStyle(el);
    const line = style.getPropertyValue('--line').trim();
    theirs = style.getPropertyValue('--hearing-solid').trim();
    yours = style.getPropertyValue('--unread').trim();
    dpr = window.devicePixelRatio || 1;
    [w, h] = [el.clientWidth, el.clientHeight];
    hole = buttonsReach(el) / DOT_PITCH;
    mid = Math.round(h / 2);
    rows = Math.max(0, Math.floor((h / 2 - DOT_R - 1) / DOT_PITCH));
    across = Math.floor(w / DOT_PITCH);
    // The dots centered on the strip, as the buttons are.
    left = (w - across * DOT_PITCH) / 2 + DOT_PITCH / 2;
    const of = [w, h, dpr, line].join();
    if (of === made) return;
    made = of;
    for (const c of [el, field]) {
      c.width = Math.round(w * dpr);
      c.height = Math.round(h * dpr);
    }
    const under = field.getContext('2d');
    if (!under) return;
    under.scale(dpr, dpr);
    under.fillStyle = line;
    under.beginPath();
    for (let i = 0; i < across; i++) for (let a = 1; a <= rows; a++) for (const side of [-a, a]) addDot(under, left + i * DOT_PITCH, mid + side * DOT_PITCH);
    under.fill();
  };

  const draw = (wave: readonly WaveColumn[]) => {
    if (!ctx || !field.width || !field.height) return;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.globalAlpha = 1;
    ctx.clearRect(0, 0, el.width, el.height);
    ctx.drawImage(field, 0, 0);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    // Each lit dot's place, by its color (yours first) and how bright it is.
    const lit: number[][] = Array.from({ length: 2 * (BRIGHTNESSES + 1) }, () => []);
    const light = (mine: boolean, alpha: number, x: number, y: number) => {
      const step = Math.round(alpha * BRIGHTNESSES);
      if (step > 0) lit[(mine ? 0 : BRIGHTNESSES + 1) + step].push(x, y);
    };
    wave.forEach((col, i) => {
      const x = left + i * DOT_PITCH;
      // The middle row is the line the wave stands on, faint until something's heard; the lit
      // dots thin out towards its tips, the one at its tip lit only as far as the column reaches.
      light(col.mine, 0.45 + 0.55 * dotLit(col.height, rows, 1), x, mid);
      for (let a = 1; a <= rows; a++) {
        const reached = dotLit(col.height, rows, a);
        if (reached === 0) break;
        const alpha = reached * (1 - (0.55 * a) / (rows + 1));
        light(col.mine, alpha, x, mid - a * DOT_PITCH);
        light(col.mine, alpha, x, mid + a * DOT_PITCH);
      }
    });
    lit.forEach((at, i) => {
      if (!at.length) return;
      ctx.fillStyle = i <= BRIGHTNESSES ? yours : theirs;
      ctx.globalAlpha = (i % (BRIGHTNESSES + 1)) / BRIGHTNESSES;
      ctx.beginPath();
      for (let k = 0; k < at.length; k += 2) addDot(ctx, at[k], at[k + 1]);
      ctx.fill();
    });
  };

  return {
    read,
    /** The wave as it stands, `phase` of the way to the next column. */
    draw: (columns: readonly WaveColumn[], phase: number) => draw(waveAcross(columns, across, phase, hole)),
  };
}

export function Wave({ session }: { session: string }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const el = canvas.current;
    if (!el) return;
    const heard = new Map<string, { level: number; at: number }>();
    const paint = painter(el);
    const less = window.matchMedia?.('(prefers-reduced-motion: reduce)');
    let columns: WaveColumn[] = [];
    let [tickedAt, drawnAt, frame, ticks] = [0, 0, 0, 0];
    const off = onHearingLevel((l) => {
      if (l.session === session) heard.set(l.who, { level: l.level, at: Date.now() });
    });
    const flat = () => columns.every((c) => c.height === 0);
    const draw = () => {
      // Without sliding, the whole of it stands as tall as what's heard now.
      if (less?.matches) paint.draw(columns.map(() => columns[columns.length - 1]), 1);
      else paint.draw(columns, Math.min(1, (performance.now() - tickedAt) / WAVE_TICK_MS));
    };
    const animate = (now: number) => {
      frame = 0;
      if (document.hidden) return;
      const still = flat() || !!less?.matches;
      if (still || now - drawnAt >= FRAME_MS) {
        drawnAt = now;
        draw();
      }
      if (!still) frame = requestAnimationFrame(animate);
    };
    const moving = () => {
      if (!frame && !document.hidden) frame = requestAnimationFrame(animate);
    };
    const fresh = () => {
      paint.read();
      draw();
    };
    fresh();
    const tick = window.setInterval(() => {
      const next = waveColumn(heard, Date.now());
      const was = flat();
      // Quiet on quiet changes nothing: a strip left listening to silence costs nothing.
      if (next.height === 0 && was) return;
      columns = waveWith(columns, waveEased(columns[columns.length - 1], next), WAVE_KEPT + 1);
      tickedAt = performance.now();
      if (!document.hidden && (was || ++ticks % READ_EVERY === 0)) paint.read();
      moving();
    }, WAVE_TICK_MS);
    const sized = new ResizeObserver(fresh);
    sized.observe(el);
    // Hidden, it keeps count but doesn't draw: shown again, it draws where things stand, which a
    // quiet that began while it was hidden wouldn't make it do.
    const shown = () => {
      if (document.hidden) return;
      fresh();
      moving();
    };
    document.addEventListener('visibilitychange', shown);
    return () => {
      off();
      window.clearInterval(tick);
      cancelAnimationFrame(frame);
      sized.disconnect();
      document.removeEventListener('visibilitychange', shown);
    };
  }, [session]);
  return <canvas ref={canvas} className="ca-live-wave" aria-hidden="true" />;
}
