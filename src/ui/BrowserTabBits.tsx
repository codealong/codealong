// The browser tabs a session is working in or opened (`Session.browserTabs`: Chrome tabs driven
// through Claude in Chrome), in its header: a chip each among its links, the active tab first,
// the first few and then a "+N" as its PRs and artifacts are (SessionHeader.tsx). Clicking a chip
// focuses the live tab in Chrome (or reopens its page in that profile once closed). A right-click
// on a web tab offers every browser profile and Copy link (menus.ts `showLinkMenu`), as an
// artifact chip does.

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

/** What a tab chip's tooltip says on hover: title, full URL on its own line, browser/profile,
 *  and when last used. */
export function tabWords(t: BrowserTab, now: number): string {
  const browser = BROWSER_NAME[t.browser] ?? 'Browser';
  const where = t.profile ? `${browser} (${t.profile})` : browser;
  const label = tabLabel(t);
  const url = t.url.trim();
  const state = t.open ? `Open in ${where}` : `Closed · ${where}`;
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
  return t.open ? `show this tab in ${where}` : `reopen it in ${where}`;
}

/** A linked browser tab among a session header's links. On this machine a click focuses the tab
 *  in its browser (or reopens it in its profile); on a remote device a web tab opens locally. */
export function BrowserTabChip({ tab: t, now, remote, onOpen }: { tab: BrowserTab; now: number; remote: boolean; onOpen: () => void }) {
  const [why, setWhy] = useState<string | null>(null);
  const web = isWeb(t.url);
  const act = () => {
    setWhy(null);
    if (remote) {
      if (web) void openUrl(t.url).catch(() => {});
      return;
    }
    onOpen();
  };
  const menu = web
    ? () => {
        setWhy(null);
        showLinkMenu(t.url, { error: setWhy, info: () => {} });
      }
    : undefined;
  return (
    <>
      <Chip
        className={cx('ca-tabchip', t.open ? 'is-open' : 'is-closed')}
        title={tabWords(t, now)}
        does={remote && !web ? undefined : tabDoes(t, remote)}
        act={remote && !web ? undefined : act}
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
