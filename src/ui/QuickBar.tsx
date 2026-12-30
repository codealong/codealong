// Bottom picker bar of the quick panel: Machine, Repo, Worktree, and Agent chips plus their
// Picker menus, folder-path lookup, and AgentFoot (effort/place/default controls).

import { useEffect, useMemo, type Dispatch, type RefObject, type SetStateAction } from 'react';
import type { AppStartChoice } from './startInApp';
import { addFolder } from '../api';
import { deviceLabel } from '../devices';
import { findIn } from '../find';
import { tildePath } from '../format';
import { repoOnMachine } from '../machineLoad';
import { keysIn } from '../platform';
import { GENERAL_CHAT, folderChoices, folderStart, repoKey, repoWorktrees, startLaneIn, worktreeName, type RepoChoice } from '../quick';
import type { PickerKind } from '../quickKeys';
import { errorText } from '../report';
import { REUSE_STATE } from '../reusable';
import { agentId, autoGroupIn, effortNote, keepPlaceFor, keptAt, newWorktreeDetail, newWorktreeTitle, placeStep, type AgentOption, type AutoPick, type Choice, type ModelOption } from '../start';
import type { Board, DeviceView, DevicesView, Harness, Lane, ProjectSummary, RoutingGroup, StartAccount, StartOptions, StartPlace, Usage } from '../types';
import { useFolderLook } from '../useFolderLook';
import { AgentFoot, levelFoot } from './AgentMenu';
import { IncognitoToggle } from './IncognitoBits';
import { Picker, filterWords, matches, type PickerSection } from './Picker';
import { HERE, NEW_WORKTREE, REPO, addsTo, anotherFolderOption, chatOption, folderOptions, machineMenu, namedWorktreeOption, newWorktreeOption, repoOption, repoSections, worktreeMenu } from './pickerOptions';
import { cx, Icon, SessionEmblem } from './primitives';
import { agentMenuSections, placeIcon } from './StartControls';
import type { UnderBotOption } from './useQuickBots';

/** What Auto does when it starts a session, on its line in the agent menu. */
const AUTO_STARTS =
  `Starts an account of the first account’s harness while one has room (or from Auto’s routing group in Settings › Automation), else another. Among them, the one whose weekly limit resets soonest, so its room isn't lost, ` +
  `else the one whose fullest limit is least full, on its own default model; when that model's own limit is nearly used, on the next best. ` +
  `An account at its usage cap (90% by default) has no room. Decided when you start.`;

export interface QuickBarProps {
  appStart: AppStartChoice | null;
  destinations: { place: StartPlace | 'app'; label: string }[];
  board: Board | null;
  devices: DevicesView | null;
  macs: DeviceView[];
  deviceNow: string | null;
  deviceInfo: DeviceView | null;
  current: string;
  projects: ProjectSummary[];
  listen: boolean;
  picker: PickerKind | null;
  setPicker: Dispatch<SetStateAction<PickerKind | null>>;
  togglePicker: (k: PickerKind) => void;
  stepsPlace: boolean;
  setStepsPlace: (v: boolean) => void;
  refocus: () => void;
  lanes: Lane[];
  allLanes: Lane[];
  chatLane: Lane | null;
  lane: Lane | null;
  laneId: string | null;
  laneIdNow: RefObject<string | null>;
  setLaneId: (id: string | null) => void;
  repoList: RepoChoice[];
  repoNow: RepoChoice | null;
  pinnedWorktrees: string[] | undefined;
  adding: { name: string; from: string | null; laneId: string | null } | null;
  addingNow: { name: string; from: string | null; laneId: string | null } | null;
  setAdding: Dispatch<SetStateAction<{ name: string; from: string | null; laneId: string | null } | null>>;
  addTurn: RefObject<number>;
  dropAdding: () => void;
  setNewWorktree: (v: boolean) => void;
  inNewWorktree: boolean;
  harnessMakesWorktree: boolean;
  codealongMakesWorktree: boolean;
  isolatesIn: string[];
  accounts: StartAccount[];
  routingGroups: RoutingGroup[];
  models: ModelOption[];
  efforts: { id: string; label: string }[];
  pick: AutoPick | null;
  agents: AgentOption[];
  agentNow: string | null;
  autoFor: boolean;
  accountInfo: StartAccount | undefined;
  harness: Harness | null;
  places: StartAccount['places'];
  placeNow: StartPlace | null;
  effortModel: string | null;
  effortShown: string | null;
  choice: Choice | null;
  optionsForStart: StartOptions | null;
  usage: Usage[];
  now: number;
  showOn: boolean;
  flipShow: (on: boolean) => void;
  agentChip: { label: string; detail?: string | null };
  pickAgentLine: (id: string) => void;
  pickPlace: (p: StartPlace) => void;
  stepEffort: (delta: -1 | 1) => void;
  pickEffort: (e: string | null) => void;
  keepPlace: (names: string[], p: StartPlace) => void;
  toDevice: (d: string | null, laneTo?: string | null) => void;
  setError: (e: string | null) => void;
  underBotOption?: UnderBotOption | null;
  /** Whether it starts incognito; null where one can't. */
  incognito: { on: boolean; onFlip: () => void } | null;
}

