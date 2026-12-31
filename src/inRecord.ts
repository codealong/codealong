// Whether a conversation's record has the messages you sent (ahead.ts), so its thread shows each
// once: as sent until it's read back, then where the record has it. A session's record
// (SessionThread.tsx) and a bot's conversation (BotConversation.tsx) both go by this.
//
// A message is looked for by what it says, then, as a record can write its words another way (a
// long paste cut short, a file by another path), by when it was sent alone. A step of the record
// is one message's for good (`Ahead.readAs`, ahead.ts `claims`): by time alone, a prompt that had
// waited in the queue was taken for the next one waiting there, which then showed nowhere from
// when it left the queue until its own was read (2026-12-25).
//
// One the record will never have (a command its harness keeps nothing of) goes once the agent has
// gone on past it: a step of the agent's from well after its session took it, with no sign of it.

import { fromCodealong, SLACK_MS, TAKEN_MS, type Ahead } from './aheadModel';
import { wordsOf } from './liveReply';
import { hasAnswers, itemKey } from './turnFolds';
import type { Answers, BotEntry, Question, TranscriptItem } from './types';

type SendChange = Extract<Ahead['change'], { kind: 'send' }>;

/** A step of a record a message of yours could be, or that shows the agent went on past it. */
export interface Step {
  /** Which it is in its record, for good. */
  id: string;
  at: number;
  /** A prompt, a message of Codealong's own, your answers to questions, or the agent's doing. */
  kind: 'prompt' | 'codealong' | 'answers' | 'agent';
  /** What it says: each answer, of answers to several questions. */
  says: readonly string[];
}

/** A message the record has, as which of its steps: none for one the agent went on past. */
export interface Found {
  id: string;
  as: string | null;
}

/** Whether a step could be the message: a prompt of yours, or one of Codealong's own that its harness
 *  held and you sent into the turn (Send now), which is Codealong's there (transcript.rs). Your
 *  answers are what you picked, whatever they say, or a prompt that says them (`saysPicked`), or
 *  words you wrote in place of picking, which a session Codealong runs keeps as the answer
 *  (acp/forms.rs `Form::saying`) and others as a prompt. */
function couldBe({ given, text }: SendChange, s: Step, worded: boolean): boolean {
  if (given && given !== 'words') return s.kind === 'answers' || (worded && s.kind === 'prompt');
  if (given && worded && s.kind === 'answers') return true;
  return s.kind === (fromCodealong(text) ? 'codealong' : 'prompt');
}

const MINUTE = 60_000;

/** Whether a step is from when the message was sent, or since: `worded`, one its record gives only
 *  the minute of (Cursor's command line, cli_chats.rs `prompt_time`) is by that. */
function since(a: Ahead, s: Step, worded: boolean): boolean {
  return s.at >= a.at - SLACK_MS || (worded && s.at > 0 && s.at === Math.floor(a.at / MINUTE) * MINUTE);
}

/** Words as both a box and a record would have them: without the pictures and files named in them
 *  or what stands for a paste, which each writes its own way, nor the mark that leads a command. */
