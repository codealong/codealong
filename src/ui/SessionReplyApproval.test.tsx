// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import * as fx from '../testing/fixtures';
import type { MoveFollow } from '../handoff';
import type { Pending, Session } from '../types';
import { Reply } from './SessionReply';

function renderReply(
  session: Session,
  deviceName?: string,
  onFollowMove?: (copy: Promise<MoveFollow>) => void,
  onAnswered?: (said: string) => void,
  keys = false,
) {
  engine.answer('device_start_options', () => ({ accounts: [], codexProjects: [], claudeModels: [] }));
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  const onOpen = vi.fn();
  act(() => {
    const device = deviceName ? { name: deviceName, short: 'a1b2c3d4e5', color: 'teal', online: true, lastSeen: null, linkedBack: true } : null;
    root.render(createElement(Reply, { session, terminal: 'Rex', device, onOpen, onFollowMove, onAnswered, keys }));
  });
  return {
    host,
    onOpen,
    unmount: () => {
      act(() => root.unmount());
      host.remove();
    },
  };
}

const waiting = (over: Partial<Session> = {}): Session =>
  fx.session({
    key: '@mini:codex:codex:01a2097b',
    harness: 'codex',
    account: 'codex',
    status: 'needs',
    live: true,
    surface: 'cli',
    terminal: undefined,
    asks: false,
    hosted: false,
    ...over,
  });

describe('Reading a hosted tool call before allowing it', () => {
  const code = "const app = await cua.getApp('Atlas')\n  await app.getState()";
  const title = 'Finding the export menu in Atlas';
  const request = { server: 'cua_repl', tool: 'js', arguments: { code, title } };
  const input = JSON.stringify(request, null, 2);
  const pending: Pending = { id: 'call-export', label: 'cua_repl: js', input, cannot: null, always: true };

  async function show(over: Partial<Pending> = {}) {
    engine.answer('session_pending', () => ({ ...pending, ...over }));
    engine.answer('session_way', () => ({ kind: 'hosted' }));
    const reply = renderReply(waiting({ hosted: true }), 'Mac mini');
    await settle();
    await settle();
    return reply;
  }

  it('leads with the description and exact code, keeps the tool visible and lets you inspect the original request', async () => {
    const { host, unmount } = await show();
    const label = host.querySelector('.ca-approval-label');
    expect(label?.textContent).toBe(title + ' ' + pending.label);
    const body = () => host.querySelector('.ca-approval-input')?.textContent;
    expect(body()).toBe(code);
    const toggle = host.querySelector<HTMLButtonElement>('.ca-approval-head button')!;
    expect(toggle.textContent).toBe('Show JSON');
    act(() => toggle.click());
    expect(body()).toBe(input);
    expect(toggle.textContent).toBe('Show code');
    act(() => toggle.click());
    expect(body()).toBe(code);
    expect(engine.sent('session_answer')).toHaveLength(0);
    engine.answer('session_answer', () => 'Allowed once.');
    const allow = host.querySelector<HTMLButtonElement>('.is-approval .ca-composer-foot .ca-btn--primary')!;
    act(() => allow.click());
    await settle();
    expect(engine.sent('session_answer')).toMatchObject([{ id: pending.id, answer: 'allow' }]);
    unmount();
  });

  it('shows a timeout and keeps the title literal even when the call has to be answered elsewhere', async () => {
    const literal = 'Read <b>Atlas</b>';
    const { host, unmount } = await show({
      cannot: 'Answer on the other device.',
      input: JSON.stringify({ ...request, arguments: { title: literal, code, timeout_ms: 12000 } }),
    });
    expect(host.querySelector('.ca-approval-label')?.textContent).toContain(literal);
    expect(host.querySelector('.ca-approval-tool')?.textContent).toContain('12000 ms timeout');
    expect(host.querySelector('.ca-approval-input')?.textContent).toBe(code);
    expect(host.querySelector('.is-approval .ca-composer-foot button')).toBeNull();
    unmount();
  });

  it.each([
    '{unfinished',
    JSON.stringify({ ...request, tool: 'other' }),
    JSON.stringify({ ...request, extra: true }),
    JSON.stringify({ ...request, arguments: { code, title, target: 'alternate' } }),
    JSON.stringify({ ...request, arguments: { title } }),
    JSON.stringify({ ...request, arguments: { title: ' ', code } }),
    JSON.stringify({ ...request, arguments: { title, code, timeout_ms: 'unknown' } }),
  ])('leaves the full input visible for %s', async (input) => {
    const { host, unmount } = await show({ input });
    expect(host.querySelector('.ca-approval-label')?.textContent).toBe(pending.label);
    expect(host.querySelector('.ca-approval-input')?.textContent).toBe(input);
    expect(host.querySelector('.ca-approval-head button')).toBeNull();
    unmount();
  });
});

