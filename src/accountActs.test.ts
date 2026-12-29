// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from 'vitest';
import { engine, settle } from './testing/dom';
import { accountActsOf } from './accountActs';
import type { Training } from './types';

// What the main window's usage bar, its notices and Settings ask for an account (accountActs.ts).

let did: string[] = [];
beforeEach(() => {
  did = [];
});
const acts = () =>
  accountActsOf({
    report: { error: (m) => void did.push(`error: ${m}`), info: (m) => void did.push(`info: ${m}`) },
    track: (label, work) => {
      did.push(`busy: ${label}`);
      return work;
    },
  });
const training = (over: Partial<Training> = {}): Training => ({ account: 'northwind', state: 'off', note: '', canStop: true, url: null, asOf: null, ...over });

describe('what’s asked for an account', () => {
  it('opens config.toml, saying why when it can’t', async () => {
    acts().editConfig();
    await settle();
    expect([engine.sent('open_config'), did]).toEqual([[{}], []]);
    engine.answer('open_config', () => {
      throw new Error('No editor.');
    });
    acts().editConfig();
    await settle();
    expect(did).toEqual(['error: Error: No editor.']);
  });

  it('signs an account in, and says where', async () => {
    acts().startSignIn('northwind');
    await settle();
    expect(engine.sent('sign_in')).toEqual([{ name: 'northwind' }]);
    expect(did).toEqual(['info: Signing in to northwind in your terminal.']);
  });

  it('turns training off for an account, showing it’s under way, and says it’s off', async () => {
    engine.answer('stop_training', training());
    acts().turnOffTraining('northwind');
    await settle();
    expect(engine.sent('stop_training')).toEqual([{ name: 'northwind' }]);
    expect(did).toEqual(['busy: Turning off training for northwind…', 'info: Training is off for northwind.']);
  });

  it('says so when training still reads as on after it was asked off, or the engine turns it down', async () => {
    engine.answer('stop_training', training({ state: 'on', note: 'Its setting is managed by the team.' }));
    acts().turnOffTraining('northwind');
    await settle();
    expect(did[1]).toBe('error: Training for northwind was asked to turn off, but still reads as on. Its setting is managed by the team.');
    did = [];
    engine.answer('stop_training', () => {
      throw new Error('Signed out.');
    });
    acts().turnOffTraining('northwind');
    await settle();
    expect(did[1]).toBe('error: Signed out.');
  });

  it('fixes privacy settings for an account, hints to restart local sessions, and reports leftover issues', async () => {
    engine.answer(
      'fix_privacy',
      training({
        level: 'private',
        checks: [
          { id: 'training', label: 'Model training', level: 'no-training', state: 'off', note: 'Off.', canFix: false, local: false },
          { id: 'error-reporting', label: 'Error reporting', level: 'private', state: 'off', note: 'Off.', canFix: true, local: true },
        ],
      }),
    );
    acts().fixAccountPrivacy('northwind');
    await settle();
    expect(engine.sent('fix_privacy')).toEqual([{ name: 'northwind' }]);
    expect(did).toEqual([
      'busy: Applying privacy settings for northwind…',
      'info: Privacy settings applied for northwind. Restart running sessions for changes to take effect.',
    ]);

    did = [];
    engine.answer(
      'fix_privacy',
      training({
        level: 'strict',
        checks: [
          { id: 'auto-update', label: 'CLI auto-updates', level: 'strict', state: 'on', note: 'Set AGY_CLI_DISABLE_AUTO_UPDATE=1.', canFix: false, local: true },
        ],
      }),
    );
    acts().fixAccountPrivacy('northwind');
    await settle();
    expect(did[1]).toBe('error: Some privacy settings for northwind still need attention (CLI auto-updates). Set AGY_CLI_DISABLE_AUTO_UPDATE=1.');

    did = [];
    engine.answer(
      'fix_privacy',
      training({
        state: 'unknown',
        note: 'Sign-in expired.',
        level: 'private',
        stopUnverified: true,
        checks: [
          { id: 'training', label: 'Model training', level: 'no-training', state: 'unknown', note: 'Sign-in expired.', canFix: false, local: false },
          { id: 'error-reporting', label: 'Error reporting', level: 'private', state: 'off', note: 'Off.', canFix: true, local: true },
        ],
      }),
    );
    acts().fixAccountPrivacy('northwind');
    await settle();
    expect(did[1]).toBe("error: Training for northwind was asked to turn off, but Codealong couldn't read it back to check: Sign-in expired.");
  });

  it('updates an account’s command line, showing it’s under way, and says how it went', async () => {
    engine.answer('update_cli', 'Codex is updated to 0.180.0.');
    acts().updateCommandLine('northwind', 'codex');
    await settle();
    expect(engine.sent('update_cli')).toEqual([{ name: 'northwind' }]);
    expect(did).toEqual(['busy: Updating Codex…', 'info: Codex is updated to 0.180.0.']);
    did = [];
    engine.answer('update_cli', () => {
      throw new Error('Codex wasn’t updated: brew timed out');
    });
    acts().updateCommandLine('northwind', 'codex');
    await settle();
    expect(did[1]).toBe('error: Codex wasn’t updated: brew timed out');
  });

  it('uses a limit reset, the one named when one is, and says how it went', async () => {
    engine.answer('use_reset', { reset: true, message: 'Reset northwind’s weekly limit.' });
    acts().resetLimits('northwind');
    acts().resetLimits('northwind', 'credit-2');
    await settle();
    expect(engine.sent('use_reset')).toEqual([
      { name: 'northwind', credit: null },
      { name: 'northwind', credit: 'credit-2' },
    ]);
    expect(did).toEqual(['busy: Resetting northwind’s limits…', 'busy: Resetting northwind’s limits…', 'info: Reset northwind’s weekly limit.', 'info: Reset northwind’s weekly limit.']);

    did = [];
    engine.answer('use_reset', { reset: false, message: 'northwind has no resets left.' });
    acts().resetLimits('northwind');
    await settle();
    expect(did[1]).toBe('error: northwind has no resets left.');
  });

  it('lets a limit reset expire, with the way back, and says why when it can’t', async () => {
    const undos: { message: string; undo: () => void }[] = [];
    const mine = () => accountActsOf({ report: { error: (m) => void did.push(`error: ${m}`), info: () => {}, undo: (u) => void undos.push(u) }, track: (_, work) => work });
    mine().letExpire('northwind', 'credit-2');
    await settle();
    expect(undos.map((u) => u.message)).toEqual(['northwind’s limit reset will expire unused.']);
    undos[0].undo();
    await settle();
    expect(engine.sent('let_reset_expire')).toEqual([
      { name: 'northwind', credit: 'credit-2', on: true },
      { name: 'northwind', credit: 'credit-2', on: false },
    ]);
    engine.answer('let_reset_expire', () => {
      throw new Error('northwind doesn’t hold that reset any more.');
    });
    mine().letExpire('northwind', 'credit-2');
    await settle();
    expect([undos.length, did]).toEqual([1, ['error: northwind doesn’t hold that reset any more.']]);
  });
});
