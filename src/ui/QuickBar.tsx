// The foot of a box that starts a session, the quick panel's and New session's: where it starts at
// the left (repo, worktree, machine), what runs it at the right (agent) with the box's own tools
// and its Start (`end`), each chip with its Picker menu, the folder-path lookup, and AgentFoot
// (effort/place/default controls). What it sets and how is the same in both; how it looks is its
// box's (`FootLook`), New session's being a session's reply box (asked 2026-12-31). It's one line
// whatever it holds (`useOneLine`).

import { useEffect, useLayoutEffect, useMemo, useRef, type ComponentProps, type Dispatch, type ReactNode, type RefObject, type SetStateAction } from 'react';
import type { AppStartChoice } from './startInApp';
import { addFolder } from '../api';
import { deviceLabel } from '../devices';
import { findIn } from '../find';
import { tildePath } from '../format';
import { repoOnMachine } from '../machineLoad';
import { keysIn } from '../platform';
import { ALL_PROJECTS, CHATS, GENERAL_CHAT, folderStart, inProject, projectLabel, repoChoices, repoKey, repoWorktrees, startLaneIn, worktreeName, type RepoChoice } from '../quick';
import type { PickerKind } from '../quickKeys';
import { EVERYTHING, typeOf, typeWord, type QuickType } from '../quickTypes';
import { errorText } from '../report';
import { REUSE_STATE } from '../reusable';
import { agentId, autoGroupIn, effortNote, keepPlaceFor, keptAt, newWorktreeDetail, newWorktreeTitle, placeStep, type AgentOption, type AutoPick, type Choice, type ModelOption } from '../start';
import type { Board, DeviceView, DevicesView, Harness, Lane, ProjectIcon as IconSource, ProjectSummary, RoutingGroup, StartAccount, StartOptions, StartPlace, Usage } from '../types';
import { useFolderLook } from '../useFolderLook';
import { AgentFoot, levelFoot } from './AgentMenu';
import { IncognitoToggle } from './IncognitoBits';
import { BoxChip } from './ModelMenu';
import { ProjectIcon } from './ProjectSaid';
import { Picker, type PickerSection } from './Picker';
import { HERE, NEW_WORKTREE, REPO, addsTo, folderMenu, machineMenu, newWorktreeOption, projectMenu, repoMenu, typesMenu, worktreeMenu } from './pickerOptions';
import { cx, Icon, Kbd } from './primitives';
import { agentMenuSections, placeIcon } from './StartControls';

/** What Auto does when it starts a session, on its line in the agent menu. */
const AUTO_STARTS =
  `Starts an account of the first account’s harness while one has room (or from Auto’s routing group in Settings › Automation), else another. Among them, the one whose weekly limit resets soonest, so its room isn't lost, ` +
  `else the one whose fullest limit is least full, on its own default model; when that model's own limit is nearly used, on the next best. ` +
  `An account at its usage cap (90% by default) has no room. Decided when you start.`;

/** Whose foot it is: the quick panel's, or New session's (NewSession.tsx), which is a reply box's
 *  (SessionReply.tsx): its chips are that one's (ModelMenu.tsx `BoxChip`), and so its menus open
 *  above it. */
export type FootLook = 'panel' | 'reply';

/** The size of a chip's icon, beside the words of its box. */
const ICON = { panel: 14, reply: 12 } as const;
/** Where its menus open: a reply box's, up (ModelMenu.css). */
const OPENS = { panel: undefined, reply: 'is-up' } as const;

export interface QuickBarProps {
  look: FootLook;
  /** First at the left of a reply box's foot: the + that attaches files (AttachButton.tsx). */
  lead?: ReactNode;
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
  closePicker: () => void;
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
  /** The projects' menu, for the repo menu's foot, which opens it in the repo menu's place. */
  projectMenu: ReactNode;
  /** Has the panel list another project, for this open alone unless `keep`. */
  pickProject: (name: string, keep?: boolean) => void;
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
  agentChip: { label: string; detail: string; effort: string };
  pickAgentLine: (id: string) => void;
  pickPlace: (p: StartPlace) => void;
  stepEffort: (delta: -1 | 1) => void;
  pickEffort: (e: string | null) => void;
  keepPlace: (names: string[], p: StartPlace) => void;
  toDevice: (d: string | null, laneTo?: string | null) => void;
  setError: (e: string | null) => void;
  /** Whether it starts incognito; null where one can't. */
  incognito: { on: boolean; onFlip: () => void } | null;
  projectIcons: ReadonlyMap<string, IconSource>;
  /** ⏎ goes to someone else, a bot or a session with settings of its own: what the foot sets is
   *  the new session's, so it stands back. */
  aside: boolean;
  /** The box's own tools and Start, at the end of the line, and what they say. */
  end: ReactNode;
  endWords: string;
}

