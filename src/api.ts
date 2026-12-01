// The engine lives in Rust; this is the only place the UI talks to it. Outside Tauri (a
// browser preview of a snapshot), the board comes from ./board.json and actions do nothing.

import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { emit, emitTo, listen } from '@tauri-apps/api/event';
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';
import type { AccountCfg, AccountInfo, AgentsStatus, Analytics, Answers, AtLogin, Attachment, BarFeed, BarNote, Board, CalendarStatus, ChromeProfile, CloseOutcome, Config, ConfigView, DesktopFeed, DesktopPinned, DeviceFound, DevicesView, EditorIcon, ExperimentReport, FolderLook, FoundAccount, Harness, HarnessSchedule, Hearing, HearingStatus, HostedStream, KeptMeeting, MeetingAhead, MeetingFiles, IdlePlan, JevReport, LabelColor, Lane, LineageFeed, ListenAsk, ListeningTail, MarkdownRead, MergeBox, MergeOp, ModeSwitched, Notice, PathKind, PeekOpen, PeekShown, Pending, Profile, PointerProbe, PrAt, PrDetail, PrItem, ResetUsed, ResumeIn, Reviewed, Route, RouteNote, ScheduleOp, ScheduleTimes, Sent, SentState, Session, SessionSpent, Since, SetupView, ShortcutStatus, Side, SideKept, SkillsListed, SnoozeWake, StalePlan, StaleOutcome, Started, StartOptions, StartPlace, StartSpec, Talk, Talked, TerminalFrame, TerminalGlance, TerminalInput, TerminalSize, TerminalTheme, TextFound, Theme, TodoSuggested, TokenReport, Training, TranscriptPage, Unqueued, UpdateView, Verdict, Way, WrittenReview, YourReview } from './types';
import type { PrTab } from './agentReview';
import type { ListenAsked } from './listening';
import type { AgentTask } from './agentTasks';
import type { NewSession } from './newSession';
import type { BoardDoc, BoardOp } from './boards/model';
import type { TodoOp } from './todos';
import { Pushes, type BoardPush } from './boardPush';
import { pageZoom, type ZoomStep } from './zoom';

export const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

export async function getBoard(): Promise<Board> {
  if (inTauri) {
    const board = await invoke<Board>('get_board');
    boardPushes.saw(board);
    return board;
  }
  const res = await fetch('./board.json');
  if (!res.ok) throw new Error('No board.json next to the page. Run the app with `npm run tauri dev`.');
  return (await res.json()) as Board;
}

/** A timing line for ~/Library/Logs/Codealong/perf.log, while `[debug] perf_log` is on. */
export function perfMark(line: string): void {
  if (inTauri) void invoke('perf_mark', { line });
}

/** Hands the page its focus again, after a key typed into a text field while WebKit had the page
 *  as unfocused, which hides the text cursor (caret.ts). */
export async function pageUnfocused(): Promise<void> {
  if (inTauri) await invoke('page_unfocused');
}

/** Where the page has the pointer it rests on and its lists scrolled, for the engine to compare
 *  with macOS and WebKit's drawing side (pointerProbe.ts, pointer.rs). */
export async function pointerProbe(probe: PointerProbe): Promise<void> {
  if (inTauri) await invoke('pointer_probe', { probe });
}

/** Pops up a menu made with `Menu.new` at `at` (a spot on the page) or the pointer, and
 *  resolves when it has closed. The window takes points, which a zoomed page's pixels aren't. */
export async function popupMenu(rid: number, at?: { x: number; y: number }): Promise<void> {
  const z = pageZoom();
  await invoke('popup_menu', { rid, at: at ? { Logical: { x: at.x * z, y: at.y * z } } : null });
}

/** Who in this window hears of each board, and the pushes put together into boards for them
 *  (boardPush.ts): one listener for every `onBoard` here, so each push is put together once. */
const boardTakers = new Set<(board: Board) => void>();
const boardPushes = new Pushes(
  () => invoke<Board>('get_board'),
  (board) => boardTakers.forEach((take) => take(board)),
);
let boardListener: Promise<(() => void) | null> | null = null;

/** A board this window was handed whole (the quick panel's open): what the next push changes. */
export function boardSeen(board: Board): void {
  boardPushes.saw(board);
}

/** Calls `cb` with every board the engine publishes. Returns an unsubscribe function. Tauri
 *  takes a moment to start listening; `listening` is called once it has, so a board read then
 *  can't miss a push that came before the listening began (followBoard.ts). */
export function onBoard(cb: (board: Board) => void, listening?: () => void): () => void {
  if (!inTauri) {
    listening?.();
    return () => {};
  }
  let cancelled = false;
  boardTakers.add(cb);
  // Failing, it hears no pushes, but the window still reads the board once.
  const started = (boardListener ??= listen<BoardPush>('board', (e) => boardPushes.take(e.payload)).catch(() => null));
  void started.then(() => {
    if (!cancelled) listening?.();
  });
  return () => {
    cancelled = true;
    boardTakers.delete(cb);
    // The last one here stops listening, so a window that isn't following isn't sent the pushes.
    if (boardTakers.size === 0 && boardListener === started) {
      boardListener = null;
      void started.then((unlisten) => unlisten?.());
    }
  };
}

/** The installed editors' app icons (editors.rs), drawn once a run. */
export async function editorIcons(): Promise<EditorIcon[]> {
  if (!inTauri) return [];
  return invoke<EditorIcon[]>('editor_icons');
}

export async function openTarget(laneId: string, targetId: string): Promise<void> {
  if (!inTauri) return;
  await invoke('open_target', { laneId, targetId });
}

/** Answers what the terminal of a start that hasn't made its session waits on with one of the
 *  choices its line shows (starting.rs `answer`): what the screen `asked`, and the choice. */
export async function answerStart(at: number, asked: string, number: number, said: string): Promise<void> {
  if (!inTauri) return;
  await invoke('start_answer', { at, asked, number, said });
}

/** Stops a start that hasn't made its session: its tab closed, and nothing waits for it. */
export async function stopStart(at: number): Promise<void> {
  if (!inTauri) return;
  await invoke('start_stop', { at });
}

export async function openConfig(): Promise<void> {
  if (!inTauri) return;
  await invoke('open_config');
}

/** Marks sessions seen. Returns the time of the board that shows it, or null when the engine
 *  didn't say (sessions on other devices). Windows mark seen through ahead.ts, which shows it at once. */
export async function markSeen(keys: string[]): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  return (await invoke<number | null>('mark_seen', { keys })) ?? null;
}

/** Marks sessions unread, each on the device it's on: each is Your turn again until it's seen or
 *  prompted. Returns the time of the board that shows it, as `markSeen` does; windows mark unread
 *  through ahead.ts, which shows it at once. */
export async function markUnread(keys: string[]): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  return (await invoke<number | null>('mark_unread', { keys })) ?? null;
}

/** Snoozes sessions until `until` (ms since the epoch), or wakes them now with null, each on the
 *  device it's on; with `wake` (or legacy `room`), wakes early when that event happens, `until` at
 *  the latest. Returns the time of the board that shows it, as `markSeen` does, and rejects with
 *  why when a device didn't; windows snooze through ahead.ts. */
export async function snoozeSessions(keys: string[], until: number | null, room = false, wake?: SnoozeWake): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  const wakeOn = wake ?? (room ? 'room' : undefined);
  const forRoom = room || wakeOn === 'room';
  return (await invoke<number | null>('snooze_sessions', { keys, until, ...(forRoom && { room: true }), ...(wakeOn && { wake: wakeOn }) })) ?? null;
}

/** Sets sessions that need you aside until their side conversations answer, each on the device
 *  it's on. Returns the time of the board that shows it, as `markSeen` does, and rejects with why
 *  when a device didn't; windows set them aside through ahead.ts. */
export async function asideSessions(keys: string[]): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  return (await invoke<number | null>('aside_sessions', { keys })) ?? null;
}

/** Quiets sessions, or makes them heard again with false, each on the device it's on: a quiet
 *  one's turns don't wait on you. Returns the time of the board that shows it, as `markSeen`
 *  does, and rejects with why when a device didn't; windows quiet through ahead.ts. */
export async function quietSessions(keys: string[], quiet: boolean): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  return (await invoke<number | null>('quiet_sessions', { keys, quiet })) ?? null;
}

/** Puts labels on sessions and takes others off, by name, each on the device it's on, whose labels
 *  they are: a name that's no label there yet is made one. Returns the time of the board that shows
 *  it, as `markSeen` does, and rejects with why when a device didn't; windows label through
 *  ahead.ts. */
export async function labelSessions(keys: string[], add: string[], remove: string[]): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  return (await invoke<number | null>('label_sessions', { keys, add, remove })) ?? null;
}

/** Moves sessions to the top of what waits on you, or back to their places with false, each on
 *  the device it's on: every queue goes to them first until you take them up. Returns the time of
 *  the board that shows it, as `markSeen` does, and rejects with why when a device didn't; windows
 *  move them through ahead.ts. */
export async function raiseSessions(keys: string[], raised: boolean): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  return (await invoke<number | null>('raise_sessions', { keys, raised })) ?? null;
}

/** Makes helpers sessions of your own, for good, each on the device it's on (Session.helper).
 *  Returns the time of the board that shows it, and rejects with why when a device didn't. */
export async function ownSessions(keys: string[]): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  return (await invoke<number | null>('own_sessions', { keys })) ?? null;
}

/** Snoozes your review of PRs (`owner/name#number`) until `until`, or wakes them now with null.
 *  Returns the time of the board that shows it, as `markSeen` does; windows snooze through
 *  ahead.ts. */
/** Turns telling a PR's primary session what happens on it on or off for that PR (nudges.rs),
 *  by its key (`owner/name#number`). The board that follows says so (`PrItem.nudge`). */
export async function setPrNudge(key: string, on: boolean): Promise<void> {
  if (!inTauri) return;
  await invoke('set_pr_nudge', { key, on });
}

/** Starts or stops watching a PR, by its key: its nudge then tells of everything (prlinks.rs
 *  `set_watch`). The board that follows says so (`PrItem.watched`). */
export async function setPrWatch(key: string, on: boolean): Promise<void> {
  if (!inTauri) return;
  await invoke('set_pr_watch', { key, on });
}

/** Makes a session the PR's primary one, the one a nudge tells (prlinks.rs `set_primary`), by
 *  their keys. The board that follows says so (`PrItem.primary`). */
export async function setPrPrimary(key: string, session: string): Promise<void> {
  if (!inTauri) return;
  await invoke('set_pr_primary', { key, session });
}

export async function snoozeReviews(keys: string[], until: number | null, wake?: SnoozeWake): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  return (await invoke<number | null>('snooze_reviews', { keys, until, ...(wake && { wake }) })) ?? null;
}

export async function refresh(): Promise<void> {
  if (!inTauri) return;
  await invoke('refresh');
}

/** A PR's description, reviews and changed files. */
export async function prDetail(repo: string, number: number): Promise<PrDetail> {
  if (!inTauri) throw new Error('PR details need the app.');
  return invoke<PrDetail>('pr_detail', { repo, number });
}

/** What changed on a PR's branch from commit `from` to `to` (github.rs `since`). */
export async function prSince(repo: string, from: string, to: string): Promise<Since> {
  if (!inTauri) throw new Error('PR changes need the app.');
  return invoke<Since>('pr_since', { repo, from, to });
}

/** The reviews Codealong's agent wrote of a PR, the latest first (autoreview.rs `written`). */
export async function prAgentReviews(key: string): Promise<WrittenReview[]> {
  if (!inTauri) return [];
  return invoke<WrittenReview[]>('pr_agent_reviews', { key });
}

/** A PR the board doesn't list, for a link to it: what GitHub says of it, with the worktrees and
 *  sessions here that worked on it. */
export async function prCard(repo: string, number: number): Promise<PrItem> {
  if (!inTauri) throw new Error('PR details need the app.');
  return invoke<PrItem>('pr_card', { repo, number });
}

/** Which of a PR's comments ask for a change, by comment id, from Jev. Empty while that's off. */
export async function prCommentAsks(title: string, project: string | null, comments: { id: string; author: string; body: string; path: string | null }[]): Promise<Record<string, number>> {
  if (!inTauri || comments.length === 0) return {};
  return (await invoke<Record<string, number> | null>('pr_comment_asks', { title, project, comments })) ?? {};
}

/** Reviews a PR as you: approves it, comments on it or asks for changes, with `body` as the
 *  review's text (a comment or a request for changes needs some). With a draft review of yours
 *  on it, that's what's submitted, `body` going before its text. */
