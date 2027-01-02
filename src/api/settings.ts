// Accounts, setup, config, updates, zoom, decision models, analytics, theme, and browser helpers.

import type { ServerCommands } from '../wire/commands';
import type { AccountCfg, AccountDefaultChange, AccountDefaultSaved, AccountInfo, AccountPlan, AgentsStatus, Analytics, ArchiveOverview, ArchiveRunSummary, AtLogin, ChromeProfile, ChromeSetupKind, Config, ConfigView, CpuUse, DeviceReport, ExperimentReport, FolderLook, FoundAccount, JevReport, PrivacyLevel, Pulse, PulseCard, ResetUsed, SessionSpent, SetupView, StartPlace, Theme, TokenReport, Training, UpdateView } from '../types';
import type { ZoomStep } from '../zoom';
import { appCall, serverCall, inTauri, onServerEvent, onWindowEvent } from './core';

/** Keep a small copy of a project image chosen in Settings. */
export async function saveProjectPicture(file: File): Promise<string> {
  if (file.size > 20 * 1024 * 1024) throw new Error('Choose a project image of 20 MB or less.');
  return appCall('save_project_picture', new Uint8Array(await file.arrayBuffer()));
}

export async function openConfig(): Promise<void> {
  if (!inTauri) return;
  await appCall('open_config');
}

/** Opens an account's native harness settings file (or config folder) in your editor. */
export async function openAccountSettings(account: string): Promise<void> {
  if (!inTauri) return;
  await appCall('open_account_settings', { account });
}

export async function refreshUsage(): Promise<void> {
  if (!inTauri) return;
  await serverCall('refresh_usage');
}

export async function getAccounts(): Promise<AccountInfo[]> {
  if (inTauri) return serverCall('get_accounts');
  const res = await fetch('./accounts.json');
  return res.ok ? ((await res.json()) as AccountInfo[]) : [];
}

/** Keeps where a start from the quick panel opened as `start` for its accounts in config.toml,
 *  which `codealong start` goes by too (start.rs `keep_place`). */
export async function keepStartPlace(accounts: string[], place: StartPlace): Promise<void> {
  if (!inTauri) return;
  await serverCall('keep_start_place', { accounts, place });
}

/** Sets `[sessions] show_started`: whether a session the quick panel starts in the background or
 *  in Codealong is shown in the main window as it starts. */
export async function keepShowStarted(on: boolean): Promise<void> {
  if (!inTauri) return;
  await serverCall('keep_show_started', { on });
}

/** What keeping conversations `days` after they were last active would delete now, by account
 *  (retention.rs), `own` going over it for the accounts it names. Deletes nothing. */
export async function retentionPlan(days: number, own: Record<string, number>): Promise<AccountPlan[]> {
  if (!inTauri) return [];
  return (await serverCall('keep_conversations', { days, daysFor: own, ask: { is: 'plan' } })).plan;
}

/** The accounts whose days in config.toml delete nothing, as you've never been shown what they
 *  would (retention.rs `unagreed`). */
export async function daysNotAgreed(days: number, own: Record<string, number>): Promise<string[]> {
  if (!inTauri) return [];
  return (await serverCall('keep_conversations', { days, daysFor: own, ask: { is: 'check' } })).toShow;
}

/** Keeps conversations that long from now on. `shown` is the days of each account whose plan you
 *  clicked on; answers the accounts that have still to be shown, when nothing was saved. */
export async function keepConversations(days: number, own: Record<string, number>, shown: Record<string, number> = {}): Promise<string[]> {
  if (!inTauri) throw new Error('Changing how long conversations are kept needs the app.');
  return (await serverCall('keep_conversations', { days, daysFor: own, ask: { is: 'save', shown } })).toShow;
}

export async function saveAccounts(accounts: AccountCfg[]): Promise<void> {
  if (!inTauri) throw new Error('Saving accounts needs the app.');
  await serverCall('save_accounts', { accounts });
}

/** Sets or clears `[harnesses.<harness>] effort` in config.toml without rewriting `[[accounts]]`. */
export async function setHarnessEffort(harness: string, effort: string | null): Promise<void> {
  if (!inTauri) throw new Error('Saving default effort needs the app.');
  await serverCall('set_harness_effort', { harness, effort });
}

/** Saves one account default (mode, model, effort, or start place) into the harness's native
 *  config or Codealong's config.toml, returning the refreshed defaults and where it was saved. */
