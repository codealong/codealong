// Leading `@` bot mentions for the quick panel (quickBots.ts, ui/useQuickMentions.ts):
// typing `@` at the start of the input lists sendable non-archived bots (local and linked, active
// or stand-in) for Tab/Enter completion; once a bot handle (`@<slug>`) is followed by whitespace
// and a prompt, `⏎` sends the stripped prompt straight to that bot without waiting for Jev.

import { deviceLabel, replyUnavailable, shortOf } from './devices';
import { queryWords, titleMarks } from './quick';
import { availableBots, bareBotId, botDevice, botSession, canSendBot, handOffRow, projectDefaultBot, type BotRow } from './quickBots';
import type { Board, BotItem, DeviceView, DevicesView, Lane, Session } from './types';

/** An `@<query>` mention currently being typed at the start of the quick panel's input. */
export interface BotMention {
  /** Index of `@` in `text`. */
  start: number;
  /** End index of the `@<query>` token in `text`. */
  end: number;
  /** Characters typed after `@` (with any optional leading `bot:` stripped). */
  query: string;
}

/** A resolved leading `@<handle>` mention with the prompt text that follows it. */
export interface ResolvedBotMention {
  bot: BotItem;
  session: { lane: Lane; session: Session } | null;
  device: DeviceView | null;
  /** The text after `@<handle>`, trimmed of leading whitespace. */
  prompt: string;
}

/** Matches a leading `@<token>` at the start of `text`, returning the token range and raw handle. */
function leadingAtToken(text: string): { start: number; end: number; raw: string } | null {
  const m = /^(\s*)@([^\s]*)/.exec(text);
  if (!m) return null;
  const start = m[1].length;
  const raw = m[2];
  return { start, end: start + 1 + raw.length, raw };
}

/** Detects a leading `@` bot mention currently being typed when `caret` sits inside or at the end
 *  of the `@<token>` (before any trailing whitespace). */
export function botMentionAt(text: string, caret: number): BotMention | null {
  const tok = leadingAtToken(text);
  if (!tok) return null;
  if (caret < tok.start + 1 || caret > tok.end) return null;
  const query = tok.raw.toLowerCase().startsWith('bot:') ? tok.raw.slice(4) : tok.raw;
  return { start: tok.start, end: tok.end, query };
}

function deviceSlug(bot: Pick<BotItem, 'id'>, devices: DevicesView | null | undefined): string {
  const dev = botDevice(bot, devices);
  return dev ? deviceLabel(dev.name).toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') : '';
}

function deviceToken(bot: Pick<BotItem, 'id' | 'slug'>, bots: readonly BotItem[], devices: DevicesView | null | undefined): string {
  const short = shortOf(bot.id);
  if (!short) return 'here';
  const base = deviceSlug(bot, devices);
  if (!base || base === 'here') return short;
  const slug = bot.slug.toLowerCase();
  const sameLabel = bots.some((other) => {
    const oShort = shortOf(other.id);
    return !!oShort && oShort !== short && other.slug.toLowerCase() === slug && deviceSlug(other, devices) === base;
  });
  return sameLabel ? short : base;
}

/** Unique mention handle for `bot` among `bots`: plain `<slug>` when unique, or `<device>/<slug>`
 *  (`here/release`, `mac-mini/release`, or `<short>/release` when two devices share a label) when
 *  multiple machines have a bot with the same slug. */
export function botMentionHandle(bot: Pick<BotItem, 'id' | 'slug'>, bots: readonly BotItem[], devices: DevicesView | null | undefined): string {
  const slug = bot.slug.toLowerCase();
  const shared = bots.filter((b) => b.slug.toLowerCase() === slug).length > 1;
  return shared ? `${deviceToken(bot, bots, devices)}/${bot.slug}` : bot.slug;
}

/** Replaces the leading `@<query>` with `@<handle> ` (preserving any text after the token). */
export function completedBotMention(text: string, mention: BotMention, bot: Pick<BotItem, 'slug'>, handle?: string): { text: string; caret: number } {
  const before = text.slice(0, mention.start);
  const after = text.slice(mention.end);
  const insert = `@${handle ?? bot.slug}`;
  const hasSpace = /^\s/.test(after);
  const next = `${before}${insert}${hasSpace ? '' : ' '}${after}`;
  const caret = before.length + insert.length + 1;
  return { text: next, caret };
}

/** All bots in `bots` matching a device-qualified handle (`here/slug`, `mac-mini/slug`,
 *  `<short>/slug`, `<short>:slug`). */
