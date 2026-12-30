// The harnesses Codealong reads, by name: how the UI says each one, and the app a session
// opens in when it isn't in the terminal.

import { keysIn, platform } from './platform';
import { HARNESS_CAPS, HARNESS_IDS, HARNESS_NAME_MAX } from './wire/harness';
import type { Harness, Session, Usage } from './types';

function mapCaps<T>(pick: (c: (typeof HARNESS_CAPS)[Harness]) => T): Record<Harness, T> {
  return Object.fromEntries(HARNESS_IDS.map((h) => [h, pick(HARNESS_CAPS[h])])) as Record<Harness, T>;
}

export const HARNESSES: Harness[] = [...HARNESS_IDS];

/** The coding-agent harnesses configured under Settings › Accounts (`[[accounts]]`). Aside is a
 *  browser-app integration managed under Settings › General (`[aside]`). */
export const ACCOUNT_HARNESSES: Harness[] = HARNESS_IDS.filter((h) => HARNESS_CAPS[h].account);

/** The harness's name as the UI says it. */
export const HARNESS_WORD: Record<Harness, string> = mapCaps((c) => c.word);

/** The app a harness's sessions open in when they don't live in the terminal. */
export const HARNESS_APP: Record<Harness, string> = mapCaps((c) => c.app);

/** The effort levels a harness takes, lowest first (`Adapter::efforts`). */
export const HARNESS_EFFORTS: Record<Harness, readonly { readonly id: string; readonly label: string }[]> = mapCaps((c) => c.efforts);

/** Account harnesses that support choosing a default effort level. */
export const EFFORT_HARNESSES: readonly Harness[] = ACCOUNT_HARNESSES.filter((h) => HARNESS_CAPS[h].efforts.length > 0);

/** Where a session opens: the terminal by name (the one it runs in, else config.toml's), its
 *  configured session-target app, or the harness's app. */
export function sessionPlace(s: Session, terminal: string): string {
  if (s.hosted) return 'Codealong';
  if (s.hostApp) return s.hostApp.name;
  return s.surface === 'cli' ? (s.terminal ?? terminal) : HARNESS_APP[s.harness];
}

/** The harness a session key names: `<harness>:<account>:<id>`, or `@<device>:` and that for a
 *  session on another device. */
export function harnessOfKey(key: string): Harness | null {
  const own = key.startsWith('@') ? key.slice(key.indexOf(':') + 1) : key;
  const h = own.slice(0, own.indexOf(':')) as Harness;
  return HARNESSES.includes(h) ? h : null;
}

/** Whether Codealong can name a session where its harness keeps names (harness.rs `rename`):
 *  derived from `HARNESS_CAPS` (`Adapter::rename_support`). */
export function renames(s: { key: string; archived?: boolean }): boolean {
  const h = harnessOfKey(s.key);
  if (!h) return false;
  const r = HARNESS_CAPS[h].rename;
  return r === 'all' || (r === 'live-only' && !s.archived);
}

/** The harnesses whose sessions move to another of their accounts (harness.rs `moves_accounts`). */
export const MOVES_ACCOUNTS: readonly Harness[] = HARNESS_IDS.filter((h) => HARNESS_CAPS[h].movesAccounts);

/** The harnesses that hold a conversation of their own, which answers questions about a PR in its
 *  card's box (harness.rs `supports_fresh_side`). */
export const FRESH_SIDES: readonly Harness[] = HARNESS_IDS.filter((h) => HARNESS_CAPS[h].freshSide);

/** Whether the harness's accounts draw session emblems here (harness/pictures.rs `draws_on`). Accepts an
 *  unvalidated config string (e.g. a hand-edited `config.toml`) and returns `false` for unknown
 *  harnesses rather than throwing during render. */
export function draws(harness: Harness | string): boolean {
  const d = HARNESS_CAPS[harness as Harness]?.draws;
  return d === 'all' || (d === 'mac-only' && platform() === 'mac');
}

/** The harnesses that draw here (`draws`), as words for an account to add: `Codex or Antigravity`
 *  on macOS, `Codex` elsewhere. */
export function drawersSaid(): string {
  return HARNESSES.filter(draws).map((h) => HARNESS_WORD[h]).join(' or ');
}

/** The harnesses whose sessions fork from before a prompt, your edit of it in its place (harness.rs
 *  `supports_edit_from`). */
export const EDITS: readonly Harness[] = HARNESS_IDS.filter((h) => HARNESS_CAPS[h].edits);

/** The harnesses whose running turn takes in a message they hold once the step it's on ends,
 *  where the others hold it until the turn ends (harness.rs `takes_between_steps`). */
export const TAKES_BETWEEN_STEPS: readonly Harness[] = HARNESS_IDS.filter((h) => HARNESS_CAPS[h].takesBetweenSteps);

