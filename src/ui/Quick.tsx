// The quick panel's page (quick.rs has its window): a box to write in, which is a new session's, and
// under it what else you can do. The box holds the prompt, and at its foot where the session starts,
// what runs it, and Start (QuickBar.tsx, QuickStart.tsx), so what the settings set is what they're
// in (asked 2026-12-30: a bar under the list read as the list's). With nothing typed the list has
// the sessions that need you, then the ones whose turn ended, then a few todos ready to start, then
// the other sessions started in the last day; a few words find sessions, todos and PRs; a prompt has
// who else it could go to: the project's default bot, the sessions Jev suggests, any other.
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
// to one (⌥⌘0 to all of them), ⌘D picks the Mac (with others linked), ⌘T the repo, ⌘B the
// worktree in it (a new one, one ready for new work, the main checkout, or one with work), ⌘L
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
import { aimAfter, aimAfterChange, aimedAt, aimedAtNothing, aimedByScroll, clickDoes, type Aim } from '../aim';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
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
  inProject,
  MAX_ROWS,
  nextDraft,
  primaryRunningWords,
  projectCounts,
  projectLabel,
  projectShownIn,
  queryWords,
  readsAsPrompt,
  readyTodos,
  recallList,
  pickInProject,
  recentRows,
  repoChoices,
  repoKey,
  sendTargets,
  shortcutLabel,
  startLaneIn,
  startTitle,
  todosStayNote,
  type Machines,
  type QuickDraft,
  type RowGroup,
  type TodoRow,
  withPrompt as historyWith,
} from '../quick';
import {
  agentChipWords,
  autoGroupIn,
  autoPick,
  isAuto,
  isGroup,
  onModelWords,
  ownModels,
  startChoice,
  startTitleWords,
} from '../start';
import { rankedBy, suggestedChoice, toSessionSuggestion, worthRouting } from '../route';
import { sessionHomes } from '../lanes';
import { blockedBy, mergeAttachments, splitAttachments, todoItem, withAttachments } from '../todos';
import type { Attachment, Board, DevicesView, Lane, StartOptions } from '../types';
import { DevSetupDialog } from './DevSetupDialog';
import { REPO } from './pickerOptions';
import { cx } from './primitives';
import { ProjectIcons, projectIconMap, ProjectShown } from './ProjectSaid';
import { useTheme } from './ThemeSwitch';
import { useGlass } from '../glass';
import { Tip } from './Tip';
import { useNow } from './useNow';
import { useShowStarted } from './useShowStarted';
import { asText, flag, readStored, strings, useStored, writeStored } from '../stored';
import { useLatest } from '../latest';
import { useViewKeys } from '../mainKeys';
import { useStartChoice, useStartPicks } from '../useStartChoice';
import { findFor } from '../threadFind';
import { useTextSearch } from '../useTextSearch';
import { useQuickArchived } from '../useArchivedSessions';
import { cardHeight, HEIGHT, LISTEN_HEIGHT, useQuickSize } from './useQuickSize';
import { useKeysShown } from '../keysShown';
import { onQuickBoxKey, useQuickKeys, type PickerKind } from '../quickKeys';
import { useRemoteOptions } from '../useRemoteOptions';
import { ListenAsked, ListenRow, noSkillWords, QuickFold, QuickNotes, TodoStrip } from './QuickBits';
import { StartButton, startSaid } from './QuickStart';
import { QuickSections, type RowsShown } from './QuickRows';
import { type MoreRow, type Row, COMPOSE, deskPin, deskTitle, leadingKey, rowSections, suggestedApart } from '../quickRows';
import { incognitoFor } from './IncognitoBits';
import { ProjectMenu, QuickBar } from './QuickBar';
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
import { useQuickSkills } from './useQuickSkills';

