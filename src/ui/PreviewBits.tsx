// A worktree's app: a chip on its row that opens it, a section in its panel, and the dialog that
// sets its URL and Chrome profile. The engine finds the server behind it (previews.rs): a
// process listening on a port whose folder is in the worktree.

import { useEffect, useState } from 'react';
import { getConfig, setPreview } from '../api';
import { absolute, duration } from '../format';
import type { BrowserKind, ChromeProfile, Lane, Preview } from '../types';
import { Button, Chip, cx, Dialog, Icon } from './primitives';
import { errorText } from '../report';

/** A URL as rows show it: `feature.app.test`, `localhost:5173/admin`. */
export function previewHost(url: string): string {
  return url.replace(/^[a-z][a-z0-9+.-]*:\/\//i, '').replace(/\/$/, '');
}

/** Whether it runs, in a sentence: its chip's tooltip. */
export function previewState(p: Preview, now: number): string {
  const s = p.server;
  if (!s) return p.port != null ? `Not running: nothing in this worktree listens on port ${p.port}.` : 'Not running: nothing in this worktree’s folder serves it.';
  return `Running: ${s.name} on port ${s.port}, for ${duration(s.startedAt, now)}.`;
}

/** Display name of a Chromium browser (`chrome` -> Chrome, `aside` -> Aside). */
export function browserWord(browser?: BrowserKind): string {
  return browser === 'aside' ? 'Aside' : 'Chrome';
}

/** Splits an optional `aside:` / `chrome:` prefix from a browser profile setting. */
export function parseBrowserWanted(wanted: string): { browser: BrowserKind | null; query: string } {
  const trimmed = wanted.trim();
  const lower = trimmed.toLowerCase();
  if (lower.startsWith('aside:')) return { browser: 'aside', query: trimmed.slice(6).trim() };
  if (lower.startsWith('chrome:')) return { browser: 'chrome', query: trimmed.slice(7).trim() };
  return { browser: null, query: trimmed };
}

/** Where it opens, in a sentence, when that's a browser profile. */
function profileNote(p: Preview): string {
  if (!p.chromeProfile) return '';
  const { browser, query } = parseBrowserWanted(p.chromeProfile);
  return ` Opens in ${browserWord(browser ?? 'chrome')}’s ${query} profile.`;
}

/** The profile a setting names, as the engine finds it (chrome.rs): an `aside:` or `chrome:`
 *  prefix scopes to that browser; bare names check Chrome first for backwards compatibility, then
 *  Aside. Matches by id, name, account email, or folder, ignoring case. */
export function findChromeProfile(profiles: ChromeProfile[], wanted: string): ChromeProfile | undefined {
  const { browser, query } = parseBrowserWanted(wanted);
  const w = query.toLowerCase();
  if (!w) return undefined;
  const full = wanted.trim().toLowerCase();
  const inBrowser = (kind: BrowserKind) => {
    const sub = profiles.filter((p) => (p.browser ?? 'chrome') === kind);
    return (
      sub.find((p) => p.id.toLowerCase() === full) ??
      sub.find((p) => p.name.toLowerCase() === w) ??
      sub.find((p) => p.email?.toLowerCase() === w) ??
      sub.find((p) => p.dir.toLowerCase() === w)
    );
  };
  if (browser) return inBrowser(browser);
  return inBrowser('chrome') ?? inBrowser('aside');
}

/** Short label for a configured browser profile (`Aside · Work`, `Chrome · Work`). */
export function browserProfileLabel(wanted: string, profiles?: ChromeProfile[]): string {
  const matched = profiles ? findChromeProfile(profiles, wanted) : undefined;
  if (matched) return `${browserWord(matched.browser)} · ${matched.name}`;
  const { browser, query } = parseBrowserWanted(wanted);
  return `${browserWord(browser ?? 'chrome')} · ${query}`;
}

/** A select over Chrome and Aside Browser profiles, with none first (`''`). When both browsers
 *  have profiles, groups them under `<optgroup>` headers in the order received (`[apps] browser`
 *  first). A value neither browser lists stays, so a hand-edited setting shows as written. */
export function ChromeProfileSelect({ value, profiles, none, onChange }: { value: string; profiles: ChromeProfile[]; none: string; onChange: (id: string) => void }) {
  const known = findChromeProfile(profiles, value);
  const shown = known ? known.id : value;
  const groups: { browser: BrowserKind; list: ChromeProfile[] }[] = [];
  for (const p of profiles) {
    const browser = p.browser ?? 'chrome';
    let group = groups.find((g) => g.browser === browser);
    if (!group) {
      group = { browser, list: [] };
      groups.push(group);
    }
    group.list.push(p);
  }
  const optionOf = (p: ChromeProfile) => (
    <option key={`${p.browser ?? 'chrome'}:${p.dir}`} value={p.id}>
      {p.email && p.email !== p.name ? `${p.name} · ${p.email}` : p.name}
    </option>
  );
  const missingWord = browserWord(parseBrowserWanted(value).browser ?? 'chrome');
  return (
    <div className="ca-start-select ca-settings-select">
      <select value={shown} onChange={(e) => e.target.value !== shown && onChange(e.target.value)}>
        <option value="">{none}</option>
        {groups.length > 1
          ? groups.map((g) => (
              <optgroup key={g.browser} label={browserWord(g.browser)}>
                {g.list.map(optionOf)}
              </optgroup>
            ))
          : profiles.map(optionOf)}
        {value && !known && <option value={value}>{value} ({missingWord} has no such profile)</option>}
      </select>
      <Icon name="chevron-down" size={12} />
    </div>
  );
}

/** A worktree's app, wherever it shows (its row, a session's header, its panel): one chip that
 *  says where it opens and, by its color, whether it runs: green while a server in the worktree
 *  serves it, outlined when nothing does. On a list's row a double-click opens it, as a click
 *  selects the row; elsewhere a click does. `bare` is the globe alone, where the worktree's name
 *  beside it says whose app it is; its address is in the tooltip. */
export function PreviewChip({ preview: p, now, onOpen, inRow = false, bare = false }: { preview: Preview | undefined; now: number; onOpen: () => void; inRow?: boolean; bare?: boolean }) {
  if (!p) return null;
  return (
    <Chip className={cx('ca-previewchip', p.server ? 'is-up' : 'is-down', bare && 'is-bare')} title={`${p.url}. ${previewState(p, now)}${profileNote(p)} ${inRow ? 'Double-click' : 'Click'} to open it.`} act={onOpen} inRow={inRow}>
      <Icon name="world" size={12} />
      {!bare && <span className="ca-previewchip-host">{previewHost(p.url)}</span>}
    </Chip>
  );
}

/** The worktree's app in its panel: where it opens, what serves it, and who started that. */
export function PreviewSection({ lane, now, onOpen, onEdit }: { lane: Lane; now: number; onOpen: () => void; onEdit: () => void }) {
  const p = lane.preview;
  if (!p) return null;
  const s = p.server;
  const by = s?.session ? lane.sessions.find((x) => x.key === s.session) : undefined;
  return (
    <section className="ca-insp-sec">
      <h4 className="ca-label">Preview</h4>
      <dl className="ca-kv">
        <dt>Opens at</dt>
        <dd>
          <button type="button" className="ca-preview-url" title={`Open ${p.url}`} onClick={onOpen}>
            {previewHost(p.url)}
          </button>
          {!p.set && <span className="ca-meta"> · found</span>}
        </dd>
        {p.chromeProfile && (
          <>
            <dt>Browser</dt>
            <dd>
              {browserProfileLabel(p.chromeProfile)}
              <span className="ca-meta"> · {p.chromeProfileSet ? 'this worktree’s' : `${lane.project}’s`}</span>
            </dd>
          </>
        )}
        <dt>Server</dt>
        <dd className={s ? 'ca-preview-up' : 'ca-preview-down'}>
          {s ? (
            <>
              <span className="ca-code">{s.name}</span> on port {s.port}, pid {s.pid}
            </>
          ) : p.port != null ? (
            `Not running · port ${p.port}`
          ) : (
            'Not running'
          )}
        </dd>
        {s && (
          <>
            <dt>Up for</dt>
            <dd title={`Started ${absolute(s.startedAt)}`}>{duration(s.startedAt, now)}</dd>
          </>
        )}
        {s?.title && (
          <>
            <dt>Page</dt>
            <dd>{s.title}</dd>
          </>
        )}
        {by && (
          <>
            <dt>Started by</dt>
            <dd title={by.title}>
              {by.account} · {by.title}
            </dd>
          </>
        )}
      </dl>
      <div className="ca-preview-actions">
        <Button variant="ghost" size="sm" icon="world" onClick={onOpen}>
          Open
        </Button>
        <Button variant="ghost" size="sm" onClick={onEdit}>
          {p.set ? 'Change URL…' : 'Set URL…'}
        </Button>
      </div>
    </section>
  );
}

/** Sets where a worktree's app opens, which of its servers is the app, and the Chrome profile
 *  it opens in. */
export function PreviewDialog({ lane, onClose }: { lane: Lane; onClose: () => void }) {
  const p = lane.preview;
  const [url, setUrl] = useState(p?.set ? p.url : '');
  const [port, setPort] = useState(p?.port != null ? String(p.port) : '');
  // '' opens it in the project's profile, or the default browser when the project has none.
  const [profile, setProfile] = useState(p?.chromeProfileSet ? (p.chromeProfile ?? '') : '');
  const [chrome, setChrome] = useState<{ profiles: ChromeProfile[]; project: string | null } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    let live = true;
    getConfig()
      .then((v) => live && setChrome({ profiles: v.chromeProfiles ?? [], project: v.config.projects.find((x) => x.name === lane.project)?.chrome_profile ?? null }))
      .catch(() => live && setChrome({ profiles: [], project: null }));
    return () => {
      live = false;
    };
  }, [lane.project]);

  const save = async (clear: boolean) => {
    const n = port.trim() === '' ? null : Number(port.trim());
    if (!clear) {
      if (url.trim() === '') return setError('Give the URL the worktree’s app opens at.');
      if (n !== null && !(Number.isInteger(n) && n > 0 && n < 65536)) return setError('A port is a whole number from 1 to 65535.');
    }
    setSaving(true);
    setError(null);
    try {
      await setPreview(lane.id, clear ? null : url.trim(), clear ? null : n, clear || !profile ? null : profile);
      onClose();
    } catch (e) {
      setError(errorText(e));
      setSaving(false);
    }
  };

  return (
    <Dialog
      className="ca-previewdlg"
      title="Preview URL"
      lede={`Where ${lane.callsign}’s app opens in the browser. Its row shows whether a server in the worktree’s folder is running it.`}
      busy={saving}
      onClose={onClose}
      onSubmit={() => void save(false)}
      aside={
        <span>
          {p?.set && (
            <Button variant="ghost" size="sm" onClick={() => void save(true)} disabled={saving}>
              Clear URL
            </Button>
          )}
        </span>
      }
      foot={
        <>
          <Button variant="ghost" size="sm" onClick={onClose} disabled={saving}>
            Cancel
          </Button>
          <Button variant="primary" size="sm" type="submit" disabled={saving}>
            {saving ? 'Saving…' : 'Save'}
          </Button>
        </>
      }
    >
      <div className="ca-dialog-body">
        <label className="ca-field">
          <span>URL</span>
          <input value={url} autoFocus spellCheck={false} autoCapitalize="off" autoCorrect="off" placeholder="https://feature.app.test or localhost:5173" onChange={(e) => setUrl(e.target.value)} />
          <small>Without a scheme, localhost takes http and other names https.</small>
        </label>
        <label className="ca-field ca-previewdlg-port">
          <span>Port (optional)</span>
          <input value={port} inputMode="numeric" spellCheck={false} placeholder={p?.server ? String(p.server.port) : '5173'} onChange={(e) => setPort(e.target.value)} />
          <small>Which of the worktree’s servers runs the app. Leave it empty to use the one that serves a page, or the port a localhost URL names.</small>
        </label>
        {chrome && (chrome.profiles.length > 0 || profile || chrome.project) && (
          <label className="ca-field">
            <span>Browser profile</span>
            <ChromeProfileSelect value={profile} profiles={chrome.profiles} none={chrome.project ? `${lane.project}’s: ${browserProfileLabel(chrome.project, chrome.profiles)}` : 'None: the default browser'} onChange={setProfile} />
            <small>Opens it where that profile’s sign-in and cookies are. A project’s profile, for all its worktrees, is set in Settings › Projects.</small>
          </label>
        )}
        {error && (
          <p className="ca-form-error" role="alert">
            {error}
          </p>
        )}
      </div>
    </Dialog>
  );
}
