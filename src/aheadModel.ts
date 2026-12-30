// Pure projection and settling rules for optimistic window changes (ahead.ts): applying pending
// actions on top of a board or bar feed so every window shows changes immediately, and deciding
// when each change has landed in a newer board or transcript and can be dropped.

import { byRaise, madeQuiet, midturnWait, needOf, relaned, sessionHeadline, stuckMidTurn, unreadable, type ListedSession } from './lanes';
import { asksYou, heldForAgent } from './prStatus';
import { queueKinds, WAITS, type Waits } from './queue';
import { outOfLine, pageAnswered, pagedMidturn, takenUp, withLoud, withUrgent, type Ahead as AheadOf } from './raised';
import type { Answers, BarFeed, BarItem, BarRecent, BarSnoozed, Board, Label, Lane, LastReview, LogoStatus, PrItem, Question, QueuedMessage, Raised, Session, SnoozeWake, Status, TodoQueue, Verdict } from './types';

/** A message the board shows no sign of this long after it went stops showing its session as
 *  working; if the session isn't working either, the thread says it may not have reached it. */
export const CONFIRM_MS = 20_000;
/** A message its session took stays at least this long, showing the session working where the board
 *  doesn't yet (`holdsWorking`). Then it only waits for its thread to read it back (`Ahead.readAs`). */
export const TAKEN_MS = 5_000;
/** A prompt a little before the send still counts as it: another device's clock may be behind. */
export const SLACK_MS = 1_000;
/** A seen, archive or rename the engine gave no board for (a session on another device) goes
 *  when the board shows it, or after this. */
const UNANSWERED_MS = 20_000;
/** An answer the board shows nothing of goes this long after the engine took it: the call may
 *  have been followed by another the board can't tell from it, which mustn't stay hidden. */
const ANSWER_MS = 8_000;
/** A seen, archive or rename goes after this, whatever the board says. Mark as done waits less
 *  than this for a session's harness to remove its worktree (idle.rs `REMOVAL_WAIT`). */
const LONGEST_MS = 60_000;
/** A message goes after this, whatever the board says, unless its harness still holds it: its
 *  thread has said what it knows, or none has been open here to read it back. */
const SEND_LONGEST_MS = 10 * 60_000;

export type Change =
  | { kind: 'seen'; keys: string[] }
  /** Marked unread: Your turn again, from when it was marked. */
  | { kind: 'unread'; keys: string[] }
  /** Snoozed until then, or woken now with null. `picked` by Pick a time… (ui/SnoozeDialog.tsx),
   *  which the window it was asked from waits on (`snoozedFrom`); `room` until their accounts
   *  have room, `until` the latest. */
  | { kind: 'snooze'; keys: string[]; until: number | null; picked?: boolean; room?: boolean; wake?: SnoozeWake }
  /** Set aside until their side conversations answer: out of Needs you, with what's working. */
  | { kind: 'aside'; keys: string[] }
  /** Quieted, or made heard again with false: a quiet one's finished turn is idle. */
  | { kind: 'quiet'; keys: string[]; quiet: boolean }
  /** Moved to the top of what waits on you, or back to their places with false. */
  | { kind: 'raise'; keys: string[]; raised: boolean }
  /** Their work said to be urgent by you, or cleared with false. */
  | { kind: 'urgent'; keys: string[]; urgent: boolean }
  /** Made Loud, or no longer with false. */
  | { kind: 'loud'; keys: string[]; loud: boolean }
  /** Labels put on, as they'll show (a new one in the color it'll get), and taken off by name. */
  | { kind: 'label'; keys: string[]; add: Label[]; remove: string[] }
  /** Your review of these PRs (by PR key) snoozed until then, or woken now with null; `picked`
   *  as a session's snooze is. */
  | { kind: 'review-snooze'; keys: string[]; until: number | null; picked?: boolean; wake?: SnoozeWake }
  /** A PR (by its key) merged: merged from when it was made, and waiting on no review. */
  | { kind: 'pr-merge'; key: string }
  /** Todos (by id) that left what waits on you: marked done, snoozed, or a session started on
   *  them (TodoCard.tsx). Out of the bar's due and ready lists until a board shows them so. */
  | { kind: 'todo-left'; ids: string[] }
  /** Your review of a PR (by its key) submitted: it waits on your review no more, and shows
   *  yours, of `commit` where that's known (a draft's), else of the commit it's at. */
  | { kind: 'pr-review'; key: string; verdict: Verdict; commit: string | null }
  | { kind: 'archive'; key: string; archived: boolean }
  /** Named, as the board will show it. */
  | { kind: 'rename'; key: string; title: string }
  /** The call it waited on answered so that it goes on: working from when it was answered.
   *  `since` is when it began waiting on that call, as the board had it. */
  | { kind: 'answer'; key: string; since: number | null }
  /** A message its harness held, by its id in `Session.queued`, taken out so it never goes
   *  (`unqueueAhead`): its thread stops showing it until the board does. */
  | { kind: 'unqueue'; key: string; id: string }
  | {
      kind: 'send';
      key: string;
      text: string;
      /** The session was working as it was sent, or stuck mid-turn, so it takes the message in
       *  as it works. */
      working: boolean;
      /** The message reaches the session itself, rather than opening its app with the text to
       *  paste, so it starts a turn. */
      starts: boolean;
      /** A message its harness held, by its id in `Session.queued`, sent into the turn now
       *  (`steerAhead`): its thread shows this in its place. */
      steers?: string;
      /** That held message, where it's another session's (`QueuedMessage.said`): its thread shows
       *  it as that session's, as it did while it was held. */
      held?: QueuedMessage;
      /** It went as the answer to what the session waited on (`answerAhead`) rather than as a
       *  prompt, so the session has it once the engine says it went: the words of a No, or what
       *  you answered its questions, which its thread shows as it shows your answers. */
      given?: 'words' | { answers: Answers; questions: Question[] };
      /** Latest session activity seen before this send (on the session's device clock), so an
       *  optimistic row placed in time order stays below earlier entries even when that device's
       *  clock is ahead of this Mac's. */
      afterAt?: number;
    };

