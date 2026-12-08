// A bot's conversation in the windows (the engine's bots/voice.rs): what you wrote to it, its
// replies, what it said by itself, notes of the turns something else woke it for, and where
// another of its sessions took over, which its panel shows in place of its session's record.
// Turns that said nothing to you fold together (`botRows`); the session's record is a step away
// (`showBotSession`), through its menu's Show the session or a turn's In the session.

import { useSyncExternalStore } from 'react';
import { codealongNameOf, botLink, scheduleLink, sessionLink, todoLink } from './codealongLinks';
import { heldBack, listedStatus } from './lanes';
import { plainOf } from './threadFind';
import type { BotConversation, BotEntry, Session, TranscriptItem } from './types';

/** How many of its entries a read brings, and each read further back. */
export const BOT_PAGE = 120;

/** A row of a bot's conversation as its panel shows it. */
export type BotRow =
  | { kind: 'you'; entry: BotEntry }
  /** A reply, a post, or a turn that failed: what it says to you. */
  | { kind: 'said'; entry: BotEntry }
  /** Turns in a row that said nothing to you, folded into one line. */
  | { kind: 'quiet'; entries: BotEntry[] }
  /** A question it asked you, and what you answered: the first you wrote after it, none yet; or,
   *  asked again before you answered, `superseded`, which takes no answer (bots/mod.rs `answer_in`). */
  | { kind: 'ask'; entry: BotEntry; answered: string | null; superseded: boolean }
  | { kind: 'took-over'; entry: BotEntry };

/** Whether `e` says nothing to you: a turn something else woke it for that didn't fail (what it
 *  posted shows as its own entries), or a reply of no words of its own that didn't fail. */
export function isQuiet(e: BotEntry): boolean {
  if (e.failed) return false;
  return e.kind === 'turn' || (e.kind === 'reply' && !e.text?.trim());
}

/** The rows `entries` show as, oldest first: quiet turns in a row are one row. */
export function botRows(entries: readonly BotEntry[]): BotRow[] {
  const rows: BotRow[] = [];
  for (const [i, entry] of entries.entries()) {
    if (entry.kind === 'ask') {
      const next = entries.slice(i + 1).find((e) => e.kind === 'you' || e.kind === 'ask');
      rows.push({ kind: 'ask', entry, answered: next?.kind === 'you' ? (next.text ?? '') : null, superseded: next?.kind === 'ask' });
      continue;
    }
    if (isQuiet(entry)) {
      const last = rows[rows.length - 1];
      if (last?.kind === 'quiet') last.entries.push(entry);
      else rows.push({ kind: 'quiet', entries: [entry] });
    } else if (entry.kind === 'you') rows.push({ kind: 'you', entry });
    else if (entry.kind === 'took-over') rows.push({ kind: 'took-over', entry });
    else rows.push({ kind: 'said', entry });
  }
  return rows;
}

/** The replies a bot's conversation has of its session's record, by their words as the record has
 *  them (voice.rs `closing` takes a reply's from the turn's last words), each with when its turn
 *  ran: the record marks what it says only where it said it then (SessionThread.tsx `toYou`). */
export type ToYou = ReadonlyMap<string, readonly (readonly [number, number])[]>;

/** Its replies of session `key`, or of a copy of it that goes on as the same session of its bot
 *  (`n`, which a moved or resumed copy keeps, whose record has what came before), as voice.rs
 *  `same_session` matches them. */
export function toYouIn(entries: readonly BotEntry[], key: string, n: number): ToYou {
  const out = new Map<string, [number, number][]>();
  for (const e of entries) {
    const words = e.text?.trim();
    if (e.kind !== 'reply' || !words || !(e.session === key || (n > 0 && e.n === n))) continue;
    out.set(words, [...(out.get(words) ?? []), [e.from ?? e.at, e.to ?? e.at]]);
  }
  return out;
}

/** A record's times and a reply's turn agree to the second (a record without a time goes by the
 *  one before it). */
const TO_YOU_SLACK = 1000;

/** Whether `it` is a reply of the agent's that its bot's conversation has: its words, said while
 *  that reply's turn ran, not the same words at the end of a turn that said nothing to you. */
