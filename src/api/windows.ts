// App windows: project/session windows, bar, notch, desktop pins, peek, kept, quick, and waiting.

import { startMade } from '../startsMade';
import { emitTo } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type { PrTab } from '../agentReview';
import type { AgentTask } from '../agentTasks';
import type { NewSession, SentStart } from '../newSession';
import type { AppStart, Attachment, BarFeed, BarNote, Board, DesktopFeed, DesktopPinned, Lane, LineageFeed, MeetingAhead, PeekOpen, PeekShown, PrAt, Session, ShortcutStatus, Started, StartSpec } from '../types';
import type { SettingsSection } from '../ui/SettingsDialog';
import type { JsonValue } from '../wire/types';
import { pageZoom } from '../zoom';
import { appCall, serverCall, inTauri, onServerEvent, onWindowEvent, windowLabel } from './core';

/** Opens a project in a window of its own, or brings that window forward; with `another`
 *  (File › New window), always opens one more. */
export async function openProjectWindow(project: string, another = false): Promise<void> {
  if (!inTauri) return;
  await appCall('open_project_window', { project, another });
}

/** Whether this window is in full screen now. */
export async function isFullScreen(): Promise<boolean> {
  if (!inTauri) return false;
  return getCurrentWindow().isFullscreen();
}

/** Calls `cb` as a board window goes into full screen or comes out (glass.rs `on_window_event`).
 *  `listening` is called once it hears them, so a read of `isFullScreen` then can't miss one
 *  that came before. */
export function onFullScreen(cb: (full: boolean) => void, listening?: () => void): () => void {
  return onWindowEvent('full-screen', cb, listening);
}

/** Calls `cb` when File › New window asks this window for another one like it. */
export function onNewWindow(cb: () => void): () => void {
  return onWindowEvent('new-window', () => cb());
}

/** Pops a session out of this window's panel into a window of its own beside it (kept.rs
 *  `pop_session`), or brings the one it has forward; with `keys` it takes the keyboard. */
export async function sessionWindow(key: string, keys: boolean): Promise<void> {
  if (!inTauri) throw new Error('A session’s window needs the app.');
  await appCall('session_window', { key, keys });
}

/** The sessions kept in windows of their own. */
export async function sessionWindows(): Promise<string[]> {
  if (!inTauri) return [];
  return appCall('session_windows');
}

/** Calls `cb` with the sessions kept in windows of their own, as one pops out or closes;
 *  `listening` once it's heard, so a read made then misses no change (as `onBoard`). */
export function onSessionWindows(cb: (keys: string[]) => void, listening?: () => void): () => void {
  return onServerEvent('session-windows', cb, listening);
}

/** What the floating bar, the quick panel or a card on the desktop asks the main window to show.
 *  A session's `find` is the words the quick panel found it by in what was said, which its
 *  conversation's find bar opens on; a PR's `tab` the one a link to a part of it goes to. A
 *  `view` is one a view's chord asked for in another window (mainKeys.ts `useViewKeys`). `new` is
 *  New session, on what the quick panel's box was set to, `sent` when it's on its way already
 *  (newSession.ts). `link` says macOS asked
 *  Codealong to open a link, which the window takes (`takeOpenedLink`) and shows. A `bot` shows
 *  its session in Sessions, or its stand-in panel when it has none. A `dashboard` is one a bot
 *  keeps, from its settings, shown in the Dashboards view in its project. `settings` opens
 *  Settings over what's shown, which stays. */
export type Reveal = { kind: 'fork'; key: string } | { kind: 'session'; laneId: string; key: string; find?: string } | { kind: 'bot'; id: string } | { kind: 'teammate'; key: string; project: string; message?: string } | { kind: 'new'; ask: NewSession; sent?: SentStart } | { kind: 'worktree'; laneId: string } | { kind: 'pr'; key: string; tab?: PrTab } | { kind: 'todo'; id: string } | { kind: 'schedule'; id: string } | { kind: 'dashboard'; id: string; project: string } | { kind: 'board'; board: string; project: string; layout: 'kanban' | 'canvas'; focus?: string[] } | { kind: 'view'; view: string } | { kind: 'snooze'; keys: string[]; reviews: boolean } | { kind: 'terminal'; id: string; wait?: boolean } | { kind: 'settings'; section: SettingsSection } | { kind: 'link' };