const PROJECT_KEY = 'codealong.quick.project';
const HISTORY_KEY = 'codealong.quick.history';
/** What you'd typed and not acted on, so a relaunch (a new build) doesn't lose it. */
const DRAFT_KEY = 'codealong.quick.draft';
/** Whether a search lists archived sessions too, after the others that match as closely. */
const ARCHIVED_KEY = 'codealong.quick.archived';
/** The input grows to this many lines, then scrolls. */
const INPUT_LINES = 8;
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
  const [standalone, setStandalone] = useState(false);
  const [project, setProject] = useState<string>(() => readStored(PROJECT_KEY, asText, ALL_PROJECTS));
  const [text, setText] = useState('');
  const [attached, setAttached] = useState<Attachment[]>([]);
  // The worktree picked or asked for, or a repo picked in the repo menu (`REPO` and its key):
  // where new work goes in it, which follows the place picked (quick.ts `startLaneIn`).
  const [laneId, setLaneId] = useState<string | null>(null);
  // A folder picked in the worktree menu that's being put on the board (newfolder.rs).
  const [adding, setAdding] = useState<{ name: string; from: string | null; laneId: string | null } | null>(null);
  const addTurn = useRef(0);
  const addingNow = adding && laneId === (adding.laneId ?? adding.from) ? adding : null;
  /** Forgets a folder being added: another project or Mac is picked, where it isn't. */
  const dropAdding = () => {
    addTurn.current += 1;
    setAdding(null);
  };
  // The account or Auto, model, effort and place picked for a new session, and whether it gets a
  // new worktree (useStartChoice.ts).
  const startPicks = useStartPicks();
  const { setEffort, newWorktree, setNewWorktree, setAgent, setPlace, incognito, setIncognito } = startPicks;
  // The Mac a new session starts on, by its short id; null is this one.
  const [device, setDevice] = useState<string | null>(null);
  const [devices, setDevices] = useState<DevicesView | null>(null);
  // The todos a new session is for: one, or several started together on one prompt.
  const [todoIds, setTodoIds] = useState<string[]>([]);
  // While ↑ shows a draft written over Improve's pictures: the pictures the panel had before it,
  // which walking on brings back, and where it was starting, when it wasn't open for Improve.
  const recalledOver = useRef<{ improve: { shots: Attachment[] } | null; place: { project: string; laneId: string | null; device: string | null; asChat: boolean } | null } | null>(null);
  // Opened by the chat shortcut: on Codealong's chats, which the repo picker calls General chat,
  // until another is picked, and the hint names that shortcut.
  const [asChat, setAsChat] = useState(false);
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
  const laneIdNow = useLatest(laneId);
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

  /* ---- Where ---- */

  const projects = useMemo(() => board?.projects ?? [], [board?.projects]);
  const projectIcons = useMemo(() => projectIconMap(projects), [projects]);
  const current = project === ALL_PROJECTS || project === CHATS || projects.some((p) => p.name === project) || !board || board.loading ? project : ALL_PROJECTS;
  const chatting = current === CHATS;
  const counts = useMemo(() => (board ? projectCounts(board, [...projects.map((p) => p.name), CHATS, ALL_PROJECTS]) : {}), [board, projects]);

  const macs = useMemo(() => (devices?.enabled ? devices.devices : []), [devices]);
  const deviceNow = device && (!devices || macs.some((d) => d.short === device)) ? device : null;
  const deviceInfo = macs.find((d) => d.short === deviceNow) ?? null;
  const { remote, askAgain } = useRemoteOptions(shown, deviceNow);
  const startOptionsNow = deviceNow ? (remote?.options ?? null) : options;

  const { lanes, chatLane, lanesOn } = useMemo(() => {
    const all = deviceNow ? (devices?.lanes ?? []).filter((l) => shortOf(l.id) === deviceNow) : (board?.lanes ?? []);
    const worktrees = all.filter((l) => !l.startsChats);
    const mine = current === CHATS ? [] : worktrees.filter((l) => inProject(l, current));
    const isAsked = (l: Lane) => l.id === laneId || `${REPO}${repoKey(l)}` === laneId;
    const asked = laneId && !mine.some(isAsked) ? worktrees.find(isAsked) : undefined;
    const extra = asked ? worktrees.filter((l) => repoKey(l) === repoKey(asked)) : [];
    return { lanes: [...mine, ...extra], chatLane: all.find((l) => l.startsChats) ?? null, lanesOn: all };
  }, [board?.lanes, devices?.lanes, deviceNow, current, laneId]);
  const pinnedWorktrees = board?.pinnedWorktrees;
  const repoList = useMemo(() => repoChoices(lanes, pinnedWorktrees ?? []), [lanes, pinnedWorktrees]);

  // Listen-now state is read before skills & routing, which need `listen`; the worktree it
  // starts in is worked out after them, so `listenRowAt` and `listenToIt` are handed `lane`.
  const listenState = useQuickListen(shown, opens, text);
  const { listen, setListen, listenWas, listenHow, setMeetings, setNotMeeting, setAskedMeeting, hearing, calendarMeeting, itsMeeting, listenAsk, setListenAsk, listenProblem } = listenState;

  /* ---- A skill, which picks its repo ---- */

  const { typing, repos, listedSkills, skillNow, slash, skillsListed, beforeSkill, optionsForStart, skillLeftOut, pickSkill } = useQuickSkills({
    text,
    textNow,
    caret,
    setCaret,
    setText,
    input,
    todoIdsLength: todoIds.length,
    deviceNow,
    listen,
    shown,
    lanes,
    laneId,
    setLaneId,
    newWorktree,
    setNewWorktree,
    options,
    startOptionsNow,
    setActiveKey,
    setError,
  });

  /* ---- Who ---- */

  const usage = useMemo(() => (deviceNow ? (deviceInfo?.usage ?? []) : (board?.usage ?? [])), [deviceNow, deviceInfo?.usage, board?.usage]);
  const allLanes = useMemo(() => (deviceNow ? (devices?.lanes ?? []).filter((l) => shortOf(l.id) === deviceNow) : (board?.lanes ?? [])), [deviceNow, devices?.lanes, board?.lanes]);
  const repoPicked = laneId?.startsWith(REPO) ? repoList.find((r) => `${REPO}${r.key}` === laneId) : undefined;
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

  const laneWith = (isolates: string[]) =>
    lanes.find((l) => l.id === laneId) ??
    (chatLane && (chatLane.id === laneId || ((asChat || (chatting && !improve)) && !laneId)) ? chatLane : null) ??
    (improve && !repoPicked ? null : startLaneIn((repoPicked ?? repoList[0])?.lanes ?? [], false, isolates));

  const {
    accounts,
    groups: routingGroups,
    models,
    efforts,
    pick,
    agents,
    first,
    agentNow,
    autoFor,
    accountInfo,
    account,
    harness,
    places,
    placeNow,
    makesWorktree: harnessMakesWorktree,
    codealongMakesWorktree,
    inNewWorktree: newWorktreePicked,
    isolatesIn,
    modelNow,
    startsOn,
    effortModel,
    effortNow,
    effortWord,
    modelShown,
    choice,
    pickAgent: pickAgentLine,
    pickPlace,
    stepEffort,
    pickEffort,
    effortShown,
  } = useStartChoice(startPicks, optionsForStart, usage, now, allLanes, laneWith([])?.project ?? null);
  const lane = laneWith(isolatesIn);
  const listenRow = listenState.listenRowAt(lane);
  const repoNow = lane && !lane.startsChats ? (repoList.find((r) => r.key === repoKey(lane)) ?? null) : null;
  const startsOnName = deviceInfo?.name ?? (devices?.me.name || 'This machine');
  const startsOnLoad = deviceNow ? deviceInfo?.load : board?.load;
  const calmer = devicesOn && !inSendTo && !listen && !improve && !skillNow && !text.trimStart().startsWith('/') ? calmerMachine({ on: deviceNow, lane }, { name: devices?.me.name || 'This machine', load: board?.load, lanes: board?.lanes ?? [] }, macs, devices?.lanes ?? []) : null;

  /** A project picked, kept for the next open unless `keep` is false (the chat shortcut's). */
  const pickProject = (name: string, keep = true) => {
    if (name !== current) dropAdding();
    if (name !== current && (name === CHATS || (chatting && lane?.startsChats))) {
      setLaneId(null);
      setAsChat(false);
    } else if (name !== current) {
      setLaneId(pickInProject(laneId, lane, lanesOn, name, pinnedWorktrees ?? [], REPO));
      beforeSkill.current = null;
    }
    setProject(name);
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

  const choiceForAgent = (suggestedAgent: string | undefined, overWorktree: boolean, only: string[] | null = null, at: Lane | null = null) => {
    const picks = { agent: startPicks.agent, effort: startPicks.effort, place: placeNow, newWorktree: overWorktree };
    const groupName = autoGroupIn(optionsForStart, at?.project ?? lane?.project);
    const projectGroup = groupName ? (routingGroups.find((g) => g.name === groupName) ?? null) : null;
    if (!suggestedAgent) {
      const there = at && isAuto(choice) ? autoGroupIn(optionsForStart, at.project) : null;
      if (there === null || there === autoGroupIn(optionsForStart, lane?.project)) return null;
      const pickThere = autoPick(accounts, usage, now, null, projectGroup, allLanes);
      return startChoice(accounts, models, efforts, usage, pickThere, agents, first, { ...picks, place: startPicks.place }, () => undefined, routingGroups, now, allLanes);
    }
    return suggestedChoice(suggestedAgent, accounts, models, efforts, usage, pick, agents, first, picks, () => undefined, routingGroups, now, allLanes, only, projectGroup);
  };
  const inNewWorktree = newWorktreePicked && !lane?.startsChats;
  const startLane = inNewWorktree && repoNow ? (startLaneIn(repoNow.lanes, true) ?? lane) : lane;

  /* ---- What for ---- */

  const forTodos = useMemo(() => (board ? todoIds.flatMap((id) => board.todos.find((t) => t.id === id) ?? []) : []), [board, todoIds]);
  const todo = forTodos[0] ?? null;
  const blocked = board ? forTodos.map((t) => ({ t, on: blockedBy(t, board.todos).filter((w) => !todoIds.includes(w.id)) })).filter((b) => b.on.length > 0) : [];
  const waitsOn = [...new Map(blocked.flatMap((b) => b.on).map((w) => [w.id, w])).values()];
  const marked = forTodos.filter((t) => t.waiting);
  const held = useMemo(() => {
    if (!board) return [];
    const laneById = new Map(board.lanes.map((l) => [l.id, l]));
    const homes = sessionHomes(board.lanes);
    return forTodos.flatMap((t) => {
      const at = todoItem(t, laneById, homes, new Map()).primary;
      return at ? [{ todo: t, at }] : [];
    });
  }, [board, forTodos]);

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

  // The input grows with what you write. At its tallest with more than it shows there's nothing
  // to measure: setting it to auto to measure laid a long prompt out again at every key.
  useLayoutEffect(() => {
    const el = input.current;
    if (!el) return;
    const line = parseFloat(getComputedStyle(el).lineHeight) || 22;
    const tallest = Math.ceil(line * INPUT_LINES);
    if (el.style.height === `${tallest}px` && el.scrollHeight > el.clientHeight) return;
    el.style.height = 'auto';
    el.style.height = `${Math.min(el.scrollHeight, tallest)}px`;
  }, [boxText, sendTo, opens]);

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
  const foundSessions = useMemo(() => (searchBoard && searching ? findSessions(searchBoard, current, query, now, FOUND_ALL, said, archivedMode, machines) : []), [searchBoard, current, query, searching, said, archivedMode, now, machines]);
  const archivedFound = useMemo(() => {
    if (!searchBoard || !query) return 0;
    const local = inSendTo ? sendTargets(searchBoard, current, sendTo, [], now, said, 'only', 0).count : findSessions(searchBoard, current, query, now, FOUND_ALL, said, 'only', machines).length;
    return Math.max(local, quickArchived.extraCount);
  }, [searchBoard, current, query, inSendTo, sendTo, said, now, machines, quickArchived.extraCount]);
  const [allFor, setAllFor] = useState<string | null>(null);
  const showAll = allFor === query;
  const foundTodos = useMemo(() => (board && searching ? findTodos(board, current, query) : []), [board, current, query, searching]);
  const foundPrs = useMemo(() => (board && searching ? findPrs(board, current, query) : []), [board, current, query, searching]);
  const sendableSessions = useMemo(() => {
    if (!board || inSendTo || !worthRouting(query)) return 0;
    const live = sendTargets(board, current, '', [], now, undefined, 'without', 0).count;
    return live + (withArchived ? Math.max(sendTargets(board, current, '', [], now, undefined, 'only', 0).count, quickArchived.sendableExtra) : 0);
  }, [board, current, query, inSendTo, withArchived, now, quickArchived.sendableExtra]);

  const terminalName = places.find((p) => p.place === 'terminal')?.label ?? 'The terminal';
  const onModel = onModelWords(startsOn, effortWord, ownModels(accountInfo, models));
  const behind = places.find((p) => p.place === 'background')?.behind ?? false;

  // A local app starts in the selected worktree. An alternate start suggestion can't hand off there.
  // Nor does an incognito prompt go anywhere else, so nothing is asked about it.
  const routePrompt = query && !startPicks.appName && !incognito ? withShots(withAttachments(query, attached)) : '';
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
    suggestedGroup,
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

  useQuickOpen({
    projectKey: PROJECT_KEY,
    cachedOptions,
    setOptions,
    setBoard,
    setDevices,
    setShown,
    setFolded,
    foldedNow,
    foldChip,
    caretKept,
    openedToHear,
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
    setAgent,
    setEffort,
    setPlace,
    setDevice,
    setNewWorktree,
    setStandalone,
    setIncognito,
    setActiveKey,
    aim,
    opening,
    reported,
    holdsPromptNow,
  });

  const tall = listen ? LISTEN_HEIGHT : HEIGHT;
  useQuickSize({ list, scroller, input, asking: askingDevNow, menu: picker, opens, room, tall, opening, reported, caretKept });

  // Whether ⏎ starts what's typed: a prompt, or words that can only be one (a skill's, Improve's, an app's).
  const asPrompt = !mentionActive && !slash && (!!todo || !!skillNow || (!!query && (!!improve || !!startPicks.appName)) || readsAsPrompt(query, attached.length));
  const ranked = rankedBy(foundSessions, route ?? lastRoute, !asPrompt);
  const moreRow: MoreRow[] = !showAll && ranked.length > FOUND_SESSIONS ? [{ kind: 'more', key: 'more:found', group: 'found', count: ranked.length - FOUND_SESSIONS }] : [];
  const { startUnder, startUnderBoundary, resetUnderBoundary, underBotOption, foundStandInBots, sendable, sendBots, sendList, hasPromptInput, promptRows } = useQuickBots({
    board,
    searchBoard,
    devicesOn,
    deviceLanes: quickArchived.deviceLanes,
    start: { incognito, standalone, setStandalone, deviceNow, lane, forTodosCount: forTodos.length, appSelected: !!startPicks.appName, current, account, opens },
    prompt: { query, asPrompt, attachedCount: attached.length, todo: !!todo, slash, listen, searching, improve: !!improve, improveProject, improveShots: shots.length },
    send: { inSendTo, sendTo, jevPicks: (route ?? lastRoute)?.sessions, said, archivedMode, withArchived, extraCount: quickArchived.extraCount, now, sendableSessions },
    list: { suggested, ranked, showAll, moreRow, foundTodos, foundPrs },
  });
  const listed: Row[] = inSendTo ? [...sendBots, ...(sendList?.rows ?? [])] : slash ? skillsListed : mentionActive ? mentionRows : hasPromptInput ? promptRows : [...(attention?.rows ?? []), ...(readyList?.rows ?? []), ...(recent?.rows ?? [])];
  const waiting = suggestedApart(lastSuggested, asPrompt, new Set(ranked.map((x) => x.session.key)));
  const stale = { suggested: waiting.sends, likely: waiting.likely, otherwise: waiting.otherwise };
  const sections = rowSections(listed, { routed: !!routeFor && asPrompt, searching: searching && !asPrompt, inSendTo, stale: (['likely', 'suggested', 'otherwise'] as const).filter((g) => stale[g].length > 0) });
  const rows: Row[] = sections.flatMap((s) => s.rows);
  const toggleArchived = () => {
    if (!withArchived) setAllFor(query);
    setWithArchived(!withArchived);
  };
  const keys = [...(inSendTo || listen ? [] : [COMPOSE]), ...rows.map((r) => r.key)];
  const numbered: Row[] = rows.filter((r) => r.kind !== 'sendto');
  const rowsAt = useRef('');
  useLayoutEffect(() => {
    const at = Array.from(list.current?.querySelectorAll<HTMLElement>('[data-row]') ?? [], (el) => `${el.dataset.row}@${el.offsetTop}`).join(' ');
    if (at === rowsAt.current) return;
    rowsAt.current = at;
    aim.current = aimAfterChange(aim.current);
  });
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
  }, [text, sendTo, current, opens]);
  useEffect(() => {
    if (scrolledByYou.current) return;
    const rowEls = list.current?.querySelectorAll<HTMLElement>('[data-row]') ?? [];
    Array.from(rowEls)
      .find((el) => el.dataset.row === active)
      ?.scrollIntoView({ block: 'nearest' });
  }, [active, activeKey, text, sendTo, current, opens]);

  const move = (delta: number) => {
    scrolledByYou.current = false;
    const i = keys.indexOf(active);
    setActiveKey(keys[Math.max(0, Math.min(keys.length - 1, i + delta))]);
  };

  /* ---- Actions ---- */

  useViewKeys(() => {
    if (!holdsPromptNow.current) void hideQuick();
  });

  const { reopen, openSession, openHere, revealSession, revealBot, showBot, suggest, showSession, answerIn, inWaiting, answerSession, prepareTodo, revealTodo, openLink, openPr, revealPr, showPr, barActions, start, send, sendBot, saveTodo } = useQuickActions({
    board,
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
    accountInfo,
    harness,
    placeNow,
    places,
    modelNow,
    effortNow,
    harnessMakesWorktree,
    newWorktree,
    models,
    onModel,
    terminalName,
    behind,
    showOn,
    skillNow,
    forTodos,
    todoIds,
    startUnder: startUnder?.bot ?? null,
    allowUnderBoundary: !!startUnderBoundary?.allowed,
    resetUnderBoundary,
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
    {
      lane,
      account,
      unavailable: accountInfo?.unavailable,
      place: placeNow,
      mac: deviceNow ? { name: deviceInfo?.name ?? null, error: remote?.error ?? null } : null,
      reading: !board || board.loading,
      newWorktree: inNewWorktree,
      onModel,
      prompted,
      terminal: terminalName,
      behind,
    },
    {
      codexProjects: startOptionsNow?.codexProjects,
      app: barActions.appStart,
      title: startTitle(forTodos.length, lane ? startTitleWords(lane, inNewWorktree) : null),
      under: underBotOption,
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
    else if (row.kind === 'more') {
      setAllFor(query);
      setActiveKey(ranked[FOUND_SESSIONS]?.key ?? null);
    } else if (row.group === 'sendto') suggest(toSessionSuggestion(row.lane, row.session, row.p ?? 0), alt);
    else if (alt) openSession(row.lane, row.session);
    else showSession(row.lane, row.session, row.said && findFor(row.said.text, queryWords(query)));
  };

  const clickRow = (key: string, e: React.MouseEvent) => {
    if (clickDoes(aim.current, key)) return activate(key, e.altKey);
    aim.current = aimedAt(key, e.screenX, e.screenY);
    setActiveKey(key);
  };
  const pointerAt = (e: React.MouseEvent) => {
    const key = (e.target as Element).closest('[data-row]')?.getAttribute('data-row') ?? null;
    const next = aimAfter(aim.current, key, e.screenX, e.screenY);
    aim.current = next.aim;
    if (next.moved && key && key !== active && keys.includes(key)) setActiveKey(key);
  };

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
    if (d !== deviceNow) {
      dropAdding();
      setDevice(d);
      setLaneId(laneTo);
      setAgent(null);
      setPlace(null);
      if (d) askAgain(d);
    }
    setPicker(null);
    refocus();
  };
  const takeCalmer = (c: Calmer) => {
    toDevice(c.on, c.lane.id);
    setActiveKey(COMPOSE);
  };

  const onInputKey = (e: React.KeyboardEvent<HTMLTextAreaElement>) =>
    onQuickBoxKey(e, { hearingHere, listen, inSendTo, rows, active, recallable, recall, attached, setError, listenToIt, activate, closeSendTo, move, pickSkill, pickMention, answerSession, answerIn, start: (flip) => start(undefined, flip), recallAt });
  useQuickKeys({ askingDev, folded, picker, inSendTo, hearingHere, listen, projects, numbered, active, query, sendable, calmer, repoNow, macs, places: barActions.destinations, stepsPlace, setPicker, togglePicker, setStepsPlace, refocus, openSendTo, closeSendTo, pickProject, activate, toggleArchived, takeCalmer, listenToIt, start });

  /* ---- Render ---- */

  const foundNothing = searching && !asPrompt && rows.every((r) => r.kind === 'suggest' || r.kind === 'sendto' || (r.kind === 'bot' && r.group === 'handoff'));
  const sendLikely = !!sendList?.rows.some((r) => r.p != null);
  const scope = current === ALL_PROJECTS ? null : { project: current, onPick: () => togglePicker('project') };
  const rowsShown: RowsShown = { active, numbered, now, bots: board?.bots, route, lastRoute, sendLikely, describe, inWaiting, held: (key) => drag.rowProps(key, null, 0), click: clickRow, menu: rowMenu };
  const nothingWaits = listing && !!attention && attention.counts.top + attention.counts.firstReviews + attention.counts.needs + attention.counts.reviews + attention.counts.merges + attention.counts.unread === 0;
  const groupCount = (g: RowGroup, shownCount: number): number => {
    if (g === 'ready') return readyList?.count ?? shownCount;
    if (g === 'recent') return recent?.count ?? shownCount;
    if (g === 'top' || g === 'firstReviews' || g === 'needs' || g === 'reviews' || g === 'merges' || g === 'unread' || g === 'working') return attention?.counts[g] ?? shownCount;
    if (g === 'found') return foundSessions.length + foundStandInBots.length;
    if (g === 'sendto') return sendList?.count ?? shownCount;
    return shownCount;
  };
  const activeGroup = isGroup(choice, routingGroups);
  const agentChip = agentChipWords({ auto: isAuto(choice), group: activeGroup?.name ?? null, account, accounts: accounts.length, remote: deviceNow ? { read: !!startOptionsNow, error: remote?.error ?? null } : null, model: modelShown, effortWord });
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
      <div className="ca-quick" role="dialog" aria-label="Codealong" style={{ height: cardHeight(room, tall) }}>
        <div className={cx('ca-quick-box', incognito && 'is-incognito ca-dark')}>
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
            draft={draft}
            historyCount={history.length}
            shortcut={shortcut}
            attached={attached}
            setAttached={setAttached}
            shots={shots}
            addAttachments={addAttachments}
            setError={setError}
            onInputKey={onInputKey}
            closeSendTo={closeSendTo}
          />
          {todo && <TodoStrip todo={todo} forTodos={forTodos} blocked={blocked} waitsOn={waitsOn} held={held} marked={marked} showSession={showSession} unlink={() => setTodoIds([])} />}
          {!inSendTo && (
            <QuickBar
              board={board}
              devices={devices}
              macs={macs}
              deviceNow={deviceNow}
              deviceInfo={deviceInfo}
              current={current}
              projects={projects}
              listen={listen}
              picker={picker}
              setPicker={setPicker}
              togglePicker={togglePicker}
              closePicker={closePicker}
              stepsPlace={stepsPlace}
              setStepsPlace={setStepsPlace}
              refocus={refocus}
              lanes={lanes}
              allLanes={allLanes}
              chatLane={chatLane}
              lane={lane}
              laneId={laneId}
              laneIdNow={laneIdNow}
              setLaneId={setLaneId}
              repoList={repoList}
              repoNow={repoNow}
              pinnedWorktrees={pinnedWorktrees}
              adding={adding}
              addingNow={addingNow}
              setAdding={setAdding}
              addTurn={addTurn}
              dropAdding={dropAdding}
              setNewWorktree={setNewWorktree}
              inNewWorktree={inNewWorktree}
              harnessMakesWorktree={harnessMakesWorktree}
              codealongMakesWorktree={codealongMakesWorktree}
              isolatesIn={isolatesIn}
              accounts={accounts}
              routingGroups={routingGroups}
              models={models}
              efforts={efforts}
              pick={pick}
              agents={agents}
              agentNow={agentNow}
              autoFor={autoFor}
              accountInfo={accountInfo}
              harness={harness}
              places={places}
              placeNow={placeNow}
              effortModel={effortModel}
              effortShown={effortShown}
              choice={choice}
              optionsForStart={optionsForStart}
              usage={usage}
              now={now}
              showOn={showOn}
              flipShow={flipShow}
              agentChip={agentChip}
              pickAgentLine={pickAgentLine}
              pickPlace={pickPlace}
              stepEffort={stepEffort}
              pickEffort={pickEffort}
              {...barActions}
              toDevice={toDevice}
              setError={setError}
                incognito={incognitoFor(startPicks, deviceInfo, listen)}
              projectIcons={projectIcons}
              endWords={[!!board?.experimental?.voice, incognito, startUnder?.bot.id, !!underBotOption, active === COMPOSE, board?.showKeys, opens].join()}
              end={
                <>
                  {board?.experimental?.voice && <QuickMic talking={talking} talk={talk} talkKeys={talkKeys} setError={setError} />}
                  {!listen && <StartButton active={active === COMPOSE} ready={startWords.ready} tip={startWords.tip} under={underBotOption} incognito={incognito} onStart={(e) => activate(COMPOSE, e.altKey)} refocus={refocus} />}
                </>
              }
            />
          )}
          {picker === 'project' && <ProjectMenu projects={projects} counts={counts} chatShortcut={board?.chatShortcut} current={current} onPick={pickProject} onClose={closePicker} />}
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
            {listen ? (
              <ListenAsked meeting={calendarMeeting} its={!!itsMeeting} setNotMeeting={setNotMeeting} now={now} ask={listenAsk} set={setListenAsk} />
            ) : !board || board.loading ? (
              <>
                <p className="ca-quick-note">{error ? '' : 'Reading sessions…'}</p>
                {!error && <Tip place="quick" />}
              </>
            ) : (
              <>
                {nothingWaits && (
                  <p className="ca-quick-note">{`Nothing needs you${scope ? ` in ${projectLabel(current)}` : ''}${attention.counts.working > 0 ? ` · ${attention.counts.working} working` : ''}.`}</p>
                )}
                {typing && rows.length === 0 && <p className="ca-quick-note">{noSkillWords({ read: !!listedSkills, repos: repos.length, project: current === ALL_PROJECTS || chatting ? null : current })}</p>}
                {mentionEmptyNote && <p className="ca-quick-note">{mentionEmptyNote}</p>}
                <QuickSections
                  sections={sections}
                  rows={rowsShown}
                  scope={scope}
                  suggestedGroup={suggestedGroup}
                  count={groupCount}
                  stale={(g) => (g in stale ? stale[g as keyof typeof stale] : [])}
                  routing={routing}
                  asPrompt={asPrompt}
                  routeProblem={routeProblem}
                  foundNothing={foundNothing}
                  archived={{ on: withArchived, found: archivedFound, flip: toggleArchived }}
                  refocus={refocus}
                  sendList={sendList}
                  building={!!textFound?.building}
                />
              </>
            )}
          </div>
          {listen && <ListenRow problem={listenProblem} title={listenRow.title} why={listenProblem ?? [macSays(hearing?.status, listenAsk), listenRow.why, attached.length > 0 && 'Files attached aren’t passed on.'].filter(Boolean).join(' ')} onClick={listenToIt} />}
        </div>
        <QuickNotes error={error} info={info} startUnderBoundary={inSendTo || listen ? null : startUnderBoundary} improveNote={improveNote} addCodealongProject={addCodealongProject} calmer={calmer} startsOnLoad={startsOnLoad} startsOnName={startsOnName} takeCalmer={takeCalmer} />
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
