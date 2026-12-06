// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import { beingRead, noteSide, showSides } from '../side';
import type { Glance, PrItem, SideKept, TranscriptItem } from '../types';
import { Markdown } from './Markdown';
import { CodealongCard, PeerCard, peerLine } from './MessageCard';
import { usePrLinks } from './PrLink';

let seq = 0;
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
const nextKey = () => `claude:test:msgcard-side-${++seq}`;
const roots: Root[] = [];
const opened: string[] = [];

function mountCard(sessionKey: string, item: TranscriptItem, at: number) {
  opened.push(sessionKey);
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  roots.push(root);
  act(() => root.render(createElement(PeerCard, { item, at, now: at + 60_000, sessionKey, children: createElement('div', { className: 'ca-thread-said' }, item.text) })));
  return host;
}

const peerItem = (extra: Partial<TranscriptItem> = {}): TranscriptItem => ({
  at: 2000,
  kind: 'peer',
  text: 'Reap the Chrome helpers.',
  from: 'Side conversation',
  failed: false,
  cursor: 10,
  n: 0,
  ...extra,
});

afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  for (const key of opened.splice(0)) {
    act(() => {
      showSides(key, null);
      noteSide({ id: 'clear', key, turns: [], running: false, ended: true });
    });
  }
  document.body.innerHTML = '';
});

describe('PeerCard side conversation link', () => {
  it('links From “Side conversation” to its kept side conversation by fromSide and opens it on click', async () => {
    const key = nextKey();
    const kept: SideKept = { id: 'side-1', key, title: '', startedAt: 1000, lastAt: 1500, turns: [{ question: 'Why is the load high?', answer: 'Chrome helpers.', done: true }] };
    engine.answer('side_get', () => null);
    engine.answer('side_past', () => [kept]);
    const host = mountCard(key, peerItem({ fromSide: 'side-1' }), 2000);
    await act(async () => {
      await settle();
    });
    const link = host.querySelector<HTMLButtonElement>('button.ca-sidelink');
    expect(link?.textContent).toBe('Side conversation');
    expect(link?.title).toContain('Why is the load high?');
    act(() => link?.click());
    expect(beingRead(key)).toBe('side-1');
  });

  it('links older side messages without fromSide to the side conversation active then', async () => {
    const key = nextKey();
    const older: SideKept = { id: 'side-old', key, title: '', startedAt: 1000, lastAt: 1200, turns: [{ question: 'Earlier question', answer: 'Done.', done: true }] };
    const newer: SideKept = { id: 'side-new', key, title: '', startedAt: 3000, lastAt: 3200, turns: [{ question: 'Later question', answer: 'Done.', done: true }] };
    engine.answer('side_get', () => null);
    engine.answer('side_past', () => [newer, older]);
    const host = mountCard(key, peerItem({ fromSide: undefined }), 1500);
    await act(async () => {
      await settle();
    });
    const link = host.querySelector<HTMLButtonElement>('button.ca-sidelink');
    expect(link?.title).toContain('Earlier question');
    act(() => link?.click());
    expect(beingRead(key)).toBe('side-old');
  });

  it('renders plain text when the referenced side conversation was forgotten', async () => {
    const key = nextKey();
    engine.answer('side_get', () => null);
    engine.answer('side_past', () => []);
    const host = mountCard(key, peerItem({ fromSide: 'side-gone' }), 2000);
    await act(async () => {
      await settle();
    });
    expect(host.querySelector('button.ca-sidelink')).toBeNull();
    expect(host.querySelector('.ca-msgcard-title .ca-msgcard-named')?.textContent).toBe('Side conversation');
  });
});

