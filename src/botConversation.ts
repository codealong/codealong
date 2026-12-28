// A bot's conversation in the windows (the engine's bots/voice.rs): what you wrote to it, its
// replies, what it said by itself, notes of the turns something else woke it for, and where
// another of its sessions took over, which its panel shows in place of its session's record.
// Turns that said nothing to you fold together (`botRows`); the session's record is a step away
// (`showBotSession`), through its menu's Show the session or a turn's In the session.

import { useEffect, useState, useSyncExternalStore } from 'react';
import { SLACK_MS as CLOCK_SLACK_MS, type Ahead } from './aheadModel';
import { botStepId, type Found } from './inRecord';
import { saidOnCall } from './listening';
import { codealongNameOf, botLink, scheduleLink, sessionLink, todoLink } from './codealongLinks';
import { shortOf } from './devices';
import { onDraftChange, readAnswers, readDraft } from './drafts';
import { plainOf } from './threadFind';
import type { BotAsk, BotConversation, BotEntry, BotHanded, BotItem, Question, Session, TranscriptItem } from './types';

/** How many of its entries a read brings, and each read further back. */
export const BOT_PAGE = 120;

/** A bot ask row's lifecycle state in the conversation. */
export type BotAskStatus = 'open' | 'answered' | 'dismissed' | 'superseded';

/** A row of a bot's conversation as its panel shows it. */
export type BotRow =
  | { kind: 'you'; entry: BotEntry; asked?: Question[] }
  /** A reply, a post, or a turn that failed: what it says to you. */
  | { kind: 'said'; entry: BotEntry }
  /** Turns in a row that said nothing to you, folded into one line. */
  | { kind: 'quiet'; entries: BotEntry[] }
  /** What it said on the way through a turn of yours, in a row, folded into one line (voice.rs
   *  `along`): its answers to what you sent into the turn show as said. */
  | { kind: 'updates'; entries: BotEntry[] }
  /** Files it put in front of you, where it did, whatever the entry that has them folds into:
   *  `alone` where that's folded away, so nothing under them says when they came. */
  | { kind: 'files'; entry: BotEntry; handed: BotHanded; alone: boolean }
  /** An ask in the conversation: open (pointer to the docked tray), answered with your picks,
   *  dismissed, or (for legacy pre-id asks only) superseded by a later legacy ask. */
  | {
      kind: 'ask';
      entry: BotEntry;
      ask: BotAsk;
      status: BotAskStatus;
      answered: string | null;
      answers?: Record<string, string[]>;
      answeredAt?: number;
      dismissReason?: string;
      superseded: boolean;
    }
  | { kind: 'took-over'; entry: BotEntry };

/** Stable key addressing an ask across the tray, conversation pointers, and drafts. */
export function askKeyOf(a: { id?: string | null; at: number }): string {
  return a.id?.trim() ? a.id.trim() : `at:${a.at}`;
}

/** Normalized `BotAsk` view of a `kind: 'ask'` conversation entry (wrapping legacy `text` + `choices`). */
export function askFromEntry(entry: BotEntry): BotAsk {
  if (entry.questions?.length) {
    return {
      ...(entry.id ? { id: entry.id } : {}),
      at: entry.at,
      ...(entry.title ? { title: entry.title } : {}),
      ...(entry.text ? { text: entry.text } : {}),
      questions: entry.questions,
      ...(entry.about?.length ? { about: entry.about } : {}),
      ...(entry.merge ? { merge: entry.merge } : {}),
      ...(entry.archive ? { archive: entry.archive } : {}),
    };
  }
  const options = (entry.choices ?? []).map((label) => ({ label, description: null }));
  return {
    ...(entry.id ? { id: entry.id } : {}),
    at: entry.at,
    ...(entry.title ? { title: entry.title } : {}),
    questions: [{ question: entry.text ?? '', header: null, options, multiSelect: false, form: null }],
    ...(entry.about?.length ? { about: entry.about } : {}),
  };
}