/** The link macOS asked Codealong to open, a click on one of Codealong's own in another app
 *  (front.rs `open_links`): given once, and to the main window alone, null when there's none. The
 *  main window takes it once it hears what it's told to show (`onReveal`) and when told there's
 *  one (a `link` reveal), and shows what it names. */
export async function takeOpenedLink(): Promise<string | null> {
  if (!inTauri) return null;
  return appCall('take_opened_link');
}

/** Brings the main window forward, showing a session, worktree, PR or todo if given. */
export async function showMain(reveal: Reveal | null = null): Promise<void> {
  if (!inTauri) return;
  await appCall('show_main', { reveal: reveal as unknown as JsonValue | null });
}

/** Calls `cb` when the floating bar asks this window to show something. Only events sent to
 *  this window count: a plain listener would hear ones sent to any window. `listening` is called
 *  once it hears them, for what came before to be asked for then (`takeOpenedLink`): asked for
 *  sooner, one that came in between would be neither taken nor heard of. */
export function onReveal(cb: (r: Reveal) => void, listening?: () => void): () => void {
  return onWindowEvent('reveal', cb, listening);
}

/** The floating bar measured itself; its window takes that size. */
export async function fitBar(width: number, height: number): Promise<void> {
  if (!inTauri) return;
  await appCall('fit_bar', { width, height });
}

/** Opens a session from the floating bar, which also asks macOS to bring its app forward. */
export async function openFromBar(laneId: string, targetId: string): Promise<void> {
  if (!inTauri) return;
  await appCall('open_from_bar', { laneId, targetId });
}

/** A PR the board lists, with the worktrees that hold it or that its sessions are listed under,
 *  and the apps, for a window without the board to show its card (PrCard.tsx). Null once the
 *  board no longer lists it. */
export async function prAt(key: string): Promise<PrAt | null> {
  if (!inTauri) return null;
  return (await appCall('pr_at', { key })) ?? null;
}

/** A session with its worktree and the apps, for a window without the board to build the
 *  session's menu (menus.ts). Null once the board no longer has it. */
export async function sessionAt(key: string): Promise<{ lane: Lane; session: Session; apps: Board['apps'] } | null> {
  if (!inTauri) return null;
  return (await appCall('session_at', { key })) ?? null;
}

/** What the floating bar shows. Outside the app it comes from ./bar-feed.json. */
export async function getBarFeed(): Promise<BarFeed> {
  if (inTauri) return appCall('bar_feed');
  const res = await fetch('./bar-feed.json');
  if (!res.ok) throw new Error('No bar-feed.json next to the page.');
  return (await res.json()) as BarFeed;
}

/** Calls `cb` with each new bar feed; the engine sends one only when it changed. */
export function onBarFeed(cb: (feed: BarFeed) => void): () => void {
  return onServerEvent('bar-feed', cb);
}

/* ---- Cards pinned to the desktop (src-tauri/src/desktop.rs) ---- */

/** What's pinned to the desktop, in the order it was pinned. */
export async function desktopPins(): Promise<DesktopPinned[]> {
  if (!inTauri) return [];
  return appCall('desktop_pins');
}

/** Calls `cb` with what's pinned whenever a card is pinned or taken off, from any window. */
export function onDesktopPins(cb: (pins: DesktopPinned[]) => void): () => void {
  return onServerEvent('desktop-pins', cb);
}

/** Pins a session, worktree or todo to the desktop, or brings its card up if it's there. */
export async function pinToDesktop(pin: DesktopPinned): Promise<void> {
  if (!inTauri) return;
  await appCall('pin_to_desktop', { pin });
}

