// The main window's keys, wherever the keyboard is in it but a dialog: what each does is
// below, by the view it's in and the row selected. The window passes everything the keys read
// or do (`MainKeys`); the listener reads it as the latest render has it.
//
// Keyboard map: the design system's Surfaces page.

import { useEffect, type Dispatch, type MutableRefObject, type RefObject, type SetStateAction } from 'react';
import { showMain } from './api';
import type { ListRow } from './boardLists';
import type { MenuAction } from './contextMenu';
import { filterPressed } from './findKeys';
import { historyChord } from './history';
import { AGENT_BAY, listedStatus, seenable } from './lanes';
import { useLatest } from './latest';
import * as menus from './menus';
import type { Pins } from './pins';
import { chordPressed, cmd, ctrl, held, platform, typed } from './platform';
import { queueKey, type QueueAction, type Went } from './queue';
import { reloadPressed } from './reload';
import { autoSnoozeIn, snoozeChordIndex } from './snooze';
import type { TodoItem } from './todos';
import type { ListPicksKeys } from './useListPicks';
import type { Bay, Lane, ProjectSummary, Session } from './types';
import { dialogUp } from './ui/focusTrap';
import { openSwitcher, projectForDigit } from './ui/ProjectSwitcher';
import type { PrRowItem } from './ui/PrsView';
import type { SessionItem } from './ui/SessionsView';
import { zoomStep, type ZoomStep } from './zoom';
import { backToConversation } from './botConversation';

/** The chords Sessions' box hands the list: ⌥↑ ⌥↓ (with ⇧, to what waits on you), ⌃⌘ with a
 *  menu's letter or ↑ ↓, ⇧⌘F and ⌃Tab. A text field has no use of its own for any of them but
 *  ⌥↑ ⌥↓, which jump to a paragraph's start or end. */
function listChord(e: KeyboardEvent): boolean {
  if (reorderKey(e)) return true;
  const vertical = e.key === 'ArrowUp' || e.key === 'ArrowDown';
  if (held(e, 'Alt') || held(e, 'Alt', 'Shift')) return vertical;
  if (held(e, 'Ctrl', 'Cmd')) return vertical || menus.chordLetter(e.key);
  if (held(e, 'Shift', 'Cmd')) return e.key.toLowerCase() === 'f';
  return viewTab(e);
}

/** Reordering chords for pinned rows and todos (Ctrl+Cmd+Up/Down on macOS). */
export const REORDER_CHORDS = { up: 'Ctrl+Cmd+Up', down: 'Ctrl+Cmd+Down' } as const;

/** View-cycling chords (Ctrl+Tab / Ctrl+Shift+Tab). */
export const CYCLE_VIEW_CHORDS = { next: 'Ctrl+Tab', prev: 'Ctrl+Shift+Tab' } as const;

/** ⌃⌘↑ (-1) or ⌃⌘↓ (1), which move a row among the pins or the todos, as this platform has them;
 *  0 for any other key. */
export function reorderKey(e: KeyboardEvent): -1 | 0 | 1 {
  return chordPressed(REORDER_CHORDS.up, e) ? -1 : chordPressed(REORDER_CHORDS.down, e) ? 1 : 0;
}

/** ⌃Tab and ⌃⇧Tab, through the views as through tabs. */
function viewTab(e: KeyboardEvent): boolean {
  return chordPressed(CYCLE_VIEW_CHORDS.next, e) || chordPressed(CYCLE_VIEW_CHORDS.prev, e);
}

/** Each view's chord: ⇧⌘ and the view's first letter, from any view and any field. Canvas has B
 *  (board) because clipboard managers take ⇧⌘C for themselves (Maccy's popup ships on it), and
 *  Schedules L (later) because Sessions has S. The sidebar shows a view's chord as you point at it. */
export const VIEW_CHORDS: Record<string, string> = { queue: 'Shift+Cmd+I', sessions: 'Shift+Cmd+S', prs: 'Shift+Cmd+P', todo: 'Shift+Cmd+T', schedules: 'Shift+Cmd+L', kanban: 'Shift+Cmd+K', canvas: 'Shift+Cmd+B' };

/** The main window's keys for where the row selected lives: a new session there, and opening it
 *  in a terminal, the editor, the Claude app, Codex, its preview and its PR on GitHub. A worktree's
 *  strip says them (Inspector.tsx), from here. */
export const PLACE_CHORDS = { newSession: 'Cmd+N', terminal: 'Cmd+1', editor: 'Cmd+2', claudeApp: 'Cmd+3', codex: 'Cmd+4', preview: 'Cmd+5', github: 'Cmd+O' } as const;