function qualifiedHandleMatches(handle: string, bots: readonly BotItem[], devices: DevicesView | null | undefined): BotItem[] {
  return bots.filter((b) => {
    const slug = b.slug.toLowerCase();
    const qualified = botMentionHandle(b, bots, devices).toLowerCase();
    if (qualified === handle) return true;
    const short = shortOf(b.id)?.toLowerCase() ?? 'here';
    const label = short === 'here' ? 'here' : deviceSlug(b, devices);
    return handle === `${short}/${slug}` || handle === `${short}:${slug}` || (!!label && (handle === `${label}/${slug}` || handle === `${label}:${slug}`));
  });
}

/** Matches a completed leading `@<handle>` (followed by whitespace) against `bots` by device-
 *  qualified handle (`<device>/<slug>`), unique slug (`<slug>` or `bot:<slug>`), or unambiguous
 *  single-word name. Never silently resolves a bare slug shared by multiple machines. */
export function resolvedBotMention(
  text: string,
  bots: readonly BotItem[],
  lanes: readonly Lane[],
  devices: DevicesView | null | undefined,
): ResolvedBotMention | null {
  const tok = leadingAtToken(text);
  if (!tok || !tok.raw) return null;
  const rest = text.slice(tok.end);
  if (!/^\s/.test(rest)) return null;
  const handle = (tok.raw.toLowerCase().startsWith('bot:') ? tok.raw.slice(4) : tok.raw).toLowerCase();
  if (!handle) return null;
  let bot: BotItem | null = null;
  if (handle.includes('/') || handle.includes(':')) {
    const hits = qualifiedHandleMatches(handle, bots, devices);
    if (hits.length === 1) bot = hits[0];
  } else {
    const bySlug = bots.filter((b) => b.slug.toLowerCase() === handle);
    if (bySlug.length === 1) bot = bySlug[0];
    else if (bySlug.length === 0) {
      const byName = bots.filter((b) => b.name.trim().toLowerCase() === handle);
      if (byName.length === 1) bot = byName[0];
    }
  }
  if (!bot) return null;
  return {
    bot,
    session: botSession(bot, lanes),
    device: botDevice(bot, devices),
    prompt: rest.replace(/^\s+/, ''),
  };
}

/** All non-archived bots known to this window (local bots plus linked Macs' cached bots, even when
 *  a linked Mac is currently offline or has remote control turned off), deduplicated by bare id. */
export function knownBotsFor(board: Pick<Board, 'bots'> | null | undefined, devices: DevicesView | null | undefined): BotItem[] {
  const out: BotItem[] = [];
  const seen = new Set<string>();
  const add = (bot: BotItem) => {
    if (bot.archivedAt != null) return;
    const bare = bareBotId(bot.id);
    if (!bare || seen.has(bare)) return;
    seen.add(bare);
    out.push(bot);
  };
  for (const b of board?.bots ?? []) add(b);
  if (devices?.enabled) {
    for (const b of devices.bots ?? []) {
      if (shortOf(b.id)) add(b);
    }
  }
  return out;
}

/** Sendable non-archived bots reachable from this window. */
export function sendableBotsFor(board: Pick<Board, 'bots'> | null | undefined, devices: DevicesView | null | undefined): BotItem[] {
  return availableBots(board, devices).filter((b) => canSendBot(b, devices));
}

/** Builds a disabled quick-panel row when a completed `@<handle> <prompt>` names a known bot that
 *  cannot currently be sent to (ambiguous shared slug across machines, or a linked Mac that is
 *  offline / locked / lacks delegation), so Enter never falls through to a different bot or starts
 *  a new session. Returns `null` when the handle matches no known bot (routes as ordinary text). */