describe('PeerCard on one line', () => {
  it('says who sent it, FYI where it was sent as one, and as much of it as fits, opening to the whole', () => {
    const host = mountCard(nextKey(), peerItem({ from: 'Bot settings', text: 'Heads-up: on **bot-face**.\n\nMore below.', fyi: true }), 2000);
    expect(host.querySelector('.ca-msgcard-named')?.textContent).toBe('Bot settings');
    expect(host.querySelector('.ca-msgcard-fyi')?.textContent).toBe('FYI');
    expect(host.querySelector('.ca-msgcard-said')?.textContent).toBe('Heads-up: on bot-face. More below.');
    expect(host.querySelector<HTMLElement>('.ca-msgcard-body')?.hidden).toBe(true);
    const open = host.querySelector<HTMLButtonElement>('.ca-msgcard-open');
    act(() => open?.click());
    expect(host.querySelector('.ca-msgcard')?.classList.contains('is-open')).toBe(true);
    expect(host.querySelector<HTMLElement>('.ca-msgcard-body')?.hidden).toBe(false);
  });

  it('has nothing to open when its line says all of it, and no FYI when it wasn’t one', () => {
    const host = mountCard(nextKey(), peerItem({ from: 'Review 1021', text: 'Thanks, that answers it.' }), 2000);
    expect(host.querySelector('.ca-msgcard-said')?.textContent).toBe('Thanks, that answers it.');
    expect(host.querySelector('.ca-msgcard-open')).toBeNull();
    expect(host.querySelector('.ca-msgcard-fyi')).toBeNull();
  });

  it('opens to a link its line can only name, a short one too', () => {
    const text = 'PR is up: https://github.com/o/r/pull/12';
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    roots.push(root);
    const item = peerItem({ from: 'Review 1021', text });
    act(() => root.render(createElement(PeerCard, { item, at: 2000, now: 62_000, children: createElement('div', { className: 'ca-thread-said' }, createElement(Markdown, { text })) })));
    expect(host.querySelector('.ca-msgcard-said')?.textContent).toBe(text);
    expect(host.querySelector('.ca-msgcard-body a')?.getAttribute('href')).toBe('https://github.com/o/r/pull/12');
    expect(host.querySelector('.ca-msgcard-open')).not.toBeNull();
  });

  it('reads a message as it shows laid out, run onto a line no longer than a card shows', () => {
    expect(peerLine('See [the PR](https://github.com/o/r/pull/1) and `a.ts`:\n\n- one\n- two')).toBe('See the PR and a.ts: - one - two');
    const long = peerLine('word '.repeat(200));
    expect(long.length).toBe(400);
    expect(long.endsWith('…')).toBe(true);
  });
});

function mountCodealong(
  glance: Glance,
  knownPr?: PrItem,
  opts?: { schedules?: { id: string; name: string; whenWords?: string }[]; onShowSchedule?: (s: { id: string }) => void },
) {
  const item: TranscriptItem = { at: 2000, kind: 'codealong', text: 'Full message text.', glance, failed: false, cursor: 10, n: 0 };
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  roots.push(root);
  function Harness() {
    usePrLinks(
      knownPr ? [knownPr] : [],
      [],
      { showSession: () => {}, openSession: () => {}, sessionMenu: () => {}, prMenu: () => {}, showSchedule: opts?.onShowSchedule },
      opts?.schedules ? ({ schedules: opts.schedules } as unknown as Parameters<typeof usePrLinks>[3]) : null,
    );
    return createElement(CodealongCard, { item, at: 2000, glance, now: 62_000, children: createElement('div', { className: 'ca-thread-said' }, item.text) });
  }
  act(() => root.render(createElement(Harness)));
  return host;
}

const prGlance = (parts: string[], extra?: Partial<NonNullable<Glance['pr']>>, about: Glance['about'] = 'pr'): Glance => ({
  about,
  pr: { number: 430, title: 'Severity floor 2026-11-27: Cloud SQL Auth Proxy 2.28.0', url: 'https://github.com/o/r/pull/430', ...extra },
  parts: parts.map((line) => ({ line })),
});