/** The view a key event goes to (`VIEW_CHORDS`), or none. */
export function viewOfKey<V extends string>(e: Pick<KeyboardEvent, 'key' | 'code' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>, views: readonly { id: V }[]): V | null {
  return views.find((v) => chordPressed(VIEW_CHORDS[v.id] ?? '', e))?.id ?? null;
}

/** Every view with a chord, for the windows that don't know which the board's window has. */
const EVERY_VIEW = Object.keys(VIEW_CHORDS).map((id) => ({ id }));

/** A view's chord pressed in a window that floats (the notch, the quick panel, the waiting
 *  window, the peek and a session kept on the desktop) brings Codealong's window forward on that
 *  view, once `away` has put away what has to go for it, as Open in main window does. It's taken
 *  before the window's own keys and its fields' (the quick panel has ⌘P and ⌘T with ⇧ too), as
 *  the board's window takes it from any field. */
export function useViewKeys(away?: () => void): void {
  const awayNow = useLatest(away);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.isComposing || dialogUp()) return;
      const view = viewOfKey(e, EVERY_VIEW);
      if (!view) return;
      e.preventDefault();
      e.stopPropagation();
      awayNow.current?.();
      void showMain({ kind: 'view', view });
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [awayNow]);
}

/** Whether the keyboard is in the box at the foot of Sessions' panel: a session's reply box, or New
 *  session's (NewSession.tsx). */
const inPanelBox = () => !!document.activeElement?.closest('.ca-sessinsp .ca-composer, .ca-newsess .ca-quick-box');

/** Whether the keyboard is in a text field (other than search, which has keys of its own). */
function inField(el: Element | null, search: HTMLInputElement | null): boolean {
  if (!el || el === search) return false;
  return el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement || (el as HTMLElement).isContentEditable;
}

/** What the keys read and do, as the window has it. `V` is the window's views. */
export interface MainKeys<V extends string> {
  view: V;
  /** The views in the order ⌃Tab and v go through them; each has a chord (`VIEW_CHORDS`). */
  views: readonly { id: V }[];
  /** A sheet that has the keyboard while it's open: Settings or Analytics, the preview URL's, rename. */
  settings: boolean;
  previewFor: string | null;
  renaming: string | null;
  /** A session's panel takes the whole window. */
  panelMax: boolean;
  selected: ListRow | null;
  visible: ListRow[];
  pickedRows: TodoItem[];
  /** Rows picked together in the view's list (useListPicks.ts), and what the keys do to them;
   *  null where the view has no list. */
  listPicks: ListPicksKeys | null;
  selectedLane: Lane | null;
  /** Where ⌘N starts a session. */
  startLaneId: string | null;
  /** Where ⌃` opens a terminal: the session whose conversation shows, or whose line is selected,
   *  else the worktree ⌘N starts in. */
  terminalAt: { lane: Lane; session: Session | null } | null;
  /** The session whose panel shows, in any view (mainSelection.ts `shownSessionOf`): Esc goes back
   *  from its bot's session's record to the conversation, as ⌃- does. */
  shownSession: string | null;
  projects: ProjectSummary[];
  pinnedRows: SessionItem[];
  /** The bots' own rows under Bots, in your order (bots.ts `useBotOrder`). */
  botsListed: readonly SessionItem[];
  /** The worktree headings showing in Sessions grouped by worktree, by id, in display order. */
  orderedLanes: readonly string[];
  pinnedPrRows: PrRowItem[];
  sessionPins: Pins;
  prPins: Pins;
  /** The list's find (ui/ListBar.tsx), while it shows. */
  searchRef: RefObject<HTMLInputElement | null>;
  listRef: RefObject<HTMLDivElement | null>;
  /** The canvas's own keys, which say whether they took one. */
  canvasKeys: { readonly current: (e: KeyboardEvent) => boolean };
  /** The Kanban view's arrows, which say whether they took one. */
  kanbanKeys: { readonly current: (e: KeyboardEvent) => boolean };
  /** A g pressed a moment ago, for g n, g w, g t and g r. */
  gPending: MutableRefObject<boolean>;
  /** The Todo view's own keys, which say whether they took one. */
  todoKeys: { readonly current: (e: KeyboardEvent, key: string) => boolean };
  /** Back or forward through the sessions looked at, and whether the next one's box takes the cursor. */
  travel: { readonly current: (dir: 'back' | 'forward', box: boolean) => void };
  /** The selected row's menu actions, which P, A, R and the ⌃⌘ chords run. */
  actionsRef: { readonly current: { session: (lane: Lane, s: Session, pin: 'session' | 'worktree') => menus.SessionActions; lane: (lane: Lane) => menus.LaneActions } };
  openSettings: () => void;
  runQueue: (action: QueueAction, box?: boolean) => boolean;
  /** Advances Sessions' waiting queue as a session leaves (useWaitingQueue.ts `left`): used by
   *  ⇧⌘E on an already-archived session so it still moves on when another session waits. */
  leaveQueue: (from: string, done: menus.Left, box?: boolean) => Went;
  /** Next or Back through what waits on you in the view shown (useViewQueues.ts `step`): in PRs,
   *  Todo and Kanban, and in Sessions from a worktree's heading or past the last session, on to
   *  the view where the next kind waits. */
  stepView: { readonly current: (action: 'next' | 'back') => boolean };
  toggleSidebar: () => void;
  pickProject: (name: string) => void;
  startForTodos: (rows: TodoItem[]) => void;
  startForTodo: (row: TodoItem) => void;
  /** New session in the window's panel, and the quick panel, each starting in `laneId`. */
  newSession: (at: { laneId: string | null }) => void;
  openQuick: (at: { laneId: string | null }) => void;
  /** Opens the list's find, or gives it the keyboard back, with its words selected. */
  openFind: () => void;
  setQuery: (query: string) => void;
  setCanvasFit: Dispatch<SetStateAction<number>>;
  openRow: (row: ListRow | null) => void;
  setView: (view: V) => void;
  togglePanelMax: () => void;
  /** A PR's panel takes the whole window, or gives the list its place back. */
  togglePrPanelMax: () => void;
  movePinnedSession: (key: string, index: number) => void;
  /** Moves a bot's row, by its session's key, to insertion point `index` among the bots'. */
  moveBot: (key: string, index: number) => void;
  moveGroupLane: (id: string, index: number) => void;
  move: (delta: number) => void;
  /** Puts the cursor in the session panel's box, once the click that selected it is done. */
  focusBox: () => void;
  open: (lane: Lane | null, targetId: string | null | undefined) => void;
  copy: (text: string | null | undefined, what: string) => void;
  /** Says why a key did nothing, in the window's toast. */
  say: (text: string) => void;
  markSeen: (keys: string[]) => void;
  setSelectedKey: (key: string) => void;
  /** Zooms every board window a step (zoom.ts). */
  zoom: (step: ZoomStep) => void;
  /** Reads again what the window shows (reload.ts). */
  reload: () => void;
}