describe('Reply approval box on another device', () => {
  it('shows the remote device name without a broken local terminal button when pending is null', async () => {
    engine.answer('session_pending', () => null);
    engine.answer('session_way', () => ({ kind: 'typed', app: 'tmux' }));
    const { host, unmount } = renderReply(waiting(), 'Gordon’s Mac mini');
    await settle();
    await settle();

    const bar = host.querySelector('.ca-composer.is-waiting');
    expect(bar?.textContent).toContain('Answer on Gordon’s Mac mini');
    expect(bar?.textContent).not.toContain('Rex');
    expect(bar?.querySelector('button')).toBeNull();
    // The box says which Mac it sends to, left of its account and model.
    const badge = host.querySelector('.ca-composer-buttons > .ca-devbadge');
    expect(badge?.textContent).toContain('Mac mini');
    unmount();
  });

  it('shows the remote place and keeps pending.cannot in the tooltip when unanswerable', async () => {
    const cannot: Pending = {
      id: 'p1',
      label: 'Edit files',
      input: '/private/tmp/check.py',
      cannot: 'Codex asks in its own window; answer it there.',
    };
    engine.answer('session_pending', () => cannot);
    engine.answer('session_way', () => ({ kind: 'codex-app' }));
    const { host, unmount } = renderReply(waiting({ surface: 'app' }), 'Gordon’s Mac mini');
    await settle();
    await settle();

    const box = host.querySelector('.ca-composer.is-approval.is-elsewhere');
    const note = box?.querySelector('.ca-composer-note');
    expect(note?.textContent).toBe('Answer in Codex on Gordon’s Mac mini');
    expect(note?.getAttribute('title')).toBe(cannot.cannot);
    expect(box?.querySelector('.ca-composer-foot button')).toBeNull();
    unmount();
  });

  it('shows Allow, Always, and Deny for a remote screen-read Codex approval', async () => {
    const screenPending: Pending = {
      id: 'screen:42:abcdef0123456789',
      label: 'Edit files',
      input: '/private/tmp/codealong-codex-model-check.py (+5 -2)',
      cannot: null,
      always: true,
      alwaysRule: "Yes, and don't ask again for these files",
    };
    engine.answer('session_pending', () => screenPending);
    engine.answer('session_way', () => ({ kind: 'typed', app: 'tmux' }));
    const { host, unmount } = renderReply(waiting(), 'Gordon’s Mac mini');
    await settle();
    await settle();

    const buttons = [...host.querySelectorAll('.ca-composer.is-approval .ca-composer-foot button')].map((b) => b.textContent?.trim());
    expect(buttons.some((b) => b?.includes('Deny'))).toBe(true);
    expect(buttons.some((b) => b?.includes('Always'))).toBe(true);
    expect(buttons.some((b) => b?.includes('Allow'))).toBe(true);
    unmount();
  });

  it('still shows Answer in Rex for a local session when pending is null', async () => {
    engine.answer('session_pending', () => null);
    engine.answer('session_way', () => ({ kind: 'typed', app: 'Rex' }));
    const { host, unmount } = renderReply(waiting({ key: 'codex:codex:local-1' }));
    await settle();
    await settle();

    const button = host.querySelector('.ca-composer.is-waiting button');
    expect(button?.textContent).toContain('Answer in Rex');
    // This Mac's own session says no device in its box.
    expect(host.querySelector('.ca-devbadge')).toBeNull();
    unmount();
  });

  it('shows Move and Deny with an escalation warning for an agent self-move confirmation', async () => {
    const movePending: Pending = {
      id: 'move-1',
      label: 'Move to work-claude for Slack · skips permission prompts',
      input: 'Check #eng-ops in Slack for the outage thread',
      cannot: null,
      moveTo: { account: 'work-claude', harness: 'Claude Code', mcp: 'Slack', escalates: true, native: true },
    };
    engine.answer('session_pending', () => movePending);
    engine.answer('session_way', () => ({ kind: 'typed', app: 'Rex' }));
    const { host, unmount } = renderReply(waiting({ key: 'claude:personal:local-1', harness: 'claude', account: 'personal' }));
    await settle();
    await settle();

    const box = host.querySelector('.ca-composer.is-approval');
    expect(box?.querySelector('.ca-approval-head')?.textContent).toContain('Move to work-claude for Slack');
    expect(box?.querySelector('.ca-approval-plan')?.textContent).toContain('Check #eng-ops in Slack');
    const note = box?.querySelector('.ca-composer-note');
    expect(note?.classList.contains('is-error')).toBe(true);
    expect(note?.textContent).toContain('work-claude skips permission prompts');
    const buttons = [...(box?.querySelectorAll('.ca-composer-foot button') ?? [])].map((b) => b.textContent?.trim());
    expect(buttons.some((b) => b?.includes('Deny'))).toBe(true);
    expect(buttons.some((b) => b?.includes('Move'))).toBe(true);
    expect(buttons.some((b) => b?.includes('Always'))).toBe(false);
    unmount();
  });

  it('shows Resume & send and Deny for a held message to a stopped session, and delivers on click', async () => {
    const wakePending: Pending = {
      id: 'wake-1',
      label: 'Resume & send from “Launch checklist helper”',
      input: 'Production now runs `a9f4de8c5`; rebuild the launcher before Tuesday.',
      cannot: null,
      message: true,
      fromKey: 'claude:claude:868e1574',
      wake: { place: 'in the background', escalates: false },
    };
    engine.answer('session_pending', () => wakePending);
    engine.answer('session_way', () => ({ kind: 'resume', app: 'Rex' }));
    engine.answer('session_answer', () => 'Resumed “workspace sso policy continuity” in the background.');
    const { host, unmount } = renderReply(
      waiting({ key: 'claude:claude2:67806074', harness: 'claude', account: 'claude2', live: false, need: 'message' }),
    );
    await settle();
    await settle();

    const box = host.querySelector('.ca-composer.is-approval');
    expect(box?.querySelector('.ca-approval-head')?.textContent).toContain('Resume & send from “Launch checklist helper”');
    expect(box?.querySelector('.ca-approval-plan')?.textContent).toContain('Production now runs');
    const note = box?.querySelector('.ca-composer-note');
    expect(note?.classList.contains('is-error')).toBe(false);
    expect(note?.textContent).toBe('It isn’t running. Resumes in the background with this message.');
    const footButtons = [...(box?.querySelectorAll('.ca-composer-foot button') ?? [])];
    const resumeBtn = footButtons.find((b) => b.textContent?.includes('Resume & send'));
    expect(resumeBtn).toBeDefined();
    expect(footButtons.some((b) => b.textContent?.includes('Deny'))).toBe(true);
    expect(footButtons.some((b) => b.textContent?.includes('Always'))).toBe(false);

    act(() => (resumeBtn as HTMLElement).click());
    await settle();
    const call = engine.calls.filter((c) => c.cmd === 'session_answer').at(-1);
    expect(call?.args).toMatchObject({ key: 'claude:claude2:67806074', id: 'wake-1', answer: 'allow' });
    unmount();
  });

  it('asks to let a session read one its boundary keeps from it, and allows on click', async () => {
    const readPending: Pending = {
      id: 'letout-1',
      label: 'Read “Astra review” · kept in authorized',
      input: null,
      cannot: null,
      read: { key: 'codex:codex-work:5e1f0a2b', title: 'Astra review', group: 'authorized' },
    };
    engine.answer('session_pending', () => readPending);
    engine.answer('session_way', () => ({ kind: 'typed', app: 'Rex' }));
    engine.answer('session_answer', () => 'Let it read “Astra review”.');
    const { host, unmount } = renderReply(waiting({ key: 'agy:antigravity:9c41d7e0', harness: 'antigravity', account: 'antigravity', need: 'approval' }));
    await settle();
    await settle();

    const box = host.querySelector('.ca-composer.is-approval');
    const head = box?.querySelector('.ca-approval-head');
    expect(head?.textContent).toContain('Read “Astra review” · kept in authorized');
    expect(box?.querySelector('.ca-composer-note')?.textContent).toBe('It’s in the boundary authorized, which this session isn’t in. Allow lets this session read it from now on.');
    const footButtons = [...(box?.querySelectorAll('.ca-composer-foot button') ?? [])];
    expect(footButtons.map((b) => b.textContent?.trim().replace(/[⌘⏎⌫]/g, ''))).toEqual(['Deny', 'Allow']);

    act(() => (footButtons.find((b) => b.textContent?.includes('Allow')) as HTMLElement).click());
    await settle();
    const call = engine.calls.filter((c) => c.cmd === 'session_answer').at(-1);
    expect(call?.args).toMatchObject({ key: 'agy:antigravity:9c41d7e0', id: 'letout-1', answer: 'allow' });
    unmount();
  });

  it('holds a message out of a boundary for you, showing it, and sends it on click', async () => {
    const outPending: Pending = {
      id: 'letout-2',
      label: 'Send to “Multi-file skills” · leaves authorized',
      input: 'The review found two issues.',
      cannot: null,
      leaves: { key: 'antigravity:antigravity:9c41d7e0', title: 'Multi-file skills', group: 'authorized' },
    };
    engine.answer('session_pending', () => outPending);
    engine.answer('session_way', () => ({ kind: 'typed', app: 'Rex' }));
    engine.answer('session_answer', () => 'Sent it to “Multi-file skills”.');
    const { host, unmount } = renderReply(waiting({ key: 'codex:codex-work:5e1f0a2b', account: 'codex-work', need: 'approval' }));
    await settle();
    await settle();

    const box = host.querySelector('.ca-composer.is-approval');
    expect(box?.querySelector('.ca-approval-head')?.textContent).toContain('Send to “Multi-file skills” · leaves authorized');
    expect(box?.querySelector('.ca-approval-plan')?.textContent).toContain('The review found two issues.');
    expect(box?.querySelector('.ca-composer-note')?.textContent).toBe('It’s outside the boundary authorized this session is in. Send lets this message out to it, in Codealong’s name.');
    const footButtons = [...(box?.querySelectorAll('.ca-composer-foot button') ?? [])];
    expect(footButtons.map((b) => b.textContent?.trim().replace(/[⌘⏎⌫]/g, ''))).toEqual(['Deny', 'Send']);

    act(() => (footButtons.find((b) => b.textContent?.includes('Send')) as HTMLElement).click());
    await settle();
    const call = engine.calls.filter((c) => c.cmd === 'session_answer').at(-1);
    expect(call?.args).toMatchObject({ key: 'codex:codex-work:5e1f0a2b', id: 'letout-2', answer: 'allow' });
    unmount();
  });

  it('shows a message for another machine exactly as it goes, and where, and sends it only where it’s held', async () => {
    const there = { machine: 'Mac mini', account: 'claude-lab', kept: { is: 'other', name: 'atlas' }, stopped: true, files: [{ name: 'error.png', path: 'images/0123456789abcdef.png', size: 10_240 }], until: Date.now() + 3_600_000 } as const;
    const held = (over: object = {}): Pending => ({
      id: 'letout-7',
      label: 'Send to “Redo the hero” on Mac mini · leaves northwind',
      input: 'It **fails** <!-- quietly -->\u{202E} [here](https://example.com)',
      cannot: null,
      leaves: { key: '@9f8e7d6c5b:claude:claude-lab:hero', title: 'Redo the hero', group: 'northwind', there: { ...there, files: [...there.files], ...over } },
    });
    engine.answer('session_pending', () => held());
    engine.answer('session_way', () => ({ kind: 'typed', app: 'Rex' }));
    engine.answer('session_answer', () => 'Sent it to “Redo the hero” on Mac mini.');
    const session = waiting({ key: 'codex:codex-work:5e1f0a2b', account: 'codex-work', need: 'approval' });
    const shown = renderReply(session, undefined, undefined, undefined, true);
    await settle();
    await settle();

    const box = shown.host.querySelector('.ca-composer.is-approval');
    expect(box?.querySelector('.ca-approval-head')?.textContent).toContain('on Mac mini · leaves northwind');
    expect(box?.querySelector('.ca-letout-to')?.textContent).toBe('In another boundary there, atlasclaude-lab');
    expect(box?.querySelector('.ca-letout-text')?.textContent).toBe('It **fails** <!-- quietly -->⟨U+202E⟩ [here](https://example.com)');
    expect(box?.querySelector('.ca-letout-files')?.textContent).toContain('error.png 10 KB');
    expect(box?.querySelector('.ca-composer-note')?.textContent).toBe('It isn’t running, so Mac mini may ask you to resume it. Goes once, as this agent’s message, not yours.');
    const buttons = () => [...(box?.querySelectorAll('.ca-composer-foot button') ?? [])] as HTMLElement[];
    expect(buttons().map((b) => b.textContent?.trim().replace(/[⌘⏎⌫]/g, ''))).toEqual(['Don’t send', 'Send']);
    act(() => void window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', metaKey: true, bubbles: true, cancelable: true })));
    await settle();
    expect(engine.calls.filter((c) => c.cmd === 'session_answer').at(-1)?.args).toMatchObject({ id: 'letout-7', answer: 'allow' });
    shown.unmount();

    // One that didn't go says why, and how long it's held.
    engine.answer('session_pending', () => held({ failed: 'Mac mini isn’t connected.', kept: { is: 'unsaid' } }));
    const again = renderReply(session);
    await settle();
    await settle();
    const note = again.host.querySelector('.ca-composer-note');
    expect(note?.textContent).toMatch(/^Mac mini isn’t connected\. It wasn’t sent, and is held here until .+\.$/);
    expect(note?.classList.contains('is-error')).toBe(true);
    expect(again.host.querySelector('.ca-letout-to')?.textContent).toContain('Its boundary isn’t known');
    expect([...again.host.querySelectorAll('.ca-composer-foot button')].at(-1)?.textContent).toContain('Send again');
    again.unmount();

    // Seen from another of your machines, it's there to read: its own sends it.
    engine.answer('session_pending', () => held());
    const elsewhere = renderReply(waiting({ need: 'approval' }), 'Book', undefined, undefined, true);
    const before = engine.calls.filter((c) => c.cmd === 'session_answer').length;
    await settle();
    await settle();
    expect(elsewhere.host.querySelector('.ca-letout-text')).not.toBeNull();
    expect(elsewhere.host.querySelectorAll('.ca-composer.is-approval .ca-composer-foot button')).toHaveLength(0);
    expect(elsewhere.host.querySelector('.ca-composer.is-approval .ca-composer-note')?.textContent).toBe('Only you send it, on its own machine or from your phone.');
    // Nor do its keys answer it, or words sent from the box.
    const typed = elsewhere.host.querySelector('.ca-composer textarea[aria-label^="Message to"]') as HTMLTextAreaElement | null;
    act(() => {
      for (const key of ['Enter', 'Backspace']) window.dispatchEvent(new KeyboardEvent('keydown', { key, metaKey: true, bubbles: true, cancelable: true }));
      if (typed) {
        Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!.call(typed, 'Leave it.');
        typed.dispatchEvent(new Event('input', { bubbles: true }));
      }
    });
    act(() => void typed?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', metaKey: true, bubbles: true, cancelable: true })));
    await settle();
    expect(engine.calls.filter((c) => c.cmd === 'session_answer')).toHaveLength(before);
    elsewhere.unmount();
  });

  it('holds a question to a teammate for you, and asks it on click', async () => {
    const held: Pending = {
      id: 'letout-3',
      label: 'Ask Sam Smith about northwind/web#12 · leaves authorized',
      input: 'Retry limit: how many times should the webhook retry?',
      cannot: null,
      leaves: { key: '', title: 'Sam Smith about northwind/web#12', group: 'authorized' },
    };
    engine.answer('session_pending', () => held);
    engine.answer('session_way', () => ({ kind: 'typed', app: 'Rex' }));
    engine.answer('session_answer', () => 'Asked Sam Smith.');
    const { host, unmount } = renderReply(waiting({ key: 'codex:codex-work:5e1f0a2b', account: 'codex-work', need: 'approval' }));
    await settle();
    await settle();

    const box = host.querySelector('.ca-composer.is-approval');
    expect(box?.querySelector('.ca-approval-plan')?.textContent).toContain('how many times should the webhook retry?');
    expect(box?.querySelector('.ca-composer-note')?.textContent).toBe('Your teammate is outside the boundary authorized this session is in. Ask sends them this question, as your agent’s.');
    const footButtons = [...(box?.querySelectorAll('.ca-composer-foot button') ?? [])];
    expect(footButtons.map((b) => b.textContent?.trim().replace(/[⌘⏎⌫]/g, ''))).toEqual(['Deny', 'Ask']);

    act(() => (footButtons.find((b) => b.textContent?.includes('Ask')) as HTMLElement).click());
    await settle();
    const call = engine.calls.filter((c) => c.cmd === 'session_answer').at(-1);
    expect(call?.args).toMatchObject({ key: 'codex:codex-work:5e1f0a2b', id: 'letout-3', answer: 'allow' });
    unmount();
  });

  it('says a message out of a boundary resumes a stopped session, and warns when that skips permission prompts', async () => {
    const outPending = (escalates: boolean): Pending => ({
      id: 'letout-4',
      label: `Resume & send to “Multi-file skills” · leaves authorized${escalates ? ' · skips permission prompts' : ''}`,
      input: 'The review found two issues.',
      cannot: null,
      leaves: { key: 'antigravity:antigravity:9c41d7e0', title: 'Multi-file skills', group: 'authorized', wake: { place: 'in the background', escalates } },
    });
    engine.answer('session_way', () => ({ kind: 'typed', app: 'Rex' }));
    engine.answer('session_answer', () => 'Resumed “Multi-file skills” in the background.');
    const card = async (escalates: boolean) => {
      engine.answer('session_pending', () => outPending(escalates));
      const { host, unmount } = renderReply(waiting({ key: 'codex:codex-work:5e1f0a2b', account: 'codex-work', need: 'approval' }));
      await settle();
      await settle();
      const box = host.querySelector('.ca-composer.is-approval');
      const buttons = [...(box?.querySelectorAll('.ca-composer-foot button') ?? [])];
      expect(buttons.map((b) => b.textContent?.trim().replace(/[⌘⏎⌫]/g, ''))).toEqual(['Deny', 'Resume & send']);
      return { note: box?.querySelector('.ca-composer-note'), send: buttons[1] as HTMLElement, unmount };
    };

    const plain = await card(false);
    expect(plain.note?.textContent).toBe('It isn’t running. Resumes in the background with this message, in Codealong’s name.');
    expect(plain.note?.classList.contains('is-error')).toBe(false);
    act(() => plain.send.click());
    await settle();
    expect(engine.calls.filter((c) => c.cmd === 'session_answer').at(-1)?.args).toMatchObject({ key: 'codex:codex-work:5e1f0a2b', id: 'letout-4', answer: 'allow' });
    plain.unmount();

    const skips = await card(true);
    expect(skips.note?.textContent).toBe('It skips permission prompts (this session doesn’t). Resumes in the background with this message, in Codealong’s name.');
    expect(skips.note?.classList.contains('is-error')).toBe(true);
    skips.unmount();
  });

  it('highlights permission escalation on a held wake and switches to Deliver once the session is live', async () => {
    const wakePending: Pending = {
      id: 'wake-2',
      label: 'Resume & send from “Northwind Project” · skips permission prompts',
      input: 'Rebuild against `a9f4de8c5`.',
      cannot: null,
      message: true,
      fromKey: 'claude:claude:bot-1',
      wake: { place: 'in Codealong', escalates: true },
      held: [
        { id: 'wake-3', from: 'Northwind Security', fromKey: 'claude:claude:sec-1', text: 'Follow-up note.', at: Date.now() - 60_000 },
      ],
    };
    engine.answer('session_pending', () => wakePending);
    engine.answer('session_way', () => ({ kind: 'resume', app: 'Rex' }));
    const { host, unmount } = renderReply(
      waiting({ key: 'claude:claude2:67806074', harness: 'claude', account: 'claude2', live: false, need: 'message' }),
    );
    await settle();
    await settle();

    const note = host.querySelector('.ca-composer.is-approval .ca-composer-note');
    expect(note?.classList.contains('is-error')).toBe(true);
    expect(note?.textContent).toContain('This session skips permission prompts (its sender doesn’t). Resumes in Codealong');
    expect(host.querySelector('.ca-held')?.textContent).toContain('Follow-up note.');
    unmount();

    // If the target came back to life meanwhile, the button says Deliver instead of Resume & send.
    engine.answer('session_way', () => ({ kind: 'background' }));
    const liveRender = renderReply(
      waiting({ key: 'claude:claude2:67806074', harness: 'claude', account: 'claude2', live: true, need: 'message' }),
    );
    await settle();
    await settle();
    const liveButtons = [...liveRender.host.querySelectorAll('.ca-composer.is-approval .ca-composer-foot button')].map((b) => b.textContent?.trim());
    expect(liveButtons.some((b) => b?.includes('Deliver'))).toBe(true);
    expect(liveButtons.some((b) => b?.includes('Resume & send'))).toBe(false);
    liveRender.unmount();
  });

  it('follows the moved copy by key or origin, skips Peek dismissal, and cancels on kept source, error, or deny', async () => {
    const movePending: Pending = {
      id: 'move:1',
      label: 'Move to codex-work',
      input: 'Read the work Gmail thread and draft the reply.',
      cannot: null,
      moveTo: { account: 'codex-work', harness: 'Codex', escalates: false, native: false },
    };
    engine.answer('session_pending', () => movePending);
    engine.answer('session_way', () => ({ kind: 'typed', app: 'Rex' }));

    // Confirmed synchronous move: resolves exact copy key and skips onAnswered (keeps Peek open).
    engine.answer('session_answer', () => ({
      message: 'Moved “Draft client reply” to codex-work (Codex): it goes on in Codealong.',
      moved: true,
      key: 'codex:codex-work:copy-1',
    }));
    const followedKey: Promise<MoveFollow>[] = [];
    const answeredSync = vi.fn();
    const ok = renderReply(
      waiting({ key: 'claude:claude:move-ok', harness: 'claude', account: 'claude' }),
      undefined,
      (copy) => followedKey.push(copy),
      answeredSync,
    );
    await settle();
    await settle();
    const moveBtn = [...ok.host.querySelectorAll('.ca-composer.is-approval .ca-composer-foot button')].find((b) => b.textContent?.includes('Move'));
    expect(moveBtn).toBeDefined();
    act(() => (moveBtn as HTMLElement).click());
    expect(followedKey).toHaveLength(1);
    await settle();
    expect(await followedKey[0]).toEqual({ kind: 'key', key: 'codex:codex-work:copy-1' });
    expect(answeredSync).not.toHaveBeenCalled();
    ok.unmount();

    // Confirmed asynchronous move (no key yet): resolves to origin matching and skips onAnswered.
    engine.answer('session_answer', () => ({
      message: 'Moved “Draft client reply” to codex-work (Codex): it goes on in a new terminal.',
      moved: true,
    }));
    const followedAsync: Promise<MoveFollow>[] = [];
    const answeredAsync = vi.fn();
    const asyncMove = renderReply(
      waiting({ key: 'claude:claude:move-async', harness: 'claude', account: 'claude' }),
      undefined,
      (copy) => followedAsync.push(copy),
      answeredAsync,
    );
    await settle();
    await settle();
    const asyncBtn = [...asyncMove.host.querySelectorAll('.ca-composer.is-approval .ca-composer-foot button')].find((b) => b.textContent?.includes('Move'));
    act(() => (asyncBtn as HTMLElement).click());
    expect(followedAsync).toHaveLength(1);
    await settle();
    expect(await followedAsync[0]).toEqual({ kind: 'origin' });
    expect(answeredAsync).not.toHaveBeenCalled();
    asyncMove.unmount();

    // Source moved on during launch and was kept open (`moved: false`): cancels follow instead of
    // switching to the kept fork.
    engine.answer('session_answer', () => ({
      message: 'Handed off “Draft client reply” to codex-work (Codex). The original session moved on while the copy started, so it was kept open.',
      moved: false,
      key: 'codex:codex-work:kept-copy',
    }));
    const keptFollows: Promise<MoveFollow>[] = [];
    const kept = renderReply(
      waiting({ key: 'claude:claude:move-kept', harness: 'claude', account: 'claude' }),
      undefined,
      (copy) => keptFollows.push(copy),
    );
    await settle();
    await settle();
    const keptBtn = [...kept.host.querySelectorAll('.ca-composer.is-approval .ca-composer-foot button')].find((b) => b.textContent?.includes('Move'));
    act(() => (keptBtn as HTMLElement).click());
    expect(keptFollows).toHaveLength(1);
    await settle();
    expect(await keptFollows[0]).toBeNull();
    kept.unmount();

    // Failed move resolves follow to null so the window stops waiting.
    engine.answer('session_answer', () => Promise.reject(new Error('Destination is at its weekly limit.')));
    const failedFollows: Promise<MoveFollow>[] = [];
    const fail = renderReply(
      waiting({ key: 'claude:claude:move-fail', harness: 'claude', account: 'claude' }),
      undefined,
      (copy) => failedFollows.push(copy),
    );
    await settle();
    await settle();
    const failBtn = [...fail.host.querySelectorAll('.ca-composer.is-approval .ca-composer-foot button')].find((b) => b.textContent?.includes('Move'));
    act(() => (failBtn as HTMLElement).click());
    expect(failedFollows).toHaveLength(1);
    await settle();
    expect(await failedFollows[0]).toBeNull();
    fail.unmount();

    // Denying a move never starts following a copy and still runs onAnswered.
    engine.answer('session_answer', () => 'Kept it on claude.');
    const deniedFollows: Promise<MoveFollow>[] = [];
    const answeredDeny = vi.fn();
    const denied = renderReply(
      waiting({ key: 'claude:claude:move-deny', harness: 'claude', account: 'claude' }),
      undefined,
      (copy) => deniedFollows.push(copy),
      answeredDeny,
    );
    await settle();
    await settle();
    const denyBtn = [...denied.host.querySelectorAll('.ca-composer.is-approval .ca-composer-foot button')].find((b) => b.textContent?.includes('Deny'));
    act(() => (denyBtn as HTMLElement).click());
    await settle();
    expect(deniedFollows).toHaveLength(0);
    expect(answeredDeny).toHaveBeenCalledWith('Kept it on claude.');
    denied.unmount();
  });

  it('shows Deny, Always deliver, and Deliver for a held peer message and sends always on click', async () => {
    const heldPending: Pending = {
      id: 'held:u1',
      label: 'From “Windows local sandbox”',
      input: 'Windows findings for #1741.',
      cannot: null,
      message: true,
      always: true,
      alwaysRule: 'Always deliver messages from other sessions on claude-work2 (sets crossSessionInbound to "accept" in its settings.json).',
    };
    const answers: Array<{ key: string; id: string; answer: string }> = [];
    engine.answer('session_pending', () => heldPending);
    engine.answer('session_way', () => ({ kind: 'typed', app: 'Rex' }));
    engine.answer('session_answer', (args: unknown) => {
      answers.push(args as { key: string; id: string; answer: string });
      return 'Always deliver is on for claude-work2.';
    });
    const answered = vi.fn();
    const { host, unmount } = renderReply(
      waiting({ key: 'claude:claude-work2:local-1', harness: 'claude', account: 'claude-work2' }),
      undefined,
      undefined,
      answered,
    );
    await settle();
    await settle();

    const buttons = [...host.querySelectorAll('.ca-composer.is-approval .ca-composer-foot button')];
    const labels = buttons.map((b) => b.textContent?.trim());
    expect(labels.some((l) => l?.includes('Deny'))).toBe(true);
    expect(labels.some((l) => l === 'Always deliver')).toBe(true);
    expect(labels.some((l) => l?.includes('Deliver') && l !== 'Always deliver')).toBe(true);

    const alwaysBtn = buttons.find((b) => b.textContent?.trim() === 'Always deliver') as HTMLButtonElement;
    expect(alwaysBtn.title).toContain('crossSessionInbound');
    act(() => alwaysBtn.click());
    await settle();

    expect(answers).toEqual([{ key: 'claude:claude-work2:local-1', id: 'held:u1', answer: 'always', answers: null, message: null }]);
    expect(answered).toHaveBeenCalledWith('Always deliver is on for claude-work2.');
    unmount();
  });

  it('refreshes pending after denying the first of two screen-backed held messages even when session metadata is unchanged', async () => {
    const queue: Array<Pending | null> = [
      { id: 'held:screen:10:first', label: 'From “Helper A” (2 held)', input: 'First message body', cannot: null, message: true, always: true },
      { id: 'held:screen:10:second', label: 'From “Helper B”', input: 'Second message body', cannot: null, message: true, always: true },
    ];
    let reads = 0;
    engine.answer('session_pending', () => queue[Math.min(reads++, queue.length - 1)]);
    engine.answer('session_way', () => ({ kind: 'typed', app: 'Rex' }));
    engine.answer('session_answer', () => 'Denied the message from “Helper A”.');
    const { host, unmount } = renderReply(waiting({ key: 'claude:claude-work2:local-2', harness: 'claude', account: 'claude-work2' }));
    await settle();
    await settle();

    expect(host.querySelector('.ca-approval-label')?.textContent).toContain('Helper A');
    const denyBtn = [...host.querySelectorAll('.ca-composer.is-approval .ca-composer-foot button')].find((b) => b.textContent?.includes('Deny')) as HTMLButtonElement;
    act(() => denyBtn.click());
    await settle();
    await settle();

    expect(host.querySelector('.ca-approval-label')?.textContent).toContain('Helper B');
    expect(host.querySelector('.ca-approval-plan')?.textContent).toContain('Second message body');
    unmount();
  });

  it('names the remote Mac on a Run in your terminal approval card and sends allow with its key', async () => {
    const termPending: Pending = {
      id: 'run-42',
      label: 'Run in your terminal · `make deploy`',
      input: 'make deploy',
      cannot: null,
      terminal: { app: 'Ghostty', cwd: '~/app' },
    };
    engine.answer('session_pending', () => termPending);
    engine.answer('session_way', () => ({ kind: 'typed', app: 'Ghostty' }));
    engine.answer('session_answer', () => 'Allowed.');
    const { host, unmount } = renderReply(waiting({ key: '@mini:codex:codex:01a2097b' }), 'Mac mini');
    await settle();
    await settle();

    const box = host.querySelector('.ca-composer.is-approval');
    expect(box?.querySelector('.ca-approval-head')?.textContent).toContain('Run in Mac mini’s terminal');
    expect(box?.querySelector('.ca-composer-note')?.textContent).toBe('On Mac mini, in a new Ghostty tab in ~/app, as you, outside any sandbox');
    const allowBtn = [...(box?.querySelectorAll('.ca-composer-foot button') ?? [])].find((b) => b.textContent?.includes('Allow')) as HTMLButtonElement;
    expect(allowBtn).toBeDefined();
    act(() => allowBtn.click());
    await settle();
    const call = engine.calls.filter((c) => c.cmd === 'session_answer').at(-1);
    expect(call?.args).toMatchObject({ key: '@mini:codex:codex:01a2097b', id: 'run-42', answer: 'allow' });
    unmount();
  });

  it('asks once about a schedule’s shell commands, each whole on one card, with no Always', async () => {
    const pending: Pending = {
      id: 'schedule-ask-1',
      label: 'Run on a schedule · `./deploys` and 1 more',
      input: 'Watch:\n./deploys\n\nCheck before each run:\ntest -f ready',
      cannot: null,
      schedule: { id: 's-1', name: 'After the deploy', when: 'Looks every 5m for something new', does: 'wakes the bot Ops', cwd: '~/app', commands: [{ says: 'Watch', command: './deploys' }, { says: 'Check before each run', command: 'test -f ready' }] },
    };
    engine.answer('session_pending', () => pending);
    engine.answer('session_way', () => ({ kind: 'typed', app: 'Ghostty' }));
    engine.answer('session_answer', () => 'Allowed.');
    const { host, unmount } = renderReply(waiting({ key: 'claude:claude:local-9', harness: 'claude', account: 'claude' }));
    await settle();
    await settle();

    const box = host.querySelector('.ca-composer.is-approval')!;
    expect(box.querySelector('.ca-approval-head')?.textContent).toContain('Run on a schedule');
    expect(box.querySelector('.ca-schedask-line')?.textContent).toBe('After the deploy · Looks every 5m for something new · wakes the bot Ops');
    expect([...box.querySelectorAll('.ca-schedask-commands > div')].map((d) => [d.querySelector('.ca-label')?.textContent, d.querySelector('.ca-approval-input')?.textContent])).toEqual([
      ['Watch', './deploys'],
      ['Check before each run', 'test -f ready'],
    ]);
    expect(box.querySelector('.ca-composer-note')?.textContent).toBe('In ~/app, as you, outside any sandbox. Its runs don’t ask again.');
    const buttons = [...box.querySelectorAll('.ca-composer-foot button')];
    expect(buttons.some((b) => b.textContent?.includes('Always'))).toBe(false);
    act(() => (buttons.find((b) => b.textContent?.includes('Allow')) as HTMLButtonElement).click());
    await settle();
    expect(engine.calls.filter((c) => c.cmd === 'session_answer').at(-1)?.args).toMatchObject({ id: 'schedule-ask-1', answer: 'allow' });
    unmount();
  });

  it('shows a read-only approval card without an Answer in Rex button when the engine marks the session noOpen', async () => {
    const extPending: Pending = {
      id: '5',
      label: 'Run command · `find apps/server/src`',
      input: 'find apps/server/src',
      cannot: 'Antigravity is running in another app; answer it there.',
    };
    engine.answer('session_pending', () => extPending);
    engine.answer('session_way', () => null);
    const extSession = waiting({
      key: 'antigravity:antigravity:4cd3f3af',
      harness: 'antigravity',
      account: 'antigravity',
      pid: null,
      openTarget: 's|antigravity:antigravity:4cd3f3af|resume',
      noOpen: true,
    });
    const { host, unmount } = renderReply(extSession);
    await settle();
    await settle();

    const box = host.querySelector('.ca-composer.is-approval.is-elsewhere');
    expect(box?.querySelector('.ca-approval-label')?.textContent).toContain('find apps/server/src');
    expect(box?.querySelector('.ca-approval-input')?.textContent).toBe('find apps/server/src');
    expect(box?.querySelector('.ca-composer-note')?.textContent).toBe(extPending.cannot);
    expect(box?.querySelector('.ca-composer-foot button')).toBeNull();
    unmount();
  });

  it('shows read-only questions without an Answer in Rex button when the engine marks the session noOpen', async () => {
    const extQuestions: Pending = {
      id: '6',
      label: 'Asks you · Which layout should we use?',
      input: null,
      cannot: 'Antigravity is running in another app; answer it there.',
      questions: [{ question: 'Which layout should we use?', options: [{ label: 'Compact' }, { label: 'Expanded' }], multiSelect: false }],
    };
    engine.answer('session_pending', () => extQuestions);
    engine.answer('session_way', () => null);
    const extSession = waiting({
      key: 'antigravity:antigravity:4cd3f3af',
      harness: 'antigravity',
      account: 'antigravity',
      pid: null,
      openTarget: 's|antigravity:antigravity:4cd3f3af|resume',
      noOpen: true,
    });
    const { host, unmount } = renderReply(extSession);
    await settle();
    await settle();

    const box = host.querySelector('.ca-composer.is-approval.is-questions.is-elsewhere');
    expect(box?.textContent).toContain('Which layout should we use?');
    expect(box?.querySelector('.ca-composer-note')?.textContent).toBe(extQuestions.cannot);
    expect(box?.querySelector('.ca-composer-foot button')).toBeNull();
    unmount();
  });

  it('shows a fallback note without an Answer in Rex button when pending is null on a noOpen session', async () => {
    engine.answer('session_pending', () => null);
    engine.answer('session_way', () => null);
    const extSession = waiting({
      key: 'antigravity:antigravity:4cd3f3af',
      harness: 'antigravity',
      account: 'antigravity',
      pid: null,
      openTarget: 's|antigravity:antigravity:4cd3f3af|resume',
      noOpen: true,
    });
    const { host, unmount } = renderReply(extSession);
    await settle();
    await settle();

    const bar = host.querySelector('.ca-composer.is-waiting');
    expect(bar?.textContent).toContain('Running in another app; answer it there.');
    expect(bar?.querySelector('button')).toBeNull();
    unmount();
  });

  it('keeps Answer in Rex for a live OpenCode background-service session when pending is null', async () => {
    engine.answer('session_pending', () => null);
    engine.answer('session_way', () => ({ kind: 'posted' }));
    const openCodeSession = waiting({
      key: 'opencode:opencode:ses_1',
      harness: 'opencode',
      account: 'opencode',
      pid: null,
      openTarget: 's|opencode:opencode:ses_1|resume',
      noOpen: false,
    });
    const { host, onOpen, unmount } = renderReply(openCodeSession);
    await settle();
    await settle();

    const button = host.querySelector<HTMLButtonElement>('.ca-composer.is-waiting button');
    expect(button?.textContent).toContain('Answer in Rex');
    act(() => button!.click());
    expect(onOpen).toHaveBeenCalledTimes(1);
    unmount();
  });
});
