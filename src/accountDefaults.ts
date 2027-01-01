// Pure rules for per-account defaults (mode, model, effort, start place) shown in the bottom
// status bar's hover card (`ui/StatusBar.tsx`, `ui/AccountDefaults.tsx`) and in Settings ›
// Accounts (`ui/AccountsSection.tsx`).

import { HARNESS_EFFORTS, HARNESS_WORD } from './harness';
import { defaultEffortForModel, effortLabel } from './start';
import type { AccountDefaults, DefaultModeOption, DefaultModelOption, Harness, ModeKind } from './types';
import { MODE_ICON } from './ui/ModeLabel';

/** Finds `account`'s defaults entry in a board list. */
export function defaultsOf(list: readonly AccountDefaults[] | undefined, account: string): AccountDefaults | undefined {
  return list?.find((d) => d.account === account);
}

/** The icon for a default-mode option (respects an explicit per-option override such as `lock`). */
export function modeIconOf(mode: Pick<DefaultModeOption, 'kind' | 'icon'>): string {
  return mode.icon ?? MODE_ICON[mode.kind] ?? MODE_ICON.other;
}

/** The icon for a read-only mode kind (e.g. Cursor desktop app's `secondaryMode`). */
export function kindIconOf(kind: ModeKind): string {
  return MODE_ICON[kind] ?? MODE_ICON.other;
}

/** The active `DefaultModeOption` for `d`, when known. */
export function currentModeOf(d: Pick<AccountDefaults, 'mode' | 'modes'> | undefined): DefaultModeOption | null {
  if (!d?.mode) return null;
  return d.modes.find((m) => m.id === d.mode) ?? null;
}

/** Compact model label for tight UI rows: turns `Opus 5.6 (1M context)` into `Opus 5.6 (1M)`. */
export function shortModelLabel(label: string): string {
  return label.replace(/\s*\(1M context\)/i, ' (1M)');
}

/** The active default model option when listed, else null. */
export function currentModelOption(d: Pick<AccountDefaults, 'model' | 'models'>): DefaultModelOption | null {
  if (!d.model) return null;
  return d.models.find((m) => m.id === d.model) ?? null;
}

/** Whether the hover card has at least one default control to render for `d`. */
export function hasDefaultControls(d: AccountDefaults | undefined): boolean {
  if (!d) return false;
  return d.modes.length > 0 || !!d.modelSource || d.startPlaces.length > 1 || !!d.settingsPath;
}

export interface ResolvedEffort {
  /** All levels the harness knows, lowest first. Empty on harnesses without effort (Antigravity, Cursor). */
  all: readonly { readonly id: string; readonly label: string }[];
  /** Levels the active default model supports, lowest first. */
  levels: readonly { readonly id: string; readonly label: string }[];
  /** Per-account override in `config.toml` (`null` means inherited from harness/native default). */
  value: string | null;
  /** The effective level used when `value` is null (harness default, else native config). */
  inherited: string | null;
  /** Display label of the active or inherited level. */
  shownLabel: string | null;
  /** Where the effective level comes from: `override`, `inherited`, or null. */
  tag: 'override' | 'inherited' | null;
  /** Whether the chosen model accepts reasoning effort levels (e.g. false for Haiku). */
  takesEffort: boolean;
  /** Quiet note when the harness or model takes no effort level. */
  note: string | null;
}

/** Resolves the effort step bar state for an account's defaults card. */
export function resolvedEffortOf(harness: Harness, d: AccountDefaults): ResolvedEffort {
  const all = HARNESS_EFFORTS[harness];
  if (all.length === 0) {
    return {
      all: [],
      levels: [],
      value: null,
      inherited: null,
      shownLabel: null,
      tag: null,
      takesEffort: false,
      note: `${HARNESS_WORD[harness]} picks its own`,
    };
  }
  const activeModel = currentModelOption(d);
  const noEffortModel = activeModel?.detail?.toLowerCase().includes('no effort') ?? false;
  if (noEffortModel) {
    return {
      all,
      levels: [],
      value: d.effort ?? null,
      inherited: null,
      shownLabel: null,
      tag: null,
      takesEffort: false,
      note: activeModel?.detail ?? 'Takes no effort',
    };
  }
  const supported = activeModel?.efforts?.length ? all.filter((e) => activeModel.efforts!.includes(e.id)) : all;
  const levels = supported.length > 0 ? supported : all;
  const fromKind = d.harnessEffort ? 'harness' : d.nativeEffort ? 'native' : null;
  const rawDefault = d.harnessEffort || d.nativeEffort || null;
  const inherited = defaultEffortForModel(all, levels, rawDefault, fromKind);
  const value = d.effort && all.some((e) => e.id === d.effort) ? d.effort : null;
  const activeId = value ?? inherited;
  const shownLabel = effortLabel(all, activeId);
  const tag = value ? 'override' : inherited ? 'inherited' : null;
  return { all, levels, value, inherited, shownLabel, tag, takesEffort: true, note: null };
}

/** Short screen-reader phrase when an account defaults to skipping permission prompts. */
export function skipsAriaPhrase(d: AccountDefaults | undefined): string | null {
  if (!d?.modeSkips) return null;
  const active = currentModeOf(d);
  return `Default mode: ${active?.label ?? 'Bypass'}`;
}
