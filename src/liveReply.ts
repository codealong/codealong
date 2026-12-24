// The reply a session is writing as it streams in (SessionThread.tsx `Writing`). It's held
// outside React's state, so that only what shows it renders as it grows, and handed on at most
// once a frame: a hosted session's agent sends the whole reply so far with each chunk (acp.rs),
// many a frame, and each one drawn re-laid the conversation's end and its Markdown whole.
//
// A message leaves it ahead of its record's copy reaching the thread: the next one begins, or
// the stream lets it go, once the record has it (claude/live.rs) or at the next call whether it
// has it or not (acp.rs; Claude Code holds a reply's lines back until it knows how the reply
// ended), while the thread reads the record only once a board says the session changed, a second
// or more later on a busy Mac. So one that leaves is kept (`Left`), drawn where it was, until the
// thread has the record's copy, or the turn it was in is over (`settle`): it no longer goes and
// comes back.

import type { HostedStream, TranscriptItem } from './types';

/** Runs `run` once, later; the function it gives back calls it off. */
export type Schedule = (run: () => void) => () => void;

/** At the next frame, or after a quarter of a second for a page that draws none while it's
 *  hidden, so a reply that came while it was isn't held back for good. */
export const nextFrame: Schedule = (run) => {
  let frame = 0;
  let timer = 0;
  const off = () => {
    cancelAnimationFrame(frame);
    window.clearTimeout(timer);
  };
  const once = () => {
    off();
    run();
  };
  frame = requestAnimationFrame(once);
  timer = window.setTimeout(once, 250);
  return off;
};

/** Text with its runs of whitespace as single spaces, as claude/live.rs `words` matches a reply
 *  with its record: the record trims a reply, and a batch ends with the line breaks after it. */
export const wordsOf = (text: string) => text.split(/\s+/).filter(Boolean).join(' ');

const beginsTurn = (it: TranscriptItem) => it.kind === 'you' || it.kind === 'peer' || it.kind === 'codealong';

/** The newest of the record's items a live reply is looked for in, as claude/live.rs `PAGE`. */
const RECORD_PAGE = 40;

/** The agent's words in the newest of the record's items (`RECORD_PAGE`), as its record has them
 *  (`wordsOf`): a live reply they begin with is written, as claude/live.rs takes one, though a
 *  prompt came after it. A reply saying again what one of them said shows once the record has it. */
export function recordedOf(items: TranscriptItem[]): string[] {
  return items.slice(-RECORD_PAGE).flatMap((it) => (it.kind === 'agent' ? [wordsOf(it.text)] : []));
}

/** The turn going on, by where the prompt that began it is in the record: empty before any. */
export function turnOf(items: TranscriptItem[]): string {
  for (let i = items.length - 1; i >= 0; i--) if (beginsTurn(items[i])) return `${items[i].cursor}:${items[i].n}`;
  return '';
}

/** The agent's latest words in a turn's record since its last prompt, whatever it's done since:
 *  a bot's reply as it's written keeps them till it writes newer ones, rather than letting them go
 *  as it moves on to its next call (BotConversation.tsx `Answering`). */
export function latestWords(items: readonly TranscriptItem[]): TranscriptItem | null {
  for (let i = items.length - 1; i >= 0; i--) {
    const it = items[i];
    if (beginsTurn(it)) return null;
    if (it.kind === 'agent' && it.text.trim()) return it;
  }
  return null;
}

/** Whether the record's words (`recordedOf`) have `text` already, as claude/live.rs `look` asks. */
export function recordHas(text: string, recorded: readonly string[]): boolean {
  const words = wordsOf(text);
  return !!words && recorded.some((r) => r.startsWith(words));
}

/** A message that left the live reply before the thread had its record's copy, and the turn it
 *  was in, by the prompt that began it (`turn`): it goes once the record has it or that's over. */
export interface Left {
  id: number;
  text: string;
  turn: string;
}

/** How many that left are kept at most, while their record doesn't have them. */
const LEFT_KEPT = 8;

