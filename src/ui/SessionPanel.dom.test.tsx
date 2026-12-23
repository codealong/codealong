// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import * as contextMenu from '../contextMenu';
import * as fx from '../testing/fixtures';
import { setSessionView } from '../terminals';
import type { BotItem, Lane, TerminalGlance } from '../types';
import { usePrLinks } from './PrLink';
import { SessionPanel, type SessionPanelProps } from './SessionPanel';

let cleanup: (() => void) | null = null;
beforeEach(() => {
  if (typeof globalThis.ResizeObserver === 'undefined') {
    globalThis.ResizeObserver = class {
      observe() {}
      unobserve() {}
      disconnect() {}
    } as unknown as typeof ResizeObserver;
  }
});
afterEach(() => {
  unmount();
});

function unmount() {
  cleanup?.();
  cleanup = null;
}

function setupEngine() {
  engine.answer('device_start_options', () => ({ accounts: [], codexProjects: [], claudeModels: [] }));
  engine.answer('session_way', () => ({ kind: 'typed', app: 'Ghostty' }));
  engine.answer('session_pending', () => null);
  engine.answer('transcript_page', () => ({ items: [], before: null, lastPromptAt: null }));
  engine.answer('terminal_read', () => ({ cols: 80, rows: 24, lines: [], cursor: { col: 0, row: 0, visible: true }, alt: false, closed: false }));
  engine.answer('terminal_windows', () => []);
  engine.answer('kept_sessions', () => []);
  engine.answer('window_keys', () => false);
  engine.answer('listening_status', () => null);
  engine.answer('side_get', () => null);
  engine.answer('tips_dismissed', () => []);
}

function PanelHost({ lanes, panel }: { lanes: Lane[]; panel: SessionPanelProps }) {
  usePrLinks(
    [],
    lanes,
    {
      showSession: () => {},
      openSession: () => {},
      sessionMenu: () => {},
      prMenu: () => {},
    },
    { lanes, todos: [] },
  );
  return <SessionPanel {...panel} />;
}

/** `answers` says what the engine answers besides, before the panel first asks. */
function renderPanel(lanes: Lane[], panel: SessionPanelProps, answers?: () => void): HTMLDivElement {
  setupEngine();
  answers?.();
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() => root.render(<PanelHost lanes={lanes} panel={panel} />));
  cleanup = () => {
    act(() => root.unmount());
    el.remove();
  };
  return el;
}

describe('SessionPanel turn blockers', () => {
  it('keeps an active account limit blocker visible when switching to the embedded Terminal view', async () => {
    const session = fx.session({ key: 'claude:claude:term-s1', account: 'claude', status: 'idle', live: true });
    const lane = fx.lane({ id: '/r/app', path: '/r/app', sessions: [session] });
    const home: TerminalGlance = { id: 'term-1', session: session.key, title: 'claude', shell: 'zsh', folder: '/r/app', startedAt: fx.NOW - 60_000, running: true, hosts: true };
    setSessionView(session.key, 'conversation');

    const el = renderPanel([lane], {
      lane,
      session,
      apps: fx.board().apps,
      now: fx.NOW,
      onOpen: () => {},
      terminals: [home],
      accountLimit: { account: 'claude', meter: 'week', resetsAt: fx.NOW + 3 * 3_600_000, spendCapped: false, refused: false },
    });
    await settle();

    expect(el.querySelector('.ca-blocker.is-warn .ca-blocker-title')?.textContent).toBe('claude at weekly limit · lifts in 3h');
    const termTab = [...el.querySelectorAll<HTMLButtonElement>('.ca-sessview-seg button')].find((b) => b.textContent?.includes('Terminal'));
    expect(termTab).toBeDefined();
    act(() => termTab!.click());
    await settle();

    expect(el.querySelector('.ca-sessterm')).not.toBeNull();
    expect(el.querySelector('.ca-blocker.is-warn .ca-blocker-title')?.textContent).toBe('claude at weekly limit · lifts in 3h');
    setSessionView(session.key, 'conversation');
  });

  it('suppresses the original session’s stale limit blocker when the reply box sends to a healthy moved copy', async () => {
    const copy = fx.session({
      key: 'claude:claude2:moved-copy',
      id: 'moved-copy',
      account: 'claude2',
      status: 'idle',
      live: true,
      title: 'Checkout fix',
    });
    const original = fx.session({
      key: 'claude:claude:moved-orig',
      id: 'moved-orig',
      account: 'claude',
      status: 'error',
      archived: true,
      live: false,
      title: 'Checkout fix',
      movedTo: copy.key,
      limit: { meter: 'week', resetsAt: fx.NOW + 5 * 3_600_000, at: fx.NOW - 60_000, moveTo: null },
    });
    const lane = fx.lane({ id: '/r/app', path: '/r/app', sessions: [original, copy] });

    const el = renderPanel([lane], {
      lane,
      session: original,
      apps: fx.board().apps,
      now: fx.NOW,
      onOpen: () => {},
    });
    await settle();

    expect(el.querySelector('.ca-movednote')).not.toBeNull();
    expect(el.querySelector('.ca-blocker')).toBeNull();
  });
});