describe('CodealongCard PR glance', () => {
  it('weaves #number concisely into PR happenings without the full PR title', () => {
    const cases: [Glance, string][] = [
      [prGlance(['whather approved it', 'conflicts with main']), 'whather approved #430 · conflicts with main'],
      [prGlance(['whather approved it', 'Its branch now conflicts with main, its base']), 'whather approved #430 · conflicts with main'],
      [prGlance(['ana requested changes']), 'ana requested changes on #430'],
      [prGlance(['ana asked for changes']), 'ana requested changes on #430'],
      [prGlance(['ana requested changes', 'ana commented on src/a.ts']), 'ana requested changes on #430 · ana commented on src/a.ts'],
      [prGlance(['ana commented']), 'ana commented on #430'],
      [prGlance(['ana commented on src/a.ts']), 'ana commented on src/a.ts in #430'],
      [prGlance(['ana reviewed it']), 'ana reviewed #430'],
      [prGlance(["ana's review dismissed"]), "ana's review dismissed on #430"],
      [prGlance(['ana had a review dismissed']), "ana's review dismissed on #430"],
      [prGlance(['Codex, gpt-5.5 reviewed it'], { number: 7 }, 'review'), 'Codex, gpt-5.5 reviewed #7'],
      [prGlance(['Codex, gpt-5.5 reviewed it · 2 comments'], { number: 7 }, 'review'), 'Codex, gpt-5.5 reviewed #7 · 2 comments'],
      [prGlance(['Codex, gpt-5.5 reviewed it, with a comment on a line'], { number: 7 }, 'review'), 'Codex, gpt-5.5 reviewed #7 · 1 comment'],
      [prGlance(['Codex, gpt-5.5 reviewed it, with 2 comments on lines'], { number: 7 }, 'review'), 'Codex, gpt-5.5 reviewed #7 · 2 comments'],
      [prGlance(['ana and me approved it']), 'ana and me approved #430'],
      [prGlance(['approved']), '#430 approved'],
      [prGlance(['It was approved']), '#430 approved'],
      [prGlance(['merged']), '#430 merged'],
      [prGlance(['It was merged']), '#430 merged'],
      [prGlance(['closed']), '#430 closed'],
      [prGlance(['It was closed without being merged']), '#430 closed'],
      [prGlance(['changes requested']), 'Changes requested on #430'],
      [prGlance(['Changes were asked for']), 'Changes requested on #430'],
      [prGlance(['checks failed: lint, test']), '#430 checks failed: lint, test'],
      [prGlance(['Its checks failed: lint, test']), '#430 checks failed: lint, test'],
      [prGlance(['conflicts with main']), '#430 conflicts with main'],
      [prGlance(['conflicts']), '#430 conflicts'],
      [prGlance(['Its branch now conflicts with its base']), '#430 conflicts'],
      [prGlance(['something unexpected']), '#430 · something unexpected'],
      [prGlance([]), '#430'],
    ];
    for (const [glance, expected] of cases) {
      const host = mountCodealong(glance);
      expect(host.querySelector('.ca-msgcard-title')?.textContent).toBe(expected);
    }
  });

  it('omits the redundant inline PR icon even when the PR is known on the board', () => {
    const known = { key: 'o/r#430', repoSlug: 'o/r', number: 430, title: 'Severity floor', url: 'https://github.com/o/r/pull/430', state: 'approved' } as PrItem;
    const host = mountCodealong(prGlance(['whather approved it', 'conflicts with main']), known);
    const link = host.querySelector<HTMLAnchorElement>('.ca-msgcard-title a.ca-prlink');
    expect(link?.textContent).toBe('#430');
    expect(link?.querySelector('.ca-prlink-icon')).toBeNull();
    expect(host.querySelectorAll('.ca-msgcard-head .ca-icon').length).toBe(2); // leading PR icon + expand chevron
  });

  it('shows the PR title on hover when the glance has no PR link', () => {
    const host = mountCodealong(prGlance(['Codex reviewed it'], { number: 7, title: 'Add teams', url: undefined }, 'review'));
    const named = host.querySelector<HTMLSpanElement>('.ca-msgcard-named');
    expect(named?.textContent).toBe('#7');
    expect(named?.title).toBe('Add teams');
  });

  it('renders schedule cards concisely with a clickable schedule link and no duplicate calendar icon', () => {
    const shown: string[] = [];
    const glance: Glance = { about: 'schedule', schedule: { key: 's-ops12345', title: 'Ops alerts' }, parts: [{ line: 'Ops alerts · new output' }] };
    const host = mountCodealong(glance, undefined, {
      schedules: [{ id: 's-ops12345', name: 'Ops alerts', whenWords: 'Every 15m' }],
      onShowSchedule: (s) => shown.push(s.id),
    });
    expect(host.querySelector('.ca-msgcard-title')?.textContent).toBe('Ops alerts · new output');
    const link = host.querySelector<HTMLAnchorElement>('.ca-msgcard-title a.ca-schedlink');
    expect(link?.getAttribute('href')).toBe('codealong://schedule/s-ops12345');
    expect(link?.querySelector('.ca-schedlink-icon')).toBeNull();
    act(() => link?.click());
    expect(shown).toEqual(['s-ops12345']);
    // Clicking the link must not expand the card body.
    expect(host.querySelector<HTMLElement>('.ca-msgcard-body')?.hidden).toBe(true);

    // Bare schedule (v0.41.0-compatible line repeating just the title) leaves no trailing separator.
    const bare = mountCodealong({ about: 'schedule', schedule: { key: 's-ops12345', title: 'Ops alerts' }, parts: [{ line: 'Ops alerts' }] }, undefined, {
      schedules: [{ id: 's-ops12345', name: 'Ops alerts' }],
    });
    expect(bare.querySelector('.ca-msgcard-title')?.textContent).toBe('Ops alerts');
  });

  it('leaves a stale schedule id as plain text instead of linking a replacement with the same name', () => {
    const shown: string[] = [];
    const stale: Glance = { about: 'schedule', schedule: { key: 's-deleted1', title: 'Deploys' }, parts: [{ line: 'Deploys · 9:00' }] };
    const host = mountCodealong(stale, undefined, {
      schedules: [{ id: 's-replace2', name: 'Deploys' }],
      onShowSchedule: (s) => shown.push(s.id),
    });
    expect(host.querySelector('.ca-msgcard-title')?.textContent).toBe('Deploys · 9:00');
    expect(host.querySelector('.ca-msgcard-title a.ca-schedlink')).toBeNull();
    expect(shown).toEqual([]);
  });

  it('matches schedule cards by name when no id was present and supports legacy remote schedule glances', () => {
    const shown: string[] = [];
    const legacy: Glance = { about: 'schedule', parts: [{ line: '“Ops alerts”: 9:00' }] };
    const host = mountCodealong(legacy, undefined, {
      schedules: [{ id: 's-ops12345', name: 'Ops alerts' }],
      onShowSchedule: (s) => shown.push(s.id),
    });
    expect(host.querySelector('.ca-msgcard-title')?.textContent).toBe('Ops alerts · 9:00');
    act(() => host.querySelector<HTMLAnchorElement>('a.ca-schedlink')?.click());
    expect(shown).toEqual(['s-ops12345']);
  });

  it('renders batched review cards with clickable PR links and repo disambiguation', () => {
    const glance: Glance = {
      about: 'review',
      parts: [
        { pr: { number: 7, title: 'API', url: 'https://github.com/acme/api/pull/7' }, line: 'Review acme/api#7' },
        { pr: { number: 7, title: 'Web', url: 'https://github.com/acme/web/pull/7' }, line: 'Review acme/web#7' },
      ],
    };
    const host = mountCodealong(glance);
    expect(host.querySelector('.ca-msgcard-title')?.textContent).toBe('2 reviews: acme/api#7, acme/web#7');
    expect(host.querySelectorAll('.ca-msgcard-title a.ca-prlink').length).toBe(2);
  });

  it('strips v0.41.0-compatible schedule and PR prefixes on mixed batch parts', () => {
    const glance: Glance = {
      about: 'other',
      parts: [
        { pr: { number: 309, title: 'Fix', url: 'https://github.com/acme/web/pull/309' }, line: '#309 ana approved it' },
        { schedule: { key: 's-ops12345', title: 'Morning' }, line: 'Morning · daily' },
      ],
    };
    const host = mountCodealong(glance, undefined, {
      schedules: [{ id: 's-ops12345', name: 'Morning' }],
    });
    expect(host.querySelector('.ca-msgcard-title')?.textContent).toBe('#309 ana approved it · Morning · daily');
    expect(host.querySelectorAll('.ca-msgcard-title a.ca-prlink').length).toBe(1);
    expect(host.querySelectorAll('.ca-msgcard-title a.ca-schedlink').length).toBe(1);
  });
});
