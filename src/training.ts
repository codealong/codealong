// Whether each account's provider may train its models on what the account sends, and how its
// local harness privacy settings stand against `[privacy] level` (or its boundary override), as
// the engine reads them (training.rs): which accounts the usage bar flags, and the words its card
// and Settings › Accounts use.
import { agoPhrase } from './format';
import type { PrivacyCheck, PrivacyLevel, Training } from './types';

export interface PrivacyLevelMeta {
  id: PrivacyLevel;
  label: string;
  summary: string;
  tradeoff?: string;
}

/** Privacy check levels in ascending order of strictness. */
export const PRIVACY_LEVELS: readonly PrivacyLevelMeta[] = [
  {
    id: 'off',
    label: 'Off',
    summary: 'Don’t flag privacy settings in the usage bar.',
  },
  {
    id: 'no-training',
    label: 'No training',
    summary: 'Checks that providers don’t train models on your work and OpenCode isn’t set to auto-share sessions.',
  },
  {
    id: 'private',
    label: 'Private',
    summary: 'No model training, error reports, feedback surveys or commands, session sharing, Codex analytics, or Cursor desktop telemetry. Keeps Claude Remote Control and feature flags working.',
  },
  {
    id: 'no-telemetry',
    label: 'No telemetry',
    summary: 'Everything in Private, plus turns off Claude Code usage telemetry (DISABLE_TELEMETRY=1).',
    tradeoff: 'In Claude Code, disabling telemetry also turns off live feature flags and Remote Control.',
  },
  {
    id: 'strict',
    label: 'Strict',
    summary: 'Everything in No telemetry, plus turns off non-essential traffic, feature flags, and startup update checks.',
    tradeoff: 'In Claude Code, also disables auto-updates, Remote Control, Voice mode, remote plugin downloads, and built-in GitHub checks.',
  },
];

const LEVEL_RANK: Record<PrivacyLevel, number> = {
  off: 0,
  'no-training': 1,
  private: 2,
  'no-telemetry': 3,
  strict: 4,
};

export function privacyLevelInfo(level: PrivacyLevel | undefined): PrivacyLevelMeta {
  return PRIVACY_LEVELS.find((l) => l.id === level) ?? PRIVACY_LEVELS[2];
}

export function privacyLevelLabel(level: PrivacyLevel | undefined): string {
  return privacyLevelInfo(level).label;
}

/** Effective level on a reading (legacy readings without `level` behave as `private`). */
export function effectiveLevel(t: Training | undefined): PrivacyLevel {
  return t?.level ?? 'private';
}

/** Whether `check` is required at `level`. */
export function checkRequired(check: PrivacyCheck, level: PrivacyLevel): boolean {
  return level !== 'off' && LEVEL_RANK[check.level] <= LEVEL_RANK[level];
}

/** Required checks on `t` that are currently failing (`on` or `unset`). */
export function failingChecks(t: Training | undefined): PrivacyCheck[] {
  if (!t) return [];
  const level = effectiveLevel(t);
  if (level === 'off') return [];
  const checks = t.checks ?? [];
  return checks.filter((c) => checkRequired(c, level) && (c.state === 'on' || c.state === 'unset'));
}

/** Checks on `t` that aren't required at its effective level (shown as informational context). */
export function optionalChecks(t: Training | undefined): PrivacyCheck[] {
  if (!t) return [];
  const level = effectiveLevel(t);
  return (t.checks ?? []).filter((c) => !checkRequired(c, level));
}

/** An account's reading, when it's been read. */
export function trainingOf(list: Training[] | undefined, account: string): Training | undefined {
  return list?.find((t) => t.account === account);
}

/** The usage bar flags it: at least one check required by its privacy level is on or unset.
 *  Falls back to the legacy cloud `state` when `checks` is absent (e.g. older fixtures/tests). */
export function flagged(t: Training | undefined): t is Training {
  if (!t) return false;
  if (effectiveLevel(t) === 'off') return false;
  if (t.checks && t.checks.length > 0) return failingChecks(t).length > 0;
  return t.state === 'on' || t.state === 'unset';
}

/** True when Codealong can fix at least one failing privacy check for `t`. */
export function canFix(t: Training | undefined): boolean {
  if (!flagged(t)) return false;
  if (t.checks && t.checks.length > 0) return failingChecks(t).some((c) => c.canFix);
  return t.canStop;
}

/** Provider settings page URL for a failing check (or legacy `t.url`), if any. */
export function fixUrl(t: Training | undefined): string | null {
  if (!flagged(t)) return null;
  if (t.checks && t.checks.length > 0) {
    return failingChecks(t).find((c) => c.url)?.url ?? null;
  }
  return t.url;
}

