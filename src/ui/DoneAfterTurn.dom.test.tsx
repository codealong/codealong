// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import * as fx from '../testing/fixtures';
import { sessionActions } from '../menus';
import { SessionPanel, type SessionPanelProps } from './SessionPanel';
import { Reply, SideReply } from './SessionReply';
import { usePrLinks } from './PrLink';
import type { BotItem, Lane, Session } from '../types';

let cleanup: (() => void) | null = null;
beforeEach(() => {
  Element.prototype.scrollIntoView = () => {};
  if (typeof globalThis.ResizeObserver === 'undefined') {
    globalThis.ResizeObserver = class {
      observe() {}
      unobserve() {}
      disconnect() {}
    } as unknown as typeof ResizeObserver;
  }
});
afterEach(() => {
  cleanup?.();
  cleanup = null;
});

function setupEngine() {
  engine.answer('device_start_options', () => ({ accounts: [], codexProjects: [], claudeModels: [] }));
  engine.answer('session_way', () => ({ kind: 'typed', app: 'Ghostty' }));
  engine.answer('session_pending', () => null);
  engine.answer('transcript_page', () => ({ items: [], before: null, lastPromptAt: null }));
  engine.answer('terminal_windows', () => []);
  engine.answer('kept_sessions', () => []);
  engine.answer('window_keys', () => false);
  engine.answer('listening_status', () => null);
  engine.answer('side_get', () => null);
  engine.answer('tips_dismissed', () => []);
  engine.answer('send_to_session', () => ({ message: 'Sent.', opened: false }));
  engine.answer('set_session_done_after', (a: Record<string, unknown>) => (a.armed ? 'Marks done once this turn finishes without follow-up.' : 'Won’t mark done automatically.'));
  engine.answer('session_done', () => ({ done: true, message: 'Marked done.', noted: false }));
}

function PanelHost({ lanes, panel }: { lanes: Lane[]; panel: SessionPanelProps }) {
  usePrLinks(
    [],
    lanes,
    { showSession: () => {}, openSession: () => {}, sessionMenu: () => {}, prMenu: () => {} },
    { lanes, todos: [] },
  );
  return <SessionPanel {...panel} />;
}

function renderSession(s: Session, extra: Partial<SessionPanelProps> = {}): HTMLDivElement {
  setupEngine();
  const lane = fx.lane({ id: '/r/app', path: '/r/app', sessions: [s] });
  const report = { info: vi.fn(), error: vi.fn() };
  const actions = sessionActions(lane, s, { report, open: () => {}, terminal: 'Ghostty', keys: 'chords' });
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() =>
    root.render(
      <PanelHost
        lanes={[lane]}
        panel={{
          lane,
          session: s,
          apps: fx.board().apps,
          now: fx.NOW,
          onOpen: () => {},
          actions,
          hotkeys: { next: true },
          queue: { next: fx.session({ key: 'claude:claude:next', title: 'Next session' }), left: 1, onNext: vi.fn() },
          ...extra,
        }}
      />,
    ),
  );
  cleanup = () => {
    act(() => root.unmount());
    el.remove();
  };
  return el;
}

function typeInBox(el: HTMLElement, value: string): HTMLTextAreaElement {
  const box = el.querySelector<HTMLTextAreaElement>('.ca-composer-text textarea')!;
  const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!;
  act(() => {
    set.call(box, value);
    box.dispatchEvent(new Event('input', { bubbles: true }));
  });
  return box;
}

