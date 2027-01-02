// Settings › Accounts: the Claude Code, Codex, OpenCode, Antigravity and Cursor accounts Codealong
// reads, each with the MCP servers its agents have (mcp.rs), whether its provider may train on what
// it sends (training.ts), the Chrome profile the pages its sessions make open in (`chrome_profile`),
// and a switch that turns it off (config.toml's `disabled`), and under Found on this Mac the ones it could (detect.rs). Saving rewrites the
// [[accounts]] tables in config.toml and leaves the rest of the file as you wrote it. Adding an
// account can give it what you set up in another of its harness's (its settings, instructions and
// skills: harness.rs `copy_settings`), and put Codealong in it too (install.rs: the plugin in Claude
// Code, the skill elsewhere), as Settings › Agents does; that page is where each account's plugin or
// skill shows. With Devices on, each card says how the account stands on your other Macs, and the
// ones only they have are listed to add here (AccountDevices.tsx).

import { useEffect, useState } from 'react';
import { defaultsOf } from '../accountDefaults';
import { installCliTask } from '../agentTasks';
import { agentsStatus, askAgent, chromeProfiles, copyAccountSettings, fixPrivacy, foundAccounts, getAccounts, installAgents, openAccountSettings, openUrl, saveAccounts, setAccountDefault, setHarnessEffort, setupChrome, signIn } from '../api';
import { accountMacs } from '../deviceAccounts';
import { agoPhrase } from '../format';
import { ACCOUNT_HARNESSES, EFFORT_HARNESSES, HARNESS_EFFORTS, HARNESS_WORD } from '../harness';
import { effortDefaultLabel, effortLabel } from '../start';
import { afterFix, canFix, fixButtonLabel, fixUrl, flagged, trainingOf, trainingTag } from '../training';
import type { AccountCfg, AccountDefaults, AccountInfo, ChromeProfile, ChromeSetupKind, ChromeStatus, Config, FoundAccount, Harness, Mcp, StartPlace, Training, Usage } from '../types';
import { useDevices } from '../useDevices';
import { AccountDefaultsRows, AccountModeField, AccountModelField } from './AccountDefaults';
import { AccountOnMacs, OnOtherMacs } from './AccountDevices';
import { AccountPrivacyRow, PrivacyLevelCard } from './AccountPrivacy';
import { browserWord, ChromeProfileSelect, findChromeProfile, parseBrowserWanted } from './PreviewBits';
import { Button, CheckBox, Chip, cx, Icon, Rich, Seg } from './primitives';
import { asOfPhrase, UsageMeter } from './StatusBar';

interface Draft {
  /** The account being edited, or null when adding one. */
  original: string | null;
  harness: Harness;
  name: string;
  home: string;
  command: string;
  /** Where its sessions start unless you pick another; null goes where the last one did. */
  start: StartPlace | null;
  /** What its plan costs a month, in dollars, as typed; empty for none. */
  monthly: string;
  /** It pays for each token at API prices. */
  perToken: boolean;
  /** The usage percentage (1-100) at which Auto and routing groups pass over this account; empty for 90%. */
  usageCap: string;
  /** The Chrome profile the pages its sessions make open in; empty for the default browser. */
  chromeProfile: string;
  /** Per-account default effort override; null inherits the harness default, else the account's own. */
  effort: string | null;
  /** Native default permission mode id when editing an existing account; null if unsupported/unset. */
  mode: string | null;
  /** Native default permission mode captured when Edit opened, so untouched fields never overwrite external edits. */
  initialMode: string | null;
  /** Native default model id when editing an existing account; null for harness default. */
  model: string | null;
  /** Native default model captured when Edit opened, so untouched fields never overwrite external edits. */
  initialModel: string | null;
  /** A new account: the account whose settings, instructions and skills it starts with; null
   *  for an empty folder. */
  copyFrom: string | null;
  /** Whether you typed in these fields; untouched ones follow the name. */
  touched: { home: boolean; command: boolean };
}

/** MCP servers shown before the rest fold into a `+N` that shows them. */
const MCP_SHOWN = 3;

/** A server's tooltip: where it comes from, and how many tools it has where that's known. */
function serverTitle(s: Mcp['servers'][number]): string {
  const tools = s.tools?.length ? ` · ${s.tools.length} ${s.tools.length === 1 ? 'tool' : 'tools'}` : '';
  return `${s.from}${tools}`;
}