/** Runs ⇧⌘E on the selected session (or picked sessions): marks it done, advances past an
 *  already-archived session in Sessions when another session waits, or says why nothing ran. */
function runDoneKey<V extends string>(
  keys: Pick<MainKeys<V>, 'view' | 'selected' | 'actionsRef' | 'leaveQueue' | 'say'>,
  picking: boolean,
  picked: (name: string) => MenuAction | undefined,
  inBox: boolean,
): void {
  if (picking) {
    const act = picked('done');
    if (act) act.run();
    else if (keys.view === 'sessions') keys.say('They’re archived already.');
    return;
  }
  if (keys.selected?.kind !== 'agent') return;
  const { lane, session } = keys.selected;
  const act = keys.actionsRef.current.session(lane, session, 'session').done;
  if (act) return act.run();
  if (keys.view === 'sessions' && session.archived && !lane.teammate && keys.leaveQueue(session.key, 'archived already', inBox) === 'on') return;
  keys.say('It’s archived already.');
}

/** Does what a key pressed in the main window does. */
export function onMainKey<V extends string>(e: KeyboardEvent, keys: MainKeys<V>): void {
  const { view, views: VIEWS, settings, previewFor, renaming, panelMax, selected, visible, pickedRows, listPicks, selectedLane, startLaneId, terminalAt, shownSession, projects, pinnedRows, botsListed, orderedLanes, pinnedPrRows, sessionPins, prPins, searchRef, listRef, canvasKeys, kanbanKeys, gPending, todoKeys, travel, actionsRef, openSettings, runQueue, stepView, toggleSidebar, pickProject, startForTodos, startForTodo, newSession, openQuick, openFind, setQuery, setCanvasFit, openRow, setView, togglePanelMax, togglePrPanelMax, movePinnedSession, moveBot, moveGroupLane, move, focusBox, open, copy, say, markSeen, setSelectedKey, zoom, reload } = keys;
  const typing = document.activeElement === searchRef.current;
  // ⌘ held, whatever else is (Ctrl on Linux, platform.ts).
  const mod = cmd(e);
  const key = e.key.toLowerCase();
  // One of `PLACE_CHORDS`, by the key typed with ⌘, so a digit on the keypad is one too.
  const placeKey = (name: keyof typeof PLACE_CHORDS) => mod && key === PLACE_CHORDS[name].slice(PLACE_CHORDS[name].lastIndexOf('+') + 1).toLowerCase();
  const inBox = view === 'sessions' && inPanelBox();
  // Sessions takes no plain letters: a click on a row puts the cursor in the panel's box, and a
  // word typed on the list by mistake would otherwise pin, archive or rename. Its keys are
  // chords, which work from the box too (`listChord`) and in the other views as well.
  const letters = view !== 'sessions';
  // ⌃⌘, with a menu's letter or ↑ ↓.
  const chord = held(e, 'Ctrl', 'Cmd');
  // Several rows picked in the view's list: the keys that act on one act on all of them, by the
  // names one row's actions have.
  const picking = !!listPicks && listPicks.count > 0;
  const picked = (name: string): MenuAction | undefined => {
    const acts = picking ? listPicks?.actions() : null;
    const it = acts ? (acts as unknown as Record<string, MenuAction | { items: unknown } | undefined>)[name] : undefined;
    return it && !('items' in it) ? it : undefined;
  };
  const vertical = e.key === 'ArrowUp' || e.key === 'ArrowDown';
  const toTerminal = chordPressed(menus.CHORDS.terminal ?? '', e);
  const mergeDone = chordPressed(menus.CHORDS.mergeDone ?? '', e);
  const autoSnoozeKey = chordPressed(menus.CHORDS.snooze ?? '', e);
  const toView = viewOfKey(e, VIEWS);
  // ⌘= and ⌘- zoom the window and ⌘0 puts it back, as in VS Code, from any field or sheet. The
  // canvas has them for its own zoom wherever its keys work: not in a field or the panel beside it.
  const zoomTo = zoomStep(e);
  const canvasZooms = view === 'canvas' && !inField(document.activeElement, null) && !document.activeElement?.closest('.ca-insp');
  if (zoomTo && !canvasZooms) {
    e.preventDefault();
    zoom(zoomTo);
    return;
  }
  // ⌘R reloads what the window shows, as a browser's does, from any field or sheet.
  if (reloadPressed(e)) {
    e.preventDefault();
    reload();
    return;
  }
  // Escape in a session panel's box gives the list its keys back (a click on a row put them
  // there). While its turn runs the box takes Escape first, a second stopping it (SessionReply.tsx).
  // With the panel expanded there's no list to give them to, so the window has them.
  if (e.key === 'Escape' && !e.isComposing && !e.defaultPrevented && inBox) {
    e.preventDefault();
    if (panelMax) (document.activeElement as HTMLElement).blur();
    else listRef.current?.focus();
    return;
  }
  // ⇧⌘F from a PR panel's own fields (its review box, the files' filter), which have no use for it:
  // in PRs, and in Sessions, where a session's PR shows in its panel's place.
  const prMaxKey = (view === 'prs' || view === 'sessions') && held(e, 'Shift', 'Cmd') && key === 'f' && !!document.activeElement?.closest('.ca-prpanel');
  // ⌥⌘F, which filters the list (⌘F finds in the whole window, ui/WindowFind.tsx).
  const findKey = filterPressed(e);
  // ⌃⌘S, the sidebar's, from any field too: from a session's box above all, where the keyboard
  // usually is while its panel takes the whole window and the sidebar is hidden.
  const sidebarKey = mod && ctrl(e) && key === 's';
  // ⌥⌘ digits switch projects. ⌥ changes the character, so they go by the key's code. Not with ⌃
  // as well, as in the quick panel.
  const digit = /^Digit(\d)$/.exec(e.code);
  const projectKey = menus.projectChordDigit(e) !== null;
  // What gets past a text field with a digit: on macOS ⌥⌘ and it with ⌃ or ⇧ as well, as it always
  // has, which open a row's places further on.
  const fieldDigit = platform() === 'mac' ? mod && e.altKey && !!digit : projectKey;
  // A text field, a todo's title or description say, keeps its keys but for the window's own ⌘
  // ones, ⌃-, ⌃`, a view's ⌃ and digit, and Sessions' box for the list's chords and the session's
  // ⌘E, ⇧⌘E and ⇧⌘M.
  if (inField(document.activeElement, searchRef.current) && !(inBox && listChord(e)) && !prMaxKey && !findKey && !sidebarKey && !historyChord(e) && !toTerminal && !toView && !fieldDigit && !((mergeDone || autoSnoozeKey) && view === 'sessions') && !(mod && (key === 'k' || key === 'p' || e.key === ',' || (((e.code === 'BracketRight' || e.code === 'BracketLeft') && (view === 'sessions' || view === 'prs' || view === 'todo' || view === 'kanban')) || (key === 'e' && view === 'sessions'))))) return;
  if (mod && e.key === ',') {
    e.preventDefault();
    openSettings();
    return;
  }
  // Settings has the keyboard while it's open, as the preview URL and rename sheets do, and so
  // does a dialog a panel opens over the window (Move to another account, MoveAccount.tsx).
  if (settings || previewFor || renaming || dialogUp()) return;
  // A button with the keyboard (a row's PR chip, reached by Tab) takes its own Enter, before the
  // list or a view's keys (the canvas's, Todo's) can open or start what's selected.
  if (e.key === 'Enter' && typed(e) && e.target instanceof HTMLButtonElement) return;
  // ⇧⌘ and a view's letter goes straight to it, from any view and any field (`VIEW_CHORDS`).
  if (toView) {
    e.preventDefault();
    setView(toView);
    return;
  }
  // What Queue shows is a card with keys of its own (WaitingWork.tsx), as in the waiting window: of
  // the keys below, the window keeps only those that aren't about a row.
  if (view === 'queue' && !historyChord(e) && !viewTab(e) && !sidebarKey && !projectKey && !(held(e, 'Cmd') && key === 'k') && !(mod && !ctrl(e) && key === 'p') && !placeKey('newSession')) return;
  // ⌃` opens a new terminal in the folder of what the window shows, as it opens VS Code's
  // terminal, from any view and any field: the session's own folder, else the worktree's.
  if (toTerminal) {
    e.preventDefault();
    const at = terminalAt;
    const act = at?.session ? actionsRef.current.session(at.lane, at.session, 'session').terminal : at ? actionsRef.current.lane(at.lane).terminal : undefined;
    if (act) act.run();
    else say(at ? `${at.lane.callsign} is on another device: a terminal opens only on this machine.` : 'Nothing selected has a folder to open a terminal in.');
    return;
  }
  // ⌃- goes back to what you were looking at before and ⌃⇧- forward again, from any
  // view and any field. From a session's box the cursor goes on to the next one's.
  if (historyChord(e)) {
    e.preventDefault();
    travel.current(e.shiftKey ? 'forward' : 'back', inPanelBox());
    return;
  }
  // ⇧⌘E marks the selected session done (menus.ts `CHORDS`), in any view, and from Sessions' box
  // as ⌘E beside it marks seen there. Done goes on to the next that waits, as ⌘E does; on an
  // already-archived session in Sessions it still advances when another session waits.
  // A panel shown in the row's place (StartingPanel.tsx, TodoStrip.tsx) takes it first.
  if (!e.defaultPrevented && chordPressed(menus.CHORDS.done ?? '', e)) {
    e.preventDefault();
    runDoneKey(keys, picking, picked, inBox);
    return;
  }
  // ⇧⌘M asks to merge the selected session's PR and mark the session done (menus.ts `CHORDS`,
  // Merge and done…), where it's the primary session of a PR that's ready to merge.
  if (!e.defaultPrevented && mergeDone) {
    e.preventDefault();
    if (picking || selected?.kind !== 'agent') return;
    const act = actionsRef.current.session(selected.lane, selected.session, 'session').mergeDone;
    if (act) act.run();
    else say('Nothing to merge: Merge and done… is for a PR’s primary session once the PR is ready to merge.');
    return;
  }
  // ⇧⌘H auto-snoozes the selected session(s) or PR(s) (menus.ts `CHORDS.snooze`), in any view
  // and from Sessions' box, as ⇧⌘E marks done there. A PR panel (PrStrip.tsx) takes it first.
  if (!e.defaultPrevented && autoSnoozeKey) {
    e.preventDefault();
    if (picking) {
      const acts = listPicks?.actions();
      const act = acts && 'snooze' in acts ? autoSnoozeIn(acts.snooze) : null;
      if (act) act.run();
      else say('None of them can be snoozed.');
      return;
    }
    if (selected?.kind !== 'agent') return;
    const act = autoSnoozeIn(actionsRef.current.session(selected.lane, selected.session, 'session').snooze);
    if (act) act.run();
    else say('It can’t be snoozed.');
    return;
  }
  // The queue's keys in Sessions (queue.ts `QUEUE_CHORDS`), from the panel's box too: ⌘] or
  // ⌥⇧↓ skips to the next session that waits on you and ⌘[ or ⌥⇧↑ goes back, with the cursor in
  // its box; ⌘E marks a finished turn seen and goes on, the keyboard staying where it was,
  // and from a session that doesn't wait on you goes on as ⌘] does. Elsewhere ⌘E marks seen
  // as `e` does (below). In the search field the arrows stay the field's own, whatever is
  // held with them: ↑ moves and selects in its text, and ↓ gives the list the keyboard (below).
  const queueStep = view === 'sessions' && !(typing && vertical) ? queueKey(e) : null;
  // With several picked, ⌘E marks them all seen, and stays on them.
  if (queueStep === 'seen' && picking) {
    e.preventDefault();
    const act = picked('seen');
    if (act) act.run();
    else say('None of them has a turn to mark seen.');
    return;
  }
  // On a worktree's heading, ⌘E marks its sessions seen, and stays on it.
  if (queueStep === 'seen' && selected?.kind === 'lane') {
    e.preventDefault();
    markSeen(selected.lane.sessions.filter(seenable).map((s) => s.key));
    return;
  }
  // Next from a worktree's heading, or past the last session that waits, goes on as the strip's
  // Next does: to the first, or to the view where the next kind waits.
  if (queueStep === 'next' && !picking) {
    e.preventDefault();
    stepView.current('next');
    return;
  }
  if (queueStep === 'next' || queueStep === 'back' || queueStep === 'seen') {
    e.preventDefault();
    runQueue(queueStep, queueStep === 'seen' ? inBox : true);
    return;
  }
  // ⌘] and ⌘[ (or ⌥⇧↓ ⌥⇧↑) go through what waits on you in PRs, Todo and Kanban too: the PRs
  // waiting on your review, the todos due and then those ready to start.
  const viewStep = (view === 'prs' || view === 'todo' || view === 'kanban') && !picking && !(typing && vertical) ? queueKey(e) : null;
  if (viewStep === 'next' || viewStep === 'back') {
    e.preventDefault();
    stepView.current(viewStep);
    return;
  }
  // ⌥⌘F filters the list from anywhere, as in Mail and Notes, but among a PR's files, whose own
  // filter takes it first (findKeys.ts, PrFiles.tsx).
  if (findKey) {
    if (e.defaultPrevented) return;
    e.preventDefault();
    openFind();
    return;
  }
  // ⌘K opens the quick panel, to find a session, a todo or a PR, or to start one where ⌘N would.
  if (held(e, 'Cmd') && key === 'k') {
    e.preventDefault();
    openQuick({ laneId: startLaneId });
    return;
  }
  if (mod && !ctrl(e) && key === 'p') {
    e.preventDefault();
    openSwitcher();
    return;
  }
  if (sidebarKey) {
    e.preventDefault();
    toggleSidebar();
    return;
  }
  if (projectKey && digit) {
    e.preventDefault();
    const name = projectForDigit(Number(digit[1]), projects);
    if (name) pickProject(name);
    return;
  }
  // ⌘⇧N is File › New window's, so it works with no window open too.
  if (placeKey('newSession') && !e.shiftKey) {
    e.preventDefault();
    // On a todo, the session is for the todo; on several picked, one session for all of them.
    if (pickedRows.length > 0) startForTodos(pickedRows);
    else if (selected?.kind === 'todo') startForTodo(selected);
    else newSession({ laneId: startLaneId });
    return;
  }
  if (typing) {
    if (e.key === 'Escape') {
      setQuery('');
      searchRef.current?.blur();
    } else if (e.key === 'ArrowDown' || e.key === 'Enter') {
      e.preventDefault();
      searchRef.current?.blur();
      if (e.key === 'Enter') {
        if (view === 'canvas') setCanvasFit((n) => n + 1);
        else openRow(selected);
      }
    }
    return;
  }
  // ⌘A picks every row listed, from the list (in a panel it's the page's), and Esc goes back to
  // the one the keyboard is on.
  const onList = !document.activeElement || document.activeElement === document.body || !!document.activeElement.closest('.ca-board-list');
  if (listPicks && held(e, 'Cmd') && key === 'a' && onList) {
    e.preventDefault();
    listPicks.all();
    return;
  }
  if (e.key === 'Escape' && picking) {
    e.preventDefault();
    listPicks?.clear();
    return;
  }
  // Esc from a bot's session's record goes back to its conversation (botConversation.ts), as ⌃-
  // does; the find bar the record opens with takes its own Esc first.
  if (e.key === 'Escape' && !e.isComposing && !e.defaultPrevented && backToConversation(shownSession)) {
    e.preventDefault();
    return;
  }
  // A ⌃⌘ chord the panel took for what it shows (a PR's strip, PrStrip.tsx) isn't also the row's,
  // which in Sessions is the session the PR was shown from.
  if (chord && e.defaultPrevented) return;
  // The canvas's keys, unless the keyboard is in the panel beside it; the Kanban view's arrows.
  if (view === 'canvas' && !document.activeElement?.closest('.ca-insp') && canvasKeys.current(e)) return;
  if (kanbanKeys.current(e)) return;
  if (gPending.current) {
    gPending.current = false;
    const bay = ({ n: 'needs', w: 'working', t: 'unread', r: 'review' } as Record<string, Bay | undefined>)[key];
    const first = visible.find((r) => r.kind === 'agent' && AGENT_BAY[listedStatus(r.session)] === bay);
    if (first) setSelectedKey(first.key);
    return;
  }
  const lane = selectedLane;
  // ⌃Tab and ⌃⇧Tab go through the views as they go through tabs; so does v outside Sessions.
  const tab = viewTab(e);
  if (tab || (key === 'v' && !mod && letters)) {
    e.preventDefault();
    const i = VIEWS.findIndex((x) => x.id === view);
    setView(VIEWS[(i + (tab && e.shiftKey ? VIEWS.length - 1 : 1)) % VIEWS.length].id);
    return;
  }
  if (todoKeys.current(e, key)) return;
  // ⇧↑ ⇧↓ pick the row above or below too, as ⇧-click does (the Todo view's own keys, above).
  if (listPicks && held(e, 'Shift') && vertical && selected) {
    e.preventDefault();
    listPicks.step(e.key === 'ArrowUp' ? -1 : 1);
    return;
  }
  // A menu's letter (outside Sessions) or its ⌃⌘ chord acts on all the rows picked: what doesn't
  // apply to any of them does nothing, and what's done to one at a time (rename) waits for one.
  // E marks seen below, and ⌘O opens PRs.
  const acts = picking ? listPicks?.actions() : null;
  if (acts && ((!mod && letters && key !== 'e') || (chord && !vertical))) {
    const found = menus.keyed(acts, key, chord);
    if (found) {
      e.preventDefault();
      found.action.run();
      return;
    }
    if (key === 'r') {
      e.preventDefault();
      say('Rename one at a time: Esc goes back to one.');
      return;
    }
    // Nor does one row's action run on the row the keyboard is on.
    if (chord || Object.values(menus.KEYS).includes(key.toUpperCase())) {
      e.preventDefault();
      return;
    }
  }
  if (held(e, 'Shift', 'Cmd') && key === 'f' && view === 'sessions' && selected?.kind === 'agent') {
    e.preventDefault();
    togglePanelMax();
    return;
  }
  if (held(e, 'Shift', 'Cmd') && key === 'f' && view === 'prs' && selected?.kind === 'pr' && !picking) {
    e.preventDefault();
    togglePrPanelMax();
    return;
  }
  // P, A and R run the selected row's menu actions (menus.ts `KEYS`), plain outside Sessions and
  // with ⌃⌘ anywhere, so each applies where the menu's would; ⌃⌘W closes a session's terminal
  // and ⌃⌘1 to ⌃⌘7 snooze it for one of its menu's times, which no letter alone does. P pins what's
  // selected: a session, or a worktree's heading in Sessions grouped by worktree. E, below, marks
  // seen more than one session at once.
  if (((!mod && letters) || chord) && selected && selected.kind !== 'pr' && selected.kind !== 'todo') {
    const acts = selected.kind === 'agent' ? actionsRef.current.session(selected.lane, selected.session, 'session') : actionsRef.current.lane(selected.lane);
    const found = menus.keyed(acts, key, chord);
    if (found && found.id !== 'seen') {
      // Not typed into a field the action opens (Rename's).
      e.preventDefault();
      found.action.run();
      return;
    }
  }
  // ⌃⌘1 to ⌃⌘8 snooze, and nothing else: on a row that can't be snoozed, or has no time
  // suggested for ⌃⌘8, they don't fall through to ⌘ and the same digit, which open things.
  if (chord && snoozeChordIndex(key) >= 0) {
    e.preventDefault();
    return;
  }
  // P pins the PR selected in PRs, as it pins what the other views list.
  if (((!mod && letters) || chord) && key === 'p' && view === 'prs' && selected?.kind === 'pr') {
    e.preventDefault();
    prPins.toggle(selected.pr.key);
    return;
  }
  // ⌃⌘↑ ⌃⌘↓ move a pinned session, worktree's heading or PR among the pins, and a bot among the
  // bots (a todo in Todos, above).
  const reorder = reorderKey(e);
  if (reorder) {
    e.preventDefault();
    // Insertion points: one up is the row's own index less one; one down is two past it.
    const step = (i: number) => (reorder < 0 ? i - 1 : i + 2);
    const bot = view === 'sessions' && selected?.kind === 'agent' ? botsListed.findIndex((r) => r.key === selected.key) : -1;
    if (bot >= 0) {
      moveBot(botsListed[bot].session.key, step(bot));
    } else if (view === 'sessions' && selected?.kind === 'agent' && sessionPins.set.has(selected.session.key)) {
      movePinnedSession(selected.session.key, step(pinnedRows.findIndex((r) => r.key === selected.key)));
    } else if (view === 'sessions' && selected?.kind === 'lane' && orderedLanes.includes(selected.lane.id)) {
      moveGroupLane(selected.lane.id, step(orderedLanes.indexOf(selected.lane.id)));
    } else if (view === 'prs' && selected?.kind === 'pr' && prPins.set.has(selected.pr.key)) {
      prPins.move(pinnedPrRows.map((r) => r.pr.key), selected.pr.key, step(pinnedPrRows.findIndex((r) => r.key === selected.key)));
    }
    return;
  }
  if (e.key === '/') {
    e.preventDefault();
    openFind();
  } else if (e.key === 'ArrowDown' || (key === 'j' && !mod && letters)) {
    // The arrows, and ⌥↑ ⌥↓ from Sessions' box, where the cursor goes on to the next one's.
    e.preventDefault();
    move(1);
    if (inBox && selected !== visible[visible.length - 1]) focusBox();
  } else if (e.key === 'ArrowUp' || (key === 'k' && !mod && letters)) {
    e.preventDefault();
    move(-1);
    if (inBox && selected !== visible[0]) focusBox();
  } else if (e.key === 'Enter' && !mod) {
    e.preventDefault();
    openRow(selected);
  } else if (e.key === 'Enter' && mod) {
    e.preventDefault();
    const primary = selected?.kind === 'agent' ? selected.session.openTarget : lane?.defaultTarget;
    const alt = lane?.targets.find(
      (t) => t.group === 'session' && !t.disabled && t.id !== primary && (selected?.kind !== 'agent' || t.id.startsWith(`s|${selected.session.key}|`)),
    );
    open(lane, alt?.id ?? 'l|editor');
  } else if (placeKey('terminal')) {
    e.preventDefault();
    open(lane, 'l|terminal');
  } else if (placeKey('editor')) {
    e.preventDefault();
    open(lane, 'l|editor');
  } else if (placeKey('claudeApp')) {
    e.preventDefault();
    open(lane, lane?.targets.find((t) => t.id.endsWith('|claude-app') && !t.disabled)?.id);
  } else if (placeKey('codex')) {
    e.preventDefault();
    open(lane, lane?.targets.find((t) => t.id.endsWith('|codex') && !t.disabled)?.id);
  } else if (placeKey('preview')) {
    e.preventDefault();
    if (lane?.preview) open(lane, 'l|preview');
  } else if (placeKey('github')) {
    e.preventDefault();
    const github = picked('github');
    if (github) github.run();
    else if (selected?.kind === 'pr') openRow(selected);
    else if (lane?.pr) open(lane, 'p|github');
  } else if (held(e, 'Alt', 'Cmd') && e.code === 'KeyC') {
    // ⌥⌘C copies the path, as Finder's Copy as pathname does (⇧⌘C is often a clipboard
    // manager's). By the key's code: ⌥ changes the character.
    e.preventDefault();
    copy(lane?.path, 'worktree path');
  } else if (mod && !e.shiftKey && !e.altKey && key === 'c' && !window.getSelection()?.toString()) {
    e.preventDefault();
    copy(lane?.branch, 'branch name');
  } else if (key === 'e' && ((!mod && letters) || held(e, 'Cmd')) && picking) {
    // With several picked, all of them.
    const act = picked('seen');
    if (act) act.run();
  } else if (key === 'e' && ((!mod && letters) || held(e, 'Cmd'))) {
    // ⌘E too, as in Sessions (above).
    const sessions = selected?.kind === 'agent' ? [selected.session] : selected?.kind === 'todo' ? (pickedRows.length > 0 ? pickedRows : [selected]).flatMap((r) => r.sessions.map((x) => x.session)) : (lane?.sessions ?? []);
    markSeen(sessions.filter(seenable).map((s) => s.key));
  } else if (key === 'g' && !mod && letters) {
    gPending.current = true;
    window.setTimeout(() => (gPending.current = false), 1200);
  }
}

