// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { act, engine, mountHook } from './testing/dom';
import { boardView, delivered, lanesAhead, observe, sendAhead, useAhead } from './ahead';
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
    act(() => delivered(sent.id));
    expect(changes.current.map((a) => a.id)).toEqual([sent.id]);
    expect(lanesAhead([lane([asks])], changes.current)[0].sessions[0].status).toBe('working');
    // The board catches up: it shows the board's.
    const working = { ...asks, status: 'working' as const, asks: false, statusSince: Date.now() };
    act(() => observe(boardView(Date.now(), [[lane([working])]])));
    expect(lanesAhead([lane([working])], changes.current)[0].sessions[0]).toBe(working);
  });
});
