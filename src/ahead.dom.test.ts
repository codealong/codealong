// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { act, engine, mountHook } from './testing/dom';
import { answerAhead, boardView, claimedIn, delivered, lanesAhead, observe, sendAhead, sendBotAhead, startedAhead, useAhead } from './ahead';
import { bayOf } from './lanes';
import * as fx from './testing/fixtures';
import type { Lane, Session } from './types';

// A message as the window that sent it keeps it (ahead.ts's store), through the engine's stand-in:
// what its thread says of it reaching the session's record, against what the board says.

const lane = (sessions: Session[]): Lane => {
  const [bay, glyph] = bayOf(sessions, null);
  return fx.lane({ id: '/northwind', sessions, bay, glyph });
};

describe('a message the thread finds in its record', () => {
  it('keeps its session working until the board shows it so', async () => {
    const now = Date.now();
    // Kestrel's reply asked something, and you answer it.
    const asks = fx.session({ key: 'claude:claude:kestrel', status: 'needs', asks: true, live: true, statusSince: now - 60_000, lastPromptAt: now - 90_000 });
    engine.answer('send_to_session', { message: 'Sent.', opened: false });
    observe(boardView(now, [[lane([asks])]]));
    const changes = mountHook(() => useAhead());
    await act(async () => {
      await sendAhead(asks, 'Yes, go on');
    });
    const [sent] = changes.current;
    // Its record has the prompt before the board has the turn it started.
    act(() => delivered(sent.id, '9:0'));
    expect(changes.current.map((a) => a.id)).toEqual([sent.id]);
    expect(lanesAhead([lane([asks])], changes.current)[0].sessions[0].status).toBe('working');
    // The board catches up: it shows the board's.
    const working = { ...asks, status: 'working' as const, asks: false, statusSince: Date.now() };
    act(() => observe(boardView(Date.now(), [[lane([working])]])));
    expect(lanesAhead([lane([working])], changes.current)[0].sessions[0]).toBe(working);
  });
});

describe('a message its harness holds', () => {
  it('stays queued when the thread takes a prompt from just before it for it', async () => {
    const now = Date.now();
    // Atlas works, and holds what's sent to it until its turn ends.
    const busy = fx.session({ key: 'claude:claude:atlas', status: 'working', live: true, statusSince: now - 60_000, lastPromptAt: now - 500 });
    engine.answer('send_to_session', { message: 'Queued: it goes after the current turn.', opened: false, queued: 'q-1' });
    const changes = mountHook(() => useAhead());
    await act(async () => {
      await sendAhead(busy, 'And the docs');
    });
    const held = { ...busy, queued: [{ id: 'q-1', at: Date.now(), text: 'And the docs' }], queuedAt: Date.now() };
    act(() => observe(boardView(Date.now(), [[lane([held])]])));
    const queued = changes.current.find((a) => a.change.kind === 'send' && a.change.key === busy.key);
    expect(queued?.queued).toBe(true);
    // The thread finds your prompt from half a second before it, and says so twice.
    const before = changes.current;
    act(() => delivered(queued!.id, '9:0'));
    act(() => delivered(queued!.id, '9:0'));
    expect(changes.current).toBe(before);
  });
});

