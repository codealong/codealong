// A custom section (the engine's `Content::Custom`): its writer's page, which the app serves at
// `codealong-dash://` (dashpage.rs) into a frame sandboxed to its scripts alone, with a policy of
// its own that lets it reach nothing. It's given its data and the app's colors as messages, and
// the window does the few things it asks (`window.codealong` in dashbridge.js): open a web link in
// the browser, show a PR, session or todo it names, put a prompt in the quick panel for you to
// read and send, each only just after you clicked in it (`askAllowed`). It says how tall it is,
// and the frame takes that height. The frame loads again only when the page's HTML changes: new
// data alone goes to the page as it is.

import { useEffect, useRef, useState, type CSSProperties } from 'react';
import { dashPageUrl } from '../../api';
import { useLatest } from '../../latest';
import type { DashSection, JsonValue } from '../../types';

/** The app's colors a page is given, by the names it reads them by, and the tones by theirs. */
const COLORS = ['--ink', '--ink-2', '--ink-3', '--ground', '--surface', '--surface-sunken', '--line', '--line-strong', '--chart-1', '--chart-2', '--chart-3', '--chart-4', '--chart-5', '--chart-6', '--font-sans', '--font-mono'];
const TONES: Record<string, string> = { '--good': '--pr-open', '--info': '--unread', '--warn': '--attn', '--bad': '--alert' };
const MIN_H = 60;
const MAX_H = 1600;
/** The least time between two things a page asks the window to do. */
const ASK_EVERY_MS = 1000;

/** The colors as the window has them now, and its scheme. */
export function themeNow(): { theme: Record<string, string>; scheme: string } {
  const css = getComputedStyle(document.documentElement);
  const theme: Record<string, string> = {};
  for (const name of COLORS) theme[name] = css.getPropertyValue(name).trim();
  for (const [name, from] of Object.entries(TONES)) theme[name] = css.getPropertyValue(from).trim();
  // The theme the window has: the one Settings picked (`data-theme`), else the system's. A page in
  // another scheme than the window's gets an opaque background in its frame.
  const picked = document.documentElement.dataset.theme;
  const scheme = picked === 'light' || picked === 'dark' ? picked : matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
  return { theme, scheme };
}

export interface CustomAsks {
  /** A web link, to open in the browser. */
  open: (url: string) => void;
  /** `pr:…`, `session:…` or `todo:…`, to show in Codealong. */
  show: (ref: string) => void;
  /** A prompt for the quick panel. */
  start: (prompt: string) => void;
}

/** What a page's message asks of the window, read with care: it's the page's to say. */
export function askOf(m: unknown): { ask: 'ready' } | { ask: 'height'; height: number } | { ask: 'open'; url: string } | { ask: 'show'; ref: string } | { ask: 'start'; prompt: string } | null {
  if (!m || typeof m !== 'object' || (m as { codealong?: unknown }).codealong !== 1) return null;
  const x = m as Record<string, unknown>;
  if (x.ask === 'ready') return { ask: 'ready' };
  if (x.ask === 'height' && typeof x.height === 'number' && Number.isFinite(x.height)) return { ask: 'height', height: Math.min(MAX_H, Math.max(MIN_H, Math.round(x.height))) };
  if (x.ask === 'open' && typeof x.url === 'string' && /^https?:\/\/\S+$/.test(x.url)) return { ask: 'open', url: x.url };
  if (x.ask === 'show' && typeof x.ref === 'string' && /^(pr|session|todo):\S+$/.test(x.ref)) return { ask: 'show', ref: x.ref };
  if (x.ask === 'start' && typeof x.prompt === 'string' && x.prompt.trim()) return { ask: 'start', prompt: x.prompt.slice(0, 20_000) };
  return null;
}

/** Whether the window does what a page asks now: only just after you clicked in it (the click's
 *  activation, which a frame passes to the window it's in, or else the click that took the
 *  keyboard into it, once), and not again within a second. A page that asks by itself, on a timer
 *  or in a loop, gets nothing. */
export function askAllowed(on: { active: boolean; armed: boolean }, last: number, now: number): boolean {
  return (on.active || on.armed) && now - last >= ASK_EVERY_MS;
}

/** A page's version, from its HTML: a write of new data alone leaves the page as it is. */
export function pageVersion(html: string): string {
  let h = 0x811c9dc5;
  for (let i = 0; i < html.length; i++) h = Math.imul(h ^ html.charCodeAt(i), 0x01000193);
  return (h >>> 0).toString(36);
}

export function CustomBody({ dashboard, s, html, data, now, asks }: { dashboard: string; s: DashSection; html: string; data: JsonValue; now: number; asks: CustomAsks }) {
  const frame = useRef<HTMLIFrameElement>(null);
  const src = dashPageUrl(dashboard, s.id, pageVersion(html));
  const [height, setHeight] = useState(160);
  const told = useRef('');
  const ready = useRef(false);
  const lastAsk = useRef(0);
  // A click that takes the keyboard into the frame arms one ask (the window loses the keyboard to
  // it as it does).
  const armed = useRef(false);

  // Tells the page its data and colors, when either changed since it was last told.
  const tell = (force = false) => {
    const win = frame.current?.contentWindow;
    if (!win || !ready.current) return;
    const { theme, scheme } = themeNow();
    const said = JSON.stringify([data, theme, scheme]);
    if (!force && said === told.current) return;
    told.current = said;
    win.postMessage({ codealong: 1, data, theme, scheme }, '*');
  };
  const tellNow = useLatest(tell);
  const asksNow = useLatest(asks);

  useEffect(() => {
    const onMessage = (e: MessageEvent) => {
      if (!frame.current || e.source !== frame.current.contentWindow) return;
      const m = askOf(e.data);
      if (!m) return;
      if (m.ask === 'ready') {
        ready.current = true;
        tellNow.current(true);
        return;
      }
      if (m.ask === 'height') return setHeight(m.height);
      // What reaches past the page (a browser tab, the quick panel) is done only as you use the
      // page, while its frame has the keyboard, and once a second at most: a page that asked on
      // its own, or in a loop, gets nothing.
      const active = (navigator as Navigator & { userActivation?: { isActive: boolean } }).userActivation?.isActive === true;
      if (!askAllowed({ active, armed: armed.current }, lastAsk.current, Date.now())) return;
      lastAsk.current = Date.now();
      armed.current = false;
      if (m.ask === 'open') asksNow.current.open(m.url);
      else if (m.ask === 'show') asksNow.current.show(m.ref);
      else asksNow.current.start(m.prompt);
    };
    const onBlur = () =>
      setTimeout(() => {
        if (frame.current && document.activeElement === frame.current) armed.current = true;
      }, 0);
    window.addEventListener('message', onMessage);
    window.addEventListener('blur', onBlur);
    return () => {
      window.removeEventListener('message', onMessage);
      window.removeEventListener('blur', onBlur);
    };
  }, [tellNow, asksNow]);
  // A new page is told nothing until it says it's ready: the one going away isn't it.
  useEffect(() => {
    ready.current = false;
    told.current = '';
  }, [src]);
  // Its data when a new version is written, and the colors when the theme changes (checked as
  // the window's clock ticks).
  useEffect(() => tellNow.current(), [data, now, tellNow]);

  return (
    <iframe
      ref={frame}
      className="ca-dash-frame"
      title={s.title}
      sandbox="allow-scripts"
      referrerPolicy="no-referrer"
      src={src}
      style={{ '--frame-h': `${height}px` } as CSSProperties}
    />
  );
}