/** Short headline for an ask: its title, else its first question, else its context text. */
export function askHeadlineOf(ask: { title?: string | null; text?: string | null; questions?: readonly Question[] | null }): string {
  const title = ask.title?.trim();
  if (title) return title;
  const first = ask.questions?.[0]?.question?.trim();
  if (first) return first;
  return ask.text?.trim() ?? '';
}

/** LocalStorage draft key keeping in-progress picks for one bot ask across switches and windows. */
export function botAskDraftKey(botId: string, askKey: string): string {
  return `botask:${botId}:${askKey}`;
}

/** Questions of `ask` that currently have a saved local draft pick or typed own answer. */
export function draftedQuestions(botId: string, ask: Pick<BotAsk, 'id' | 'at' | 'questions'>): Set<string> {
  const key = askKeyOf(ask);
  const kept = readAnswers(readDraft(botAskDraftKey(botId, key)), key);
  const done = new Set<string>();
  if (!kept) return done;
  for (const q of ask.questions) {
    const picked = (kept.picks[q.question] ?? []).filter((l) => q.options.some((o) => o.label === l));
    const typed = (kept.own[q.question] ?? '').trim();
    if (picked.length > 0 || typed.length > 0) done.add(q.question);
  }
  return done;
}

/** Re-renders when any of `askKeys`' local drafts change in this window or another. */
export function useBotAskDrafts(botId: string, askKeys: readonly string[]): number {
  const [tick, setTick] = useState(0);
  const sig = askKeys.join('\n');
  useEffect(() => {
    if (!sig) return;
    const keys = sig.split('\n');
    const offs = keys.map((k) => onDraftChange(botAskDraftKey(botId, k), () => setTick((t) => t + 1)));
    return () => offs.forEach((off) => off());
  }, [botId, sig]);
  return tick;
}

/** Whether `e` says nothing to you: a turn something else woke it for that didn't fail (what it
 *  posted shows as its own entries), or a reply of no words of its own that didn't fail. */
export function isQuiet(e: BotEntry): boolean {
  if (e.failed) return false;
  return e.kind === 'turn' || (e.kind === 'reply' && !e.text?.trim());
}

/** Resolves an ask entry's status against the entries that followed it. */
function askState(entry: BotEntry, after: readonly BotEntry[]): Pick<Extract<BotRow, { kind: 'ask' }>, 'status' | 'answered' | 'answers' | 'answeredAt' | 'dismissReason' | 'superseded'> {
  const key = askKeyOf(entry);
  const targeted = after.find((e) => (e.kind === 'you' || e.kind === 'dismiss') && e.replyTo === key);
  if (targeted?.kind === 'you') {
    return { status: 'answered', answered: targeted.text ?? '', answers: targeted.answers ?? undefined, answeredAt: targeted.at, superseded: false };
  }
  if (targeted?.kind === 'dismiss') {
    return { status: 'dismissed', answered: null, dismissReason: targeted.text ?? '', superseded: false };
  }
  if (entry.id) {
    return { status: 'open', answered: null, superseded: false };
  }
  // Legacy ask (no id): closed by the first later un-targeted `you` or superseded by a later legacy ask.
  const next = after.find((e) => (e.kind === 'you' && !e.replyTo) || (e.kind === 'ask' && !e.id));
  if (next?.kind === 'you') return { status: 'answered', answered: next.text ?? '', answeredAt: next.at, superseded: false };
  if (next?.kind === 'ask') return { status: 'superseded', answered: null, superseded: true };
  return { status: 'open', answered: null, superseded: false };
}

/** `entries` in the order they happened. The log is in the order they were written, which is
 *  later for a turn's reply than for what you sent while it went on, and for what a bot said along
 *  a turn than for what you sent as it said it (voice.rs `take_along`). Entries of the same time
 *  keep the log's order. */
export function inTimeOrder<T extends { at: number }>(entries: readonly T[]): T[] {
  return entries.map((e, i) => [e, i] as const).sort(([a, i], [b, j]) => a.at - b.at || i - j).map(([e]) => e);
}

