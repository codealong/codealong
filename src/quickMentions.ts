// Leading `@` bot mentions for the quick panel (quickBots.ts, ui/useQuickMentions.ts):
// typing `@` at the start of the input lists sendable non-archived bots (local and linked, active
// or stand-in) for Tab/Enter completion; once a bot handle (`@<slug>`) is followed by whitespace
// and a prompt, `⏎` sends the stripped prompt straight to that bot without waiting for Jev.

import { deviceLabel } from './devices';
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

/** Replaces the leading `@<query>` with `@<slug> ` (preserving any text after the token). */
export function completedBotMention(text: string, mention: BotMention, bot: Pick<BotItem, 'slug'>): { text: string; caret: number } {
  const before = text.slice(0, mention.start);
  const after = text.slice(mention.end);
  const insert = `@${bot.slug}`;
  const hasSpace = /^\s/.test(after);
  const next = `${before}${insert}${hasSpace ? '' : ' '}${after}`;
  const caret = before.length + insert.length + 1;
  return { text: next, caret };
}

/** Matches a completed leading `@<handle>` (followed by whitespace) against `bots` by slug,
 *  `bot:<slug>`, or unambiguous single-word name, returning the target bot and remaining prompt. */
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
  const bySlug = bots.find((b) => b.slug.toLowerCase() === handle);
  const byName = !bySlug ? bots.filter((b) => b.name.trim().toLowerCase() === handle) : [];
  const bot = bySlug ?? (byName.length === 1 ? byName[0] : null);
  if (!bot) return null;
  return {
    bot,
    session: botSession(bot, lanes),
    device: botDevice(bot, devices),
    prompt: rest.replace(/^\s+/, ''),
  };
}

/** Sendable non-archived bots reachable from this window. */
export function sendableBotsFor(board: Pick<Board, 'bots'> | null | undefined, devices: DevicesView | null | undefined): BotItem[] {
  return availableBots(board, devices).filter((b) => canSendBot(b, devices));
}

function mentionScore(bot: BotItem, query: string, defaultBare: string | null, project: string, device: DeviceView | null): number {
  const q = query.toLowerCase();
  const slug = bot.slug.toLowerCase();
  const name = bot.name.toLowerCase();
  let score = 0;
  if (q && (slug === q || name === q)) score += 100;
  else if (q && (slug.startsWith(q) || name.startsWith(q))) score += 50;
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
  const defaultBot = projectDefaultBot(board, devices, project);
  const defaultBare = defaultBot ? bareBotId(defaultBot.id) : null;
  const q = query.trim().toLowerCase();
  const words = queryWords(query);
  const matched = bots
    .map((bot) => {
      const device = botDevice(bot, devices);
      const hay = [bot.name, bot.slug, `bot:${bot.slug}`, bot.takes ?? '', bot.project ?? '', device ? deviceLabel(device.name) : ''].join('\n').toLowerCase();
      const ok = !q || bot.slug.toLowerCase().includes(q) || bot.name.toLowerCase().includes(q) || hay.includes(q);
      return { bot, device, ok, score: mentionScore(bot, q, defaultBare, project, device) };
    })
    .filter((x) => x.ok);
  matched.sort((a, b) => b.score - a.score || a.bot.name.localeCompare(b.bot.name));
  return matched.slice(0, limit).map(({ bot, device }) => ({
    kind: 'bot',
    key: `mention:${bot.id}`,
    group: 'mention',
    bot,
    session: botSession(bot, lanes),
    device,
    marks: words.length > 0 ? titleMarks(bot.name, words) : [],
  }));
}

/** Builds the leading `Hand to <Bot>` row for a resolved `@<slug> <prompt>` mention. */
export function mentionedHandOffRow(resolved: ResolvedBotMention, lanes: readonly Lane[], devices: DevicesView | null | undefined, shots = 0, hasAttachment = false): BotRow {
  return {
    ...handOffRow(resolved.bot, lanes, devices, { shots }),
    key: `bot-mention:${resolved.bot.id}`,
    mentionPrompt: resolved.prompt,
    ...(hasAttachment ? { hasAttachment: true } : {}),
  };
}