/** Listens for the main window's keys. The listener is added again whenever what the keys act on
 *  changes, as it always was: a listener a session's panel adds in the same change (its ⌘⏎, its
 *  ⌘.) keeps hearing a key before this one does. */
export function useMainKeys<V extends string>(keys: MainKeys<V>): void {
  const latest = useLatest(keys);
  const { visible, selected, pickedRows, listPicks, selectedLane, startLaneId, terminalAt, move, open, openRow, copy, say, settings, previewFor, renaming, openSettings, newSession, startForTodo, startForTodos, view, setView, runQueue, leaveQueue, markSeen, sessionPins, prPins, pinnedRows, botsListed, orderedLanes, pinnedPrRows, movePinnedSession, moveBot, moveGroupLane, projects, pickProject, toggleSidebar, panelMax, togglePanelMax, togglePrPanelMax, actionsRef, todoKeys, travel } = keys;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => onMainKey(e, latest.current);
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [latest, visible, selected, pickedRows, listPicks?.count, selectedLane, startLaneId, terminalAt, move, open, openRow, copy, say, settings, previewFor, renaming, openSettings, newSession, startForTodo, startForTodos, view, setView, runQueue, leaveQueue, markSeen, sessionPins, prPins, pinnedRows, botsListed, orderedLanes, pinnedPrRows, movePinnedSession, moveBot, moveGroupLane, projects, pickProject, toggleSidebar, panelMax, togglePanelMax, togglePrPanelMax, actionsRef, todoKeys, travel]);
}
