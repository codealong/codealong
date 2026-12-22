// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { engine } from '../testing/tauri';
import { act, settle } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import * as fx from '../testing/fixtures';
import { moveTargetsFor } from '../handoff';
import * as menus from '../menus';
import type { AccountInfo } from '../types';
import { AgentRow } from './LaneRow';
import { SessionHeader } from './SessionHeader';
import { Reply } from './SessionReply';

beforeEach(() => {
  engine.answer('session_pending', () => null);
  engine.answer('session_way', () => null);
  engine.answer('session_tokens', () => null);
});
afterEach(() => {
  document.body.innerHTML = '';
});

function hostAppSession(overrides: Parameters<typeof fx.session>[0] = {}) {
  return fx.session({
    key: 'antigravity:antigravity:s-ext',
    id: 's-ext',
    shortId: 's-ext',
    harness: 'antigravity',
    account: 'antigravity',
    surface: 'cli',
    status: 'unread',
    live: false,
    pid: null,
    title: 'Thread tools layout',
    resumeCommand: 'agy --conversation s-ext',
    openTarget: 's|antigravity:antigravity:s-ext|target',
    hostApp: { name: 'Atlas Desktop', openable: true },
    ...overrides,
  });
}

describe('sessions hosted in a configured session-target app', () => {
  it('marks a two-line row with the target app’s badge, and leaves it to the panel on one line', () => {
    const s = hostAppSession();
    const lane = fx.lane({ id: '/Users/me/projects/northwind-app', sessions: [s] });
    const onOpen = vi.fn();

    for (const slim of [false, true]) {
      const host = document.body.appendChild(document.createElement('div'));
      const root = createRoot(host);
      act(() =>
        root.render(
          <AgentRow
            lane={lane}
            session={s}
            domId={`row-${slim ? 'slim' : 'full'}`}
            now={fx.NOW}
            slim={slim}
            selected={false}
            onSelect={() => {}}
            onOpen={onOpen}
          />,
        ),
      );
      const chip = host.querySelector('.ca-hostappchip');
      expect(chip?.textContent).toBe(slim ? undefined : 'Atlas Desktop');
      act(() => root.unmount());
      host.remove();
    }
  });

  it('shows the target badge and Open in <target> in the detail header, and hides CLI Resume details', () => {
    const s = hostAppSession();
    const lane = fx.lane({
      id: '/Users/me/projects/northwind-app',
      sessions: [s],
      targets: [fx.target({ id: s.openTarget, icon: 'app', label: 'Open in Atlas Desktop', detail: 'antigravity · Thread tools layout' })],
    });
    const onOpen = vi.fn();
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(<SessionHeader lane={lane} session={s} apps={fx.board().apps} now={fx.NOW} onOpen={onOpen} />));

    expect(host.querySelector('.ca-sessinsp-links .ca-hostappchip')?.textContent).toBe('Atlas Desktop');
    const mainBtn = host.querySelector<HTMLButtonElement>('.ca-split-main');
    expect(mainBtn?.textContent).toContain('Open in Atlas Desktop');
    expect(host.textContent).not.toContain('Resume in');
    act(() => mainBtn!.click());
    expect(onOpen).toHaveBeenCalledWith(s.openTarget);

    // Open Details: shows Runs in Atlas Desktop, not the CLI Resume command.
    const detailsBtn = host.querySelector<HTMLButtonElement>('.ca-sessinsp-detailsbtn')!;
    act(() => detailsBtn.click());
    expect(host.querySelector('.ca-kv')?.textContent).toContain('Runs in');
    expect(host.querySelector('.ca-kv')?.textContent).toContain('Atlas Desktop');
    expect(host.querySelector('.ca-kv')?.textContent).not.toContain('agy --conversation');

    act(() => root.unmount());
    host.remove();
  });

  it('falls back to folder targets in the detail header when the target app cannot open the conversation', () => {
    const s = hostAppSession({ hostApp: { name: 'Atlas Desktop', openable: false }, noOpen: true });
    const lane = fx.lane({
      id: '/Users/me/projects/northwind-app',
      sessions: [s],
      targets: [
        fx.target({ id: s.openTarget, icon: 'app', label: 'Runs in Atlas Desktop', disabled: true }),
        fx.target({ id: 'l|editor', icon: 'code', label: 'Open in Cursor' }),
      ],
    });
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(<SessionHeader lane={lane} session={s} apps={fx.board().apps} now={fx.NOW} onOpen={() => {}} />));

    expect(host.querySelector('.ca-sessinsp-links .ca-hostappchip')?.textContent).toBe('Atlas Desktop');
    const mainBtn = host.querySelector<HTMLButtonElement>('.ca-split-main');
    expect(mainBtn?.textContent).toContain('Open folder in VS Code');
    expect(host.textContent).not.toContain('Open in Atlas Desktop');
    expect(host.textContent).not.toContain('Resume in');
    act(() => root.unmount());
    host.remove();
  });

  it('replaces the reply composer and hides suggested replies with a non-resuming host-app footer', async () => {
    const s = hostAppSession({
      suggestions: { replies: ['Try again'], picks: {}, why: {}, at: fx.NOW - 10_000 },
    });
    const onOpen = vi.fn();
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(<Reply session={s} terminal="Rex" onOpen={onOpen} />));
    await settle();

    expect(host.querySelector('textarea')).toBeNull();
    expect(host.querySelector('.ca-suggest')).toBeNull();
    expect(host.textContent).not.toContain('resumes it in');
    const foot = host.querySelector('.ca-hostapp-foot');
    expect(foot?.textContent).toContain('Runs in Atlas Desktop');
    const openBtn = foot?.querySelector<HTMLButtonElement>('button');
    expect(openBtn?.textContent).toContain('Open in Atlas Desktop');
    act(() => openBtn!.click());
    expect(onOpen).toHaveBeenCalledTimes(1);

    act(() => root.unmount());
    host.remove();
  });

  it('shows Answer in <target> for openable approvals and a read-only note for non-openable ones', async () => {
    const openableWaiting = hostAppSession({ status: 'needs', need: 'approval', live: true, noOpen: false });
    const onOpen = vi.fn();
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(<Reply session={openableWaiting} terminal="Rex" onOpen={onOpen} />));
    await settle();
    await settle();

    const answerBtn = host.querySelector<HTMLButtonElement>('.ca-composer.is-waiting button');
    expect(answerBtn?.textContent).toContain('Answer in Atlas Desktop');
    // Footer does not duplicate the open button when Approval already shows Answer in <target>.
    expect(host.querySelector('.ca-hostapp-foot button')).toBeNull();
    act(() => answerBtn!.click());
    expect(onOpen).toHaveBeenCalledTimes(1);

    // Non-openable waiting session shows the target name without a button.
    const lockedWaiting = hostAppSession({ status: 'needs', need: 'approval', live: true, noOpen: true, hostApp: { name: 'Atlas Desktop', openable: false } });
    act(() => root.render(<Reply session={lockedWaiting} terminal="Rex" onOpen={onOpen} />));
    await settle();
    await settle();
    expect(host.querySelector('.ca-composer.is-waiting')?.textContent).toContain('Runs in Atlas Desktop; answer it there.');
    expect(host.querySelector('.ca-composer.is-waiting button')).toBeNull();

    act(() => root.unmount());
    host.remove();
  });

  it('removes Resume, Carry on, Try again, Run in, Move to, and Move folder from session menu actions', async () => {
    const acct = (name: string, harness: AccountInfo['harness']): AccountInfo => ({
      name, harness, home: `~/.${name}`, command: name, makesPages: false, copiesSettings: false,
      folderExists: true, signedIn: true, email: null, signInNote: null,
    });
    const accounts = [acct('antigravity', 'antigravity'), acct('claude', 'claude')];
    engine.answer('get_accounts', () => accounts);
    const s = hostAppSession({
      status: 'error',
      cutOff: fx.NOW - 60_000,
      apiError: { at: fx.NOW - 60_000, said: 'network error' },
      limit: { meter: 'week', resetsAt: fx.NOW - 10_000, at: fx.NOW - 60_000, moveTo: 'claude' },
    });
    const plain = fx.session({ key: 'antigravity:antigravity:s-plain', account: 'antigravity', harness: 'antigravity', resumeCommand: 'agy --conversation s-plain' });
    expect(moveTargetsFor(plain, accounts).length).toBeGreaterThan(0);
    expect(moveTargetsFor(s, accounts)).toEqual([]);

    const lane = fx.lane({
      id: '/Users/me/projects/northwind-app',
      sessions: [s, plain],
      targets: [fx.target({ id: s.openTarget, icon: 'app', label: 'Open in Atlas Desktop' })],
    });
    // Advance past `menus.ts`'s 60s account cache window so `readAccounts()` fetches our accounts.
    const nowSpy = vi.spyOn(Date, 'now').mockReturnValue(Date.now() + 120_000);
    try {
      menus.sessionActions(lane, plain, { terminal: 'Rex', report: { info: () => {}, error: () => {} }, open: () => {} });
      await settle();
    } finally {
      nowSpy.mockRestore();
    }
    const plainActs = menus.sessionActions(lane, plain, { terminal: 'Rex', report: { info: () => {}, error: () => {} }, open: () => {} });
    expect(plainActs.moveAccounts?.targets.length).toBeGreaterThan(0);

    const acts = menus.sessionActions(lane, s, {
      terminal: 'Rex',
      report: { info: () => {}, error: () => {} },
      open: () => {},
    });
    expect(acts.open?.label).toBe('Open in Atlas Desktop');
    expect(acts.resume).toBeUndefined();
    expect(acts.carryOn).toBeUndefined();
    expect(acts.carryOnLimit).toBeUndefined();
    expect(acts.tryAgain).toBeUndefined();
    expect(acts.runIn).toBeUndefined();
    expect(acts.move).toBeUndefined();
    expect(acts.moveOn).toBeUndefined();
    expect(acts.moveAccounts).toBeUndefined();
    expect(acts.moveFolder).toBeUndefined();

    const locked = hostAppSession({ hostApp: { name: 'Atlas Desktop', openable: false } });
    const lockedActs = menus.sessionActions(lane, locked, {
      terminal: 'Rex',
      report: { info: () => {}, error: () => {} },
      open: () => {},
    });
    expect(lockedActs.open).toBeUndefined();
  });
});