export async function setAccountDefault(account: string, change: AccountDefaultChange): Promise<AccountDefaultSaved> {
  if (!inTauri) throw new Error('Saving account defaults needs the app.');
  return serverCall('set_account_default', { account, change });
}

/** Puts the accounts in config.toml in this order, the usage bar's: those not named keep their
 *  places (config.rs `with_account_order`). */
export async function orderAccounts(accounts: string[]): Promise<void> {
  if (!inTauri) return;
  await serverCall('order_accounts', { accounts });
}

/** Accounts on this Mac that config.toml doesn't list. */
export async function foundAccounts(): Promise<FoundAccount[]> {
  if (inTauri) return serverCall('found_accounts');
  const res = await fetch('./found.json');
  return res.ok ? ((await res.json()) as FoundAccount[]) : [];
}

/** What the setup wizard offers: the accounts on this Mac and the folders to search for repos. */
export async function setupView(): Promise<SetupView> {
  if (inTauri) return serverCall('setup_view');
  const res = await fetch('./setup.json');
  if (!res.ok) throw new Error('No setup.json next to the page.');
  return (await res.json()) as SetupView;
}

/** Whether the main window shows the setup wizard by itself: a first run's, until it's finished
 *  or skipped. */
export async function setupNeeded(): Promise<boolean> {
  if (!inTauri) return false;
  return serverCall('setup_needed');
}

/** The setup wizard was finished or skipped: it shows again only from the app menu. */
export async function finishSetup(): Promise<void> {
  if (!inTauri) return;
  await serverCall('finish_setup');
}

/** Opens a native folder picker attached to this window, starting in your home folder, and
 *  returns the folders picked as config.toml writes them (`~` for home); empty when cancelled. */
export async function pickFolders(): Promise<string[]> {
  if (!inTauri) return [];
  return (await appCall('pick_folders')) ?? [];
}

/** Calls `cb` when the app menu's Set up Codealong… asks the main window for the wizard. */
export function onSetupMenu(cb: () => void): () => void {
  return onWindowEvent('setup', () => cb());
}

/** The settings as parsed and config.toml as written. */
export async function getConfig(): Promise<ConfigView> {
  if (inTauri) return serverCall('get_config');
  const res = await fetch('./config.json');
  if (!res.ok) throw new Error('No config.json next to the page.');
  return (await res.json()) as ConfigView;
}

/** Saves every setting, in place in config.toml. */
export async function saveConfig(config: Config): Promise<void> {
  if (!inTauri) throw new Error('Saving settings needs the app.');
  // `Config` and its sub-structs are generated directly from Rust in src/wire/types.ts;
  // Rust's `#[serde(default)]` fills in optional fields omitted by older UI snapshots.
  await serverCall('save_config', { config: config as unknown as ServerCommands['save_config']['args']['config'] });
}

/** Takes what a repo's team suggests in its `.codealong/config.toml` on `branch`: written into
 *  your settings for that repo in config.toml. */
export async function takeTeamSettings(repo: string, branch: string): Promise<void> {
  if (!inTauri) throw new Error('Taking team settings needs the app.');
  await serverCall('take_team_settings', { repo, branch });
}

/** Opens a repo's `.codealong/config.toml` from its main checkout in the editor. */
export async function openTeamFile(repo: string): Promise<void> {
  if (!inTauri) throw new Error('Opening a file needs the app.');
  await appCall('open_team_file', { repo });
}

/** What a folder typed in the quick panel's worktree menu is: there or not, on the board or not,
 *  and the folders whose names start with what's typed. */
export async function lookFolder(typed: string): Promise<FolderLook | null> {
  if (!inTauri) return null;
  return serverCall('look_folder', { typed });
}

/** Makes the folder typed when it isn't there, puts it in `project` in config.toml (a project of
 *  its own with none) and answers its worktree's id once the board has it. */
export async function addFolder(typed: string, project: string | null): Promise<string> {
  if (!inTauri) throw new Error('Adding a folder needs the app.');
  return serverCall('add_folder', { typed, project });
}

/** Plays a sound `[sounds]` can name, at a volume in percent: Settings › Sounds' play button. */
export async function playSound(name: string, volume: number): Promise<void> {
  if (!inTauri) return;
  await appCall('play_sound', { name, volume });
}