export interface Ahead {
  id: string;
  change: Change;
  /** When it was made. */
  at: number;
  /** When the engine answered; null while the change is on its way. */
  doneAt: number | null;
  /** The time of the first board that shows it, when the engine said. */
  shownAt: number | null;
  /** A message's id where its harness holds it until the turn ends, as its send said
   *  (`Sent.queued`). */
  queuedAs?: string;
  // A message, as this window reads the board. Each window reads its own; other windows don't hear.
  /** When the board first showed the session took it, or its thread found it in the record. */
  takenAt?: number;
  /** Which step of the record its thread read it back as (inRecord.ts), and shows it from there:
   *  null where the record went on past it without it, and unset until either. */
  readAs?: string | null;
  /** It says nothing of its session any more, which shows as the board has it: CONFIRM_MS went by
   *  with no sign of it, or it was taken a while ago (`TAKEN_MS`). */
  lapsed?: boolean;
  /** Lapsed, and the session isn't working either. */
  unconfirmed?: boolean;
  /** The board shows its harness holds it until the session's turn ends. */
  queued?: boolean;
}

type SendChange = Extract<Change, { kind: 'send' }>;

/** A session as a window shows it, before its changes: what settling a change looks at. */
export interface Shown {
  title: string;
  status: Status;
  statusSince: number | null;
  /** Unknown to the bar. */
  lastPromptAt: number | null;
  archived: boolean;
  asks: boolean;
  snoozedUntil: number | null;
  /** Set aside for its side conversation (`Session.aside`). */
  aside?: boolean;
  /** When the side conversation that answered since it was last seen answered
   *  (`Session.sideAnswer`). Unknown to the bar. */
  answeredAt?: number;
  quiet: boolean;
  /** Moved to the top, or having paged you (raised.ts `outOfLine`). */
  raised?: boolean;
  /** On urgent work (`Session.urgent`). */
  urgent?: boolean;
  /** Loud (`Session.loud`). */
  loud?: boolean;
  /** That it paged you (`Session.paged`). Unknown to the bar. */
  paged?: Raised;
  /** When the latest message its harness holds came (`Session.queuedAt`), null when it holds
   *  none; undefined where the view can't say (the bar's). */
  queuedAt: number | null | undefined;
  /** The ids of the messages its harness holds, where the board lists them (`Session.queued`);
   *  undefined where it lists none, or the view can't say. */
  queued?: string[];
  /** The ids of queued messages returned to the reply box after a stop or error
   *  (`Session.returnedQueued`). */
  returnedQueued?: string[];
  /** Stuck mid-turn (lanes.ts `stuckMidTurn`), so a message waits for the step it's on, as it
   *  does while it works. Unknown to the bar. */
  stuck?: boolean;
  /** The labels on it (`Session.labels`). Unknown to the bar, which shows none. */
  labels?: Label[];
}

/** What a window shows: the time of its board (null with none yet) and its sessions. */
export interface View {
  boardAt: number | null;
  find: (key: string) => Shown | undefined;
}

const named = (l: Label, name: string) => l.name.toLowerCase() === name.trim().toLowerCase();

/** `labels` with those named in `remove` taken off, and those in `add` put on after the rest, a
 *  label by its name, whatever its case: the engine puts them on by name (`labelSessions`). */
export function withLabels(labels: readonly Label[], add: readonly Label[], remove: readonly string[]): Label[] {
  const kept = labels.filter((l) => !remove.some((r) => named(l, r)));
  return [...kept, ...add.filter((a) => !remove.some((r) => named(a, r)) && !kept.some((l) => named(l, a.name)))];
}

/** Whether a session shows a label change: it has each put on, and none taken off. */
function labelled(s: Pick<Session, 'labels'>, c: { add: Label[]; remove: string[] }): boolean {
  const has = s.labels ?? [];
  return c.add.every((a) => has.some((l) => named(l, a.name))) && !c.remove.some((r) => has.some((l) => named(l, r)));
}

/* ---- What the changes do to what a window shows ---- */

/** Marking it seen settles it: a finished turn, a reply that asks you something, a turn that was
 *  cut off, or a page sent while its turn goes on (lanes.ts `seenable`). */
function settledBySeen(s: { status: Status; asks?: boolean; cutOff?: number; paged?: Raised }): boolean {
  return pagedMidturn(s) || s.status === 'unread' || (s.status === 'needs' && !!s.asks) || (s.status === 'error' && s.cutOff != null);
}

/** Setting it aside takes it out of Needs you: one that needs you and isn't set aside yet. The
 *  engine sets it aside only while its side conversation answers (board.rs `aside_holds`), which
 *  the window that asks has just seen it do. */
function settledByAside(s: { status: Status; aside?: number | boolean | null; archived?: boolean }): boolean {
  return s.status === 'needs' && !s.aside && !s.archived;
}

/** Whether it still shows waiting on the call an answer was for: a call asked after it began
 *  waiting is another, which the answer doesn't touch. A session that needs you does so from when
 *  it asked what it asks now (acp.rs `overlay`, opencode.rs `Asked::since`, Codex's oldest call,
 *  Claude Code's request or registry), so the next call shows by its time; where a harness can't
 *  say, `ANSWER_MS` keeps it from staying hidden long. */
function stillAsked(s: { status: Status; asks?: boolean }, since: number | null, c: Extract<Change, { kind: 'answer' }>): boolean {
  return s.status === 'needs' && !s.asks && !(since != null && c.since != null && since > c.since);
}

/** Whether the board shows the session moved on since a message went: working, or at a status it
 *  came to after it (a quick turn that ended, a call it asks about). Times are this Mac's: a
 *  session on another device whose clock is behind shows it by working. */
function movedSince(s: { status: Status; statusSince: number | null }, a: Ahead): boolean {
  return s.status === 'working' || (s.statusSince != null && s.statusSince >= a.at);
}

/** A prompt on its way into a new turn, as opposed to one held or sent into a running turn. */
export function startsNewTurn(a: Ahead): boolean {
  const c = a.change;
  return c.kind === 'send' && c.starts && !c.working && !a.queued && a.queuedAs == null && (!a.lapsed || a.takenAt != null);
}

