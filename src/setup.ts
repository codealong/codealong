// The setup wizard's choices (ui/SetupDialog.tsx), as pure functions: what it starts ticked, what
// each row says, and what config.toml gets once you're done. The engine's side, what it offers
// and when it shows by itself, is src-tauri/crates/engine/src/setup.rs.

import type { AccountCfg, Config, EmblemsCfg, Profile, SetupAccount, SetupFolder, SetupView } from './types';
import { draws } from './harness';

export type SetupStep = 'accounts' | 'folders' | 'apps' | 'emblems' | 'ready';
export const SETUP_STEPS: SetupStep[] = ['accounts', 'folders', 'apps', 'emblems', 'ready'];

/** What's picked so far. Accounts by their folder, folders as config.toml writes them. */
export interface SetupPicks {
  accounts: string[];
  folders: string[];
  terminal: string;
  editor: string;
  /** Put Codealong in the accounts kept (the plugin, or the skill) and the command on PATH. */
  agents: boolean;
  atLogin: boolean;
  /** Session emblems, as Settings › Appearance sets them. */
  emblems: EmblemsCfg;
}

/** An account starts ticked when config.toml lists it, or it's in use or signed in: the ones a
 *  first run lists. */
export function accountPicked(a: SetupAccount): boolean {
  return a.listed || a.state !== 'idle';
}

/** The folders start ticked when config.toml searches them and they're there, or your agents
 *  worked in them; with none of those, every one with repos in it. */
export function foldersPicked(folders: SetupFolder[]): string[] {
  const kept = folders.filter((f) => (f.scanned && f.exists) || f.worked > 0);
  return (kept.length > 0 ? kept : folders.filter((f) => f.exists && (f.repos ?? 0) > 0)).map((f) => f.path);
}

/** One of `profiles`: `id` when it's among them, else the first, else `id` as it is. */
function installedOr(id: string, profiles: Profile[]): string {
  return profiles.some((p) => p.id === id) || profiles.length === 0 ? id : profiles[0].id;
}

/** What the wizard starts with. */
export function firstPicks(view: SetupView, cfg: Config, terminals: Profile[], editors: Profile[]): SetupPicks {
  return {
    accounts: view.accounts.filter(accountPicked).map((a) => a.home),
    folders: foldersPicked(view.folders),
    terminal: installedOr(cfg.apps.terminal, terminals),
    editor: installedOr(cfg.apps.editor, editors),
    agents: true,
    atLogin: false,
    // As config.toml has them, which a first run's has off (config.rs `EmblemsCfg`): both kinds
    // spend, Jev's requests or an account's usage, so they're on only once you pick one.
    emblems: cfg.emblems ?? { kind: 'off', account: '', prompt: '' },
  };
}

/** The accounts you kept that can draw session emblems (setup.rs `Account::draws`), by the name
 *  config.toml gets for each: the ones the wizard's Drawn is offered for. */
export function emblemDrawers(view: SetupView, picked: string[]): string[] {
  return view.accounts.filter((a) => a.draws && picked.includes(a.home)).map((a) => a.name);
}

/** The account that draws emblems and bots' faces, as the engine picks it (config.rs
 *  `drawing_account_with`): the one `[emblems] account` names while it's on and its harness draws
 *  here, else the first that does. */
export function drawingAccount(cfg: Config): AccountCfg | undefined {
  const drawers = cfg.accounts.filter((a) => !a.disabled && draws(a.harness));
  return drawers.find((a) => a.name === cfg.emblems.account.trim()) ?? drawers[0];
}

/** The account that draws for `target` (an account, routing group, boundary, or empty for Auto),
 *  honoring boundary `emblems` overrides (boundary.rs `drawing_account_for_target_with`). */