/** Harnesses whose accounts can be signed in from another device: the machine they're on runs
 *  the sign-in and you sign in on the provider's page here (`Adapter::remote_sign_in`). */
export const SIGNS_IN_ELSEWHERE: readonly Harness[] = HARNESS_IDS.filter((h) => HARNESS_CAPS[h].signsInElsewhere);

/** What a message the session's harness holds waits for, as the end of a sentence. */
export function heldUntil(harness: Harness | null): string {
  return harness && TAKES_BETWEEN_STEPS.includes(harness) ? 'its current step ends' : 'this turn ends';
}

/** What Send now on a message its harness holds does, where that sends all it holds rather than
 *  steering that one into the turn (harness.rs `steer_queued`): Claude Code's own send-now. */
const SENDS_HELD_NOW: Partial<Record<Harness, string>> = {
  claude: 'Send now: Claude Code takes in everything it holds at once, as its own send-now does. A command it’s running goes on in the background, and a reply it’s writing stops there',
};

/** Whether Send now on one message the session's harness holds sends all it holds. */
export function sendsAllHeld(harness: Harness | null): boolean {
  return !!harness && !!SENDS_HELD_NOW[harness];
}

/** What Send now on a message the session's harness holds does: its tooltip, which is all the
 *  icon has to name it, as Edit's and Remove's are. With `boxed`, one of yours above the reply box
 *  whose ⌃⏎ sends them too (`useSendHeld`), it says so. */
export function sendsHeldNow(harness: Harness | null, boxed = false): string {
  const does = (harness && SENDS_HELD_NOW[harness]) || `Send now: into the turn it’s taking, rather than once ${heldUntil(harness)}`;
  return boxed ? keysIn(`${does}. ⌃⏎ in the empty box sends all you have queued`) : does;
}

/** What taking a message out of what its harness holds does to the rest, where it does anything
 *  (harness.rs `remove_queued`): Claude Code gives back everything it holds at once. */
const TAKES_ALL_OUT: Partial<Record<Harness, string>> = {
  claude: 'Claude Code gives back everything it holds at once, so the others go back in after it, and anything typed in its terminal’s box goes with them',
};

const andTheRest = (harness: Harness | null, said: string) => (harness && TAKES_ALL_OUT[harness] ? `${said}. ${TAKES_ALL_OUT[harness]}` : said);

/** What Remove on a message the session's harness holds does, for its tooltip. */
export function removesHeld(harness: Harness | null): string {
  return andTheRest(harness, 'Remove, so it’s never sent');
}

/** What Edit on a message the session's harness holds does, for its tooltip. */
export function editsHeld(harness: Harness | null): string {
  return andTheRest(harness, 'Edit: it comes out of the queue into the box below, so it can’t go while you change it, and you send it from there');
}

/** The harnesses whose sessions move to another folder as themselves (harness.rs
 *  `moves_folders`). */
export const MOVES_FOLDERS: readonly Harness[] = HARNESS_IDS.filter((h) => HARNESS_CAPS[h].movesFolders);

/** The harnesses whose sessions Delete can remove for good (`Adapter::deletes`). */
export const DELETES: readonly Harness[] = HARNESS_IDS.filter((h) => HARNESS_CAPS[h].deletes);

/** Where a harness keeps a name given here, in a few words for the rename box. */
export const NAME_KEPT: Record<Harness, string> = mapCaps((c) => c.nameKept);

/** The longest name a session takes (harness.rs `NAME_MAX`). */
const NAME_MAX = HARNESS_NAME_MAX;

/** A name as typed, made one line as the engine makes it (harness.rs `session_name`): control,
 *  line-break, direction and zero-width characters become spaces, then runs of spaces one; the
 *  ends are trimmed and it's cut at 200 characters. Empty when nothing's left. */
export function sessionName(raw: string): string {
  const spaced = raw.replace(/[\u{0}-\u{1f}\u{7f}-\u{9f}\u{61c}\u{200b}-\u{200f}\u{2028}-\u{202e}\u{2060}-\u{206f}\u{feff}]/gu, ' ');
  return Array.from(spaced.split(/\s+/).filter(Boolean).join(' ')).slice(0, NAME_MAX).join('').trimEnd();
}

/** A name as the board shows it (board.rs): backticks as quotes, cut at 90 characters. */
export function nameShown(name: string): string {
  const t = name.replace(/`/g, "'");
  const chars = Array.from(t);
  return chars.length <= 90 ? t : `${chars.slice(0, 89).join('').trimEnd()}…`;
}

/** Why an account shows no meters, when its harness has none to show. */
export function usageNote(u: Usage | undefined): string {
  if (!u) return 'No usage yet';
  if (u.needsSignIn) return 'Not signed in';
  if (u.loading) return 'Reading…';
  if (u.harness === 'codex') return 'No turns yet';
  if (u.noLimits) return 'No limits to show';
  if (u.rateLimited) return 'Rate limited';
  return 'Usage unavailable';
}