export async function reviewPr(repo: string, number: number, verdict: Verdict, body: string, agents = false): Promise<Reviewed> {
  if (!inTauri) throw new Error('Reviewing needs the app.');
  // An engine from before drafts were submitted answers nothing. With `agents`, the agent's review
  // is what's submitted, `body` before it (autoreview.rs `submit_now`).
  return (await invoke<Reviewed | null>('review_pr', { repo, number, verdict, body, agents })) ?? { draft: null };
}

/** Hands a PR of yours' latest agent review to its primary session (autoreview.rs
 *  `send_now`). */
export async function sendAgentReview(key: string): Promise<void> {
  if (!inTauri) throw new Error('Sending a review needs the app.');
  await invoke('send_agent_review', { key });
}

/** Starts Codealong's own review of a PR now, as Review with… asks (autoreview.rs `review_now`):
 *  on `account`, else on the reviewer Settings names. */
export async function reviewNow(key: string, account: string | null): Promise<void> {
  if (!inTauri) throw new Error('Reviewing needs the app.');
  await invoke('review_pr_now', { key, account });
}

/** Tries a PR's agent review that didn't get done again (autoreview.rs `again`): posts a review
 *  that wasn't posted, else reviews the PR again. Resolves with what it did, in a sentence. */
export async function reviewAgain(key: string): Promise<string> {
  if (!inTauri) throw new Error('Reviewing needs the app.');
  return invoke<string>('review_pr_again', { key });
}

/** Your review of a PR on GitHub: your draft with its comments, and the agent's you submitted. */
export async function prDraft(repo: string, number: number): Promise<YourReview> {
  if (!inTauri) return { draft: null, submitted: null };
  return (await invoke<YourReview | null>('pr_draft', { repo, number })) ?? { draft: null, submitted: null };
}

/** Gives your draft review of a PR the text `text`. */
export async function editDraft(repo: string, number: number, text: string): Promise<void> {
  if (!inTauri) throw new Error('Editing a review needs the app.');
  await invoke('edit_draft', { repo, number, text });
}

/** Gives a comment of your draft review the text `body`. */
export async function editDraftComment(id: string, body: string): Promise<void> {
  if (!inTauri) throw new Error('Editing a review needs the app.');
  await invoke('edit_draft_comment', { id, body });
}

/** Takes a comment out of your draft review. */
export async function dropDraftComment(id: string): Promise<void> {
  if (!inTauri) throw new Error('Editing a review needs the app.');
  await invoke('drop_draft_comment', { id });
}

/** What a PR's merge box offers you, as GitHub's has it. */
export async function mergeBox(repo: string, number: number): Promise<MergeBox> {
  if (!inTauri) throw new Error('Merging needs the app.');
  return invoke<MergeBox>('merge_box', { repo, number });
}

/** What the merge box's act did: what GitHub couldn't do after (a branch that stayed), and for a
 *  merge, the time of the first board that shows the PR merged. For Merge and done…, what marking
 *  its session done said, or why it wasn't done. */
export interface MergeDone {
  note: string | null;
  shownAt: number | null;
  done?: Done;
  doneError?: string;
}

/** Does what the merge box asked to PR `number` of `repo` (node id `id`) as you, once GitHub has
 *  done it, and with `done` (Merge and done…) marks that session done once it's merged. A merge
 *  goes through ahead.ts `mergeAhead`, which shows it at once. */
export async function mergePr(repo: string, number: number, id: string, op: MergeOp, done?: string, helpers: HelpersChosen = NONE_CHOSEN): Promise<MergeDone> {
  if (!inTauri) throw new Error('Merging needs the app.');
  return invoke<MergeDone>('merge_pr', { repo, number, id, op, done: done ?? null, endHelpers: helpers.end, keepHelpers: helpers.keep });
}

export async function reviewInCodex(url: string): Promise<void> {
  if (!inTauri) return;
  await invoke('review_in_codex', { url });
}

/** Opens a web link in the browser. */
export async function openUrl(url: string): Promise<void> {
  if (!inTauri) {
    window.open(url, '_blank', 'noopener');
    return;
  }
  await invoke('open_url', { url });
}

/** Chrome's profiles, in its picker's order: none when Chrome isn't set up here, or outside the
 *  app. */
export async function chromeProfiles(): Promise<ChromeProfile[]> {
  if (!inTauri) return [];
  return invoke<ChromeProfile[]>('chrome_profiles');
}

/** Opens a web link in one of Chrome's profiles, by its folder. */
export async function openInChrome(url: string, profile: ChromeProfile): Promise<void> {
  if (!inTauri) return;
  await invoke('open_in_chrome', { url, dir: profile.dir });
}

/** What opening one of a PR's changed files in your editor asks (prdiff.rs `Ask`). */
export interface PrFileAsk {
  /** The PR, `owner/name#number`. */
  pr: string;
  path: string;
  /** Its path before a rename. */
  previous?: string | null;
  status: string;
  /** As a diff beside where its branch began, or the file at `line` in the worktree that holds the PR. */
  how: 'diff' | 'file';
  line?: number | null;
  /** The commit a diff's side before is read at in place of where its branch began: the one your
   *  last review was of, while Changes shows what changed since (`path`, `previous` and `status`
   *  are then the comparison's). */
  since?: string | null;
}

/** Opens one of a PR's changed files in your editor (prdiff.rs): it can wait on GitHub for the
 *  file's two sides. */
export async function openPrFile(ask: PrFileAsk): Promise<void> {
  if (!inTauri) return;
  await invoke('open_pr_file', { ask });
}

/** Runs a command for a session in Codealong's terminal (reusing its idle runner unless `fresh`)
 *  or a new tab of your terminal in `folder`, as you, and has the session told what it printed
 *  once it ends (actions.rs `run_command`): one led by `!` as its box takes one, run as typed, or
 *  with `block` a shell block from its conversation, run without its comments (runcode.rs).
 *  Resolves with how it went, in a sentence. */
export async function runCommand(key: string, folder: string, text: string, block = false, fresh = false): Promise<string> {
  if (!inTauri) throw new Error('Running a command needs the app.');
  return invoke<string>('run_command', { key, folder, text, block, fresh });
}

/** What a new terminal's shell takes as a command's first word: the programs on its PATH and a
 *  few of the shell's own (runcode.rs `commands`). */
export async function shellCommands(): Promise<string[]> {
  if (!inTauri) return [];
  return (await invoke<string[] | null>('shell_commands')) ?? [];
}

/** Opens a project in a window of its own, or brings that window forward; with `another`
 *  (File › New window), always opens one more. */
export async function openProjectWindow(project: string, another = false): Promise<void> {
  if (!inTauri) return;
  await invoke('open_project_window', { project, another });
}

