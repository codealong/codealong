// A new session's settings, as the box that starts it has them (the quick panel's, ui/Quick.tsx, and
// New session's in the main window, ui/NewSession.tsx): the project it's in, the machine, repo and
// worktree it starts in, and the account, model, effort and place it runs on, with what each can be
// set to and why it can't start. `useStartSettings` keeps what's picked, and `useStartBox` works out
// what that comes to on the board as it is; `bar` is what the box's foot (ui/QuickBar.tsx) shows of
// it.

import { useMemo, useRef, useState, type RefObject } from 'react';
import { shortOf } from './devices';
import { useLatest } from './latest';
import { ALL_PROJECTS, CHATS, inProject, pickInProject, repoChoices, repoKey, startLaneIn } from './quick';
import { agentChipWords, autoPick, autoPicksThere, isAuto, isGroup, onModelWords, ownModels, parseAgent, startChoice, type ChosenStart, type StartPlan } from './start';
import type { Board, DevicesView, Lane, StartOptions } from './types';
import { REPO } from './ui/pickerOptions';
import { projectIconMap } from './ui/ProjectSaid';
import { useQuickSkills } from './ui/useQuickSkills';
import { useRemoteOptions } from './useRemoteOptions';
import { useDefaultRepo, useStartChoice, useStartPicks, type HeldRepo, type StartsFrom } from './useStartChoice';

/** A folder picked in the repo menu that's being put on the board (newfolder.rs): its name, what
 *  was picked before it, and its worktree once it's there. */
export interface AddingFolder {
  name: string;
  from: string | null;
  laneId: string | null;
}

/** What's picked for a new session: `opensOn` is the project it opens on, and `from` what's picked as
 *  it does. */
export function useStartSettings(opensOn: () => string, from: StartsFrom = {}) {
  const [project, setProject] = useState<string>(opensOn);
  // The worktree picked or asked for, or a repo picked in the repo menu (`REPO` and its key):
  // where new work goes in it, which follows the place picked (quick.ts `startLaneIn`).
  const [laneId, setLaneId] = useState<string | null>(from.laneId ?? null);
  const [adding, setAdding] = useState<AddingFolder | null>(null);
  const addTurn = useRef(0);
  // The Mac it starts on, by its short id; null is this one.
  const [device, setDevice] = useState<string | null>(() => (from.device !== undefined ? from.device : from.laneId ? shortOf(from.laneId) : null));
  // On Codealong's chats, which the repo picker calls General chat, until a repo is picked.
  const [asChat, setAsChat] = useState(false);
  const heldRepo = useRef<HeldRepo>(null);
  // The account or Auto, model, effort and place picked, and whether it gets a new worktree
  // (useStartChoice.ts).
  const picks = useStartPicks(from);
  return { project, setProject, laneId, setLaneId, adding, setAdding, addTurn, device, setDevice, asChat, setAsChat, heldRepo, picks };
}

export type StartSettings = ReturnType<typeof useStartSettings>;

/** A start suggested in the box (route.ts `Suggestion`): where, and the agent it's for, with who picked
 *  that, where it names one. */
export interface SuggestedStart {
  lane: Lane;
  newWorktree: boolean;
  agent?: string;
  pickedBy?: string;
}

export interface StartBoxArgs {
  settings: StartSettings;
  board: Board | null;
  /** Your other machines, as last read, whether or not the board says they're on. */
  devices: DevicesView | null;
  /** Where this machine's accounts can start. */
  options: StartOptions | null;
  /** The box is up: what only it asks for isn't asked while it isn't. */
  shown: boolean;
  now: number;
  /** Improve Codealong, which starts in its source's repo or nowhere. */
  improving?: boolean;
  /** Set to listen, when no skill is looked for. */
  listen?: boolean;
  /** What's written, which can name a skill whose repo and accounts it then starts on. */
  words: { text: string; textNow: RefObject<string>; setText: (text: string) => void; caret: number; setCaret: (caret: number) => void; input: RefObject<HTMLTextAreaElement | null>; todos: number };
  setActiveKey: (key: string | null) => void;
  setError: (error: string | null) => void;
}

/** Where a new session can start as things are: the project it's in and the machine picked, while
 *  there is one, with that machine's accounts and usage, and the repos and worktrees it has of the
 *  project. */