/** A message that shows its session working while the board doesn't yet: one that starts a turn,
 *  sent while it wasn't working, that isn't queued behind an open turn and hasn't lapsed. Whatever
 *  else says it arrived (its record has the prompt, the board its time) doesn't end it, as they
 *  can come before the board's status does: a row back in Needs you meanwhile would only jump to
 *  Working after (2026-12-04). */
function holdsWorking(a: Ahead, s: { status: Status; statusSince: number | null }): boolean {
  return startsNewTurn(a) && !a.lapsed && !movedSince(s, a);
}

/** A message its session's record has: taken, as the board showing the prompt makes it. */
export function recorded(a: Ahead, now: number): Ahead {
  return a.takenAt != null ? a : { ...a, takenAt: now, lapsed: false, unconfirmed: false, queued: false };
}

/** Whether a message reaches the session itself, as `replyPlaceholder` (SessionReply.tsx) says:
 *  the Antigravity and Cursor apps, and a Claude app session that isn't running, open with it on
 *  the clipboard. */
export function startsTurn(s: Session): boolean {
  if ((s.harness === 'antigravity' || s.harness === 'cursor') && s.surface === 'app') return false;
  return !(!s.live && s.harness === 'claude' && s.surface === 'app');
}

function byKey(changes: Ahead[]): Map<string, Ahead[]> {
  const m = new Map<string, Ahead[]>();
  const add = (k: string, a: Ahead) => m.set(k, [...(m.get(k) ?? []), a]);
  for (const a of changes) {
    // A review's snooze, a review and a merge are a PR's, and a todo leaving is a todo's, not a
    // session's.
    if (a.change.kind === 'review-snooze' || a.change.kind === 'pr-merge' || a.change.kind === 'pr-review' || a.change.kind === 'todo-left') continue;
    if (a.change.kind === 'seen' || a.change.kind === 'unread' || a.change.kind === 'snooze' || a.change.kind === 'aside' || a.change.kind === 'quiet' || a.change.kind === 'raise' || a.change.kind === 'urgent' || a.change.kind === 'loud' || a.change.kind === 'label') for (const k of a.change.keys) add(k, a);
    else add(a.change.key, a);
  }
  return m;
}

/** A change to what has a session ahead of the rest. */
type Placing = Extract<Change, { kind: 'raise' | 'urgent' | 'loud' }>;
const places = (c: Change): c is Placing => c.kind === 'raise' || c.kind === 'urgent' || c.kind === 'loud';

/** Where a move to the top, urgent work or Loud puts what a window shows of a session, or takes it
 *  back: the same where that changes nothing. */
function placed<T extends AheadOf>(s: T, c: Placing, at: number): T {
  if (c.kind === 'loud') return !!s.loud === c.loud ? s : { ...s, ...withLoud(s, c.loud ? { at, kind: 'loud' } : undefined) };
  if (c.kind === 'urgent') return !!s.urgent === c.urgent ? s : { ...s, ...withUrgent(s, c.urgent ? { at, kind: 'urgent' } : undefined) };
  if (outOfLine(s) === c.raised) return s;
  return { ...s, ...(c.raised ? { raised: { at } } : takenUp(s)) };
}

/** Moved to the top, a session is first until you take it up, and one whose turn you've seen waits
 *  on you again (board.rs `apply_raise`); it's woken from a snooze, the two being opposites. Urgent
 *  and Loud do neither. */
function sessionPlaced(s: Session, c: Placing, at: number): Session {
  const out = s.archived ? s : placed(s, c, at);
  // Of a bot's session, it's the bot that's Loud, and Quiet no more.
  if (out !== s && c.kind === 'loud' && s.bot?.current) return { ...out, bot: { ...s.bot, heard: c.loud ? 'loud' : undefined } };
  if (out === s || c.kind !== 'raise' || !c.raised) return out;
  const back = s.status === 'idle' || s.status === 'stopped';
  return { ...out, snoozedUntil: undefined, ...(back ? { status: 'unread' as const, statusSince: at } : {}) };
}

/** Quieted, or its bot, a finished turn is idle (board.rs, `apply_quiet`), and it's Loud no more. Made
 *  heard again, one you haven't seen is Your turn again, which only the engine knows: the board brings
 *  it. */
function quieted(s: Session, quiet: boolean): Session {
  if (madeQuiet(s) === quiet) return s;
  const bot = s.bot?.current ? { ...s.bot, heard: quiet ? ('quiet' as const) : undefined } : s.bot;
  const out = { ...s, bot, quiet };
  return quiet ? { ...out, ...(s.loud ? withLoud(s, undefined) : {}), ...(s.status === 'unread' ? { status: 'idle' as const } : {}) } : out;
}