/** Each entry, and ahead of it the files it has (`BotEntry.handed`) at the time each was handed
 *  over. */
type Step = { at: number; entry: BotEntry; handed?: BotHanded };
const stepsOf = (entry: BotEntry): Step[] => [...(entry.handed ?? []).map((handed) => ({ at: handed.at, entry, handed })), { at: entry.at, entry }];

/** The rows `entries` show as, in the order they happened (`inTimeOrder`): quiet turns in a row
 *  are one row, and so are a turn's updates on the way. Files it put in front of you are a row of
 *  their own, never folded, as a session's conversation shows them. Targeted answers stay in the timeline as
 *  `you` rows (carrying their ask's questions so `BotConversation` renders them through the same
 *  right-aligned `<YourAnswers>` bubble as agent sessions). */
export function botRows(logged: readonly BotEntry[]): BotRow[] {
  const rows: BotRow[] = [];
  const askByKey = new Map<string, BotAsk>();
  const steps = inTimeOrder(logged.flatMap(stepsOf));
  for (const [i, { entry, handed }] of steps.entries()) {
    if (handed) {
      rows.push({ kind: 'files', entry, handed, alone: entry.along === 'update' || isQuiet(entry) });
      continue;
    }
    if (entry.kind === 'dismiss') continue;
    if (entry.along === 'update') {
      const last = rows[rows.length - 1];
      if (last?.kind === 'updates') last.entries.push(entry);
      else rows.push({ kind: 'updates', entries: [entry] });
      continue;
    }
    if (entry.kind === 'ask') {
      const ask = askFromEntry(entry);
      askByKey.set(askKeyOf(entry), ask);
      const state = askState(entry, steps.slice(i + 1).flatMap((s) => (s.handed ? [] : [s.entry])));
      rows.push({ kind: 'ask', entry, ask, ...state });
      continue;
    }
    if (isQuiet(entry)) {
      const last = rows[rows.length - 1];
      if (last?.kind === 'quiet') last.entries.push(entry);
      else rows.push({ kind: 'quiet', entries: [entry] });
      continue;
    }
    if (entry.kind === 'you') {
      const asked = entry.replyTo ? askByKey.get(entry.replyTo)?.questions : undefined;
      rows.push(asked ? { kind: 'you', entry, asked } : { kind: 'you', entry });
    } else if (entry.kind === 'took-over') {
      rows.push({ kind: 'took-over', entry });
    } else {
      rows.push({ kind: 'said', entry });
    }
  }
  return rows;
}

/** An item rendered in a bot's conversation: a logged row or an optimistic send not yet read back. */
export type BotPlaced = { kind: 'row'; row: BotRow } | { kind: 'sent'; send: Ahead };

/** When `r` begins in the conversation's timeline. */
export function botRowAt(r: BotRow): number {
  if (r.kind === 'files') return r.handed.at;
  return r.kind === 'quiet' || r.kind === 'updates' ? r.entries[0].at : r.entry.at;
}

/** Where an optimistic send `a` sits in the timeline: its local send time, floored by any session
 *  activity already seen when it was sent (`afterAt`, on the session's device clock) so remote
 *  clock skew ahead never places a new message above the reply it answered. */
function sendPlaceAt(a: Ahead): number {
  const after = a.change.kind === 'send' ? (a.change.afterAt ?? 0) : 0;
  return Math.max(a.at, after);
}

/** Context for matching logged `you` rows back to this window's own local send times. */
export interface BotSendOrder {
  /** Every optimistic send for this session, used with `found` on the render before `delivered` runs. */
  allSends?: readonly Ahead[];
  /** Matches returned by `inBotConversation` on this render. */
  found?: readonly Found[];
  /** Local send time previously recorded for a claimed step id (`ahead.ts` `sentAt`). */
  claimedAt?: (step: string) => number | undefined;
}

/** Whether `r` is a completed turn (closing reply, failed/quiet turn, or session takeover) that
 *  finished by `at`: a message that waited in a queue until `at` belongs below it rather than
 *  jumping above the turn it waited on. Mid-turn `along` updates/answers, `post`s and `ask`s are
 *  excluded so a message absorbed mid-turn stays above what followed it. */
