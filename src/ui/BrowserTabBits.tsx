// The browser tabs a session is working in or opened (`Session.browserTabs`: Chrome tabs driven
// through Claude in Chrome), in its header: a chip each among its links, the active tab first,
// the first few and then a "+N" as its PRs and artifacts are (SessionHeader.tsx). Clicking a chip
// focuses the live tab in Chrome (or reopens its page in that profile once closed). A right-click
// on a web tab offers every browser profile and Copy link (menus.ts `showLinkMenu`), as an
// artifact chip does. On a linked device, loopback URLs (`localhost`, `127.0.0.1`, `[::1]`) stay
// display-only so clicking never opens an unrelated local server on this Mac.

import { useState } from 'react';
import { openUrl } from '../api';
import { agoPhrase } from '../format';
import { showLinkMenu } from '../menus';
import type { BrowserTab, TabBrowser } from '../types';
import { Chip, cx, Icon } from './primitives';

const BROWSER_NAME: Record<TabBrowser, string> = {
  chrome: 'Chrome',
};

const BROWSER_ICON: Record<TabBrowser, string> = {
  chrome: 'brand-chrome',
};

const isWeb = (url: string) => url.startsWith('https://') || url.startsWith('http://');

/** True for loopback addresses (`localhost`, `*.localhost`, `127.x.x.x`, `[::1]`, `0.0.0.0`) that
 *  refer to the session's own machine and must not be opened locally from another device. */
export function isLoopbackUrl(url: string): boolean {
  try {
    const host = new URL(url).hostname.toLowerCase();
    return host === 'localhost' || host.endsWith('.localhost') || host === '::1' || host === '[::1]' || host === '0.0.0.0' || host.startsWith('127.');
  } catch {
    return false;
  }
}

/** Stable 3-part open target for a session's linked tab (`s|<key>|tab:id:<id>` or
 *  `s|<key>|tab:url:<encoded>`), safe across tab reorderings and archive lookups. */
export function tabTarget(sessionKey: string, t: BrowserTab): string {
  return t.tabId ? `s|${sessionKey}|tab:id:${t.tabId}` : `s|${sessionKey}|tab:url:${encodeURIComponent(t.url)}`;
}

/** Short readable host/path fallback when a tab has no title (or only "New Tab"). */
function shortAddress(url: string): string {
  const clean = url.replace(/^[a-z][a-z0-9+.-]*:\/\//i, '').replace(/^www\./i, '').replace(/\/$/, '');
  return clean || url;
}

/** What a tab chip shows: its page title, falling back to its address. */
export function tabLabel(t: BrowserTab): string {
  const title = t.title.trim();
  if (title && title !== 'New Tab') return title;
  return shortAddress(t.url) || title || 'Browser tab';
}

/** What a tab chip's tooltip says on hover: title, full URL on its own line, browser/profile
 *  (phrased honestly as last reported since a manual browser close leaves no transcript entry),
 *  and when last used. */
export function tabWords(t: BrowserTab, now: number, remote = false): string {
  const browser = BROWSER_NAME[t.browser] ?? 'Browser';
  const where = t.profile ? `${browser} (${t.profile})` : browser;
  const label = tabLabel(t);
  const url = t.url.trim();
  const localOnly = remote && isLoopbackUrl(url);
  const state = localOnly ? `Local to that device · ${where}` : t.open ? `Last reported open in ${where}` : `Closed · ${where}`;
  const meta = [state, t.at ? agoPhrase(t.at, now) : null].filter(Boolean).join(' · ');
  const lines = [url && label !== url ? label : null, url || label, meta].filter(Boolean);
  return lines.join('\n');
}

/** One-line label + URL for the "+N" overflow button's hover tooltip. */
export function tabOverflowLine(t: BrowserTab): string {
  const label = tabLabel(t);
  const url = t.url.trim();
  return url && label !== url ? `${label} — ${url}` : label;
}

/** What clicking a tab chip does, for `Chip`'s tooltip suffix. */
function tabDoes(t: BrowserTab, remote: boolean): string {
  if (remote) return 'open it in the browser';
  const browser = BROWSER_NAME[t.browser] ?? 'Browser';
  const where = t.profile ? `${browser} (${t.profile})` : browser;
  return t.open ? `show or reopen this tab in ${where}` : `reopen it in ${where}`;
}

/** A linked browser tab among a session header's links. On this machine a click focuses the tab
 *  in its browser (or reopens it in its profile); on a remote device a public web tab opens
 *  locally while loopback URLs remain display-only. */
export function BrowserTabChip({ tab: t, now, remote, onOpen }: { tab: BrowserTab; now: number; remote: boolean; onOpen: () => void }) {
  const [why, setWhy] = useState<string | null>(null);
  const web = isWeb(t.url);
  const remoteBlocked = remote && (!web || isLoopbackUrl(t.url));
  const act = () => {
    setWhy(null);
    if (remote) {
      if (web && !isLoopbackUrl(t.url)) void openUrl(t.url).catch(() => {});
      return;
    }
    onOpen();
  };
  const menu =
    web && !remoteBlocked
      ? () => {
          setWhy(null);
          showLinkMenu(t.url, { error: setWhy, info: () => {} });
        }
      : undefined;
  return (
    <>
      <Chip
        className={cx('ca-tabchip', t.open ? 'is-open' : 'is-closed')}
        title={tabWords(t, now, remote)}
        does={remoteBlocked ? undefined : tabDoes(t, remote)}
        act={remoteBlocked ? undefined : act}
        onMenu={menu}
      >
        <Icon name={BROWSER_ICON[t.browser] ?? 'world'} size={12} />
        <span className="ca-tabchip-title">{tabLabel(t)}</span>
        {t.profile && <span className="ca-tabchip-profile">{t.profile}</span>}
      </Chip>
      {why && (
        <span className="ca-tabchip-why" role="status">
          {why}
        </span>
      )}
    </>
  );
}