/** A session with this window's changes to it. */
export function sessionAhead(s: Session, changes: Ahead[] | undefined): Session {
  if (!changes) return s;
  let out = s;
  for (const a of changes) {
    const c = a.change;
    // Seen, a finished turn is taken up, and no longer first (board.rs `seen_takes_up`). So is a
    // page sent mid-turn, whose turn goes on.
    if (c.kind === 'seen' && settledBySeen(out)) out = { ...out, ...takenUp(out), ...(out.status === 'working' ? {} : { status: 'idle' as const, asks: false }) };
    else if (c.kind === 'unread' && unreadable(out)) out = { ...out, status: 'unread', statusSince: a.at };
    else if (c.kind === 'archive' && out.archived !== c.archived) out = { ...out, archived: c.archived };
    else if (c.kind === 'rename' && out.title !== c.title) out = { ...out, title: c.title, bot: out.bot?.current ? { ...out.bot, name: c.title } : out.bot };
    else if (c.kind === 'answer' && stillAsked(out, out.statusSince, c)) out = { ...out, status: 'working', statusSince: a.at, stalledSince: null, ...pageAnswered(out) };
    else if (c.kind === 'quiet') out = quieted(out, c.quiet);
    else if (c.kind === 'label' && !labelled(out, c)) out = { ...out, labels: withLabels(out.labels ?? [], c.add, c.remove) };
    else if (places(c)) out = sessionPlaced(out, c, a.at);
    else if (c.kind === 'snooze' && !out.archived) {
      if (c.until != null) {
        const wake = c.wake ?? (c.room ? 'room' : undefined);
        const room = !!(c.room || wake === 'room');
        if (out.snoozedUntil !== c.until || !!out.snoozedForRoom !== room || out.snoozedWake !== wake) out = { ...out, snoozedUntil: c.until, snoozedForRoom: room || undefined, snoozedWake: wake, ...takenUp(out) };
      } else if (out.snoozedUntil) {
        // Woken, one with nothing to show for itself is Your turn (board.rs, `apply_snooze`).
        const back = out.status === 'idle' || out.status === 'stopped';
        out = { ...out, snoozedUntil: undefined, snoozedForRoom: undefined, snoozedWake: undefined, ...(back ? { status: 'unread' as const, statusSince: a.at } : {}) };
      }
    }
    // Set aside, one that needs you waits on its side conversation first (board.rs `apply_aside`).
    else if (c.kind === 'aside' && settledByAside(out)) out = { ...out, aside: a.at };
    else if (c.kind === 'send') {
      // A message takes a session out of the archive before it's sent: you took it up again
      // (actions.rs `unarchive_to_send`). Only while it's on its way: once it went, the engine
      // has published that, and the board says what's archived, an archive after it too.
      if (out.archived && a.doneAt == null && a.takenAt == null && !a.lapsed) out = { ...out, archived: false };
      // A prompt sent to a snoozed session ends its snooze: you took it up (board.rs, `apply_snooze`).
      // So does its move to the top (board.rs, `apply_raise`), and a page, whose turn may go on: one
      // that was there as it went, not one sent while it waits in the queue.
      if (pagedMidturn(out) && out.paged!.at <= a.at && c.starts && !a.lapsed) out = { ...out, ...takenUp(out) };
      if (holdsWorking(a, s) && out.status !== 'working') out = { ...out, status: 'working', statusSince: a.at, stalledSince: null, asks: false, snoozedUntil: undefined, ...takenUp(out), lastPromptAt: Math.max(out.lastPromptAt, a.at) };
    }
  }
  // Brought back, or taken up, a turn its agent marked seen waits on you as any does (board.rs
  // `settle_agent_seen`).
  if (out.agentSeen && out.status !== 'idle') out = { ...out, agentSeen: undefined };
  if (out === s) return s;
  // What it waited on goes with the status that said so.
  if (out.need !== needOf(out)) out = { ...out, need: needOf(out) };
  if (sameHeadline(out, s)) return out;
  const [headline, detail] = sessionHeadline(out);
  return { ...out, headline, detail };
}

/** Snoozing a working bot puts its questions away while its turn continues. */
function sameHeadline(a: Session, b: Session): boolean {
  return a.status === b.status && a.title === b.title && !!a.paged === !!b.paged && midturnWait(a) === midturnWait(b);
}

/** The lanes with this window's changes to their sessions, each lane's bay and sentence worked
 *  out again. The same array when nothing changes. */
export function lanesAhead(lanes: Lane[], changes: Ahead[]): Lane[] {
  if (changes.length === 0) return lanes;
  const by = byKey(changes);
  let changed = false;
  const out = lanes.map((l) => {
    if (!l.sessions.some((s) => by.has(s.key))) return l;
    const sessions = l.sessions.map((s) => sessionAhead(s, by.get(s.key)));
    if (sessions.every((s, i) => s === l.sessions[i])) return l;
    changed = true;
    const moved = sessions.some((s, i) => s.archived !== l.sessions[i].archived || !sameHeadline(s, l.sessions[i]));
    return moved ? relaned(l, sessions) : { ...l, sessions };
  });
  return changed ? out : lanes;
}

const LOGO_RANK: LogoStatus[] = ['error', 'needs', 'unread', 'working', 'idle'];

/** A session's color on the mark: a snoozed one only while it works, one set aside as its side
 *  conversation works for it, and one that asks for you while working as one that needs you. */
function logoColor(s: ListedSession): LogoStatus {
  if (midturnWait(s) != null) return 'needs';
  if (s.status === 'working') return 'working';
  if (s.snoozedUntil || s.status === 'stopped') return 'idle';
  return s.aside ? 'working' : s.status;
}

/** What the mark's colors say, as the engine works it out (board.rs `logo_status_with`). */
export function logoOf(lanes: Lane[], prs: PrItem[], kinds: readonly Waits[] = WAITS): LogoStatus {
  let best = LOGO_RANK.length - 1;
  const see = (st: LogoStatus) => (best = Math.min(best, LOGO_RANK.indexOf(st)));
  for (const l of lanes) {
    if (l.hidden) continue;
    for (const s of l.sessions) if (!s.archived && !s.visitor) see(logoColor(s));
  }
  const reviewsOn = kinds.includes('reviews');
  const mergesOn = kinds.includes('merges');
  const isReview = (p: PrItem) => asksYou(p) && !heldForAgent(p);
  const waits = (p: PrItem) => (reviewsOn && isReview(p)) || (mergesOn && !isReview(p) && !!p.waitsToMerge);
  if (prs.some((p) => waits(p) && !p.snoozedUntil && p.state !== 'merged' && p.state !== 'closed')) see('needs');
  return LOGO_RANK[best];
}

/** The last snooze or wake of each review this window's changes snooze or wake: a time and
 *  optional wakeup event, or null to wake. */
function reviewSnoozes(changes: Ahead[]): Map<string, { until: number | null; wake?: SnoozeWake }> {
  const out = new Map<string, { until: number | null; wake?: SnoozeWake }>();
  for (const a of changes) if (a.change.kind === 'review-snooze') for (const k of a.change.keys) out.set(k, { until: a.change.until, wake: a.change.wake });
  return out;
}

/** The PRs this window's changes review, by PR key, each with the review as it shows: the commit
 *  it's of where that's known (a draft's), else the one the PR's at. */
function reviewed(changes: Ahead[]): Map<string, { state: LastReview['state']; commit: string | null; at: number }> {
  const done = new Map<string, { state: LastReview['state']; commit: string | null; at: number }>();
  const said = { approve: 'approved', 'request-changes': 'changes', comment: 'commented' } as const;
  for (const a of changes) if (a.change.kind === 'pr-review') done.set(a.change.key, { state: said[a.change.verdict], commit: a.change.commit, at: a.at });
  return done;
}

