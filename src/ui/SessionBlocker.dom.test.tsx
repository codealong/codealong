// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import reconnectRs from '../../src-tauri/crates/engine/src/reconnect.rs?raw';
import { createRoot } from 'react-dom/client';
import { act } from '../testing/dom';
import * as fx from '../testing/fixtures';
import { sessionActions } from '../menus';
import { SessionBlocker } from './SessionBlocker';

const actionButtons = (root: Element) => [...root.querySelectorAll<HTMLButtonElement>('.ca-blocker-actions button')];

describe('SessionBlocker', () => {
  it('renders nothing when no blocker is active', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    act(() => root.render(<SessionBlocker session={fx.session()} now={fx.NOW} />));
    expect(el.querySelector('.ca-blocker-stack')).toBeNull();
    act(() => root.unmount());
    el.remove();
  });

  it('says whose safety filter ended a turn and why, and offers to move it without a Try again', () => {
    const said = 'This request was blocked by Gemini’s filters. They can occasionally trigger by mistake on safe coding queries.';
    const session = fx.session({ status: 'error', flagged: true, blocked: { at: fx.NOW - 12 * 60_000, by: 'Google', said } });
    const lane = fx.lane({ sessions: [session] });
    expect(sessionActions(lane, session, { onOpen: () => {}, run: async () => {} } as unknown as Parameters<typeof sessionActions>[2]).tryAgain).toBeUndefined();
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const move = vi.fn();
    const show = (over: Partial<typeof session>, onMove?: () => void) => act(() => root.render(<SessionBlocker session={{ ...session, ...over }} now={fx.NOW} onMove={onMove} />));
    show({}, move);
    const text = (sel: string) => el.querySelector(sel)?.textContent;
    expect(text('.ca-blocker-title')).toBe('Blocked by Google’s safety filter');
    expect(text('.ca-blocker-when')).toBe('12m ago');
    expect(text('.ca-blocker-detail')).toBe(said);
    expect(text('.ca-blocker-note')).toBe('Trying again would likely be blocked too. Ask in other words, or move it to another provider.');
    expect(actionButtons(el).map((b) => b.textContent)).toEqual(['Move…']);
    act(() => actionButtons(el)[0].click());
    expect(move).toHaveBeenCalledTimes(1);
    // Where it can't move, and where nothing says whose filter it was.
    show({ blocked: { at: fx.NOW, said: '' } });
    expect(text('.ca-blocker-title')).toBe('Blocked by its provider’s safety filter');
    expect(text('.ca-blocker-note')).toContain('or start it on another provider.');
    expect(el.querySelector('.ca-blocker-detail')).toBeNull();
    expect(actionButtons(el)).toEqual([]);
    // Sent something since, it works again.
    show({ status: 'working' }, move);
    expect(el.querySelector('.ca-blocker')).toBeNull();
    act(() => root.unmount());
    el.remove();
  });

  it('shows a structured red API error card with copyable detail, note, and primary Try again last', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const tryAgain = vi.fn();
    const move = vi.fn();
    const session = fx.session({
      status: 'error',
      apiError: { at: fx.NOW - 12 * 60_000, said: 'failed to construct executor: unknown model key MODEL_PLACEHOLDER_M532: model not found' },
    });
    act(() =>
      root.render(
        <SessionBlocker
          session={session}
          now={fx.NOW}
          onMove={move}
          actions={{
            askAside: () => {},
            copyId: { label: 'Copy ID', run: () => {} },
            tryAgain: { label: 'Try again', run: tryAgain },
          }}
        />,
      ),
    );
    const card = el.querySelector('.ca-blocker');
    expect(card).not.toBeNull();
    expect(card!.classList.contains('is-warn')).toBe(false);
    expect(card!.querySelector('.ca-blocker-title')?.textContent).toBe('API error');
    expect(card!.querySelector('.ca-blocker-when')?.textContent).toBe('12m ago');
    expect(card!.querySelector('.ca-blocker-detail')?.textContent).toBe('failed to construct executor: unknown model key MODEL_PLACEHOLDER_M532: model not found');
    expect(card!.querySelector('.ca-codeblock .ca-copybtn')).not.toBeNull();
    expect(card!.querySelector('.ca-blocker-head')?.getAttribute('title')).toContain('Its last turn ended on an API error:');
    expect(card!.querySelector('.ca-blocker-note')?.textContent).toBe('Try again sends it a message to carry on where it left off.');
    const buttons = actionButtons(card!);
    expect(buttons.map((b) => b.textContent)).toEqual(['Move…', 'Try again']);
    expect(buttons[0].classList.contains('ca-btn--primary')).toBe(false);
    expect(buttons[1].classList.contains('ca-btn--primary')).toBe(true);
    act(() => buttons[0].click());
    expect(move).toHaveBeenCalledTimes(1);
    act(() => buttons[1].click());
    expect(tryAgain).toHaveBeenCalledTimes(1);
    act(() => root.unmount());
    el.remove();
  });

  it('preserves trailing punctuation in raw diagnostics and copies the exact text to the clipboard', () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const apiSaid = '529 Overloaded. This is a server-side issue, usually temporary.';
    const signedOutSaid = 'OAuth token revoked.';
    act(() =>
      root.render(
        <SessionBlocker
          session={fx.session({
            status: 'error',
            apiError: { at: fx.NOW - 60_000, said: apiSaid },
            signedOut: { at: fx.NOW - 60_000, said: signedOutSaid, continues: false },
          })}
          now={fx.NOW}
        />,
      ),
    );
    const details = [...el.querySelectorAll('.ca-blocker-detail')].map((n) => n.textContent);
    expect(details).toEqual([signedOutSaid, apiSaid]);
    const copyButtons = [...el.querySelectorAll<HTMLButtonElement>('.ca-codeblock .ca-copybtn')];
    expect(copyButtons.length).toBe(2);
    act(() => copyButtons[0].click());
    act(() => copyButtons[1].click());
    expect(writeText).toHaveBeenNthCalledWith(1, signedOutSaid);
    expect(writeText).toHaveBeenNthCalledWith(2, apiSaid);
    act(() => root.unmount());
    el.remove();
  });

  it('renders an auto-continuing network error in amber with neither button promoted to primary', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const tryNow = vi.fn();
    const session = fx.session({
      status: 'unread',
      apiError: { at: fx.NOW - 4 * 60_000, said: 'Connection refused (ECONNREFUSED)' },
      connectionLost: { at: fx.NOW - 4 * 60_000, continues: true },
    });
    act(() =>
      root.render(
        <SessionBlocker
          session={session}
          now={fx.NOW}
          onMove={() => {}}
          actions={{
            askAside: () => {},
            copyId: { label: 'Copy ID', run: () => {} },
            tryAgain: { label: 'Try now', run: tryNow },
          }}
        />,
      ),
    );
    const card = el.querySelector('.ca-blocker.is-warn');
    expect(card).not.toBeNull();
    expect(card!.querySelector('.ca-blocker-title')?.textContent).toBe('Couldn’t reach its API');
    expect(card!.querySelector('.ca-blocker-when')?.textContent).toBe('for 4m');
    expect(card!.querySelector('.ca-blocker-spin')).not.toBeNull();
    expect(card!.querySelector('.ca-blocker-note')?.textContent).toBe('Codealong carries it on once the API can be reached.');
    const buttons = actionButtons(card!);
    expect(buttons.map((b) => b.textContent)).toEqual(['Move…', 'Try now']);
    expect(buttons.every((b) => !b.classList.contains('ca-btn--primary'))).toBe(true);
    act(() => buttons[1].click());
    expect(tryNow).toHaveBeenCalledTimes(1);
    act(() => root.unmount());
    el.remove();
  });

  it('describes the retry trigger and quota warning accurately when a network error has a folded account limit', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const session = fx.session({
      account: 'claude',
      status: 'unread',
      apiError: { at: fx.NOW - 4 * 60_000, said: 'Connection refused (ECONNREFUSED)' },
      connectionLost: { at: fx.NOW - 4 * 60_000, continues: true },
    });
    act(() =>
      root.render(
        <SessionBlocker
          session={session}
          now={fx.NOW}
          onMove={() => {}}
          actions={{
            askAside: () => {},
            copyId: { label: 'Copy ID', run: () => {} },
            tryAgain: { label: 'Try now', run: () => {} },
          }}
          accountLimit={{ account: 'claude', meter: 'session', resetsAt: fx.NOW + 94 * 60_000, spendCapped: false, refused: false }}
        />,
      ),
    );
    const card = el.querySelector('.ca-blocker.is-warn')!;
    expect(card.querySelector('.ca-blocker-note')?.textContent).toBe(
      'Codealong retries once the API can be reached, though a new turn here will hit claude’s limit unless you move to another account.',
    );
    const buttons = actionButtons(card);
    expect(buttons.map((b) => b.textContent)).toEqual(['Try now', 'Move…']);
    expect(buttons[1].classList.contains('ca-btn--primary')).toBe(true);
    act(() => root.unmount());
    el.remove();
  });

  it('folds an active account limit into an API error card and promotes Move… to primary last', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const resetsAt = fx.NOW + 94 * 60_000;
    let snoozedUntil: number | null = null;
    const move = vi.fn();
    const tryAgain = vi.fn();
    const session = fx.session({
      account: 'claude',
      status: 'error',
      apiError: { at: fx.NOW - 12 * 60_000, said: '529 Overloaded' },
    });
    act(() =>
      root.render(
        <SessionBlocker
          session={session}
          now={fx.NOW}
          onMove={move}
          actions={{
            askAside: () => {},
            copyId: { label: 'Copy ID', run: () => {} },
            tryAgain: { label: 'Try again', run: tryAgain },
            snoozeUntil: (until) => {
              snoozedUntil = until;
            },
          }}
          accountLimit={{ account: 'claude', meter: 'session', resetsAt, spendCapped: false, refused: false }}
        />,
      ),
    );
    expect(el.querySelectorAll('.ca-blocker').length).toBe(1);
    const card = el.querySelector('.ca-blocker')!;
    const also = card.querySelector('.ca-blocker-also')!;
    expect(also).not.toBeNull();
    expect(also.querySelector('.ca-blocker-also-title')?.textContent).toBe('claude at 5-hour limit · lifts in 1h 34m');
    const snoozeLink = also.querySelector<HTMLButtonElement>('.ca-blocker-link')!;
    expect(snoozeLink.textContent).toBe('Snooze until it lifts');
    act(() => snoozeLink.click());
    expect(snoozedUntil).toBe(resetsAt);

    expect(card.querySelector('.ca-blocker-note')?.textContent).toBe('Trying again here will hit claude’s limit; move to another account instead.');
    const buttons = actionButtons(card);
    expect(buttons.map((b) => b.textContent)).toEqual(['Try again', 'Move…']);
    expect(buttons[0].classList.contains('ca-btn--primary')).toBe(false);
    expect(buttons[1].classList.contains('ca-btn--primary')).toBe(true);
    act(() => buttons[0].click());
    expect(tryAgain).toHaveBeenCalledTimes(1);
    act(() => buttons[1].click());
    expect(move).toHaveBeenCalledTimes(1);

    act(() => root.unmount());
    el.remove();
  });

  it('shows a lifted limit in amber with countdown and Carry on now while Codealong waits, or red with primary Carry on when manual', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const carryNow = vi.fn();
    const carry = vi.fn();
    const move = vi.fn();

    // Auto-continuing inside the 3m grace window: amber card, spinning icon, countdown, secondary buttons.
    act(() =>
      root.render(
        <SessionBlocker
          session={fx.session({
            account: 'claude-work',
            status: 'error',
            limit: { meter: 'session', resetsAt: fx.NOW - 150_000, at: fx.NOW - 1_200_000, moveTo: 'claude2', continues: true },
          })}
          now={fx.NOW}
          onMove={move}
          actions={{
            askAside: () => {},
            copyId: { label: 'Copy ID', run: () => {} },
            moveOn: { label: 'Move to claude2 and go on', run: () => {} },
            carryOnLimit: { label: 'Carry on now', run: carryNow },
          }}
        />,
      ),
    );
    const waiting = el.querySelector('.ca-blocker.is-warn');
    expect(waiting).not.toBeNull();
    expect(waiting!.querySelector('.ca-blocker-spin')).not.toBeNull();
    expect(waiting!.querySelector('.ca-blocker-title')?.textContent).toBe('5-hour limit · lifted');
    expect(waiting!.querySelector('.ca-blocker-note')?.textContent).toBe('It has lifted: Codealong carries it on in <1m.');
    const waitBtns = actionButtons(waiting!);
    // Stale moveOn is suppressed once lifted; Move… and Carry on now are both secondary.
    expect(waitBtns.map((b) => b.textContent)).toEqual(['Move…', 'Carry on now']);
    expect(waitBtns.every((b) => !b.classList.contains('ca-btn--primary'))).toBe(true);
    act(() => waitBtns[1].click());
    expect(carryNow).toHaveBeenCalledTimes(1);

    // Grace expires at the engine's exact reconnect::LIFTED_GRACE_MS deadline: spinner stops,
    // card switches out of amber warning, and Carry on becomes primary with a neutral note.
    const graceMatch = /pub\(crate\) const LIFTED_GRACE_MS: i64 = ([\d_\s*]+);/.exec(reconnectRs);
    expect(graceMatch).not.toBeNull();
    const rustGraceMs = graceMatch![1].split('*').reduce((n, part) => n * Number(part.trim().replaceAll('_', '')), 1);

    act(() =>
      root.render(
        <SessionBlocker
          session={fx.session({
            account: 'claude-work',
            status: 'error',
            limit: { meter: 'week', resetsAt: fx.NOW - rustGraceMs + 1, at: fx.NOW - 1_200_000, moveTo: null, continues: true },
          })}
          now={fx.NOW}
          actions={{
            askAside: () => {},
            copyId: { label: 'Copy ID', run: () => {} },
            carryOnLimit: { label: 'Carry on now', run: carryNow },
          }}
        />,
      ),
    );
    expect(el.querySelector('.ca-blocker.is-warn .ca-blocker-spin')).not.toBeNull();
    expect(actionButtons(el).map((b) => b.textContent)).toEqual(['Carry on now']);

    act(() =>
      root.render(
        <SessionBlocker
          session={fx.session({
            account: 'claude-work',
            status: 'error',
            limit: { meter: 'week', resetsAt: fx.NOW - rustGraceMs, at: fx.NOW - 1_200_000, moveTo: null, continues: true },
          })}
          now={fx.NOW}
          onMove={move}
          actions={{
            askAside: () => {},
            copyId: { label: 'Copy ID', run: () => {} },
            carryOnLimit: { label: 'Carry on now', run: carryNow },
          }}
        />,
      ),
    );
    const expired = el.querySelector('.ca-blocker')!;
    expect(expired.classList.contains('is-warn')).toBe(false);
    expect(expired.querySelector('.ca-blocker-spin')).toBeNull();
    expect(expired.querySelector('.ca-blocker-note')?.textContent).toBe('It has lifted: Carry on sends it a message to pick up where it left off.');
    const expiredBtns = actionButtons(expired);
    expect(expiredBtns.map((b) => b.textContent)).toEqual(['Move…', 'Carry on']);
    expect(expiredBtns[1].classList.contains('ca-btn--primary')).toBe(true);

    // Manual (continues: false) with Carry on: red card, primary Carry on last.
    act(() =>
      root.render(
        <SessionBlocker
          session={fx.session({
            account: 'claude',
            status: 'error',
            limit: { meter: 'week', resetsAt: fx.NOW, at: fx.NOW - 60_000, moveTo: null, continues: false },
          })}
          now={fx.NOW}
          onMove={move}
          actions={{
            askAside: () => {},
            copyId: { label: 'Copy ID', run: () => {} },
            carryOnLimit: { label: 'Carry on', run: carry },
          }}
        />,
      ),
    );
    const manual = el.querySelector('.ca-blocker');
    expect(manual!.classList.contains('is-warn')).toBe(false);
    expect(manual!.querySelector('.ca-blocker-spin')).toBeNull();
    expect(manual!.querySelector('.ca-blocker-title')?.textContent).toBe('Weekly limit · lifted');
    expect(manual!.querySelector('.ca-blocker-note')?.textContent).toBe('It has lifted: Carry on sends it a message to pick up where it left off.');
    const manualBtns = actionButtons(manual!);
    expect(manualBtns.map((b) => b.textContent)).toEqual(['Move…', 'Carry on']);
    expect(manualBtns[0].classList.contains('ca-btn--primary')).toBe(false);
    expect(manualBtns[1].classList.contains('ca-btn--primary')).toBe(true);
    act(() => manualBtns[1].click());
    expect(carry).toHaveBeenCalledTimes(1);

    // Without carryOnLimit (e.g. archived), falls back to the plain note.
    act(() =>
      root.render(
        <SessionBlocker
          session={fx.session({
            account: 'claude',
            status: 'error',
            limit: { meter: 'week', resetsAt: fx.NOW, at: fx.NOW - 60_000, moveTo: null, continues: false },
          })}
          now={fx.NOW}
        />,
      ),
    );
    expect(el.querySelector('.ca-blocker-note')?.textContent).toBe('It has lifted since: send it something to go on.');

    act(() => root.unmount());
    el.remove();
  });

  it('shows the standalone account-level usage limit warning card with snooze and move actions', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const session = fx.session({ account: 'claude-work', status: 'idle', limit: undefined });
    const resetsAt = fx.NOW + 9 * 3_600_000;
    let snoozedUntil: number | null = null;
    let moved = false;
    act(() =>
      root.render(
        <SessionBlocker
          session={session}
          now={fx.NOW}
          onMove={() => {
            moved = true;
          }}
          actions={{
            askAside: () => {},
            copyId: { label: 'Copy ID', run: () => {} },
            snoozeUntil: (until) => {
              snoozedUntil = until;
            },
          }}
          accountLimit={{ account: 'claude-work', meter: 'week', resetsAt, spendCapped: false, refused: false }}
        />,
      ),
    );
    const card = el.querySelector('.ca-blocker.is-warn');
    expect(card).not.toBeNull();
    expect(card!.querySelector('.ca-blocker-title')?.textContent).toBe('claude-work at weekly limit · lifts in 9h');
    expect(card!.querySelector('.ca-blocker-head')?.getAttribute('title')).toContain('Starting a new turn will hit it unless you move to another account.');
    const buttons = actionButtons(card!);
    expect(buttons.map((b) => b.textContent)).toEqual(['Snooze until it lifts', 'Move…']);
    act(() => buttons[0].click());
    expect(snoozedUntil).toBe(resetsAt);
    act(() => buttons[1].click());
    expect(moved).toBe(true);
    act(() => root.unmount());
    el.remove();
  });

  it('does not show the account limit warning when the session stopped at its own limit or is working', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const resetsAt = fx.NOW + 3 * 3_600_000;
    const accountLimit = { account: 'claude-work', meter: 'week', resetsAt, spendCapped: false, refused: false };

    act(() =>
      root.render(
        <SessionBlocker
          session={fx.session({
            account: 'claude-work',
            status: 'error',
            limit: { meter: 'week', resetsAt, at: fx.NOW - 60_000, moveTo: null },
          })}
          now={fx.NOW}
          accountLimit={accountLimit}
        />,
      ),
    );
    expect(el.querySelectorAll('.ca-blocker').length).toBe(1);
    expect(el.querySelector('.ca-blocker.is-warn')).toBeNull();
    expect(el.querySelector('.ca-blocker-also')).toBeNull();

    act(() =>
      root.render(
        <SessionBlocker
          session={fx.session({ account: 'claude-work', status: 'working' })}
          now={fx.NOW}
          accountLimit={accountLimit}
        />,
      ),
    );
    expect(el.querySelector('.ca-blocker')).toBeNull();

    act(() => root.unmount());
    el.remove();
  });

  it('offers Carry on last as primary for a cut-off Codealong-hosted session with a hosted tooltip', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const lane = fx.lane({ id: '/r/app', project: 'Northwind' });
    const session = fx.session({
      key: 'antigravity:antigravity:h1',
      id: 'h1',
      harness: 'antigravity',
      account: 'antigravity',
      status: 'error',
      live: false,
      pid: null,
      hosted: true,
      cutOff: fx.NOW - 60_000,
    });
    const actions = sessionActions(lane, session, { report: { error: () => {}, info: () => {} }, open: () => {}, terminal: 'Ghostty' });
    const runSpy = vi.fn();
    expect(actions.carryOn?.label).toBe('Carry on');
    actions.carryOn = { label: actions.carryOn!.label, run: runSpy };

    act(() =>
      root.render(
        <SessionBlocker
          session={session}
          now={fx.NOW}
          onMove={() => {}}
          actions={actions}
        />,
      ),
    );
    const card = el.querySelector('.ca-blocker');
    expect(card).not.toBeNull();
    expect(card!.querySelector('.ca-blocker-title')?.textContent).toBe('Cut off partway');
    const buttons = actionButtons(card!);
    expect(buttons.map((b) => b.textContent)).toEqual(['Move…', 'Carry on']);
    expect(buttons[1].classList.contains('ca-btn--primary')).toBe(true);
    expect(buttons[1].getAttribute('title')).toBe('It’s sent a message saying its last turn was cut off, to carry on where it left off');
    act(() => buttons[1].click());
    expect(runSpy).toHaveBeenCalledTimes(1);

    act(() => root.unmount());
    el.remove();
  });

  it('shows Sign in, Snooze, and Move… when a signed-out session also has an active account limit', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const resetsAt = fx.NOW + 94 * 60_000;
    const signIn = vi.fn();
    const snoozeUntil = vi.fn();
    const move = vi.fn();
    const session = fx.session({
      account: 'claude',
      status: 'unread',
      signedOut: { at: fx.NOW - 60_000, said: 'OAuth token revoked · Please run /login', continues: true },
    });
    act(() =>
      root.render(
        <SessionBlocker
          session={session}
          now={fx.NOW}
          onMove={move}
          actions={{
            askAside: () => {},
            copyId: { label: 'Copy ID', run: () => {} },
            signIn: { label: 'Sign in', run: signIn },
            snoozeUntil,
          }}
          accountLimit={{ account: 'claude', meter: 'session', resetsAt, spendCapped: false, refused: false }}
        />,
      ),
    );
    expect(el.querySelectorAll('.ca-blocker').length).toBe(1);
    const card = el.querySelector('.ca-blocker')!;
    expect(card.querySelector('.ca-blocker-title')?.textContent).toBe('Signed out');
    expect(card.querySelector('.ca-blocker-detail')?.textContent).toBe('OAuth token revoked · Please run /login');
    expect(card.querySelector('.ca-blocker-note')?.textContent).toBe(
      'Codealong retries once claude is signed in, though a new turn here will hit its limit unless you move to another account.',
    );
    const snoozeLink = card.querySelector<HTMLButtonElement>('.ca-blocker-also .ca-blocker-link')!;
    act(() => snoozeLink.click());
    expect(snoozeUntil).toHaveBeenCalledWith(resetsAt);

    const buttons = actionButtons(card);
    expect(buttons.map((b) => b.textContent)).toEqual(['Sign in', 'Move…']);
    expect(buttons[0].classList.contains('ca-btn--primary')).toBe(false);
    expect(buttons[1].classList.contains('ca-btn--primary')).toBe(true);
    act(() => buttons[0].click());
    expect(signIn).toHaveBeenCalledTimes(1);
    act(() => buttons[1].click());
    expect(move).toHaveBeenCalledTimes(1);

    act(() => root.unmount());
    el.remove();
  });

  it('shows the signed-out copyable detail and Sign in button without an account limit', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const signIn = vi.fn();
    const session = fx.session({
      status: 'unread',
      signedOut: { at: fx.NOW - 60_000, said: 'OAuth token revoked · Please run /login', continues: true },
    });
    act(() =>
      root.render(
        <SessionBlocker
          session={session}
          now={fx.NOW}
          onMove={() => {}}
          actions={{
            askAside: () => {},
            copyId: { label: 'Copy ID', run: () => {} },
            signIn: { label: 'Sign in', run: signIn },
          }}
        />,
      ),
    );
    const card = el.querySelector('.ca-blocker');
    expect(card).not.toBeNull();
    expect(card!.querySelector('.ca-blocker-title')?.textContent).toBe('Signed out');
    expect(card!.querySelector('.ca-blocker-detail')?.textContent).toBe('OAuth token revoked · Please run /login');
    const buttons = actionButtons(card!);
    expect(buttons.map((b) => b.textContent)).toEqual(['Sign in']);
    expect(buttons[0].classList.contains('ca-btn--primary')).toBe(true);
    act(() => buttons[0].click());
    expect(signIn).toHaveBeenCalledTimes(1);
    act(() => root.unmount());
    el.remove();
  });
});
