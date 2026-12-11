// Links to what Codealong shows, as an agent writes them in a reply (the codealong skill says
// how): `[its title](codealong://session/<key>)` for a session, `codealong://todo/<id>` for a
// todo, `codealong://schedule/<id>` for a schedule, and `codealong://bot/<slug>` for a bot.
// Which entity a link names, how one is written, and the sessions a window lists by what a link
// may name one by, as the command does (cli/lookup.rs `named`): its key or id, or the start of
// only one's. The command takes the same links where it takes a key or an id
// (cli/lookup.rs `named_by`). A link only ever shows what it names: nothing here sends, answers,
// stops or starts.

import { shortOf } from './devices';
import { sessionHomes, type Placed } from './lanes';
import type { BotItem, DevicesView, Lane, ScheduleItem, Todo } from './types';

const SCHEME = /^codealong:\/\/(session|todo|schedule|bot)\/([^?#\s]+)/i;

/** A bare link in text, without the punctuation that ends a sentence around it. */
export const BARE_SOURCE = String.raw`codealong:\/\/(?:session|todo|schedule|bot)\/[^\s<>()\`]*[^\s<>()\`.,;:!?'"*_]`;

/** A session's key as the board writes one, alone: harness, account and id, after its device's
 *  short name for one on another of your Macs. */
const KEY_SHAPE = /^(?:@[\w-]+:)?[a-z][\w-]*:[\w.-]+:[\w.-]+$/;
/** A todo's id as Codealong makes one, alone. */
const TODO_SHAPE = /^t-[a-z0-9]{8,}$/;
/** A schedule's id as Codealong makes one, alone. */
const SCHEDULE_SHAPE = /^s-[a-z0-9]{8,}$/;
/** A bot's handle (`bot:<slug>`) or id (`b-…`), alone. */
const BOT_HANDLE_SHAPE = /^bot:[a-z0-9][a-z0-9-]*$/;
const BOT_ID_SHAPE = /^b-[a-z0-9]{8,}$/;

/** Whether `s` is a complete session key (`harness:account:id`, optionally prefixed with `@<short>:`). */
export function isSessionKey(s: string): boolean {
  return KEY_SHAPE.test(s);
}

/** What a piece of code names when it's a session's key, a todo's or schedule's id, or a bot's
 *  handle/id and nothing else, as an agent writes one it got from the command; null for any other
 *  code. Whether there's such a session, todo, schedule or bot is the board's to say. */
export function codealongNameOf(code: string): CodealongLink | null {
  if (KEY_SHAPE.test(code)) return { kind: 'session', name: code };
  if (TODO_SHAPE.test(code)) return { kind: 'todo', id: code };
  if (SCHEDULE_SHAPE.test(code)) return { kind: 'schedule', id: code };
  if (BOT_HANDLE_SHAPE.test(code)) return { kind: 'bot', name: code.slice(4) };
  if (BOT_ID_SHAPE.test(code)) return { kind: 'bot', name: code };
  return null;
}

export type CodealongLink = { kind: 'session'; name: string } | { kind: 'todo'; id: string } | { kind: 'schedule'; id: string } | { kind: 'bot'; name: string };

/** What a link goes to; null for any other link, and for one of Codealong's that names nothing a
 *  window shows (a device's link code, `codealong://link/…`). */
export function codealongLinkOf(url: string): CodealongLink | null {
  const m = SCHEME.exec(url.trim());
  if (!m) return null;
  const named = m[2].replace(/\/+$/, '');
  if (!named) return null;
  const kind = m[1].toLowerCase();
  if (kind === 'session') return { kind: 'session', name: named };
  if (kind === 'todo') return { kind: 'todo', id: named };
  if (kind === 'schedule') return { kind: 'schedule', id: named };
  return { kind: 'bot', name: named };
}

/** A session's link, by its key. */
export const sessionLink = (key: string) => `codealong://session/${key}`;

/** A todo's link. */
export const todoLink = (id: string) => `codealong://todo/${id}`;

/** A schedule's link. */
export const scheduleLink = (id: string) => `codealong://schedule/${id}`;

/** A bot's link, by its slug (or id). */
export const botLink = (slugOrId: string) => `codealong://bot/${slugOrId}`;

/** A window's sessions by key, each where it lives (lanes.ts `Placed`). */
export type SessionNames = Map<string, Placed>;

/** The sessions of `lanes`, each once: under the worktree it's listed in as its own, the first
 *  of them (lanes.ts `sessionHomes`), and one listed only where it visits, there, as the
 *  command names one (cli/lookup.rs `all_in`). A worktree a session only looked into lists a copy
 *  of it that says what it did there, not what it's doing. */
export function sessionNames(lanes: Lane[]): SessionNames {
  const names = sessionHomes(lanes);
  for (const lane of lanes) for (const session of lane.sessions) if (!names.has(session.key)) names.set(session.key, { lane, session });
  return names;
}

/** The one of a device's sessions that `name` names, as the command names one (cli/lookup.rs
 *  `named`): the one whose key or id it is, else the only one whose key or id starts with it, or
 *  whose short id it is. `device` is what its keys start with: `@<short>:` for another of your Macs
 *  (`@` for any of them), nothing for this one. Null when more than one is named, and undefined
 *  when none is. */
function namedOn(names: SessionNames, name: string, device: string): Placed | null | undefined {
  const mine = (key: string) => (device ? key.startsWith(device) : !key.startsWith('@'));
  // A key on one of your other Macs is written without its `@<short>:` in a conversation there.
  const cut = device.endsWith(':') ? device.length : 0;
  const whole = names.get(cut ? device + name : name);
  if (whole && mine(whole.session.key)) return whole;
  let hit: Placed | null | undefined;
  for (const at of names.values()) {
    const s = at.session;
    if (!mine(s.key)) continue;
    if (s.id === name) return at;
    if (s.id.startsWith(name) || s.key.startsWith(name, cut) || s.shortId === name) hit = hit === undefined ? at : null;
  }
  return hit;
}

function exactOn(names: SessionNames, name: string, device: string): Placed | undefined {
  const mine = (key: string) => (device ? key.startsWith(device) : !key.startsWith('@'));
  const cut = device.endsWith(':') ? device.length : 0;
  const whole = names.get(cut ? device + name : name);
  if (whole && mine(whole.session.key)) return whole;
  for (const at of names.values()) {
    if (mine(at.session.key) && at.session.id === name) return at;
  }
  return undefined;
}

/** Like `sessionNamed`, matching only an exact key or id within the primary device scope (`@` or
 *  `@${away}:` for remote links, and local-only `''` for unqualified links so a peer's exact match
 *  cannot shadow a local archived session). */
export function exactSession(names: SessionNames, name: string, away: string | null = null): Placed | null {
  if (!name) return null;
  if (name.startsWith('@')) return exactOn(names, name, '@') ?? null;
  if (away) return exactOn(names, name, `@${away}:`) ?? null;
  return exactOn(names, name, '') ?? null;
}

/** All session keys in `names` within `device` scope that match `name` by exact key/id, or else
 *  by prefix/shortId (mirroring `cli/lookup.rs::named`). */
export function matchingSessionKeys(names: SessionNames, name: string, device = ''): Set<string> {
  const out = new Set<string>();
  if (!name) return out;
  const exact = exactOn(names, name, device);
  if (exact) {
    out.add(exact.session.key);
    return out;
  }
  const mine = (key: string) => (device ? key.startsWith(device) : !key.startsWith('@'));
  const cut = device.endsWith(':') ? device.length : 0;
  for (const at of names.values()) {
    const s = at.session;
    if (!mine(s.key)) continue;
    if (s.id.startsWith(name) || s.key.startsWith(name, cut) || s.shortId === name) out.add(s.key);
  }
  return out;
}

/** Like `sessionNamed`, keeping `undefined` (no match) apart from `null` (more than one matches)
 *  so an ambiguous live prefix isn't mistaken for an archived session lookup miss. */
export function sessionLookup(names: SessionNames, name: string, away: string | null = null): Placed | null | undefined {
  if (!name) return undefined;
  if (name.startsWith('@')) return namedOn(names, name, '@');
  if (away) return namedOn(names, name, `@${away}:`);
  const here = namedOn(names, name, '');
  return here !== undefined ? here : namedOn(names, name, '@');
}

/** The session `name` names, among this Mac's first and then your other Macs', as the command
 *  has it (cli/lookup.rs `session_named_anywhere`); one written with its Mac (`@<short>:…`) is that
 *  Mac's. In a conversation on another of your Macs (`away`, its short id) a key is that Mac's
 *  own, which this one lists after `@<short>:`, so only that Mac's sessions are named: one there
 *  isn't this Mac's of the same id. None when it names none, or more than one. */
export function sessionNamed(names: SessionNames, name: string, away: string | null = null): Placed | null {
  return sessionLookup(names, name, away) ?? null;
}

/** What a link macOS opened names in a window: the session, where it lives, the todo, the
 *  schedule, or the bot; or what to say when there's none. `awaits`: the session a link names
 *  that the window doesn't list, which may be on another of your devices it hasn't heard from yet
 *  (`mayYetCome`); null for anything else that's missing. */
export type Opened = { session: Placed } | { todo: Todo } | { schedule: ScheduleItem } | { bot: BotItem } | { none: string; awaits: string | null };

export function opened(url: string, names: SessionNames, todos: readonly Todo[], schedules: readonly ScheduleItem[] = [], bots: readonly BotItem[] = []): Opened {
  const to = codealongLinkOf(url);
  if (to?.kind === 'session') {
    const session = sessionNamed(names, to.name);
    return session ? { session } : { none: `There’s no session ${to.name} here.`, awaits: to.name };
  }
  if (to?.kind === 'todo') {
    const todo = todoNamed(todos, to.id);
    return todo ? { todo } : { none: `There’s no todo ${to.id} here.`, awaits: null };
  }
  if (to?.kind === 'schedule') {
    const schedule = scheduleNamed(schedules, to.id);
    return schedule ? { schedule } : { none: `There’s no schedule ${to.id} here.`, awaits: null };
  }
  if (to?.kind === 'bot') {
    const bot = botNamed(bots, to.name);
    return bot ? { bot } : { none: `There’s no bot ${to.name} here.`, awaits: null };
  }
  return { none: 'That link names nothing Codealong shows.', awaits: null };
}

/** Whether a session a window doesn't list may yet be listed: your devices haven't been read
 *  (`devices` null), or one of them is still reading its sessions and says so (`loading`, its
 *  board's own), which comes with no worktrees. One named with its device (`@<short>:…`) waits
 *  on that device alone. */
export function mayYetCome(name: string, devices: Pick<DevicesView, 'devices'> | null): boolean {
  if (!devices) return true;
  const short = shortOf(name);
  return devices.devices.some((d) => d.loading && (short === null || d.short === short));
}

/** The todo `id` names: the one with that id, else the only one whose id starts with it. */
export function todoNamed(todos: readonly Todo[], id: string): Todo | null {
  if (!id) return null;
  const exact = todos.find((t) => t.id === id);
  if (exact) return exact;
  const hits = todos.filter((t) => t.id.startsWith(id));
  return hits.length === 1 ? hits[0] : null;
}

/** The schedule `id` (or `name`, only when `id` is empty for older cards without a recorded id)
 *  names: exact id, else unique id prefix. A non-empty `id` that no longer exists returns null
 *  rather than falling through to a replacement schedule that happens to share the title. */
export function scheduleNamed(schedules: readonly ScheduleItem[], id: string, name?: string): ScheduleItem | null {
  const key = id.trim();
  if (key) {
    const exact = schedules.find((s) => s.id === key);
    if (exact) return exact;
    const prefix = schedules.filter((s) => s.id.startsWith(key));
    return prefix.length === 1 ? prefix[0] : null;
  }
  const wanted = (name?.trim() ?? '').toLowerCase();
  if (!wanted) return null;
  const byName = schedules.filter((s) => s.name.trim().toLowerCase() === wanted);
  return byName.length === 1 ? byName[0] : null;
}

/** The bot `name` names: exact id, exact slug (with or without `bot:`), unique id/slug prefix, or
 *  unique case-insensitive name. */
export function botNamed(bots: readonly BotItem[], name: string): BotItem | null {
  const raw = name.trim();
  if (!raw) return null;
  const stripped = raw.replace(/^bot:/i, '');
  const low = stripped.toLowerCase();
  const exact = bots.find((b) => b.id === raw || b.id === stripped || b.slug.toLowerCase() === low);
  if (exact) return exact;
  const prefix = bots.filter((b) => b.id.startsWith(stripped) || b.slug.toLowerCase().startsWith(low));
  if (prefix.length === 1) return prefix[0];
  const byName = bots.filter((b) => b.name.trim().toLowerCase() === low);
  return byName.length === 1 ? byName[0] : null;
}

/** A bot's live session on a linked Mac (`away`): matches `name` against sessions on `away` with a
 *  `bot` tag, preferring the bot's current session, and never falling back to this Mac's bots.
 *  Returns the exact `Placed` object stored in `sessions` so `useSyncExternalStore` sees a
 *  referentially stable snapshot. */
export function remoteBotSession(sessions: SessionNames, name: string, away: string): Placed | null {
  const raw = name.trim();
  if (!raw || !away) return null;
  const stripped = raw.replace(/^bot:/i, '');
  const low = stripped.toLowerCase();
  const candidates: Placed[] = [];
  for (const hit of sessions.values()) {
    if (shortOf(hit.session.key) !== away || !hit.session.bot || hit.session.archived || hit.session.visitor) continue;
    candidates.push(hit);
  }
  const pick = (matches: Placed[]): Placed | null => {
    const current = matches.filter((m) => m.session.bot?.current);
    const pool = current.length > 0 ? current : matches;
    const ids = new Set(pool.map((m) => m.session.bot?.id));
    return ids.size === 1 ? pool[0] : null;
  };
  const exact = pick(
    candidates.filter((m) => {
      const b = m.session.bot!;
      return b.id === raw || b.id === stripped || b.slug.toLowerCase() === low;
    }),
  );
  if (exact) return exact;
  const prefix = pick(
    candidates.filter((m) => {
      const b = m.session.bot!;
      return b.id.startsWith(stripped) || b.slug.toLowerCase().startsWith(low);
    }),
  );
  if (prefix) return prefix;
  return pick(candidates.filter((m) => m.session.bot!.name.trim().toLowerCase() === low));
}