/** When each PR this window's changes merge was merged, by PR key. */
function merges(changes: Ahead[]): Map<string, number> {
  const at = new Map<string, number>();
  for (const a of changes) if (a.change.kind === 'pr-merge') at.set(a.change.key, a.at);
  return at;
}

/** The PRs with this window's changes: snoozes of reviews, on the ones that wait on your review,
 *  as board.rs `apply_review_snoozes` puts them, reviews, as ghpoll.rs `on_approved` takes them
 *  out of what waits on yours, and merges, as ghpoll.rs `shown_merged` does. The same array when
 *  nothing changes. */
export function prsAhead(prs: PrItem[], changes: Ahead[]): PrItem[] {
  const until = reviewSnoozes(changes);
  const merged = merges(changes);
  const done = reviewed(changes);
  if (until.size === 0 && merged.size === 0 && done.size === 0) return prs;
  let changed = false;
  const out = prs.map((p) => {
    let next = p;
    const at = merged.get(p.key);
    if (at !== undefined && p.state !== 'merged' && p.state !== 'closed') next = { ...next, state: 'merged', mergedAt: at, closedAt: at, reviewRequested: false, teamAsks: undefined, asked: undefined, snoozedUntil: null };
    const review = done.get(p.key);
    if (review && next.reviewRequested) next = { ...next, reviewRequested: false };
    // It answers what teammates' agents had asked by then (board/teamasks.rs), but an approval, which
    // may have none of your words, not a card's questions.
    if (review && next.teamAsks?.some((a) => a.at < review.at)) next = { ...next, teamAsks: next.teamAsks.filter((a) => a.at >= review.at || (!!a.card && review.state === 'approved')) };
    // And what it asked you itself, but for a bot's card, which only its answer closes; an approval
    // says nothing of it (board/asked.rs).
    if (review && review.state !== 'approved' && next.asked && next.asked.at < review.at && (!next.asked.bot || next.asked.bot.preparing)) next = { ...next, asked: undefined };
    // Yours shows until the board has it, or one given after it (the engine's, ghpoll.rs
    // `on_approved`, is a moment later).
    if (review && !p.mine && !((next.lastReview?.at ?? -Infinity) >= review.at)) next = { ...next, lastReview: { state: review.state, commit: review.commit ?? next.headOid ?? null, at: review.at } };
    if (until.has(p.key) && (asksYou(next) || next.waitsToMerge) && next.state !== 'merged' && next.state !== 'closed') {
      const s = until.get(p.key);
      const snooze = s?.until ?? null;
      const wake = snooze != null ? s?.wake : undefined;
      if ((next.snoozedUntil ?? null) !== snooze || next.snoozedWake !== wake) next = { ...next, snoozedUntil: snooze, snoozedWake: wake };
    }
    if (next !== p) changed = true;
    return next;
  });
  return changed ? out : prs;
}

/** The board with this window's changes. The same board when nothing changes. */
export function boardAhead(board: Board, changes: Ahead[]): Board {
  const lanes = lanesAhead(board.lanes, changes);
  const prs = prsAhead(board.prs, changes);
  // While `[queue]` leaves reviews or merges out, PRs of that kind are no cause for the mark's
  // color, as the engine has it (engine/publish.rs `compose`).
  const kinds = queueKinds(board.queue?.order);
  const todoQueue = todoQueueAhead(board.todoQueue, changes);
  if (lanes === board.lanes && prs === board.prs) return todoQueue === board.todoQueue ? board : { ...board, todoQueue };
  return { ...board, lanes, prs, todoQueue, logoStatus: logoOf(lanes, prs, kinds) };
}

/** The board's todos that wait on you without the ones that left them here (`todoLeftAhead`), as
 *  the bar's feed has them (`barTodos`). The same lists when nothing changes. */
function todoQueueAhead(queue: TodoQueue | undefined, changes: Ahead[]): TodoQueue | undefined {
  const gone = new Set(changes.flatMap((a) => (a.change.kind === 'todo-left' ? a.change.ids : [])));
  if (!queue || gone.size === 0) return queue;
  const due = queue.due.filter((t) => !gone.has(t.id));
  const ready = queue.ready.filter((t) => !gone.has(t.id));
  return due.length === queue.due.length && ready.length === queue.ready.length ? queue : { due, ready };
}

const GROUP_RANK = ['needs', 'unread', 'working'];

/** The floating bar's feed with this window's changes: pills marked seen or archived go, a
 *  session sent a message moves to Working (out of the snoozed ones too, as sending ends a
 *  snooze), as does one whose call was answered so it goes on, and a renamed one takes its name.
 *  The same feed when nothing changes. */
export function barAhead(feed: BarFeed, changes: Ahead[]): BarFeed {
  if (changes.length === 0) return feed;
  return barTodos(barReviews(barMoved(barRenamed(feed, changes), changes), changes), changes);
}

/** The bar's feed without the todos that left what waits on you here. The same feed when nothing
 *  changes. */
function barTodos(feed: BarFeed, changes: Ahead[]): BarFeed {
  const gone = new Set(changes.flatMap((a) => (a.change.kind === 'todo-left' ? a.change.ids : [])));
  if (gone.size === 0) return feed;
  const due = (feed.due ?? []).filter((t) => !gone.has(t.id));
  const todos = feed.todos.filter((t) => !gone.has(t.id));
  return due.length === (feed.due ?? []).length && todos.length === feed.todos.length ? feed : { ...feed, due, todos };
}

/** The bar's feed without the reviews snoozed, given or merged here. One woken comes back with
 *  the engine's next feed, which has what the pill's menu says of it. The same feed when nothing
 *  changes. */
function barReviews(feed: BarFeed, changes: Ahead[]): BarFeed {
  const until = reviewSnoozes(changes);
  const merged = merges(changes);
  const done = reviewed(changes);
  if (until.size === 0 && merged.size === 0 && done.size === 0) return feed;
  // A review given takes a review away, not a merge of yours that waits (a comment on it).
  const reviews = feed.reviews.filter((r) => until.get(r.key)?.until == null && !merged.has(r.key) && !(done.has(r.key) && !r.merge));
  if (reviews.length === feed.reviews.length) return feed;
  return { ...feed, reviews, logoStatus: logoOfBar(feed.items, reviews.length > 0) };
}

