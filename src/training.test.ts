import { describe, expect, it } from 'vitest';
import {
  afterFix,
  afterStop,
  canFix,
  cardTitle,
  failingChecks,
  fixButtonLabel,
  fixSuccessMessage,
  fixUrl,
  flagged,
  flagLabel,
  flagSummary,
  optionalChecks,
  readNote,
  trainingOf,
  trainingTag,
} from './training';
import type { PrivacyCheck, Training } from './types';

const reading = (state: Training['state'], account = 'claude'): Training => ({ account, state, note: 'Help improve Claude is on.', canStop: true, url: null, asOf: 1 });

const check = (over: Partial<PrivacyCheck> & Pick<PrivacyCheck, 'id' | 'label' | 'level' | 'state'>): PrivacyCheck => ({
  note: `${over.label} is ${over.state}.`,
  canFix: true,
  local: over.id !== 'training',
  ...over,
});

describe('training', () => {
  it('flags only accounts the provider may train on, or where nothing is chosen', () => {
    expect([reading('on'), reading('unset'), reading('off'), reading('unknown')].map(flagged)).toEqual([true, true, false, false]);
    expect(flagged(undefined)).toBe(false);
  });

  it('finds an account by name, none before the first read', () => {
    const list = [reading('on', 'claude'), reading('off', 'codex')];
    expect(trainingOf(list, 'codex')?.state).toBe('off');
    expect(trainingOf(list, 'cursor')).toBeUndefined();
    expect(trainingOf(undefined, 'claude')).toBeUndefined();
  });

  it('says what the flag is for', () => {
    expect(flagLabel(reading('on'))).toBe('Training on');
    expect(flagLabel(reading('unset'))).toBe('Training not set');
    expect(cardTitle(reading('on'))).toBe('Training is on');
    expect(cardTitle(reading('unset'))).toBe("Training isn't turned off");
  });

  it('tags every account Settings can tell about', () => {
    expect(trainingTag(reading('off'))).toEqual({ word: 'Not trained on', ok: true });
    expect(trainingTag(reading('on'))).toEqual({ word: 'Training on', ok: false });
    expect(trainingTag(reading('unknown'))).toBeNull();
  });

  it('says when it was read, and why not since', () => {
    const now = 10 * 60e3;
    expect(readNote({ ...reading('off'), asOf: now - 3 * 60e3 }, now)).toMatch(/^Setting read /);
    expect(readNote({ ...reading('off'), asOf: now - 3 * 60e3, stale: 'Sign-in expired: run `claude` once.' }, now)).toMatch(/; reading it again failed: Sign-in expired: run claude once\.$/);
    expect(readNote({ ...reading('unknown'), asOf: null }, now)).toBeNull();
  });

  it('says when a turn-off did not take', () => {
    expect(afterStop(reading('off'))).toBeNull();
    expect(afterStop(reading('on'))).toMatch(/^Training for claude was asked to turn off, but still reads as on/);
    expect(afterStop({ ...reading('unknown'), note: 'Sign-in expired.' })).toBe("Training for claude was asked to turn off, but Codealong couldn't read it back to check: Sign-in expired.");
  });

  it('evaluates multi-check privacy readings against the effective level', () => {
    const checks: PrivacyCheck[] = [
      check({ id: 'training', label: 'Model training', level: 'no-training', state: 'off', local: false }),
      check({ id: 'error-reporting', label: 'Error reporting', level: 'private', state: 'off' }),
      check({ id: 'telemetry', label: 'Usage telemetry', level: 'no-telemetry', state: 'on', sideEffect: 'Disables Remote Control.' }),
      check({ id: 'nonessential', label: 'Non-essential traffic', level: 'strict', state: 'on' }),
    ];

    const atPrivate: Training = { ...reading('off'), level: 'private', checks };
    expect(flagged(atPrivate)).toBe(false);
    expect(failingChecks(atPrivate)).toEqual([]);
    expect(optionalChecks(atPrivate).map((c) => c.id)).toEqual(['telemetry', 'nonessential']);
    expect(trainingTag(atPrivate)).toEqual({ word: 'Privacy ok', ok: true });

    const atNoTelemetry: Training = { ...atPrivate, level: 'no-telemetry' };
    expect(flagged(atNoTelemetry)).toBe(true);
    expect(failingChecks(atNoTelemetry).map((c) => c.id)).toEqual(['telemetry']);
    expect(optionalChecks(atNoTelemetry).map((c) => c.id)).toEqual(['nonessential']);
    expect(flagLabel(atNoTelemetry)).toBe('1 privacy issue');
    expect(cardTitle(atNoTelemetry)).toBe('1 privacy setting is on');
    expect(fixButtonLabel(atNoTelemetry)).toBe('Fix privacy settings');
    expect(canFix(atNoTelemetry)).toBe(true);

    const atStrict: Training = { ...atPrivate, level: 'strict' };
    expect(failingChecks(atStrict).map((c) => c.id)).toEqual(['telemetry', 'nonessential']);
    expect(flagLabel(atStrict)).toBe('2 privacy issues');
    expect(cardTitle(atStrict)).toBe('2 privacy settings are on');
    expect(flagSummary(atStrict)).toBe('Usage telemetry, Non-essential traffic');

    const atOff: Training = { ...atStrict, level: 'off' };
    expect(flagged(atOff)).toBe(false);
    expect(failingChecks(atOff)).toEqual([]);
    expect(trainingTag(atOff)).toBeNull();
  });

  it('distinguishes local-only ok, unfixable checks, and post-fix messages', () => {
    const opencodeOk: Training = {
      ...reading('unknown', 'opencode'),
      level: 'private',
      checks: [
        check({ id: 'training', label: 'Model training', level: 'no-training', state: 'unknown', canFix: false, local: false }),
        check({ id: 'session-sharing', label: 'Session sharing', level: 'private', state: 'off' }),
      ],
    };
    expect(flagged(opencodeOk)).toBe(false);
    expect(trainingTag(opencodeOk)).toEqual({ word: 'Local privacy ok', ok: true });
    expect(fixSuccessMessage(opencodeOk)).toContain('Restart running sessions');

    const trainingOnly: Training = {
      ...reading('on', 'claude'),
      level: 'no-training',
      checks: [
        check({ id: 'training', label: 'Model training', level: 'no-training', state: 'on', local: false, url: 'https://claude.ai/settings/data-privacy-controls' }),
      ],
    };
    expect(fixButtonLabel(trainingOnly)).toBe('Turn off training');
    expect(fixUrl(trainingOnly)).toBe('https://claude.ai/settings/data-privacy-controls');

    const unfixable: Training = {
      ...reading('off', 'antigravity'),
      level: 'strict',
      checks: [
        check({ id: 'training', label: 'Enable Telemetry', level: 'no-training', state: 'off', local: false }),
        check({ id: 'auto-update', label: 'CLI auto-updates', level: 'strict', state: 'on', canFix: false, note: 'Set AGY_CLI_DISABLE_AUTO_UPDATE=1 in your shell.' }),
      ],
    };
    expect(flagged(unfixable)).toBe(true);
    expect(canFix(unfixable)).toBe(false);
    expect(afterFix(unfixable)).toBe('Some privacy settings for antigravity still need attention (CLI auto-updates). Set AGY_CLI_DISABLE_AUTO_UPDATE=1 in your shell.');
    expect(afterFix(opencodeOk)).toBeNull();

    const unverifiedStop: Training = {
      ...reading('unknown', 'claude'),
      note: 'Sign-in expired.',
      level: 'private',
      stopUnverified: true,
      checks: [
        check({ id: 'training', label: 'Model training', level: 'no-training', state: 'unknown', canFix: false, local: false, note: 'Sign-in expired.' }),
        check({ id: 'error-reporting', label: 'Error reporting', level: 'private', state: 'off' }),
      ],
    };
    expect(afterFix(unverifiedStop)).toBe("Training for claude was asked to turn off, but Codealong couldn't read it back to check: Sign-in expired.");
  });
});