export function drawingAccountFor(cfg: Config, target: string): AccountCfg | undefined {
  const on = target.trim();
  if (!on) return drawingAccount(cfg);
  const boundaries = cfg.boundaries ?? [];
  const group = (cfg.routing?.groups ?? []).find((g) => g.name.trim() === on);
  const namedBoundary = boundaries.find((b) => b.name.trim() === on);
  const members = group
    ? group.members.length === 0
      ? cfg.accounts.filter((a) => !a.disabled).map((a) => a.name)
      : group.members.map((m) => m.account.trim())
    : namedBoundary
      ? namedBoundary.accounts.map((a) => a.trim())
      : [on];
  const touched = boundaries.filter((b) => members.some((m) => b.accounts.some((a) => a.trim() === m)));
  if (touched.length === 0) return drawingAccount(cfg);
  if (touched.length > 1) return undefined;
  const b = touched[0];
  const ok = (a: AccountCfg) => !a.disabled && draws(a.harness) && b.accounts.some((x) => x.trim() === a.name);
  const pref = b.emblems?.trim();
  if (pref && pref !== 'none' && pref !== 'emoji') return cfg.accounts.find((a) => a.name === pref && ok(a));
  const global = drawingAccount(cfg);
  if (global && ok(global)) return global;
  for (const name of b.accounts) {
    const found = cfg.accounts.find((a) => a.name === name.trim() && ok(a));
    if (found) return found;
  }
  return undefined;
}

/** The emblems config.toml gets. Drawn ones go to an account that can draw: the one picked while
 *  it's among `drawers`, else the first of them, which the engine's own pick of the first whose
 *  harness draws (config.rs `drawing_account`) wouldn't be when that one is signed out. */
export function emblemsAfter(emblems: EmblemsCfg, drawers: string[]): EmblemsCfg {
  if (emblems.kind !== 'drawn' || drawers.length === 0 || drawers.includes(emblems.account)) return emblems;
  return { ...emblems, account: drawers[0] };
}

/** The accounts config.toml gets: the ones it lists that you kept, as it has them, then the
 *  others you picked, in the wizard's order. */
export function accountsAfter(view: SetupView, listed: AccountCfg[], picked: string[]): AccountCfg[] {
  const kept = listed.filter((a) => picked.includes(a.home));
  const added = view.accounts
    .filter((a) => !a.listed && picked.includes(a.home))
    .map((a): AccountCfg => ({ name: a.name, harness: a.harness, home: a.home, command: a.command, start: null, acp: null, monthly: null, per_token: false, disabled: false, usage_cap: null }));
  return [...kept, ...added];
}

/** config.toml's settings with what was picked: the accounts (`accountsAfter`), the folders in
 *  the wizard's order, the apps and the emblems (`emblemsAfter`, drawn by one of `drawers`). One
 *  save writes them all: saving the settings writes the accounts too (config.rs `with_config`), so
 *  a save of the accounts alone would be undone. */
export function configAfter(cfg: Config, picks: SetupPicks, accounts: AccountCfg[], drawers: string[]): Config {
  return { ...cfg, accounts, scan: picks.folders, apps: { ...cfg.apps, terminal: picks.terminal, editor: picks.editor }, emblems: emblemsAfter(picks.emblems, drawers) };
}

/** What a folder's row says of it. */
export function folderNote(f: SetupFolder): string {
  if (!f.exists) return 'Not there yet';
  if (f.repos === null) return 'Not looked in yet';
  if (f.repos === 0) return 'No repos in it yet';
  const repos = f.repos === 1 ? '1 repo' : `${f.repos} repos`;
  if (f.worked === 0) return repos;
  const which = f.worked < f.repos ? String(f.worked) : f.repos === 1 ? 'it' : f.repos === 2 ? 'both' : 'all of them';
  return `${repos}; your agents worked in ${which} lately`;
}

/** Adds `chosen` folders to the wizard's list and ticks them: folders already offered by the
 *  engine (`offered`) or added earlier (`added`) are ticked without duplicating their row, and
 *  trailing slashes and blank entries are dropped. */
export function addFolders(offered: SetupFolder[], added: string[], picked: string[], chosen: string[]): { added: string[]; folders: string[] } {
  const nextAdded = [...added];
  const nextPicked = [...picked];
  for (const raw of chosen) {
    const trimmed = raw.trim();
    const f = trimmed.length > 1 && !trimmed.endsWith(':\\') ? trimmed.replace(/[/\\]+$/, '') : trimmed;
    if (!f) continue;
    if (!offered.some((x) => x.path === f) && !nextAdded.includes(f)) nextAdded.push(f);
    if (!nextPicked.includes(f)) nextPicked.push(f);
  }
  return { added: nextAdded, folders: nextPicked };
}
