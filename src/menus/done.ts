// Mark as done and Archive, as the windows ask for them (re-exported by menus.ts): what a button
// that runs Mark as done is called and what it says it does, holding either on work under way
// until it's asked again, asking first what becomes of helpers whose work isn't over, and ending
// one session from its menu, its key or a button (`finishSession`). Both end a session alike;
// Archive removes the worktree made for it now, where Mark as done keeps it a few days and the
// session is Done meanwhile (the engine's board/done.rs). Several picked together are ended by
// menus.ts `sessionsActions`.

import { doneAhead } from '../ahead';
import { NONE_CHOSEN, sessionDone, type HelpersChosen } from '../api';
import { HARNESS_WORD } from '../harness';
import { closable, exitsItsOwnWay, holdsReusable, stuckMidTurn, unfinished, waitsInBackground } from '../lanes';
import type { SessionCan } from '../menus';
import { keptByOrchestrator } from '../orchestrators';
import { errorText } from '../report';
import type { Lane, Session } from '../types';

/** A window's part in asking what becomes of helpers as their session is marked done
 *  (`SessionCan.doneHelpers`): the board's worktrees, and its dialog. */
export interface DoneHelpersCan {
  lanes: readonly Lane[];
  /** Your other Macs' worktrees, where `lanes` hasn't them: only whether the session's own is one
   *  you reuse goes by these (lanes.ts `holdsReusable`), not what's asked of helpers. */
  there?: readonly Lane[];
  ask: (ask: DoneHelpersAsk) => void;
}

/** Whether the worktree made for `s`, listed in `lane`, is one you reuse for new work, by all the
 *  worktrees the window has. */
export function reusesItsOwn(lane: Lane, s: Session, has: DoneHelpersCan | undefined): boolean {
  return holdsReusable([lane, ...(has?.lanes ?? []), ...(has?.there ?? [])], s);
}

/** What the dialog asks about: the sessions being marked done, their helpers whose work isn't
 *  over, and what comes of the answer (`end`: those helpers end with them, their work stopped;
 *  else they're made sessions of your own). Cancelled, nothing is done. */
export interface DoneHelpersAsk {
  sessions: Session[];
  helpers: Session[];
  then: (end: boolean) => void;
}

/** The helpers of the sessions `keys` names whose work isn't over (lanes.ts `unfinished`), in
 *  `lanes`, at any depth (the helpers those started too), each once (not where it visits) and
 *  not one marked done with them: at work, or waiting on you. Mark as done asks about these,
 *  and about no others: a helper whose work is over ends with its session, as the review it did
 *  is done. Ending one ends those under it, so each is shown (`helpersChosen`). The engine sorts
 *  them so (actions.rs `finish_helpers`). */
export function unfinishedHelpers(lanes: readonly Lane[], keys: readonly string[]): Session[] {
  const all = lanes.flatMap((l) => l.sessions).filter((h) => !h.visitor && !h.archived);
  const seen = new Set(keys);
  const parents = [...keys];
  const out: Session[] = [];
  for (let parent = parents.shift(); parent !== undefined; parent = parents.shift()) {
    for (const h of all) {
      if (h.helper?.parent !== parent || seen.has(h.key)) continue;
      seen.add(h.key);
      if (unfinished(h)) out.push(h);
      parents.push(h.key);
    }
  }
  return out;
}

/** Marks done as `go` does, once a window has asked what becomes of the helpers of `sessions`
 *  whose work isn't over, where there are any and the window has its dialog (`doneHelpers`):
 *  with the keys of those you chose to end, so the engine ends those and no others, one that
 *  came since the dialog showed among them. */
export function askingOfHelpers(sessions: Session[], doneHelpers: DoneHelpersCan | undefined, go: (helpers: HelpersChosen) => void) {
  const helpers = doneHelpers ? unfinishedHelpers(doneHelpers.lanes, sessions.map((s) => s.key)) : [];
  if (doneHelpers && helpers.length > 0) return doneHelpers.ask({ sessions, helpers, then: (end) => go(helpersChosen(doneHelpers.lanes, helpers, end)) });
  go(NONE_CHOSEN);
}

/** The helpers shown, chosen to make your own, or to end (`end`), and with them the helpers
 *  they started in turn, at any depth: their work was for those, and the engine would otherwise
 *  make the unfinished ones yours as they end. */