/** Calls `cb` when File › New window asks this window for another one like it. */
export function onNewWindow(cb: () => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void getCurrentWebviewWindow()
    .listen('new-window', () => cb())
    .then((u) => {
      if (cancelled) u();
      else unlisten = u;
    });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Whether this window has the keyboard, as the OS has it (lib.rs `window_keys`). */
export async function windowKeys(): Promise<boolean> {
  return invoke<boolean>('window_keys');
}

/** Calls `cb` as this window gets the keyboard and as it loses it, as macOS says: Tauri's focus
 *  events, from AppKit's became-key and resigned-key notifications. Not as `document.hasFocus()`
 *  says, which a window that floats keeps true while it doesn't have it, so its page still gets
 *  the pointer (os/windows/macos.rs `is_key`). `listening` once it hears them, as `onBoard`'s: a
 *  read of where the keyboard is (`windowKeys`) is only as new as that. */
export function onWindowKeys(cb: (has: boolean) => void, listening?: () => void): () => void {
  if (!inTauri) {
    listening?.();
    return () => {};
  }
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void getCurrentWebviewWindow()
    .onFocusChanged((e) => cb(e.payload))
    .then(
      (u) => {
        if (cancelled) u();
        else {
          unlisten = u;
          listening?.();
        }
      },
      // Failing, it hears no events, but the window still asks once.
      () => {
        if (!cancelled) listening?.();
      },
    );
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Calls `cb` when File › Close idle sessions… asks this window to show its dialog. */
export function onCloseIdle(cb: () => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void getCurrentWebviewWindow()
    .listen('close-idle', () => cb())
    .then((u) => {
      if (cancelled) u();
      else unlisten = u;
    });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Calls `cb` when File › Close stale terminals… asks this window to show its dialog. */
export function onCloseStale(cb: () => void): () => void {
  return onWindowEvent('close-stale', () => cb());
}

/** View › Analytics… (⇧⌘U), sent to the front board window (lib.rs `add_usage_menu`). */
export function onUsageMenu(cb: () => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void getCurrentWebviewWindow()
    .listen('usage', () => cb())
    .then((u) => {
      if (cancelled) u();
      else unlisten = u;
    });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Codealong's website, which Help › Codealong Website opens. */
export const WEBSITE = 'https://www.codealong.com';

/** Help › Codealong Website, sent to the front board window (lib.rs `add_help_menu`). */
export function onWebsiteMenu(cb: () => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void getCurrentWebviewWindow()
    .listen('website', () => cb())
    .then((u) => {
      if (cancelled) u();
      else unlisten = u;
    });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Which sessions have sat idle for `afterMs` with nothing asked of you, and which stay open;
 *  with `archive`, the ones that can't close are listed to be archived only. */
/** Your part in the work over the last `days` days, for one account or all (analytics.rs). */
export async function analyticsReport(days: number, account: string | null): Promise<Analytics> {
  if (!inTauri) throw new Error('The ledger needs the app.');
  return invoke<Analytics>('analytics_report', { days, account });
}

/** Experiment runs and leaderboard (experiments/report.rs). */
export async function experimentReport(experiment: string | null = null): Promise<ExperimentReport> {
  if (!inTauri) throw new Error('Experiments need the app.');
  return invoke<ExperimentReport>('experiment_report', { experiment });
}

/** What sessions used and cost in the last `days` days, for one account or all (ledger.rs). */
export async function tokenReport(days: number, account: string | null): Promise<TokenReport> {
  if (!inTauri) throw new Error('The token ledger needs the app.');
  return invoke<TokenReport>('token_report', { days, account });
}

/** What one session used and cost, by model. */
export async function sessionTokens(key: string): Promise<SessionSpent> {
  if (!inTauri) throw new Error('The token ledger needs the app.');
  return invoke<SessionSpent>('session_tokens', { key });
}

export async function idleSessions(afterMs: number, archive: boolean): Promise<IdlePlan> {
  if (!inTauri) return { afterMs, archive, close: [], kept: [] };
  return invoke<IdlePlan>('idle_sessions', { afterMs, archive });
}

/** Closes these sessions, each checked again first, and with `archive` archives them. */
export async function closeIdleSessions(keys: string[], afterMs: number, archive: boolean): Promise<CloseOutcome[]> {
  if (!inTauri) return [];
  return invoke<CloseOutcome[]>('close_idle_sessions', { keys, afterMs, archive });
}

/** The terminal tabs nothing was typed or printed in for `afterMs` (stale.rs). */
export async function staleTerminals(afterMs: number): Promise<StalePlan> {
  if (!inTauri) return { afterMs, tabs: [], fresh: 0 };
  return invoke<StalePlan>('stale_terminals', { afterMs });
}

/** Closes these tabs, each looked at again first. */
export async function closeStaleTerminals(keys: string[], afterMs: number): Promise<StaleOutcome[]> {
  if (!inTauri) return [];
  return invoke<StaleOutcome[]>('close_stale_terminals', { keys, afterMs });
}

/** Closes one session: its terminal tab, or a background job stopped. Says what happened. */
export async function closeSession(key: string): Promise<string> {
  if (!inTauri) return '';
  return invoke<string>('close_session', { key });
}

/** What being done with a session came to (actions.rs `done`): whether it was done, or held by
 *  work under way that `stop` would end too, what happened in a sentence, and the time of the
 *  board that shows it. */
export interface Done {
  done: boolean;
  message: string;
  /** Something didn't go as asked: a terminal left open, or one that didn't close. */
  noted?: boolean;
  at?: number | null;
}

/** What you chose for a session's helpers whose work isn't over (lanes.ts `unfinished`) as it's
 *  marked done, by their keys, as you were shown them: those to end with it, and those to make
 *  your own. The engine makes the rest of those yours (actions.rs `ends_with_it`). */
export interface HelpersChosen {
  end: string[];
  keep: string[];
}

/** Nothing chosen: the engine's own way (`HelpersChosen`). */
export const NONE_CHOSEN: HelpersChosen = { end: [], keep: [] };

/** Done with a session: it ends as far as Codealong can end it (its terminal tab closes, its
 *  background job stops), and is marked seen and archived. `stop` ends work under way too, and
 *  its helpers go as `helpers` chose. */
export async function sessionDone(key: string, stop: boolean, helpers: HelpersChosen = NONE_CHOSEN): Promise<Done> {
  if (!inTauri) return { done: true, message: '', at: null };
  return invoke<Done>('session_done', { key, stop, endHelpers: helpers.end, keepHelpers: helpers.keep });
}

/** Archives or unarchives a session; Codex threads are archived in Codex itself. Returns the
 *  time of the board that shows it, as `markSeen` does. */
export async function archiveSession(key: string, archived: boolean): Promise<number | null> {
  if (!inTauri) return null;
  return (await invoke<number | null>('archive_session', { key, archived })) ?? null;
}

/** Names a session where its harness keeps its name, so the harness shows it too. Returns the
 *  time of the board that shows it, as `markSeen` does. */
export async function renameSession(key: string, name: string): Promise<number | null> {
  if (!inTauri) return null;
  return (await invoke<number | null>('rename_session', { key, name })) ?? null;
}

/** Takes away the replies suggested for a session, on the device it's on. Returns the time of the
 *  board that shows it, as `markSeen` does. */
export async function dismissSuggestions(key: string): Promise<number | null> {
  if (!inTauri) return null;
  return (await invoke<number | null>('dismiss_suggestions', { key })) ?? null;
}

/** Tells every window about a change shown ahead of the engine (ahead.ts). */
export function emitAhead<T>(event: T): void {
  if (inTauri) void emit('ahead', event);
}

/** Calls `cb` with what other windows say about their changes shown ahead of the engine. */
export function onAhead<T>(cb: (event: T) => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void listen<T>('ahead', (e) => cb(e.payload)).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** A notice from a window that doesn't draw them (the bar, the quick panel, the peek…), or its
 *  end, for the windows that do (notices.ts). */
export type WindowNotice = { notice: Notice } | { clear: string };

/** Hands a notice, or its end, to the windows that draw them. */
export function emitNotice(m: WindowNotice): void {
  if (inTauri) void emit('window-notice', m);
}

/** Calls `cb` with the notices other windows hand on, and their ends. */
export function onWindowNotice(cb: (m: WindowNotice) => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void listen<WindowNotice>('window-notice', (e) => cb(e.payload)).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Saves the whole pinned list, in order. */
export async function setPinned(keys: string[]): Promise<void> {
  if (!inTauri) return;
  await invoke('set_pinned', { keys });
}

/** Saves the whole list of pinned worktrees (lane ids), in order. */
/** Sets a worktree's preview URL and the Chrome profile it opens in over its project's (null
 *  for the project's), or clears them with a null URL. Resolves with the time of the board that
 *  shows it, or null when the engine didn't say in time. */
export async function setPreview(laneId: string, url: string | null, port: number | null, chromeProfile: string | null): Promise<number | null> {
  if (!inTauri) return null;
  return invoke<number | null>('set_preview', { laneId, url, port, chromeProfile });
}

/** Marks a worktree reusable or not (reusable.rs). Resolves with the time of the board that
 *  shows it, or null when the engine didn't say in time. */
export async function setReusable(laneId: string, on: boolean): Promise<number | null> {
  if (!inTauri) return null;
  return invoke<number | null>('set_reusable', { laneId, on });
}

/** What removing a worktree came to, or with `dryRun` would (actions.rs `remove_worktree`):
 *  whether it's gone (or can go), what happened in a sentence, and what ran (or would), in order.
 *  `noted` when it went but not all as asked (the rest of the repo's teardown failed), which the
 *  message says. */
export interface Removal {
  removed: boolean;
  message: string;
  steps: string[];
  noted?: boolean;
}

/** Removes a worktree when nothing in it would be lost, through the repo's own WorktreeRemove
 *  hook when it has one (the engine's cleanup.rs), on the device it's on; with `dryRun`, only
 *  says whether it can go and what would run. One that stays answers why, `removed` false. */
export async function removeWorktree(laneId: string, dryRun: boolean): Promise<Removal> {
  if (!inTauri) return { removed: false, message: '', steps: [] };
  return invoke<Removal>('remove_worktree', { laneId, dryRun });
}

export async function setPinnedWorktrees(ids: string[]): Promise<void> {
  if (!inTauri) return;
  await invoke('set_pinned_worktrees', { ids });
}

/** Saves the whole list of pinned PRs (`owner/name#number`), in order. */
export async function setPinnedPrs(keys: string[]): Promise<void> {
  if (!inTauri) return;
  await invoke('set_pinned_prs', { keys });
}

export async function refreshUsage(): Promise<void> {
  if (!inTauri) return;
  await invoke('refresh_usage');
}

export async function getAccounts(): Promise<AccountInfo[]> {
  if (inTauri) return invoke<AccountInfo[]>('get_accounts');
  const res = await fetch('./accounts.json');
  return res.ok ? ((await res.json()) as AccountInfo[]) : [];
}

/** Keeps where a start from the quick panel opened as `start` for its accounts in config.toml,
 *  which `codealong start` goes by too (start.rs `keep_place`). */
export async function keepStartPlace(accounts: string[], place: StartPlace): Promise<void> {
  if (!inTauri) return;
  await invoke('keep_start_place', { accounts, place });
}

/** Sets `[sessions] show_started`: whether a session the quick panel starts in the background or
 *  in Codealong is shown in the main window as it starts. */
export async function keepShowStarted(on: boolean): Promise<void> {
  if (!inTauri) return;
  await invoke('keep_show_started', { on });
}

export async function saveAccounts(accounts: AccountCfg[]): Promise<void> {
  if (!inTauri) throw new Error('Saving accounts needs the app.');
  await invoke('save_accounts', { accounts });
}

/** Puts the accounts in config.toml in this order, the usage bar's: those not named keep their
 *  places (config.rs `with_account_order`). */
export async function orderAccounts(accounts: string[]): Promise<void> {
  if (!inTauri) return;
  await invoke('order_accounts', { accounts });
}

/** Accounts on this Mac that config.toml doesn't list. */
export async function foundAccounts(): Promise<FoundAccount[]> {
  if (inTauri) return invoke<FoundAccount[]>('found_accounts');
  const res = await fetch('./found.json');
  return res.ok ? ((await res.json()) as FoundAccount[]) : [];
}

/** What the setup wizard offers: the accounts on this Mac and the folders to search for repos. */
export async function setupView(): Promise<SetupView> {
  if (inTauri) return invoke<SetupView>('setup_view');
  const res = await fetch('./setup.json');
  if (!res.ok) throw new Error('No setup.json next to the page.');
  return (await res.json()) as SetupView;
}

/** Whether the main window shows the setup wizard by itself: a first run's, until it's finished
 *  or skipped. */
export async function setupNeeded(): Promise<boolean> {
  if (!inTauri) return false;
  return invoke<boolean>('setup_needed');
}

/** The setup wizard was finished or skipped: it shows again only from the app menu. */
export async function finishSetup(): Promise<void> {
  if (!inTauri) return;
  await invoke('finish_setup');
}

/** Opens a native folder picker attached to this window, starting in your home folder, and
 *  returns the folders picked as config.toml writes them (`~` for home); empty when cancelled. */
export async function pickFolders(): Promise<string[]> {
  if (!inTauri) return [];
  return (await invoke<string[] | null>('pick_folders')) ?? [];
}

/** Calls `cb` when the app menu's Set up Codealong… asks the main window for the wizard. */
export function onSetupMenu(cb: () => void): () => void {
  return onWindowEvent<null>('setup', () => cb());
}

/** The settings as parsed and config.toml as written. */
export async function getConfig(): Promise<ConfigView> {
  if (inTauri) return invoke<ConfigView>('get_config');
  const res = await fetch('./config.json');
  if (!res.ok) throw new Error('No config.json next to the page.');
  return (await res.json()) as ConfigView;
}

/** Saves every setting, in place in config.toml. */
export async function saveConfig(config: Config): Promise<void> {
  if (!inTauri) throw new Error('Saving settings needs the app.');
  await invoke('save_config', { config });
}

/** Takes what a repo's team suggests in its `.codealong/config.toml` on `branch`: written into
 *  your settings for that repo in config.toml. */
export async function takeTeamSettings(repo: string, branch: string): Promise<void> {
  if (!inTauri) throw new Error('Taking team settings needs the app.');
  await invoke('take_team_settings', { repo, branch });
}

/** Opens a repo's `.codealong/config.toml` from its main checkout in the editor. */
export async function openTeamFile(repo: string): Promise<void> {
  if (!inTauri) throw new Error('Opening a file needs the app.');
  await invoke('open_team_file', { repo });
}

/** What a folder typed in the quick panel's worktree menu is: there or not, on the board or not,
 *  and the folders whose names start with what's typed. */
export async function lookFolder(typed: string): Promise<FolderLook | null> {
  if (!inTauri) return null;
  return invoke<FolderLook>('look_folder', { typed });
}

/** Makes the folder typed when it isn't there, puts it in `project` in config.toml (a project of
 *  its own with none) and answers its worktree's id once the board has it. */
export async function addFolder(typed: string, project: string | null): Promise<string> {
  if (!inTauri) throw new Error('Adding a folder needs the app.');
  return invoke<string>('add_folder', { typed, project });
}

/** Saves config.toml as typed, once it parses. */
/** Plays a sound `[sounds]` can name, at a volume in percent: Settings › Sounds' play button. */
export async function playSound(name: string, volume: number): Promise<void> {
  if (!inTauri) return;
  await invoke('play_sound', { name, volume });
}

export async function saveConfigText(text: string): Promise<void> {
  if (!inTauri) throw new Error('Saving settings needs the app.');
  await invoke('save_config_text', { text });
}

/** Where automatic updates stand; `null` outside the app. */
export async function updateStatus(): Promise<UpdateView | null> {
  if (!inTauri) return null;
  return invoke<UpdateView>('update_status');
}

/** Looks for a newer release now; `onUpdateStatus` hears how it goes. */
export async function checkForUpdates(): Promise<void> {
  if (inTauri) await invoke('check_for_updates');
}

/** Quits and opens the version an update put in place. */
export async function restartToUpdate(): Promise<void> {
  if (inTauri) await invoke('restart_to_update');
}

/** Whether the app opens when you log in, as the system has it; `null` outside the app. */
export async function openAtLogin(): Promise<AtLogin | null> {
  if (!inTauri) return null;
  return invoke<AtLogin>('open_at_login');
}

/** Has the app open when you log in, or not; how it stands after. */
export async function setOpenAtLogin(on: boolean): Promise<AtLogin> {
  if (!inTauri) throw new Error('Opening at login needs the app.');
  return invoke<AtLogin>('set_open_at_login', { on });
}

/** Whether a terminal's app is kept awake behind other windows, as the system has it (os/naps.rs);
 *  `null` for one macOS doesn't nap (tmux, or off macOS), or outside the app. */
export async function terminalAwake(terminal: string): Promise<boolean | null> {
  if (!inTauri) return null;
  return invoke<boolean | null>('terminal_awake', { terminal });
}

/** Keeps a terminal's app awake behind other windows, or lets macOS nap it again, from the next
 *  time it opens; how it stands after. */
export async function setTerminalAwake(terminal: string, awake: boolean): Promise<boolean | null> {
  if (!inTauri) throw new Error('Keeping a terminal awake needs the app.');
  return invoke<boolean | null>('set_terminal_awake', { terminal, awake });
}

/** Calls `cb` whenever where updates stand changes, and `listening` once it hears them, so a
 *  read made then misses no change after it. */
export function onUpdateStatus(cb: (view: UpdateView) => void, listening?: () => void): () => void {
  if (!inTauri) {
    listening?.();
    return () => {};
  }
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void listen<UpdateView>('update-status', (e) => cb(e.payload)).then(
    (u) => {
      if (cancelled) return u();
      unlisten = u;
      listening?.();
    },
    // No changes heard, but where updates stand is still read once.
    () => {
      if (!cancelled) listening?.();
    },
  );
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Calls `cb` when the app menu's Check for updates… asks this window to show how it goes. */
export function onCheckUpdates(cb: () => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void getCurrentWebviewWindow()
    .listen('check-updates', () => cb())
    .then((u) => {
      if (cancelled) u();
      else unlisten = u;
    });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Zooms every board window a step, saved to config.toml (src-tauri/src/zoom.rs); answers the
 *  zoom, in percent. */
export async function zoomWindows(step: ZoomStep): Promise<number> {
  if (!inTauri) throw new Error('Zooming needs the app.');
  return invoke<number>('zoom', { step });
}

/** Calls `cb` when View's Zoom in, Zoom out or Actual size asks this window to zoom. */
export function onZoomMenu(cb: (step: ZoomStep) => void): () => void {
  return onWindowEvent<ZoomStep>('zoom', cb);
}

/** View › Reload (⌘R), sent to the front board window or the waiting window (lib.rs
 *  `add_reload_menu`). */
export function onReloadMenu(cb: () => void): () => void {
  return onWindowEvent('reload', () => cb());
}

/** Calls `cb` when the app menu's Settings… asks this window to open Settings. */
export function onSettings(cb: () => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void getCurrentWebviewWindow()
    .listen('settings', () => cb())
    .then((u) => {
      if (cancelled) u();
      else unlisten = u;
    });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Opens a terminal window that signs the account in. */
export async function signIn(name: string): Promise<void> {
  if (!inTauri) return;
  await invoke('sign_in', { name });
}

/** Turns training off for an account at its provider, answering where it stands after. */
export async function stopTraining(name: string): Promise<Training> {
  if (!inTauri) throw new Error('Turning training off needs the app.');
  return invoke<Training>('stop_training', { name });
}

/** Uses one of an account's limit resets, `credit` when it names one, answering how it went (not
 *  `useReset`: a name starting with `use` reads as a hook). */
export async function spendReset(name: string, credit?: string): Promise<ResetUsed> {
  if (!inTauri) throw new Error('Using a reset needs the app.');
  return invoke<ResetUsed>('use_reset', { name, credit: credit ?? null });
}

/** The `codealong` command link and the agent skill per account, for Settings › Agents. */
export async function agentsStatus(): Promise<AgentsStatus> {
  if (!inTauri) throw new Error('Reading the agent tools needs the app.');
  return invoke<AgentsStatus>('agents_status');
}

/** Links the command and installs the skill for the named accounts; returns the new state. */
/** Gives the new account `to` what you made yourself in `from`'s folder (calls.rs
 *  `copy_account_settings`), replacing nothing there. */
export async function copyAccountSettings(from: string, to: string): Promise<void> {
  if (!inTauri) throw new Error('Copying settings needs the app.');
  await invoke('copy_account_settings', { from, to });
}

export async function installAgents(command: boolean, accounts: string[]): Promise<AgentsStatus> {
  if (!inTauri) throw new Error('Installing the agent tools needs the app.');
  return invoke<AgentsStatus>('install_agents', { command, accounts });
}

/** Where each account can start a session, for the new-session sheet. */
export async function startOptions(): Promise<StartOptions> {
  if (inTauri) return invoke<StartOptions>('start_options');
  const res = await fetch('./start-options.json');
  return res.ok ? ((await res.json()) as StartOptions) : { accounts: [], codexProjects: [], claudeModels: [] };
}

/** Where each account on another of your devices can start a session, asked of that device. */
export async function deviceStartOptions(device: string): Promise<StartOptions> {
  if (inTauri) return invoke<StartOptions>('device_start_options', { device });
  return startOptions();
}

/** Starts a session in a worktree: in the terminal, or in the Claude or Codex app. */
export async function startSession(spec: StartSpec): Promise<Started | null> {
  if (!inTauri) throw new Error('Starting a session needs the app.');
  return invoke<Started | null>('start_session', { spec });
}

/** Forks a session: the copy goes on from what it had written. Into a new terminal in its
 *  folder, or, `background`, where no window comes forward (a background job, or a session a
 *  service or Codealong runs), on `prompt` when there's one. With `from`, a prompt of yours'
 *  cursor, the copy goes only up to just before that prompt and starts on `prompt` in its place
 *  (start.rs `fork_from`). With `side`, one of its side conversations' id, the background copy is
 *  told what was said there first (side.rs `fork_prompt`). */
export async function forkSession(key: string, { background = false, prompt = '', from, side }: { background?: boolean; prompt?: string; from?: number; side?: string } = {}): Promise<Started | null> {
  if (!inTauri) throw new Error('Forking a session needs the app.');
  return invoke<Started | null>('fork_session', { key, background, prompt, from, side });
}

/** Optional launch and lifecycle settings for a cross-provider or customized handoff. */
export interface MoveOptions {
  model?: string | null;
  effort?: string | null;
  place?: StartPlace | null;
  prompt?: string;
  /** Keep the original session running and unarchived (non-destructive handoff copy). */
  keep?: boolean;
}

/** Moves or hands off a session to `account` (same harness or cross-provider, handoff.rs):
 *  same-harness Claude Code moves keep lossless `--resume --fork-session`; every other pair or
 *  customized handoff launches a fresh session seeded with a handoff brief and transcript file. */
export async function moveSession(key: string, account: string, opts?: MoveOptions): Promise<Started | null> {
  if (!inTauri) throw new Error('Moving a session needs the app.');
  const params: Record<string, unknown> = { key, account };
  if (opts?.model) params.model = opts.model;
  if (opts?.effort) params.effort = opts.effort;
  if (opts?.place) params.place = opts.place;
  if (opts?.prompt?.trim()) params.prompt = opts.prompt.trim();
  if (opts?.keep) params.keep = true;
  return invoke<Started | null>('move_session', params);
}

/** Moves a session to the worktree `laneId` (start.rs `move_to_folder`), or to a new chat when
 *  that's Codealong's chats: it's closed where it runs and goes on there as itself. */
export async function moveSessionTo(key: string, laneId: string): Promise<Started | null> {
  if (!inTauri) throw new Error('Moving a session needs the app.');
  return invoke<Started | null>('move_session', { key, lane: laneId });
}

/** Asks something about a session on the side (side.rs): a throwaway copy of its conversation
 *  answers, and the session carries on, unaware. Asked as one of its side conversations is read
 *  (`from`, its id), it goes on in that one. Resolves with the side conversation, the question in
 *  it; the answer comes through `onSide`. */
export async function sideAsk(key: string, text: string, from: string | null, seen = false): Promise<Side> {
  if (!inTauri) throw new Error('A side conversation needs the app.');
  return invoke<Side>('side_ask', { key, text, from, seen });
}

/** A session's side conversation, if it has one. */
export async function sideGet(key: string): Promise<Side | null> {
  if (!inTauri) return null;
  return invoke<Side | null>('side_get', { key });
}

/** The side conversations kept for a session, the latest first: the open one too, as far as it's
 *  been answered. */
export async function sidePast(key: string): Promise<SideKept[]> {
  if (!inTauri) return [];
  return invoke<SideKept[]>('side_past', { key });
}

/** Forgets a kept side conversation. */
export async function sideForget(key: string, id: string): Promise<void> {
  if (!inTauri) return;
  await invoke('side_forget', { key, id });
}

/** Closes a session's side conversation: a copy that's answering answers what it was asked and
 *  then ends (side.rs `close`), and what was said is kept to read. */
export async function sideClose(key: string): Promise<void> {
  if (!inTauri) return;
  await invoke('side_close', { key });
}

/** Asks about a PR (its key, `owner/name#number`) in a conversation of its own on `account`, on
 *  `model` and at `effort` where they're picked (side.rs `ask_pr`): an agent that reads the PR and
 *  its code and changes nothing. Returns the conversation with the question in it; the answer
 *  comes through `onSide`. A conversation that's open goes on on what it was made on, and one read
 *  as it's asked (`from`, its id) goes on in that one. */
export async function prSideAsk(key: string, { account, model, effort }: { account: string; model: string | null; effort: string | null }, text: string, from: string | null): Promise<Side> {
  if (!inTauri) throw new Error('Asking about a PR needs the app.');
  return invoke<Side>('pr_side_ask', { key, account, model, effort, text, from });
}

/** Closes a PR's conversation: an agent that's answering answers what it was asked and then ends,
 *  and what was said is kept to read. */
export async function prSideClose(key: string): Promise<void> {
  if (!inTauri) return;
  await invoke('pr_side_close', { key });
}

/** Calls `cb` as a side conversation changes: a question, more of its answer, its end (one with
 *  no turns). */
export function onSide(cb: (side: Side) => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void listen<Side>('side', (e) => cb(e.payload)).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Opens a terminal of Codealong's own for a session (terminals.rs), in `folder`: a shell, or
 *  `command` run in one, at the size the window measured and in its colors. */
export async function terminalOpen(key: string, folder: string, command: string | null, size: TerminalSize | null, theme: TerminalTheme | null): Promise<TerminalGlance> {
  if (!inTauri) throw new Error('A terminal needs the app.');
  return invoke<TerminalGlance>('terminal_open', { key, folder, command, size, theme });
}

/** This window shows a terminal (`on`), which sends it its frames while it says so again every
 *  few seconds; or it stops. */
export async function terminalWatch(id: string, on: boolean): Promise<void> {
  if (!inTauri) return;
  await invoke('terminal_watch', { id, on });
}

/** What was typed or done with the mouse in a terminal, in order. */
export async function terminalInput(id: string, inputs: TerminalInput[]): Promise<void> {
  if (!inTauri) return;
  await invoke('terminal_input', { id, inputs });
}

/** Pastes into a terminal: false when the text could run commands as it's pasted and `force`
 *  wasn't given. */
export async function terminalPaste(id: string, text: string, force: boolean): Promise<boolean> {
  if (!inTauri) return true;
  return invoke<boolean>('terminal_paste', { id, text, force });
}

export async function terminalResize(id: string, size: TerminalSize): Promise<void> {
  if (!inTauri) return;
  await invoke('terminal_resize', { id, size });
}

export async function terminalTheme(id: string, theme: TerminalTheme): Promise<void> {
  if (!inTauri) return;
  await invoke('terminal_theme', { id, theme });
}

/** The text selected in a terminal. */
export async function terminalCopy(id: string): Promise<string | null> {
  if (!inTauri) return null;
  return invoke<string | null>('terminal_copy', { id });
}

/** Pops a session's terminal out of the drawer into a window of its own beside this one (kept.rs
 *  `pop_terminal`), or brings the one it has forward; with `keys` it takes the keyboard. */
export async function terminalWindow(key: string, id: string, keys: boolean): Promise<void> {
  if (!inTauri) return;
  await invoke('terminal_window', { key, id, keys });
}

/** Puts a popped-out terminal back in its drawer: its window closes. */
export async function terminalPutBack(id: string): Promise<void> {
  if (!inTauri) return;
  await invoke('terminal_put_back', { id });
}

/** The terminals that have windows of their own. */
export async function terminalWindows(): Promise<string[]> {
  if (!inTauri) return [];
  return invoke<string[]>('terminal_windows');
}

/** Calls `cb` with the terminals that have windows of their own, as that changes. */
export function onTerminalWindows(cb: (ids: string[]) => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void listen<string[]>('terminal-windows', (e) => cb(e.payload)).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** The terminal a kept window shows, for its page. */
export async function keptTerminal(): Promise<string | null> {
  if (!inTauri) return null;
  return invoke<string | null>('kept_terminal');
}

/** Everything a terminal holds as text, scrollback included. */
export async function terminalText(id: string): Promise<string> {
  if (!inTauri) return '';
  return invoke<string>('terminal_text', { id });
}

/** Closes a terminal, hanging up on what runs in it. */
export async function terminalClose(id: string): Promise<void> {
  if (!inTauri) return;
  await invoke('terminal_close', { id });
}

/** Calls `cb` with each frame of the terminals this window shows. */
export function onTerminalFrame(cb: (frame: TerminalFrame) => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void listen<TerminalFrame>('terminal-frame', (e) => cb(e.payload)).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Pops a session out of this window's panel into a window of its own beside it (kept.rs
 *  `pop_session`), or brings the one it has forward; with `keys` it takes the keyboard. */
export async function sessionWindow(key: string, keys: boolean): Promise<void> {
  if (!inTauri) throw new Error('A session’s window needs the app.');
  await invoke('session_window', { key, keys });
}

/** Puts a session kept in a window of its own back: the window closes, and with `reveal` the main
 *  window comes forward on it, as `showMain` brings it. */
export async function sessionPutBack(key: string, reveal: Reveal | null = null): Promise<void> {
  if (!inTauri) return;
  await invoke('session_put_back', { key, reveal });
}

/** The sessions kept in windows of their own. */
export async function sessionWindows(): Promise<string[]> {
  if (!inTauri) return [];
  return invoke<string[]>('session_windows');
}

/** Calls `cb` with the sessions kept in windows of their own, as one pops out or closes;
 *  `listening` once it's heard, so a read made then misses no change (as `onBoard`). */
export function onSessionWindows(cb: (keys: string[]) => void, listening?: () => void): () => void {
  if (!inTauri) {
    listening?.();
    return () => {};
  }
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void listen<string[]>('session-windows', (e) => cb(e.payload)).then(
    (u) => {
      if (cancelled) u();
      else {
        unlisten = u;
        listening?.();
      }
    },
    // Not heard: the window still reads which are kept once.
    () => {
      if (!cancelled) listening?.();
    },
  );
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Pops a session's side conversation out into a window of its own beside this one (kept.rs
 *  `pop_side`), or brings the one it has forward; with `keys` it takes the keyboard. */
export async function sideWindow(key: string, keys: boolean): Promise<void> {
  if (!inTauri) throw new Error('A side conversation’s window needs the app.');
  await invoke('side_window', { key, keys });
}

/** The sessions whose side conversations have windows of their own. */
export async function sideWindows(): Promise<string[]> {
  if (!inTauri) return [];
  return invoke<string[]>('side_windows');
}

/** Calls `cb` with the sessions whose side conversations have windows of their own, as a window
 *  pops out or closes. */
export function onSideWindows(cb: (keys: string[]) => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void listen<string[]>('side-windows', (e) => cb(e.payload)).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** A change to a todo or the labels. Resolves with the time of the first board that shows it. */
/** Where what's typed in the quick panel should go, from Jev. */
export async function routeQuick(project: string, text: string): Promise<Route> {
  if (!inTauri) throw new Error('Routing needs the app.');
  return invoke<Route>('route_quick', { project, text });
}

/** Keeps what you did with what you typed beside what Jev suggested for it (routelog.rs). */
export async function noteRoute(note: RouteNote): Promise<void> {
  if (inTauri) await invoke('note_route', { note });
}

/** The skills a session in each of `folders` could be asked to run by name, and each of
 *  `accounts`' own (skills.rs). This Mac's folders and accounts only. */
export async function listSkills(folders: string[], accounts: string[]): Promise<SkillsListed> {
  return invoke<SkillsListed>('skills', { folders, accounts });
}

/** The skills a session's box lists: its folder's and its account's, read where it runs. */
export async function sessionSkills(key: string): Promise<SkillsListed> {
  return invoke<SkillsListed>('session_skills', { key });
}

/** Sessions whose prompts and replies have every word (search.rs). */
export async function searchText(words: string[]): Promise<TextFound> {
  if (!inTauri) return { hits: [], building: false, off: true };
  return invoke<TextFound>('search_text', { words });
}

/** Sends a prompt to a session that's already going, where it runs (send.rs); `now` sends it
 *  into the turn it's taking at once, where its harness can be reached that way. */
export async function sendToSession(key: string, text: string, now = false): Promise<Sent> {
  if (!inTauri) return { message: 'Sent.', opened: false };
  return invoke<Sent>('send_to_session', { key, text, now });
}

/** Goes on with a session that isn't running where `resume` says (start.rs `resume`), on
 *  `prompt` when there's one, else waiting for one. Says how it went, as a send does. */
export async function resumeSession(key: string, resume: ResumeIn, prompt = ''): Promise<Sent> {
  if (!inTauri) return { message: 'Resumed.', opened: false };
  return invoke<Sent>('resume_session', { key, resume, prompt });
}

/** Moves a session to another place (start.rs `switch_place`): releasing it from Codealong or
 *  closing its terminal/background job and resuming the same session ID at `place`. */
export async function switchSessionPlace(key: string, place: StartPlace): Promise<Sent> {
  if (!inTauri) return { message: 'Moved.', opened: false };
  return invoke<Sent>('switch_session_place', { key, place });
}

/** Switches a running session to `model`, one of its account's, for that session alone
 *  (send.rs `switch_model`). Says what happened. */
export async function switchSessionModel(key: string, model: string): Promise<string> {
  if (!inTauri) return 'Switched.';
  return invoke<string>('switch_session_model', { key, model });
}

/** Switches a running session to `effort`, one of its account's levels, for that session alone
 *  (send.rs `switch_effort`). Says what happened. */
export async function switchSessionEffort(key: string, effort: string): Promise<string> {
  if (!inTauri) return 'Switched.';
  return invoke<string>('switch_session_effort', { key, effort });
}

/** Switches a session to `mode`, one of the modes it offers (`Session.modes`, by id), for that
 *  session alone (send.rs `switch_mode`): through the agent of one Codealong runs, or by Shift+Tab
 *  pressed in its terminal (cycle.rs). Says what happened, and the mode it's in now. */
export async function switchSessionMode(key: string, mode: string): Promise<ModeSwitched> {
  if (!inTauri) return { message: 'Switched.', mode };
  return invoke<ModeSwitched>('switch_session_mode', { key, mode });
}

/** Which decision-model providers have an API key in the keychain, by provider. */
export async function decisionKeys(): Promise<Record<string, boolean>> {
  if (!inTauri) return {};
  return (await invoke<Record<string, boolean> | null>('decision_keys')) ?? {};
}

/** Saves a provider's API key in the keychain; an empty one removes it. */
export async function setDecisionKey(provider: string, key: string): Promise<void> {
  if (!inTauri) return;
  await invoke('set_decision_key', { provider, key });
}

/** One small call to a provider's model: which model answered and how fast. */
export async function testDecider(provider: string, model: string): Promise<string> {
  if (!inTauri) throw new Error('Testing needs the app.');
  return invoke<string>('test_decider', { provider, model });
}

/** What Codealong's requests to decision models used each of the last `days` days, by feature
 *  and by model. */
export async function jevUsage(days: number): Promise<JevReport> {
  if (!inTauri) throw new Error('The decision models’ usage needs the app.');
  return invoke<JevReport>('jev_usage', { days });
}

/** What Jev suggests for a todo being written: its project, labels and what it waits on. */
export async function suggestTodo(id: string | null, title: string, description: string, project: string): Promise<TodoSuggested> {
  if (!inTauri) throw new Error('Suggestions need the app.');
  return invoke<TodoSuggested>('suggest_todo', { id, title, description, project });
}

/** Says a todo doesn't look done after all, until something linked to it moves on. */
export async function dismissTodoHint(id: string): Promise<void> {
  if (!inTauri) return;
  await invoke('dismiss_todo_hint', { id });
}

/** A change to the schedules: what it came to (the schedule saved). The board shows it once the
 *  engine reads the file again. */
export async function scheduleOp(op: ScheduleOp): Promise<unknown> {
  if (!inTauri) return null;
  return invoke<unknown>('schedule_op', { op });
}

/** The schedules the harnesses keep themselves (schedules/harnesses.rs), read as asked. */
export async function harnessSchedules(): Promise<HarnessSchedule[]> {
  if (!inTauri) return [];
  return invoke<HarnessSchedule[]>('harness_schedules');
}

/** Opens a schedule a harness keeps in its app, by the link it gave. */
export async function openHarnessLink(harness: Harness, url: string): Promise<void> {
  if (!inTauri) return;
  await invoke('open_harness_link', { harness, url });
}

/** A schedule's time as it's being written: in words, its next few times, or why it can't be read. */
export async function scheduleTimes(rule: string): Promise<ScheduleTimes> {
  if (!inTauri) return { words: rule, next: [] };
  return invoke<ScheduleTimes>('schedule_times', { rule });
}

export async function todoOp(op: TodoOp): Promise<number> {
  if (!inTauri) return 0;
  return invoke<number>('todo_op', { op });
}

/** Keeps a pasted or picked file and says how text refers to it. The bytes go as they are,
 *  not as JSON, and the name in a header. */
export async function saveAttachment(file: Blob, name: string): Promise<Attachment> {
  if (!inTauri) throw new Error('Attachments need the app.');
  return invoke<Attachment>('save_attachment', new Uint8Array(await file.arrayBuffer()), { headers: { 'x-name': encodeURIComponent(name) } });
}

/** Keeps a copy of a file dropped from the Finder. */
export async function importAttachment(path: string): Promise<Attachment> {
  if (!inTauri) throw new Error('Attachments need the app.');
  return invoke<Attachment>('import_attachment', { path });
}

/** The text with each attachment as its full path, for pasting into an agent. */
export async function expandAttachments(text: string): Promise<string> {
  if (!inTauri) return text;
  return invoke<string>('expand_attachments', { text });
}

/** Opens a kept attachment in the app that opens its kind (Preview for an image, say). */
export async function openAttachment(path: string): Promise<void> {
  if (!inTauri) return;
  await invoke('open_attachment', { path });
}

/** Opens a file a conversation names, on this Mac, in the app that opens its kind; one opening
 *  would run is shown in the Finder instead (launch.rs `open_file`). */
export async function openFile(path: string): Promise<void> {
  if (!inTauri) return;
  await invoke('open_file', { path });
}

/** Shows a file a conversation names in the Finder, selected. */
export async function revealFile(path: string): Promise<void> {
  if (!inTauri) return;
  await invoke('reveal_file', { path });
}

/** Opens a file a conversation names in your editor (`[apps] editor`), at `line` where it has one. */
export async function editFile(path: string, line: number | null): Promise<void> {
  if (!inTauri) return;
  await invoke('edit_file', { path, line });
}

/** Your editor, as a file's menu names it in Open in. */
export async function yourEditor(): Promise<Profile> {
  if (!inTauri) return { id: 'cursor', name: 'Cursor' };
  return invoke<Profile>('your_editor');
}

/** What each path is on this Mac, a file, a folder or nothing (launch.rs `path_kinds`). */
export async function pathKinds(paths: string[]): Promise<(PathKind | null)[]> {
  if (!inTauri) return paths.map(() => null);
  return invoke<Array<PathKind | null>>('path_kinds', { paths });
}

/** A browser preview of the UI (scripts/preview.sh), where Tauri's IPC is a stand-in. */
export const inPreview = typeof window !== 'undefined' && '__CODEALONG_PREVIEW__' in window;

/** Where a window loads a kept image from. One a session on another device refers to is that
 *  device's (`from`, its short id), which the engine asks for when it isn't here too
 *  (lib.rs `serve_image`); `again` counts the times it's asked anew after it didn't come, so
 *  WebKit doesn't answer from its first try. A preview serves them from ./images. */
export function imageUrl(name: string, from: string | null = null, again = 0): string {
  if (!inTauri || inPreview) return `./images/${name}`;
  return `codealong-image://localhost/${name}${from ? `?from=${encodeURIComponent(from)}${again ? `&again=${again}` : ''}` : ''}`;
}

/** What each file a session sent you is on this Mac (sentfiles.rs `states`), each only looked up. */
export async function sentFiles(paths: string[]): Promise<SentState[]> {
  if (!inTauri) return paths.map(() => 'here');
  return invoke<SentState[]>('sent_files', { paths });
}

/** Reads a local Markdown file for an in-app preview (sentfiles.rs `read_markdown`), waiting for
 *  `asked` when macOS asks permission for its folder. */
export async function readMarkdown(path: string, asked = false): Promise<MarkdownRead> {
  if (!inTauri) return { kind: 'text', text: '' };
  return invoke<MarkdownRead>('read_markdown', { path, asked });
}

/** Where a window loads a picture, film or recording a session sent you, to show it in place
 *  (sentfiles.rs): its full path, as one piece, in the form the platform's webview takes. `at` is
 *  the call that sent it: an agent often sends a file again once it's changed it, and a later
 *  call's loads anew rather than from what WebKit kept of an earlier one. `asked` says you asked
 *  for one macOS asks about first. A preview serves them from ./files. */
export function sentFileUrl(path: string, at: number, asked: boolean): string {
  if (!inTauri || inPreview) return `./files/${encodeURIComponent(path)}`;
  return `${convertFileSrc(path, 'codealong-file')}?at=${at}${asked ? '&asked=1' : ''}`;
}

/** Calls `cb` with the paths of files dropped on this window and where they landed. */
export function onFileDrop(cb: (paths: string[], at: { x: number; y: number }) => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void getCurrentWebviewWindow()
    .onDragDropEvent((e) => {
      if (e.payload.type !== 'drop') return;
      // Tauri reports physical pixels; the page works in CSS pixels. WebKit's devicePixelRatio
      // has the page's zoom in it (2.5 on a Retina screen at 125%, checked 2026-10-06).
      const scale = window.devicePixelRatio || 1;
      cb(e.payload.paths, { x: e.payload.position.x / scale, y: e.payload.position.y / scale });
    })
    .then((u) => {
      if (cancelled) u();
      else unlisten = u;
    });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Saves the theme to config.toml. Every window follows. */
export async function setTheme(theme: Theme): Promise<void> {
  if (!inTauri) return;
  await invoke('set_theme', { theme });
}

/** What the floating bar, the quick panel or a card on the desktop asks the main window to show.
 *  A session's `find` is the words the quick panel found it by in what was said, which its
 *  conversation's find bar opens on; a PR's `tab` the one a link to a part of it goes to. A
 *  `view` is one a view's chord asked for in another window (mainKeys.ts `useViewKeys`). `new` is
 *  a start the quick panel left for its first prompt (newSession.ts). `link` says macOS asked
 *  Codealong to open a link, which the window takes (`takeOpenedLink`) and shows. */
export type Reveal = { kind: 'session'; laneId: string; key: string; find?: string } | { kind: 'new'; draft: NewSession } | { kind: 'worktree'; laneId: string } | { kind: 'pr'; key: string; tab?: PrTab } | { kind: 'todo'; id: string } | { kind: 'schedule'; id: string } | { kind: 'board'; board: string; project: string; layout: 'kanban' | 'canvas'; focus?: string[] } | { kind: 'view'; view: string } | { kind: 'snooze'; keys: string[]; reviews: boolean } | { kind: 'terminal'; id: string; wait?: boolean } | { kind: 'link' };

/** The link macOS asked Codealong to open, a click on one of Codealong's own in another app
 *  (front.rs `open_links`): given once, and to the main window alone, null when there's none. The
 *  main window takes it once it hears what it's told to show (`onReveal`) and when told there's
 *  one (a `link` reveal), and shows what it names. */
export async function takeOpenedLink(): Promise<string | null> {
  if (!inTauri) return null;
  return invoke<string | null>('take_opened_link');
}

/** Brings the main window forward, showing a session, worktree, PR or todo if given. */
export async function showMain(reveal: Reveal | null = null): Promise<void> {
  if (!inTauri) return;
  await invoke('show_main', { reveal });
}

/** Calls `cb` when the floating bar asks this window to show something. Only events sent to
 *  this window count: a plain listener would hear ones sent to any window. `listening` is called
 *  once it hears them, for what came before to be asked for then (`takeOpenedLink`): asked for
 *  sooner, one that came in between would be neither taken nor heard of. */
export function onReveal(cb: (r: Reveal) => void, listening?: () => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void getCurrentWebviewWindow()
    .listen<Reveal>('reveal', (e) => cb(e.payload))
    .then((u) => {
      if (cancelled) return u();
      unlisten = u;
      listening?.();
    });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** The floating bar measured itself; its window takes that size. */
export async function fitBar(width: number, height: number): Promise<void> {
  if (!inTauri) return;
  await invoke('fit_bar', { width, height });
}

/** Opens a session from the floating bar, which also asks macOS to bring its app forward. */
export async function openFromBar(laneId: string, targetId: string): Promise<void> {
  if (!inTauri) return;
  await invoke('open_from_bar', { laneId, targetId });
}

/** A PR the board lists, with the worktrees that hold it or that its sessions are listed under,
 *  and the apps, for a window without the board to show its card (PrCard.tsx). Null once the
 *  board no longer lists it. */
export async function prAt(key: string): Promise<PrAt | null> {
  if (!inTauri) return null;
  return (await invoke<PrAt | null>('pr_at', { key })) ?? null;
}

/** A session with its worktree and the apps, for a window without the board to build the
 *  session's menu (menus.ts). Null once the board no longer has it. */
export async function sessionAt(key: string): Promise<{ lane: Lane; session: Session; apps: Board['apps'] } | null> {
  if (!inTauri) return null;
  return (await invoke<{ lane: Lane; session: Session; apps: Board['apps'] } | null>('session_at', { key })) ?? null;
}

/** What the floating bar shows. Outside the app it comes from ./bar-feed.json. */
export async function getBarFeed(): Promise<BarFeed> {
  if (inTauri) return invoke<BarFeed>('bar_feed');
  const res = await fetch('./bar-feed.json');
  if (!res.ok) throw new Error('No bar-feed.json next to the page.');
  return (await res.json()) as BarFeed;
}

/** Calls `cb` with each new bar feed; the engine sends one only when it changed. */
export function onBarFeed(cb: (feed: BarFeed) => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void listen<BarFeed>('bar-feed', (e) => cb(e.payload)).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/* ---- Cards pinned to the desktop (src-tauri/src/desktop.rs) ---- */

/** What's pinned to the desktop, in the order it was pinned. */
export async function desktopPins(): Promise<DesktopPinned[]> {
  if (!inTauri) return [];
  return invoke<DesktopPinned[]>('desktop_pins');
}

/** Calls `cb` with what's pinned whenever a card is pinned or taken off, from any window. */
export function onDesktopPins(cb: (pins: DesktopPinned[]) => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void listen<DesktopPinned[]>('desktop-pins', (e) => cb(e.payload)).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Pins a session, worktree or todo to the desktop, or brings its card up if it's there. */
export async function pinToDesktop(pin: DesktopPinned): Promise<void> {
  if (!inTauri) return;
  await invoke('pin_to_desktop', { pin });
}

/** A thing is being dragged in this window (a pill on the bar, a row in a list, a result in the
 *  quick panel): once the pointer leaves the window its card follows it onto the desktop, until
 *  the button comes up (desktop.rs `drag_out`). */
export async function dragToDesktop(pin: DesktopPinned): Promise<void> {
  if (!inTauri) return;
  await invoke('drag_to_desktop', { pin });
}

/** Calls `cb` when the pointer of a drag this window started leaves the window (true) or comes
 *  back over it: a page may hear nothing of a pointer outside its window. */
export function onDesktopDragAway(cb: (away: boolean) => void): () => void {
  return onWindowEvent<boolean>('desktop-drag-away', cb);
}

/** Calls `cb` when a drag this window started is over: `kept` when its card stayed on the
 *  desktop, not when the button came up back over this window. */
export function onDesktopDragEnd(cb: (kept: boolean) => void): () => void {
  return onWindowEvent<{ kept: boolean }>('desktop-drag-end', (e) => cb(e.kept));
}

/** Takes a card off the desktop. */
export async function unpinFromDesktop(pin: DesktopPinned): Promise<void> {
  if (!inTauri) return;
  await invoke('unpin_from_desktop', { pin });
}

/** What this window's card shows; null once it's no longer pinned. */
export async function getDesktopFeed(): Promise<DesktopFeed | null> {
  return invoke<DesktopFeed | null>('desktop_feed');
}

/** Calls `cb` with each new feed for this window's card; the engine sends one only when it changed. */
export function onDesktopFeed(cb: (feed: DesktopFeed) => void): () => void {
  return onWindowEvent<DesktopFeed>('desktop-feed', cb);
}

/** A card on the desktop measured itself; its window takes that size. */
export async function fitDesktop(width: number, height: number): Promise<void> {
  if (!inTauri) return;
  await invoke('fit_desktop', { width, height });
}

/** The pointer came onto this desktop card, or left it: a session's card shows lines to the cards
 *  of the sessions it came from or that came of it. */
export async function desktopHover(on: boolean): Promise<void> {
  if (!inTauri) return;
  await invoke('desktop_hover', { on });
}

/** What the window of lines between desktop cards draws now (lineage.rs). */
export async function getLineageFeed(): Promise<LineageFeed | null> {
  if (!inTauri) return null;
  return invoke<LineageFeed>('lineage_feed');
}

/** Calls `cb` with what the window of lines between desktop cards draws, as it changes. */
export function onLineageFeed(cb: (feed: LineageFeed) => void): () => void {
  return onWindowEvent<LineageFeed>('lineage-feed', cb);
}

/* ---- Your other devices (src-tauri/src/peers.rs) ---- */

/** Your other devices as the engine sees them now; null outside the app. */
export async function getDevices(): Promise<DevicesView | null> {
  if (!inTauri) return null;
  return invoke<DevicesView>('devices');
}

/** Calls `cb` with every change to your other devices: linking, connecting, and their boards. */
export function onDevices(cb: (view: DevicesView) => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void listen<DevicesView>('devices', (e) => cb(e.payload)).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Asks one of your devices on your tailnet to link. Resolves to the code both devices show. */
export async function linkDevice(key: string): Promise<string> {
  return invoke<string>('link_device', { key });
}

export async function answerLink(key: string, accept: boolean): Promise<void> {
  await invoke('answer_link', { key, accept });
}

/** A linked device's color, for its badge everywhere; null goes back to the one its key picks. */
export async function setDeviceColor(key: string, color: LabelColor | null): Promise<void> {
  await invoke('set_device_color', { key, color });
}

export async function unlinkDevice(key: string): Promise<void> {
  await invoke('unlink_device', { key });
}

/** A link code for a device that isn't on your tailnet: it works once, for ten minutes. */
export async function deviceLinkCode(): Promise<string> {
  return invoke<string>('device_link_code');
}

/** A link code as a QR code (SVG) of the link the phone app opens, so a phone's camera links it. */
export async function linkCodeQr(code: string): Promise<string> {
  return invoke<string>('link_code_qr', { code });
}

/** Links with the device that made this code. Resolves to its name. */
export async function linkWithCode(code: string): Promise<string> {
  return invoke<string>('link_with_code', { code });
}

/** What was said in sessions on your other devices, searched on each. */
export async function searchDevices(words: string[]): Promise<DeviceFound[]> {
  if (!inTauri || words.length === 0) return [];
  return invoke<DeviceFound[]>('search_devices', { words });
}

/** Where the bar shows: floating where you put it, docked in the notch, as an item in the menu
 *  bar in place of its window (menubar.rs), or not at all. */
export type BarMode = 'off' | 'floating' | 'notch' | 'menubar';

/** The notch the bar docks into, in screen points (bar.rs); `real` is false where the screen has
 *  none and the bar draws one. */
export interface Notch {
  x: number;
  top: number;
  width: number;
  height: number;
  real: boolean;
}

export interface BarModeView {
  mode: BarMode;
  notch: Notch | null;
  /** Docked, it stays open rather than opening under the pointer. */
  keepOpen?: boolean;
}

/** Where the bar shows, with the notch it docks into. Outside the app it floats, unless a
 *  preview says otherwise (`window.__BAR_MODE__`). */
export async function barMode(): Promise<BarModeView> {
  if (!inTauri) return (window as { __BAR_MODE__?: BarModeView }).__BAR_MODE__ ?? { mode: 'floating', notch: null };
  return invoke<BarModeView>('bar_mode');
}

/** Keeps the bar docked in the notch open, or lets it close when the pointer leaves. */
export async function setNotchOpen(keep: boolean): Promise<void> {
  if (!inTauri) return;
  await invoke('set_notch_open', { keep });
}

/** Floats the bar, docks it in the notch, puts it in the menu bar, or turns it off. */
export async function setBarMode(mode: BarMode): Promise<void> {
  if (!inTauri) return;
  await invoke('set_bar_mode', { mode });
}

/** Calls `cb` whenever the bar moves between floating, the notch, the menu bar and off, or the
 *  notch it docks into changes (a display plugged in or out). */
export function onBarMode(cb: (view: BarModeView) => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void listen<BarModeView>('bar-mode', (e) => cb(e.payload)).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Tells Codealong the shape the docked bar shows, in its window's points from the top left:
 *  the window takes clicks only on it (bar.rs). */
export async function notchShape(x: number, y: number, w: number, h: number): Promise<void> {
  if (!inTauri) return;
  await invoke('notch_shape', { x, y, w, h });
}

/** Calls `cb` when the pointer comes onto the docked bar's shape or leaves it: its window lets the
 *  pointer through elsewhere, so the page hears nothing of it itself. */
export function onNotchPointer(cb: (on: boolean) => void): () => void {
  return onWindowEvent<boolean>('notch-pointer', cb);
}

/** The notch itself is being dragged, `dx` across since the button went down: Codealong takes the
 *  docked bar where the pointer goes and docks it on the screen it's let go on (bar.rs `drag`).
 *  Whether it started: only a docked bar is dragged. */
export async function notchDrag(dx: number): Promise<boolean> {
  if (!inTauri) return false;
  return invoke<boolean>('notch_drag', { dx });
}

/** Calls `cb` once a drag of the notch is over, docked on the screen it was let go on. */
export function onNotchDragEnd(cb: () => void): () => void {
  return onWindowEvent<null>('notch-drag-end', () => cb());
}

/** The bar docked in the notch shows a session under its pills and takes the keyboard for it, or
 *  has put it away and hands the keyboard back to the app you're in (bar.rs `set_keys`). */
export async function notchKeys(on: boolean): Promise<void> {
  if (!inTauri) return;
  await invoke('notch_keys', { on });
}

/** Calls `cb` when the docked bar loses the keyboard without having given it up: a click
 *  somewhere else, or another window or app taking it. */
export function onNotchKeys(cb: (has: boolean) => void): () => void {
  return onWindowEvent<boolean>('notch-keys', cb);
}

/** Calls `cb` when the shortcut that goes through what waits on you is pressed while the bar is
 *  docked in the notch (quick.rs `work_through`). */
export function onWaitingShortcut(cb: () => void): () => void {
  return onWindowEvent<null>('waiting-shortcut', () => cb());
}

/** Keeps the session the docked bar shows on the desktop, in a window of its own where its card
 *  is (kept.rs): the card as the page measured it, in CSS pixels from the window's top left. */
export async function keepNotchSession(key: string, card: PillRect): Promise<void> {
  if (!inTauri) return;
  await invoke('keep_notch_session', { key, ...card });
}

/** Where a pill sits in the floating bar's window, in CSS pixels from its top left. */
export interface PillRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** How long the pointer rests on a session before the peek shows it: on the floating bar's pill
 *  (Bar.tsx), or in the main window's PR or todo panel (PanelSession.tsx `usePeekOnHover`). Long
 *  enough that passing over it doesn't open it. */
export const PEEK_AFTER_MS = 300;

/** Shows a session in the floating bar's peek: for a hover over its pill, with `focus` ready to
 *  type into, or with `rename` its name ready to change. Without a pill it opens where it last
 *  was. */
export async function peekOpen(key: string, pill: PillRect | null, focus = false, rename = false): Promise<void> {
  if (!inTauri) return;
  await invoke('peek_open', { key, pill, focus, rename });
}

/** Shows a session in the peek beside its row in the main window's PR or todo panel, for a hover
 *  over it (`row`: the panel's sides and the row's top and bottom, as the page measures them),
 *  with its find bar on `find` (peek.rs `beside`). As over a pill, a click in the peek gives it
 *  the keyboard, and until then it closes once the pointer has been off the row and the peek a
 *  moment. The window takes points, which a zoomed page's pixels aren't. */
export async function peekBeside(key: string, row: PillRect, find?: string | null): Promise<void> {
  if (!inTauri) return;
  const z = pageZoom();
  const pill = { x: row.x * z, y: row.y * z, w: row.w * z, h: row.h * z };
  await invoke('peek_open', { key, pill, beside: true, focus: false, find: find ?? null });
}

/** The peek's page is laid out for the open `id`, at this height: time to show it. */
export async function peekReady(id: number, height: number): Promise<void> {
  if (!inTauri) return;
  await invoke('peek_ready', { id, height });
}

/** The peek's page changed size while up. */
export async function peekFit(height: number): Promise<void> {
  if (!inTauri) return;
  await invoke('peek_fit', { height });
}

/** A click in the peek: it takes the keyboard. */
export async function peekFocus(): Promise<void> {
  if (!inTauri) return;
  await invoke('peek_focus');
}

export async function peekHide(): Promise<void> {
  if (!inTauri) return;
  await invoke('peek_hide');
}

/** You're dragging the peek's edge: its window takes that size (peek.rs). */
export async function peekResize(width: number, height: number): Promise<void> {
  if (!inTauri) return;
  await invoke('peek_resize', { width, height });
}

/** You're dragging the peek by its header, and the pointer has gone this far since the button
 *  went down: from here its window goes where the pointer takes it, and the session is kept on
 *  the desktop where the button comes up (peek.rs). */
export async function peekDrag(dx: number, dy: number): Promise<void> {
  if (!inTauri) return;
  await invoke('peek_drag', { dx, dy });
}

/** Keeps the session the peek shows on the desktop, in a window of its own where the peek is
 *  (kept.rs). */
export async function keepSession(): Promise<void> {
  if (!inTauri) return;
  await invoke('keep_session');
}

/** The session this window keeps on the desktop; null once it's no longer kept. */
export async function keptSession(): Promise<string | null> {
  return invoke<string | null>('kept_session');
}

/** A kept session's page has laid it out: time to show its window. */
export async function keptReady(): Promise<void> {
  if (!inTauri) return;
  await invoke('kept_ready');
}

/** A click in a kept session: it takes the keyboard. */
export async function keptFocus(): Promise<void> {
  if (!inTauri) return;
  await invoke('kept_focus');
}

/** You're dragging a kept session's edge: its window takes that size, keeping its top left corner. */
export async function keptResize(width: number, height: number): Promise<void> {
  if (!inTauri) return;
  await invoke('kept_resize', { width, height });
}

/** Takes this window's session off the desktop, which closes the window. */
export async function keptClose(): Promise<void> {
  if (!inTauri) return;
  await invoke('kept_close');
}

/** Calls `cb` when this kept session's window takes the keyboard (true) or loses it. */
export function onKeptKeys(cb: (has: boolean) => void): () => void {
  return onWindowEvent<boolean>('kept-keys', cb);
}

/** Calls `cb` when this kept session's window follows a moved session to its copy in place. */
export function onKeptSession(cb: (key: string) => void): () => void {
  return onWindowEvent<string>('kept-session', cb);
}

/** Calls `cb` when the peek is asked to show a session. */
export function onPeekOpen(cb: (open: PeekOpen) => void): () => void {
  return onWindowEvent<PeekOpen>('peek-open', cb);
}

/** Calls `cb` when the peek has hidden. */
export function onPeekHidden(cb: () => void): () => void {
  return onWindowEvent<null>('peek-hidden', () => cb());
}

/** Calls `cb` with what the peek shows whenever that changes; the bar marks the pill with it. */
export function onPeekShown(cb: (shown: PeekShown) => void): () => void {
  return onWindowEvent<PeekShown>('peek', cb);
}

/** Asks the floating bar to show a note in the place of a session's pill. */
export async function barNote(note: BarNote): Promise<void> {
  if (!inTauri) return;
  await emitTo('bar', 'bar-note', note);
}

/** Asks a board window (by its label) to say something as a toast: how something done from the
 *  peek it opened went (Peek.tsx). */
export async function windowToast(label: string, message: string): Promise<void> {
  if (!inTauri) return;
  await emitTo(label, 'toast', message);
}

/** Calls `cb` with what another window asks this one to say as a toast. */
export function onWindowToast(cb: (message: string) => void): () => void {
  return onWindowEvent<string>('toast', cb);
}

/** Calls `cb` with notes other windows ask the bar to show. */
export function onBarNote(cb: (note: BarNote) => void): () => void {
  return onWindowEvent<BarNote>('bar-note', cb);
}

/** Listens for an event sent to this window only (`emit_to` or `emitTo`); a plain `listen`
 *  would hear ones sent to any window. Returns an unsubscribe function. */
function onWindowEvent<T>(name: string, cb: (payload: T) => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void getCurrentWebviewWindow()
    .listen<T>(name, (e) => cb(e.payload))
    .then((u) => {
      if (cancelled) u();
      else unlisten = u;
    });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** What the quick panel opens for. Everything is optional: the shortcut opens it with nothing. */
export interface QuickOpen {
  /** The worktree a new session starts in. */
  laneId?: string | null;
  /** The project to show; the panel's own choice when left out. */
  project?: string | null;
  /** The todo a new session is for, and the prompt it starts as. Without the prompt, the
   *  panel writes the todo's. */
  todo?: string | null;
  /** Several todos for one new session, in place of `todo`; the prompt has each of them. */
  todos?: string[];
  prompt?: string;
  /** The board window that asked, which hears how a start went. */
  opener?: string | null;
  /** Brings the panel back as you left it (after a failed start). */
  keep?: boolean;
  /** Improve Codealong (improve.ts): `true` from a window, and the engine opens the panel with
   *  the pictures it took of the windows (`shots`, kept as attachments), on the board's
   *  `improve` project and worktree. */
  improve?: boolean | { shots: Attachment[] };
  /** Starts in a chat of its own (`[shortcuts] chat`), in place of `laneId`, the panel on General
   *  chat for this open alone: the next opens on the project picked before. */
  chat?: boolean;
  /** Opened to hear what's said with the key held to talk (dictation.rs `press`), from another
   *  app: an ordinary open, which goes away again by itself when nothing was heard. */
  talk?: boolean;
  /** Listen now (`[shortcuts] listen`, meetings.rs `now`): the panel asks what the meeting is
   *  and ⏎ has Codealong hear it from then on, with a session started for it, in a chat of its
   *  own unless a worktree is picked. */
  listen?: boolean;
  /** With `listen`: the meeting in your calendar it's of, whatever its time (picked in your
   *  meetings, ui/Meetings.tsx), in place of the one going on (listening.ts `nowMeeting`). The
   *  meeting itself, not its id, so it's offered before the panel has read the day ahead. */
  meeting?: MeetingAhead;
  /** How tall the panel's window can be: from its top edge to the bottom of the screen's usable
   *  part. quick.rs adds it to every open. */
  room?: number;
}

/** Opens the quick panel. */
export async function showQuick(context: QuickOpen = {}): Promise<void> {
  if (!inTauri) return;
  await invoke('show_quick', { context });
}

/** Opens the quick panel on a session Codealong offers to start (agentTasks.ts): its prompt
 *  filled in, in its worktree or a chat of its own, to send on the agent you pick. */
export async function askAgent(task: AgentTask): Promise<void> {
  const where: QuickOpen = task.laneId ? { laneId: task.laneId, project: task.project ?? null } : { chat: true };
  await showQuick({ ...where, prompt: task.prompt, opener: windowLabel() });
}

export async function hideQuick(): Promise<void> {
  if (!inTauri) return;
  await invoke('hide_quick');
}

/** The quick panel's page is laid out for the latest open, at this height: time to show it. An
 *  open from Codealong's own script gets its height as the script's result instead (Quick.tsx);
 *  this is for the page that opened itself. */
export async function quickReady(height: number): Promise<void> {
  if (!inTauri) return;
  await invoke('quick_ready', { height });
}

/** Calls `cb` when the quick panel has hidden, by Escape, a click elsewhere or its shortcut. */
export function onQuickHidden(cb: () => void): () => void {
  return onWindowEvent<null>('quick-hidden', () => cb());
}

/** Calls `cb` when the chat shortcut is pressed while the quick panel is up (quick.rs
 *  `toggle_chat`): the page goes to General chat, or puts the panel away when it's there. */
export function onQuickChat(cb: () => void): () => void {
  return onWindowEvent<null>('quick-chat', () => cb());
}

/** What the waiting window opens for (waiting.rs). With nothing, it shows the session it shows
 *  while it's up, else the first that waits on you. */
export interface WaitingOpen {
  /** A session, or a PR waiting on your review, to show first. */
  key?: string | null;
  /** With its name ready to change. */
  rename?: boolean;
}

/** Brings up the window that works through what waits on you. */
export async function showWaiting(context: WaitingOpen = {}): Promise<void> {
  if (!inTauri) return;
  await invoke('show_waiting', { context });
}

/** What the latest open of the waiting window asked for, for its page as it comes up. */
export async function waitingAsked(): Promise<WaitingOpen | null> {
  if (!inTauri) return null;
  return invoke<WaitingOpen | null>('waiting_asked');
}

/** Calls `cb` as the waiting window is brought up again, with what for. */
export function onWaitingOpen(cb: (context: WaitingOpen | null) => void): () => void {
  return onWindowEvent<WaitingOpen | null>('waiting-open', cb);
}

/** Calls `cb` when the waiting window is put away. */
export function onWaitingHidden(cb: () => void): () => void {
  return onWindowEvent<null>('waiting-hidden', () => cb());
}

/** Starts a session from the quick panel and brings the app it started in forward. */
export async function startFromQuick(spec: StartSpec): Promise<Started | null> {
  if (!inTauri) throw new Error('Starting a session needs the app.');
  return invoke<Started | null>('start_from_quick', { spec });
}

/** A start from the quick panel, as the window that asked for it hears about it: when it
 *  begins, and when it's done, with the new session's key or what to tell you. */
export type QuickStart = { phase: 'begin'; id: number; label: string } | { phase: 'end'; id: number; key: string | null; message: string | null };

/** Tells a board window how a start it asked for is going. */
export async function tellOpener(label: string, event: QuickStart): Promise<void> {
  if (!inTauri) return;
  await emitTo(label, 'quick-start', event);
}

/** Calls `cb` as starts this window asked the quick panel for go. */
export function onQuickStart(cb: (event: QuickStart) => void): () => void {
  return onWindowEvent<QuickStart>('quick-start', cb);
}

/** A session (or batch of sessions) an agent marked done or archived from the command
 *  (server.rs, agentdone.rs): which, and what was done, saying which session did it. */
export interface AgentDone {
  key: string;
  /** All archived keys when an agent archived several sessions at once; falls back to `[key]`. */
  keys?: string[];
  title: string;
  message: string;
}

/** Calls `cb` as an agent marks a session done, which no window of yours did. */
export function onAgentDone(cb: (event: AgentDone) => void): () => void {
  return onWindowEvent<AgentDone>('agent-done', cb);
}

/** This window's label, which the quick panel reports back to. */
export function windowLabel(): string | null {
  return inTauri ? getCurrentWebviewWindow().label : null;
}

/** One of the shortcuts that work in every app, the quick panel's unless `which` says, and
 *  whether it works. */
export async function quickShortcut(which: ShortcutStatus['which'] = 'quick'): Promise<ShortcutStatus> {
  const preview: ShortcutStatus = { which, shortcut: { quick: 'Option+Cmd+/', chat: "Option+Cmd+'", waiting: 'Option+Cmd+.', improve: 'Option+Cmd+,', main: 'Option+Cmd+;', talk: 'Option+Cmd+[', talkorchestrator: 'Option+Cmd+]', listen: 'Option+Cmd+=' }[which], error: null };
  if (!inTauri) return preview;
  return (await invoke<ShortcutStatus | null>('quick_shortcut', { which })) ?? preview;
}

/** Turns the shortcuts off while Settings records a new one, and back on. */
export async function pauseQuickShortcut(paused: boolean): Promise<void> {
  if (!inTauri) return;
  await invoke('pause_quick_shortcut', { paused });
}

/** Calls `cb` when one of the shortcuts changes or stops working; the status says which. */
export function onQuickShortcut(cb: (status: ShortcutStatus) => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void listen<ShortcutStatus>('quick-shortcut', (e) => cb(e.payload)).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** A project's boards as they were made, without their canvases (boards.rs `list`). */
export async function boardsList(project: string): Promise<BoardDoc[]> {
  if (!inTauri) return [];
  return (await invoke<BoardDoc[] | null>('boards_list', { project })) ?? [];
}

/** What a change to a board did: the board as it is now, or null once it's deleted. */
export interface BoardApplied {
  board: BoardDoc | null;
  id: string;
  project: string;
  /** The project it left, when it moved to this one. */
  left?: string;
}

/** A change to a board (boards.rs `apply`). Every window then reads its project's boards again. */
export async function boardOp(op: BoardOp): Promise<BoardApplied | null> {
  if (!inTauri) return null;
  return invoke<BoardApplied | null>('board_op', { op });
}

/** Calls `cb` when a board changed (boards.rs `changed`): from another window, the command, or
 *  this window (`from` names it; null for the command). */
export function onBoardsChanged(cb: (changed: { project: string; id: string; from: string | null }) => void): () => void {
  return onWindowEvent<{ project: string; id: string; from: string | null }>('boards-changed', cb);
}

/** A board's canvas as last saved (src/canvas/model.ts), or null when it has none yet. */
export async function canvasLoad(board: string): Promise<unknown> {
  if (!inTauri) return null;
  return invoke<unknown>('canvas_load', { board });
}

/** Saves a board's canvas. */
export async function canvasSave(board: string, doc: unknown): Promise<void> {
  if (!inTauri) return;
  await invoke('canvas_save', { board, doc });
}

/** Calls `cb` when another window saved a board's canvas (calls.rs `canvas_save`), so one showing
 *  the same board reads it again. */
export function onCanvasSaved(cb: (saved: { board: string; from: string }) => void): () => void {
  return onWindowEvent<{ board: string; from: string }>('canvas-saved', cb);
}

/** A `codealong board show|move|arrange` request, which the engine hands the main window
 *  (boards.rs `ask`), about a board by id, in its project. */
export interface BoardAsk {
  id: number;
  board: string;
  project: string;
  ask: unknown;
}

/** Calls `cb` with each `codealong board …` request the engine hands this window. */
export function onBoardAsk(cb: (ask: BoardAsk) => void): () => void {
  return onWindowEvent<BoardAsk>('board-ask', cb);
}

/** Answers a `codealong board …` request: its result, or why there's none. */
export async function boardAnswer(id: number, answer: { result: unknown } | { error: string }): Promise<void> {
  if (!inTauri) return;
  await invoke('board_answer', { id, ...('error' in answer ? { result: null, error: answer.error } : { result: answer.result, error: null }) });
}

/** A page of a session's conversation (transcript.rs): the newest, or what came before `before`. */
export async function sessionPage(key: string, before: number | null): Promise<TranscriptPage> {
  if (!inTauri) return { items: [], before: null, after: 0 };
  return invoke<TranscriptPage>('session_page', { key, before });
}

/** What a session said and did after `after`. */
export async function sessionNewer(key: string, after: number): Promise<TranscriptPage> {
  if (!inTauri) return { items: [], before: null, after };
  return invoke<TranscriptPage>('session_newer', { key, after });
}

/** What a session waiting on you wants to do, when Codealong can answer it for you. */
/** How a message sent to a session would reach it, for its box to say (send.rs `way_in`); null
 *  for one Codealong runs, and from a device that can't say yet. */
export async function sessionWay(key: string): Promise<Way | null> {
  if (!inTauri) return null;
  return invoke<Way | null>('session_way', { key });
}

/** How a command of yours led by `!` would reach a session to run in its own shell, for what ⌥⏎
 *  does in its box (send.rs `shell_way_in`); null where it can't. Only for this Mac's sessions. */
export async function sessionShellWay(key: string): Promise<Way | null> {
  if (!inTauri) return null;
  return invoke<Way | null>('session_shell_way', { key });
}

export async function sessionPending(key: string): Promise<Pending | null> {
  if (!inTauri) return null;
  return invoke<Pending | null>('session_pending', { key });
}

/** The reply a session is writing that its record doesn't have yet: one Codealong runs, or a
 *  Claude Code session whose plugin hands its replies over (`[sessions] live_replies`). */
export async function sessionStream(key: string): Promise<HostedStream | null> {
  if (!inTauri) return null;
  return invoke<HostedStream | null>('session_stream', { key });
}

/** Stops the turn a session is taking, as its harness's own Stop or Escape does; says what
 *  happened. */
export async function sessionCancel(key: string): Promise<string> {
  if (!inTauri) throw new Error('Stopping needs the app.');
  return invoke<string>('session_cancel', { key });
}

/** Sends a message a session's harness holds until its turn ends (`id`, one of `Session.queued`)
 *  into the turn it's taking now, as Steer beside a queued message in the Codex app does; says
 *  what happened. */
export async function sessionSteer(key: string, id: string): Promise<string> {
  if (!inTauri) throw new Error('Sending now needs the app.');
  return invoke<string>('session_steer', { key, id });
}

/** The last of what a command a session left running in the background printed (`id`, one of
 *  `Session.tasks`), read on the machine it runs on: as a terminal last showed it. */
export async function sessionTaskOutput(key: string, id: string): Promise<string> {
  if (!inTauri) throw new Error('Reading its output needs the app.');
  return invoke<string>('session_task_output', { key, id });
}

/** Stops a command a session left running in the background: ends its process and what that
 *  started, and its harness tells the agent it ended. Says how it went. */
export async function sessionTaskStop(key: string, id: string): Promise<string> {
  if (!inTauri) throw new Error('Stopping a command needs the app.');
  return invoke<string>('session_task_stop', { key, id });
}

/** Takes a message a session's harness holds until its turn ends (`id`, one of `Session.queued`)
 *  out of what it holds, so it never goes, as the trash beside a queued message in the Codex app
 *  does. */
export async function sessionUnqueue(key: string, id: string): Promise<Unqueued> {
  if (!inTauri) throw new Error('Removing a queued message needs the app.');
  return invoke<Unqueued>('session_unqueue', { key, id });
}

/** Has a session listen to what `ask` names (listen.rs), on the Mac it runs on. Rejects with why
 *  when it can't: the microphone isn't allowed, the session waits on you, voice is off. */
export async function startListening(key: string, ask: ListenAsk): Promise<void> {
  if (!inTauri) return;
  await invoke('listen', { key, on: true, ask });
}

/** Ends a session's listening. Its session is told the last of it. */
export async function stopListening(key: string): Promise<void> {
  if (!inTauri) return;
  await invoke('listen', { key, on: false });
}

/** Where a session's listening stands, the one that's hearing or else its latest; null for a
 *  session that never listened. */
export async function listeningOf(key: string): Promise<ListeningTail | null> {
  if (!inTauri) return null;
  return (await invoke<ListeningTail | null>('listening', { key })) ?? null;
}

/** Takes the meeting on offer (meetings.rs), with a session that listens and keeps its notes, or
 *  with `take` false passes on it. Taking resolves once the session is hearing. */
export async function answerMeeting(id: string, take: boolean): Promise<{ session?: string } | null> {
  if (!inTauri) return null;
  // Taken, the listening it started, whose `session` is the one that takes its notes.
  return (await invoke<{ session?: string } | null>('meeting', { id, take })) ?? null;
}

/** Listen now (meetings.rs `now`): Codealong hears a meeting from this moment, with a session
 *  started for it in `lane`, a worktree's id, or as a chat of its own without one. `meeting` is
 *  the one in your calendar it is, by its id, when it's one; `ask.prompt` is what you typed.
 *  Resolves once the session has the listening; rejects with why when it can't. */
export async function listenNow(now: { meeting?: string; lane?: string; ask: ListenAsk }): Promise<{ session?: string } | null> {
  if (!inTauri) return null;
  return (await invoke<{ session?: string } | null>('listen_now', { meeting: now.meeting ?? null, lane: now.lane ?? null, ask: now.ask })) ?? null;
}

/** The meetings in the day ahead, the first to start first: none while they aren't offered. */
export async function meetingsAhead(): Promise<MeetingAhead[]> {
  if (!inTauri) return [];
  return (await invoke<MeetingAhead[] | null>('meetings_ahead')) ?? [];
}

/** Your meetings, the latest first: the folders among them that say which meeting they are. */
export async function keptMeetings(): Promise<KeptMeeting[]> {
  if (!inTauri) return [];
  return (await invoke<KeptMeeting[] | null>('meetings_kept')) ?? [];
}

/** A kept meeting's notes and transcript, by its folder. */
export async function meetingFiles(folder: string): Promise<MeetingFiles> {
  if (!inTauri) return { notes: null, transcript: null };
  return (await invoke<MeetingFiles | null>('meeting_files', { folder })) ?? { notes: null, transcript: null };
}

/** Has macOS ask whether Codealong may read your calendar, when it hasn't yet, and says where the
 *  calendar stands. It waits on your answer. */
export async function askForCalendar(): Promise<CalendarStatus | null> {
  if (!inTauri) return null;
  return (await invoke<CalendarStatus | null>('calendar_access')) ?? null;
}

/** What this Mac can hear with, and the apps that record or play now. Asks the person nothing. */
export async function hearingStatus(): Promise<HearingStatus | null> {
  if (!inTauri) return null;
  return (await invoke<HearingStatus | null>('hearing')) ?? null;
}

/** Hands a session's Listen… to the main window, brought forward on the session: it has the room
 *  for the dialog, which a card floating over another app doesn't. */
export async function askMainToListen(asked: ListenAsked): Promise<void> {
  if (!inTauri) return;
  await invoke('show_main', { reveal: { kind: 'session', laneId: asked.laneId, key: asked.key } });
  await emitTo('main', 'listen-ask', asked);
}

/** Calls `cb` when another window hands this one a session's Listen…. */
export function onListenAsk(cb: (asked: ListenAsked) => void): () => void {
  return onWindowEvent<ListenAsked>('listen-ask', cb);
}

/** An event the server sends every window (views.rs `emit`). */
function onServerEvent<T>(name: string, cb: (payload: T) => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void listen<T>(name, (e) => cb(e.payload)).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** What the listenings hear, as they hear it: every session's, so a window takes its own. */
export function onHearing(cb: (h: Hearing) => void): () => void {
  return onServerEvent<Hearing>('hearing', cb);
}

/** Calls `cb` with a session's key when the notes its listening keeps were written. */
export function onListeningNotes(cb: (session: string) => void): () => void {
  return onServerEvent<{ session: string }>('listening-notes', (p) => cb(p.session));
}

/** What a key held to talk hears and where it went: for the bar, and for the window its words
 *  are for, which shows them where they'll land (talk.ts). */
export function onTalk(cb: (talk: Talk) => void): () => void {
  return onWindowEvent<Talk>('talk', cb);
}

/** Talks to what you're looking at without the key held (the quick panel's microphone, a
 *  session's box's): begun with `on`, ended without, as the key held to talk going down and coming
 *  up (dictation.rs). `drop` ends the press of that id (`Talk.id`), however it began and wherever
 *  it has got to, with what it heard put nowhere. Resolves with the id of a press begun, null
 *  otherwise; rejects with why when it can't: voice is off. */
export async function talkTo(on: boolean, drop?: number): Promise<number | null> {
  if (!inTauri) return null;
  return (await invoke<number | null>('talk', { on, drop: drop ?? null })) ?? null;
}

/** What was said for this window to put where its caret is (talk.ts). */
export function onTalked(cb: (talked: Talked) => void): () => void {
  return onWindowEvent<Talked>('talked', cb);
}

/** Replies as sessions write them, ahead of their records: from sessions Codealong runs, and
 *  from Claude Code sessions whose plugin hands their replies over. */
export function onHostedStream(cb: (s: HostedStream) => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void listen<HostedStream>('hosted-stream', (e) => cb(e.payload)).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Allows or denies the call `id` a session waits on; says what happened. A deny with a
 *  `message` tells it what to do instead. */
export async function sessionAnswer(key: string, id: string, answer: 'allow' | 'deny' | 'always', answers?: Answers, message?: string): Promise<string> {
  if (!inTauri) throw new Error('Answering needs the app.');
  return invoke<string>('session_answer', { key, id, answer, answers: answers ?? null, message: message ?? null });
}