/** What the foot leaves out in turn when its line is full. The quick panel's: this machine's name,
 *  then the effort, then it cuts the repo's, worktree's and other machine's names, then Auto's
 *  picked account so the model stays whole, and last trims the agent chip itself rather than
 *  dropping the model. New session's: this machine's name, then the effort; then what runs it goes
 *  on a line of its own, as a reply box's does in a narrow card, with everything whole again, and
 *  last its names are cut. */
const TIGHTEST = { panel: 5, reply: 4 } as const;

/** Keeps the foot on one line: tries it whole, then with less (`data-tight`, Quick.css and
 *  NewSession.css), each time what it says (`words`) or its width changes, as a panel's edge is
 *  dragged. */
function useOneLine(look: FootLook, words: string): RefObject<HTMLDivElement | null> {
  const bar = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = bar.current;
    if (!el) return;
    const fit = () => {
      for (let tight = 0; tight <= TIGHTEST[look]; tight++) {
        el.dataset.tight = String(tight);
        if (el.scrollWidth <= el.clientWidth) return;
      }
    };
    fit();
    let width = el.clientWidth;
    const resized = new ResizeObserver(() => {
      if (el.clientWidth === width) return;
      width = el.clientWidth;
      fit();
    });
    resized.observe(el);
    return () => resized.disconnect();
  }, [look, words]);
  return bar;
}

/** The project whose sessions and repos the panel lists, as a button that picks another in its own
 *  menu (`ProjectMenu`). */
function ProjectButton({ current, icons, open = false, onPick }: { current: string; icons: ReadonlyMap<string, IconSource>; open?: boolean; onPick: () => void }) {
  const icon = current === ALL_PROJECTS ? <Icon name="stack" size={14} /> : current === CHATS ? <Icon name="message-circle" size={14} /> : <ProjectIcon src={icons.get(current)} size={14} fallback />;
  return (
    <button type="button" className="ca-quick-chip ca-quick-project" data-picker-trigger title={keysIn(`${current === ALL_PROJECTS ? 'Lists what’s in every project' : `Lists only what’s in ${projectLabel(current)}`}\nProject (⌘P)`)} aria-haspopup="dialog" aria-expanded={open} onMouseDown={(e) => e.preventDefault()} onClick={onPick}>
      {icon}
      <span>{projectLabel(current)}</span>
      <Icon name="chevron-down" size={11} />
    </button>
  );
}

/** The type of thing the list keeps to (quickTypes.ts), which another is picked with. */
interface ListTypes {
  now: QuickType | null;
  open: boolean;
  onPick: () => void;
  onAll: () => void;
}

/** At the head of the list, whatever it lists: the type of thing and the project it keeps to, and
 *  while it's narrowed the way back, since a list narrowed without a way out in sight left people
 *  looking for it (asked 2026-12-30): to every type first, then to all projects. `types`: none where
 *  the list has only one kind of thing in it. */
export function ListScope({ current, icons, open, onPick, onAll, types = null }: { current: string; icons: ReadonlyMap<string, IconSource>; open: boolean; onPick: () => void; onAll: () => void; types?: ListTypes | null }) {
  const type = types?.now ? typeOf(types.now) : null;
  const wider = type ? { label: 'Show everything', keys: 'esc', go: types?.onAll } : current !== ALL_PROJECTS ? { label: 'Show all projects', keys: '⌥⌘0', go: onAll } : null;
  return (
    <div className="ca-quick-scope">
      {types && (
        <button type="button" className="ca-quick-chip ca-quick-types" data-picker-trigger title={keysIn(`${type ? `Lists only ${typeWord(type.id)}` : 'Lists everything'}\nType (⌘S)`)} aria-haspopup="dialog" aria-expanded={types.open} onMouseDown={(e) => e.preventDefault()} onClick={types.onPick}>
          {type && <Icon name={type.icon} size={14} />}
          <span>{type?.label ?? EVERYTHING}</span>
          <Icon name="chevron-down" size={11} />
        </button>
      )}
      <ProjectButton current={current} icons={icons} open={open} onPick={onPick} />
      {wider && (
        <button type="button" className="ca-quick-tool ca-quick-scope-all" aria-label={wider.label} title={keysIn(`${wider.label} (${wider.keys})`)} onMouseDown={(e) => e.preventDefault()} onClick={wider.go}>
          <Icon name="x" size={13} />
        </button>
      )}
    </div>
  );
}