export function helpersChosen(lanes: readonly Lane[], helpers: readonly Session[], end: boolean): HelpersChosen {
  const keys = helpers.map((h) => h.key);
  if (!end) return { end: [], keep: keys };
  const all = lanes.flatMap((l) => l.sessions).filter((h) => !h.visitor && !h.archived);
  for (let i = 0; i < keys.length; i++) {
    for (const h of all) if (h.helper?.parent === keys[i] && !keys.includes(h.key)) keys.push(h.key);
  }
  return { end: keys, keep: [] };
}

/** What a button that runs Mark as done on `s` is called: Turn off for a session an orchestrator
 *  keeps going itself (orchestrators.ts `keptByOrchestrator`), which it turns off; else Done, its
 *  bot's session among them. */
export function doneLabel(s: Session): string {
  return keptByOrchestrator(s) ? 'Turn off' : 'Done';
}

/** What Mark as done does to `s`, for the tooltip of a button that runs it: for an orchestrator's
 *  session, turning the orchestrator off. `reusable` as `whatDoneDoes` has it. */
export function doneTitle(s: Session, reusable: boolean): string {
  if (keptByOrchestrator(s)) return 'Turn off the orchestrator: it stops keeping watch, and its session is marked done. Its notes are kept for when it’s started again.';
  return `Mark as done: ${whatDoneDoes(s, reusable)}`;
}

/** What Mark as done does to `s` (idle.rs `ending`), as the rest of a sentence: Merge and done…
 *  says it too. A session holding a worktree its harness made for it exits its harness's way,
 *  which removes the worktree or asks you about it; while that can't be, its tab closes and the
 *  worktree stays, as one you reuse for new work always does (`reusable`, lanes.ts
 *  `holdsReusable`). */
export function whatDoneDoes(s: Session, reusable: boolean): string {
  const plain = 'it closes where Codealong can close it, and is marked seen and archived';
  if (!s.ownWorktree) return plain;
  const harness = HARNESS_WORD[s.harness];
  const worktree = s.ownWorktree.split('/').filter(Boolean).pop() ?? s.ownWorktree;
  if (reusable) return `${plain}. Its worktree (${worktree}) stays: you reuse it for new work`;
  if (exitsItsOwnWay(s)) {
    return `${harness} exits it, removing the worktree it made for it (${worktree}), or asking in its terminal whether to keep it if anything there would be lost. It’s marked seen and archived`;
  }
  // A background job stops, and Codealong removes its worktree after (the engine's cleanup.rs).
  if (s.attachCommand != null && s.live) {
    return `its background job stops, and the worktree ${harness} made for it (${worktree}) goes too unless something there would be lost: uncommitted files, or commits on no remote. It’s marked seen and archived`;
  }
  // A worktree Codealong made (not Claude's own `-w`): goes once the session ends, stays while a
  // hosted session stays loaded.
  if (s.harness !== 'claude' || s.ownWorktree.includes('/.codealong/worktrees/')) {
    if (s.live && !closable(s)) {
      return `${plain}. Its worktree (${worktree}) stays while it runs`;
    }
    return `${plain}, and its worktree (${worktree}) goes too unless something there would be lost: uncommitted files, or commits on no remote`;
  }
  return `${plain}. While it’s busy or waiting on you, its terminal just closes and the worktree ${harness} made for it (${worktree}) stays`;
}

/** How long after Mark as done was held by work under way another ends that too. */
export const DONE_HOLD_MS = 15_000;
const DONE_AGAIN = 'Mark it done again to end that too.';
const DONE_AGAIN_MANY = 'Mark them done again to end that too.';
const ARCHIVE_AGAIN = 'Archive it again to end that too.';
const ARCHIVE_AGAIN_MANY = 'Archive them again to end that too.';

/** What doing it again does for `n` sessions its work held back: ends that too. */
export function again(n: number, cleanUp: boolean): string {
  if (cleanUp) return n === 1 ? ARCHIVE_AGAIN : ARCHIVE_AGAIN_MANY;
  return n === 1 ? DONE_AGAIN : DONE_AGAIN_MANY;
}

/** Sessions Mark as done or Archive was held on, by which and the session's key, with when: each
 *  window's own. Held by one, the other doesn't end the work: each is asked again itself. */