function closedBefore(r: BotRow, at: number): boolean {
  if (r.kind === 'quiet') return r.entries[r.entries.length - 1].at <= at;
  if (r.kind === 'took-over') return r.entry.at <= at;
  return r.kind === 'said' && r.entry.kind !== 'post' && !r.entry.along && r.entry.at <= at;
}

/**
 * `rows` with optimistic `sends` placed in chronological order among them, each after every row
 * that belongs before it: rows at or before its send time (floored by `afterAt`), your own earlier
 * sends read back into the conversation (`claimedAt`/`found`), and — for a message that waited in
 * a queue before being taken (`takenAt`) — any closing reply or turn finished by `takenAt`.
 */
export function placeBotSends(rows: readonly BotRow[], sends: readonly Ahead[], order?: BotSendOrder): BotPlaced[] {
  if (sends.length === 0) return rows.map((row) => ({ kind: 'row', row }));
  const foundAt = new Map<string, number>();
  if (order?.found?.length && order.allSends?.length) {
    const byId = new Map(order.allSends.map((a) => [a.id, a.at]));
    for (const f of order.found) {
      const at = f.as ? byId.get(f.id) : undefined;
      if (f.as && at !== undefined) foundAt.set(f.as, at);
    }
  }
  const rowMeta = rows.map((row) => {
    const step = row.kind === 'you' ? botStepId(row.entry.at) : null;
    const localAt = step ? (foundAt.get(step) ?? order?.claimedAt?.(step)) : undefined;
    return { row, localAt, at: Math.max(botRowAt(row), localAt ?? 0) };
  });
  const ordered = [...sends].sort((a, b) => sendPlaceAt(a) - sendPlaceAt(b) || a.at - b.at);
  const buckets: Ahead[][] = Array.from({ length: rows.length + 1 }, () => []);
  let floor = 0;
  for (const a of ordered) {
    const placeAt = sendPlaceAt(a);
    let slot = floor;
    for (let j = floor; j < rowMeta.length; j += 1) {
      const { row, localAt, at } = rowMeta[j];
      const earlierSend = localAt !== undefined && localAt < a.at;
      const closedEarlier = a.takenAt != null && closedBefore(row, a.takenAt + CLOCK_SLACK_MS);
      if (at <= placeAt || earlierSend || closedEarlier) slot = j + 1;
    }
    buckets[slot].push(a);
    floor = slot;
  }
  const out: BotPlaced[] = [];
  for (let j = 0; j < rows.length; j += 1) {
    for (const send of buckets[j]) out.push({ kind: 'sent', send });
    out.push({ kind: 'row', row: rows[j] });
  }
  for (const send of buckets[rows.length]) out.push({ kind: 'sent', send });
  return out;
}

/** What you wrote, as a conversation's row draws it (ThreadRows.tsx `Said`): a command you ran in
 *  a terminal for its session (`ran`, voice.rs `page_of`, shaped by transcript.rs `ran_shown` as a
 *  session's record shapes it) as the same `you` item and `result` that record's page carries, and
 *  anything else as you wrote it. Its result goes whatever it holds: the row draws what's there. */