describe('SessionPanel for a session on another Mac', () => {
  it('has a drawer of its terminals there, read from it, which stay in this window', async () => {
    const key = '@a1b2c3d4e5:claude:claude:mini-s1';
    const session = fx.session({ key, account: 'claude', status: 'idle', live: true });
    const lane = fx.lane({ id: '@a1b2c3d4e5:/Users/me/projects/northwind-app', path: '/Users/me/projects/northwind-app', sessions: [session] });
    const there: TerminalGlance = { id: '@a1b2c3d4e5:t-1', session: key, title: '', shell: 'zsh', folder: '~/projects/northwind-app', startedAt: fx.NOW - 60_000, running: true, program: 'npm' };
    const el = renderPanel(
      [lane],
      { lane, session, apps: fx.board().apps, now: fx.NOW, onOpen: () => {}, device: fx.deviceView({ short: 'a1b2c3d4e5', online: true, remoteControl: true, terminals: true }) },
      () => engine.answer('session_terminals', [there]),
    );
    await settle();

    expect(engine.sent('session_terminals')).toEqual([{ key }]);
    const tab = el.querySelector<HTMLButtonElement>('.ca-termtab-name');
    expect(tab?.querySelector('.ca-termtab-label')?.textContent).toBe('npm');
    expect(el.querySelector('[aria-label="New terminal"]')?.getAttribute('title')).toBe('New terminal in this session’s folder, on its machine');
    act(() => tab!.click());
    await settle();
    expect(el.querySelector('.ca-term')).not.toBeNull();
    expect(el.querySelector('[aria-label="Pop it out"]')).toBeNull();
  });

  it('has none from a Mac that doesn’t show its terminals here', async () => {
    const key = '@a1b2c3d4e5:claude:claude:mini-s2';
    const session = fx.session({ key, account: 'claude', status: 'idle', live: true });
    const lane = fx.lane({ id: '@a1b2c3d4e5:/Users/me/projects/northwind-app', path: '/Users/me/projects/northwind-app', sessions: [session] });
    const el = renderPanel([lane], { lane, session, apps: fx.board().apps, now: fx.NOW, onOpen: () => {}, device: fx.deviceView({ short: 'a1b2c3d4e5', online: true }) });
    await settle();
    expect(engine.sent('session_terminals')).toEqual([]);
    expect(el.querySelector('.ca-termdrawer')).toBeNull();
  });

  it('gives shell blocks Run when the remote Mac advertises runs and has remote control on', async () => {
    const key = '@a1b2c3d4e5:claude:claude:mini-run';
    const session = fx.session({ key, account: 'claude', cwd: '/Users/me/projects/northwind-app', status: 'idle', live: true });
    const lane = fx.lane({ id: '@a1b2c3d4e5:/Users/me/projects/northwind-app', path: '/Users/me/projects/northwind-app', sessions: [session] });
    engine.answer('session_page', () => ({ items: [{ kind: 'agent', text: 'Run this:\n\n```zsh\necho hi\n```', at: fx.NOW - 60_000 }], before: null, after: 0, key }));
    engine.answer('run_command', 'Running');
    const el = renderPanel([lane], {
      lane,
      session,
      apps: fx.board().apps,
      now: fx.NOW,
      onOpen: () => {},
      device: fx.deviceView({ short: 'a1b2c3d4e5', name: 'Mac mini', online: true, remoteControl: true, runs: true }),
    });
    await settle();
    await settle();
    const run = el.querySelector<HTMLButtonElement>('.ca-codeblock button[aria-label^="Run on Mac mini"]');
    expect(run).not.toBeNull();
    act(() => run!.click());
    await settle();
    expect(engine.sent('run_command')).toEqual([expect.objectContaining({ key, folder: '/Users/me/projects/northwind-app', text: 'echo hi', block: true })]);
  });

  it('hides Run on shell blocks when the remote Mac has not updated to advertise runs', async () => {
    const key = '@a1b2c3d4e5:claude:claude:mini-old';
    const session = fx.session({ key, account: 'claude', cwd: '/Users/me/projects/northwind-app', status: 'idle', live: true });
    const lane = fx.lane({ id: '@a1b2c3d4e5:/Users/me/projects/northwind-app', path: '/Users/me/projects/northwind-app', sessions: [session] });
    engine.answer('session_page', () => ({ items: [{ kind: 'agent', text: 'Run this:\n\n```zsh\necho hi\n```', at: fx.NOW - 60_000 }], before: null, after: 0, key }));
    const el = renderPanel([lane], {
      lane,
      session,
      apps: fx.board().apps,
      now: fx.NOW,
      onOpen: () => {},
      device: fx.deviceView({ short: 'a1b2c3d4e5', name: 'Mac mini', online: true, remoteControl: true, terminals: true }),
    });
    await settle();
    await settle();
    expect(el.querySelector('.ca-codeblock')).not.toBeNull();
    expect(el.querySelector('.ca-codeblock button[aria-label^="Run "]')).toBeNull();
  });

  it('runs a ! command on the remote Mac when it advertises runs, and sends it as a message when it does not', async () => {
    const keyRuns = '@a1b2c3d4e5:claude:claude:mini-bang-run';
    const sessionRuns = fx.session({ key: keyRuns, account: 'claude', cwd: '/Users/me/projects/northwind-app', status: 'idle', live: true });
    const laneRuns = fx.lane({ id: '@a1b2c3d4e5:/Users/me/projects/northwind-app', path: '/Users/me/projects/northwind-app', sessions: [sessionRuns] });
    engine.answer('run_command', 'Running');
    engine.answer('send_to_session', () => ({ sent: true, message: 'Sent.', opened: false }));
    const setValue = (input: HTMLTextAreaElement, value: string) => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')?.set?.call(input, value);
      input.dispatchEvent(new Event('input', { bubbles: true }));
    };

    const elRuns = renderPanel([laneRuns], {
      lane: laneRuns,
      session: sessionRuns,
      apps: fx.board().apps,
      now: fx.NOW,
      onOpen: () => {},
      device: fx.deviceView({ short: 'a1b2c3d4e5', name: 'Mac mini', online: true, remoteControl: true, runs: true }),
    });
    await settle();
    const boxRuns = elRuns.querySelector<HTMLTextAreaElement>('.ca-composer-field textarea')!;
    act(() => setValue(boxRuns, '! echo hi'));
    await settle();
    act(() => {
      boxRuns.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    });
    await settle();
    expect(engine.sent('run_command')).toEqual([expect.objectContaining({ key: keyRuns, folder: '/Users/me/projects/northwind-app', text: '! echo hi', block: false })]);
    expect(engine.sent('send_to_session')).toEqual([]);

    const keyOld = '@a1b2c3d4e5:claude:claude:mini-bang-old';
    const sessionOld = fx.session({ key: keyOld, account: 'claude', cwd: '/Users/me/projects/northwind-app', status: 'idle', live: true });
    const laneOld = fx.lane({ id: '@a1b2c3d4e5:/Users/me/projects/northwind-app', path: '/Users/me/projects/northwind-app', sessions: [sessionOld] });
    const elOld = renderPanel([laneOld], {
      lane: laneOld,
      session: sessionOld,
      apps: fx.board().apps,
      now: fx.NOW,
      onOpen: () => {},
      device: fx.deviceView({ short: 'a1b2c3d4e5', name: 'Mac mini', online: true, remoteControl: true, terminals: true }),
    });
    await settle();
    const boxOld = elOld.querySelector<HTMLTextAreaElement>('.ca-composer-field textarea')!;
    act(() => setValue(boxOld, '! echo hi'));
    await settle();
    act(() => {
      boxOld.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    });
    await settle();
    expect(engine.sent('send_to_session')).toEqual([expect.objectContaining({ key: keyOld, text: '! echo hi' })]);
  });
});

