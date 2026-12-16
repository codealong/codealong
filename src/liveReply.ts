// The reply a session is writing as it streams in (SessionThread.tsx `Writing`). It's held
// outside React's state, so that only what shows it renders as it grows, and handed on at most
// once a frame: a hosted session's agent sends the whole reply so far with each chunk (acp.rs),
// many a frame, and each one drawn re-laid the conversation's end and its Markdown whole.
//
// A message leaves it ahead of its record's copy reaching the thread: the next one begins, or
// the stream lets it go, as soon as the record has it (claude/live.rs, acp.rs), while the thread
// reads the record only once a board says the session changed, a second or more later on a busy
// Mac. So one that leaves is kept (`Left`), drawn where it was, until a read of the record asked
// after it left has landed (`landed`): it no longer goes and comes back.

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

/** The agent's words in the turn going on, as its record has them (`wordsOf`): since the last
 *  prompt, of yours, Codealong's or another session's. A live reply they begin with is written. */
export function recordedOf(items: TranscriptItem[]): string[] {
  const out: string[] = [];
  for (let i = items.length - 1; i >= 0; i--) {
    const it = items[i];
    if (it.kind === 'you' || it.kind === 'peer' || it.kind === 'codealong') break;
    if (it.kind === 'agent') out.push(wordsOf(it.text));
  }
  return out;
}

/** Whether the record's words (`recordedOf`) have `text` already, as claude/live.rs `look` asks. */
export function recordHas(text: string, recorded: readonly string[]): boolean {
  const words = wordsOf(text);
  return !!words && recorded.some((r) => r.startsWith(words));
}

/** A message that left the live reply before the thread had its record's copy, and how many reads
 *  of the record the thread had asked for as it left: it goes once a later one has landed. */
export interface Left {
  id: number;
  text: string;
  asked: number;
}

/** How many that left are kept at most, while reads of the record keep failing. */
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
  /** Called as a message leaves, the next one taking its place or nothing: how many reads of the
   *  record had been asked for, to keep it until a later one lands, or null when the thread has
   *  its record's copy already. Without it nothing's kept. */
  onLeave: ((text: string) => number | null) | null = null;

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

  /** What's being written that shows: while its session is `live`, unless the record's words of
   *  the turn have it (`recordedOf`). */
  writing(live: boolean, recorded: readonly string[]): string | null {
    const text = live ? this.value?.text : null;
    return text && !recordHas(text, recorded) ? text : null;
  }

  /** Whether anything of it shows: what's being written, or what left that the record's words
   *  don't have yet. */
  shows(live: boolean, recorded: readonly string[]): boolean {
    return this.writing(live, recorded) != null || this.left.some((l) => !recordHas(l.text, recorded));
  }

  /** The thread has a read of the record that was the `asked`th it asked for: what left before
   *  it was asked goes, since the record had it then, or never will. */
  landed(asked: number) {
    if (!this.left.some((l) => l.asked < asked)) return;
    this.left = this.left.filter((l) => l.asked >= asked);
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
    if (!was.trim() || (next?.text ?? '').startsWith(was.trimEnd())) return false;
    const asked = this.onLeave?.(was);
    if (asked == null || this.left.some((l) => l.text === was)) return false;
    this.left = [...this.left, { id: ++this.ids, text: was, asked }].slice(-LEFT_KEPT);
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