/** The types (⌘S, or their button at the head of the list), under the button, within the list. It's
 *  short enough to show whole, so its filter isn't drawn: typing goes to the type named so. */
export function TypesMenu({ howMany, now, onPick, onClose }: { howMany: ReadonlyMap<QuickType, number>; now: QuickType | null; onPick: (type: QuickType | null) => void; onClose: () => void }) {
  const at = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const list = at.current?.parentElement;
    const menu = at.current?.querySelector('.ca-picker');
    const button = list?.querySelector('.ca-quick-types');
    if (!list || !menu || !button) return;
    const room = list.getBoundingClientRect().right - button.getBoundingClientRect().left - menu.getBoundingClientRect().width;
    at.current?.style.setProperty('--quick-types-right', `${Math.max(0, Math.round(room))}px`);
  }, [now]);
  return (
    <div ref={at} className="ca-quick-typesmenu">
      <Picker sections={typesMenu(howMany, now)} value={now ?? EVERYTHING} placeholder="Type" trigger=".ca-quick-scope" onPick={(id) => onPick(id === EVERYTHING ? null : (id as QuickType))} onClose={onClose} />
    </div>
  );
}

/** Under the repo menu: the project whose repos it lists first, and the ways to another and to all
 *  of them. */
function ProjectFoot({ current, icons, onPick, onAll }: { current: string; icons: ReadonlyMap<string, IconSource>; onPick: () => void; onAll: () => void }) {
  return (
    <div className="ca-picker-foot-row">
      <span className="ca-picker-foot-label">Project</span>
      <ProjectButton current={current} icons={icons} onPick={onPick} />
      <Kbd keys={['⌘', 'P']} />
      {current !== ALL_PROJECTS && (
        <button type="button" className="ca-linkbtn ca-quick-foot-all" onMouseDown={(e) => e.preventDefault()} onClick={onAll}>
          Show all projects
        </button>
      )}
    </div>
  );
}

interface FootChipProps {
  look: FootLook;
  /** What runs it, the reply box's account chip; the rest are as its mode's is. */
  agent?: boolean;
  /** Its name is cut where there's no room for the rest. */
  named?: boolean;
  open: boolean;
  title: string;
  icon: ReactNode;
  label: string;
  more?: ReactNode;
  /** It's what it nearly always is, so it's said without asking for a look. */
  quiet?: boolean;
  disabled?: boolean;
  hidden?: boolean;
  onClick: () => void;
  children: ReactNode;
}

/** One thing the foot sets: what it is now, and while it's open the menu that changes it
 *  (`children`). */
function FootChip({ look, agent = false, named = false, open, title, icon, label, more, quiet = false, disabled, hidden, onClick, children }: FootChipProps) {
  if (look === 'reply') {
    return (
      <BoxChip kind={agent ? 'model' : 'mode'} className={cx(named && 'is-named', quiet && 'is-quiet')} open={open} title={keysIn(title)} icon={icon} label={agent ? <span className="ca-account-name">{label}</span> : label} detail={more} disabled={disabled} onClick={onClick}>
        {children}
      </BoxChip>
    );
  }
  return (
    <div className={cx('ca-quick-pick', named && 'is-named', agent && 'ca-quick-agent')} hidden={hidden}>
      <button type="button" data-picker-trigger className={cx('ca-quick-chip', quiet && 'is-quiet')} title={keysIn(title)} disabled={disabled} aria-haspopup="dialog" aria-expanded={open} onClick={onClick}>
        {icon}
        <span>{label}</span>
        {more}
        {!quiet && <Icon name="chevron-down" size={11} />}
      </button>
      {open && children}
    </div>
  );
}