const holding = new Map<string, number>();
const holdKey = (key: string, cleanUp: boolean) => `${cleanUp ? 'archive' : 'done'} ${key}`;

/** Notes that work under way held Mark as done (or with `cleanUp`, Archive) on `key` at `at`. */
export function hold(key: string, cleanUp: boolean, at: number): void {
  holding.set(holdKey(key, cleanUp), at);
}

/** Whether Mark as done (or with `cleanUp`, Archive) on `key` now ends work under way too: the
 *  same was held on it a moment ago. Asking uses the hold up. */
export function held(key: string, cleanUp: boolean, now: number): boolean {
  const at = holding.get(holdKey(key, cleanUp));
  holding.delete(holdKey(key, cleanUp));
  return at !== undefined && now - at <= DONE_HOLD_MS;
}

/** Whether its turn left a command or agents running in the background, which hold Mark as done
 *  whatever its status (idle.rs `ending`): a server that's up behind a reply you've read, say. */
export function leftRunning(s: Pick<Session, 'live' | 'background' | 'agents'>): boolean {
  return s.live && (s.background != null || (s.agents?.length ?? 0) > 0);
}

/** Their titles, as a sentence lists them. */
function titles(list: Session[]): string {
  const said = list.map((s) => `“${s.title}”`);
  return said.length > 1 ? `${said.slice(0, -1).join(', ')} and ${said[said.length - 1]}` : (said[0] ?? '');
}

/** Of sessions marked done or archived together, the ones their work under way holds, which stay
 *  picked so that asking again is asked of them, and what to say of those (`still`): at work or
 *  stuck in a turn, or with something left running, as the engine would hold each. */
export function heldByWork(list: Session[]): { kept: Session[]; still: string } {
  const working = list.filter((s) => s.status === 'working' || stuckMidTurn(s));
  const behind = list.filter((s) => !working.includes(s) && leftRunning(s));
  const still = [
    working.length > 0 ? `${titles(working)} ${working.length === 1 ? 'is' : 'are'} still working.` : '',
    behind.length > 0 ? `${titles(behind)} left something running in the background.` : '',
  ];
  return { kept: [...working, ...behind], still: still.filter(Boolean).join(' ') };
}

/** What a window lets Mark as done and Archive do for one session: say how it went, ask about its
 *  helpers, go on from the session as it leaves, and offer an undo (`SessionCan`). */
export type DoneCan = Pick<SessionCan, 'report' | 'doneHelpers' | 'left' | 'undoDone'>;

/** Marks `s` done, or with `cleanUp` archives it, from its menu, its key or a button. Work under
 *  way holds it, and the same again soon after ends that too: a session in a turn, stuck in it or
 *  not, is held here; one that left a command or agents running in the background, by the engine,
 *  which says which. The window goes on to the next only once it isn't held, so that asking again
 *  asks it of this one: gone on already, it was asked of the next (2026-12-24). */
export function finishSession(s: Session, can: DoneCan, cleanUp = false): void {
  const { report } = can;
  const busy = <T>(label: string, work: Promise<T>) => (report.busy ? report.busy(label, work) : work);
  const holds = (why: string) => {
    hold(s.key, cleanUp, Date.now());
    report.info(`${why} ${again(1, cleanUp)}`);
  };
  const stop = held(s.key, cleanUp, Date.now());
  const behind = leftRunning(s) || waitsInBackground(s);
  if (!stop && !behind && (s.status === 'working' || stuckMidTurn(s))) return holds(`“${s.title}” is still working.`);
  const mayHold = !stop && behind;
  const goOn = () => can.left?.(cleanUp ? 'archived' : 'done');
  askingOfHelpers([s], can.doneHelpers, (endHelpers) => {
    if (!mayHold) goOn();
    const asked = mayHold ? sessionDone(s.key, stop, endHelpers, cleanUp) : doneAhead(s.key, stop, undefined, endHelpers, cleanUp);
    busy(`${cleanUp ? 'Archiving' : 'Wrapping up'} ${s.title}…`, asked)
      .then((r) => {
        if (!r.done) return holds(r.message);
        if (mayHold) goOn();
        if (can.undoDone) can.undoDone(r.message);
        else if (r.noted) report.info(r.message);
      })
      .catch((e: unknown) => report.error(errorText(e)));
  });
}