describe('SessionPanel for a bot', () => {
  it('gives a shell block in the bot’s conversation Run, for its session in its folder', async () => {
    const session = fx.session({ key: 'antigravity:antigravity:kestrel-bot', harness: 'antigravity', account: 'antigravity', cwd: '/r/kestrel', status: 'idle', live: true, bot: { id: 'b-kestrel', slug: 'kestrel', name: 'Kestrel', n: 1, current: true } });
    const lane = fx.lane({ id: '/r/kestrel', path: '/r/kestrel', sessions: [session] });
    const bot: BotItem = { id: 'b-kestrel', slug: 'kestrel', name: 'Kestrel', prompt: 'Keep watch.', folder: '/r/kestrel', account: 'antigravity', freshAfter: '', quiet: true, paused: false, may: { send: true, start: true, wake: false }, createdAt: 0, updatedAt: 0, n: 1, waiting: 0, triggers: [], past: [], runs: [], notes: '/n.md', session: session.key };
    engine.answer('bot_conversation', { entries: [{ kind: 'reply', at: fx.NOW - 60_000, text: 'Paste this:\n\n```zsh\necho hi\n```', session: session.key, n: 1 }], start: 0 });
    engine.answer('run_command', 'Running');
    const el = renderPanel([lane], { lane, session, bot, apps: fx.board().apps, now: fx.NOW, onOpen: () => {} });
    await settle();

    const block = el.querySelector('.ca-botconv .ca-codeblock');
    expect(block).not.toBeNull();
    const run = block!.querySelector<HTMLButtonElement>('button[aria-label^="Run "]');
    expect(run).not.toBeNull();
    act(() => run!.click());
    await settle();
    expect(engine.sent('run_command')).toEqual([expect.objectContaining({ key: session.key, folder: '/r/kestrel', text: 'echo hi', block: true })]);
  });

  it('gives shell blocks in a bot’s yellow ask card Run (both context and question), and keeps non-shell blocks Copy-only', async () => {
    const session = fx.session({ key: 'claude:claude:spot-bot', account: 'claude', cwd: '/r/spot', status: 'idle', live: true, bot: { id: 'b-spot', slug: 'spotbot', name: 'Spotbot', n: 1, current: true } });
    const lane = fx.lane({ id: '/r/spot', path: '/r/spot', sessions: [session] });
    const cmd = '/opt/homebrew/bin/corepack enable && yarn --version';
    const ctxCmd = 'which yarn';
    const bot: BotItem = {
      id: 'b-spot',
      slug: 'spotbot',
      name: 'Spotbot',
      prompt: 'Keep watch.',
      folder: '/r/spot',
      account: 'claude',
      freshAfter: '',
      quiet: true,
      paused: false,
      may: { send: true, start: true, wake: false },
      createdAt: 0,
      updatedAt: 0,
      n: 1,
      waiting: 0,
      triggers: [],
      past: [],
      runs: [],
      notes: '/n.md',
      session: session.key,
      asks: [
        {
          id: 'ask-run',
          at: fx.NOW - 60_000,
          text: 'Check first:\n\n```sh\n' + ctxCmd + '\n```',
          questions: [
            {
              question: 'Please run it in your terminal:\n\n```bash\n' + cmd + '\n```\n\nExpected output:\n\n```json\n{"yarn":"4.18.0"}\n```',
              options: [{ label: 'I ran it' }, { label: 'It didn’t work' }],
            },
          ],
        },
      ],
    };
    engine.answer('bot_conversation', { entries: [], start: 0 });
    engine.answer('run_command', 'Running');
    const el = renderPanel([lane], { lane, session, bot, apps: fx.board().apps, now: fx.NOW, onOpen: () => {} });
    await settle();

    const blocks = [...el.querySelectorAll('.ca-botask-tray .ca-codeblock')];
    expect(blocks).toHaveLength(3);
    const ctxRun = blocks[0].querySelector<HTMLButtonElement>('button[aria-label^="Run "]');
    const qRun = blocks[1].querySelector<HTMLButtonElement>('button[aria-label^="Run "]');
    expect(ctxRun).not.toBeNull();
    expect(qRun).not.toBeNull();
    expect(blocks[2].querySelector('button[aria-label^="Run "]')).toBeNull();
    expect(blocks[2].querySelector('button[aria-label="Copy"]')).not.toBeNull();

    act(() => qRun!.click());
    await settle();
    expect(engine.sent('run_command')).toEqual([expect.objectContaining({ key: session.key, folder: '/r/spot', text: cmd, block: true })]);

    act(() => ctxRun!.click());
    await settle();
    expect(engine.sent('run_command')[1]).toEqual(expect.objectContaining({ key: session.key, folder: '/r/spot', text: ctxCmd, block: true }));
  });

  it('gives shell blocks in a remote bot’s yellow ask card Run only when its Mac advertises runs', async () => {
    const key = '@a1b2c3d4e5:claude:claude:spot-remote';
    const session = fx.session({ key, account: 'claude', cwd: '/Users/me/projects/spot', status: 'idle', live: true, bot: { id: '@a1b2c3d4e5:b-spot', slug: 'spotbot', name: 'Spotbot', n: 1, current: true } });
    const lane = fx.lane({ id: '@a1b2c3d4e5:/Users/me/projects/spot', path: '/Users/me/projects/spot', sessions: [session] });
    const bot: BotItem = {
      id: '@a1b2c3d4e5:b-spot',
      slug: 'spotbot',
      name: 'Spotbot',
      prompt: 'Keep watch.',
      folder: '/Users/me/projects/spot',
      account: 'claude',
      freshAfter: '',
      quiet: true,
      paused: false,
      may: { send: true, start: true, wake: false },
      createdAt: 0,
      updatedAt: 0,
      n: 1,
      waiting: 0,
      triggers: [],
      past: [],
      runs: [],
      notes: '/n.md',
      session: key,
      asks: [
        {
          id: 'ask-remote',
          at: fx.NOW - 60_000,
          questions: [{ question: 'Run this:\n\n```bash\nyarn --version\n```', options: [{ label: 'Done' }] }],
        },
      ],
    };
    engine.answer('bot_conversation', { entries: [], start: 0 });
    engine.answer('run_command', 'Running');

    const elCan = renderPanel([lane], {
      lane,
      session,
      bot,
      apps: fx.board().apps,
      now: fx.NOW,
      onOpen: () => {},
      device: fx.deviceView({ short: 'a1b2c3d4e5', name: 'Mac mini', online: true, remoteControl: true, delegation: true, runs: true }),
    });
    await settle();
    const runBtn = elCan.querySelector<HTMLButtonElement>('.ca-botask-tray .ca-codeblock button[aria-label^="Run on Mac mini"]');
    expect(runBtn).not.toBeNull();
    act(() => runBtn!.click());
    await settle();
    expect(engine.sent('run_command')).toEqual([expect.objectContaining({ key, folder: '/Users/me/projects/spot', text: 'yarn --version', block: true })]);

    unmount();
    const elOld = renderPanel([lane], {
      lane,
      session,
      bot,
      apps: fx.board().apps,
      now: fx.NOW,
      onOpen: () => {},
      device: fx.deviceView({ short: 'a1b2c3d4e5', name: 'Mac mini', online: true, remoteControl: true, delegation: true, terminals: true }),
    });
    await settle();
    expect(elOld.querySelector('.ca-botask-tray .ca-codeblock')).not.toBeNull();
    expect(elOld.querySelector('.ca-botask-tray .ca-codeblock button[aria-label^="Run "]')).toBeNull();
  });
});