/** Saves config.toml as typed, once it parses. */
export async function saveConfigText(text: string): Promise<void> {
  if (!inTauri) throw new Error('Saving settings needs the app.');
  await serverCall('save_config_text', { text });
}

/** Where automatic updates stand; `null` outside the app. */
export async function updateStatus(): Promise<UpdateView | null> {
  if (!inTauri) return null;
  return appCall('update_status');
}

/** Looks for a newer release now; `onUpdateStatus` hears how it goes. */
export async function checkForUpdates(): Promise<void> {
  if (inTauri) await appCall('check_for_updates');
}

/** Quits and opens the version an update put in place. */
export async function restartToUpdate(): Promise<void> {
  if (inTauri) await appCall('restart_to_update');
}

/** In Codealong Dev, quits and opens the build Hold new builds kept aside (held.rs). */
export async function switchBuild(): Promise<void> {
  if (inTauri) await appCall('switch_build');
}

/** Whether the app opens when you log in, as the system has it; `null` outside the app. */
export async function openAtLogin(): Promise<AtLogin | null> {
  if (!inTauri) return null;
  return appCall('open_at_login');
}

/** Has the app open when you log in, or not; how it stands after. */
export async function setOpenAtLogin(on: boolean): Promise<AtLogin> {
  if (!inTauri) throw new Error('Opening at login needs the app.');
  return appCall('set_open_at_login', { on });
}

/** Whether a terminal's app is kept awake behind other windows, as the system has it (os/naps.rs);
 *  `null` for one macOS doesn't nap (tmux, or off macOS), or outside the app. */
export async function terminalAwake(terminal: string): Promise<boolean | null> {
  if (!inTauri) return null;
  return appCall('terminal_awake', { terminal });
}

/** Keeps a terminal's app awake behind other windows, or lets macOS nap it again, from the next
 *  time it opens; how it stands after. */
export async function setTerminalAwake(terminal: string, awake: boolean): Promise<boolean | null> {
  if (!inTauri) throw new Error('Keeping a terminal awake needs the app.');
  return appCall('set_terminal_awake', { terminal, awake });
}

/** Calls `cb` whenever where updates stand changes, and `listening` once it hears them, so a
 *  read made then misses no change after it. */
export function onUpdateStatus(cb: (view: UpdateView) => void, listening?: () => void): () => void {
  return onServerEvent('update-status', cb, listening);
}

/** Calls `cb` when the app menu's Check for updates… asks this window to show how it goes. */
export function onCheckUpdates(cb: () => void): () => void {
  return onWindowEvent('check-updates', () => cb());
}

/** Zooms every board window a step, saved to config.toml (src-tauri/src/zoom.rs); answers the
 *  zoom, in percent. */
export async function zoomWindows(step: ZoomStep): Promise<number> {
  if (!inTauri) throw new Error('Zooming needs the app.');
  return serverCall('zoom', { step });
}

/** Calls `cb` when View's Zoom in, Zoom out or Actual size asks this window to zoom. */
export function onZoomMenu(cb: (step: ZoomStep) => void): () => void {
  return onWindowEvent('zoom', cb);
}

/** View › Reload (⌘R), sent to the front board window or the waiting window (lib.rs
 *  `add_reload_menu`). */
export function onReloadMenu(cb: () => void): () => void {
  return onWindowEvent('reload', () => cb());
}

/** Calls `cb` when the app menu's Settings… asks this window to open Settings. */
export function onSettings(cb: () => void): () => void {
  return onWindowEvent('settings', () => cb());
}

/** Opens a terminal window that signs the account in. */
export async function signIn(name: string): Promise<void> {
  if (!inTauri) return;
  await serverCall('sign_in', { name });
}

/** Turns training off for an account at its provider, answering where it stands after. */
export async function stopTraining(name: string): Promise<Training> {
  if (!inTauri) throw new Error('Turning training off needs the app.');
  return serverCall('stop_training', { name });
}

/** Fixes all fixable privacy settings for an account up to its effective privacy level,
 *  answering where it stands after. */
export async function fixPrivacy(name: string): Promise<Training> {
  if (!inTauri) throw new Error('Fixing privacy settings needs the app.');
  return serverCall('fix_privacy', { name });
}

/** Sets `[privacy] level` in config.toml without rewriting unrelated sections. */
export async function setPrivacyLevel(level: PrivacyLevel): Promise<void> {
  if (!inTauri) throw new Error('Saving privacy settings needs the app.');
  await serverCall('set_privacy_level', { level });
}