function onlyTrainingFails(t: Training): boolean {
  const failing = failingChecks(t);
  if (t.checks && t.checks.length > 0) return failing.length === 1 && failing[0].id === 'training';
  return t.state === 'on' || t.state === 'unset';
}

/** Button label for fixing `t`: keeps familiar "Turn off training" when only training fails. */
export function fixButtonLabel(t: Training): string {
  return onlyTrainingFails(t) ? 'Turn off training' : 'Fix privacy settings';
}

/** The flag's own words, beside the account's chip or tag. */
export function flagLabel(t: Training): string {
  if (onlyTrainingFails(t)) {
    return t.state === 'unset' ? 'Training not set' : 'Training on';
  }
  const n = failingChecks(t).length;
  return n === 1 ? '1 privacy issue' : `${n} privacy issues`;
}

/** Its heading in the chip's card, under the account's name. */
export function cardTitle(t: Training): string {
  if (onlyTrainingFails(t)) {
    return t.state === 'unset' ? "Training isn't turned off" : 'Training is on';
  }
  const n = failingChecks(t).length;
  return n === 1 ? '1 privacy setting is on' : `${n} privacy settings are on`;
}

/** One-line summary of what's flagged on `t`, for accessible labels. */
export function flagSummary(t: Training): string {
  const failing = failingChecks(t);
  if (failing.length === 0) return t.note.replace(/`/g, '');
  if (failing.length === 1) return failing[0].note.replace(/`/g, '');
  return failing.map((c) => c.label).join(', ');
}

/** What Settings › Accounts says of it, as a tag; nothing when checks are off or nothing can be read. */
export function trainingTag(t: Training | undefined): { word: string; ok: boolean } | null {
  if (!t) return null;
  const level = effectiveLevel(t);
  if (level === 'off') return null;
  const checks = t.checks ?? [];
  if (checks.length === 0) {
    if (t.state === 'unknown') return null;
    return t.state === 'off' ? { word: 'Not trained on', ok: true } : { word: flagLabel(t), ok: false };
  }
  const failing = failingChecks(t);
  if (failing.length > 0) return { word: flagLabel(t), ok: false };
  const required = checks.filter((c) => checkRequired(c, level));
  if (required.every((c) => c.state === 'unknown')) return null;
  if (level === 'no-training' && t.state === 'off') return { word: 'Not trained on', ok: true };
  if (t.state === 'unknown') return { word: 'Local privacy ok', ok: true };
  return { word: 'Privacy ok', ok: true };
}

/** When it was read, and why it couldn't be read since when that failed; null when it never was. */
export function readNote(t: Training, now: number): string | null {
  if (!t.asOf) return null;
  const read = `Setting read ${agoPhrase(t.asOf, now)}`;
  return t.stale ? `${read}; reading it again failed: ${t.stale.replace(/`/g, '')}` : read;
}

/** How a training turn-off went, from the reading after it: null when it's off, else why not. */
export function afterStop(t: Training): string | null {
  switch (t.state) {
    case 'off':
      return null;
    case 'unknown':
      return `Training for ${t.account} was asked to turn off, but Codealong couldn't read it back to check: ${t.note}`;
    default:
      return `Training for ${t.account} was asked to turn off, but still reads as on. ${t.note}`;
  }
}

/** How a full privacy fix went: null when no required checks still fail and any attempted cloud
 *  turn-off verified off, else why not. */
export function afterFix(t: Training): string | null {
  if (!t.checks || t.checks.length === 0) return afterStop(t);
  const still = failingChecks(t);
  const unverified = t.stopUnverified
    ? `Training for ${t.account} was asked to turn off, but Codealong couldn't read it back to check: ${t.note}`
    : null;
  if (still.length === 0) return unverified;
  const names = still.map((c) => c.label).join(', ');
  const detail = still.length === 1 ? ` ${still[0].note}` : '';
  const msg = `Some privacy settings for ${t.account} still need attention (${names}).${detail}`;
  return unverified ? `${unverified} ${msg}` : msg;
}

/** Success toast after fixing an account's privacy settings. */
export function fixSuccessMessage(t: Training): string {
  const hasLocal = (t.checks ?? []).some((c) => c.local && checkRequired(c, effectiveLevel(t)) && c.state === 'off');
  if (hasLocal) {
    return `Privacy settings applied for ${t.account}. Restart running sessions for changes to take effect.`;
  }
  return `Training is off for ${t.account}.`;
}