/** The repo chip's tooltip: where a session starts, or the folder that's on its way to the list. */
function repoTitle(lane: Lane | null, adding: { name: string } | null): string {
  if (adding) return `Adding ${adding.name}…`;
  const at = lane?.startsChats ? 'A general chat, in a folder of its own: no repo, no project' : lane && `${lane.repo}, in ${lane.project}`;
  return [at, 'Repo (⌘T) · Project (⌘P)'].filter(Boolean).join('\n');
}

/** For Auto and routing groups, wraps the picked account prefix (`account · `) so tight bars can
 *  leave it out while keeping the model visible; keeps the full text in the DOM. */
function panelAgentDetail(detail: string, autoFor: boolean): ReactNode {
  const sep = autoFor ? detail.indexOf(' · ') : -1;
  if (sep < 0) return detail;
  return (
    <>
      <span className="ca-quick-chip-picked">{detail.slice(0, sep + 3)}</span>
      {detail.slice(sep + 3)}
    </>
  );
}

/** After the account on the agent's chip: its model, its effort, and where it runs when that isn't
 *  the account's own place; nothing where there's none of them to say. */
function agentMore(look: FootLook, chip: QuickBarProps['agentChip'], level: string | null, place: QuickBarProps['destinations'][number] | null, autoFor: boolean): ReactNode {
  if (!chip.detail && !chip.effort && !place) return null;
  const at = place && (
    <span className="ca-quick-chip-place">
      <Icon name={place.place === 'app' ? 'app' : placeIcon(place.place)} size={13} />
      {place.label}
    </span>
  );
  // One line of words, the effort by its level alone (`high`), as a session's is.
  if (look === 'reply') {
    return (
      <>
        {chip.detail}
        {chip.effort && <span className="ca-newsess-effort">{`${chip.detail && ' · '}${level}`}</span>}
        {at}
      </>
    );
  }
  return (
    <>
      {chip.detail && <span className="ca-quick-chip-detail">{panelAgentDetail(chip.detail, autoFor)}</span>}
      {chip.effort && <span className="ca-quick-chip-detail is-effort">{chip.effort}</span>}
      {at}
    </>
  );
}

/** Before the account: whether it's Auto's pick, which is all a reply box's chip says there. */
function agentIcon(look: FootLook, auto: boolean): ReactNode {
  if (auto) return <Icon name="sparkles" size={14} />;
  return look === 'reply' ? null : <Icon name="user" size={14} />;
}

/** The repo menu, whose filter takes a folder's path too on this machine: one being typed is looked
 *  for (`looking`), and on another machine (`elsewhere`) there's none to look in. */
function RepoPicker({ elsewhere, looking, ...menu }: { elsewhere: boolean; looking: boolean } & Pick<ComponentProps<typeof Picker>, 'className' | 'sections' | 'value' | 'onPick' | 'onFilter' | 'onClose' | 'foot'>) {
  return <Picker {...menu} placeholder={elsewhere ? 'Repo, or a worktree by name' : 'Repo, a worktree by name, or a folder’s path'} empty={looking ? 'Looking for it…' : undefined} />;
}

/** The projects (⌘P, the button at the head of the list, or the repo menu's foot, which has it in that menu's place): what the panel
 *  lists, and the repos a session can start in. It's over the
 *  list, which would cut it off, under the button. */
export function ProjectMenu({ look = 'panel', projects, counts, chatShortcut, current, onPick, onClose }: { look?: FootLook; projects: ProjectSummary[]; counts: Record<string, { needs: number; unread: number }>; chatShortcut: string | null | undefined; current: string; onPick: (name: string) => void; onClose: () => void }) {
  return <Picker className={OPENS[look]} sections={projectMenu(projects, counts, chatShortcut)} value={current} placeholder="Project" trigger=".ca-quick-scope" onPick={onPick} onClose={onClose} />;
}

/** The foot's line, as its box lays it out: where it starts at the left and what runs it at the
 *  right, with incognito by what runs it in the quick panel, and in New session's by where it
 *  starts, which leaves the right as a session's is. */