/** The bar's feed with renamed sessions' names. The same feed when nothing changes. */
function barRenamed(feed: BarFeed, changes: Ahead[]): BarFeed {
  const names = new Map<string, string>();
  for (const a of changes) if (a.change.kind === 'rename') names.set(a.change.key, a.change.title);
  if (names.size === 0) return feed;
  let changed = false;
  const retitle = <T extends { key: string; title: string }>(list: T[]): T[] => {
    let hit = false;
    const out = list.map((i) => {
      const title = names.get(i.key);
      if (title === undefined || title === i.title) return i;
      hit = true;
      return { ...i, title };
    });
    if (hit) changed = true;
    return hit ? out : list;
  };
  const next = { ...feed, items: retitle(feed.items), recent: retitle(feed.recent), snoozed: feed.snoozed && retitle(feed.snoozed) };
  return changed ? next : feed;
}

/** The bar's feed with pills gone, moved or snoozed. The same feed when nothing changes. */
function barMoved(feed: BarFeed, changes: Ahead[]): BarFeed {
  const by = byKey(changes);
  const archived = (key: string) => (by.get(key) ?? []).some((a) => a.change.kind === 'archive' && a.change.archived);
  const moved = (i: { key: string; status: Status; since: number }) => (by.get(i.key) ?? []).find((a) => holdsWorking(a, { status: i.status, statusSince: i.since }));
  /** The answer that lets a pill waiting on a call go on, if one does. */
  const goesOn = (i: Pick<BarItem, 'key' | 'status' | 'asks' | 'since'>) => (by.get(i.key) ?? []).find((a) => a.change.kind === 'answer' && stillAsked(i, i.since, a.change));
  /** The last snooze or wake for a session: a time, null to wake, undefined with none. */
  const snooze = (key: string): number | null | undefined => {
    const last = (by.get(key) ?? []).filter((a) => a.change.kind === 'snooze').pop()?.change;
    return last?.kind === 'snooze' ? last.until : undefined;
  };
  /** When it was set aside for its side conversation, if it was. */
  const asideAt = (key: string): number | undefined => (by.get(key) ?? []).find((a) => a.change.kind === 'aside')?.at;
  /** Quieted by the last quiet change for it: a finished turn of its leaves Your turn. */
  const quieted = (key: string): boolean => {
    const last = (by.get(key) ?? []).filter((a) => a.change.kind === 'quiet').pop()?.change;
    return last?.kind === 'quiet' && last.quiet;
  };
  /** A pill with your moves of it to the top, or back, and what you said of its work being urgent and
   *  of its being Loud. */
  const ahead = (i: BarItem): BarItem => (by.get(i.key) ?? []).reduce((out, { change: c, at }) => (places(c) ? placed(out, c, at) : out), i);
  /** The last seen or move to the top for a session: a seen takes up a move made before it, and a
   *  move brings back one seen before it (board.rs `seen_takes_up`, `apply_raise`). */
  const upLast = (key: string) => (by.get(key) ?? []).filter((a) => a.change.kind === 'seen' || (a.change.kind === 'raise' && a.change.raised)).pop();
  const snoozing: BarSnoozed[] = [];
  let changed = false;
  const items: BarItem[] = [];
  for (const i of feed.items) {
    const seen = upLast(i.key)?.change.kind === 'seen' && settledBySeen(i);
    if (archived(i.key) || seen || (i.status === 'unread' && quieted(i.key))) {
      changed = true;
      continue;
    }
    const sent = moved(i);
    const m = sent ?? goesOn(i);
    const until = snooze(i.key);
    const aside = asideAt(i.key);
    if (m && i.group !== 'working') {
      changed = true;
      items.push({ ...i, group: 'working', status: 'working', asks: false, since: m.at, ...(sent ? takenUp(i) : pageAnswered(i)) });
    } else if (aside != null && i.group === 'needs' && i.status === 'needs') {
      // Set aside, it's with what's working, drawn waiting, as barfeed.rs lists it.
      changed = true;
      items.push({ ...i, group: 'working', status: 'working', waiting: true, since: aside });
    } else if (until != null && i.group !== 'working') {
      changed = true;
      snoozing.push({ ...i, group: 'snoozed', snoozedUntil: until });
    } else {
      const now = ahead(i);
      if (now !== i) changed = true;
      items.push(now);
    }
  }
  const leave = <T extends BarRecent | BarSnoozed>(list: T[]): T[] =>
    list.filter((r) => {
      const m = moved(r);
      const answer = goesOn(r);
      const until = snooze(r.key);
      const up = upLast(r.key);
      const pill = { ...r, snoozedUntil: null } as unknown as BarItem;
      let gone = archived(r.key);
      if (!gone && m) {
        items.push({ ...pill, group: 'working', status: 'working', asks: false, since: m.at });
        gone = true;
      } else if (!gone && answer) {
        // Let go on, it works through its snooze, as barfeed.rs puts a working one.
        items.push({ ...(r as unknown as BarItem), group: 'working', status: 'working', asks: false, since: answer.at });
        gone = true;
      } else if (!gone && until != null && (r.group === 'recent' || r.snoozedUntil !== until)) {
        snoozing.push({ ...r, group: 'snoozed', snoozedUntil: until } as BarSnoozed);
        gone = true;
      } else if (!gone && up?.change.kind === 'raise') {
        // Moved to the top, it waits on you, woken from a snooze, and one whose turn you'd seen
        // is Your turn again (board.rs `apply_raise`), until a seen after it.
        const needs = r.status === 'needs' || r.status === 'error';
        items.push({ ...pill, group: needs ? 'needs' : 'unread', status: needs ? r.status : 'unread', since: r.group === 'recent' ? up.at : r.since, raised: { at: up.at } });
        gone = true;
      } else if (!gone && until === null && r.group === 'snoozed') {
        // Woken, it's back where its status puts it; one with nothing to show for itself is Your turn.
        const needs = r.status === 'needs' || r.status === 'error';
        items.push({ ...pill, group: needs ? 'needs' : 'unread', status: needs ? r.status : 'unread' });
        gone = true;
      }
      if (gone) changed = true;
      return !gone;
    });
  const recent = leave(feed.recent);
  const snoozed = [...leave(feed.snoozed ?? []), ...snoozing].sort((a, b) => a.snoozedUntil - b.snoozedUntil || a.key.localeCompare(b.key));
  if (!changed) return feed;
  // As barfeed.rs orders them: by group, the ones moved to the top first and the turns that are
  // only yours to read last, then each a queue, the longest first, or the latest first where
  // `[queue]` says so of what waits on you.
  const wait = (a: BarItem, b: BarItem) => (feed.queueNewest && a.group !== 'working' ? b.since - a.since : a.since - b.since);
  const finished = (i: BarItem) => Number(i.group === 'unread' && !!i.finished);
  items.sort((a, b) => GROUP_RANK.indexOf(a.group) - GROUP_RANK.indexOf(b.group) || byRaise(a.raised, b.raised) || finished(a) - finished(b) || wait(a, b) || a.key.localeCompare(b.key));
  const logoStatus = logoOfBar(items, feed.reviews.length > 0);
  return { ...feed, items, recent, snoozed, logoStatus };
}