function useStartWhere({ settings, board, devices, options, shown }: Pick<StartBoxArgs, 'settings' | 'board' | 'devices' | 'options' | 'shown'>) {
  const { project, laneId, device, heldRepo } = settings;
  const projects = useMemo(() => board?.projects ?? [], [board?.projects]);
  const projectIcons = useMemo(() => projectIconMap(projects), [projects]);
  const current = project === ALL_PROJECTS || project === CHATS || projects.some((p) => p.name === project) || !board || board.loading ? project : ALL_PROJECTS;
  const chatting = current === CHATS;

  const macs = useMemo(() => (devices?.enabled ? devices.devices : []), [devices]);
  const deviceNow = device && (!devices || macs.some((d) => d.short === device)) ? device : null;
  const deviceInfo = macs.find((d) => d.short === deviceNow) ?? null;
  const { remote, askAgain } = useRemoteOptions(shown, deviceNow);
  const startOptionsNow = deviceNow ? (remote?.options ?? null) : options;

  // Every worktree of the machine it starts on, and those of the project, with the repo's of one
  // picked or asked for in another.
  const allLanes = useMemo(() => (deviceNow ? (devices?.lanes ?? []).filter((l) => shortOf(l.id) === deviceNow) : (board?.lanes ?? [])), [deviceNow, devices?.lanes, board?.lanes]);
  const { lanes, chatLane } = useMemo(() => {
    const worktrees = allLanes.filter((l) => !l.startsChats);
    const mine = current === CHATS ? [] : worktrees.filter((l) => inProject(l, current));
    const isAsked = (l: Lane) => l.id === laneId || `${REPO}${repoKey(l)}` === laneId;
    const asked = laneId && !mine.some(isAsked) ? worktrees.find(isAsked) : undefined;
    const extra = asked ? worktrees.filter((l) => repoKey(l) === repoKey(asked)) : [];
    return { lanes: [...mine, ...extra], chatLane: allLanes.find((l) => l.startsChats) ?? null };
  }, [allLanes, current, laneId]);
  const pinnedWorktrees = board?.pinnedWorktrees;
  const repoList = useMemo(() => repoChoices(lanes, pinnedWorktrees ?? []), [lanes, pinnedWorktrees]);
  const defaultRepo = useDefaultRepo(repoList, `${deviceNow} ${current}`, heldRepo);
  const usage = useMemo(() => (deviceNow ? (deviceInfo?.usage ?? []) : (board?.usage ?? [])), [deviceNow, deviceInfo?.usage, board?.usage]);
  return { projects, projectIcons, current, chatting, macs, deviceNow, deviceInfo, remote, askAgain, startOptionsNow, allLanes, lanes, chatLane, pinnedWorktrees, repoList, defaultRepo, usage };
}