function FootLine({ look, lead, bar, aside, where, agent, incognito, end }: { look: FootLook; lead: ReactNode; bar: RefObject<HTMLDivElement | null>; aside: boolean; where: ReactNode; agent: ReactNode; incognito: ReactNode; end: ReactNode }) {
  if (look === 'reply') {
    return (
      <div ref={bar} className={cx('ca-composer-footrow', aside && 'is-aside')}>
        <div className="ca-composer-tools ca-composer-who">
          {lead}
          {where}
          {incognito}
        </div>
        <div className="ca-composer-buttons">
          {agent}
          {end}
        </div>
      </div>
    );
  }
  return (
    <div ref={bar} className={cx('ca-quick-bar', aside && 'is-aside')}>
      {where}
      <div className="ca-quick-run">
        {agent}
        {incognito}
        {end}
      </div>
    </div>
  );
}

export function QuickBar(props: QuickBarProps) {
  const {
    look,
    lead,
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
    closePicker,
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
    projectMenu: projectsMenu,
    pickProject,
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
    agentChip,
    pickAgentLine,
    pickPlace,
    stepEffort,
    pickEffort,
    keepPlace,
    toDevice,
    setError,
    incognito,
    projectIcons,
    aside,
    end,
    endWords,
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
  // The other projects' repos are a pick away too, so a repo needn't be looked for project by project.
  const { otherRepos, worktrees } = useMemo(() => {
    const own = new Set(repoList.map((r) => r.key));
    const others = allLanes.filter((l) => !l.startsChats && !own.has(repoKey(l)));
    return { otherRepos: repoChoices(others, pinnedWorktrees ?? []), worktrees: [...lanes, ...others] };
  }, [allLanes, lanes, repoList, pinnedWorktrees]);
  const repoMenuSections: PickerSection[] = typingFolder
    ? folderMenu(looked, current, projects, folderTyped, board?.lanes ?? [])
    : repoMenu({ typed: folderTyped, chat: chatLane, folderStart: deviceNow ? null : folderStart(board?.lanes ?? []), repos: repoList, elsewhere: otherRepos, worktrees, current, startsIn: (r) => startsInRepo(r.lanes), icons: projectIcons });
  const repoValue = lane ? (lane.startsChats ? lane.id : `${REPO}${repoKey(lane)}`) : null;

  // The worktree menu: the repo's, its main checkout first, then where new work starts, the ones
  // that hold other work folded away (quick.ts `repoWorktrees`). Listening makes no worktree.
  const inRepo = repoNow ? repoWorktrees(repoNow.lanes, pinnedWorktrees ?? []) : null;
  const worktreeSections: PickerSection[] = inRepo
    ? worktreeMenu(inRepo, inRepo.from && !listen && !appStart?.selected ? newWorktreeOption(newWorktreeDetail(harnessMakesWorktree, placeNow, harness, worktreeName(inRepo.from), codealongMakesWorktree), newWorktreeTitle(harnessMakesWorktree, placeNow, harness, codealongMakesWorktree), !harnessMakesWorktree) : null)
    : [];

  /** Has the panel list the project of a repo or worktree picked in another than it lists: what else
   *  could take a prompt is then that project's. The next open lists the one it did. */
  const goTo = (project: string | undefined) => {
    if (project && !inProject({ project }, current)) pickProject(project, false);
  };

  /** A worktree picked, or a folder typed in the repo menu: added to the project its row says,
   *  then picked once the board has it. */
  const pickWorktree = (id: string) => {
    goTo(worktrees.find((l) => l.id === id)?.project);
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
    const r = id.startsWith(REPO) ? [...repoList, ...otherRepos].find((x) => x.key === id.slice(REPO.length)) : undefined;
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
    goTo(r.project);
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

  // A place that isn't the account's own is said on the chip; its own is in the menu and on hover.
  const usualPlace = destination !== 'app' && !!accountInfo && !!placeNow && keptAt([accountInfo.name], accounts, placeNow);
  const placeSaid = placeShown && destinations.length > 1 && !usualPlace ? placeShown : null;
  const repoSaid = addingNow ? addingNow.name : lane ? (lane.startsChats ? GENERAL_CHAT : lane.repo) : 'No repo';
  const treeSaid = lane && repoNow && !addingNow ? (inNewWorktree ? 'New worktree' : worktreeName(lane)) : null;
  const machineSaid = macs.length > 0 && !listen ? (deviceInfo ? deviceLabel(deviceInfo.name) : 'This machine') : null;
  const bar = useOneLine(look, [repoSaid, treeSaid, machineSaid, !!deviceInfo, autoFor, agentChip.label, agentChip.detail, agentChip.effort, placeSaid?.label, !!incognito, listen, endWords].join('\n'));

  const opens = OPENS[look];
  const icon = (name: string) => <Icon name={name} size={ICON[look]} />;
  const repoIcon = addingNow ? icon('folder-plus') : lane?.startsChats ? icon('message-circle') : <ProjectIcon src={lane && projectIcons.get(lane.project)} size={14} fallback />;

  const where = (
    <>
      <FootChip look={look} named open={picker === 'repo' || picker === 'repo-project'} disabled={(!board || board.loading) && lanes.length === 0}
        title={repoTitle(lane, addingNow)} icon={repoIcon} label={repoSaid} onClick={() => togglePicker(picker === 'repo-project' ? 'repo-project' : 'repo')}>
        {picker === 'repo-project' ? (
          projectsMenu
        ) : (
          <RepoPicker
            className={opens}
            sections={repoMenuSections}
            value={repoValue}
            elsewhere={!!deviceNow}
            looking={typingFolder}
            onPick={pickRepo}
            onFilter={setFolderTyped}
            onClose={closePicker}
            foot={<ProjectFoot current={current} icons={projectIcons} onPick={() => setPicker('repo-project')} onAll={() => pickProject(ALL_PROJECTS)} />}
          />
        )}
      </FootChip>
      {treeSaid && lane && (
        <FootChip
          look={look}
          named
          open={picker === 'worktree'}
          title={`${inNewWorktree ? (appStart?.selected ? appStart.title : newWorktreeTitle(true, placeNow, harness, codealongMakesWorktree)) : tildePath(lane.path)}\nWorktree (⌘B)`}
          icon={icon(inNewWorktree ? 'plus' : 'branch')}
          label={treeSaid}
          onClick={() => togglePicker('worktree')}
        >
          <Picker className={opens} sections={worktreeSections} value={inNewWorktree ? NEW_WORKTREE : lane.id} placeholder="Worktree or branch" onPick={pickInRepo} onClose={closePicker} />
        </FootChip>
      )}
      {machineSaid && (
        <FootChip look={look} named={!!deviceInfo} quiet={!deviceInfo} open={picker === 'device'} title={deviceInfo ? `On ${deviceInfo.name}\nMachine (⌘D)` : 'Machine (⌘D)'} icon={deviceInfo ? <i className={`ca-labeldot is-${deviceInfo.color}`} aria-hidden="true" /> : icon('device-desktop')} label={machineSaid} onClick={() => togglePicker('device')}>
          <Picker className={opens} sections={deviceSections} value={deviceNow ?? HERE} placeholder="Machine" onPick={pickDevice} onClose={closePicker} />
        </FootChip>
      )}
      {listen && <span className="ca-quick-listen-on">Its session starts on the account Settings › Experimental names for meetings.</span>}
    </>
  );
  const agent = (
    <FootChip
      look={look}
      agent
      hidden={listen}
      open={picker === 'agent'}
      title={`${[agentChip.label, agentChip.detail, agentChip.effort].filter(Boolean).join(' · ')}${placeShown ? `, in ${placeShown.label}` : ''}\nAccount, model, effort (⌘L) and where it runs (⌘O)`}
      disabled={accounts.length === 0}
      icon={agentIcon(look, autoFor)}
      label={agentChip.label}
      more={agentMore(look, agentChip, effortShown, placeSaid, autoFor)}
      onClick={() => {
        setStepsPlace(false);
        togglePicker('agent');
      }}
    >
      <Picker className={cx('is-agents', opens)} sections={agentSections} value={agentNow} placeholder="Account or model" onPick={pickAgent} onClose={closePicker} foot={agentFoot} onStep={stepsPlace && destinations.length > 1 ? stepPlace : step} find={findIn} />
    </FootChip>
  );

  return <FootLine look={look} lead={lead} bar={bar} aside={aside} where={where} agent={agent} incognito={incognito && <IncognitoToggle on={incognito.on} onFlip={incognito.onFlip} refocus={refocus} size={look === 'reply' ? 14 : 15} />} end={end} />;
}
