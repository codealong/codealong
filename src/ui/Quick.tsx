// The quick panel's page (quick.rs has its window): a box to write in, which is a new session's, and
// under it what else you can do. The box holds the prompt, and at its foot where the session starts,
// what runs it, and Start (QuickBar.tsx, QuickStart.tsx), so what the settings set is what they're
// in (asked 2026-12-30: a bar under the list read as the list's). With nothing typed the list has
// the sessions that need you, then the ones whose turn ended, then a few todos ready to start, then
// the other sessions started in the last day; a few words find sessions, todos and PRs; a prompt has
// who else it could go to: the bots you write to most, the sessions Jev suggests, any other.
//
// A slash and the start of a name that start the text list the skills of the project's repos
// and of the accounts instead (skills.ts); one later on is words. ⏎ or ⇥ finishes the name,
// and that skill is the one a start runs, on an account whose agent reads it (one of the
// accounts that have it, for an account's own). A repo's picks where the session starts, the
// repo, in a worktree chosen as new work's is. The prompt goes with the skill's name written as
// that agent takes it.
//
// ⏎ starts a prompt, opens the first thing a search found, and with nothing typed does the first
// row (quick.ts `readsAsPrompt`, quickRows.ts `leadingKey`), or does the row you pick; ⌘⏎ always
// starts. What Jev suggests never changes which. ⏎ on a session or a PR shows it in Codealong,
// with its conversation or its details, and ⌥⏎ opens it where it lives (a PR on GitHub); ⌥⏎ on a
// todo shows it in Codealong. ⌘1 to ⌘9 do a row, ⌘P picks the project and ⌥⌘1 to ⌥⌘9 switch
// to one (⌥⌘0 to all of them), ⌘D picks the Mac (with others linked), ⌘T the repo, and ⌘B the
// worktree in it, in the same menu (a new one, one ready for new work, the main checkout, or one with work), ⌘L
// the agent, whose menu has the effort under its models (← → there), and ⌘O where it opens
// (with more than one place), ↑ in the empty input brings back the last draft and earlier
// prompts, and Escape closes. (⌘M is the Window menu's Minimize, which may take the key before
// the page sees it.)
//
// ⇥ on a session answers it, and ⏎ or ⇥ on a PR waiting on your review reviews it, in the waiting
// window (Waiting.tsx), which goes on from there to the rest that waits on you: the panel finds
// and starts, and answering is that window's.
//
// With voice on, the box takes what you say too (src-tauri/src/dictation.rs, useQuickDictation.ts):
// the key held to talk opens the panel from another app as it goes down, and the microphone beside
// the box does the same with a click.
//
// Opened to listen (`[shortcuts] listen`, Listen now in the windows, useQuickListen.ts) it's set
// to that instead: the box asks what the meeting is, nothing is listed or looked for, and ⏎ has
// Codealong hear it from then on.

import { reuse } from '../reuse';
import { aimedAtNothing, aimedByScroll, type Aim } from '../aim';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { errorText } from '../report';
import { hideQuick, onBoard, onDevices, onQuickChat, showQuick } from '../api';
import { macSays } from '../listening';
import { boardAhead, useAhead } from '../ahead';
import { useFileDrop } from '../attachInput';
import { shortOf } from '../devices';
import { calmerMachine, type Calmer } from '../machineLoad';
import { useDeviceLanes, useObserve } from '../useDevices';
import { usePerf } from '../perf';
import { tildePath } from '../format';
import { AttachButton } from './AttachButton';
import { useRowAim } from './useRowAim';
import { useRowDrag } from './useRowDrag';
import {
  ALL_PROJECTS,
  CHATS,
  attachmentsNote,
  attentionRows,
  draftCodec,
  findPrs,
  foldedWords,
  holdsPrompt as holdsAPrompt,
  findSessions,
  findTodos,
  FOUND_SESSIONS,
  MAX_ROWS,
  nextDraft,
  primaryRunningWords,
  projectCounts,
  projectShownIn,
  queryWords,
  readsAsPrompt,
  readyTodos,
  recallList,
  recentRows,
  sendTargets,
  shortcutLabel,
  startTitle,
  todosStayNote,
  type Machines,
  type QuickDraft,
  type RowGroup,
  type TodoRow,
  withPrompt as historyWith,
} from '../quick';
import { startTitleWords } from '../start';
import { opensNothing } from '../newSession';
import { rankedBy, toSessionSuggestion, worthRouting } from '../route';
import { startTodosOf } from '../startTodos';
import { mergeAttachments, splitAttachments, withAttachments } from '../todos';
import type { Attachment, Board, DevicesView, Lane, StartOptions } from '../types';
import { DevSetupDialog } from './DevSetupDialog';
import { cx } from './primitives';
import { ProjectIcons, ProjectShown } from './ProjectSaid';
import { useTheme } from './ThemeSwitch';
import { useGlass } from '../glass';
import { Tip } from './Tip';
import { useNow } from './useNow';
import { useShowStarted } from './useShowStarted';
import { asText, flag, readStored, strings, useStored, writeStored } from '../stored';
import { useLatest } from '../latest';
import { useViewKeys } from '../mainKeys';
import { useStartBox, useStartSettings } from '../useStartBox';
import { findFor } from '../threadFind';
import { useTextSearch } from '../useTextSearch';
import { useQuickArchived } from '../useArchivedSessions';
import { useQuickSize, useSettled } from './useQuickSize';
import { useTallest } from './useTallest';
import { useKeysShown } from '../keysShown';
import { onQuickBoxKey, useQuickKeys, type PickerKind } from '../quickKeys';
import { ListenAsked, ListenRow, listNotes, QuickFold, QuickNotes, TodoStrip } from './QuickBits';
import { StartButton, startSaid } from './QuickStart';
import { QuickSections, type RowsShown } from './QuickRows';
import { type MoreRow, type Row, COMPOSE, deskPin, deskTitle, headingCount, leadingKey, rowSections, suggestedApart } from '../quickRows';
import { FOUND_UNDER, ofType, takesPrompt, type QuickType } from '../quickTypes';
import { incognitoFor } from './IncognitoBits';
import { ListScope, ProjectMenu, QuickBar, TypesMenu } from './QuickBar';
import { QuickInput, QuickMic } from './QuickInput';
import { useQuickActions } from './useQuickActions';
import { useQuickBots } from './useQuickBots';
import { activateBotRow, useQuickMentions } from './useQuickMentions';
import { useQuickDictation } from './useQuickDictation';
import { useQuickImprove } from './useQuickImprove';
import { useQuickListen } from './useQuickListen';
import { useQuickMenus } from './useQuickMenus';
import { useQuickOpen } from './useQuickOpen';
import { useQuickRouting } from './useQuickRouting';
import { useQuickTypes } from './useQuickTypes';

