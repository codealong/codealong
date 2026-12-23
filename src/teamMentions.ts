// Resolve names only inside the selected project, once per person, never by
// substring. Keep the original spelling in text and use member ids for delivery.
import { mine, people, personId } from './team';
import { yourCopy } from './teamBots';
import type { ProjectMember, TeamBot, TeamMessage, TeamView } from './types';

export function mentionPeople(view?: TeamView, direct?: string) {
  if (!view) return [];
  return people(view).filter((m) => !mine(view, m.id) && (!direct || m.id === personId(view, direct)));
}

/** What a bot is listed by among the people an @ names: its own kind of id, which never goes in a
 *  post's mentions, since only people are mentioned (the engine refuses anyone else). */
const BOT = 'bot:';
export const isBot = (id: string) => id.startsWith(BOT);

/** A bot the team may ask (engine sharing/network/botasks.rs), on the computer that says it. */
export interface MentionBot {
  id: string;
  name: string;
  emoji?: string;
  /** The computer it runs on, which answers; empty for a shared bot, whose copy of yours does. */
  computer: string;
  /** The bot as your team shares it: your own copy answers you, once you have one. */
  shared?: TeamBot;
}

/** The bots this room's team shares, as an @ names them: anyone can name one, and is answered by
 *  their own copy, whichever computer is online. */
export function sharedBots(view: TeamView | undefined, all: readonly TeamBot[]): MentionBot[] {
  return all.filter((b) => b.room === view?.room).map((b) => ({ id: b.id.slice(0, 32), name: b.name, emoji: b.emoji, computer: '', shared: b }));
}

/** The shared bots among those a message asks that you have no copy of: nothing would answer it. */
export function withoutCopy(asked: readonly MentionBot[]): TeamBot[] {
  return asked.flatMap((b) => (b.shared && !yourCopy(b.shared) ? [b.shared] : []));
}

/** The bots that online computers `from` (every one, if none given) say the team may ask, in
 *  their presence: a computer offline offers none, since nothing would answer. */
export function teamBots(view?: TeamView, from?: (computer: string) => boolean): MentionBot[] {
  if (!view) return [];
  return view.active.filter((a) => !from || from(a.member)).flatMap((a) =>
    (a.presence.bots ?? []).map((b) => ({id: b.id, name: b.name, emoji: b.emoji, computer: a.member})));
}

/** Bots as the people an @ names, for listing them alike as a name is typed. */
export function asMembers(bots: MentionBot[]): ProjectMember[] {
  return bots.map((b) => ({id: BOT + b.id, name: b.name, comment: false}));
}

/** Where `body` names each of `bots` with an @, as the engine reads it (sharing/network/botasks.rs
 *  `names`): by its whole name, any case, after the start, a space or an opening bracket or quote,
 *  and not run on into a longer word; never by its first word, as a teammate can be. Two bots of
 *  one name are both named. */