/** A thing is being dragged in this window (a pill on the bar, a row in a list, a result in the
 *  quick panel): once the pointer leaves the window its card follows it onto the desktop, until
 *  the button comes up (desktop.rs `drag_out`). */
export async function dragToDesktop(pin: DesktopPinned): Promise<void> {
  if (!inTauri) return;
  await appCall('drag_to_desktop', { pin });
}

/** Calls `cb` when the pointer of a drag this window started leaves the window (true) or comes
 *  back over it: a page may hear nothing of a pointer outside its window. */
export function onDesktopDragAway(cb: (away: boolean) => void): () => void {
  return onWindowEvent('desktop-drag-away', cb);
}

/** Calls `cb` when a drag this window started is over: `kept` when its card stayed on the
 *  desktop, not when the button came up back over this window. */
export function onDesktopDragEnd(cb: (kept: boolean) => void): () => void {
  return onWindowEvent('desktop-drag-end', (e) => cb(e.kept));
}

/** Takes a card off the desktop. */
export async function unpinFromDesktop(pin: DesktopPinned): Promise<void> {
  if (!inTauri) return;
  await appCall('unpin_from_desktop', { pin });
}

/** What this window's card shows; null once it's no longer pinned. */
export async function getDesktopFeed(): Promise<DesktopFeed | null> {
  return appCall('desktop_feed');
}

/** Calls `cb` with each new feed for this window's card; the engine sends one only when it changed. */
export function onDesktopFeed(cb: (feed: DesktopFeed) => void): () => void {
  return onWindowEvent('desktop-feed', cb);
}

/** A card on the desktop measured itself; its window takes that size, keeping the point `keep`
 *  (from its top left) where it is on the screen, if given: a bot's face, as the bubble over it
 *  opens and closes (desktop.rs `fitted`). */
export async function fitDesktop(width: number, height: number, keep?: [number, number]): Promise<void> {
  if (!inTauri) return;
  await appCall('fit_desktop', { width, height, keep: keep ?? null });
}

/** The pointer came onto this desktop card, or left it: a session's card shows lines to the cards
 *  of the sessions it came from or that came of it. */
export async function desktopHover(on: boolean): Promise<void> {
  if (!inTauri) return;
  await appCall('desktop_hover', { on });
}

/** What the window of lines between desktop cards draws now (lineage.rs). */
export async function getLineageFeed(): Promise<LineageFeed | null> {
  if (!inTauri) return null;
  return appCall('lineage_feed');
}

/** Calls `cb` with what the window of lines between desktop cards draws, as it changes. */
export function onLineageFeed(cb: (feed: LineageFeed) => void): () => void {
  return onWindowEvent('lineage-feed', cb);
}

/* ---- Floating bar / notch mode (src-tauri/src/bar.rs) ---- */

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
  return appCall('bar_mode');
}

/** Keeps the bar docked in the notch open, or lets it close when the pointer leaves. */
export async function setNotchOpen(keep: boolean): Promise<void> {
  if (!inTauri) return;
  await appCall('set_notch_open', { keep });
}

/** Floats the bar, docks it in the notch, puts it in the menu bar, or turns it off. */
export async function setBarMode(mode: BarMode): Promise<void> {
  if (!inTauri) return;
  await appCall('set_bar_mode', { mode });
}

/** Calls `cb` whenever the bar moves between floating, the notch, the menu bar and off, or the
 *  notch it docks into changes (a display plugged in or out). */
export function onBarMode(cb: (view: BarModeView) => void): () => void {
  return onServerEvent('bar-mode', cb);
}

/** Tells Codealong the shape the docked bar shows, in its page's points from the top left, and how
 *  far past it the page draws (bar.ts `notchReach`): the window takes clicks only on the shape, and
 *  at rest is no bigger than what's drawn (bar.rs). */