/** Bottom-bar toggle chip letting the user switch between starting under the project's default
 *  coordinator bot and starting a standalone session on its own. */
function UnderBotChip({ option, refocus }: { option: UnderBotOption; refocus: () => void }) {
  const { bot, device, standalone, onToggle } = option;
  const where = device ? ` on ${device.name}` : '';
  const tip = standalone
    ? `Starting on its own · click to report back to ${bot.name}${where}`
    : `Reports back to ${bot.name}${where} when its turn ends · click to start on its own`;
  const hasFace = !!(bot.face?.picture || bot.face?.emoji);
  return (
    <div className="ca-quick-pick">
      <button
        type="button"
        className={cx('ca-quick-chip', 'ca-quick-under-chip', standalone && 'is-standalone')}
        aria-pressed={!standalone}
        title={tip}
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => {
          onToggle();
          refocus();
        }}
      >
        {standalone ? (
          <>
            <Icon name="user" size={13} />
            <span>On its own</span>
          </>
        ) : (
          <>
            {hasFace ? <SessionEmblem emblem={bot.face} of={bot.session ?? bot.id} size={14} /> : <Icon name="robot" size={13} />}
            <span>Under {bot.name}</span>
          </>
        )}
      </button>
    </div>
  );
}

export function QuickBar(props: QuickBarProps) {
  const {
    board,
    devices,
    macs,
    deviceNow,
    deviceInfo,
    current,
    projects,
    listen,
    picker,
    setPicker,
    togglePicker,
    stepsPlace,
    setStepsPlace,
    refocus,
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
    harnessMakesWorktree,
    codealongMakesWorktree,
    isolatesIn,
    accounts,
    routingGroups,
    models,
    efforts,
    pick,
    agents,
    agentNow,
    autoFor,
    accountInfo,
    harness,
    places,
    placeNow,
    appStart,
    destinations,
    effortModel,
    effortShown,
    choice,
    optionsForStart,
    usage,
    now,
    showOn,
    flipShow,
    agentChip,
    pickAgentLine,
    pickPlace,
    stepEffort,
    pickEffort,
    keepPlace,
    toDevice,
    setError,
    underBotOption,
    incognito,
  } = props;

  // A folder's path typed in the repo menu is looked up as it's typed; an answer goes only
  // with what was typed for it. Another Mac's folders aren't this one's to look in
  // (useFolderLook.ts).
  const { folderTyped, setFolderTyped, typingFolder, looked } = useFolderLook(picker, deviceNow);
  // A folder added comes onto the board in a moment, and is picked from then.
  useEffect(() => {
    if (adding?.laneId && board?.lanes.some((l) => l.id === adding.laneId)) setAdding(null);
  }, [adding, board?.lanes, setAdding]);

  // Where a pick in the repo menu would start, under the repo's name.
  const startsInRepo = (repoLanes: Lane[]) => {
    if (inNewWorktree) return 'New worktree';
    const l = startLaneIn(repoLanes, false, isolatesIn);
    return l ? `${worktreeName(l)}${l.origin !== 'main' && l.reuse ? `, ${REUSE_STATE[l.reuse].toLowerCase()}` : ''}` : '';
  };
  // A worktree's name or branch typed where it names no repo lists the worktrees it names, so
  // one you know by name is a pick away from here too.
  const typedWords = filterWords(folderTyped);
  const namesRepo = typedWords.length === 0 || repoList.some((r) => matches(repoOption(r, ''), typedWords));
  const repoMenuSections: PickerSection[] = typingFolder
    ? looked
      ? [{ key: 'folder', options: folderOptions(folderChoices(looked, current, projects.map((p) => p.name)), folderTyped, board?.lanes ?? []) }]
      : []
    : [
        // First, so a long list of repos doesn't hide them: a chat in no project, and a folder
        // the list doesn't have.
        { key: 'elsewhere', options: [...(chatLane ? [chatOption(chatLane.id)] : []), ...(deviceNow ? [] : [anotherFolderOption(folderStart(board?.lanes ?? []))])] },
        ...repoSections(repoList, (r) => startsInRepo(r.lanes)),
        ...(namesRepo ? [] : [{ key: 'worktrees', head: 'Worktrees', options: lanes.map(namedWorktreeOption) }]),
      ];
  const repoValue = lane ? (lane.startsChats ? lane.id : `${REPO}${repoKey(lane)}`) : null;

  // The worktree menu: the repo's, its main checkout first, then where new work starts, the ones
  // that hold other work folded away (quick.ts `repoWorktrees`). Listening makes no worktree.
  const inRepo = repoNow ? repoWorktrees(repoNow.lanes, pinnedWorktrees ?? []) : null;
  const worktreeSections: PickerSection[] = inRepo
    ? worktreeMenu(inRepo, inRepo.from && !listen && !appStart?.selected ? newWorktreeOption(newWorktreeDetail(harnessMakesWorktree, placeNow, harness, worktreeName(inRepo.from), codealongMakesWorktree), newWorktreeTitle(harnessMakesWorktree, placeNow, harness, codealongMakesWorktree), !harnessMakesWorktree) : null)
    : [];

  /** A worktree picked, or a folder typed in the repo menu: added to the project its row says,
   *  then picked once the board has it. */
  const pickWorktree = (id: string) => {
    setPicker(null);
    refocus();
    const turn = ++addTurn.current;
    const project = addsTo(id);
    if (project === undefined || !looked) {
      setAdding(null);
      setLaneId(id);
      return;
    }
    const name = looked.name;
    const from = laneId;
    setAdding({ name, from, laneId: null });
    setError(null);
    // The answer picks the folder only while nothing else has been picked since.
    const ours = () => addTurn.current === turn;
    addFolder(looked.typed, project)
      .then((added) => {
        if (!ours()) return;
        if (laneIdNow.current !== from) {
          setAdding(null);
          return;
        }
        setLaneId(added);
        setAdding({ name, from, laneId: added });
      })
      .catch((e: unknown) => {
        if (!ours()) return;
        setAdding(null);
        setError(errorText(e));
      });
  };

  /** A repo picked in its menu: where new work starts in it, as the place picked has it now or
   *  later (`lane`; New worktree, while it's on, is made from the repo's checkout for it as the
   *  session starts). */
  const pickRepo = (id: string) => {
    const r = id.startsWith(REPO) ? repoList.find((x) => x.key === id.slice(REPO.length)) : undefined;
    if (!r) {
      // A chat, a worktree named by what's typed, or a folder to add: just there, a worktree
      // picked by name being where it starts.
      if (!id.startsWith('folder:')) setNewWorktree(false);
      pickWorktree(id);
      return;
    }
    setPicker(null);
    refocus();
    dropAdding();
    setLaneId(id);
  };

  /** A worktree picked in the repo's menu, or New worktree: on over the worktree picked, which
   *  it starts in once it's off or the account makes none (`startLane`). */
  const pickInRepo = (id: string) => {
    if (id !== NEW_WORKTREE) {
      setNewWorktree(false);
      pickWorktree(id);
      return;
    }
    setPicker(null);
    refocus();
    setNewWorktree(true);
  };

  const agentSections: PickerSection[] = useMemo(
    () => agentMenuSections(agents, accounts, pick, usage, models, now, agentNow, AUTO_STARTS, routingGroups, allLanes),
    [agents, accounts, pick, usage, models, now, agentNow, routingGroups, allLanes],
  );

  const pickAgent = (id: string) => {
    pickAgentLine(id);
    setPicker(null);
    refocus();
  };

  // Where it runs is for this start alone; Make default keeps it as its accounts' own (on this Mac).
  const keepers = choice && placeNow && !deviceNow ? keepPlaceFor(choice, accounts, placeNow, routingGroups, autoGroupIn(optionsForStart, lane?.project)) : [];
  const destination = appStart?.selected ? 'app' : placeNow;
  const placeShown = destinations.find((p) => p.place === destination);
  const stepPlace = (delta: -1 | 1) => {
    const p = placeStep(destinations, destination, delta);
    if (p === 'app') appStart?.pick();
    else if (p) pickPlace(p);
  };
  // Auto and a group say whom they start on what: a level there is their member's.
  const levels = autoFor ? null : levelFoot(accountInfo, effortModel, (model) => accountInfo && pickAgentLine(agentId(accountInfo.name, model)));
  const takesEffort = (accountInfo?.efforts?.length ?? 0) > 0;
  const step = levels?.step ?? (efforts.length > 0 && !effortNote(harness, effortModel, takesEffort) ? stepEffort : undefined);
  const agentFoot = (
    <AgentFoot
      effort={
        levels?.effort ?? {
          efforts,
          allEfforts: accountInfo?.efforts,
          value: effortShown,
          onPick: pickEffort,
          harness,
          model: effortModel,
          defaultEffort: accountInfo?.defaultEffort,
          defaultEffortFrom: accountInfo?.defaultEffortFrom,
          accountName: accountInfo?.name,
          takesEffort,
        }
      }
      place={{
        places,
        app: appStart,
        value: placeNow,
        onPick: pickPlace,
        stepped: stepsPlace,
        usual: keepers.length > 0 && placeNow ? { kept: keptAt(keepers, accounts, placeNow), whose: keepers.length === 1 ? keepers[0] : 'their', onKeep: () => keepPlace(keepers, placeNow) } : undefined,
        shows: { on: showOn, onFlip: flipShow },
      }}
    />
  );

  const deviceSections: PickerSection[] = useMemo(() => (devices ? machineMenu(devices, macs, board?.lanes ?? [], board?.load, current, now) : []), [devices, macs, board?.lanes, board?.load, current, now]);
  // The start keeps its repo on the machine it moves to, where that machine has it: Improve
  // Codealong has no other to start in.
  const pickDevice = (id: string) => {
    const to = id === HERE ? null : id;
    toDevice(to, repoOnMachine(lane, to, board?.lanes ?? [], devices?.lanes ?? [], REPO));
  };

  return (
    <div className="ca-quick-bar">
      {macs.length > 0 && !listen && (
        <div className="ca-quick-pick">
          <button type="button" data-picker-trigger className="ca-quick-chip" title={keysIn(deviceInfo ? `On ${deviceInfo.name}\nMachine (⌘D)` : 'Machine (⌘D)')} aria-haspopup="dialog" aria-expanded={picker === 'device'} onClick={() => togglePicker('device')}>
            {deviceInfo ? <i className={`ca-labeldot is-${deviceInfo.color}`} aria-hidden="true" /> : <Icon name="device-desktop" size={14} />}
            <span>{deviceInfo ? deviceLabel(deviceInfo.name) : 'This machine'}</span>
            <Icon name="chevron-down" size={12} />
          </button>
          {picker === 'device' && (
            <Picker
              sections={deviceSections}
              value={deviceNow ?? HERE}
              placeholder="Machine"
              onPick={pickDevice}
              onClose={() => {
                setPicker(null);
                refocus();
              }}
            />
          )}
        </div>
      )}
      <div className="ca-quick-pick">
        <button type="button" data-picker-trigger className="ca-quick-chip" title={keysIn(addingNow ? `Adding ${addingNow.name}…` : lane ? `${lane.startsChats ? 'A general chat, in a folder of its own: no repo, no project' : `${lane.repo}, in ${lane.project}`}\nRepo (⌘T)` : 'Repo (⌘T)')} disabled={lanes.length === 0 && !chatLane} aria-haspopup="dialog" aria-expanded={picker === 'repo'} onClick={() => togglePicker('repo')}>
          <Icon name={addingNow ? 'folder-plus' : lane?.startsChats ? 'message-circle' : 'folder'} size={14} />
          <span>{addingNow ? addingNow.name : lane ? (lane.startsChats ? GENERAL_CHAT : lane.repo) : 'No repo'}</span>
          <Icon name="chevron-down" size={12} />
        </button>
        {picker === 'repo' && (
          <Picker
            sections={repoMenuSections}
            value={repoValue}
            placeholder={deviceNow ? 'Repo, or a worktree by name' : 'Repo, a worktree by name, or a folder’s path'}
            empty={typingFolder ? 'Looking for it…' : undefined}
            onPick={pickRepo}
            onFilter={setFolderTyped}
            onClose={() => {
              setPicker(null);
              refocus();
            }}
          />
        )}
      </div>
      {lane && repoNow && !addingNow && (
        <div className="ca-quick-pick">
          <button type="button" data-picker-trigger className="ca-quick-chip" title={keysIn(`${inNewWorktree ? (appStart?.selected ? appStart.title : newWorktreeTitle(true, placeNow, harness, codealongMakesWorktree)) : tildePath(lane.path)}\nWorktree (⌘B)`)} aria-haspopup="dialog" aria-expanded={picker === 'worktree'} onClick={() => togglePicker('worktree')}>
            <Icon name={inNewWorktree ? 'plus' : 'branch'} size={14} />
            <span>{inNewWorktree ? 'New worktree' : worktreeName(lane)}</span>
            <Icon name="chevron-down" size={12} />
          </button>
          {picker === 'worktree' && (
            <Picker
              sections={worktreeSections}
              value={inNewWorktree ? NEW_WORKTREE : lane.id}
              placeholder="Worktree or branch"
              onPick={pickInRepo}
              onClose={() => {
                setPicker(null);
                refocus();
              }}
            />
          )}
        </div>
      )}
      {incognito && <IncognitoToggle on={incognito.on} onFlip={incognito.onFlip} refocus={refocus} />}
      {underBotOption && !listen && <UnderBotChip option={underBotOption} refocus={refocus} />}
      {listen && <span className="ca-quick-listen-on">Its session starts on the account Settings › Experimental names for meetings.</span>}
      <div className="ca-quick-pick ca-quick-agent" hidden={listen}>
        <button
          type="button"
          data-picker-trigger
          className="ca-quick-chip"
          title={keysIn('Account, model, effort (⌘L) and where it runs (⌘O)')}
          disabled={accounts.length === 0}
          aria-haspopup="dialog"
          aria-expanded={picker === 'agent'}
          onClick={() => {
            setStepsPlace(false);
            togglePicker('agent');
          }}
        >
          <Icon name={autoFor ? 'sparkles' : 'user'} size={14} />
          <span>{agentChip.label}</span>
          {agentChip.detail && <span className="ca-quick-chip-detail">{agentChip.detail}</span>}
          {placeShown && destinations.length > 1 && (
            <span className="ca-quick-chip-place">
              <Icon name={placeShown.place === 'app' ? 'app' : placeIcon(placeShown.place)} size={13} />
              {placeShown.label}
            </span>
          )}
          <Icon name="chevron-down" size={12} />
        </button>
        {picker === 'agent' && (
          <Picker
            className="is-agents"
            sections={agentSections}
            value={agentNow}
            placeholder="Account or model"
            onPick={pickAgent}
            onClose={() => {
              setPicker(null);
              refocus();
            }}
            foot={agentFoot}
            onStep={stepsPlace && destinations.length > 1 ? stepPlace : step}
            find={findIn}
          />
        )}
      </div>
    </div>
  );
}