/** Brings an account's command line up to date, answering how that went. It can take minutes. */
export async function updateCli(name: string): Promise<string> {
  if (!inTauri) throw new Error('Updating a command line needs the app.');
  return serverCall('update_cli', { name });
}

/** Runs a one-click Chrome setup action for an account from Settings › Accounts. */
export async function setupChrome(name: string, kind: ChromeSetupKind): Promise<string> {
  if (!inTauri) throw new Error('Setting up Chrome needs the app.');
  return serverCall('setup_chrome', { name, kind });
}

/** Uses one of an account's limit resets, `credit` when it names one, answering how it went (not
 *  `useReset`: a name starting with `use` reads as a hook). */
export async function spendReset(name: string, credit?: string): Promise<ResetUsed> {
  if (!inTauri) throw new Error('Using a reset needs the app.');
  return serverCall('use_reset', { name, credit: credit ?? null });
}

/** Lets an account's limit reset expire unused, or with `on` false has Codealong use it before then
 *  after all. */
export async function letResetExpire(name: string, credit: string, on: boolean): Promise<void> {
  if (!inTauri) throw new Error('Letting a reset expire needs the app.');
  await serverCall('let_reset_expire', { name, credit, on });
}

/** The `codealong` command link and the agent skill per account, for Settings › Agents. */
export async function agentsStatus(): Promise<AgentsStatus> {
  if (!inTauri) throw new Error('Reading the agent tools needs the app.');
  return serverCall('agents_status');
}

/** Gives the new account `to` what you made yourself in `from`'s folder (calls.rs
 *  `copy_account_settings`), replacing nothing there. */
export async function copyAccountSettings(from: string, to: string): Promise<void> {
  if (!inTauri) throw new Error('Copying settings needs the app.');
  await serverCall('copy_account_settings', { from, to });
}

/** Links the command and installs the skill for the named accounts; returns the new state. */
export async function installAgents(command: boolean, accounts: string[]): Promise<AgentsStatus> {
  if (!inTauri) throw new Error('Installing the agent tools needs the app.');
  return serverCall('install_agents', { command, accounts });
}

/** Which decision-model providers have an API key in the keychain, by provider. */
export async function decisionKeys(): Promise<Record<string, boolean>> {
  if (!inTauri) return {};
  return (await serverCall('decision_keys')) ?? {};
}

/** Saves a provider's API key in the keychain; an empty one removes it. */
export async function setDecisionKey(provider: string, key: string): Promise<void> {
  if (!inTauri) return;
  await serverCall('set_decision_key', { provider, key });
}

/** One small call to a provider's model: which model answered and how fast. */
export async function testDecider(provider: string, model: string): Promise<string> {
  if (!inTauri) throw new Error('Testing needs the app.');
  return serverCall('test_decider', { provider, model });
}

/** What Codealong's requests to decision models used each of the last `days` days, by feature
 *  and by model. */
export async function jevUsage(days: number): Promise<JevReport> {
  if (!inTauri) throw new Error('The decision models’ usage needs the app.');
  return serverCall('jev_usage', { days });
}

/** Per-target and per-project transcript archive status. */
export async function archiveStatus(): Promise<ArchiveOverview> {
  if (!inTauri) return { targets: [], projects: [] };
  return serverCall('archive_status');
}

/** Verifies credentials and write access for a named transcript archive target. */
export async function archiveTest(target: string): Promise<string> {
  if (!inTauri) throw new Error('Testing archive targets needs the app.');
  return serverCall('archive_test', { target });
}

/** Runs an on-demand transcript archive pass (live or dry-run). */
export async function archiveRun(opts?: { project?: string; session?: string; dryRun?: boolean; backfill?: boolean; force?: boolean }): Promise<ArchiveRunSummary> {
  if (!inTauri) throw new Error('Running transcript archive needs the app.');
  return serverCall('archive_run', {
    project: opts?.project ?? null,
    session: opts?.session ?? null,
    dryRun: opts?.dryRun ?? null,
    backfill: opts?.backfill ?? null,
    force: opts?.force ?? null,
  });
}

/** Stores S3 credentials for a named archive target in the OS secret store. */
export async function archiveSetS3Credentials(target: string, accessKeyId: string, secretAccessKey: string, sessionToken?: string): Promise<void> {
  if (!inTauri) return;
  await serverCall('archive_set_s3_credentials', { target, accessKeyId, secretAccessKey, sessionToken: sessionToken ?? null });
}