const PROJECT_KEY = 'codealong.quick.project';
const HISTORY_KEY = 'codealong.quick.history';
/** What you'd typed and not acted on, so a relaunch (a new build) doesn't lose it. */
const DRAFT_KEY = 'codealong.quick.draft';
/** Whether a search lists archived sessions too, after the others that match as closely. */
const ARCHIVED_KEY = 'codealong.quick.archived';
/** The most sessions a search lists once you ask for all of them. */
const FOUND_ALL = 40;

export function Quick() {
  const [engineBoard, setBoard] = useState<Board | null>(null);
  // Changes made in any window that the engine hasn't shown yet (ahead.ts), on top of the board.
  const ahead = useAhead();
  const board = useMemo(() => (engineBoard ? boardAhead(engineBoard, ahead) : null), [engineBoard, ahead]);
  const [options, setOptions] = useState<StartOptions | null>(null);
  // Up (or about to be): the page follows the board only then.
  const [shown, setShown] = useState(false);
  // Folded to the chip that holds your prompt while another window has the keyboard
  // (`__quickFold`); the open that unfolds it brings the board, so it isn't followed meanwhile.
  const [folded, setFolded] = useState(false);
  const foldedNow = useLatest(folded);
  const foldChip = useRef<HTMLDivElement>(null);
  // An open that unfolds the panel leaves the caret where it was (useQuickSize.ts).
  const caretKept = useRef(false);
  // Counts opens; each one is answered with the page's height once it's laid out.
  const [opens, setOpens] = useState(0);
  // How tall the window can be on its screen; the card keeps within it (useQuickSize.ts).
  const [room, setRoom] = useState<number | null>(null);
  const [opener, setOpener] = useState<string | null>(null);
  // What a new session starts on, as the box is set (useStartBox.ts).
  const settings = useStartSettings(() => readStored(PROJECT_KEY, asText, ALL_PROJECTS));
  const { project, setProject, laneId, setLaneId, setAdding, addTurn, device, setDevice, asChat, setAsChat, heldRepo, picks: startPicks } = settings;
  const { setEffort, newWorktree, setNewWorktree, setAgent, setPlace, incognito, setIncognito } = startPicks;
  const [text, setText] = useState('');
  const [attached, setAttached] = useState<Attachment[]>([]);
  const [devices, setDevices] = useState<DevicesView | null>(null);
  // The todos a new session is for: one, or several started together on one prompt.
  const [todoIds, setTodoIds] = useState<string[]>([]);
  // While ↑ shows a draft written over Improve's pictures: the pictures the panel had before it,
  // which walking on brings back, and where it was starting, when it wasn't open for Improve.
  const recalledOver = useRef<{ improve: { shots: Attachment[] } | null; place: { project: string; laneId: string | null; device: string | null; asChat: boolean } | null } | null>(null);
  const openedToHear = useRef(false);
  const [error, setError] = useState<string | null>(null);
  // Whether a start in the background or in Codealong shows its session as it starts.
  const [showOn, flipShow] = useShowStarted(board?.showStarted, setError);
  // What a menu's action did (copied, closed), for a moment.
  const [info, setInfo] = useState<string | null>(null);
  useEffect(() => {
    if (!info) return;
    const id = window.setTimeout(() => setInfo(null), 4000);
    return () => window.clearTimeout(id);
  }, [info]);
  const [activeKey, setActiveKey] = useState<string | null>(null);
  const [picker, setPicker] = useState<PickerKind | null>(null);
  const now = useNow(30_000);
  const input = useRef<HTMLTextAreaElement>(null);
  const root = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const textNow = useLatest(text);
  const attachedNow = useLatest(attached);
  const fullPrompt = withAttachments(text, attached);
  const fullPromptNow = useLatest(fullPrompt);
  const holdsPrompt = holdsAPrompt(text, attached.length);
  const holdsPromptNow = useLatest(holdsPrompt);
  const loadPrompt = (raw: string): string => {
    const next = splitAttachments(raw);
    setText(next.text);
    setAttached(next.attachments);
    return next.text;
  };
  const clearPrompt = () => {
    setText('');
    setAttached([]);
    setSendTo(null);
  };
  const cachedOptions = useRef<{ at: number; options: StartOptions } | null>(null);
  const [draft, setDraft] = useState<QuickDraft | null>(() => readStored(DRAFT_KEY, draftCodec, null));
  const [history, setHistory] = useStored<string[]>(HISTORY_KEY, strings, []);
  const [withArchived, setWithArchived] = useStored(ARCHIVED_KEY, flag, false);
  // What the list keeps to (quickTypes.ts), for this open.
  const [type, setType] = useState<QuickType | null>(null);
  const [sendTo, setSendTo] = useState<string | null>(null);
  const inSendTo = sendTo !== null;
  const inSendToNow = useLatest(inSendTo);
  const opensNow = useLatest(opens);
  const [recall, setRecall] = useState<number | null>(null);
  const keepPrompt = (prompt: string) => setHistory((h) => historyWith(h, prompt));
  const todoIdsNow = useLatest(todoIds);
  const opening = useRef<'script' | 'page' | null>(null);
  const reported = useRef(0);
  const arrived = useRef<number | null>(null);
  const aim = useRef<Aim | null>(null);
  const scrolledByYou = useRef(false);
  const shownNow = useLatest(shown);
  const [caret, setCaret] = useState(0);

  // Not out of a menu that opened since: a press on another menu's button closes the one open,
  // which asks for this, and its click can open the other before the frame comes.
  const refocus = () => window.requestAnimationFrame(() => document.activeElement?.closest('.ca-picker, .ca-quick-startmenu') || input.current?.focus());

  useEffect(
    () =>
      shown && !folded
        ? onBoard((b) => {
            arrived.current = performance.now();
            setBoard((prev) => (prev ? reuse(prev, b) : b));
          })
        : undefined,
    [shown, folded],
  );
  useEffect(() => (shown ? onDevices(setDevices) : undefined), [shown]);
  usePerf(engineBoard, arrived);
  const devicesOn = engineBoard?.devices?.enabled ? devices : null;
  const deviceLanes = useDeviceLanes(devicesOn, ahead);
  useObserve(engineBoard, devicesOn, shown && !!engineBoard);

  const theme = board?.theme ?? 'system';
  useTheme(theme);
  useGlass(!!board?.glass);
  useKeysShown(board?.showKeys);

  /* ---- What it starts ---- */

  // Listen-now state is read before skills & routing, which need `listen`; the worktree it
  // starts in is worked out after them, so `listenRowAt` and `listenToIt` are handed `lane`.
  const listenState = useQuickListen(shown, opens, text);
  const { listen, setListen, listenWas, listenHow, setMeetings, setNotMeeting, setAskedMeeting, hearing, calendarMeeting, itsMeeting, listenAsk, setListenAsk, listenProblem } = listenState;

  const startRef = useRef<(over?: { lane: Lane; newWorktree: boolean; agent?: string; only?: string[]; prompt?: string }, flip?: boolean) => void>(() => {});
  const improveState = useQuickImprove({
    board,
    devices,
    setLaneId,
    setDevice,
    setProject,
    setError,
    setInfo,
    refocus,
    startNow: startRef,
  });
  const { improve, setImprove, improveNow, setDevAsk, improveFollowed, improveProject, shots, withShots, improveNote, askingDev, askingDevNow, devSource, setUpDev, closeDevAsk, addCodealongProject } = improveState;

  const box = useStartBox({
    settings,
    board,
    devices,
    options,
    shown,
    now,
    improving: !!improve,
    listen,
    words: { text, textNow, setText, caret, setCaret, input, todos: todoIds.length },
    setActiveKey,
    setError,
  });
  const { projects, projectIcons, current, chatting, macs, deviceNow, deviceInfo, startOptionsNow, addingNow, allLanes, lane, repoNow, inNewWorktree, startLane, choiceForAgent, terminalName, onModel } = box;
  const { typing, repos, listedSkills, skillNow, slash, skillsListed, skillLeftOut, pickSkill, models, account, harness, places, placeNow, harnessMakesWorktree, isolatesIn, modelNow, effortNow } = box;
  const counts = useMemo(() => (board ? projectCounts(board, [...projects.map((p) => p.name), CHATS, ALL_PROJECTS]) : {}), [board, projects]);
  const listenRow = listenState.listenRowAt(lane);
  const startsOnName = deviceInfo?.name ?? (devices?.me.name || 'This machine');
  const startsOnLoad = deviceNow ? deviceInfo?.load : board?.load;
  const calmer = devicesOn && !inSendTo && !listen && !improve && !skillNow && !text.trimStart().startsWith('/') ? calmerMachine({ on: deviceNow, lane }, { name: devices?.me.name || 'This machine', load: board?.load, lanes: board?.lanes ?? [] }, macs, devices?.lanes ?? []) : null;

  /** A project picked, kept for the next open unless `keep` is false (the chat shortcut's). */
  const pickProject = (name: string, keep = true) => {
    box.toProject(name);
    setActiveKey(null);
    setPicker(null);
    if (keep) writeStored(PROJECT_KEY, asText, name);
    refocus();
  };
  const chatKey = useLatest(() => {
    if (chatting) {
      void hideQuick();
      return;
    }
    pickProject(CHATS, false);
    setAsChat(true);
  });
  useEffect(() => onQuickChat(() => chatKey.current()), [chatKey]);

  /* ---- What for ---- */

  const forStart = useMemo(() => startTodosOf(board, todoIds), [board, todoIds]);
  const { forTodos, todo, held } = forStart;

  const addAttachments = (kept: Attachment[]) => {
    setAttached((prev) => mergeAttachments(prev, kept));
    refocus();
  };
  useFileDrop(root, addAttachments, setError);

  /* ---- Dictation ---- */

  const listenToItRef = useRef<() => void>(() => {});
  const { talk, talking, hearingHere, boxText } = useQuickDictation({
    input,
    text,
    textNow,
    attachedNow,
    shown,
    shownNow,
    folded,
    inSendTo,
    inSendToNow,
    opens,
    opensNow,
    openedToHear,
    listen,
    start: () => startRef.current(),
    listenToIt: () => listenToItRef.current(),
    setError,
    setInfo,
  });
  const talkKeys = shortcutLabel(board?.talkShortcut);

  /* ---- The list & Jev routing ---- */

  const mentionLanes = useMemo(() => [...(board?.lanes ?? []), ...deviceLanes], [board?.lanes, deviceLanes]);
  const { mentionActive, resolvedMention, mentionRows, mentionEmptyNote, pickMention } = useQuickMentions({ board, devicesOn, knownLanes: mentionLanes, current, text, textNow, caret, setCaret, setText, input, disabled: !!todo || slash || listen || inSendTo, improveShots: shots.length, attachedCount: attached.length, setActiveKey, setError });
  const prompted = text.trim().length > 0 || attached.length > 0;
  const query = todo || slash || mentionActive || listen ? '' : text.trim();
  const listing = !query && attached.length === 0 && !todo && !slash && !mentionActive && !listen;
  const readyList = useMemo(() => (board && listing ? readyTodos(board, current) : null), [board, current, listing]);
  const attention = useMemo(() => (board && listing ? attentionRows(board, current, MAX_ROWS - (readyList?.rows.length ?? 0)) : null), [board, current, listing, readyList]);
  const recent = useMemo(() => (board && attention ? recentRows(board, current, new Set(attention.rows.map((r) => r.key)), now) : null), [board, current, attention, now]);
  const { found: textFound, said } = useTextSearch(inSendTo ? sendTo : query, { ready: !!board, devices: deviceLanes.length > 0 && !inSendTo });
  const searching = !!query && !inSendTo;
  const archivedMode = withArchived ? 'with' : 'without';
  const onQuickArchivedError = useCallback((e: unknown) => setError(errorText(e)), []);
  const quickArchived = useQuickArchived(board, current, inSendTo ? sendTo : query, said, withArchived, shown && (searching || inSendTo), devicesOn, deviceLanes, onQuickArchivedError, {
    inSendTo,
    wantSendableCount: shown && !inSendTo && withArchived && worthRouting(query),
    rankDevice: deviceNow ?? 'local',
  });
  const machines = useMemo((): Machines => ({ lanes: quickArchived.deviceLanes, on: deviceNow }), [quickArchived.deviceLanes, deviceNow]);
  const searchBoard = quickArchived.board;
  // Of a type picked, as many as there's room for, however many of another rank ahead of them.
  const foundSessions = useMemo(
    () => (searchBoard && searching ? ofType(findSessions(searchBoard, current, query, now, type ? Infinity : FOUND_ALL, said, archivedMode, machines), type).slice(0, FOUND_ALL) : []),
    [searchBoard, current, query, searching, said, archivedMode, now, machines, type],
  );
  const archivedFound = useMemo(() => {
    if (!searchBoard || !query) return 0;
    const local = inSendTo ? sendTargets(searchBoard, current, sendTo, [], now, said, 'only', 0).count : findSessions(searchBoard, current, query, now, FOUND_ALL, said, 'only', machines).length;
    return Math.max(local, quickArchived.extraCount);
  }, [searchBoard, current, query, inSendTo, sendTo, said, now, machines, quickArchived.extraCount]);
  const [allFor, setAllFor] = useState<string | null>(null);
  const showAll = allFor === query || !!type;
  const foundTodos = useMemo(() => (board && searching ? findTodos(board, current, query, type ? FOUND_ALL : undefined) : []), [board, current, query, searching, type]);
  const foundPrs = useMemo(() => (board && searching ? findPrs(board, current, query, type ? FOUND_ALL : undefined) : []), [board, current, query, searching, type]);
  const { typed, foundOthers, howMany } = useQuickTypes({ type, board, devices: devicesOn, lanes: mentionLanes, project: current, now, shown, listing, query: searching ? query : '', most: FOUND_ALL, menuOpen: picker === 'type' });
  const sendableSessions = useMemo(() => {
    if (!board || inSendTo || !worthRouting(query)) return 0;
    const live = sendTargets(board, current, '', [], now, undefined, 'without', 0).count;
    return live + (withArchived ? Math.max(sendTargets(board, current, '', [], now, undefined, 'only', 0).count, quickArchived.sendableExtra) : 0);
  }, [board, current, query, inSendTo, withArchived, now, quickArchived.sendableExtra]);

  // A local app starts in the selected worktree. An alternate start suggestion can't hand off there.
  // Nor is Jev asked who else could take an incognito prompt, as nobody can, or while the list keeps
  // to what a prompt can't be sent to.
  const routePrompt = query && !startPicks.appName && !incognito && takesPrompt(type) ? withShots(withAttachments(query, attached)) : '';
  const {
    routes,
    routeFor,
    route,
    routeProblem,
    routing,
    lastRoute,
    startsTree,
    suggested,
    lastSuggested,
    alreadyOn,
    noteDone,
    noteRow,
    describe,
  } = useQuickRouting({
    board,
    machines: { lanes: deviceLanes, devices: devicesOn },
    current,
    text,
    routePrompt,
    todo: !!todo,
    talking,
    chatting,
    deviceNow,
    now,
    isolatesIn,
    startLane,
    inNewWorktree,
    account,
    modelNow,
    effortNow,
    placeNow,
    harnessMakesWorktree,
    models,
    places,
    onModel,
    terminalName,
    choiceForAgent,
  });

  // The panel holds its size while you type, and who could take it only grows; both let go as it settles.
  const settled = useSettled(inSendTo ? `\n${sendTo}` : boxText, routing);
  const suggestedGroup = useTallest<HTMLDivElement>(settled);

  useQuickOpen({
    projectKey: PROJECT_KEY,
    cachedOptions,
    shownNow,
    setOptions,
    setBoard,
    setDevices,
    setShown,
    setFolded,
    foldedNow,
    foldChip,
    caretKept,
    openedToHear,
    heldRepo,
    setOpens,
    setRoom,
    setOpener,
    setPicker,
    setError,
    routes,
    addTurn,
    setAdding,
    setImprove,
    setDevAsk,
    recalledOver,
    improveFollowed,
    setListen,
    setNotMeeting,
    setAskedMeeting,
    setMeetings,
    setAsChat,
    setProject,
    setLaneId,
    setTodoIds,
    listenWas,
    fullPromptNow,
    todoIdsNow,
    improveNow,
    setDraft,
    loadPrompt,
    setSendTo,
    setRecall,
    setType,
    setAgent,
    setEffort,
    setPlace,
    setDevice,
    setNewWorktree,
    setIncognito,
    setActiveKey,
    aim,
    opening,
    reported,
    holdsPromptNow,
  });

  useQuickSize({ list, scroller, input, boxText: inSendTo ? (sendTo ?? '') : boxText, asking: askingDevNow, menu: picker, opens, up: shown && !folded, room, listen, settled, opening, reported, caretKept });

  // Whether ⏎ starts what's typed: a prompt, or words that can only be one (a skill's, Improve's, an app's).
  const asPrompt = !mentionActive && !slash && (!!todo || !!skillNow || (!!query && (!!improve || !!startPicks.appName)) || readsAsPrompt(query, attached.length));
  const ranked = rankedBy(foundSessions, route ?? lastRoute, !asPrompt);
  const moreRow: MoreRow[] = !showAll && ranked.length > FOUND_SESSIONS ? [{ kind: 'more', key: 'more:found', group: 'found', count: ranked.length - FOUND_SESSIONS }] : [];
  const { foundStandInBots, sendable, sendBots, sendList, hasPromptInput, promptRows } = useQuickBots({
    board,
    searchBoard,
    devicesOn,
    deviceLanes: quickArchived.deviceLanes,
    current,
    incognito,
    everyBot: type === 'bots',
    prompt: { query, asPrompt, attachedCount: attached.length, todo: !!todo, slash, listen, searching, improve: !!improve, improveProject, improveShots: shots.length },
    send: { inSendTo, sendTo, jevPicks: (route ?? lastRoute)?.sessions, said, archivedMode, withArchived, extraCount: quickArchived.extraCount, now, sendableSessions },
    list: { suggested, ranked, showAll, moreRow, foundTodos, foundPrs, foundOthers },
  });
  // What's typed is looked for: a prompt too, in a list of what one can't go to.
  const finds = searching && (!asPrompt || !takesPrompt(type));
  const listed: Row[] = inSendTo ? [...sendBots, ...(sendList?.rows ?? [])] : slash ? skillsListed : mentionActive ? mentionRows : hasPromptInput ? ofType(promptRows, type) : typed ? typed.rows : [...(attention?.rows ?? []), ...(readyList?.rows ?? []), ...(recent?.rows ?? [])];
  const waiting = suggestedApart(ofType(lastSuggested, type), asPrompt, new Set(ranked.map((x) => x.session.key)));
  const stale = { suggested: waiting.sends, likely: waiting.likely, otherwise: waiting.otherwise };
  const sections = rowSections(listed, { routed: !!routeFor && asPrompt, searching: finds, inSendTo, stale: (['likely', 'suggested', 'otherwise'] as const).filter((g) => stale[g].length > 0), foundUnder: type ? FOUND_UNDER[type] : undefined });
  const rows: Row[] = sections.flatMap((s) => s.rows);
  const toggleArchived = () => {
    if (!withArchived) setAllFor(query);
    setWithArchived(!withArchived);
  };
  const keys = [...(inSendTo || listen ? [] : [COMPOSE]), ...rows.map((r) => r.key)];
  const numbered: Row[] = rows.filter((r) => r.kind !== 'sendto');
  const rowsNow = useLatest(rows);
  const drag = useRowDrag({
    desktop: (key) => deskPin(rowsNow.current.find((r) => r.key === key)),
    label: (key) => deskTitle(rowsNow.current.find((r) => r.key === key)),
  });
  const recallable = useMemo(() => recallList(draft?.text ?? null, history), [draft, history]);
  useEffect(() => {
    writeStored(DRAFT_KEY, draftCodec, listen ? draft : nextDraft(fullPrompt, todoIds, draft, improve?.shots));
  }, [fullPrompt, todoIds, draft, improve, listen]);
  const active = activeKey && keys.includes(activeKey) ? activeKey : inSendTo ? keys[0] : leadingKey(rows, { prompt: asPrompt, searching });

  // A scroll of yours stands until the list starts afresh or the keys pick a row (`move`): a row the
  // pointer picked leaving the list as it changed took the list back up to the row that leads.
  useEffect(() => {
    scrolledByYou.current = false;
  }, [text, sendTo, current, type, opens]);
  useEffect(() => {
    if (scrolledByYou.current) return;
    const rowEls = list.current?.querySelectorAll<HTMLElement>('[data-row]') ?? [];
    Array.from(rowEls)
      .find((el) => el.dataset.row === active)
      ?.scrollIntoView({ block: 'nearest' });
  }, [active, activeKey, text, sendTo, current, type, opens]);

  const move = (delta: number) => {
    scrolledByYou.current = false;
    const i = keys.indexOf(active);
    setActiveKey(keys[Math.max(0, Math.min(keys.length - 1, i + delta))]);
  };

  /* ---- Actions ---- */

  useViewKeys(() => {
    if (!holdsPromptNow.current) void hideQuick();
  });

  const { reopen, openSession, openHere, revealSession, revealBot, showBot, suggest, showSession, answerIn, inWaiting, answerSession, showKept, prepareTodo, revealTodo, openLink, openPr, revealPr, showPr, barActions, start, send, sendBot, saveTodo } = useQuickActions({
    board,
    project: current,
    input,
    shownNow,
    text,
    textNow,
    attached,
    attachedNow,
    fullPrompt,
    fullPromptNow,
    loadPrompt,
    clearPrompt,
    keepPrompt,
    setText,
    setAttached,
    setTodoIds,
    setLaneId,
    setNewWorktree,
    setImprove,
    setActiveKey,
    setError,
    setInfo,
    setOptions,
    cachedOptions,
    hearingHere,
    addingNow,
    startLane,
    account,
    harness,
    placeNow,
    places,
    modelNow,
    effortNow,
    harnessMakesWorktree,
    autoFor: box.autoFor,
    choice: box.choice,
    newWorktree,
    models,
    onModel,
    showOn,
    skillNow,
    forTodos,
    todoIds,
    improve,
    withShots,
    deviceInfo,
    opener,
    choiceForAgent,
    noteDone,
  }, opensNow, startPicks);
  startRef.current = start;

  const files = attached.length + shots.length;
  const startWords = startSaid(
    box.planFor(prompted),
    {
      codexProjects: startOptionsNow?.codexProjects,
      app: barActions.appStart,
      title: startTitle(forTodos.length, lane ? startTitleWords(lane, inNewWorktree) : null),
      incognito,
      named: resolvedMention?.bot.name ?? null,
      prompt: asPrompt,
      notes: [
        alreadyOn,
        primaryRunningWords(held, forTodos.length),
        skillNow && (skillNow.lane ? `Runs /${skillNow.skill.name} from ${skillNow.lane.repo}.` : `Runs /${skillNow.skill.name}.`),
        skillLeftOut,
        !!deviceNow && forTodos.length > 0 && todosStayNote(forTodos.length),
      ],
      also: files > 0 && attachmentsNote(files),
    },
  );

  const listenToIt = () =>
    listenState.listenToIt({
      lane,
      hearingHere,
      addingNow,
      attached,
      project,
      laneId,
      device,
      opener,
      fullPromptNow,
      todoIdsNow,
      improveNow,
      clearPrompt,
      setError,
      setInfo,
      setActiveKey,
      setDraft,
      setAsChat,
      setImprove,
      setTodoIds,
      setSendTo,
      setRecall,
      setProject,
      setLaneId,
      setDevice,
      setText,
      setAttached,
      reopen,
    });
  listenToItRef.current = listenToIt;

  const { askingHelpers, todoSession, rowMenu } = useQuickMenus({
    board,
    allLanes,
    deviceLanes,
    devices: devicesOn?.devices,
    projects,
    setError,
    setInfo,
    openHere,
    openSession,
    revealSession,
    revealBot,
    showSession,
    answerSession,
    answerIn,
    inWaiting,
    prepareTodo,
    revealTodo,
    openPr,
    openLink,
    revealPr,
    startsTree,
    start,
    send,
    sendBot,
    saveTodo,
    noteDone,
  });

  const openTodo = (r: TodoRow) => {
    const s = todoSession(r);
    if (s) showSession(s.lane, s.session);
    else prepareTodo(r);
  };

  const openSendTo = () => {
    setSendTo('');
    setActiveKey(null);
    setPicker(null);
    refocus();
  };
  const closeSendTo = () => {
    setSendTo(null);
    setActiveKey(null);
    setCaret(textNow.current.length);
    window.requestAnimationFrame(() => {
      const el = input.current;
      if (!el) return;
      el.focus();
      el.setSelectionRange(el.value.length, el.value.length);
    });
  };
  const activate = (key: string, alt: boolean) => {
    if (hearingHere) return;
    const row = rows.find((r) => r.key === key);
    if (row) noteRow(row, alt);
    if (!row) {
      if (!inSendTo) start(undefined, alt);
    } else if (row.kind === 'bot') {
      activateBotRow(row, alt, { pickMention, showBot, revealBot, sendBot });
    } else if (row.kind === 'suggest') suggest(row.s, alt);
    else if (row.kind === 'sendto') openSendTo();
    else if (row.kind === 'todo') (alt ? revealTodo : openTodo)(row);
    else if (row.kind === 'pr') (alt ? openPr : showPr)(row.pr);
    else if (row.kind === 'review') (alt ? revealPr(row.pr) : answerIn(row.pr.key));
    else if (row.kind === 'skill') pickSkill(row);
    else if (row.kind === 'schedule' || row.kind === 'dashboard' || row.kind === 'board') showKept(row);
    else if (row.kind === 'more') {
      setAllFor(query);
      setActiveKey(ranked[FOUND_SESSIONS]?.key ?? null);
    } else if (row.group === 'sendto') suggest(toSessionSuggestion(row.lane, row.session, row.p ?? 0), alt);
    else if (alt) openSession(row.lane, row.session);
    else showSession(row.lane, row.session, row.said && findFor(row.said.text, queryWords(query)));
  };

  const { clickRow, pointerAt } = useRowAim({ list, aim, opens, active, keys, setActiveKey, activate });

  /* ---- Keys ---- */

  const closePicker = () => {
    setPicker(null);
    refocus();
  };
  const togglePicker = (k: PickerKind) => {
    if (picker === k) refocus();
    setPicker((p) => (p === k ? null : k));
  };
  const [stepsPlace, setStepsPlace] = useState(false);
  const pickType = (t: QuickType | null) => {
    setType(t);
    setActiveKey(null);
    closePicker();
  };
  // Send to has a list of its own, a name being typed after / or @ lists what it can finish as, and a
  // start set up for a todo lists nothing.
  const types = inSendTo || listen || slash || mentionActive || todo ? null : { picked: !!type, all: () => pickType(null) };

  const recallAt = (at: number, el: HTMLTextAreaElement) => {
    const next = at < 0 ? '' : recallable[at];
    const shownText = loadPrompt(next);
    setRecall(at < 0 ? null : at);
    const fromDraft = at === 0 && draft && recallable[0] === draft.text ? draft : null;
    setTodoIds(fromDraft?.todos ?? []);
    if (fromDraft?.shots) {
      if (!recalledOver.current) {
        recalledOver.current = { improve, place: improve ? null : { project, laneId, device, asChat } };
        if (!improve) {
          const atLane = board?.improve?.laneId ?? null;
          setLaneId(atLane);
          setDevice(atLane ? shortOf(atLane) : null);
          if (board?.improve?.project) setProject(board.improve.project);
          setAsChat(false);
          improveFollowed.current = false;
        }
      }
      setImprove({ shots: fromDraft.shots });
    } else if (recalledOver.current) {
      const before = recalledOver.current;
      recalledOver.current = null;
      setImprove(before.improve);
      if (before.place) {
        setProject(before.place.project);
        setLaneId(before.place.laneId);
        setDevice(before.place.device);
        setAsChat(before.place.asChat);
      }
    }
    setActiveKey(null);
    window.requestAnimationFrame(() => el.setSelectionRange(shownText.length, shownText.length));
  };

  const toDevice = (d: string | null, laneTo: string | null = null) => {
    box.toMachine(d, laneTo);
    setPicker(null);
    refocus();
  };
  const takeCalmer = (c: Calmer) => {
    toDevice(c.on, c.lane.id);
    setActiveKey(COMPOSE);
  };

  const onInputKey = (e: React.KeyboardEvent<HTMLTextAreaElement>) =>
    onQuickBoxKey(e, { hearingHere, listen, inSendTo, rows, active, recallable, recall, attached, setError, listenToIt, activate, closeSendTo, move, pickSkill, pickMention, answerSession, answerIn, start: (flip) => start(undefined, flip), recallAt });
  useQuickKeys({ askingDev, folded, picker, types, inSendTo, hearingHere, listen, projects, numbered, active, query, sendable, calmer, repoNow, macs, places: barActions.destinations, stepsPlace, setPicker, togglePicker, setStepsPlace, refocus, openSendTo, closeSendTo, pickProject, activate, toggleArchived, takeCalmer, listenToIt, start });

  /* ---- Render ---- */

  const foundNothing = finds && rows.every((r) => r.kind === 'suggest' || r.kind === 'sendto' || (r.kind === 'bot' && r.group === 'handoff'));
  const sendLikely = !!sendList?.rows.some((r) => r.p != null);
  const rowsShown: RowsShown = { active, numbered, now, bots: board?.bots, route, lastRoute, sendLikely, describe, inWaiting, held: (key) => drag.rowProps(key, null, 0), click: clickRow, menu: rowMenu };
  const groupCount = (g: RowGroup, shownCount: number): number => headingCount(g, shownCount, { typed, type, ready: readyList, recent, attention: attention?.counts, found: foundSessions.length + foundStandInBots.length, sendTo: sendList });
  const notes = listNotes({
    project: current,
    attention: listing && !type ? attention?.counts : undefined,
    none: typed?.total === 0 ? type : null,
    skills: typing && rows.length === 0 ? { read: !!listedSkills, repos: repos.length, project: current === ALL_PROJECTS || chatting ? null : current } : null,
    mention: mentionEmptyNote,
  });
  const showChoice = !startPicks.appName && opensNothing(placeNow) ? { on: showOn, onFlip: flipShow } : null;
  const shortcut = shortcutLabel(listen ? board?.listenShortcut : improve ? board?.improveShortcut : asChat ? board?.chatShortcut : board?.quickShortcut);

  const page = (
    <div
      ref={root}
      className={cx('ca-quick-root', folded && 'is-folded')}
      onMouseDown={(e) => {
        if (e.target !== e.currentTarget) return;
        if (folded) void showQuick({ keep: true });
        else if (!holdsPrompt) void hideQuick();
      }}
    >
      {drag.ghost}
      {folded && <QuickFold chip={foldChip} words={foldedWords(text, attached.length)} shortcut={shortcut} />}
      <div className="ca-quick" role="dialog" aria-label="Codealong">
        <div className={cx('ca-quick-box', incognito && 'ca-incognitobox ca-dark')}>
          <QuickInput
            input={input}
            inSendTo={inSendTo}
            sendTo={sendTo}
            setSendTo={setSendTo}
            boxText={boxText}
            text={text}
            setText={setText}
            setCaret={setCaret}
            setRecall={setRecall}
            setActiveKey={setActiveKey}
            hearingHere={hearingHere}
            talking={talking}
            listen={listen}
            listenHow={listenHow}
            improve={improve}
            setImprove={setImprove}
            shortcut={shortcut}
            attached={attached}
            setAttached={setAttached}
            shots={shots}
            addAttachments={addAttachments}
            setError={setError}
            onInputKey={onInputKey}
            closeSendTo={closeSendTo}
          />
          {todo && <TodoStrip {...forStart} todo={todo} showSession={showSession} unlink={() => setTodoIds([])} />}
          {!inSendTo && (
            <QuickBar
              look="panel"
              lead={!listen && <AttachButton disabled={!!hearingHere} onAttached={addAttachments} onError={setError} />}
              {...box.bar}
              pickProject={pickProject}
              listen={listen}
              picker={picker}
              setPicker={setPicker}
              togglePicker={togglePicker}
              closePicker={closePicker}
              stepsPlace={stepsPlace}
              setStepsPlace={setStepsPlace}
              refocus={refocus}
              {...barActions}
              toDevice={toDevice}
              setError={setError}
                incognito={incognitoFor(startPicks, deviceInfo, listen)}
              aside={(asPrompt || !!resolvedMention) && active !== COMPOSE}
              endWords={[!!board?.experimental?.voice, incognito, !!showChoice, active === COMPOSE, board?.showKeys, opens].join()}
              end={
                <>
                  {board?.experimental?.voice && <QuickMic talking={talking} talk={talk} talkKeys={talkKeys} setError={setError} />}
                  {!listen && <StartButton active={active === COMPOSE} ready={startWords.ready} tip={startWords.tip} shows={showChoice} incognito={incognito} onStart={(e) => activate(COMPOSE, e.altKey)} open={picker === 'start'} onToggle={() => togglePicker('start')} onClose={closePicker} onLeave={() => setPicker((p) => (p === 'start' ? null : p))} />}
                </>
              }
            />
          )}
        </div>
        {startWords.note && !inSendTo && !listen && <p className="ca-quick-said">{startWords.note}</p>}
        <div
          ref={list}
          className="ca-quick-list"
          role="listbox"
          aria-label="What else to do"
          onMouseMove={pointerAt}
          onWheel={() => {
            aim.current = aimedByScroll(aim.current);
            scrolledByYou.current = true;
          }}
          onMouseLeave={() => {
            aim.current = aimedAtNothing(aim.current);
            // The pointer picked a row in passing: a prompt's ⏎ goes back to Start as it leaves.
            if (asPrompt && !inSendTo) setActiveKey(null);
          }}
        >
          <div
            ref={scroller}
            className="ca-quick-scroll"
            onPointerDown={(e) => {
              if (e.target === e.currentTarget) scrolledByYou.current = true;
            }}
          >
            <div className="ca-quick-content">
              {listen ? (
                <ListenAsked meeting={calendarMeeting} its={!!itsMeeting} setNotMeeting={setNotMeeting} now={now} ask={listenAsk} set={setListenAsk} />
              ) : !board || board.loading ? (
                <>
                  <p className="ca-quick-note">{error ? '' : 'Reading sessions…'}</p>
                  {!error && <Tip place="quick" />}
                </>
              ) : (
                <>
                  {(sections.length > 0 || notes.length > 0 || (type && !todo)) && <ListScope current={current} icons={projectIcons} open={picker === 'project'} onPick={() => togglePicker('project')} onAll={() => pickProject(ALL_PROJECTS)} types={types && { now: type, open: picker === 'type', onPick: () => togglePicker('type'), onAll: types.all }} />}
                  {notes.map((n) => (
                    <p key={n} className="ca-quick-note">
                      {n}
                    </p>
                  ))}
                  <QuickSections
                    sections={sections}
                    rows={rowsShown}
                    suggestedGroup={suggestedGroup}
                    count={groupCount}
                    stale={(g) => (g in stale ? stale[g as keyof typeof stale] : [])}
                    routing={routing}
                    asPrompt={asPrompt}
                    routeProblem={routeProblem}
                    foundNothing={foundNothing}
                    archived={!type || type === 'sessions' ? { on: withArchived, found: archivedFound, flip: toggleArchived } : null}
                    refocus={refocus}
                    sendList={sendList}
                    building={!!textFound?.building}
                    type={type}
                  />
                </>
              )}
            </div>
          </div>
          {picker === 'project' && <ProjectMenu projects={projects} counts={counts} chatShortcut={board?.chatShortcut} current={current} onPick={pickProject} onClose={closePicker} />}
          {picker === 'type' && <TypesMenu howMany={howMany} now={type} onPick={pickType} onClose={closePicker} />}
          {listen && <ListenRow problem={listenProblem} title={listenRow.title} why={listenProblem ?? [macSays(hearing?.status, listenAsk), listenRow.why, attached.length > 0 && 'Files attached aren’t passed on.'].filter(Boolean).join(' ')} onClick={listenToIt} />}
        </div>
        <QuickNotes error={error} info={info} improveNote={improveNote} addCodealongProject={addCodealongProject} calmer={calmer} startsOnLoad={startsOnLoad} startsOnName={startsOnName} takeCalmer={takeCalmer} />
        {askingDev && <DevSetupDialog account={account} source={devSource && tildePath(devSource)} onSetUp={setUpDev} onClose={closeDevAsk} />}
        {askingHelpers.dialog}
      </div>
    </div>
  );
  return (
    <ProjectShown.Provider value={projectShownIn(current)}>
      <ProjectIcons.Provider value={projectIcons}>{page}</ProjectIcons.Provider>
    </ProjectShown.Provider>
  );
}