export function saidToYou(toYou: ToYou | undefined, it: Pick<TranscriptItem, 'kind' | 'text' | 'at'>): boolean {
  if (it.kind !== 'agent' || !toYou) return false;
  return (toYou.get(it.text.trim()) ?? []).some(([from, to]) => it.at >= from - TO_YOU_SLACK && it.at <= to + TO_YOU_SLACK);
}

/** What you wrote that no reply has answered yet, as the engine counts it (voice.rs `look`):
 *  what you sent after the last a reply heard. */
export function unanswered(entries: readonly BotEntry[]): BotEntry[] {
  const heard = Math.max(-Infinity, ...entries.map((e) => e.heard ?? -Infinity));
  return entries.filter((e) => e.kind === 'you' && e.at > heard);
}

/** How long before what you wrote shows as its turn's prompt it may have been noted (voice.rs
 *  `SLACK_MS`): it's noted as it's sent. */
const SLACK_MS = 2_000;

/** Whether session `s`'s turn now answers what you wrote: it's at work, something you wrote is
 *  unanswered, and its turn began once the first of that was sent. What you wrote while another
 *  turn went on (a schedule's) waits for that turn to end, and that turn isn't its reply. */
export function answersYou(entries: readonly BotEntry[], s: Pick<Session, 'status' | 'lastPromptAt'>): boolean {
  const first = unanswered(entries)[0];
  return s.status === 'working' && !!first && s.lastPromptAt != null && s.lastPromptAt >= first.at - SLACK_MS;
}

/** What a window has read of a bot's conversation: a run of its entries, from the `start`th. */
export type BotShown = BotConversation & { bot: string };

/** What's read with its last page read again (`tail`, as it's added to): what was read before it
 *  kept, the tail in place of what it covers. A tail past what was read (more was added than a page
 *  since) is read alone, as is another bot's. */
export function withTail(shown: BotShown | null, bot: string, tail: BotConversation): BotShown {
  if (!shown || shown.bot !== bot || tail.start < shown.start || tail.start > shown.start + shown.entries.length) return { bot, ...tail };
  return { bot, start: shown.start, entries: [...shown.entries.slice(0, tail.start - shown.start), ...tail.entries] };
}

/** What's read with the page before it (`page`, read from `shown.start` back): ahead of it, when it
 *  ends where what's read starts. */
export function withEarlier(shown: BotShown, page: BotConversation): BotShown {
  if (page.start + page.entries.length !== shown.start) return shown;
  return { ...shown, start: page.start, entries: [...page.entries, ...shown.entries] };
}

/** Whether `s` waits on you for something, as the board lists it: it asks you, wants an approval
 *  or ended in an error, and isn't held back (snoozed, set aside for its side conversation, its
 *  reply being read: lanes.ts `heldBack`, `listedStatus`). */
export function pillWaits(s: Pick<Session, 'status' | 'snoozedUntil' | 'aside' | 'reading'>): boolean {
  const status = listedStatus(s);
  return !heldBack(s) && (status === 'needs' || status === 'error');
}

/** The sessions a bot's session started (`Lineage.to`: its helpers, and what it started as yours)
 *  that its header shows as pills: those at work, as the board lists them (one set aside is), or
 *  waiting on you, the waiting ones first, the latest started first within each. What's done, or
 *  held back from what waits on you, is in its conversation and the list. */
export function botPillsOf<K extends { session: Session }>(kin: readonly K[]): K[] {
  const started = (s: Session) => s.startedAt ?? s.lastPromptAt ?? 0;
  return kin
    .filter((k) => !k.session.archived && (listedStatus(k.session) === 'working' || pillWaits(k.session)))
    .sort((a, b) => Number(pillWaits(b.session)) - Number(pillWaits(a.session)) || started(b.session) - started(a.session));
}

/** What's suggested you answer a session that waits on you (`Session.suggestions`, from Jev or a
 *  session that ran `codealong session suggest`), and who suggested it (null: not said): the pick
 *  for the question its excerpt asks (the first it asked; the picks come in their questions'
 *  alphabetical order), else the first question's, with why; or its likeliest reply, with its note. */
