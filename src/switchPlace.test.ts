import { describe, expect, it } from 'vitest';
import * as fx from './testing/fixtures';
import type { StartAccount } from './types';
import { canSwitchPlace, currentPlace, moveNowNote, switchPlaceNote, switchPlacesFor } from './switchPlace';

const claudeAccount: StartAccount = {
  name: 'claude',
  harness: 'claude',
  chosen: 'codealong',
  unavailable: null,
  defaultModel: 'opus',
  models: [{ id: 'opus', label: 'Opus' }],
  efforts: [{ id: 'high', label: 'High' }],
  places: [
    { place: 'codealong', label: 'Codealong', behind: false },
    { place: 'terminal', label: 'Ghostty', behind: false },
    { place: 'background', label: 'Background', behind: false },
    { place: 'claude-app', label: 'Claude app', behind: false },
  ],
  resumes: ['codealong', 'terminal', 'background', 'claude-app'],
  switchesModel: true,
  switchesEffort: true,
  switchesMidTurn: true,
  switchesInApp: false,
};

describe('switchPlace rules', () => {
  it('identifies currentPlace for hosted, terminal, background, app, and stopped sessions', () => {
    expect(currentPlace(fx.session({ hosted: true, live: true }))).toBe('codealong');
    expect(currentPlace(fx.session({ hosted: true, live: false }))).toBe('codealong');
    expect(currentPlace(fx.session({ live: true, surface: 'cli', pid: 42 }))).toBe('terminal');
    expect(currentPlace(fx.session({ live: true, surface: 'cli', attachCommand: 'claude --attach a' }))).toBe('background');
    expect(currentPlace(fx.session({ live: true, surface: 'cli', pid: 42 }), { kind: 'background' })).toBe('background');
    expect(currentPlace(fx.session({ live: true, surface: 'app' }))).toBeNull();
    expect(currentPlace(fx.session({ live: true, surface: 'cli', pid: 42, hostApp: { name: 'Atlas Desktop', openable: true } }))).toBeNull();
    expect(currentPlace(fx.session({ live: false }))).toBeNull();
  });

  it('allows hosted sessions and closable local CLI/background sessions, and excludes remote, app, visitor, and moved sessions', () => {
    expect(canSwitchPlace(fx.session({ hosted: true, live: true }))).toBe(true);
    expect(canSwitchPlace(fx.session({ hosted: true, live: false }))).toBe(true);
    expect(canSwitchPlace(fx.session({ live: true, surface: 'cli', pid: 100 }))).toBe(true);
    expect(canSwitchPlace(fx.session({ live: true, surface: 'cli', attachCommand: 'claude --attach a' }))).toBe(true);

    expect(canSwitchPlace(fx.session({ live: true, surface: 'cli', pid: null }))).toBe(false);
    expect(canSwitchPlace(fx.session({ live: true, surface: 'app' }))).toBe(false);
    expect(canSwitchPlace(fx.session({ key: '@remote1:claude:claude:s1', hosted: true, live: true }))).toBe(false);
    expect(canSwitchPlace(fx.session({ hosted: true, live: true, visitor: '/other' }))).toBe(false);
    expect(canSwitchPlace(fx.session({ hosted: true, live: true, movedTo: 'claude:claude2:s2' }))).toBe(false);
    expect(canSwitchPlace(fx.session({ live: true, surface: 'cli', pid: 100, hostApp: { name: 'Atlas Desktop', openable: true } }))).toBe(false);
  });

  it('offers place switches in both directions and reports busy only while working or waiting on an approval/question', () => {
    // Hosted session asking a question in prose (Asks you): between turns, immediately switchable.
    const asks = fx.session({ hosted: true, live: true, status: 'needs', asks: true });
    const asksSwitch = switchPlacesFor(asks, claudeAccount);
    expect(asksSwitch?.current).toBe('codealong');
    expect(asksSwitch?.busy).toBeNull();
    expect(asksSwitch?.places.map((p) => p.place)).toEqual(['codealong', 'terminal', 'background', 'claude-app']);

    // Hosted session actively working: busy until turn ends.
    const working = fx.session({ hosted: true, live: true, status: 'working' });
    expect(switchPlacesFor(working, claudeAccount)?.busy).toBe('once its turn ends');

    // Hosted session waiting on a tool approval: busy until answered.
    const approval = fx.session({ hosted: true, live: true, status: 'needs', need: 'approval' });
    expect(switchPlacesFor(approval, claudeAccount)?.busy).toBe('once you’ve answered it');

    // Session whose turn ended on a background command that has stalled: matches harness::turn_running
    // (not busy, since the turn itself ended and only background work remains).
    const stalledBg = fx.session({ hosted: true, live: true, status: 'needs', stalledSince: 1_000, background: 'npm run dev' });
    expect(switchPlacesFor(stalledBg, claudeAccount)?.busy).toBeNull();

    // Session stalled mid-turn (no background command): still busy until turn ends.
    const stalledTurn = fx.session({ hosted: true, live: true, status: 'needs', stalledSince: 1_000 });
    expect(switchPlacesFor(stalledTurn, claudeAccount)?.busy).toBe('once its turn ends');

    // Terminal session idle: switchable to Codealong, Background, Claude app.
    const inTerminal = fx.session({ live: true, surface: 'cli', pid: 123, status: 'idle' });
    const termSwitch = switchPlacesFor(inTerminal, claudeAccount, { kind: 'typed', app: 'Ghostty' });
    expect(termSwitch?.current).toBe('terminal');
    expect(termSwitch?.busy).toBeNull();

    // Account with only one resumable place offers no switcher.
    const singlePlace: StartAccount = { ...claudeAccount, places: [{ place: 'codealong', label: 'Codealong', behind: false }], resumes: ['codealong'] };
    expect(switchPlacesFor(asks, singlePlace)).toBeNull();
  });

  // A place picked while the session is busy is where it goes on once it's free (placemove.rs),
  // where it had said only when it could move and offered nothing (2026-12-17).
  it('moves a busy session once it’s free, to the place picked', () => {
    const approval = fx.session({ hosted: true, live: true, status: 'needs', need: 'approval', movingTo: 'terminal' });
    const picked = switchPlacesFor(approval, claudeAccount);
    expect([picked?.busy, picked?.moving, picked?.movesNow]).toEqual(['once you’ve answered it', 'terminal', true]);
    // A terminal's prompt can't be withdrawn: it moves once you've answered it there.
    const inTerminal = fx.session({ live: true, surface: 'cli', pid: 42, status: 'needs', need: 'approval', movingTo: 'codealong' });
    expect(switchPlacesFor(inTerminal, claudeAccount, { kind: 'typed', app: 'Ghostty' })?.movesNow).toBe(false);
    expect(switchPlacesFor({ ...inTerminal, status: 'working' }, claudeAccount, { kind: 'typed', app: 'Ghostty' })?.movesNow).toBe(true);
    expect(switchPlaceNote('terminal', false, false, picked!.busy, picked!.moving)).toBe('Moves here once you’ve answered it');
    expect(switchPlaceNote('background', false, false, picked!.busy, picked!.moving)).toBe('Moves it here once you’ve answered it');
    expect(switchPlaceNote('codealong', false, true, picked!.busy, picked!.moving)).toBe('Running here now: pick it to stay');
    expect(moveNowNote(picked!.busy)).toBe('Withdraws what it asks you, then moves it');
    expect(moveNowNote('once its turn ends')).toBe('Stops its turn, then moves it');
    // Where it runs already, it's moving nowhere.
    expect(switchPlacesFor(fx.session({ hosted: true, live: true, status: 'working', movingTo: 'codealong' }), claudeAccount)?.moving).toBeNull();
  });

  it('describes current, busy, and target places clearly', () => {
    expect(switchPlaceNote('codealong', false, true, null)).toBe('Running here now');
    expect(switchPlaceNote('terminal', false, false, 'once its turn ends')).toBe('Moves it here once its turn ends');
    expect(switchPlaceNote('terminal', false, false, null)).toBe('Moves it to a new terminal tab');
    expect(switchPlaceNote('codealong', false, false, null)).toBe('Closes it there and runs it in Codealong');
    expect(switchPlaceNote('background', false, false, null)).toBe('Moves it to the background; attach any time');
    expect(switchPlaceNote('background', true, false, null)).toBe('Moves it to a tab behind your windows');
  });
});