describe('Done after turn workflow', () => {
  it('sends with doneAfter: true and advances on Alt+Cmd+Enter', async () => {
    const onDone = vi.fn();
    const s = fx.session({ key: 'claude:claude:d1', status: 'unread', live: true });
    const el = renderSession(s, { onDone });
    await settle();

    const box = typeInBox(el, 'Go ahead and merge');
    act(() => {
      box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', metaKey: true, altKey: true, bubbles: true, cancelable: true }));
    });
    await settle();

    const sent = engine.calls.find((c) => c.cmd === 'send_to_session');
    expect(sent?.args).toMatchObject({ key: s.key, text: 'Go ahead and merge', doneAfter: true });
    expect(onDone).toHaveBeenCalledWith('sent · marks done when finished.');
  });

  it('opens the split Send caret menu and sends with doneAfter: true on pick', async () => {
    const onDone = vi.fn();
    const s = fx.session({ key: 'claude:claude:d2', status: 'unread', live: true });
    const el = renderSession(s, { onDone });
    await settle();

    typeInBox(el, 'Ship it');
    const caret = el.querySelector<HTMLButtonElement>('button[aria-label="More send options"]')!;
    expect(caret.disabled).toBe(false);
    act(() => caret.click());

    const menu = el.querySelector('.ca-send-menu')!;
    expect(menu).not.toBeNull();
    const pick = [...menu.querySelectorAll<HTMLButtonElement>('.ca-menu-item')].find((b) => b.textContent?.includes('Send, mark done and next'))!;
    expect(pick).toBeDefined();
    act(() => pick.click());
    await settle();

    const sent = engine.calls.find((c) => c.cmd === 'send_to_session');
    expect(sent?.args).toMatchObject({ key: s.key, text: 'Ship it', doneAfter: true });
    expect(onDone).toHaveBeenCalledWith('sent · marks done when finished.');
  });

  it('handles /done with a prompt and bare /done on a working session', async () => {
    const s = fx.session({ key: 'claude:claude:d3', status: 'working', live: true });
    const el = renderSession(s);
    await settle();

    const box = typeInBox(el, '/done Clean up the branch');
    act(() => {
      box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    });
    await settle();
    expect(engine.calls.find((c) => c.cmd === 'send_to_session')?.args).toMatchObject({ key: s.key, text: 'Clean up the branch', doneAfter: true });

    typeInBox(el, '/done');
    act(() => {
      box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    });
    await settle();
    expect(engine.calls.find((c) => c.cmd === 'set_session_done_after')?.args).toEqual({ key: s.key, armed: true });
  });

  it('shows Done as a split button only while working/armed, and shows armed/kept chips in the header', async () => {
    // Idle session: plain Done button (no split caret).
    const idle = fx.session({ key: 'claude:claude:d4', status: 'idle', live: true });
    let el = renderSession(idle);
    await settle();
    const doneButtonsIdle = [...el.querySelectorAll('.ca-hotkey-split')].filter((n) => n.textContent?.includes('Done'));
    expect(doneButtonsIdle).toHaveLength(0);
    cleanup?.();

    // Working + armed session: split Done · after button + clickable header chip to cancel.
    const armed = fx.session({
      key: 'claude:claude:d5',
      status: 'working',
      live: true,
      doneAfter: { at: fx.NOW - 5_000, archive: true, byUser: true },
    });
    el = renderSession(armed);
    await settle();
    const doneSplit = [...el.querySelectorAll('.ca-hotkey-split')].find((n) => n.textContent?.includes('Done'));
    expect(doneSplit?.textContent).toContain('after');
    const chip = el.querySelector<HTMLButtonElement>('.ca-doneafterchip.is-cancel')!;
    expect(chip.textContent).toContain('Done after turn');
    act(() => chip.click());
    await settle();
    expect(engine.calls.find((c) => c.cmd === 'set_session_done_after')?.args).toEqual({ key: armed.key, armed: false });
    cleanup?.();

    // Bounced session: shows the reason chip in the header.
    const kept = fx.session({
      key: 'claude:claude:d6',
      status: 'unread',
      live: true,
      doneAfterKept: { at: fx.NOW - 2_000, why: 'Its reply left you a next step' },
    });
    el = renderSession(kept);
    await settle();
    expect(el.querySelector('.ca-doneafterkept')?.textContent).toBe('Not marked done: Its reply left you a next step');
  });

  it('refuses /done <prompt> in a side conversation or while waiting on a call, keeping the draft', async () => {
    setupEngine();
    engine.answer('side_windows', () => []);
    engine.answer('session_pending', () => ({ id: 'p1', label: 'Run `git push`', input: 'git push', cannot: null }));
    const s = fx.session({ key: 'claude:claude:d7', status: 'needs', need: 'approval', excerpt: 'Allow Bash', live: true });
    const onNext = vi.fn();

    // Side conversation: `/done <text>` refuses, keeps draft, and never sends to or arms the original session.
    let el = document.body.appendChild(document.createElement('div'));
    let root = createRoot(el);
    act(() => root.render(<SideReply session={s} terminal="Ghostty" inWindow={{ about: s.title, show: () => {}, putBack: () => {}, close: () => {} }} />));
    cleanup = () => {
      act(() => root.unmount());
      el.remove();
    };
    await settle();
    let box = typeInBox(el, '/done Merge the PR');
    act(() => {
      box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', metaKey: true, bubbles: true, cancelable: true }));
    });
    await settle();
    expect(box.value).toBe('/done Merge the PR');
    expect(el.querySelector('.ca-composer-note.is-error')?.textContent).toContain('side conversation');
    expect(engine.calls.filter((c) => c.cmd === 'send_to_session' || c.cmd === 'set_session_done_after')).toHaveLength(0);
    cleanup();

    // Waiting on approval: `/done <text>` refuses, keeps draft, never declines (`session_answer`) or advances.
    el = document.body.appendChild(document.createElement('div'));
    root = createRoot(el);
    act(() => root.render(<Reply session={s} terminal="Ghostty" onOpen={() => {}} advance={{ onDone: onNext, hasNext: true, promptsAdvance: false }} />));
    cleanup = () => {
      act(() => root.unmount());
      el.remove();
    };
    await settle();
    box = typeInBox(el, '/done Use main instead');
    act(() => {
      box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', metaKey: true, bubbles: true, cancelable: true }));
    });
    await settle();
    expect(box.value).toBe('/done Use main instead');
    expect(el.querySelector('.ca-composer-note.is-error')?.textContent).toContain('waiting on');
    expect(engine.calls.filter((c) => c.cmd === 'session_answer' || c.cmd === 'send_to_session' || c.cmd === 'set_session_done_after')).toHaveLength(0);
    expect(onNext).not.toHaveBeenCalled();

    // Bare `/done` while waiting on a mid-turn approval still arms Done after this turn.
    box = typeInBox(el, '/done');
    act(() => {
      box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    });
    await settle();
    expect(engine.calls.find((c) => c.cmd === 'set_session_done_after')?.args).toEqual({ key: s.key, armed: true });
  });

  it('opens the split caret on the first mouse press without blurring, and resets open state after send or clear', async () => {
    const s = fx.session({ key: 'claude:claude:d8', status: 'unread', live: true });
    const el = renderSession(s);
    await settle();

    const box = typeInBox(el, 'First message');
    box.focus();
    expect(document.activeElement).toBe(box);

    const caret = () => el.querySelector<HTMLButtonElement>('button[aria-label="More send options"]')!;
    const main = () => el.querySelector<HTMLButtonElement>('button[aria-label="Send"].is-split-main')!;

    // Full mouse sequence (pointerdown -> mousedown -> mouseup -> click with detail: 1) opens on
    // the first press, does not double-toggle closed on click, and keeps focus in the textarea.
    act(() => {
      caret().dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
      caret().dispatchEvent(new MouseEvent('mouseup', { button: 0, bubbles: true, cancelable: true }));
      caret().dispatchEvent(new MouseEvent('click', { button: 0, detail: 1, bubbles: true, cancelable: true }));
    });
    expect(el.querySelector('.ca-send-menu')).not.toBeNull();
    expect(document.activeElement).toBe(box);

    // Clicking the main Send half while the menu is open closes the menu and resets `open`, so
    // typing again and pressing the caret opens on the very first press (never needing two clicks).
    act(() => {
      main().dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
      main().click();
    });
    await settle();
    expect(el.querySelector('.ca-send-menu')).toBeNull();

    typeInBox(el, 'Second message');
    act(() => {
      // Simulate pressing the caret with slight drift (mousedown only, no click).
      caret().dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
    });
    expect(el.querySelector('.ca-send-menu')).not.toBeNull();

    // Emptying the box disables the split pill and resets `open` so retyping + pressing opens once.
    typeInBox(el, '');
    expect(el.querySelector('.ca-send-menu')).toBeNull();
    typeInBox(el, 'Third message');
    act(() => {
      caret().dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
      caret().dispatchEvent(new MouseEvent('click', { button: 0, detail: 1, bubbles: true, cancelable: true }));
    });
    expect(el.querySelector('.ca-send-menu')).not.toBeNull();

    // Pressing the caret again closes it on one click.
    act(() => {
      caret().dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
      caret().dispatchEvent(new MouseEvent('click', { button: 0, detail: 1, bubbles: true, cancelable: true }));
    });
    expect(el.querySelector('.ca-send-menu')).toBeNull();
  });

  it('lets Escape dismiss the open Send menu on a stoppable working session without arming Stop or cancelling', async () => {
    const s = fx.session({ key: 'claude:claude:d9', status: 'working', live: true, stoppable: true });
    const el = renderSession(s);
    await settle();

    const box = typeInBox(el, 'Follow-up task');
    box.focus();
    const caret = el.querySelector<HTMLButtonElement>('button[aria-label="More send options"]')!;
    act(() => {
      caret.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
      caret.dispatchEvent(new MouseEvent('click', { button: 0, detail: 1, bubbles: true, cancelable: true }));
    });
    expect(el.querySelector('.ca-send-menu')).not.toBeNull();
    expect(document.activeElement).toBe(box);

    // First Escape while the menu is open closes the menu without arming Stop or cancelling.
    act(() => {
      box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    });
    await settle();
    expect(el.querySelector('.ca-send-menu')).toBeNull();
    expect(el.querySelector('.ca-composer-note.is-attn')).toBeNull();
    expect(engine.calls.filter((c) => c.cmd === 'session_cancel')).toHaveLength(0);

    // Second Escape (now with menu closed) arms Stop, and still does not cancel yet.
    act(() => {
      box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    });
    await settle();
    expect(el.querySelector('.ca-composer-note.is-attn')?.textContent).toContain('Esc again stops');
    expect(engine.calls.filter((c) => c.cmd === 'session_cancel')).toHaveLength(0);
  });

  it('advances on ⌘-click of Send (including on the last waiting item) while plain click stays', async () => {
    const onDone = vi.fn();
    const s = fx.session({ key: 'claude:claude:d10', status: 'unread', live: true });
    // Last waiting item (`next: null`, `waiting: true`) still settles on ⌘-click / ⌘⏎.
    const el = renderSession(s, {
      onDone,
      autoAdvance: true,
      queue: { next: null, left: 0, waiting: true, onNext: vi.fn() },
    });
    await settle();

    typeInBox(el, 'Stay first');
    const sendBtn = () => el.querySelector<HTMLButtonElement>('button[aria-label="Send"]')!;
    act(() => sendBtn().click());
    await settle();
    expect(onDone).not.toHaveBeenCalled();

    typeInBox(el, 'Finish and leave');
    act(() => {
      sendBtn().dispatchEvent(new MouseEvent('click', { button: 0, metaKey: true, bubbles: true, cancelable: true }));
    });
    await settle();
    expect(onDone).toHaveBeenCalledWith('sent.');
  });

  it('does not advance past an older open bot ask when settling a concurrent tool approval on the same bot', async () => {
    const onDone = vi.fn();
    const bot: BotItem = {
      id: 'b-combo',
      slug: 'combo',
      name: 'Combo',
      n: 1,
      said: fx.NOW - 60_000,
      paused: false,
      starting: false,
      past: [],
      runs: [],
      triggers: [],
      dashboards: [],
      attached: [],
      asks: [
        {
          id: 'ask-older',
          at: fx.NOW - 120_000,
          title: 'Older open ask',
          questions: [{ question: 'Rotate key?', header: null, multiSelect: false, options: [{ label: 'Yes' }, { label: 'No' }] }],
        },
      ],
      bot: { id: 'b-combo', slug: 'combo', name: 'Combo', account: '', folder: '/r/app', prompt: 'Watch.', may: { send: true, start: true, wake: false } },
    } as unknown as BotItem;
    const s = fx.session({
      key: 'claude:claude:bot-combo',
      status: 'needs',
      asks: false,
      need: 'approval',
      statusSince: fx.NOW - 10_000,
      live: true,
      bot: { id: 'b-combo', slug: 'combo', name: 'Combo', n: 1, current: true, paused: false },
    });

    setupEngine();
    engine.answer('bot_conversation', () => ({ start: 0, entries: [] }));
    engine.answer('session_pending', () => ({ id: 'call-combo', label: 'Bash · `ls`', input: 'ls', cannot: null }));
    engine.answer('session_answer', () => 'Allowed.');
    engine.answer('bot_op', () => ({}));

    const lane = fx.lane({ id: '/r/app', path: '/r/app', sessions: [s] });
    const report = { info: vi.fn(), error: vi.fn() };
    const queue = { next: fx.session({ key: 'claude:claude:next', title: 'Next session' }), left: 1, waiting: true, onNext: vi.fn() };
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    const render = (session: Session) =>
      act(() =>
        root.render(
          <PanelHost
            lanes={[lane]}
            panel={{
              lane,
              session,
              bot,
              apps: fx.board().apps,
              now: fx.NOW,
              onOpen: () => {},
              actions: sessionActions(lane, session, { report, open: () => {}, terminal: 'Ghostty', keys: 'chords' }),
              hotkeys: { next: true },
              keys: true,
              autoAdvance: true,
              onDone,
              queue,
            }}
          />,
        ),
      );
    cleanup = () => {
      act(() => root.unmount());
      el.remove();
    };

    render(s);
    await settle();
    await settle();

    // Settling the tool approval while the older open bot ask is showing must not advance the queue.
    const allowBtn = [...el.querySelectorAll<HTMLButtonElement>('.ca-composer.is-approval .ca-composer-foot button')].find((b) => b.textContent?.includes('Allow'))!;
    expect(allowBtn).toBeDefined();
    act(() => allowBtn.click());
    await settle();
    expect(engine.calls.some((c) => c.cmd === 'session_answer')).toBe(true);
    expect(onDone).not.toHaveBeenCalled();

    // Once the approval clears and the session waits on the bot ask, explicit ⌘⏎ in the box still
    // sends and advances as on main, and answering the ask advances too.
    render({ ...s, asks: true, need: undefined });
    await settle();
    const box = typeInBox(el, 'Check this first');
    act(() => {
      box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', metaKey: true, bubbles: true, cancelable: true }));
    });
    await settle();
    expect(onDone).toHaveBeenCalledWith('sent.');
    onDone.mockClear();

    act(() => el.querySelector<HTMLButtonElement>('.ca-botask-tray .ca-question-choice')!.click());
    const answerBtn = [...el.querySelectorAll<HTMLButtonElement>('.ca-botask-tray .ca-composer-foot button')].find((b) => b.textContent?.includes('Answer'))!;
    act(() => answerBtn.click());
    await settle();
    expect(onDone).toHaveBeenCalledWith('answered.');
  });
});