export function suggestedAnswer(s: Pick<Session, 'suggestions' | 'excerpt'>): { pick: string; why: string | null; by: string | null } | null {
  const sug = s.suggestions;
  if (!sug) return null;
  const by = sug.byTitle ?? null;
  const picks = Object.entries(sug.picks ?? {}).filter(([, l]) => l.length > 0);
  const asked = (s.excerpt ?? '').trim().replace(/…$/, '');
  const shown = picks.find(([q]) => q.trim() === asked) ?? picks.find(([q]) => !!asked && (q.trim().startsWith(asked) || asked.startsWith(q.trim()))) ?? picks[0];
  if (shown) return { pick: shown[1].join(', '), why: sug.why?.[shown[0]] ?? null, by };
  const reply = sug.replies.find((r) => r.trim());
  return reply ? { pick: reply, why: sug.note ?? null, by } : null;
}

/** What a post is about (`Entry.about`: keys, ids or links), as bare links its Markdown shows as
 *  chips: a session, todo, schedule or bot by its link, a PR by its address. What's none of
 *  those is left out. */
export function aboutText(about: readonly string[] | null | undefined): string {
  const links = (about ?? []).map((a) => {
    const it = a.trim();
    if (/^(codealong|https?):\/\//i.test(it)) return it;
    const named = codealongNameOf(it);
    if (!named) return null;
    if (named.kind === 'session') return sessionLink(named.name);
    if (named.kind === 'todo') return todoLink(named.id);
    if (named.kind === 'schedule') return scheduleLink(named.id);
    return botLink(named.name);
  });
  return links.filter((l): l is string => !!l).join(' ');
}

/** What a bot's panel shows: its conversation, or its session's record, by the session's key, and
 *  in the record, the words to find (ThreadFind.tsx), from a turn's In the session: its last words,
 *  which its record has. Back to the conversation when another session takes over, whose key is
 *  another. The same wherever the window shows the session. */
export type BotView = { session: false } | { session: true; find: FindWords | null };

/** Words to find in a session's record, asked for the `n`th time (ThreadFind.tsx `FindAsk`). */
export interface FindWords {
  words: string;
  n: number;
}

const CONVERSATION: BotView = { session: false };
const views = new Map<string, BotView>();
const listeners = new Set<() => void>();
const emit = () => {
  for (const l of listeners) l();
};

export function botViewOf(key: string): BotView {
  return views.get(key) ?? CONVERSATION;
}

let finds = 0;

/** Shows session `key`'s record in its bot's panel, finding `words` in it where there are some. */
export function showBotSession(key: string, words: string | null = null): void {
  views.set(key, { session: true, find: words ? { words, n: ++finds } : null });
  emit();
}

/** Shows session `key`'s record in its bot's panel, finding what a search found it by (the main
 *  window's, the quick panel's). The same ask again changes nothing. */
export function showBotSessionFind(key: string, find: FindWords): void {
  const was = botViewOf(key);
  if (was.session && was.find?.words === find.words && was.find.n === find.n) return;
  views.set(key, { session: true, find });
  emit();
}

/** The words a find lands on a turn by in its session's record: the start of its last words, as
 *  they read once their Markdown is drawn. */
export function landingWords(text: string | null | undefined): string | null {
  const line = (text ?? '').split('\n').find((l) => l.trim()) ?? '';
  const plain = plainOf(line.replace(/^\s*(?:[-+*]|\d+\.)\s+/, '')).trim();
  const words = plain.split(/\s+/).filter(Boolean).slice(0, 8).join(' ');
  return words || null;
}

/** Shows the bot's conversation again in place of its session's record. */
export function showBotConversation(key: string): void {
  views.delete(key);
  emit();
}

/** Back from session `key`'s record to its bot's conversation, as Esc and ⌃- go back from it
 *  (mainKeys.ts, useBoardHistory.ts): whether it was showing the record. */
export function backToConversation(key: string | null | undefined): boolean {
  if (!key || !botViewOf(key).session) return false;
  showBotConversation(key);
  return true;
}

export function useBotView(key: string): BotView {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => botViewOf(key),
  );
}