/** Removes stored S3 credentials for a named archive target from the OS secret store. */
export async function archiveDeleteS3Credentials(target: string): Promise<void> {
  if (!inTauri) return;
  await serverCall('archive_delete_s3_credentials', { target });
}

/** Saves the theme to config.toml. Every window follows. */
export async function setTheme(theme: Theme): Promise<void> {
  if (!inTauri) return;
  await serverCall('set_theme', { theme });
}

/** Chrome and Aside Browser profiles, in picker order with `[apps] browser`'s first. */
export async function chromeProfiles(): Promise<ChromeProfile[]> {
  if (!inTauri) return [];
  return appCall('chrome_profiles');
}

/** Opens a web link in a Chrome or Aside Browser profile, by its folder. */
export async function openInChrome(url: string, profile: ChromeProfile): Promise<void> {
  if (!inTauri) return;
  await appCall('open_in_chrome', { url, dir: profile.dir, browser: profile.browser ?? 'chrome' });
}

/** Opens a web link in the browser: with `account`, one a session on that account asks you to
 *  open (`Pending.link`), in the browser profile signed in to it. */
export async function openUrl(url: string, account?: string): Promise<void> {
  if (!inTauri) {
    window.open(url, '_blank', 'noopener');
    return;
  }
  await appCall('open_url', account ? { url, account } : { url });
}

/** View › Analytics… (⇧⌘U), sent to the front board window (lib.rs `add_usage_menu`). */
export function onUsageMenu(cb: () => void): () => void {
  return onWindowEvent('usage', () => cb());
}

/** Your part in the work over the last `days` days, for one account or all (analytics.rs). */
export async function analyticsReport(days: number, account: string | null): Promise<Analytics> {
  if (!inTauri) throw new Error('The ledger needs the app.');
  return serverCall('analytics_report', { days, account });
}

/** Summaries from one linked computer, with no prompt text. */
export async function deviceReport(device: string, days: number, account: string | null, analytics: boolean): Promise<DeviceReport> {
  if (!inTauri) throw new Error('Linked computers need the app.');
  return serverCall('device_report', { device, days, account, analytics });
}

/** Experiment runs and leaderboard (experiments/report.rs). */
export async function experimentReport(experiment: string | null = null): Promise<ExperimentReport> {
  if (!inTauri) throw new Error('Experiments need the app.');
  return serverCall('experiment_report', { experiment });
}

/** What sessions used and cost in the last `days` days, for one account or all (ledger.rs). */
export async function tokenReport(days: number, account: string | null): Promise<TokenReport> {
  if (!inTauri) throw new Error('The token ledger needs the app.');
  return serverCall('token_report', { days, account });
}

/** The last couple of minutes' model calls on every account, for the heartbeat (pulse.rs).
 *  Asking keeps the ledger reading calls as they're written, for a while. */
export async function pulse(): Promise<Pulse> {
  if (!inTauri) throw new Error('The heartbeat needs the app.');
  return serverCall('pulse');
}

/** What the heartbeat's card says of the last hour and day (pulse.rs). */
export async function pulseCard(): Promise<PulseCard> {
  if (!inTauri) throw new Error('The heartbeat needs the app.');
  return serverCall('pulse_card');
}

/** What uses this machine's CPU over the last minute, session by session (cpu.rs): null until the
 *  server has looked twice. */
export async function cpuUse(): Promise<CpuUse | null> {
  if (!inTauri) throw new Error('The CPU reading needs the app.');
  return serverCall('cpu_use');
}

/** `pulse` of the linked machine `device` is the short id of, asked of it. */
export async function devicePulse(device: string): Promise<Pulse> {
  if (!inTauri) throw new Error('The heartbeat needs the app.');
  return serverCall('device_pulse', { device });
}

/** `pulseCard` of the same. */
export async function devicePulseCard(device: string): Promise<PulseCard> {
  if (!inTauri) throw new Error('The heartbeat needs the app.');
  return serverCall('device_pulse_card', { device });
}

/** What one session used and cost, by model. */
export async function sessionTokens(key: string): Promise<SessionSpent> {
  if (!inTauri) throw new Error('The token ledger needs the app.');
  return serverCall('session_tokens', { key });
}