export function botSpans(body: string, bots: {id: string; name: string}[]) {
  const spans: {start: number; end: number; id: string}[] = [];
  if (!body.includes('@')) return spans;
  for (const token of body.matchAll(/(?:^|[\s([{"“‘])@/gu)) {
    const at = token.index + token[0].length;
    for (const b of bots) {
      const name = b.name.trim();
      const end = at + name.length;
      if (name && body.slice(at, end).toLowerCase() === name.toLowerCase() && !/^[\p{L}\p{M}\p{N}_@/-]|^\.[\p{L}\p{N}_]/u.test(body.slice(end))) {
        spans.push({start: at - 1, end, id: b.id});
      }
    }
  }
  return spans;
}

/** What a message names: the people it mentions (`ids`), by the rules a teammate is named by, and
 *  the bots it asks (`asked`), by theirs (`botSpans`), each apart, so a bot named as a teammate is
 *  takes no one's mention away. */
export function mentionsIn(body: string, people: ProjectMember[], bots: MentionBot[]) {
  const named = new Set(botSpans(body, bots).map((s) => s.id));
  return {ids: mentioned(body, people), asked: bots.filter((b) => named.has(b.id))};
}

function handles(members: ProjectMember[]) {
  const names = new Map<string, string | null>();
  const aliases = new Map<string, string | null>();
  for (const {id, name} of members) {
    const full = name.toLowerCase();
    names.set(full, names.has(full) ? null : id);
    const first = full.split(/\s/)[0];
    aliases.set(first, aliases.has(first) ? null : id);
  }
  // A full name takes precedence even when it is somebody else's first name.
  for (const [first, id] of aliases) if (!names.has(first)) names.set(first, id);
  return [...names].sort(([a], [b]) => b.length - a.length);
}

export function inlineMentions(body: string, members: ProjectMember[]) {
  const matches: {start: number; end: number; id: string}[] = [];
  if (!body.includes('@')) return matches;
  const names = handles(members);
  for (const token of body.matchAll(/(?:^|[\s([{"“‘])@/gu)) {
    const at = token.index + token[0].length;
    const tail = body.slice(at, at + 64).toLowerCase();
    const name = names.find(([key]) => tail.startsWith(key) && !/^[\p{L}\p{M}\p{N}_@/-]|^\.[\p{L}\p{N}_]/u.test(tail.slice(key.length)));
    if (name?.[1]) matches.push({start: at - 1, end: at + name[0].length, id: name[1]});
  }
  return matches;
}

export function mentioned(body: string, members: ProjectMember[]) {
  return [...new Set(inlineMentions(body, members).map((m) => m.id))];
}

// Preserve line breaks, indentation and punctuation following a mention.
export function completeName(body: string, start: number, caret: number, name: string) {
  const suffix = body.slice(caret);
  const space = !suffix || !/^[\s.,!?:;)]/u.test(suffix);
  const prefix = body.slice(0, start) + name + (space ? ' ' : '');
  return {text: prefix + suffix, caret: prefix.length + Number(suffix.startsWith(' '))};
}

export function completing(body: string, caret: number, members: ProjectMember[]) {
  if (caret < 0 || !members.length) return;
  const word = /(?:^|[\s([{"“‘])@([\p{L}\p{M}\p{N}_.-]*)$/u.exec(body.slice(0, caret));
  if (!word || /^[\p{L}\p{N}_.-]/u.test(body.slice(caret))) return;
  const prefix = word[1].toLowerCase();
  const options = members.filter((m) => m.name.toLowerCase().startsWith(prefix));
  if (!options.length) return;
  options.sort((a, b) => Number(b.name.toLowerCase() === prefix) - Number(a.name.toLowerCase() === prefix));
  const start = caret - word[1].length;
  return {options, start, whole: mentioned('@' + prefix, members).length > 0};
}

/** How a bot's answer's anchor starts (engine sharing/network/botasks.rs `ANSWER`): then the bot's
 *  id as the team knows it, and its name. */
const ANSWER = 'codealong.bot/1/';

/** The bot whose answer a message is, by its anchor; none for anyone's own message. */
export function botAnswer(m: TeamMessage): {id: string; name: string} | null {
  const rest = m.post.anchor?.startsWith(ANSWER) ? m.post.anchor.slice(ANSWER.length) : null;
  const cut = rest?.indexOf('/') ?? -1;
  return rest && cut > 0 && rest.length > cut + 1 ? {id: rest.slice(0, cut), name: rest.slice(cut + 1)} : null;
}

/** Each view's bots, worked out once: every message drawn asks (`MentionText`), and a view is
 *  read again as a whole, so one is never out of date. */
const known = new WeakMap<TeamView, { shared: readonly TeamBot[]; found: ProjectMember[] }>();

/** Every bot a room's messages can name: those offered now or shared, and those that have answered
 *  there. */
export function knownBots(view: TeamView, shared: readonly TeamBot[] = []): ProjectMember[] {
  const kept = known.get(view);
  if (kept?.shared === shared) return kept.found;
  const answered = view.messages.flatMap((m) => {
    const b = botAnswer(m);
    return b ? [{id: b.id, name: b.name, computer: m.author}] : [];
  });
  const all = [...sharedBots(view, shared), ...teamBots(view), ...answered];
  const found = asMembers(all.filter((b, i) => all.findIndex((x) => x.id === b.id) === i));
  known.set(view, { shared, found });
  return found;
}
