// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import * as fx from '../testing/fixtures';
import { reloadWindow } from '../reload';
import { GITHUB_DIDNT_ANSWER } from '../report';
import type { PrItem } from '../types';
import { MergeBox } from './MergeBox';
import { PrInspector, showPrTab } from './PrInspector';

// GitHub not answering fails a PR's reads together: its details, its merge box and your review
// on it. The PR said it once for each (four red lines with the toast), in gh's words; now a card
// over its box says it once, as a session's failures show over its reply box, and the rest say
// only what didn't come.

// The strip over the panel measures itself with ResizeObserver, which jsdom omits.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

const none = () => {};
const report = { error: none, info: none };

async function panel(pr: PrItem, refused: { detail: string; box: string; yours: string }) {
  engine.answer('pr_detail', () => Promise.reject(refused.detail));
  engine.answer('merge_box', () => Promise.reject(refused.box));
  engine.answer('pr_draft', () => Promise.reject(refused.yours));
  const item = { kind: 'pr' as const, key: pr.key, pr, lane: null, sessions: [], places: [], primary: null };
  // On its Reviews tab, where your review and everyone's would say it too.
  showPrTab(pr.key, 'review');
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() => root.render(<PrInspector item={item} now={fx.NOW} report={report} lanes={[]} usage={[]} onShowSession={none} onOpenSession={none} onShowLane={none} onLaneMenu={none} onSessionMenu={none} />));
  await settle();
  await settle();
  // What shows: the tabs not picked are on the page, hidden.
  const shown = (sel: string) => [...el.querySelectorAll(sel)].filter((e) => !e.closest('[hidden]')).map((e) => e.textContent);
  const seen = {
    errors: shown('.ca-form-error'),
    cards: shown('.ca-blocker-title'),
    // The card is just over the box.
    overBox: el.querySelector('.ca-blocker-stack')?.nextElementSibling?.classList.contains('ca-prreview-box') ?? false,
    tab: shown('[role="tabpanel"] .ca-empty'),
  };
  act(() => root.unmount());
  el.remove();
  return seen;
}

describe('a PR when GitHub doesn’t answer', () => {
  it('says so once, over its box, and nowhere else', async () => {
    const seen = await panel(fx.prItem({ number: 1776 }), { detail: GITHUB_DIDNT_ANSWER, box: GITHUB_DIDNT_ANSWER, yours: GITHUB_DIDNT_ANSWER });
    expect(seen.errors).toEqual([]);
    expect(seen.cards).toEqual(['GitHub didn’t answer']);
    expect(seen.overBox).toBe(true);
    expect(seen.tab).toEqual(['Not read.']);
  });

  it('says it when only the merge box went unanswered, and the rest where it happened', async () => {
    const refused = 'GitHub: gh HTTP 404: Not Found';
    const seen = await panel(fx.prItem({ number: 1777 }), { detail: refused, box: GITHUB_DIDNT_ANSWER, yours: refused });
    expect(seen.cards).toEqual(['GitHub didn’t answer']);
    expect(seen.errors).toEqual([`Couldn’t read your review on GitHub: ${refused}`, refused]);
  });

  it('says any other failure where it happened, as before', async () => {
    const refused = 'GitHub: gh HTTP 404: Not Found';
    const seen = await panel(fx.prItem({ number: 1778 }), { detail: refused, box: refused, yours: refused });
    expect(seen.cards).toEqual([]);
    expect(seen.errors).toEqual([`Couldn’t read how it merges: ${refused}`, `Couldn’t read your review on GitHub: ${refused}`, refused]);
  });
});

describe('a PR’s card saying GitHub didn’t answer', () => {
  // A closed PR's review of yours is read only on its Reviews tab: one that failed there, and
  // isn't read again on another tab, kept the card after Try again had every read succeed.
  it('goes once Try again reads it, on a tab that doesn’t read your review', async () => {
    const refused = 'GitHub: gh HTTP 404: Not Found';
    engine.answer('pr_detail', () => Promise.reject(refused));
    engine.answer('merge_box', () => Promise.reject(refused));
    engine.answer('pr_draft', () => Promise.reject(GITHUB_DIDNT_ANSWER));
    const pr = fx.prItem({ number: 1780, state: 'closed' });
    const item = { kind: 'pr' as const, key: pr.key, pr, lane: null, sessions: [], places: [], primary: null };
    showPrTab(pr.key, 'review');
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    act(() => root.render(<PrInspector item={item} now={fx.NOW} report={report} lanes={[]} usage={[]} onShowSession={none} onOpenSession={none} onShowLane={none} onLaneMenu={none} onSessionMenu={none} />));
    await settle();
    expect(el.querySelectorAll('.ca-blocker').length).toBe(1);
    act(() => showPrTab(pr.key, 'description'));
    engine.answer('pr_draft', { draft: null, submitted: null });
    act(() => reloadWindow({ usage: false }));
    await settle();
    await settle();
    expect(el.querySelectorAll('.ca-blocker').length).toBe(0);
    act(() => root.unmount());
    el.remove();
  });
});

describe('a merge box on its own', () => {
  it('says GitHub didn’t answer itself, with no details to say it', async () => {
    engine.answer('merge_box', () => Promise.reject(GITHUB_DIDNT_ANSWER));
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    act(() => root.render(<MergeBox pr={fx.prItem({ number: 1779 })} />));
    await settle();
    expect([...el.querySelectorAll('.ca-form-error')].map((e) => e.textContent)).toEqual([`Couldn’t read how it merges: ${GITHUB_DIDNT_ANSWER}`]);
    act(() => root.unmount());
    el.remove();
  });
});

describe('the tab a PR opens on', () => {
  // It opened on Reviews when the agent's review waited there or someone asked for changes to a
  // PR of yours; now every PR opens on what its author says it does (asked 2026-12-16), and then
  // on whichever tab it showed last.
  async function opened(pr: PrItem): Promise<string | null | undefined> {
    engine.answer('pr_detail', () => Promise.reject('not read'));
    engine.answer('merge_box', () => Promise.reject('not read'));
    engine.answer('pr_draft', { draft: null, submitted: null });
    const item = { kind: 'pr' as const, key: pr.key, pr, lane: null, sessions: [], places: [], primary: null };
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    act(() => root.render(<PrInspector item={item} now={fx.NOW} report={report} lanes={[]} usage={[]} onShowSession={none} onOpenSession={none} onShowLane={none} onLaneMenu={none} onSessionMenu={none} />));
    await settle();
    const tab = el.querySelector('.ca-prtabs [role="tab"][aria-selected="true"]')?.textContent;
    act(() => root.unmount());
    el.remove();
    return tab;
  }
  const agents = { stage: 'drafted' as const, head: 'abc', at: 0, rounds: 1, suggests: 'request-changes' as const };

  it('is Description, even when the agent’s review waits on yours', async () => {
    expect(await opened(fx.prItem({ number: 1790, reviewRequested: true, autoReview: agents }))).toMatch(/^Description/);
  });

  it('is Description on a PR of yours someone asked changes to, or an agent reviewed', async () => {
    expect(await opened(fx.prItem({ number: 1791, mine: true, state: 'changes' }))).toMatch(/^Description/);
    expect(await opened(fx.prItem({ number: 1792, mine: true, autoReview: { ...agents, stage: 'kept', own: true } }))).toMatch(/^Description/);
  });

  it('is the one it showed last, once it has shown one', async () => {
    const pr = fx.prItem({ number: 1793, reviewRequested: true, autoReview: agents });
    showPrTab(pr.key, 'review');
    expect(await opened(pr)).toMatch(/^Reviews/);
  });
});