export async function notchShape(x: number, y: number, w: number, h: number, reach: { side: number; under: number }): Promise<void> {
  if (!inTauri) return;
  await appCall('notch_shape', { x, y, w, h, side: reach.side, under: reach.under });
}

/** Calls `cb` when the pointer comes onto the docked bar's shape or leaves it: its window lets the
 *  pointer through elsewhere, so the page hears nothing of it itself. */
export function onNotchPointer(cb: (on: boolean) => void): () => void {
  return onWindowEvent('notch-pointer', cb);
}

/** The notch itself is being dragged, `dx` across since the button went down: Codealong takes the
 *  docked bar where the pointer goes and docks it on the screen it's let go on (bar.rs `drag`).
 *  Whether it started: only a docked bar is dragged. */
export async function notchDrag(dx: number): Promise<boolean> {
  if (!inTauri) return false;
  return appCall('notch_drag', { dx });
}

/** Calls `cb` once a drag of the notch is over, docked on the screen it was let go on. */
export function onNotchDragEnd(cb: () => void): () => void {
  return onWindowEvent('notch-drag-end', () => cb());
}

/** The bar docked in the notch shows a session under its line and takes the keyboard for it, or
 *  has put it away and hands the keyboard back to the app you're in (bar.rs `set_keys`). */
export async function notchKeys(on: boolean): Promise<void> {
  if (!inTauri) return;
  await appCall('notch_keys', { on });
}

/** Calls `cb` when the docked bar loses the keyboard without having given it up: a click
 *  somewhere else, or another window or app taking it. */
export function onNotchKeys(cb: (has: boolean) => void): () => void {
  return onWindowEvent('notch-keys', cb);
}

/** Calls `cb` when the shortcut that goes through what waits on you is pressed while the bar is
 *  docked in the notch (quick.rs `work_through`). */
export function onWaitingShortcut(cb: () => void): () => void {
  return onWindowEvent('waiting-shortcut', () => cb());
}

/** Keeps the session the docked bar shows on the desktop, in a window of its own where its card
 *  is (kept.rs): the card as the page measured it, in CSS pixels from the window's top left. */
export async function keepNotchSession(key: string, card: PillRect): Promise<void> {
  if (!inTauri) return;
  await appCall('keep_notch_session', { key, ...card });
}

/* ---- Peek and kept session windows (peek.rs, kept.rs) ---- */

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
  await appCall('peek_open', { key, pill, focus, rename });
}

/** Shows a bot's session in the peek from its face on the desktop (DesktopBot.tsx), ready to
 *  type into: under the face or over it, its tail pointing at the face (peek.rs `from_face`). */
export async function peekFromFace(key: string, face: PillRect): Promise<void> {
  if (!inTauri) return;
  await appCall('peek_open', { key, pill: face, face: true, focus: true });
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
  await appCall('peek_open', { key, pill, beside: true, focus: false, find: find ?? null });
}

/** The peek's page is laid out for the open `id`, at this height: time to show it. */
export async function peekReady(id: number, height: number): Promise<void> {
  if (!inTauri) return;
  await appCall('peek_ready', { id, height });
}

/** The peek's page changed size while up. */
export async function peekFit(height: number): Promise<void> {
  if (!inTauri) return;
  await appCall('peek_fit', { height });
}

/** A click in the peek: it takes the keyboard. */
export async function peekFocus(): Promise<void> {
  if (!inTauri) return;
  await appCall('peek_focus');
}

export async function peekHide(): Promise<void> {
  if (!inTauri) return;
  await appCall('peek_hide');
}

/** You're dragging the peek's edge: its window takes that size (peek.rs). */
export async function peekResize(width: number, height: number): Promise<void> {
  if (!inTauri) return;
  await appCall('peek_resize', { width, height });
}

/** You're dragging the peek by its header, and the pointer has gone this far since the button
 *  went down: from here its window goes where the pointer takes it, and the session is kept on
 *  the desktop where the button comes up (peek.rs). */
export async function peekDrag(dx: number, dy: number): Promise<void> {
  if (!inTauri) return;
  await appCall('peek_drag', { dx, dy });
}