describe('SessionPanel yellow approval cards and side conversations', () => {
  it('gives shell blocks in pending question and plan cards Run, while keeping tool-call approval inputs and side conversations Copy-only', async () => {
    const session = fx.session({ key: 'claude:claude:ask-run', account: 'claude', cwd: '/r/app', status: 'needs', asks: false, live: true });
    const lane = fx.lane({ id: '/r/app', path: '/r/app', sessions: [session] });

    // 1. Pending question yellow card (shell block in question gets Run; held peer messages under
    // it haven't been delivered yet so their shell blocks keep Copy alone).
    const elQ = renderPanel([lane], { lane, session, apps: fx.board().apps, now: fx.NOW, onOpen: () => {} }, () => {
      engine.answer('session_pending', () => ({
        id: 'q-1',
        label: 'Asks you',
        input: '',
        questions: [{ question: 'Try running:\n\n```zsh\nnpm test\n```', options: [{ label: 'Passed' }, { label: 'Failed' }] }],
        held: [{ id: 'held-1', from: 'Other', text: 'Run later:\n\n```bash\necho held\n```', at: fx.NOW - 10_000 }],
      }));
      engine.answer('run_command', 'Running');
    });
    await settle();
    const qRun = elQ.querySelector<HTMLButtonElement>('.ca-composer.is-questions .ca-question .ca-codeblock button[aria-label^="Run "]');
    expect(qRun).not.toBeNull();
    act(() => qRun!.click());
    await settle();
    expect(engine.sent('run_command')).toEqual([expect.objectContaining({ key: session.key, folder: '/r/app', text: 'npm test', block: true })]);
    const heldBlock = elQ.querySelector('.ca-held .ca-codeblock');
    expect(heldBlock).not.toBeNull();
    expect(heldBlock!.querySelector('button[aria-label="Copy"]')).not.toBeNull();
    expect(heldBlock!.querySelector('button[aria-label^="Run "]')).toBeNull();
    unmount();

    // 2. Pending plan yellow card.
    const elPlan = renderPanel([lane], { lane, session, apps: fx.board().apps, now: fx.NOW, onOpen: () => {} }, () => {
      engine.answer('session_pending', () => ({
        id: 'plan-1',
        label: 'Plan',
        input: 'Steps:\n\n```bash\ncargo test\n```',
        plan: true,
      }));
      engine.answer('run_command', 'Running');
    });
    await settle();
    const planRun = elPlan.querySelector<HTMLButtonElement>('.ca-approval-plan .ca-codeblock button[aria-label^="Run "]');
    expect(planRun).not.toBeNull();
    act(() => planRun!.click());
    await settle();
    expect(engine.sent('run_command')[1]).toEqual(expect.objectContaining({ key: session.key, folder: '/r/app', text: 'cargo test', block: true }));
    unmount();

    // 3. Unapproved peer message (Deliver) and boundary-crossing message (Send) keep Copy alone.
    const elMsg = renderPanel([lane], { lane, session, apps: fx.board().apps, now: fx.NOW, onOpen: () => {} }, () => {
      engine.answer('session_pending', () => ({
        id: 'msg-1',
        label: 'Message from “Helper”',
        input: 'Please run:\n\n```bash\necho peer\n```',
        message: true,
      }));
    });
    await settle();
    expect(elMsg.querySelector('.ca-approval-plan .ca-codeblock button[aria-label="Copy"]')).not.toBeNull();
    expect(elMsg.querySelector('.ca-approval-plan .ca-codeblock button[aria-label^="Run "]')).toBeNull();
    unmount();

    const elLeaves = renderPanel([lane], { lane, session, apps: fx.board().apps, now: fx.NOW, onOpen: () => {} }, () => {
      engine.answer('session_pending', () => ({
        id: 'leaves-1',
        label: 'Send message to “Outside”',
        input: 'Try this:\n\n```bash\necho outside\n```',
        leaves: { key: 'claude:claude:outside', group: 'prod' },
      }));
    });
    await settle();
    expect(elLeaves.querySelector('.ca-approval-plan .ca-codeblock button[aria-label="Copy"]')).not.toBeNull();
    expect(elLeaves.querySelector('.ca-approval-plan .ca-codeblock button[aria-label^="Run "]')).toBeNull();
    unmount();

    // 4. Pending Bash tool-call approval keeps Copy alone (Allow runs it), and SideStrip keeps
    // Copy alone (side conversations stay invisible to the session).
    const elTool = renderPanel([lane], { lane, session, apps: fx.board().apps, now: fx.NOW, onOpen: () => {} }, () => {
      engine.answer('session_pending', () => ({ id: 'bash-1', label: 'Bash', input: 'rm -rf dist' }));
      engine.answer('side_get', () => ({
        id: 'side-1',
        key: session.key,
        turns: [{ question: 'How do I check?', answer: 'Run:\n\n```bash\ngit status\n```', done: true }],
        running: false,
        ended: false,
      }));
    });
    await settle();
    const approvalBlock = elTool.querySelector('.ca-composer.is-approval .ca-codeblock');
    expect(approvalBlock).not.toBeNull();
    expect(approvalBlock!.querySelector('button[aria-label="Copy"]')).not.toBeNull();
    expect(approvalBlock!.querySelector('button[aria-label^="Run "]')).toBeNull();

    const sideBlock = elTool.querySelector('.ca-sidestrip .ca-codeblock');
    expect(sideBlock).not.toBeNull();
    expect(sideBlock!.querySelector('button[aria-label="Copy"]')).not.toBeNull();
    expect(sideBlock!.querySelector('button[aria-label^="Run "]')).toBeNull();
  });

  it('targets the moved copy’s session and folder when running a shell block from its approval card', async () => {
    const copy = fx.session({ key: 'claude:claude2:moved-copy-q', id: 'moved-copy-q', account: 'claude2', cwd: '/r/copy-wt', status: 'needs', asks: false, live: true });
    const original = fx.session({ key: 'claude:claude:moved-orig-q', id: 'moved-orig-q', account: 'claude', cwd: '/r/orig-wt', status: 'idle', archived: true, live: false, movedTo: copy.key });
    const origLane = fx.lane({ id: '/r/orig-wt', path: '/r/orig-wt', sessions: [original] });
    const copyLane = fx.lane({ id: '/r/copy-wt', path: '/r/copy-wt', sessions: [copy] });
    const el = renderPanel([origLane, copyLane], { lane: origLane, session: original, apps: fx.board().apps, now: fx.NOW, onOpen: () => {} }, () => {
      engine.answer('session_pending', (args: Record<string, unknown>) =>
        args.key === copy.key
          ? { id: 'q-copy', label: 'Asks you', input: '', questions: [{ question: 'Check:\n\n```sh\necho ok\n```', options: [{ label: 'Yes' }] }] }
          : null,
      );
      engine.answer('run_command', 'Running');
    });
    await settle();
    const runBtn = el.querySelector<HTMLButtonElement>('.ca-composer.is-questions .ca-codeblock button[aria-label^="Run "]');
    expect(runBtn).not.toBeNull();
    act(() => runBtn!.click());
    await settle();
    expect(engine.sent('run_command')).toEqual([expect.objectContaining({ key: copy.key, folder: '/r/copy-wt', text: 'echo ok', block: true })]);
  });
});