function plain(text: string): string {
  const words = text.replace(/!?\[[^\]]*\]\([^)]*\)/g, ' ').replace(HELD_PLACE, ' ');
  return wordsOf(words).replace(/^(?:[/$]|!\s*)/, '');
}
const HELD_PLACE = /\[(?:Pasted text|Image|\.\.\.Truncated text) #[^\]]*\]/g;

/** How much of a long message has to be the same where the rest of it isn't: its record cut it, or
 *  has more around it. */
const LONG = 40;

/** Whether a step says what was sent. */
export function saysSame(sent: string, step: string): boolean {
  const a = plain(sent);
  const b = plain(step);
  // Only pictures, or only what stands for a paste.
  if (!a || !b) return a === b || (!b && step.search(HELD_PLACE) >= 0);
  if (a === b) return true;
  // Codealong's own comes with its line first, which its record's leaves out, and a Mac before
  // 2026-10-14 says who a message is from ahead of it.
  if (a.endsWith(` ${b}`) || b.endsWith(` ${a}`)) return true;
  return a.length >= LONG && b.length >= LONG && a.slice(0, LONG) === b.slice(0, LONG);
}

/** Whether a prompt is the answers you picked: Codex has them as your next message where its agent
 *  asked without waiting on you, each question quoted with its answer under it (codex/aside.rs
 *  `reply`, `shown`). A prompt that only says the same as an answer isn't it. */
function saysPicked({ answers, questions }: { answers: Answers; questions: readonly Question[] }, step: string): boolean {
  const quoted = questions.flatMap(({ question }) => {
    const answer = [answers[question] ?? []].flat().map((x) => x.trim()).filter(Boolean).join(', ');
    return answer ? [`> ${question}\n\n${answer}`] : [];
  });
  return step.startsWith('> ') && saysSame(quoted.join('\n\n'), step);
}

/** Whether a step says what a message did. Your answers in the record are the ones you picked. */
function says({ given, text }: SendChange, s: Step): boolean {
  if (!given || given === 'words') return s.says.some((x) => saysSame(text, x));
  return s.kind === 'answers' || s.says.some((x) => saysPicked(given, x));
}

/**
 * The messages the thread should still show, and those its record has or went on past. Each is
 * looked for from about when it was sent, in the order they were, by what it says first; then,
 * with `byTime`, by when it was sent alone. `claimed` says a step is another message's already.
 */
export function readBack(sends: readonly Ahead[], steps: readonly Step[], claimed: (step: string) => boolean, byTime: boolean): { showing: Ahead[]; found: Found[] } {
  const as = new Map<string, string | null>();
  const used = new Set<string>();
  for (const a of sends) {
    if (a.readAs === undefined) continue;
    as.set(a.id, a.readAs);
    if (a.readAs !== null) used.add(a.readAs);
  }
  // One its harness still holds isn't in the record, whatever's there.
  const left = sends.filter((a) => a.readAs === undefined && !a.queued).sort((x, y) => x.at - y.at);
  for (const worded of byTime ? [true, false] : [true]) {
    for (const a of left) {
      const c = a.change;
      if (as.has(a.id) || c.kind !== 'send') continue;
      const step = steps.find((s) => couldBe(c, s, worded) && since(a, s, worded) && !used.has(s.id) && !claimed(s.id) && (!worded || says(c, s)));
      if (!step) continue;
      used.add(step.id);
      as.set(a.id, step.id);
    }
  }
  for (const a of left) {
    const { takenAt } = a;
    if (!as.has(a.id) && takenAt != null && steps.some((s) => s.kind === 'agent' && s.at > takenAt + TAKEN_MS)) as.set(a.id, null);
  }
  return {
    showing: sends.filter((a) => !as.has(a.id)).sort((x, y) => x.at - y.at),
    found: sends.flatMap((a) => (as.has(a.id) ? [{ id: a.id, as: as.get(a.id) ?? null }] : [])),
  };
}

const NONE = { showing: [], found: [] };

/** What of `sends` a session's record has: a prompt of yours, or another session's message, as a
 *  session that took yours as one may record it (a Mac before 2026-10-14 sends that as a note). */
export function inRecord(sends: readonly Ahead[], items: readonly TranscriptItem[], claimed: (step: string) => boolean = () => false): { showing: Ahead[]; found: Found[] } {
  if (sends.length === 0) return NONE;
  const steps = items.flatMap((it): Step[] => {
    const kind = it.kind === 'you' || it.kind === 'peer' || (it.kind === 'note' && it.text.startsWith('From another session')) ? 'prompt' : it.kind === 'codealong' ? 'codealong' : hasAnswers(it) ? 'answers' : it.kind === 'agent' || it.kind === 'tool' ? 'agent' : null;
    return kind ? [{ id: itemKey(it), at: it.at, kind, says: kind === 'answers' ? Object.values(it.answers ?? {}).flat() : [it.text] }] : [];
  });
  return readBack(sends, steps, claimed, true);
}

/** The step id a bot conversation entry at `at` is claimed under (`inBotConversation`). */
export const botStepId = (at: number) => `bot:${at}`;

/** What of `sends` a bot's conversation has as `you`: noted as it's sent, in the words it was sent
 *  in, so only by those. Not your answers to its asks, which go through `bot_answer` rather than
 *  the reply box. Only closing replies (`!e.along`) count as `agent` steps that let an unmatched
 *  send go, so mid-turn progress updates never hide a queued message still waiting to be logged. */
export function inBotConversation(sends: readonly Ahead[], entries: readonly BotEntry[], claimed: (step: string) => boolean = () => false): { showing: Ahead[]; found: Found[] } {
  if (sends.length === 0) return NONE;
  const steps = entries.flatMap((e): Step[] => {
    const kind = e.kind === 'you' ? (e.replyTo ? null : 'prompt') : e.kind === 'reply' && !e.along ? 'agent' : null;
    return kind ? [{ id: botStepId(e.at), at: e.at, kind, says: [e.text ?? ''] }] : [];
  });
  return readBack(sends, steps, claimed, false);
}