/** Keeps the session the peek shows on the desktop, in a window of its own where the peek is
 *  (kept.rs). */
export async function keepSession(): Promise<void> {
  if (!inTauri) return;
  await appCall('keep_session');
}

/** The session this window keeps on the desktop; null once it's no longer kept. */
export async function keptSession(): Promise<string | null> {
  return appCall('kept_session');
}

/** A kept session's page has laid it out: time to show its window. */
export async function keptReady(): Promise<void> {
  if (!inTauri) return;
  await appCall('kept_ready');
}

/** A click in a kept session: it takes the keyboard. */
export async function keptFocus(): Promise<void> {
  if (!inTauri) return;
  await appCall('kept_focus');
}

/** You're dragging a kept session's edge: its window takes that size, keeping its top left corner. */
export async function keptResize(width: number, height: number): Promise<void> {
  if (!inTauri) return;
  await appCall('kept_resize', { width, height });
}

/** Takes this window's session off the desktop, which closes the window. */
export async function keptClose(): Promise<void> {
  if (!inTauri) return;
  await appCall('kept_close');
}

/** Calls `cb` when this kept session's window takes the keyboard (true) or loses it. */
export function onKeptKeys(cb: (has: boolean) => void): () => void {
  return onWindowEvent('kept-keys', cb);
}

/** Calls `cb` when this kept session's window follows a moved session to its copy in place. */
export function onKeptSession(cb: (key: string) => void): () => void {
  return onWindowEvent('kept-session', cb);
}

/** Calls `cb` when the peek is asked to show a session. */
export function onPeekOpen(cb: (open: PeekOpen) => void): () => void {
  return onWindowEvent('peek-open', cb);
}

/** Calls `cb` when the peek has hidden. */
export function onPeekHidden(cb: () => void): () => void {
  return onWindowEvent('peek-hidden', () => cb());
}

/** Calls `cb` with what the peek shows whenever that changes; the bar marks the session with it. */
export function onPeekShown(cb: (shown: PeekShown) => void): () => void {
  return onWindowEvent('peek', cb);
}

/** Asks the floating bar to show a note, by the emblem of the session it's about. */
export async function barNote(note: BarNote): Promise<void> {
  if (!inTauri) return;
  await emitTo('bar', 'bar-note', note);
}

/** What one window asks another to say as a toast, and whether it's that something went wrong. */
export interface ToastAsked {
  text: string;
  wrong: boolean;
}

/** Asks a board window (by its label) to say something as a toast: how something done from the
 *  peek it opened went (Peek.tsx). */
export async function windowToast(label: string, said: ToastAsked): Promise<void> {
  if (!inTauri) return;
  await emitTo(label, 'toast', said);
}

/** Calls `cb` with what another window asks this one to say as a toast. */
export function onWindowToast(cb: (said: ToastAsked) => void): () => void {
  return onWindowEvent('toast', cb);
}

/** Calls `cb` with notes other windows ask the bar to show. */
export function onBarNote(cb: (note: BarNote) => void): () => void {
  return onWindowEvent('bar-note', cb);
}

/* ---- Quick panel and waiting window (quick.rs, waiting.rs) ---- */

/** What the quick panel opens for. Everything is optional: the shortcut opens it with nothing. */
export interface QuickOpen {
  /** The worktree a new session starts in. */
  laneId?: string | null;
  /** The usage bar opens on this account's default model for this open alone. */
  account?: string;
  /** The project to show; the panel's own choice when left out. */
  project?: string | null;
  /** The todo a new session is for, and the prompt it starts as. Without the prompt, the
   *  panel writes the todo's. */
  todo?: string | null;
  /** Several todos for one new session, in place of `todo`; the prompt has each of them. */
  todos?: string[];
  /** An explicit empty prompt starts fresh even when the panel is folded (quick.rs). */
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
  await appCall('show_quick', { context: context as unknown as JsonValue });
}