/** The mark's colors from the bar's pills, which are the sessions that color it. */
function logoOfBar(items: BarItem[], reviews: boolean): LogoStatus {
  let best = LOGO_RANK.length - 1;
  for (const i of items) if (!i.hidden) best = Math.min(best, LOGO_RANK.indexOf(logoColor(i)));
  if (reviews) best = Math.min(best, LOGO_RANK.indexOf('needs'));
  return LOGO_RANK[best];
}

/** A window's view of the board, for settling its changes. */
export function boardView(boardAt: number | null, laneLists: Lane[][]): View {
  return {
    boardAt,
    find: (key) => {
      for (const lanes of laneLists) {
        for (const l of lanes) {
          const s = l.sessions.find((x) => x.key === key && !x.visitor);
          if (s) return { title: s.title, status: s.status, statusSince: s.statusSince, lastPromptAt: s.lastPromptAt, archived: s.archived, asks: !!s.asks, snoozedUntil: s.snoozedUntil ?? null, aside: s.aside != null, answeredAt: s.sideAnswer?.at, quiet: madeQuiet(s), raised: outOfLine(s), urgent: !!s.urgent, loud: !!s.loud, paged: s.paged, queuedAt: s.queuedAt ?? null, queued: s.queued?.map((m) => m.id), returnedQueued: s.returnedQueued?.map((m) => m.id), stuck: stuckMidTurn(s), labels: s.labels ?? [] };
        }
      }
      return undefined;
    },
  };
}

/** The bar's view: its pills, and the recent sessions. */
export function barView(feed: BarFeed): View {
  return {
    boardAt: feed.generatedAt ?? null,
    find: (key) => {
      const i = feed.items.find((x) => x.key === key) ?? feed.recent.find((x) => x.key === key) ?? (feed.snoozed ?? []).find((x) => x.key === key);
      return i && { title: i.title, status: i.status, statusSince: i.since, lastPromptAt: null, archived: false, asks: !!i.asks, snoozedUntil: i.snoozedUntil ?? null, quiet: !!i.quiet, raised: 'raised' in i && outOfLine(i), urgent: 'urgent' in i && !!i.urgent, loud: 'loud' in i && !!i.loud, queuedAt: undefined };
    },
  };
}

/* ---- When a change can go ---- */

/** Whether the board shows the session took the message. */
function took(s: Shown, a: Ahead, c: SendChange): boolean {
  const from = a.at - SLACK_MS;
  if (s.lastPromptAt != null && s.lastPromptAt >= from) return true;
  // A session that wasn't working has done something since: the message started it.
  return !c.working && s.statusSince != null && s.statusSince >= from;
}

/** Whether a message is what a harness that lists nothing says it holds, the latest of which came at
 *  `queuedAt`: not one sent before it that the session took by then, or that its thread has read
 *  back. */
function heldSince(a: Ahead, queuedAt: number): boolean {
  return a.readAs === undefined && queuedAt >= a.at - SLACK_MS && !(a.takenAt != null && queuedAt > a.takenAt);
}

/** A message its session took at `takenAt`. It shows the session working while the board doesn't
 *  yet (`holdsWorking`), until that does or CONFIRM_MS has gone by. Then it stays only for its
 *  thread, until that has read it back: gone sooner, it showed nowhere until the read came. One
 *  no thread here reads back goes once its session has been quiet a while, when the record has
 *  all it will, for a thread opened then to read. */
function settledTaken(a: Ahead, takenAt: number, s: Shown | undefined, now: number): Ahead | null {
  if (now - takenAt <= TAKEN_MS) return a;
  if (s !== undefined && now - takenAt <= CONFIRM_MS && holdsWorking(a, s)) return a;
  if (a.readAs !== undefined || now - takenAt > SEND_LONGEST_MS) return null;
  const quiet = s?.status !== 'working' && now - Math.max(takenAt, s?.statusSince ?? 0) >= CONFIRM_MS;
  if (quiet) return null;
  return a.lapsed ? a : { ...a, lapsed: true };
}

/** The change as `v` leaves it at `now`: the same, read further (a message), or null once it
 *  can go. */
