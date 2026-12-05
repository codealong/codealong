// A custom section (the engine's `Content::Custom`): its writer's page, which the app serves at
// `codealong-dash://` (dashpage.rs) into a frame sandboxed to its scripts alone, with a policy of
// its own that lets it reach nothing. It's given its data and the app's colors as messages, and
// can ask the window (`window.codealong` in dashbridge.js) to open a web link in the browser, show
// a PR, session or todo, or put a prompt in the quick panel. Nothing a page asks is done until you
// say so in a dialog the window draws (DashboardsHost.tsx `PageAsked`): a page can't tell a click
// in it from a timer, so the only gesture that counts is yours, on the window's own button. While
// one ask is up a page's others are dropped, and after a Cancel it's not heard for a while. It
// says how tall it is, and the frame takes that height. A new page (new HTML) is a new frame
// (`pageVersion`, the key its host gives it); new data alone goes to the page as it is.

import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from 'react';
import { dashPageUrl } from '../../api';
import { useLatest } from '../../latest';
import type { DashSection, JsonValue } from '../../types';

/** The app's colors a page is given, by the names it reads them by, and the tones by theirs. */
const COLORS = ['--ink', '--ink-2', '--ink-3', '--ground', '--surface', '--surface-sunken', '--line', '--line-strong', '--chart-1', '--chart-2', '--chart-3', '--chart-4', '--chart-5', '--chart-6', '--font-sans', '--font-mono'];
const TONES: Record<string, string> = { '--good': '--pr-open', '--info': '--unread', '--warn': '--attn', '--bad': '--alert' };
const MIN_H = 60;
const MAX_H = 1600;
/** How long a page's asks go unheard after you turn one down. */
export const MUTED_MS = 10_000;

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

/** What a page asks the window to do, which waits on you. */
export type PageAsk = { ask: 'open'; url: string } | { ask: 'show'; ref: string } | { ask: 'start'; prompt: string };

/** What a page's message asks of the window, read with care: it's the page's to say. */
export function askOf(m: unknown): { ask: 'ready' } | { ask: 'height'; height: number } | PageAsk | null {
  if (!m || typeof m !== 'object' || (m as { codealong?: unknown }).codealong !== 1) return null;
  const x = m as Record<string, unknown>;
  if (x.ask === 'ready') return { ask: 'ready' };
  if (x.ask === 'height' && typeof x.height === 'number' && Number.isFinite(x.height)) return { ask: 'height', height: Math.min(MAX_H, Math.max(MIN_H, Math.round(x.height))) };
  if (x.ask === 'open' && typeof x.url === 'string' && /^https?:\/\/\S+$/.test(x.url)) return { ask: 'open', url: x.url };
  if (x.ask === 'show' && typeof x.ref === 'string' && /^(pr|session|todo):\S+$/.test(x.ref)) return { ask: 'show', ref: x.ref };
  if (x.ask === 'start' && typeof x.prompt === 'string' && x.prompt.trim()) return { ask: 'start', prompt: x.prompt.slice(0, 20_000) };
  return null;
}

/** Whether the window puts a page's ask to you now: not while one is up, nor while that page is
 *  muted after you turned one down. */
export function heardNow(asking: boolean, mutedUntil: number, now: number): boolean {
  return !asking && now >= mutedUntil;
}

/** A page's version, from its HTML: a write of new data alone leaves the page as it is. */
export function pageVersion(html: string): string {
  let h = 0x811c9dc5;
  for (let i = 0; i < html.length; i++) h = Math.imul(h ^ html.charCodeAt(i), 0x01000193);
  return (h >>> 0).toString(36);
}

/** The page of a custom section, for one version of its HTML (its host keys it by `pageVersion`,
 *  so a new page is a new frame, and nothing the old one says is taken for the new one's). */
export function CustomBody({ dashboard, s, html, data, now, onAsk }: { dashboard: string; s: DashSection; html: string; data: JsonValue; now: number; onAsk: (a: PageAsk) => void }) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [height, setHeight] = useState(160);
  const told = useRef('');
  const ready = useRef(false);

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
  const askNow = useLatest(onAsk);

  // Up as the frame is put in the page, which is when its page starts loading and may speak: a
  // passive effect comes a task later, and on a busy machine what the page said by then is lost.
  useLayoutEffect(() => {
    const onMessage = (e: MessageEvent) => {
      if (!frame.current || e.source !== frame.current.contentWindow) return;
      const m = askOf(e.data);
      if (!m) return;
      if (m.ask === 'ready') {
        ready.current = true;
        tellNow.current(true);
      } else if (m.ask === 'height') setHeight(m.height);
      else askNow.current(m);
    };
    window.addEventListener('message', onMessage);
    return () => window.removeEventListener('message', onMessage);
  }, [tellNow, askNow]);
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
      src={dashPageUrl(dashboard, s.id, pageVersion(html))}
      style={{ '--frame-h': `${height}px` } as CSSProperties}
    />
  );
}