export class LiveReply {
  private value: HostedStream | null = null;
  private left: Left[] = [];
  private ids = 0;
  private waiting: { next: HostedStream | null; follow: boolean } | null = null;
  private cancel: (() => void) | null = null;
  private readonly heard = new Set<() => void>();
  /** Called just before a reply that came as it was written is shown, to say whether the view
   *  goes along with it: decided then, so a scroll made while it waited counts. */
  onFollow: (() => void) | null = null;
  /** Called as a message leaves, the next one taking its place or nothing: the turn it was in, to
   *  keep it while that goes on, or null when the thread has its record's copy already. Without it
   *  nothing's kept. */
  onLeave: ((text: string) => string | null) | null = null;

  constructor(private readonly schedule: Schedule = nextFrame) {}

  subscribe = (heard: () => void) => {
    this.heard.add(heard);
    return () => {
      this.heard.delete(heard);
    };
  };

  get = () => this.value;

  /** What left and is kept, oldest first: the same array until that changes. */
  getLeft = () => this.left;

  /** What's being written that shows: while its session is `live`, unless the record's words
   *  have it (`recordedOf`). */
  writing(live: boolean, recorded: readonly string[]): string | null {
    const text = live ? this.value?.text : null;
    return text && !recordHas(text, recorded) ? text : null;
  }

  /** Whether anything of it shows: what's being written, or what left that the record's words
   *  don't have yet. */
  shows(live: boolean, recorded: readonly string[]): boolean {
    return this.writing(live, recorded) != null || this.left.some((l) => !recordHas(l.text, recorded));
  }

  /** Lets go of what left that the thread no longer waits on: what the record's words have
   *  (`recordedOf`), and what left in a turn other than `turn`, the one going on, which is null
   *  once the turn is over and the record read since. */
  settle(turn: string | null, recorded: readonly string[]) {
    const kept = this.left.filter((l) => l.turn === turn && !recordHas(l.text, recorded));
    if (kept.length === this.left.length) return;
    this.left = kept;
    this.tell();
  }

  /** Shown at the next frame, in place of any still waiting for it, which never shows. `follow`
   *  for one sent as it was written, rather than asked for: it can bring the view along. */
  put(next: HostedStream | null, follow: boolean) {
    this.waiting = { next, follow: follow || !!this.waiting?.follow };
    if (!this.cancel) {
      const off = this.schedule(() => this.flush());
      if (this.waiting) this.cancel = off;
    }
  }

  /** Nothing, at once, and nothing that was waiting or left: as another session's conversation
   *  opens. */
  clear() {
    this.cancel?.();
    this.cancel = null;
    this.waiting = null;
    const had = this.left.length > 0;
    this.left = [];
    if (!this.show(null) && had) this.tell();
  }

  private flush() {
    const w = this.waiting;
    this.cancel = null;
    this.waiting = null;
    if (!w) return;
    // Only streaming reply text changes the conversation's length; a running tool stays on the
    // working line's own row.
    if (w.follow && (w.next?.text ?? '') !== (this.value?.text ?? '')) this.onFollow?.();
    const left = this.leaving(w.next);
    if (!this.show(w.next) && left) this.tell();
  }

  /** Keeps what was shown when `next` doesn't go on from it, as `onLeave` says: whether it did. */
  private leaving(next: HostedStream | null): boolean {
    const was = this.value?.text ?? '';
    const now = next?.text ?? '';
    // Growing, or going back over what it said, it's the same message.
    if (!was.trim() || now.startsWith(was.trimEnd()) || (now.trim() && was.startsWith(now))) return false;
    const turn = this.onLeave?.(was);
    if (turn == null || this.left.some((l) => l.text === was)) return false;
    this.left = [...this.left, { id: ++this.ids, text: was, turn }].slice(-LEFT_KEPT);
    return true;
  }

  /** Whether it changed, which those listening are told. */
  private show(next: HostedStream | null): boolean {
    if (next === this.value) return false;
    this.value = next;
    this.tell();
    return true;
  }

  private tell() {
    for (const heard of [...this.heard]) heard();
  }
}
