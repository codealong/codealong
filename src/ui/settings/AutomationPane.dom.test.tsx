// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act } from '../../testing/dom';
import type { Config } from '../../types';
import { handBackCap, LimitsField } from './AutomationPane';

let cleanup: (() => void) | null = null;

afterEach(() => {
  cleanup?.();
  cleanup = null;
});

function renderLimits(cfg: Partial<Config>) {
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  cleanup = () => {
    act(() => root.unmount());
    host.remove();
  };
  act(() => {
    root.render(<LimitsField cfg={cfg as Config} disabled={false} onSave={async () => true} />);
  });
  return host;
}

describe('handBackCap', () => {
  it('says both limits: a pull request’s, and a session’s over all of its pull requests', () => {
    expect(handBackCap(3)).toBe(': at most 3 automatic rounds per pull request, and 6 in a row to one session');
    expect(handBackCap(1)).toBe(': at most 1 automatic round per pull request, and 2 in a row to one session');
    expect(handBackCap(0)).toBe(', with no limit on automatic rounds');
  });
});

describe('LimitsField', () => {
  it('renders with default limits when an older config snapshot omits limits', () => {
    const host = renderLimits({
      sessions: {
        block_flagged_sessions: true,
        continue_after_network_error: false,
        continue_after_sign_in: true,
        continue_after_restart: true,
        resume_for_sessions_it_started: true,
        resume_for_any_session: true,
        resume_for_pr_news: true,
        live_replies: false,
        hibernate_after: 0,
        keep_done_worktrees: 3,
        show_started: false,
        agent_move: 'ask',
      },
    });
    const suggest = host.querySelector<HTMLButtonElement>('[role="radio"][aria-checked="true"]');
    expect(suggest?.textContent).toContain('Suggest a move');
    const checks = [...host.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')];
    expect(checks.length).toBeGreaterThan(2);
    // "Carry on after a network error" reflects the provided sessions value.
    const networkBox = [...host.querySelectorAll('label')].find((l) => l.textContent?.includes('Carry on after a network error'))?.querySelector<HTMLInputElement>('input[type="checkbox"]');
    expect(networkBox?.checked).toBe(false);
  });

  it('renders with default sessions when an older config snapshot omits sessions', () => {
    const host = renderLimits({
      limits: { when_hit: 'move', continue_when_lifted: false },
    });
    const picked = host.querySelector<HTMLButtonElement>('[role="radio"][aria-checked="true"]');
    expect(picked?.textContent).toContain('Move it');
    const networkBox = [...host.querySelectorAll('label')].find((l) => l.textContent?.includes('Carry on after a network error'))?.querySelector<HTMLInputElement>('input[type="checkbox"]');
    expect(networkBox?.checked).toBe(true);
    const liftedBox = [...host.querySelectorAll('label')].find((l) => l.textContent?.includes('Carry on when the limit lifts'))?.querySelector<HTMLInputElement>('input[type="checkbox"]');
    expect(liftedBox?.checked).toBe(false);
  });
});