export function settled(a: Ahead, v: View, now: number): Ahead | null {
  const c = a.change;
  if (c.kind !== 'send') {
    if (now - a.at > LONGEST_MS) return null;
    if (a.doneAt == null) return a;
    if (a.shownAt != null) return v.boardAt != null && v.boardAt >= a.shownAt ? null : a;
    if (now - a.doneAt > (c.kind === 'answer' ? ANSWER_MS : UNANSWERED_MS)) return null;
    // A window's view finds sessions, not PRs: a review's snooze, a review and a merge go by the
    // board's time alone.
    if (c.kind === 'review-snooze' || c.kind === 'pr-merge' || c.kind === 'pr-review' || c.kind === 'todo-left') return a;
    const keys = c.kind === 'archive' || c.kind === 'rename' || c.kind === 'answer' || c.kind === 'unqueue' ? [c.key] : c.keys;
    const shows = keys.every((k) => {
      const s = v.find(k);
      // Archived sessions leave the live `board.lanes` once the engine confirms them, so
      // absence from `v` settles an optimistic `archive: true`.
      if (s === undefined) return c.kind === 'archive' && c.archived;
      if (c.kind === 'answer') return !stillAsked(s, s.statusSince, c);
      if (c.kind === 'unqueue') return !s.queued?.includes(c.id);
      // A side conversation that answered after it was marked seen brings it back, as the
      // engine has it (board.rs `apply_side_answer`), whether or not a board showed it seen
      // first: ⌘⏎ asks seen and goes on before the engine takes the mark (menus.ts `askAside`).
      if (c.kind === 'seen') return !settledBySeen(s) || (s.answeredAt ?? 0) > a.at;
      if (c.kind === 'unread') return !unreadable(s);
      if (c.kind === 'snooze') return s.snoozedUntil === c.until;
      // The bar can't tell one set aside from one working, nor can a window whose session no
      // longer needs you: either way it's out of Needs you.
      if (c.kind === 'aside') return !settledByAside(s);
      if (c.kind === 'quiet') return s.quiet === c.quiet;
      if (c.kind === 'raise') return !!s.raised === c.raised;
      if (c.kind === 'urgent') return !!s.urgent === c.urgent;
      if (c.kind === 'loud') return !!s.loud === c.loud;
      if (c.kind === 'label') return s.labels === undefined || labelled(s, c);
      if (c.kind === 'rename') return s.title === c.title;
      return s.archived === c.archived;
    });
    return shows ? null : a;
  }
  if (a.doneAt == null) return a;
  const s = v.find(c.key);
  // Its harness holds it until the turn ends, however long that is: its record has it only then.
  // That's so whatever else the board says, and even after it seemed taken: a send at the turn's
  // end that fails puts it back. Where the board lists what's held, it's held while that has the
  // id it went under, and one that went into the turn (Send now) isn't, whatever was queued after;
  // elsewhere, while something held came after it.
  const listed = a.queuedAs != null || s?.queued != null;
  const held = listed ? a.queuedAs != null && !!s?.queued?.includes(a.queuedAs) : s?.queuedAt != null && heldSince(a, s.queuedAt);
  if (held) return a.queued ? a : { ...a, queued: true, takenAt: undefined, readAs: undefined, lapsed: false, unconfirmed: false };
  // A queued message returned to the reply box on Stop or error drops immediately rather than
  // flashing as Sent for TAKEN_MS.
  if (a.queuedAs != null && s?.returnedQueued?.includes(a.queuedAs)) return null;
  // A view that can't see the queue (the bar's) leaves one held as it was.
  if (a.queued && s?.queuedAt === undefined) return a;
  let next = a;
  if (next.takenAt == null && (c.given || (s && took(s, a, c)))) next = recorded(next, now);
  if (next.takenAt != null) return settledTaken(next, next.takenAt, s, now);
  // Out of the queue: sent in as the turn ended, or dropped there.
  if (next.queued) return { ...next, takenAt: now, queued: false };
  if (now - a.at > SEND_LONGEST_MS) return null;
  if (!next.lapsed && now - a.doneAt >= CONFIRM_MS) next = { ...next, lapsed: true };
  if (next.lapsed) {
    const quiet = s !== undefined && s.status !== 'working' && !s.stuck && now - Math.max(a.doneAt, s.statusSince ?? 0) >= CONFIRM_MS;
    if (quiet !== !!next.unconfirmed) next = { ...next, unconfirmed: quiet };
  }
  return next;
}

/** How the line Codealong's own messages start with begins and ends, as the engine words it
 *  (codealong-core's marks.rs `header`: `[Codealong · PR news · not from your user; reply here]`). */
export const CODEALONG_HEADER_OPENS = '[Codealong · ';
export const CODEALONG_HEADER_ENDS = 'not from your user; reply here]';

/** The line over what you said out loud to a session that talks with you (marks.rs `OUT_LOUD`):
 *  Codealong's message too, as its record has it. */
export const CODEALONG_OUT_LOUD = '[Codealong · your user, out loud; reply here]';

/** How the line over your user's own words that Codealong passes on to a helper begins and ends
 *  (marks.rs `GIVEN_OPENS`, `given_header`): Codealong's message too, as its record has it. */
export const CODEALONG_GIVEN_OPENS = "[Codealong · your user's words, given to ";
export const CODEALONG_GIVEN_ENDS = '; reply here]';

/** How that line was worded before 2026-12-05 (marks.rs `FROM_CODEALONG_ITSELF_BEFORE`, which
 *  both its wordings start with), which a message held from before may still start with. */
export const BY_CODEALONG = "Codealong sent this by itself, as your user set it up to; it isn't something your user wrote.";

/** Whether `text` starts with the line Codealong's own messages start with, as worded now or before. */
export function fromCodealong(text: string): boolean {
  const t = text.trimStart();
  const line = t.split('\n', 1)[0].trimEnd();
  return (
    line === CODEALONG_OUT_LOUD ||
    (line.startsWith(CODEALONG_GIVEN_OPENS) && line.endsWith(CODEALONG_GIVEN_ENDS)) ||
    (line.startsWith(CODEALONG_HEADER_OPENS) && line.endsWith(CODEALONG_HEADER_ENDS)) ||
    t.startsWith(BY_CODEALONG)
  );
}

/** A held message whose text only names a paste, an image or cut-off words it held
 *  (claude/unqueue.rs `by_placeholder`, codex/queue.rs `words`). */
const NAMES_WHAT_IT_HOLDS = /\[(?:Pasted text|Image|\.\.\.Truncated text) #/;

/**
 * A held message's words to write again (Edit), from `sends`, the session's: one of yours as you
 * wrote it, what it came with too, else as its harness lists it, or null where that only names
 * part of it, which would be lost as it came out.
 */
export function heldWords(sends: Ahead[], m: QueuedMessage): string | null {
  const yours = sends.find((a) => a.queuedAs === m.id)?.change;
  if (yours?.kind === 'send') return yours.text;
  return NAMES_WHAT_IT_HOLDS.test(m.text) ? null : m.text;
}

/** Whether a message to the session is on its way from this window or another. */
export function sending(changes: Ahead[], key: string): boolean {
  return changes.some((a) => a.change.kind === 'send' && a.change.key === key && a.doneAt == null);
}
