// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act } from '../../testing/dom';
import type { Config } from '../../types';
import { AutomationPane, handBackCap, LimitsField } from './AutomationPane';

let cleanup: (() => void) | null = null;

afterEach(() => {
  cleanup?.();
  cleanup = null;
});

function renderLimits(cfg: Partial<Config>, onSave: (cfg: Config) => Promise<boolean> = async () => true) {
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  cleanup = () => {
    act(() => root.unmount());
    host.remove();
  };
  act(() => {
    root.render(<LimitsField cfg={cfg as Config} disabled={false} onSave={onSave} />);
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
        keep_conversations: 0,
        show_started: false,
        agent_move: 'ask',
        when_bot_signed_out: 'move',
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
      limits: { when_hit: 'move', continue_when_lifted: false } as Config['limits'],
    });
    const picked = host.querySelector<HTMLButtonElement>('[role="radio"][aria-checked="true"]');
    expect(picked?.textContent).toContain('Move it');
    const networkBox = [...host.querySelectorAll('label')].find((l) => l.textContent?.includes('Carry on after a network error'))?.querySelector<HTMLInputElement>('input[type="checkbox"]');
    expect(networkBox?.checked).toBe(true);
    const liftedBox = [...host.querySelectorAll('label')].find((l) => l.textContent?.includes('Carry on when the limit lifts'))?.querySelector<HTMLInputElement>('input[type="checkbox"]');
    expect(liftedBox?.checked).toBe(false);
    // One from before the setting has it on, as the engine reads it.
    const resetBox = [...host.querySelectorAll('label')].find((l) => l.textContent?.includes('Use a limit reset before it expires'))?.querySelector<HTMLInputElement>('input[type="checkbox"]');
    expect(resetBox?.checked).toBe(true);
  });

  it('says what a bot does on a signed-out account, and saves that alone', () => {
    const saved: Config[] = [];
    // A file from before the setting has none: the bot moves itself, as the engine reads it.
    const sessions = { continue_after_sign_in: false, agent_move: 'move' } as Config['sessions'];
    const host = renderLimits({ sessions }, async (cfg) => saved.push(cfg) > 0);
    const row = host.querySelector<HTMLElement>('[role="radiogroup"][aria-label="When a bot’s account is signed out"]')!;
    const [move, ask] = [...row.querySelectorAll<HTMLButtonElement>('[role="radio"]')];
    expect([move.textContent, move.getAttribute('aria-checked'), ask.textContent]).toEqual(['Move it', 'true', 'Ask me first']);
    act(() => move.click());
    expect(saved).toEqual([]);
    act(() => ask.click());
    expect(saved.map((c) => c.sessions)).toEqual([expect.objectContaining({ when_bot_signed_out: 'ask', continue_after_sign_in: false, agent_move: 'move' })]);
  });
});

describe('AutomationPane', () => {
  const pane = (focus: string | null) => (
    <AutomationPane cfg={{ projects: [], repos: { 'github.com/me/app': {}, 'github.com/me/site': {} } } as unknown as Config} disabled={false} onSave={async () => true} onReload={() => {}} defaultPrompt="" usage={[]} now={0} lanes={[]} teamFiles={[]} focus={focus} />
  );
  const picker = () => document.querySelector<HTMLSelectElement>('.ca-settings-scope select');
  const pick = (repo: string) => {
    picker()!.value = repo;
    picker()!.dispatchEvent(new Event('change', { bubbles: true }));
  };
  const mount = () => {
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    cleanup = () => {
      act(() => root.unmount());
      host.remove();
    };
    return { host, root };
  };

  it('keeps a repo picked as soon as the picker shows', async () => {
    const { host, root } = mount();
    // Outside `act`, which would run the pane's effects before the pick: on a busy machine they
    // come after one made in between, as the settings are read and the pane first shows.
    const env = globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean };
    env.IS_REACT_ACT_ENVIRONMENT = false;
    try {
      await new Promise<void>((picked) => {
        const shows = new MutationObserver(() => {
          if (!picker()) return;
          shows.disconnect();
          pick('me/app');
          picked();
        });
        shows.observe(host, { childList: true, subtree: true });
        root.render(pane(null));
      });
      await new Promise((resolve) => setTimeout(resolve, 0));
    } finally {
      env.IS_REACT_ACT_ENVIRONMENT = true;
    }
    expect(picker()!.value).toBe('me/app');
  });

  it('goes to the repo a worktree’s menu asks for while it is open, over the one picked', () => {
    const { root } = mount();
    act(() => root.render(pane('me/app')));
    expect(picker()!.value).toBe('me/app');
    act(() => pick(''));
    expect(picker()!.value).toBe('');
    act(() => root.render(pane('me/site')));
    expect(picker()!.value).toBe('me/site');
  });
});