export function blockedMentionRow(
  text: string,
  knownBots: readonly BotItem[],
  lanes: readonly Lane[],
  devices: DevicesView | null | undefined,
): BotRow | null {
  const tok = leadingAtToken(text);
  if (!tok || !tok.raw) return null;
  const rest = text.slice(tok.end);
  if (!/^\s/.test(rest)) return null;
  const handle = (tok.raw.toLowerCase().startsWith('bot:') ? tok.raw.slice(4) : tok.raw).toLowerCase();
  if (!handle) return null;

  const matched = resolvedBotMention(text, knownBots, lanes, devices);
  if (matched) {
    if (canSendBot(matched.bot, devices)) return null;
    const dev = botDevice(matched.bot, devices);
    const reason = replyUnavailable(dev, true) ?? `${matched.bot.name} can’t be reached from here right now.`;
    return {
      ...handOffRow(matched.bot, lanes, devices),
      key: `bot-mention-blocked:${matched.bot.id}`,
      mentionBlocked: reason,
    };
  }

  const colliding =
    handle.includes('/') || handle.includes(':')
      ? qualifiedHandleMatches(handle, knownBots, devices)
      : (() => {
          const bySlug = knownBots.filter((b) => b.slug.toLowerCase() === handle);
          return bySlug.length > 1 ? bySlug : knownBots.filter((b) => b.name.trim().toLowerCase() === handle);
        })();
  if (colliding.length <= 1) return null;
  const options = colliding.map((b) => `@${botMentionHandle(b, knownBots, devices)}`);
  const list = options.length === 2 ? `${options[0]} or ${options[1]}` : options.join(', ');
  return {
    ...handOffRow(colliding[0], lanes, devices),
    key: `bot-mention-blocked:${handle}`,
    session: null,
    device: null,
    mentionBlockedTitle: `Pick which @${handle} bot`,
    mentionBlocked: `More than one machine has @${handle} — use ${list}.`,
  };
}

function mentionScore(bot: BotItem, handle: string, query: string, defaultBare: string | null, project: string, device: DeviceView | null): number {
  const q = query.toLowerCase();
  const h = handle.toLowerCase();
  const slug = bot.slug.toLowerCase();
  const name = bot.name.toLowerCase();
  let score = 0;
  if (q && (h === q || slug === q || name === q)) score += 100;
  else if (q && (h.startsWith(q) || slug.startsWith(q) || name.startsWith(q))) score += 50;
  if (defaultBare && bareBotId(bot.id) === defaultBare) score += 20;
  if (bot.project && bot.project.toLowerCase() === project.toLowerCase()) score += 10;
  if (!device) score += 5;
  return score;
}

/** Matching bot rows for `@<query>` autocomplete, ordered by exact/prefix match, project default,
 *  current project, local first, then name. */
export function mentionBotRows(
  board: Pick<Board, 'projects' | 'bots'> | null | undefined,
  devices: DevicesView | null | undefined,
  lanes: readonly Lane[],
  project: string,
  query: string,
  limit = 10,
): BotRow[] {
  const bots = sendableBotsFor(board, devices);
  if (bots.length === 0) return [];
  const known = knownBotsFor(board, devices);
  const defaultBot = projectDefaultBot(board, devices, project);
  const defaultBare = defaultBot ? bareBotId(defaultBot.id) : null;
  const q = query.trim().toLowerCase();
  const words = queryWords(query);
  const matched = bots
    .map((bot) => {
      const device = botDevice(bot, devices);
      const handle = botMentionHandle(bot, known, devices);
      const hay = [handle, bot.name, bot.slug, `bot:${bot.slug}`, bot.takes ?? '', bot.project ?? '', device ? deviceLabel(device.name) : ''].join('\n').toLowerCase();
      const ok = !q || handle.toLowerCase().includes(q) || bot.slug.toLowerCase().includes(q) || bot.name.toLowerCase().includes(q) || hay.includes(q);
      return { bot, device, handle, ok, score: mentionScore(bot, handle, q, defaultBare, project, device) };
    })
    .filter((x) => x.ok);
  matched.sort((a, b) => b.score - a.score || a.bot.name.localeCompare(b.bot.name));
  return matched.slice(0, limit).map(({ bot, device, handle }) => ({
    kind: 'bot',
    key: `mention:${bot.id}`,
    group: 'mention',
    bot,
    session: botSession(bot, lanes),
    device,
    marks: words.length > 0 ? titleMarks(bot.name, words) : [],
    mentionHandle: handle,
  }));
}

/** The row for a resolved `@<slug> <prompt>` mention: the bot named, which is who it goes to rather
 *  than someone it could, so it's under Bots, as it was while its name was being typed. */
export function mentionedHandOffRow(resolved: ResolvedBotMention, lanes: readonly Lane[], devices: DevicesView | null | undefined, shots = 0, hasAttachment = false): BotRow {
  return {
    ...handOffRow(resolved.bot, lanes, devices, { shots }),
    key: `bot-mention:${resolved.bot.id}`,
    group: 'bots',
    mentionPrompt: resolved.prompt,
    ...(hasAttachment ? { hasAttachment: true } : {}),
  };
}
