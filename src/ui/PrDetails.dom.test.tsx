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

describe('a PR’s merge box in its header', () => {
  const box = {
    id: 'PR_1', head: '0ef4ed2', branch: 'webhook-retries', state: 'OPEN', draft: false, mergeable: 'MERGEABLE', mergeState: 'CLEAN', reviewDecision: 'APPROVED', canMerge: true, methods: ['squash'], defaultMethod: 'squash',
    mergeText: { title: 'Merge', body: '' }, squashText: { title: 'Retry failed webhooks', body: '' }, emails: [], defaultEmail: null, canReady: true, canBypass: false, canAuto: false, canStopAuto: false, auto: null,
    canUpdateBranch: false, queue: false, queued: null, deletesBranch: false, branchRef: 'REF_1', mergedBy: null,
  };
  async function header(pr: PrItem, more: Partial<Record<keyof typeof box, unknown>>, look: (el: HTMLElement, menus: () => number) => Promise<void> | void) {
    engine.answer('pr_detail', () => Promise.reject('not read'));
    engine.answer('pr_draft', { draft: null, submitted: null });
    engine.answer('merge_box', { ...box, ...more });
    const item = { kind: 'pr' as const, key: pr.key, pr, lane: null, sessions: [], places: [], primary: null };
    let menus = 0;
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    act(() => root.render(<PrInspector item={item} now={fx.NOW} report={report} lanes={[]} usage={[]} onMenu={() => void menus++} onShowSession={none} onOpenSession={none} onShowLane={none} onLaneMenu={none} onSessionMenu={none} />));
    await settle();
    await look(el, () => menus);
    act(() => root.unmount());
    el.remove();
  }

  it('says what holds the merge back in the lane of where the PR stands, its buttons at the end of its first line', async () => {
    await header(fx.prItem({ number: 1781 }), { mergeState: 'BLOCKED', reviewDecision: 'REVIEW_REQUIRED', canAuto: true, canBypass: true }, (el) => {
      expect(el.querySelector('.ca-prinsp-status .ca-merge-standing')?.textContent).toBe('Merging is blockedIt needs an approving review.');
      expect(el.querySelector('.ca-prinsp-status .ca-merge-bypass')?.textContent).toBe('Bypass the rules');
      expect(el.querySelector('.ca-prinsp-head > .ca-prinsp-tools .ca-merge-main')?.textContent).toBe('Enable auto-merge');
      // Nothing of it is left between the header and the tabs.
      expect(el.querySelector('.ca-prinsp > .ca-merge')).toBeNull();
      expect(el.querySelector('.ca-prinsp-head')?.nextElementSibling?.className).toBe('ca-prtabs');
    });
  });

  // React has a right-click in the dialog go through the header it's opened from, whose answer is
  // the PR's menu: over the commit's fields it came up in place of theirs.
  it('leaves a right-click in its dialog alone, though the header has the PR’s menu', async () => {
    await header(fx.prItem({ number: 1782 }), {}, async (el, menus) => {
      const rightClick = (at: Element | null) => act(() => void at?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));
      act(() => el.querySelector<HTMLButtonElement>('.ca-prinsp-head .ca-merge-main > .ca-btn')?.click());
      const dialog = document.querySelector('.ca-mergedlg');
      expect(dialog?.querySelector('h2')?.textContent).toBe('Merge #1782');
      rightClick(dialog?.querySelector('textarea') ?? null);
      rightClick(dialog?.querySelector('h2') ?? null);
      expect(menus()).toBe(0);
      rightClick(el.querySelector('.ca-prinsp-title'));
      expect(menus()).toBe(1);
    });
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

describe('a PR’s header', () => {
  // As a session's says it: when it last moved, then where it is (asked 2026-12-24).
  async function parts(pr: PrItem) {
    engine.answer('pr_detail', { bodyHtml: '<h2>Why</h2><p>It was slow.</p>', mergeable: null, commits: 1, reviews: [], requested: [], comments: [], files: [], moreFiles: false });
    engine.answer('merge_box', () => Promise.reject('not read'));
    engine.answer('pr_draft', { draft: null, submitted: null });
    const item = { kind: 'pr' as const, key: pr.key, pr, lane: null, sessions: [], places: [], primary: null };
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    act(() => root.render(<PrInspector item={item} now={fx.NOW} report={report} lanes={[]} usage={[]} onShowSession={none} onOpenSession={none} onShowLane={none} onLaneMenu={none} onSessionMenu={none} />));
    await settle();
    const said = {
      where: el.querySelector('.ca-prinsp-meta')?.textContent ?? '',
      status: el.querySelector('.ca-prinsp-status')?.textContent ?? '',
      tabs: el.querySelector('.ca-prtabs')?.textContent ?? '',
      words: el.querySelector('.ca-prbody')?.className,
    };
    act(() => root.unmount());
    el.remove();
    return said;
  }

  it('starts with when it last moved, and names its author only when that isn’t you', async () => {
    const theirs = await parts(fx.prItem({ number: 1795, mine: false, author: 'ana', updatedAt: fx.NOW - 2 * 3600e3 }));
    expect(theirs.where).toMatch(/^2h ago·/);
    expect(theirs.where).toMatch(/·by ana$/);
    const yours = await parts(fx.prItem({ number: 1796, mine: true, updatedAt: fx.NOW - 2 * 3600e3 }));
    expect(yours.where).not.toMatch(/by /);
  });

  it('says how much it changes beside its tabs, once', async () => {
    const said = await parts(fx.prItem({ number: 1797, additions: 7233, deletions: 556, changedFiles: 38 }));
    expect(said.tabs).toBe('DescriptionChanges38Reviews+7,233 −556');
    expect(said.status).not.toContain('7,233');
  });

  it('has its description read as a conversation does', async () => {
    expect((await parts(fx.prItem({ number: 1798 }))).words?.split(' ')).toEqual(expect.arrayContaining(['ca-md', 'ca-thread-agent', 'is-github']));
  });
});

describe('the pictures in a PR’s description', () => {
  // Screenshots an agent committed to a private repo: GitHub gives them only to a browser that's
  // signed in, so each showed as a broken picture.
  const AFTER = 'https://github.com/northwind/app/blob/0123456789abcdef0123456789abcdef01234567/after.png?raw=true';

  async function described(bodyHtml: string) {
    engine.answer('pr_detail', { bodyHtml, mergeable: null, commits: 1, reviews: [], requested: [], comments: [], files: [], moreFiles: false });
    engine.answer('merge_box', () => Promise.reject('not read'));
    engine.answer('pr_draft', { draft: null, submitted: null });
    const pr = fx.prItem({ number: 1801 + engine.sent('pr_detail').length });
    const item = { kind: 'pr' as const, key: `${pr.key}${bodyHtml}`, pr: { ...pr, key: `${pr.key}${bodyHtml}` }, lane: null, sessions: [], places: [], primary: null };
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    act(() => root.render(<PrInspector item={item} now={fx.NOW} report={report} lanes={[]} usage={[]} onShowSession={none} onOpenSession={none} onShowLane={none} onLaneMenu={none} onSessionMenu={none} />));
    await settle();
    const img = el.querySelector<HTMLImageElement>('.ca-prbody img')!;
    return {
      img,
      /** The window's own try at it fails, as WebKit says it: an event that doesn't bubble. */
      async fails() {
        act(() => void img.dispatchEvent(new Event('error')));
        const meanwhile = img.dataset.asked;
        await settle();
        return meanwhile;
      },
      done() {
        act(() => root.unmount());
        el.remove();
      },
    };
  }

  it('come through your GitHub sign-in when the window can’t load them', async () => {
    engine.answer('pr_picture', () => '0123456789abcdef.png');
    const at = await described(`<table><tbody><tr><td><picture><source srcset="${AFTER}"><img width="260" alt="After" src="${AFTER}"></picture></td></tr></tbody></table>`);
    expect(engine.sent('pr_picture')).toEqual([]);
    expect(await at.fails()).toBe('coming');
    expect(engine.sent('pr_picture')).toEqual([{ url: AFTER }]);
    expect(at.img.src).toMatch(/0123456789abcdef\.png$/);
    expect(at.img.parentElement?.querySelector('source')).toBeNull();
    expect(at.img.dataset.asked).toBe('done');
    // The kept one failing too isn't asked for over and over.
    await at.fails();
    expect(engine.sent('pr_picture')).toHaveLength(1);
    at.done();
  });

  it('say why on hover when they don’t come', async () => {
    engine.answer('pr_picture', () => Promise.reject('GitHub has no such file.'));
    const at = await described(`<p><img alt="After" src="${AFTER}"></p>`);
    await at.fails();
    expect([at.img.src, at.img.title, at.img.dataset.asked]).toEqual([AFTER, 'GitHub has no such file.', 'done']);
    at.done();
  });

  it('are left alone when they aren’t a file in a repo on GitHub', async () => {
    const at = await described('<p><img alt="Badge" src="https://camo.githubusercontent.com/0123/badge.svg"></p>');
    expect(await at.fails()).toBeUndefined();
    expect(engine.sent('pr_picture')).toEqual([]);
    at.done();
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

describe('a PR re-requested after you already approved its latest commit', () => {
  const HEAD = '9721efb576cc53624563b43f892de2e857a67d17';
  const MIN = 60_000;
  const HR = 60 * MIN;

  async function renderBox(pr: PrItem) {
    engine.answer('pr_detail', () => Promise.reject('not read'));
    engine.answer('merge_box', () => Promise.reject('not read'));
    engine.answer('pr_draft', { draft: null, submitted: null });
    const item = { kind: 'pr' as const, key: pr.key, pr, lane: null, sessions: [], places: [], primary: null };
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    act(() => root.render(<PrInspector item={item} now={fx.NOW} report={report} lanes={[]} usage={[]} onShowSession={none} onOpenSession={none} onShowLane={none} onLaneMenu={none} onSessionMenu={none} />));
    await settle();
    const approveBtn = [...el.querySelectorAll<HTMLButtonElement>('.ca-prreview-buttons .ca-btn')].at(-1) ?? null;
    const seen = {
      says: el.querySelector('.ca-prbox-line-says')?.textContent ?? null,
      when: el.querySelector('.ca-prbox-line-when')?.textContent ?? null,
      reAsked: el.querySelector('.ca-prbox-reasked')?.textContent ?? null,
      button: approveBtn?.textContent?.trim() ?? null,
      primary: approveBtn?.classList.contains('ca-btn--primary') ?? false,
      title: approveBtn?.getAttribute('title') ?? null,
    };
    act(() => root.unmount());
    el.remove();
    return seen;
  }

  it('notes who asked again on the line and shows Approve again as primary', async () => {
    const pr = fx.prItem({
      number: 1801,
      mine: false,
      state: 'approved',
      headOid: HEAD,
      reviewRequested: true,
      requestedBy: 'whather',
      requestedAt: fx.NOW - 44 * MIN,
      lastReview: { state: 'approved', commit: HEAD, at: fx.NOW - 22 * HR },
    });
    const seen = await renderBox(pr);
    expect(seen.says).toBe('You approved 9721efb');
    expect(seen.when).toBe('22h ago');
    expect(seen.reAsked).toBe('whather asked again 44m ago');
    expect(seen.button).toBe('Approve again');
    expect(seen.primary).toBe(true);
    expect(seen.title).toContain('whather asked again 44m ago. Approving again clears the review request');
  });

  it('keeps Approved stepped back when no review is requested', async () => {
    const pr = fx.prItem({
      number: 1802,
      mine: false,
      state: 'approved',
      headOid: HEAD,
      reviewRequested: false,
      lastReview: { state: 'approved', commit: HEAD, at: fx.NOW - 22 * HR },
    });
    const seen = await renderBox(pr);
    expect(seen.reAsked).toBeNull();
    expect(seen.button).toBe('Approved');
    expect(seen.primary).toBe(false);
  });

  it('steps Approve again back when a teammate’s agent question leads with Comment', async () => {
    const pr = fx.prItem({
      number: 1803,
      mine: false,
      state: 'approved',
      headOid: HEAD,
      reviewRequested: true,
      requestedBy: 'whather',
      requestedAt: fx.NOW - 44 * MIN,
      lastReview: { state: 'approved', commit: HEAD, at: fx.NOW - 22 * HR },
      teamAsks: [{ id: 'a1', project: 'Northwind', from: 'whather', text: 'Ready to merge after the edition?', at: fx.NOW - 10 * MIN }],
    });
    const seen = await renderBox(pr);
    expect(seen.reAsked).toBe('whather asked again 44m ago');
    expect(seen.button).toBe('Approve again');
    expect(seen.primary).toBe(false);
  });
});