/** Opens the quick panel on a session Codealong offers to start (agentTasks.ts): its prompt
 *  filled in, in its worktree or a chat of its own, to send on the agent you pick. */
export async function askAgent(task: AgentTask): Promise<void> {
  const where: QuickOpen = task.laneId ? { laneId: task.laneId, project: task.project ?? null } : { chat: true };
  await showQuick({ ...where, prompt: task.prompt, opener: windowLabel() });
}

export async function hideQuick(): Promise<void> {
  if (!inTauri) return;
  await appCall('hide_quick');
}

/** The quick panel's page is laid out for the latest open, at this height: time to show it. An
 *  open from Codealong's own script gets its height as the script's result instead (Quick.tsx);
 *  this is for the page that opened itself. */
export async function quickReady(height: number): Promise<void> {
  if (!inTauri) return;
  await appCall('quick_ready', { height });
}

/** Calls `cb` when the quick panel has hidden, by Escape, a click elsewhere or its shortcut. */
export function onQuickHidden(cb: () => void): () => void {
  return onWindowEvent('quick-hidden', () => cb());
}

/** Calls `cb` when the chat shortcut is pressed while the quick panel is up (quick.rs
 *  `toggle_chat`): the page goes to General chat, or puts the panel away when it's there. */
export function onQuickChat(cb: () => void): () => void {
  return onWindowEvent('quick-chat', () => cb());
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
  await appCall('show_waiting', { context: context as unknown as JsonValue });
}

/** What the latest open of the waiting window asked for, for its page as it comes up. */
export async function waitingAsked(): Promise<WaitingOpen | null> {
  if (!inTauri) return null;
  const raw = await appCall('waiting_asked');
  return raw && typeof raw === 'object' && !Array.isArray(raw) ? (raw as WaitingOpen) : null;
}

/** Calls `cb` as the waiting window is brought up again, with what for. */
export function onWaitingOpen(cb: (context: WaitingOpen | null) => void): () => void {
  return onWindowEvent('waiting-open', cb);
}

/** Calls `cb` when the waiting window is put away. */
export function onWaitingHidden(cb: () => void): () => void {
  return onWindowEvent('waiting-hidden', () => cb());
}

/** Hand the first prompt to the app on this machine that will host the session. */
export async function startInApp(request: AppStart): Promise<void> {
  if (!inTauri) throw new Error('Starting a session needs the app.');
  return appCall('start_in_app', { request });
}

/** Starts a session from the quick panel and brings the app it started in forward. */
export async function startFromQuick(spec: StartSpec): Promise<Started | null> {
  if (!inTauri) throw new Error('Starting a session needs the app.');
  const started = await serverCall('start_from_quick', { spec });
  startMade();
  return started;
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
  return onWindowEvent('quick-start', cb);
}

/** One of the shortcuts that work in every app, the quick panel's unless `which` says, and
 *  whether it works. */
export async function quickShortcut(which: ShortcutStatus['which'] = 'quick'): Promise<ShortcutStatus> {
  const preview: ShortcutStatus = { which, shortcut: { quick: 'Option+Cmd+/', chat: "Option+Cmd+'", waiting: 'Option+Cmd+.', improve: 'Option+Cmd+,', main: 'Option+Cmd+;', talk: 'Option+Cmd+[', talkorchestrator: 'Option+Cmd+]', listen: 'Option+Cmd+=' }[which], error: null };
  if (!inTauri) return preview;
  return (await appCall('quick_shortcut', { which })) ?? preview;
}

/** Turns the shortcuts off while Settings records a new one, and back on. */
export async function pauseQuickShortcut(paused: boolean): Promise<void> {
  if (!inTauri) return;
  await appCall('pause_quick_shortcut', { paused });
}

/** Calls `cb` when one of the shortcuts changes or stops working; the status says which. */
export function onQuickShortcut(cb: (status: ShortcutStatus) => void): () => void {
  return onServerEvent('quick-shortcut', cb);
}