/** An account's MCP servers: the first few, then a `+N` that shows the rest. */
function McpServers({ mcp }: { mcp: Mcp }) {
  const [all, setAll] = useState(false);
  const { servers } = mcp;
  // A whole server or none: `+1` takes the room of the one it would hide.
  const folds = servers.length > MCP_SHOWN + 1;
  const shown = all || !folds ? servers : servers.slice(0, MCP_SHOWN);
  const why = mcp.stale ?? mcp.note;
  return (
    <dd className="ca-acct-mcp" title={mcp.stale ? `Last read before: ${mcp.stale}` : undefined}>
      {servers.length === 0 && <span className="ca-acct-mcp-none">None</span>}
      {shown.map((s) => (
        <Chip key={`${s.from}:${s.name}`} title={serverTitle(s)}>
          {s.name}
        </Chip>
      ))}
      {folds && !all && (
        <Chip className="ca-chip--more" act={() => setAll(true)} title={`Show the other ${servers.length - MCP_SHOWN}`} label={`Show ${servers.length - MCP_SHOWN} more MCP servers`}>
          +{servers.length - MCP_SHOWN}
        </Chip>
      )}
      {folds && all && (
        <Chip className="ca-chip--more" act={() => setAll(false)} title="Show fewer" label="Show fewer MCP servers">
          Fewer
        </Chip>
      )}
      {why && <span className="ca-acct-mcp-note">{why.replace(/`/g, '')}</span>}
    </dd>
  );
}

/** What turning an account off does. */
const OFF_TITLE = 'Codealong starts nothing on it (no new session, review, helper or move) and leaves it out of the usage bar. Its sessions still show.';

/** Where a harness keeps a second account's files, and the command that runs it there. */
function defaultsFor(harness: Harness, name: string): { home: string; command: string } {
  const plain = name === harness;
  switch (harness) {
    case 'claude':
      return { home: `~/.${name}`, command: plain ? 'claude' : `CLAUDE_CONFIG_DIR=~/.${name} claude` };
    case 'codex':
      return { home: `~/.${name}`, command: plain ? 'codex' : `CODEX_HOME=~/.${name} codex` };
    case 'opencode':
      // OpenCode's data folder is `<XDG_DATA_HOME>/opencode`.
      return plain ? { home: '~/.local/share/opencode', command: 'opencode' } : { home: `~/.${name}/opencode`, command: `XDG_DATA_HOME=~/.${name} opencode` };
    case 'antigravity':
      // Antigravity keeps every app data folder under ~/.gemini; its command line is `agy`
      // whatever the account is called, so the account takes no command of its own.
      return { home: `~/.gemini/${name}`, command: '' };
    case 'cursor':
      // The Cursor app's chats go with ~/.cursor; another folder is its command line's alone.
      return plain ? { home: '~/.cursor', command: 'cursor-agent' } : { home: `~/.${name}`, command: `CURSOR_CONFIG_DIR=~/.${name} cursor-agent` };
    case 'aside': {
      // Aside keeps each account under ~/.aside/u/<id> (0 for the first, 1 for the second…).
      const m = /^aside(\d+)$/.exec(name);
      const id = plain ? 0 : m ? Math.max(0, Number(m[1]) - 1) : name;
      return { home: `~/.aside/u/${id}`, command: 'aside' };
    }
  }
}

/** Where an account can start a session from Codealong, as start.rs's `places_of` has it: Codealong
 *  (ACP) is first by default for Claude Code, Codex, OpenCode and Antigravity; the Claude and Codex
 *  apps each run only the account in the default folder, and Cursor starts in the terminal once its
 *  command line is installed (the engine says when not). Every account that starts in the terminal
 *  can start in the background: Claude Code's own service, or tmux with no window (a terminal
 *  behind your windows without it). */
export function startPlaces(harness: Harness, home: string): StartPlace[] {
  const main = (dir: string) => new RegExp(`^(~|/Users/[^/]+|/home/[^/]+|[A-Za-z]:[/\\\\]Users[/\\\\][^/\\\\]+)[/\\\\]\\.${dir}[/\\\\]?$`).test(home.trim());
  switch (harness) {
    case 'claude':
      return main('claude') ? ['codealong', 'terminal', 'background', 'claude-app'] : ['codealong', 'terminal', 'background'];
    case 'codex':
      return main('codex') ? ['codealong', 'codex-app', 'terminal', 'background'] : ['codealong', 'terminal', 'background'];
    case 'opencode':
    case 'antigravity':
      return ['codealong', 'terminal', 'background'];
    case 'cursor':
      return ['terminal', 'background'];
    case 'aside':
      return [];
  }
}

export function accountStartPlaces(a: Pick<AccountInfo, 'harness' | 'home' | 'startPlaces'>): StartPlace[] {
  return a.startPlaces ? [...a.startPlaces] : startPlaces(a.harness, a.home);
}

export function startPlaceOf(harness: Harness, home: string, start: string | null | undefined, allowed?: readonly StartPlace[]): StartPlace | null {
  if (!start) return null;
  const places = allowed ?? startPlaces(harness, home);
  return places.includes(start as StartPlace) ? (start as StartPlace) : null;
}

export function placeName(place: StartPlace, terminal: string): string {
  return place === 'terminal' ? terminal : place === 'background' ? 'Background' : place === 'claude-app' ? 'Claude app' : place === 'codex-app' ? 'Codex app' : 'Codealong';
}

/** What the config folder holds for a harness, and how it's told about a second one. */
function folderHelp(harness: Harness): React.ReactNode {
  switch (harness) {
    case 'claude':
      return (
        <>
          Where this account keeps its sign-in and sessions. Claude Code reads it from <code className="ca-ic">CLAUDE_CONFIG_DIR</code>.
        </>
      );
    case 'codex':
      return (
        <>
          Where this account keeps its sign-in and sessions. Codex reads it from <code className="ca-ic">CODEX_HOME</code>.
        </>
      );
    case 'opencode':
      return (
        <>
          OpenCode's data folder, with its sessions database. It's <code className="ca-ic">opencode</code> under <code className="ca-ic">XDG_DATA_HOME</code>.
        </>
      );
    case 'antigravity':
      return <>Antigravity's app data folder, with its conversations. The app's own is ~/.gemini/antigravity; its command line's, ~/.gemini/antigravity-cli beside it, is read with it.</>;
    case 'cursor':
      return (
        <>
          Where Cursor's command line keeps its chats. The Cursor app's chats are read with ~/.cursor. The command line reads another from <code className="ca-ic">CURSOR_CONFIG_DIR</code>.
        </>
      );
    case 'aside':
      return (
        <>
          One Aside account folder under ~/.aside/u/ (0, 1, …), with its state.db and sessions. Run <code className="ca-ic">aside settings save-sessions enable</code> to keep CLI-run sessions on disk after they finish.
        </>
      );
  }
}

/** The command that starts an account's sessions, as Codealong runs it: config.toml's, else
 *  its harness's command line, else (Claude Code, Codex, OpenCode) its name. */
export function commandOf(a: Pick<AccountCfg, 'name' | 'harness' | 'command'>): string {
  return a.command ?? (a.harness === 'antigravity' ? 'agy' : a.harness === 'cursor' ? 'cursor-agent' : a.harness === 'aside' ? 'aside' : a.name);
}

/** What an account's card says when its command line isn't on this machine. */
export function missingCliNote(a: Pick<AccountInfo, 'name' | 'harness' | 'missingCli'>): string | null {
  if (!a.missingCli) return null;
  return `${a.missingCli}, ${HARNESS_WORD[a.harness]}’s command line, isn’t on this machine, so Codealong starts none of ${a.name}’s sessions that need it. An agent on another account can install it.`;
}

/** Explanation shown on a signed-out account's card when its CLI is unavailable rather than simply
 *  unsigned-in (e.g. cursor-agent switched to agent-host). */
export function signedOutNote(a: Pick<AccountInfo, 'signedIn' | 'signInNote'>): string | null {
  return !a.signedIn && a.signInNote ? a.signInNote : null;
}

/** Whether a signed-out account's card should offer the terminal sign-in button: hidden when
 *  `signInNote` explains a CLI unavailability that running `login` cannot fix. */
export function canSignIn(a: Pick<AccountInfo, 'signedIn' | 'signInNote'>): boolean {
  return !a.signedIn && !a.signInNote;
}

/** What Codealong does with the command for a harness. */
function commandHelp(harness: Harness, terminal: string): string {
  switch (harness) {
    case 'claude':
      return `Starts this account in ${terminal}. Codealong adds --resume to reopen a session.`;
    case 'codex':
      return `Starts this account in ${terminal} and signs it in there. Codealong adds resume to reopen a thread.`;
    case 'opencode':
      return `Starts this account in ${terminal}. Codealong adds --session to reopen a session.`;
    case 'antigravity':
      return `Its command line, agy unless you give another, starts and resumes conversations in ${terminal}. The app's own conversations open in the app.`;
    case 'cursor':
      return `Its command line, cursor-agent unless you give another, starts and resumes chats in ${terminal}. The app's own chats open in the app.`;
    case 'aside':
      return 'Its command line, aside unless you give another, controls and replies to Aside sessions.';
  }
}

/** The accounts a new one of `harness` can take its settings from (`copiesSettings`, and a
 *  folder that's there), the first being what it takes unless you pick another. */
export function copySources(harness: Harness, accounts: AccountInfo[]): AccountInfo[] {
  return accounts.filter((a) => a.harness === harness && a.copiesSettings && a.folderExists);
}

/** The next free `claude2`, `claude3`… with its own folder. */
export function suggestAccount(harness: Harness, taken: AccountCfg[], wanted?: string): Omit<Draft, 'original' | 'touched' | 'copyFrom'> {
  const names = new Set(taken.map((a) => a.name));
  const homes = new Set(taken.map((a) => a.home.replace(/\/$/, '')));
  const free = (name: string) => !names.has(name) && !homes.has(defaultsFor(harness, name).home);
  let n = 1;
  const nameFor = (i: number) => (i === 1 ? harness : `${harness}${i}`);
  while (!free(nameFor(n))) n++;
  const name = wanted && free(wanted) ? wanted : nameFor(n);
  return { harness, name, start: null, monthly: '', perToken: false, usageCap: '', chromeProfile: '', effort: null, mode: null, initialMode: null, model: null, initialModel: null, ...defaultsFor(harness, name) };
}

/** Where an account's pages open, as its card says: the browser profile by the name its picker
 *  shows, or the setting as written, saying so where that browser has no such profile. */
export function chromeWords(wanted: string, profiles: ChromeProfile[]): string {
  const p = findChromeProfile(profiles, wanted);
  if (p) return `${browserWord(p.browser)}’s ${p.name} profile`;
  const { browser, query } = parseBrowserWanted(wanted);
  const kind = browser ?? 'chrome';
  const word = browserWord(kind);
  const hasAny = profiles.some((x) => (x.browser ?? 'chrome') === kind);
  return hasAny ? `${word}’s ${query} profile, which ${word} doesn’t have` : `${word}’s ${query} profile`;
}

/** A plan price as typed: dollars a month, or none for an empty or unreadable one. */
export function monthlyOf(typed: string): number | null {
  const n = Number(typed.trim().replace(/^\$/, '').replace(/,/g, ''));
  return typed.trim() !== '' && Number.isFinite(n) && n >= 0 ? n : null;
}

/** A usage cap as typed: 1–100%, or null for empty or unreadable. */
export function usageCapOf(typed: string): number | null {
  const n = Math.round(Number(typed.trim().replace(/%$/, '')));
  return typed.trim() !== '' && Number.isFinite(n) && n >= 1 && n <= 100 ? n : null;
}

/** Where a found account stands, in words: its sign-in, when it was last used, and the
 * wrapper or alias that runs it. */
export function foundNote(f: FoundAccount, now: number): string {
  const who = f.signedIn ? (f.signInNote ?? (f.email ? `Signed in as ${f.email}` : 'Signed in')) : null;
  const used = f.lastUsed !== null ? `used ${agoPhrase(f.lastUsed, now)}` : null;
  let where: string;
  if (f.state === 'active') where = [who ?? 'Not signed in', used].filter(Boolean).join(', ');
  else if (f.state === 'signedIn') where = `${who ?? 'Signed in'}, ${used ? `last ${used}` : 'no sessions yet'}`;
  else where = f.folderExists ? 'Not signed in' : 'Installed, not set up yet';
  const runs = f.via && f.command ? `starts with ${f.command} from ${f.via}` : null;
  return [where, runs].filter(Boolean).join(' · ');
}

/** Whether the Edit form should offer the Browser profile picker: accounts whose harness publishes
 *  pages or tracks Chrome browser readiness. */
export function offersBrowserProfile(a?: Pick<AccountInfo, 'makesPages' | 'chromeStatus'>): boolean {
  return Boolean(a?.makesPages || a?.chromeStatus);
}

/** Browser profiles offered for an account in Edit: harnesses that publish web pages (Claude
 *  Code) can open links in Chrome or Aside; Chrome-only browser harnesses (Codex, Antigravity)
 *  only reopen Chrome tabs, so Aside profiles are omitted to match what the opener supports. */
export function browserProfilesFor(a: Pick<AccountInfo, 'makesPages'> | undefined, profiles: ChromeProfile[]): ChromeProfile[] {
  return a?.makesPages ? profiles : profiles.filter((p) => (p.browser ?? 'chrome') === 'chrome');
}

function BrowserProfileField({
  account,
  profiles,
  value,
  onChange,
}: {
  account?: Pick<AccountInfo, 'makesPages' | 'chromeStatus'>;
  profiles: ChromeProfile[];
  value: string;
  onChange: (value: string) => void;
}) {
  if (!offersBrowserProfile(account)) return null;
  const choices = browserProfilesFor(account, profiles);
  if (choices.length === 0 && !value) return null;
  const label = account?.makesPages ? 'Browser profile' : 'Chrome profile';
  const help = account?.makesPages
    ? 'Pages and reopened browser tabs for this account open in this profile. For Claude Code, Claude in Chrome selects it automatically when the extension is signed in there. A right-click on a link offers every profile.'
    : 'Reopened Chrome tabs for this account open in this profile. A right-click on a link offers every profile.';
  return (
    <div className="ca-field">
      <span>{label}</span>
      <ChromeProfileSelect value={value} profiles={choices} none="None: the default browser" onChange={onChange} />
      <small>{help}</small>
    </div>
  );
}

/** Header badge tone for an account's Chrome status (`notConfigured` stays quiet in the Chrome row
 *  instead of adding an attention badge to every unconfigured account). */
export function chromeTagTone(status?: ChromeStatus | null): 'ok' | 'attn' | null {
  if (!status || status.state === 'notConfigured') return null;
  return status.state === 'ready' ? 'ok' : 'attn';
}

function ChromeStatusTag({ status }: { status?: ChromeStatus | null }) {
  const tone = chromeTagTone(status);
  if (!status || !tone) return null;
  return (
    <span className={cx('ca-tag', tone === 'ok' ? 'is-ok' : 'is-attn')} title={status.detail}>
      <Icon name="brand-chrome" size={12} />
      {status.label}
    </span>
  );
}

function ChromeStatusRow({ status }: { status?: ChromeStatus | null }) {
  if (!status) return null;
  return (
    <>
      <dt>Chrome</dt>
      <dd className="ca-acct-chrome">{status.detail}</dd>
    </>
  );
}

/** Drops Chrome setup feedback notes once the account is gone or reports `ready`. */
function pruneChromeNotes(prev: Record<string, string>, list: AccountInfo[]): Record<string, string> {
  const next: Record<string, string> = {};
  for (const [k, v] of Object.entries(prev)) {
    const acct = list.find((a) => a.name === k);
    if (acct && acct.chromeStatus?.state !== 'ready') next[k] = v;
  }
  return next;
}

function ChromeSetupNote({ note }: { note?: string }) {
  if (!note) return null;
  return (
    <p className="ca-acct-note" role="status">
      {note}
    </p>
  );
}

function ChromeSetupAction({ account, busy, onSetup }: { account: AccountInfo; busy: boolean; onSetup: (name: string, kind: ChromeSetupKind) => void }) {
  const status = account.chromeStatus;
  if (!status?.setup || !status.setupLabel) return null;
  const variant = status.state === 'ready' ? 'ghost' : undefined;
  return (
    <Button variant={variant} size="sm" icon="brand-chrome" disabled={busy} title={status.detail} onClick={() => onSetup(account.name, status.setup as ChromeSetupKind)}>
      {status.setupLabel}
    </Button>
  );
}

/** The default effort configured for `harness` in `[harnesses.<harness>]`, trimmed, or null. */
function harnessEffortOf(cfg: Config | null, harness: Harness): string | null {
  return cfg?.harnesses?.[harness]?.effort?.trim() || null;
}

/** `effort` when `harness` supports it, else null. */
function validEffortOf(harness: Harness, effort: string | null): string | null {
  return effort && HARNESS_EFFORTS[harness].some((e) => e.id === effort) ? effort : null;
}

/** What an account card's Default effort row says: the resolved level and where it comes from. */
export function accountEffortWords(a: Pick<AccountInfo, 'harness' | 'effort' | 'nativeEffort'>, harnessDefault: string | null | undefined): string | null {
  const levels = HARNESS_EFFORTS[a.harness];
  if (!levels.length) return null;
  const own = effortLabel(levels, a.effort);
  if (own) return `${own} (account override)`;
  const inherited = effortLabel(levels, harnessDefault);
  if (inherited) return `${inherited} (${HARNESS_WORD[a.harness]} default)`;
  const native = effortLabel(levels, a.nativeEffort);
  if (native) return `${native} (account’s own)`;
  return 'Account’s own';
}

/** Per-harness default effort card at the top of Settings › Accounts (`[harnesses.<h>] effort`).
 *  Updates only `[harnesses.<h>]` via `set_harness_effort` so unrelated `[[accounts]]` entries and
 *  comments in config.toml are never rewritten. */
function HarnessEffortCard({
  cfg,
  disabled,
  onChanged,
  onError,
}: {
  cfg: Config | null;
  disabled: boolean;
  onChanged: () => void;
  onError: (msg: string | null) => void;
}) {
  const [busy, setBusy] = useState(false);
  if (!cfg || EFFORT_HARNESSES.length === 0) return null;
  const pick = async (harness: Harness, effort: string | null) => {
    setBusy(true);
    onError(null);
    try {
      await setHarnessEffort(harness, effort);
      onChanged();
    } catch (e) {
      onError(String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="ca-ucard ca-acct ca-effort-card">
      <div className="ca-ucard-head">
        <span className="ca-ucard-name">Default effort</span>
      </div>
      <p className="ca-effort-intro">Used when starting a session from Codealong unless you pick another level or set an override on an account below.</p>
      <fieldset className="ca-effort-rows" disabled={disabled || busy}>
        {EFFORT_HARNESSES.map((h) => {
          const current = cfg.harnesses?.[h]?.effort?.trim() || null;
          const options = [{ id: null as string | null, label: 'Account’s own' }, ...HARNESS_EFFORTS[h].map((e) => ({ id: e.id as string | null, label: e.label }))];
          return (
            <div key={h} className="ca-effort-row">
              <span className="ca-effort-harness" id={`ca-effort-h-${h}`}>
                {HARNESS_WORD[h]}
              </span>
              <Seg labelledBy={`ca-effort-h-${h}`} options={options} value={current} onPick={(e) => void pick(h, e)} />
            </div>
          );
        })}
      </fieldset>
    </div>
  );
}

/** Per-account default effort override field inside the account Edit / Add form. */
function EffortOverrideField({
  harness,
  value,
  harnessDefault,
  nativeEffort,
  onChange,
}: {
  harness: Harness;
  value: string | null;
  harnessDefault: string | null;
  nativeEffort: string | null;
  onChange: (effort: string | null) => void;
}) {
  const levels = HARNESS_EFFORTS[harness];
  if (levels.length === 0) return null;
  const resolved = harnessDefault || nativeEffort;
  const options = [{ id: null as string | null, label: effortDefaultLabel(levels, resolved) }, ...levels.map((e) => ({ id: e.id as string | null, label: e.label }))];
  const inherited = effortLabel(levels, harnessDefault);
  const native = effortLabel(levels, nativeEffort);
  const note = inherited
    ? `Default inherits ${HARNESS_WORD[harness]}’s default (${inherited}). Pick a level to override it for this account alone.`
    : native
      ? `Default uses this account’s own config (${native}). Pick a level to override it for sessions started from Codealong.`
      : 'Default uses this account’s own config. Pick a level to override it for sessions started from Codealong.';
  return (
    <div className="ca-field">
      <span id="ca-acct-effort">Default effort</span>
      <Seg labelledBy="ca-acct-effort" options={options} value={value && levels.some((l) => l.id === value) ? value : null} onPick={onChange} />
      <small>{note}</small>
    </div>
  );
}

function DefaultEffortRow({ account, harnessDefault }: { account: AccountInfo; harnessDefault: string | null }) {
  const words = accountEffortWords(account, harnessDefault);
  if (!words) return null;
  return (
    <>
      <dt>Default effort</dt>
      <dd>{words}</dd>
    </>
  );
}

function OpenSettingsAction({ account, editor, onError }: { account: AccountInfo; editor: string; onError: (msg: string) => void }) {
  if (!account.settingsPath) return null;
  return (
    <Button
      variant="ghost"
      size="sm"
      icon="file"
      title={`Open ${account.settingsPath} in ${editor}`}
      onClick={() => void openAccountSettings(account.name).catch((e: unknown) => onError(String(e)))}
    >
      Open settings
    </Button>
  );
}

/** An account as config.toml has it. Saving writes every account's table anew, so whatever the
 *  form doesn't edit (its ACP command) goes back as it came. */
function toCfg(a: AccountCfg): AccountCfg {
  return { name: a.name, harness: a.harness, home: a.home, command: a.command, start: a.start ?? null, acp: a.acp ?? null, monthly: a.monthly ?? null, per_token: a.per_token ?? false, disabled: a.disabled ?? false, usage_cap: a.usage_cap ?? null, chrome_profile: a.chrome_profile ?? null, effort: a.effort ?? null };
}

/** Builds the `AccountCfg` entry for an edited or added account draft. */
function draftToAccountCfg(draft: Draft, was: AccountInfo | undefined): AccountCfg {
  const places = was && was.harness === draft.harness && was.home.trim() === draft.home.trim() ? accountStartPlaces(was) : startPlaces(draft.harness, draft.home);
  // A place the folder or harness no longer offers falls back to the usual one.
  const start = draft.start && places.includes(draft.start) ? draft.start : null;
  return {
    name: draft.name.trim(),
    harness: draft.harness,
    home: draft.home.trim(),
    command: draft.command.trim() || null,
    start,
    acp: was?.acp ?? null,
    monthly: draft.perToken ? null : monthlyOf(draft.monthly),
    per_token: draft.perToken,
    disabled: was?.disabled ?? false,
    usage_cap: usageCapOf(draft.usageCap),
    chrome_profile: draft.chromeProfile.trim() || null,
    effort: validEffortOf(draft.harness, draft.effort),
  };
}

/** Resolves an account's live defaults: the board's live copy takes precedence over the older
 *  `get_accounts` snapshot. */
function liveDefaultsOf(boardDefaults: AccountDefaults[] | undefined, acct: Pick<AccountInfo, 'name' | 'defaults'> | undefined): AccountDefaults | null | undefined {
  if (!acct) return undefined;
  return defaultsOf(boardDefaults, acct.name) ?? acct.defaults;
}

/** Writes changed native mode/model defaults for an edited account to its harness settings file.
 *  Compares against the values captured when Edit opened (`initialMode`/`initialModel`), so a
 *  setting changed elsewhere while the form was open is never overwritten by an unrelated Save. */
async function saveNativeDefaults(
  name: string,
  prev: AccountDefaults | null | undefined,
  draft: Pick<Draft, 'mode' | 'initialMode' | 'model' | 'initialModel'>,
): Promise<string | null> {
  if (!prev) return null;
  try {
    if (draft.mode && prev.modes.length > 0 && draft.mode !== draft.initialMode) {
      await setAccountDefault(name, { field: 'mode', value: draft.mode });
    }
    if (prev.modelSource && draft.model !== draft.initialModel) {
      await setAccountDefault(name, { field: 'model', value: draft.model });
    }
    return null;
  } catch (e) {
    return String(e);
  }
}

interface AccountsSectionProps {
  /** The account to scroll to, from a click on its chip. */
  focus: string | null;
  usage: Usage[];
  training?: Training[];
  mcp?: Mcp[];
  /** Live per-account defaults from the board, kept in sync with bottom bar edits. */
  accountDefaults?: AccountDefaults[];
  terminal: string;
  editor?: string;
  cfg?: Config | null;
  cfgDisabled?: boolean;
  now: number;
  /** Something was saved: the settings behind the other sections changed too. */
  onSaved: () => void;
}

export function AccountsSection({ focus, usage, training, mcp, accountDefaults, terminal, editor = 'your editor', cfg = null, cfgDisabled = false, now, onSaved }: AccountsSectionProps) {
  const [accounts, setAccounts] = useState<AccountInfo[] | null>(null);
  const [found, setFound] = useState<FoundAccount[]>([]);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [chromeNotes, setChromeNotes] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  // Whether an account you add gets Codealong (the plugin, or the skill), so its agents can use
  // the board. Settings › Agents shows where each account stands.
  const [withSkill, setWithSkill] = useState(true);
  // Chrome's profiles, for where an account's pages open: none until read, or where Chrome isn't.
  const [profiles, setProfiles] = useState<ChromeProfile[]>([]);
  const macs = accountMacs(useDevices());

  const load = () => {
    // Looking for accounts reads a few folders and asks the keychain; it can come after the list.
    foundAccounts()
      .then(setFound)
      .catch(() => setFound([]));
    return getAccounts()
      .then((list) => {
        setAccounts(list);
        setChromeNotes((prev) => pruneChromeNotes(prev, list));
      })
      .catch((e: unknown) => setError(String(e)));
  };

  useEffect(() => {
    void load();
    // Without them the field shows only a profile already set, as written.
    chromeProfiles()
      .then(setProfiles)
      .catch(() => setProfiles([]));
  }, []);

  const loaded = accounts !== null;
  useEffect(() => {
    if (loaded && focus) document.getElementById(`ca-acct-${focus}`)?.scrollIntoView({ block: 'nearest' });
  }, [loaded, focus]);

  // Accounts added in another window, or signed in from the terminal, show up on focus.
  useEffect(() => {
    const onFocus = () => void load();
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, []);

  const save = async (next: AccountCfg[]) => {
    setBusy(true);
    setError(null);
    try {
      await saveAccounts(next.map(toCfg));
      await load();
      onSaved();
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    } finally {
      setBusy(false);
    }
  };

  /** Puts Codealong in a new account (the plugin in Claude Code, the skill elsewhere), and the
   *  command on PATH if it isn't yet. */
  const installSkill = async (name: string) => {
    if (!withSkill) return;
    try {
      const status = await agentsStatus();
      const after = await installAgents(status.command.link === null, [name]);
      if (after.errors.length > 0) setError(after.errors.join(' '));
    } catch (e) {
      setError(String(e));
    }
  };

  const addFound = async (f: FoundAccount) => {
    if (!accounts) return;
    setRemoving(null);
    if (await save([...accounts, toCfg(f)])) await installSkill(f.name);
  };

  /** A new account of `harness`'s form, called `name` where that's free, taking the first account
   *  of it Codealong can copy from. */
  const newDraft = (harness: Harness, name?: string): Draft => ({
    original: null,
    touched: { home: false, command: false },
    copyFrom: copySources(harness, accounts ?? [])[0]?.name ?? null,
    ...suggestAccount(harness, accounts ?? [], name),
  });

  const startAdd = (harness: Harness, name?: string) => {
    setError(null);
    setRemoving(null);
    setDraft(newDraft(harness, name));
  };

  const startEdit = (a: AccountInfo) => {
    const def = liveDefaultsOf(accountDefaults, a);
    setError(null);
    setRemoving(null);
    setDraft({
      original: a.name,
      harness: a.harness,
      name: a.name,
      home: a.home,
      command: a.command ?? a.name,
      start: startPlaceOf(a.harness, a.home, a.start, accountStartPlaces(a)),
      monthly: a.monthly != null ? String(a.monthly) : '',
      perToken: a.per_token ?? false,
      usageCap: a.usage_cap != null ? String(a.usage_cap) : '',
      chromeProfile: a.chrome_profile ?? '',
      effort: a.effort ?? null,
      mode: def?.mode ?? null,
      initialMode: def?.mode ?? null,
      model: def?.model ?? null,
      initialModel: def?.model ?? null,
      copyFrom: null,
      touched: { home: true, command: true },
    });
  };

  const submit = async () => {
    if (!draft || !accounts) return;
    const was = accounts.find((a) => a.name === draft.original);
    const entry = draftToAccountCfg(draft, was);
    const next = draft.original ? accounts.map((a) => (a.name === draft.original ? entry : a)) : [...accounts, entry];
    if (!(await save(next))) return;
    if (draft.original) {
      const err = await saveNativeDefaults(entry.name, liveDefaultsOf(accountDefaults, was), draft);
      if (err) {
        setError(err);
        return;
      }
      setDraft(null);
      void load();
      return;
    }
    setDraft(null);
    // Before Codealong goes in, which writes the settings file the copy would bring. One that
    // fails leaves it out, so adding the account again copies the rest, the settings with it.
    let copied = true;
    if (draft.copyFrom) {
      try {
        await copyAccountSettings(draft.copyFrom, entry.name);
      } catch (e) {
        copied = false;
        setError(`${entry.name} is added, but not all of ${draft.copyFrom}’s settings copied: ${String(e)}. Remove it and add it again to copy the rest; Codealong goes into it then.`);
      }
    }
    if (copied) await installSkill(entry.name);
    // The list was read before the copy or the plugin made the folder.
    void load();
  };

  const skillBox = (label: string) => (
    <label className="ca-check ca-acct-skill" title="Agents on the account can then use the codealong command: the board, todos, and which account has room.">
      <CheckBox checked={withSkill} onChange={setWithSkill} />
      {label}
    </label>
  );

  const remove = async (name: string) => {
    if (!accounts) return;
    if (await save(accounts.filter((a) => a.name !== name))) setRemoving(null);
  };

  const turnOff = (name: string, off: boolean) => {
    if (!accounts) return;
    void save(accounts.map((a) => (a.name === name ? { ...a, disabled: off } : a)));
  };

  // The board shows the reading after; one that didn't take says why here.
  const applyPrivacy = async (name: string) => {
    setBusy(true);
    setError(null);
    try {
      const why = afterFix(await fixPrivacy(name));
      if (why) setError(why);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const startSignIn = (name: string) => {
    signIn(name).catch((e: unknown) => setError(String(e)));
  };

  const runChromeSetup = async (name: string, kind: ChromeSetupKind) => {
    setBusy(true);
    setError(null);
    try {
      const note = await setupChrome(name, kind);
      setChromeNotes((prev) => ({ ...prev, [name]: note }));
      await load();
      onSaved();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  // The account being edited, as the engine describes it: a new one isn't read yet, so whether
  // its harness makes pages is known once it's added.
  const draftEdits = draft?.original ? accounts?.find((a) => a.name === draft.original) : undefined;
  const draftDefaults = liveDefaultsOf(accountDefaults, draftEdits);
  const draftPlaces = draft
    ? draftEdits && draftEdits.harness === draft.harness && draftEdits.home.trim() === draft.home.trim()
      ? accountStartPlaces(draftEdits)
      : startPlaces(draft.harness, draft.home)
    : [];
  const draftStart = draft?.start && draftPlaces.includes(draft.start) ? draft.start : null;
  const draftSources = draft && !draft.original ? copySources(draft.harness, accounts ?? []) : [];

  const form = draft && (
    <form
      className="ca-ucard ca-acct-form"
      onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
    >
      <div className="ca-acct-form-head">
        <span className="ca-ucard-name">{draft.original ? `Edit ${draft.original}` : 'New account'}</span>
        <Seg
          label="Harness"
          options={ACCOUNT_HARNESSES.map((h) => ({ id: h, label: HARNESS_WORD[h] }))}
          value={draft.harness}
          onPick={(h) => {
            if (draft.original) {
              setDraft({ ...draft, harness: h });
            } else {
              setDraft(newDraft(h));
            }
          }}
        />
      </div>
      <label className="ca-field">
        <span>Name</span>
        <input
          value={draft.name}
          autoFocus
          spellCheck={false}
          autoCapitalize="off"
          autoCorrect="off"
          onChange={(e) => {
            const name = e.target.value;
            const d = defaultsFor(draft.harness, name.trim() || draft.harness);
            setDraft({ ...draft, name, home: draft.touched.home ? draft.home : d.home, command: draft.touched.command ? draft.command : d.command });
          }}
        />
        <small>What the board shows on this account's sessions.</small>
      </label>
      <label className="ca-field">
        <span>Config folder</span>
        <input value={draft.home} spellCheck={false} autoCapitalize="off" autoCorrect="off" onChange={(e) => setDraft({ ...draft, home: e.target.value, touched: { ...draft.touched, home: true } })} />
        <small>{folderHelp(draft.harness)}</small>
      </label>
      <label className="ca-field">
        <span>Command</span>
        <input value={draft.command} spellCheck={false} autoCapitalize="off" autoCorrect="off" onChange={(e) => setDraft({ ...draft, command: e.target.value, touched: { ...draft.touched, command: true } })} />
        <small>{commandHelp(draft.harness, terminal)}</small>
      </label>
      {draftSources.length > 0 && (
        <div className="ca-field">
          <span id="ca-acct-copy">Settings from</span>
          <Seg labelledBy="ca-acct-copy" options={[...draftSources.map((a) => ({ id: a.name, label: a.name })), { id: null, label: 'None' }]} value={draft.copyFrom} onPick={(copyFrom) => setDraft({ ...draft, copyFrom })} />
          <small>{draft.copyFrom ? `What you set up in ${draft.copyFrom} goes into the new folder: its settings and plugins, instructions, skills, commands, agents and MCP servers. Nothing already there is replaced, and its sign-in (an API key too), sessions and history stay with it.` : 'The new account starts with an empty folder.'}</small>
        </div>
      )}
      {draftEdits && <AccountModeField defaults={draftDefaults} value={draft.mode} onChange={(mode) => setDraft({ ...draft, mode })} />}
      {draftEdits && <AccountModelField harness={draft.harness} defaults={draftDefaults} value={draft.model} onChange={(model) => setDraft({ ...draft, model })} />}
      {draftPlaces.length > 1 && (
        <div className="ca-field">
          <span id="ca-acct-start">New sessions start in</span>
          {/* With none set, its harness's usual place, the first. */}
          <Seg labelledBy="ca-acct-start" options={draftPlaces.map((p) => ({ id: p, label: placeName(p, terminal) }))} value={draftStart ?? draftPlaces[0]} onPick={(p) => setDraft({ ...draft, start: p })} />
          <small>Where the quick panel and codealong start open a new session on this account. A start can run somewhere else, picked in the quick panel’s agent menu for that start alone, and Make default there changes this.</small>
        </div>
      )}
      <EffortOverrideField
        harness={draft.harness}
        value={draft.effort}
        harnessDefault={harnessEffortOf(cfg, draft.harness)}
        nativeEffort={draftEdits?.nativeEffort ?? null}
        onChange={(effort) => setDraft({ ...draft, effort })}
      />
      <div className="ca-field">
        <span id="ca-acct-pays">It pays</span>
        <Seg
          labelledBy="ca-acct-pays"
          options={[
            { id: 'plan', label: 'A plan' },
            { id: 'token', label: 'By the token' },
          ]}
          value={draft.perToken ? 'token' : 'plan'}
          onPick={(p) => setDraft({ ...draft, perToken: p === 'token' })}
        />
        {draft.perToken ? (
          <small>An API key: what its sessions cost at API prices is what was paid, in the Analytics window.</small>
        ) : (
          <label className="ca-acct-monthly">
            <span>$</span>
            <input value={draft.monthly} inputMode="decimal" placeholder="200" aria-label="What the plan costs a month, in dollars" onChange={(e) => setDraft({ ...draft, monthly: e.target.value })} />
            <span>a month</span>
          </label>
        )}
        {!draft.perToken && <small>What the plan costs you, which the Analytics window counts as paid, a day’s share at a time, against what its sessions would have cost at API prices. Empty leaves it out.</small>}
      </div>
      <div className="ca-field">
        <span>Usage cap</span>
        <label className="ca-acct-monthly">
          <input value={draft.usageCap} inputMode="numeric" placeholder="90" aria-label="Usage cap percentage" onChange={(e) => setDraft({ ...draft, usageCap: e.target.value })} />
          <span>%</span>
        </label>
        <small>Auto, routing groups and automatic reviews pass over this account once any limit a session would spend reaches this percentage (90% when empty).</small>
      </div>
      <BrowserProfileField account={draftEdits} profiles={profiles} value={draft.chromeProfile} onChange={(chromeProfile) => setDraft({ ...draft, chromeProfile })} />
      {!draft.original && skillBox(draft.harness === 'claude' ? 'Install the Codealong plugin' : 'Install the Codealong skill')}
      <div className="ca-acct-actions">
        <Button variant="primary" size="sm" type="submit" disabled={busy}>
          {draft.original ? 'Save' : 'Add account'}
        </Button>
        <Button variant="ghost" size="sm" onClick={() => setDraft(null)}>
          Cancel
        </Button>
      </div>
    </form>
  );

  return (
    <>
      <div className="ca-settings-intro">
        <h3>Accounts</h3>
        <p>Each subscription has its own config folder. Codealong reads sessions and usage from every folder listed here.</p>
      </div>
      <div className="ca-settings-cards">
      <PrivacyLevelCard cfg={cfg} training={training} disabled={cfgDisabled} onChanged={onSaved} onError={setError} />
      <HarnessEffortCard cfg={cfg} disabled={cfgDisabled} onChanged={onSaved} onError={setError} />
      {accounts === null && !error && <p className="ca-empty">Reading accounts…</p>}
      {(accounts ?? []).map((a) => {
        if (draft?.original === a.name) return <div key={a.name}>{form}</div>;
        const u = usage.find((x) => x.account === a.name);
        const servers = mcp?.find((m) => m.account === a.name);
        const t = trainingOf(training, a.name);
        const tag = trainingTag(t);
        const status = a.signedIn ? (a.signInNote ?? a.email ?? 'Signed in') : a.folderExists ? 'Not signed in' : 'Not set up';
        return (
          <div key={a.name} id={`ca-acct-${a.name}`} className={cx('ca-ucard', 'ca-acct', focus === a.name && 'is-focus', a.disabled && 'is-off')}>
            <div className="ca-ucard-head">
              <span className="ca-ucard-name">{a.name}</span>
              <span className="ca-ucard-plan">{[HARNESS_WORD[a.harness], u?.plan].filter(Boolean).join(' · ')}</span>
              <span className="ca-acct-tags">
                {a.disabled && (
                  <span className="ca-tag" title={OFF_TITLE}>
                    Turned off
                  </span>
                )}
                <span className={['ca-tag', a.signedIn ? 'is-ok' : 'is-attn'].join(' ')}>
                  {a.signedIn && <Icon name="check" size={12} stroke={2} />}
                  {status}
                </span>
                {a.missingCli && (
                  <span className="ca-tag is-attn" title={missingCliNote(a) ?? undefined}>
                    <Icon name="alert" size={12} stroke={2} />
                    No {a.missingCli}
                  </span>
                )}
                {tag && t && (
                  <span className={cx('ca-tag', tag.ok ? 'is-ok' : 'is-attn')} title={t.note}>
                    <Icon name={tag.ok ? 'shield-check' : 'shield-off'} size={12} stroke={2} />
                    {tag.word}
                  </span>
                )}
                <ChromeStatusTag status={a.chromeStatus} />
              </span>
            </div>
            {u && u.meters.length > 0 && (
              <div className="ca-acct-meters">
                {u.meters.map((m) => (
                  <UsageMeter key={m.key} meter={m} now={now} compact={false} />
                ))}
              </div>
            )}
            {u?.error && !u.needsSignIn && (
              <p className="ca-acct-note">
                <Rich text={u.error} now={now} />
              </p>
            )}
            {a.missingCli && <p className="ca-acct-note">{missingCliNote(a)}</p>}
            {signedOutNote(a) && (
              <p className="ca-acct-note">
                <Rich text={signedOutNote(a) as string} now={now} />
              </p>
            )}
            <ChromeSetupNote note={chromeNotes[a.name]} />
            <dl className="ca-kv">
              <dt>Folder</dt>
              <dd className="ca-code">{a.home}</dd>
              <dt>Command</dt>
              <dd className="ca-code">{commandOf(a)}</dd>
              <AccountDefaultsRows defaults={liveDefaultsOf(accountDefaults, a)} />
              {accountStartPlaces(a).length > 1 && (
                <>
                  <dt>Starts in</dt>
                  <dd>{placeName(startPlaceOf(a.harness, a.home, a.start, accountStartPlaces(a)) ?? accountStartPlaces(a)[0], terminal)}</dd>
                </>
              )}
              <DefaultEffortRow account={a} harnessDefault={harnessEffortOf(cfg, a.harness)} />
              <AccountOnMacs mine={u ?? { account: a.name, harness: a.harness }} macs={macs} now={now} />
              {servers && (
                <>
                  <dt>MCP servers</dt>
                  <McpServers mcp={servers} />
                </>
              )}
              {t && <AccountPrivacyRow training={t} now={now} />}
              {(a.per_token || a.monthly != null) && (
                <>
                  <dt>Pays</dt>
                  <dd>{a.per_token ? 'By the token' : `$${a.monthly} a month`}</dd>
                </>
              )}
              {a.usage_cap != null && (
                <>
                  <dt>Usage cap</dt>
                  <dd>{a.usage_cap}%</dd>
                </>
              )}
              {a.chrome_profile && (
                <>
                  <dt>{a.makesPages ? 'Pages open in' : 'Chrome profile'}</dt>
                  <dd>{chromeWords(a.chrome_profile, profiles)}</dd>
                </>
              )}
              <ChromeStatusRow status={a.chromeStatus} />
            </dl>
            {removing === a.name ? (
              <div className="ca-acct-confirm" role="alert">
                <span>
                  Stop reading <strong>{a.name}</strong>? Its sessions leave the board. Nothing is deleted from disk.
                </span>
                <Button size="sm" disabled={busy} onClick={() => void remove(a.name)}>
                  Remove
                </Button>
                <Button variant="ghost" size="sm" onClick={() => setRemoving(null)}>
                  Cancel
                </Button>
              </div>
            ) : (
              <div className="ca-acct-actions">
                {a.missingCli && (
                  <Button size="sm" icon="package" title="Opens the quick panel with a prompt for an agent to install it, in a chat of its own" onClick={() => void askAgent(installCliTask({ name: a.name, harness: a.harness, command: commandOf(a), cli: a.missingCli as string })).catch((e: unknown) => setError(String(e)))}>
                    Install {a.missingCli}…
                  </Button>
                )}
                {canSignIn(a) && (
                  <Button size="sm" icon="terminal" onClick={() => startSignIn(a.name)}>
                    Sign in with {terminal}
                  </Button>
                )}
                {flagged(t) && canFix(t) && (
                  <Button size="sm" icon="shield-off" disabled={busy} onClick={() => void applyPrivacy(a.name)}>
                    {fixButtonLabel(t)}
                  </Button>
                )}
                {flagged(t) && fixUrl(t) && (
                  <Button variant="ghost" size="sm" icon="external" onClick={() => void openUrl(fixUrl(t) as string).catch((e: unknown) => setError(String(e)))}>
                    Open settings
                  </Button>
                )}
                <ChromeSetupAction account={a} busy={busy} onSetup={(name, kind) => void runChromeSetup(name, kind)} />
                <OpenSettingsAction account={a} editor={editor} onError={setError} />
                <Button variant="ghost" size="sm" onClick={() => startEdit(a)}>
                  Edit
                </Button>
                <Button variant="ghost" size="sm" disabled={busy} title={a.disabled ? 'Codealong starts sessions on it again, and shows it in the usage bar.' : OFF_TITLE} onClick={() => turnOff(a.name, !a.disabled)}>
                  {a.disabled ? 'Turn on' : 'Turn off'}
                </Button>
                <Button variant="ghost" size="sm" onClick={() => setRemoving(a.name)}>
                  Remove
                </Button>
                {u && asOfPhrase(u, now) && <span className="ca-acct-asof">{asOfPhrase(u, now)}</span>}
              </div>
            )}
          </div>
        );
      })}
      {draft && !draft.original && form}
      {!draft && accounts !== null && found.length > 0 && (
        <section className="ca-found" aria-labelledby="ca-found-title">
          <h4 className="ca-label" id="ca-found-title">
            Found on this machine
          </h4>
          <div className="ca-found-list">
            {found.map((f) => (
              <div key={f.home} className="ca-found-row">
                <div className="ca-found-main">
                  <div className="ca-found-title">
                    <span className="ca-ucard-name">{f.name}</span>
                    <span className="ca-ucard-plan">{HARNESS_WORD[f.harness]}</span>
                    <span className="ca-code ca-found-home">{f.home}</span>
                  </div>
                  <p className="ca-found-note">{foundNote(f, now)}</p>
                </div>
                <Button size="sm" icon="plus" disabled={busy} onClick={() => void addFound(f)}>
                  Add
                </Button>
              </div>
            ))}
          </div>
          {skillBox('Install the Codealong skill in accounts you add')}
        </section>
      )}
      {!draft && accounts !== null && <OnOtherMacs here={accounts.map((a) => usage.find((x) => x.account === a.name) ?? { account: a.name, harness: a.harness })} macs={macs} now={now} busy={busy} onAdd={(u) => startAdd(u.harness, u.account)} />}
      {!draft && accounts !== null && (
        <div className="ca-acct-add">
          {ACCOUNT_HARNESSES.map((h) => (
            <Button key={h} icon="plus" onClick={() => startAdd(h)}>
              Add {HARNESS_WORD[h]} account
            </Button>
          ))}
        </div>
      )}
      {error && (
        <p className="ca-form-error" role="alert">
          {error.replace(/^Error: /, '')}
        </p>
      )}
      </div>
    </>
  );
}
