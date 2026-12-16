// @vitest-environment jsdom
import { expect, it, vi } from 'vitest';
import { act, engine, mountHook } from './testing/dom';
import { useTeamSessions } from './useTeamSessions';

it('keeps the current filter through a failed refresh without carrying activity across projects', async () => {
  vi.useFakeTimers({toFake: ['setTimeout', 'clearTimeout']});
  try {
    const publisher = {owner: 'mini', person: 'sam', name: 'Sam', project: 'One', room: 'r', offline: false,
      worktrees: [{id: 'w', repo: 'R', branch: 'main', sessions: [{id: 's', at: 5, status: 'idle'}]}]};
    engine.answer('team_sessions', [publisher]);
    const hook = mountHook<ReturnType<typeof useTeamSessions>, string>((project) => useTeamSessions(project, true, '', 0, [], {}, []), 'One');
    await act(async () => {});
    act(() => hook.current.toggle('sam'));
    expect(hook.current.mine).toBe(false);
    engine.answer('team_sessions', () => { throw new Error('restarting'); });
    await act(async () => { await vi.advanceTimersByTimeAsync(6000); });
    expect(hook.current.error).toContain('restarting');
    expect(hook.current.rows).toHaveLength(1);
    expect(hook.current.mine).toBe(false);
    hook.rerender('Two');
    await act(async () => {});
    expect(hook.current.rows).toHaveLength(0);
    expect(hook.current.people.size).toBe(0);
  } finally {
    vi.useRealTimers();
  }
});