describe('what else you say to a session', () => {
  const calls = { status: 'needs', live: true, statusSince: 1_000, lastPromptAt: 500 } as const;
  const said = (key: string, all: ReturnType<typeof useAhead>) => all.filter((a) => a.change.kind === 'send' && a.change.key === key);

  it('shows the words of a No as they’re given, and takes them back when it doesn’t go', async () => {
    const s = fx.session({ key: 'claude:claude:osprey', ...calls });
    observe(boardView(Date.now(), [[lane([s])]]));
    const changes = mountHook(() => useAhead());
    let refuse = (_: Error) => {};
    engine.answer('session_answer', () => new Promise((_, no) => (refuse = no)));
    let going = Promise.resolve();
    await act(async () => void (going = answerAhead(s, 'c1', 'deny', undefined, ' Use the staging one ').then(() => {}, () => {})));
    expect(said(s.key, changes.current).map((a) => a.change)).toMatchObject([{ text: 'Use the staging one', given: 'words', starts: false }]);
    await act(async () => {
      refuse(new Error('It isn’t waiting on that any more.'));
      await going;
    });
    expect(said(s.key, changes.current)).toEqual([]);
    // A plain No says nothing.
    act(() => void answerAhead(s, 'c1', 'deny').catch(() => {}));
    expect(said(s.key, changes.current)).toEqual([]);
  });

  it('doesn’t show it working for a schedule’s commands you allow, which start no turn of it', async () => {
    engine.answer('session_answer', 'Allowed.');
    const changes = mountHook(() => useAhead());
    const answers = (key: string) => changes.current.filter((a) => a.change.kind === 'answer' && a.change.key === key);
    const asks = (key: string, excerpt: string) => fx.session({ key, ...calls, need: 'approval', excerpt });
    const call = asks('claude:claude:wren', 'Bash · `make`');
    await act(async () => void (await answerAhead(call, 'c1', 'allow')));
    expect(answers(call.key)).toHaveLength(1);
    // Another of its schedules may wait too, as of the same moment.
    const schedule = asks('claude:claude:finch', 'Run on a schedule · `./deploys` · Every 2 hours, in ~');
    await act(async () => void (await answerAhead(schedule, 'schedule-ask-1', 'allow')));
    expect(answers(schedule.key)).toEqual([]);
  });

  it('shows your answers to its questions where its record keeps them', async () => {
    const s = fx.session({ key: 'claude:claude:heron', ...calls });
    engine.answer('session_answer', 'Answered.');
    const changes = mountHook(() => useAhead());
    const questions = [{ question: 'Which region?', header: 'Region', options: [] }];
    await act(async () => void (await answerAhead(s, 'q1', 'allow', { 'Which region?': 'West' }, undefined, questions)));
    expect(said(s.key, changes.current).map((a) => a.change)).toMatchObject([{ given: { answers: { 'Which region?': 'West' }, questions } }]);
    // A dialog's, which no record has, comes with none.
    const other = fx.session({ key: 'claude:claude:egret', ...calls });
    await act(async () => void (await answerAhead(other, 'd1', 'allow', { 'Keep it?': 'Keep' })));
    expect(said(other.key, changes.current)).toEqual([]);
  });

  it('shows the prompt a session was started with from when it was started', () => {
    const changes = mountHook(() => useAhead());
    const at = Date.now() - 3_000;
    act(() => startedAhead('claude:claude:wren', 'Look at the build', at));
    expect(said('claude:claude:wren', changes.current)).toMatchObject([{ at, change: { text: 'Look at the build', working: false, starts: true } }]);
    act(() => startedAhead('claude:claude:finch', ' ', at));
    expect(said('claude:claude:finch', changes.current)).toEqual([]);
  });

  it('keeps a step of the record as the message’s that was read back there', async () => {
    const s = fx.session({ key: 'claude:claude:plover', status: 'idle', live: true });
    engine.answer('send_to_session', { message: 'Sent.', opened: false });
    const changes = mountHook(() => useAhead());
    await act(async () => void (await sendAhead(s, 'Yes')));
    act(() => delivered(said(s.key, changes.current)[0].id, '42:0'));
    expect([claimedIn(s.key)('42:0'), claimedIn(s.key)('43:0'), claimedIn('claude:claude:other')('42:0')]).toEqual([true, false, false]);
  });

  it('routes bot sends through send_to_bot, dropping optimistic state on Op::Send fallback', async () => {
    const live = fx.session({ key: 'claude:claude:bot-live', status: 'idle', live: true });
    engine.answer('send_to_bot', { message: 'Queued for Atlas.', opened: false, toBot: true });
    const changes = mountHook(() => useAhead());
    await act(async () => void (await sendBotAhead('b-1', live, 'Tweak the button', { toDraft: false })));
    expect(engine.sent('send_to_bot')).toEqual([{ id: 'b-1', text: 'Tweak the button', now: false }]);
    expect(said(live.key, changes.current)).toEqual([]);

    const stopped = fx.session({ key: 'claude:claude:bot-stopped', status: 'stopped', live: false });
    await act(async () => void (await sendBotAhead('b-1', stopped, 'Wake up', { toDraft: false })));
    expect(engine.sent('send_to_bot')[1]).toEqual({ id: 'b-1', text: 'Wake up', now: false });
  });
});