export function useStartBox({ settings, board, devices, options, shown, now, improving = false, listen = false, words, setActiveKey, setError }: StartBoxArgs) {
  const { setProject, laneId, setLaneId, adding, setAdding, addTurn, setDevice, asChat, setAsChat, picks } = settings;
  const { newWorktree, setNewWorktree } = picks;
  const laneIdNow = useLatest(laneId);
  const addingNow = adding && laneId === (adding.laneId ?? adding.from) ? adding : null;
  /** Forgets a folder being added: another project or Mac is picked, where it isn't. */
  const dropAdding = () => {
    addTurn.current += 1;
    setAdding(null);
  };

  const where = useStartWhere({ settings, board, devices, options, shown });
  const { projects, projectIcons, current, chatting, macs, deviceNow, deviceInfo, remote, askAgain, startOptionsNow, allLanes, lanes, chatLane, pinnedWorktrees, repoList, defaultRepo, usage } = where;

  /* ---- A skill, which picks its repo ---- */

  const skills = useQuickSkills({
    text: words.text,
    textNow: words.textNow,
    caret: words.caret,
    setCaret: words.setCaret,
    setText: words.setText,
    input: words.input,
    todoIdsLength: words.todos,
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
  const { optionsForStart, beforeSkill } = skills;

  /* ---- Who ---- */

  const repoPicked = laneId?.startsWith(REPO) ? repoList.find((r) => `${REPO}${r.key}` === laneId) : undefined;
  const laneWith = (isolates: string[]) =>
    lanes.find((l) => l.id === laneId) ??
    (chatLane && (chatLane.id === laneId || ((asChat || (chatting && !improving)) && !laneId)) ? chatLane : null) ??
    (improving && !repoPicked ? null : startLaneIn((repoPicked ?? defaultRepo)?.lanes ?? [], false, isolates));

  const chosen = useStartChoice(picks, optionsForStart, laneWith([])?.project ?? null);
  const { accounts, groups, models, efforts, pick, agents, first, accountInfo, account, placeNow, places, makesWorktree, isolatesIn, startsOn, effortWord, modelShown, choice } = chosen;
  const lane = laneWith(isolatesIn);
  const repoNow = lane && !lane.startsChats ? (repoList.find((r) => r.key === repoKey(lane)) ?? null) : null;
  const inNewWorktree = chosen.inNewWorktree && !lane?.startsChats;
  const startLane = inNewWorktree && repoNow ? (startLaneIn(repoNow.lanes, true) ?? lane) : lane;

  /** What a suggested start would run on, over what's picked: the agent it names, or where its
   *  worktree's project has a routing group of its own for Auto, that one's. Null for the box's own. */
  const choiceForAgent = ({ agent: suggestedAgent, pickedBy, newWorktree: overWorktree, lane: at }: SuggestedStart): ChosenStart | null => {
    const over = { agent: picks.agent, effort: picks.effort, place: placeNow, newWorktree: overWorktree };
    if (suggestedAgent) {
      // The engine's word on who takes it, as an account and model: one this box can't start on
      // (it lacks the skill typed) leaves the start to the box's own.
      if (!accounts.some((a) => a.name === parseAgent(suggestedAgent).choice && a.places.length > 0)) return null;
      return startChoice(accounts, models, efforts, pick, agents, first, { ...over, agent: suggestedAgent, pickedBy }, () => undefined, groups);
    }
    const there = at && autoPicksThere(optionsForStart, { project: lane?.project, auto: isAuto(choice), picked: !!picks.agent }, at.project);
    return there && startChoice(accounts, models, efforts, autoPick(accounts, there), agents, first, { ...over, place: picks.place }, () => undefined, groups);
  };

  /* ---- Changing it ---- */

  /** Another project: the start moves into it (`pickInProject`), and a chat asked for goes. */
  const toProject = (name: string) => {
    if (name !== current) dropAdding();
    if (name !== current && (name === CHATS || (chatting && lane?.startsChats))) {
      setLaneId(null);
      setAsChat(false);
    } else if (name !== current) {
      setLaneId(pickInProject(laneId, lane, allLanes, name, pinnedWorktrees ?? [], REPO));
      beforeSkill.current = null;
    }
    setProject(name);
  };

  /** Another machine (null for this one), in `laneTo` there: its accounts are its own. */
  const toMachine = (to: string | null, laneTo: string | null = null) => {
    if (to === deviceNow) return;
    dropAdding();
    setDevice(to);
    setLaneId(laneTo);
    picks.setAgent(null);
    picks.setPlace(null);
    if (to) askAgain(to);
  };

  /* ---- In words ---- */

  const terminalName = places.find((p) => p.place === 'terminal')?.label ?? 'The terminal';
  const onModel = onModelWords(startsOn, effortWord, ownModels(accountInfo, models));
  const behind = places.find((p) => p.place === 'background')?.behind ?? false;
  /** What starting it would do, for its words (start.ts `startHappens`). */
  const planFor = (prompted: boolean): StartPlan & { lane: Lane | null } => ({
    lane,
    account,
    unavailable: accountInfo?.unavailable ?? chosen.nobody,
    place: placeNow,
    mac: deviceNow ? { name: deviceInfo?.name ?? null, error: remote?.error ?? null } : null,
    reading: !board || board.loading,
    newWorktree: inNewWorktree,
    onModel,
    prompted,
    terminal: terminalName,
    behind,
  });
  const agentChip = agentChipWords({ auto: isAuto(choice), group: isGroup(choice, groups)?.name ?? null, account, accounts: accounts.length, remote: deviceNow ? { read: !!startOptionsNow, error: remote?.error ?? null } : null, model: modelShown, effortWord });

  return {
    ...skills,
    ...chosen,
    harnessMakesWorktree: makesWorktree,
    laneIdNow,
    addingNow,
    projects,
    projectIcons,
    current,
    chatting,
    macs,
    deviceNow,
    deviceInfo,
    startOptionsNow,
    allLanes,
    usage,
    lane,
    repoNow,
    inNewWorktree,
    startLane,
    choiceForAgent,
    toProject,
    toMachine,
    terminalName,
    onModel,
    behind,
    planFor,
    /** What the box's foot shows, and changes by itself. */
    bar: {
      board,
      devices,
      macs,
      deviceNow,
      deviceInfo,
      current,
      projects,
      projectIcons,
      lanes,
      allLanes,
      chatLane,
      lane,
      laneId,
      laneIdNow,
      setLaneId,
      repoList,
      repoNow,
      pinnedWorktrees,
      adding,
      addingNow,
      setAdding,
      addTurn,
      dropAdding,
      setNewWorktree,
      inNewWorktree,
      harnessMakesWorktree: makesWorktree,
      codealongMakesWorktree: chosen.codealongMakesWorktree,
      accounts,
      routingGroups: groups,
      models,
      efforts,
      pick,
      agents,
      agentNow: chosen.agentNow,
      autoFor: chosen.autoFor,
      accountInfo,
      harness: chosen.harness,
      places,
      placeNow,
      effortModel: chosen.effortModel,
      effortShown: chosen.effortShown,
      choice,
      optionsForStart,
      usage,
      now,
      agentChip,
      pickAgentLine: chosen.pickAgent,
      pickPlace: chosen.pickPlace,
      stepEffort: chosen.stepEffort,
      pickEffort: chosen.pickEffort,
    },
  };
}

export type StartBox = ReturnType<typeof useStartBox>;