export function yoursOf(e: BotEntry): { item: TranscriptItem; result?: TranscriptItem } {
  const item: TranscriptItem = { at: e.at, kind: 'you', text: saidOnCall(e.text ?? '') ?? e.text ?? '', failed: false, cursor: 0, n: 0 };
  const ran = e.ran;
  if (!ran) return { item };
  const failed = !!ran.failed;
  return {
    item: { ...item, input: ran.command, shell: !!ran.shell, cwd: ran.cwd ?? null, failed },
    result: { at: e.at, kind: 'result', text: ran.note ?? '', output: ran.output ?? null, failed, cursor: 0, n: 0 },
  };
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

/** The calls of its session's record (`items`, its last page) that put files in front of you in the
 *  turn going on and that `entries` haven't got yet: a call's go in once it has said something after
 *  it (voice.rs `hand_over`), and its reply can be about them for as long as that takes to write. */
export function handedSince(items: readonly TranscriptItem[], entries: readonly BotEntry[]): TranscriptItem[] {
  const read = Math.max(-Infinity, ...entries.map((e) => e.to ?? -Infinity));
  const had = new Set(entries.flatMap((e) => (e.handed ?? []).map((h) => h.at)));
  const results = new Map(items.flatMap((it) => (it.kind === 'result' && it.id ? [[it.id, it] as const] : [])));
  return items.filter((it) => {
    if (it.kind !== 'tool' || !it.sent || it.at <= read || had.has(it.at)) return false;
    const result = it.id ? results.get(it.id) : undefined;
    return !it.failed && !result?.failed && (!!result || it.output != null);
  });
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

/** What a post or ask is about (`Entry.about`: keys, ids or links), as bare links, which show as
 *  chips (ui/AboutLinks.tsx): a session, todo, schedule or bot by its link, a PR by its address.
 *  What's none of those is left out. */
export function aboutLinks(about: readonly string[] | null | undefined): string[] {
  const out: string[] = [];
  for (const a of about ?? []) {
    const it = a.trim();
    if (/^(codealong|https?):\/\//i.test(it)) {
      out.push(it);
      continue;
    }
    const named = codealongNameOf(it);
    if (!named) continue;
    if (named.kind === 'session') out.push(sessionLink(named.name));
    else if (named.kind === 'todo') out.push(todoLink(named.id));
    else if (named.kind === 'schedule') out.push(scheduleLink(named.id));
    else out.push(botLink(named.name));
  }
  return out;
}

/** The Mac the words of a bot are from, by its short id, none for this one: the one its `session`
 *  ran on as it said them, which a move to another Mac leaves as it was, else the bot's own. */
export function saidOn(bot: Pick<BotItem, 'id'>, session: string | null | undefined): string | null {
  return shortOf(session || bot.id);
}

/** What a request about bot `id` names it by where a session's key goes, whether or not it has a
 *  session now (the engine's bots/mod.rs `stand_in_key`): `@<short>:bot:<id>` for another Mac's. */
export function botAddress(id: string): string {
  const short = shortOf(id);
  return short ? `@${short}:bot:${id.slice(short.length + 2)}` : `bot:${id}`;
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

/** Per-bot open-ask tray state in this window: which ask is expanded and whether the tray is folded. */
export interface BotAskUi {
  /** Key of the ask expanded in the tray (`askKeyOf`); null defaults to the oldest open ask. */
  selected: string | null;
  /** Folded down to one line while you read the conversation or chat. */
  folded: boolean;
}

const DEFAULT_ASK_UI: BotAskUi = { selected: null, folded: false };
const askUi = new Map<string, BotAskUi>();
const askUiListeners = new Set<() => void>();
const emitAskUi = () => {
  for (const l of askUiListeners) l();
};

export function botAskUiOf(botId: string): BotAskUi {
  return askUi.get(botId) ?? DEFAULT_ASK_UI;
}

/** Brings `askKey` up in `botId`'s docked tray and opens the tray if it was minimized. */
export function selectBotAsk(botId: string, askKey: string | null): void {
  const was = botAskUiOf(botId);
  if (was.selected === askKey && !was.folded) return;
  askUi.set(botId, { selected: askKey, folded: false });
  emitAskUi();
}

/** Minimizes `botId`'s docked ask tray to one line, or opens it again. */
export function foldBotAsk(botId: string, folded: boolean): void {
  const was = botAskUiOf(botId);
  if (was.folded === folded) return;
  askUi.set(botId, { ...was, folded });
  emitAskUi();
}

export function useBotAskUi(botId: string): BotAskUi {
  return useSyncExternalStore(
    (l) => {
      askUiListeners.add(l);
      return () => askUiListeners.delete(l);
    },
    () => botAskUiOf(botId),
  );
}