describe('SessionPanel in a card', () => {
  // A card's report goes to the bar's pill for its session (cardHost.ts), which a kept session's
  // window or a hidden bar leaves unseen: a file that won't open says so beside it there.
  it('says why a file in its conversation won’t open beside the file, not to the card’s report', async () => {
    const PLAN = '/Users/me/projects/northwind/plan.pdf';
    const session = fx.session({ key: 'claude:claude:card-files', account: 'claude', status: 'idle', live: true });
    const lane = fx.lane({ id: '/r/app', path: '/r/app', sessions: [session] });
    const reported: string[] = [];
    const el = renderPanel([lane], { lane, session, apps: fx.board().apps, now: fx.NOW, onOpen: () => {}, variant: 'card', report: { error: (m) => reported.push(m), info: () => {} } }, () => {
      engine.answer('path_kinds', (args: Record<string, unknown>) => (args.paths as string[]).map((p) => (p === PLAN ? 'file' : null)));
      engine.answer('session_page', () => ({ items: [{ kind: 'agent', text: `The plan is in [plan.pdf](<${PLAN}>).`, at: fx.NOW - 60_000 }], before: null, after: 0, key: session.key }));
      engine.answer('open_file', () => {
        throw new Error('plan.pdf isn’t on this machine any more.');
      });
    });
    await settle();
    await settle();
    const link = [...el.querySelectorAll<HTMLAnchorElement>('a.ca-md-a')].find((a) => a.textContent === 'plan.pdf');
    expect(link).toBeDefined();
    engine.answer('your_editor', () => ({ id: 'zed', name: 'Zed' }));
    engine.answer('your_terminal', () => ({ id: 'codealong', name: 'Codealong' }));
    const menu = vi.spyOn(contextMenu, 'showContextMenu').mockImplementation(async (spec) => {
      spec.find((i): i is contextMenu.MenuAction => i !== 'separator' && !('items' in i) && i.label === 'Open')!.run();
    });
    act(() => link?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));
    await settle();
    await settle();
    menu.mockRestore();
    expect(el.querySelector('.ca-md-file-why')?.textContent).toBe('plan.pdf isn’t on this machine any more.');
    expect(reported).toEqual([]);
  });
});
