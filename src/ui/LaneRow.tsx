// Rows of the Sessions view: a session's (`AgentRow`), on two lines or one; what's listed under
// it (`SideRow`, `FoldRow`); and, in any list grouped by worktree or repo (Groups.tsx), the
// heading of each worktree or repo (`WorktreeHead`, `RepoHead`, `NoneHead`) and the way to a
// group's rows folded away (`GroupFoldRow`). A worktree's heading
// says on one line everything that belongs to the worktree: its name, where it is (its device,
// repo and branch), whether new work can start there, Jev's read, its app and its PR, and where it
// stands against the default branch.

import { PAUSED_MEANS } from '../bots';
import { REUSE_WORDS } from '../reusable';
import { DeviceBadge, TeammateBadge } from './DeviceBadge';
import { looseEqual, memoRow } from './memoRow';
import { type CSSProperties, type ReactNode } from 'react';
import { absolute, ago, agoPhrase, duration, elapsedShort, middleTruncate, numberText, untilShort } from '../format';
import { branchLabel, foldWords, helperLine, isDone, listedStatus, madeQuiet, rowPrsOf, sideStatus, sideTitle, snoozedApart, startedOf, waitingHelpersWords, waitingOnHelpers, workingSince, worktreeName, type Fold, type Placed, helperAtWork } from '../lanes';
import { startingState, startingTitle } from '../lineage';
import type { TreeLine } from '../treeLines';
import { hasActiveHelpers, hasActiveRuns, hasActiveSides, stripWorkingFor } from '../rowSignal';
import { selectHow, type SelectHow } from '../picks';
import { untilWords } from '../snooze';
import type { HelperCount, RunCount, SideCount } from '../boardLists';
import type { GroupBot, RepoName } from '../groups';
import type { SaidLine } from '../quick';
import type { AgentSeen, BotItem, GitInfo, Label, Lane, Pr, Session, SideGlance, Starting, Suggestions, Todo } from '../types';
import { Chip, cx, Drift, HarnessChip, Icon, MoreChip, PrChip, Rich, Row, SaidText, STATUS_WORD, SessionEmblem, SessionGlyph, SideGlyph, WorktreeChip } from './primitives';
import type { DragProps } from './useRowDrag';
import { CpuColumn, RowCpu } from './CpuBits';
import { DoneAfterChip, FlagChip, InsightChips, LooksFinished } from './InsightBits';
import { PeerChatterChip } from './PeerTalkBits';
import { HelpersCard, type HelperActions } from './HelpersCard';
import { useHoverCard } from './HoverCard';
import { AheadChips } from './RaisedChips';
import { RowEnd } from './RowEnd';
import { useRowPrs } from './SessionPrs';
import { PreviewChip } from './PreviewBits';
import { HostAppChip } from './HostAppBits';
import { IncognitoChip } from './IncognitoBits';
import { ProjectPrefix } from './ProjectSaid';
import { LabelChip, TodoChips } from './TodoBits';
import { cmd } from '../platform';
import { useListening } from '../listening';
import { ListeningChip } from './Listening';
import { scopeWords } from '../orchestrators';
import { useCalm } from './useCalm';

/** `web · billing`: the repo, and the branch when the worktree's name doesn't already say it. */
function laneSub(lane: Lane): { sub: string; branch: string | null } {
  const branch = branchLabel(lane);
  return { branch, sub: branch && branch !== worktreeName(lane) ? `${lane.repo} · ${middleTruncate(branch, 40)}` : lane.repo };
}

/** A worktree on another of your devices, a device that’s away included, or a teammate’s shared from a computer that’s away: its rows are dimmed. */
function away(lane: Lane): boolean {
  return lane.device ? !lane.device.online : !!lane.teammate?.offline;
}

/** Lines added and removed against the default branch, and a dot for uncommitted files. */
function Diff({ git: g }: { git: GitInfo | null }) {
  if (!g || ((g.added ?? 0) === 0 && (g.removed ?? 0) === 0 && g.dirty === 0)) return null;
  return (
    <span className="ca-diff" title={g.added != null ? `Lines added and removed against ${g.base ?? 'the default branch'}, uncommitted changes included` : undefined}>
      {g.added != null && ((g.added ?? 0) > 0 || (g.removed ?? 0) > 0) ? `+${numberText(g.added)} −${numberText(g.removed ?? 0)}` : ''}
      {g.dirty > 0 ? <span title={`${g.dirty} uncommitted files`}> ●</span> : null}
    </span>
  );
}

/** Whether a reusable worktree can take new work, on its heading: Free while it holds none,
 *  Landed once its work merged, else Reusable; its tooltip says what it holds now. Free is green,
 *  as an app that runs is. A worktree kept for one piece of work has none. */
export function ReuseChip({ lane }: { lane: Lane }) {
  if (!lane.reuse) return null;
  const word = lane.reuse === 'free' ? 'Free' : lane.reuse === 'landed' ? 'Landed' : 'Reusable';
  return (
    <Chip className={cx('ca-reusechip', lane.reuse === 'free' && 'is-ready')} title={`Reusable: it takes one piece of work after another. ${REUSE_WORDS[lane.reuse]}`}>
      <Icon name="repeat" size={12} />
      {word}
    </Chip>
  );
}

/** Chevron button in a group heading's left column that collapses or expands its children without
 *  triggering row selection or drag. Non-interactive while searching (`onCollapse` omitted). */
function GroupToggle({ collapsed, label, onCollapse }: { collapsed: boolean; label: string; onCollapse?: () => void }) {
  if (!onCollapse) {
    return (
      <div className="ca-seg ca-seg-glyph" aria-hidden="true">
        <Icon name={collapsed ? 'chevron-right' : 'chevron-down'} size={12} className="ca-grouphead-chevron" />
      </div>
    );
  }
  return (
    <div className="ca-seg ca-seg-glyph">
      <button
        type="button"
        className="ca-quiet is-icon ca-grouphead-toggle"
        aria-expanded={!collapsed}
        aria-label={collapsed ? `Expand ${label}` : `Collapse ${label}`}
        onPointerDown={(e) => e.stopPropagation()}
        onMouseDown={(e) => e.stopPropagation()}
        onClick={(e) => {
          e.stopPropagation();
          onCollapse();
        }}
      >
        <Icon name={collapsed ? 'chevron-right' : 'chevron-down'} size={12} className="ca-grouphead-chevron" />
      </button>
    </div>
  );
}

interface WorktreeHeadProps {
  lane: Lane;
  now: number;
  /** How many rows belong to this group. */
  count: number;
  /** Whether the group's children are hidden. */
  collapsed?: boolean;
  /** Toggles collapsed state; undefined while searching. */
  onCollapse?: () => void;
  /** A row of the list (Sessions), selected and picked as one, with its element id; else a heading
   *  a press on which shows the worktree (PRs, Todo). */
  role: 'option' | 'heading';
  domId?: string;
  selected: boolean;
  /** Picked together with other worktrees (picks.ts). */
  picked: boolean;
  /** A press: alone, or with ⌘ or ⇧ held, picking it with other worktrees. */
  onSelect: (how: SelectHow) => void;
  /** Double-click: opens its most recent session. */
  onOpen: () => void;
  /** Opens one of its places: its app, from its chip. */
  onOpenTarget: (lane: Lane, targetId: string) => void;
  /** Right-click: the worktree's menu. */
  onMenu?: () => void;
  /** Right-click on its PR: the PR's menu. */
  onPrMenu?: () => void;
  /** A click on its PR: shows it in Codealong. */
  onPrShow?: () => void;
  /** A double-click on its PR: opens it on GitHub. */
  onPrOpen?: () => void;
  /** Dragging it to reorder groups, or out of the window to pin to the desktop. */
  drag?: DragProps;
}

/**
 * A worktree heading its rows (sessions, PRs, todos), on one line: chevron toggle, its project
 * prefix, its name, count, where it is (its device, its repo and branch), whether new work
 * can start there, Jev's read, its app and its PR; at the end where it stands against the default
 * branch, lines then commits. Short of room the repo and branch give way first, then the chips
 * from the end. Selected, its panel shows; a double-click opens its most recent session.
 */
function WorktreeHeadView({ lane, now, count, collapsed = false, onCollapse, role, domId, selected, picked, onSelect, onOpen, onOpenTarget, onMenu, onPrMenu, onPrShow, onPrOpen, drag }: WorktreeHeadProps) {
  const { sub, branch } = laneSub(lane);
  const name = worktreeName(lane);
  return (
    <Row
      id={domId}
      role={role}
      level={role === 'heading' ? 4 : undefined}
      selected={selected || picked}
      className={cx('ca-lane', 'ca-grouphead', 'is-worktree-head', `is-${lane.bay}`, collapsed && 'is-collapsed', away(lane) && 'is-away')}
      drag={drag}
      onSelect={(e) => onSelect(selectHow(e))}
      onOpen={(e) => {
        if (!cmd(e) && !e.shiftKey) onOpen();
      }}
      onMenu={onMenu}
    >
      <GroupToggle collapsed={collapsed} label={name} onCollapse={onCollapse} />
      <div className="ca-seg ca-seg-main" title={`${lane.path}. Double-click to open its most recent session.`}>
        <div className="ca-grouphead-line">
          <ProjectPrefix project={lane.project} beside={[lane.repo, name]} withIcon={false} />
          <span className="ca-grouphead-name">{name}</span>
          <span className="ca-grouphead-count">{count}</span>
          {/* Its device stands on its own: what's beside it gives way, and it doesn't. */}
          {lane.device && <DeviceBadge device={lane.device} now={now} />}
          <span className="ca-lane-sub ca-grouphead-sub" title={branch ?? lane.path}>
            {sub}
          </span>
          <span className="ca-chips ca-grouphead-chips">
            <ReuseChip lane={lane} />
            <LooksFinished lane={lane} />
            <PreviewChip preview={lane.preview} now={now} onOpen={() => onOpenTarget(lane, 'l|preview')} inRow bare />
            {lane.pr && <PrChip pr={lane.pr} compact onMenu={onPrMenu} onShow={onPrShow} onOpen={onPrOpen} inRow />}
          </span>
          <span className="ca-grouphead-end">
            <Diff git={lane.git} />
            <Drift git={lane.git} />
          </span>
        </div>
      </div>
    </Row>
  );
}

export const WorktreeHead = memoRow(WorktreeHeadView);

/** A repo heading its rows: chevron toggle, its name, count, and its slug on GitHub where that
 *  says more. Clicking toggles collapse; dragging reorders groups. */
function RepoHeadView({ repo, count, collapsed = false, onCollapse, onMenu, drag }: { repo: RepoName; count: number; collapsed?: boolean; onCollapse?: () => void; onMenu?: () => void; drag?: DragProps }) {
  const { name, slug, project } = repo;
  return (
    <Row role="heading" level={4} className={cx('ca-lane', 'ca-grouphead', 'is-repo-head', collapsed && 'is-collapsed', !!onCollapse && 'is-collapsible')} drag={drag} onClick={onCollapse} onMenu={onMenu}>
      <GroupToggle collapsed={collapsed} label={name} onCollapse={onCollapse} />
      <div className="ca-seg ca-seg-main" title={slug ?? name}>
        <div className="ca-grouphead-line">
          <ProjectPrefix project={project} beside={[name]} withIcon={false} />
          <span className="ca-grouphead-name">{name}</span>
          <span className="ca-grouphead-count">{count}</span>
          {slug && slug !== name && <span className="ca-lane-sub ca-grouphead-sub">{slug}</span>}
        </div>
      </div>
    </Row>
  );
}

export const RepoHead = memoRow(RepoHeadView);

/** A project heading its rows: chevron toggle, its name, and count.
 *  Clicking toggles collapse; dragging reorders groups. */
function ProjectHeadView({ project, count, collapsed = false, onCollapse, drag }: { project: string; count: number; collapsed?: boolean; onCollapse?: () => void; drag?: DragProps }) {
  return (
    <Row role="heading" level={4} className={cx('ca-lane', 'ca-grouphead', 'is-project-head', collapsed && 'is-collapsed', !!onCollapse && 'is-collapsible')} drag={drag} onClick={onCollapse}>
      <GroupToggle collapsed={collapsed} label={project} onCollapse={onCollapse} />
      <div className="ca-seg ca-seg-main" title={project}>
        <div className="ca-grouphead-line">
          <span className="ca-grouphead-name">{project}</span>
          <span className="ca-grouphead-count">{count}</span>
        </div>
      </div>
    </Row>
  );
}

export const ProjectHead = memoRow(ProjectHeadView);

/** A bot heading the schedules that wake it (Schedules grouped by bot): chevron toggle, its name,
 *  and count. Clicking toggles collapse; dragging reorders groups. */
function BotHeadView({ bot, count, collapsed = false, onCollapse, drag }: { bot: GroupBot; count: number; collapsed?: boolean; onCollapse?: () => void; drag?: DragProps }) {
  return (
    <Row role="heading" level={4} className={cx('ca-lane', 'ca-grouphead', 'is-bot-head', collapsed && 'is-collapsed', !!onCollapse && 'is-collapsible')} drag={drag} onClick={onCollapse}>
      <GroupToggle collapsed={collapsed} label={bot.name} onCollapse={onCollapse} />
      <div className="ca-seg ca-seg-main" title={`The bot ${bot.name}`}>
        <div className="ca-grouphead-line">
          <span className="ca-grouphead-name">{bot.name}</span>
          <span className="ca-grouphead-count">{count}</span>
        </div>
      </div>
    </Row>
  );
}

export const BotHead = memoRow(BotHeadView);

/** The heading of rows in no worktree, repo or project, last in the list: what they lack and their
 *  count, collapsible like any other group. */
export function NoneHead({ label, count, collapsed = false, onCollapse }: { label: string; count: number; collapsed?: boolean; onCollapse?: () => void }) {
  return (
    <Row role="heading" level={4} className={cx('ca-lane', 'ca-grouphead', 'is-none-head', collapsed && 'is-collapsed', !!onCollapse && 'is-collapsible')} onClick={onCollapse}>
      <GroupToggle collapsed={collapsed} label={label} onCollapse={onCollapse} />
      <div className="ca-seg ca-seg-main">
        <div className="ca-grouphead-line">
          <span className="ca-grouphead-none">{label}</span>
          <span className="ca-grouphead-count">{count}</span>
        </div>
      </div>
    </Row>
  );
}


/** The end of a group with rows folded away (groups.ts `GROUP_SHOWN`): how many, and a
 *  click lists them all; opened, a click folds them again. Like `FoldRow`, it isn't a row to
 *  select. */
export function GroupFoldRow({ folded, opened, onToggle }: { folded: number; opened: boolean; onToggle: () => void }) {
  return (
    <div className="ca-lane is-item is-agent is-slim is-fold ca-groupfold" role="presentation">
      <div className="ca-seg ca-seg-glyph" aria-hidden="true">
        <Icon name={opened ? 'chevron-up' : 'chevron-down'} size={12} />
      </div>
      <div className="ca-seg ca-seg-main">
        <button type="button" className="ca-linkbtn ca-foldrow-btn" onClick={onToggle}>
          {opened ? 'Show fewer' : `Show ${folded} more`}
        </button>
      </div>
    </div>
  );
}

/**
 * A session's line: its emblem and title first, then a label for what it waits on you for (or at
 * the line's end with the other chips when `flag` is false), then what it's doing or said last,
 * which gives way first when the line is short. A session another worktree has, listed with this
 * one, says what it did here first: made it, or worked in it.
 */
function SessionText({ s, now, flag = true, stripFor = false }: { s: Session; now: number; flag?: boolean; stripFor?: boolean }) {
  // While it works its words change with each thing it does; any others show at once.
  const doing = useCalm(s.detail, s.status === 'working' ? s.key : `${s.key} ${s.status} ${s.detail}`);
  const said = stripFor ? stripWorkingFor(doing) : doing;
  // One with nothing said yet has its title for it.
  const detail = said?.trim() === s.title.trim() ? null : said;
  return (
    <span className="ca-agentline-text">
      <SessionEmblem emblem={s.emblem} of={s.key} />
      <span className="ca-lane-headline ca-agentline-title">
        <Rich text={s.title} now={now} />
      </span>
      {flag && <FlagChip session={s} />}
      {(detail || s.visitor) && (
        <span className="ca-lane-detail ca-agentline-detail">
          {s.visitor && (detail ? `${s.visitor} · ` : s.visitor)}
          {detail && <Rich text={detail} now={now} />}
        </span>
      )}
    </span>
  );
}

interface SessionLinesProps {
  s: Session;
  now: number;
  /** The list is sorted by CPU, which its last column says. */
  byCpu: boolean;
  /** Strip the leading `{for:...}` from detail when the row's age column shows turn duration. */
  stripFor?: boolean;
  /** The device it's on, when that's another: before its chips, so it never folds away with them. */
  device?: ReactNode;
  /** Where it is, first on the second line: its worktree, unless its group's heading says it. */
  where?: ReactNode;
  /** What shows at the second line's end: its worktree's PR and diff. */
  end?: ReactNode;
  todos?: Todo[];
  onShowTodo?: (todo: Todo) => void;
  /** Shows only the sessions with a label: a double-click on its chip. */
  onFilterLabel?: (label: Label) => void;
  /** Opens it where it lives: a double-click on its account's chip. */
  onOpen: () => void;
  /** The helpers its agent started, and whether all of them are listed under it, which
   *  `onToggleHelpers` turns on and off; what their chip's card does with one. */
  helpers?: HelperCount;
  helpersShown?: boolean;
  onToggleHelpers?: () => void;
  helperActions?: HelperActions;
  /** The headless runs its commands started, and whether all of them are listed under it, which
   *  `onToggleRuns` turns on and off. */
  runs?: RunCount;
  runsShown?: boolean;
  onToggleRuns?: () => void;
  /** Its side conversations, and whether all of them are listed under it, which `onToggleSides`
   *  turns on and off; what their chip's card does with one. */
  sides?: SideCount;
  sidesShown?: boolean;
  onToggleSides?: () => void;
  sideActions?: HelperActions;
  /** What a search found it by when that's what was said in it, under the first line. */
  said?: SaidLine;
  /** The copy this session moved to on another account, if it moved and the copy is on the board. */
  movedTo?: Placed;
  /** The bot that started it, when it's a full session of yours a bot started, and showing it. */
  startedBy?: BotItem;
  onShowBot?: (bot: BotItem) => void;
  onShowMoved?: (to: Placed) => void;
}

/**
 * A session on two lines, wherever a list gives it two: what it's about first (its title, what it
 * waits on you for, and what it's doing or said last), then where and why (`where`, its move to
 * the top, snooze, quiet, its agent's seen, todo, labels and Jev's read, then its account), with `end` at the second line's end. A search
 * that found it by what was said puts the line that has the words between them.
 */
function SessionLines({ s, now, byCpu, stripFor = false, device, where, end, todos, onShowTodo, onFilterLabel, onOpen, helpers, helpersShown, onToggleHelpers, helperActions, runs, runsShown, onToggleRuns, sides, sidesShown, onToggleSides, sideActions, said, movedTo, startedBy, onShowBot, onShowMoved }: SessionLinesProps) {
  return (
    <>
      <div className="ca-agentrow-line1">
        <SessionText s={s} now={now} stripFor={stripFor} />
      </div>
      {said && <SaidText said={said} className="ca-agentrow-said" />}
      <div className="ca-lane-line2">
        {device}
        <span className="ca-chips ca-lane-lead ca-agentrow-chips">
          {where}
          <AheadChips of={s} now={now} brief />
          <HostAppChip app={s.hostApp} />
          <IncognitoChip session={s} brief />
          <MovedChip to={movedTo} onShow={onShowMoved} inRow />
          <StartedByChip bot={startedBy} onShow={onShowBot} />
          <HelperChip session={s} />
          <HelpersChip helpers={helpers} now={now} shown={helpersShown} onToggle={onToggleHelpers} actions={helperActions} bot={!!s.bot?.current} />
          <RunsChip runs={runs} shown={runsShown} onToggle={onToggleRuns} actions={helperActions} now={now} />
          <SidesChip sides={sides} shown={sidesShown} unread={!!s.sideAnswer} onToggle={onToggleSides} actions={sideActions} now={now} />
          <PausedChip bot={s.bot} />
          <SnoozeChip until={s.snoozedUntil} now={now} forRoom={s.snoozedForRoom} />
          <DoneChip s={s} now={now} />
          {(!s.orchestrator || s.bot) && <QuietChip quiet={madeQuiet(s)} />}
          <Listens sessionKey={s.key} />
          <AgentSeenChip seen={s.agentSeen} />
          <DoneAfterChip session={s} compact />
          <SuggestedChip suggestions={s.suggestions} />
          <TodoChips todos={todos} onShow={onShowTodo} inRow />
          <SessionLabelChips labels={s.labels} onFilter={onFilterLabel} />
          <InsightChips session={s} />
          <PeerChatterChip session={s} />
          {!byCpu && <RowCpu sessionKey={s.key} className="ca-chip" />}
          <HarnessChip session={s} withStatus={false} onOpen={onOpen} inRow />
        </span>
        {end && <span className="ca-lane-right">{end}</span>}
      </div>
    </>
  );
}

interface AgentRowProps {
  lane: Lane;
  session: Session;
  domId: string;
  now: number;
  /** What its last column says: when it was last active, or what sorts Sessions: when it started, or
   *  what it uses of the CPU. */
  age?: 'active' | 'started' | 'cpu';
  /** On one line: what it's about, then its worktree and PR. */
  slim?: boolean;
  selected: boolean;
  /** A press: alone, or with ⌘ or ⇧ held, picking it with others (picks.ts). */
  onSelect: (how: SelectHow) => void;
  onOpen: () => void;
  pinned?: boolean;
  /** Right-click: the session's menu (open, pin, archive…). */
  onContextMenu?: () => void;
  /** Open PRs associated with this session (direct or via its helpers), shown beside or in place
   *  of `lane.pr`. */
  prs?: readonly Pr[];
  /** Right-click on one of its PRs: the PR's menu (open it, copy its link…). */
  onPrMenu?: (pr: Pr) => void;
  /** A click on one of its PRs: shows it in PRs. */
  onPrShow?: (pr: Pr) => void;
  /** A double-click on one of its PRs: opens it on GitHub. */
  onPrOpen?: (pr: Pr) => void;
  /** Dragging the row (useRowDrag.tsx): among the pinned ones, or out of the window. */
  drag?: DragProps;
  /** Todos the session is linked to. */
  todos?: Todo[];
  onShowTodo?: (todo: Todo) => void;
  /** Shows only the sessions with a label: a double-click on its chip. */
  onFilterLabel?: (label: Label) => void;
  /** The helpers its agent started (boardLists.ts `helperCounts`), and whether all of them are
   *  listed under it, which its chip's double-click turns on and off (`onToggleHelpers`); what
   *  their chip's card does with one. */
  helpers?: HelperCount;
  helpersShown?: boolean;
  onToggleHelpers?: () => void;
  helperActions?: HelperActions;
  /** The headless runs its commands started (boardLists.ts `runCounts`), and whether all of them
   *  are listed under it, which their chip's double-click turns on and off (`onToggleRuns`). */
  runs?: RunCount;
  runsShown?: boolean;
  onToggleRuns?: () => void;
  /** Its side conversations (boardLists.ts `sideCounts`), and whether all of them are listed
   *  under it, which their chip's double-click turns on and off (`onToggleSides`); what their
   *  chip's card does with one. */
  sides?: SideCount;
  sidesShown?: boolean;
  onToggleSides?: () => void;
  sideActions?: HelperActions;
  /** A helper or headless run listed under the session it works for: set in from the left, on
   *  one line. */
  nested?: boolean;
  /** A nested helper in another worktree than its session's, which its row names. */
  elsewhere?: boolean;
  /** Where it is in its family in Sessions, and the thread it draws (treeLines.ts): a nested one
   *  is set in as far as it's deep. */
  tree?: TreeLine;
  /** Listed under its worktree's heading, which says the worktree, its PR and its diff, so the
   *  row doesn't. */
  inWorktree?: boolean;
  /** Listed under its repo's heading, which says the project and repo already, so disposable
   *  worktrees leave out their chip while reusable slots still name themselves. */
  inRepo?: boolean;
  /** What a search found it by when that's what was said in it (boardLists.ts `saidLinesOf`). */
  said?: SaidLine;
  /** The copy this session moved to on another account (lineage.ts `movedTargets`), shown as a
   *  chip that jumps to it. */
  movedTo?: Placed;
  /** The bot that started it, when it's a full session a bot started (lineage.ts `botStarters`),
   *  shown as a chip that shows the bot (`onShowBot`). */
  startedBy?: BotItem;
  onShowBot?: (bot: BotItem) => void;
  onShowMoved?: (to: Placed) => void;
}

/** A session moved to another account (start.rs `move_to`): shows where it went and jumps to it. */
export function MovedChip({ to, onShow, inRow = false }: { to: Placed | null | undefined; onShow?: (to: Placed) => void; inRow?: boolean }) {
  if (!to) return null;
  const t = to.session;
  return (
    <Chip className="ca-movedchip" title={`Moved to “${t.title}” on ${t.account}`} does="show the new session" act={onShow && (() => onShow(to))} inRow={inRow}>
      <Icon name="arrow-up-right" size={12} />
      Moved to {t.account}
    </Chip>
  );
}

/** A snooze's chip: how long until it's back, as short as the age beside it, and the time and
 *  what the snooze keeps it out of (`away`) in its tooltip. A snoozed review's is this too
 *  (PrsView.tsx). */
export function SnoozeChip({ until, now, away = 'off the floating bar', forRoom = false }: { until: number | null | undefined; now: number; away?: string; forRoom?: boolean }) {
  if (until == null) return null;
  // Until its account has room, its time is only the latest: it says so in place of the time.
  const title = forRoom ? `Snoozed until its account has room: ${away} until then, ${untilWords(until, now)} at the latest, then back` : `Snoozed until ${untilWords(until, now)}: ${away} until then, then back`;
  return (
    <Chip className="ca-snoozechip" title={title}>
      <Icon name="moon" size={12} />
      {forRoom ? 'Room' : untilShort(until, now)}
    </Chip>
  );
}

/** A Done session's chip (lanes.ts `isDone`): how long what was made for it is kept, as short as
 *  the age beside it, with until when in its tooltip; past that, why its worktree is still kept.
 *  None once it's Archived, with nothing of it kept. */
export function DoneChip({ s, now }: { s: Pick<Session, 'done' | 'archived'>; now: number }) {
  if (!s.done || !isDone(s, now)) return null;
  const { until, held } = s.done;
  const within = now < until;
  const title = within
    ? `Done: what was made for it is kept until ${untilWords(until, now)}, so it can come back as it was. Then it’s cleaned up and archived`
    : held
      ? `Done: its worktree is kept (${held}). It’s cleaned up and archived once nothing keeps it`
      : 'Done: its worktree goes at the next cleanup, unless something in it would be lost';
  return (
    <Chip className="ca-donechip" title={title}>
      <Icon name="hourglass" size={12} />
      {within ? untilShort(until, now) : 'Kept'}
    </Chip>
  );
}

/** A listening session's chip. It reads which sessions listen itself (listening.ts), so a row
 *  that's otherwise the same isn't drawn again when one starts or stops. */
function Listens({ sessionKey }: { sessionKey: string }) {
  return <ListeningChip listening={useListening(sessionKey)} />;
}

/** A paused bot's chip, on the row of its session now: only you wake it. Its stand-in's row says so
 *  in words (bots.ts `noSessionWords`). */
function PausedChip({ bot }: { bot: Session['bot'] }) {
  if (!bot?.current || !bot.paused) return null;
  return (
    <Chip className="ca-pausedchip" title={`Paused: ${PAUSED_MEANS.charAt(0).toLowerCase()}${PAUSED_MEANS.slice(1)}`}>
      <Icon name="player-pause" size={12} />
      Paused
    </Chip>
  );
}

/** Quiet's chip: the session's turns don't wait on you, and its tooltip says what still does. */
export function QuietChip({ quiet }: { quiet: boolean | undefined }) {
  if (!quiet) return null;
  return (
    <Chip className="ca-quietchip" title="Quiet: its turns don’t wait on you. It does when it needs you: a question, a call to allow, an error">
      <Icon name="bell-off" size={12} title="Quiet" />
    </Chip>
  );
}

/** A turn its own agent marked seen: why it isn't Your turn though you haven't looked, and in its
 *  tooltip what the agent said the turn came to. */
export function AgentSeenChip({ seen }: { seen: AgentSeen | undefined }) {
  if (!seen) return null;
  const why = seen.note ? `: ${seen.note.replace(/\.$/, '')}` : '';
  return (
    <Chip className="ca-agentseenchip" title={`Seen by its agent, which said this turn needs nothing from you${why}. Mark as unread makes it Your turn again`}>
      <Icon name="eye-check" size={12} />
      Seen by agent
    </Chip>
  );
}

/** A helper's or a headless run's chip, where it isn't under the session it works for
 *  (SessionsView.tsx): what it helps, or that it's a run, and in its tooltip why it's out of
 *  your lists. */
export function HelperChip({ session: s, nested }: { session: Session; nested?: boolean }) {
  if (nested) return null;
  if (!s.helper && s.headless) {
    return (
      <Chip className="ca-helperchip" title="A headless run: a script or an agent ran it on a prompt with nobody at it (claude -p, codex exec) and reads what comes back itself, so its turns don’t wait on you. It’s counted on the row of the session whose command ran it; it shows here when it needs you, or when no session here ran it.">
        <Icon name="robot" size={12} />
        Headless
      </Chip>
    );
  }
  if (!s.helper) return null;
  const pr = s.helper.pr?.split('#')[1];
  const [label, title] = pr
    ? [`Review of #${pr}`, s.helper.yours ? `An automatic review of #${pr} you’re talking to: its turns are yours until its next round.` : `An automatic review of #${pr}: its turns are for Codealong to post, not for you, so it's listed on the PR. It shows here when it needs you, or once you write to it.`]
    : ['Helper', 'A helper working for another session or bot: its turns are for that owner, not for you, so it’s listed under it. It shows here when it needs you; use Make it my own to take it over.'];
  return (
    <Chip className="ca-helperchip" title={title}>
      <Icon name="subtask" size={12} />
      {label}
    </Chip>
  );
}

/** A full session a bot started, where it isn't under the bot (Started sessions on their own):
 *  "Started by" and the bot's face (its name where it has none, and in the tooltip), so it reads
 *  as neither a session you started nor a helper out of its place, and a click shows the bot.
 *  Short, as a crowded row drops whole chips from its end. Under the bot, its place says it. */
export function StartedByChip({ bot, onShow, nested }: { bot: BotItem | undefined; onShow?: (bot: BotItem) => void; nested?: boolean }) {
  if (!bot || nested) return null;
  const face = bot.face?.picture || bot.face?.emoji;
  return (
    <Chip
      className="ca-startedbychip"
      title={`Started by ${bot.name}: a full session of yours, listed on its own as any of yours is. A bot’s helpers go under its row; this one doesn’t`}
      does={`show ${bot.name}`}
      act={onShow && (() => onShow(bot))}
      inRow
    >
      Started by
      {face ? <SessionEmblem emblem={bot.face} of={bot.session ?? ''} size={12} /> : ` ${bot.name}`}
    </Chip>
  );
}

/** The chip on a session's row for the headless runs its commands started (boardLists.ts
 *  `runCounts`, an eval's judge calls, say): how many, with the working glyph while any is at
 *  work. They're counted here rather than listed, a row a call. Resting the pointer on it brings
 *  up the helpers' card for them (HelpersCard.tsx, `kind` runs), each to show or open; where
 *  there's no card (`actions`), how many work is in its tooltip. A double-click lists them all
 *  under the row, or none again (`shown`). */
export function RunsChip({ runs: r, shown = false, onToggle, actions, now }: { runs: RunCount | undefined; shown?: boolean; onToggle?: () => void; actions?: HelperActions; now: number }) {
  const card = useHoverCard();
  if (!r || (!shown && !hasActiveRuns(r))) return null;
  const what = r.count === 1 ? 'A headless run' : `${r.count} headless runs`;
  const at = r.working > 0 ? `, ${r.working} at work` : '';
  const how = onToggle ? `\nDouble-click to list ${shown ? 'none of them' : 'them all'} under it.` : '';
  const chip = (
    <Chip className={cx('ca-runschip', shown && 'is-shown')} title={actions ? undefined : `${what} its commands started${at}: claude -p or codex exec, which what ran them reads, so they're counted here rather than listed.${how}`} act={onToggle} inRow>
      <Icon name="robot" size={12} />
      {r.working > 0 && <SessionGlyph s={{ status: 'working' }} size={10} />}
      {r.count === 1 ? '1 run' : `${r.count} runs`}
    </Chip>
  );
  if (!actions) return chip;
  return (
    <span ref={(el) => void (card.anchor.current = el)} className="ca-helperschip-anchor" onMouseEnter={card.show} onMouseLeave={card.hide}>
      {chip}
      {card.open && <HelpersCard card={card} helpers={r} now={now} shown={shown} onToggle={onToggle} actions={actions} kind="runs" />}
    </span>
  );
}

/** The chip on a session's row for its side conversations (boardLists.ts `sideCounts`): shown
 *  while one is answering, has an unread answer, or all of them are expanded (`shown`), its bubble
 *  (`SideGlyph`) saying which. Resting the pointer on it brings up the helpers' card for them
 *  (HelpersCard.tsx, `kind` sides). */
export function SidesChip({ sides: c, shown = false, unread = false, onToggle, actions, now }: { sides: SideCount | undefined; shown?: boolean; unread?: boolean; onToggle?: () => void; actions?: HelperActions; now: number }) {
  const card = useHoverCard();
  if (!c || (!shown && !hasActiveSides(c, unread))) return null;
  const what = c.count === 1 ? 'A side conversation' : `${c.count} side conversations`;
  const at = c.working > 0 ? ', one answering' : '';
  const how = onToggle ? `\nDouble-click to list ${shown ? 'only the one answering' : 'them all'} under it.` : '';
  const chip = (
    <Chip className={cx('ca-sideschip', shown && 'is-shown')} title={actions ? undefined : `${what}${at}: questions about it that a throwaway copy answered, which the session never saw.${how}`} act={onToggle} inRow>
      <SideGlyph status={c.working > 0 ? 'working' : unread ? 'unread' : 'idle'} />
      {c.count}
    </Chip>
  );
  if (!actions) return chip;
  return (
    <span ref={(el) => void (card.anchor.current = el)} className="ca-helperschip-anchor" onMouseEnter={card.show} onMouseLeave={card.hide}>
      {chip}
      {card.open && <HelpersCard card={card} helpers={c} now={now} shown={shown} onToggle={onToggle} actions={actions} kind="sides" />}
    </span>
  );
}

/** How many helpers' glyphs a session's chip draws before it says how many more there are. */
const HELPER_GLYPHS = 3;

/** The chip on a session's row for its helpers (the ones its agent started, and the automatic
 *  reviews of a PR it opened): shown while any helper is active or waiting on you, or while the
 *  user expanded finished ones (`shown`). Finished helpers stay in SessionHeader and the row's
 *  context menu. On a bot's row (`bot`) it stands for its helpers at work too, which its rows
 *  leave out (boardLists.ts `botFamilyListed`). `atWork` draws only the ones at work or waiting on
 *  you, uncounted, for a one-line row: its card has them all. */
export function HelpersChip({ helpers: h, now, shown = false, onToggle, actions, bot = false, atWork = false }: { helpers: HelperCount | undefined; now: number; shown?: boolean; onToggle?: () => void; actions?: HelperActions; bot?: boolean; atWork?: boolean }) {
  const card = useHoverCard();
  if (!h || (!shown && !hasActiveHelpers(h))) return null;
  const drawn = atWork ? h.each.filter((g) => helperAtWork(g)) : h.each;
  const more = atWork ? 0 : h.count - HELPER_GLYPHS;
  const lines = h.each.map((g) => `· ${helperLine(g, now)}`).join('\n');
  const how = onToggle ? `\nDouble-click to list ${shown ? (bot ? 'only the ones waiting on you' : 'only the ones at work or waiting on you') : 'them all'} under it.` : '';
  const chip = (
    <Chip className={cx('ca-helperschip', h.waiting > 0 && 'is-waiting', shown && 'is-shown')} title={actions ? undefined : `${h.count === 1 ? 'Its helper' : `Its ${h.count} helpers`}:\n${lines}${how}`} act={onToggle} inRow>
      <Icon name="subtask" size={12} />
      <span className="ca-helperschip-glyphs">
        {/* A snoozed one is drawn quieter: it's put away till its time (lanes.ts `helperAtWork`). */}
        {drawn.slice(0, HELPER_GLYPHS).map((g) => (snoozedApart(g) ? <span key={g.key} className="ca-helperschip-asleep"><SessionGlyph s={g} size={10} /></span> : <SessionGlyph key={g.key} s={g} size={10} />))}
      </span>
      {more > 0 && `+${more}`}
    </Chip>
  );
  if (!actions) return chip;
  return (
    <span ref={(el) => void (card.anchor.current = el)} className="ca-helperschip-anchor" onMouseEnter={card.show} onMouseLeave={card.hide}>
      {chip}
      {card.open && <HelpersCard card={card} helpers={h} now={now} shown={shown} onToggle={onToggle} actions={actions} kind={bot ? 'botHelpers' : 'helpers'} />}
    </span>
  );
}

/** The labels you put on a session, on its row: unlike the read beside them (InsightChips), they
 *  stay until you take them off. A double-click shows only the sessions with one (`onFilter`). */
function SessionLabelChips({ labels, onFilter }: { labels: Label[] | undefined; onFilter?: (label: Label) => void }) {
  return (
    <>
      {(labels ?? []).map((l) => (
        <LabelChip key={l.id} label={l} title={onFilter ? `Labelled ${l.name}. Double-click to show only “${l.name}”.` : `Labelled ${l.name}`} onClick={onFilter && (() => onFilter(l))} inRow />
      ))}
    </>
  );
}

/** Where a session's row says it is: its worktree, or for an orchestrator, what it keeps watch over.
 *  An orchestrator lives among Codealong's chats, so under All projects its chip says its scope
 *  instead of Elsewhere / Chats. Its device is the row's own badge, which never folds away. */
function PlaceChip({ session: s, lane, short = false, alwaysName = false }: { session: Session; lane: Lane; short?: boolean; alwaysName?: boolean }) {
  const o = s.orchestrator;
  if (!o) return <WorktreeChip lane={lane} short={short} alwaysName={alwaysName} withDevice={false} />;
  const words = scopeWords(o.project);
  return (
    <Chip className="ca-wtchip" title={`The orchestrator for ${words}: it keeps watch over ${o.project ? `${o.project}’s` : 'your projects’'} sessions for you`}>
      <Icon name="compass" size={12} />
      <span className="ca-wtchip-name">{words}</span>
    </Chip>
  );
}

/** A sparkle for the replies another session suggested you send it, which its box shows, in
 *  suggestions' color: its tooltip says who suggested them and what they are. */
export function SuggestedChip({ suggestions: g }: { suggestions: Suggestions | undefined }) {
  const picks = Object.entries(g?.picks ?? {});
  if (!g || (g.replies.length === 0 && picks.length === 0)) return null;
  const cut = (t: string) => (t.length > 80 ? `${t.slice(0, 79)}…` : t);
  const by = g.byTitle ? `Suggested by ${g.byTitle}` : 'Suggested';
  // Replies to send from its box, or choices picked in its question box.
  const title = g.replies.length ? `${by}, to send from its box:\n${g.replies.map((r) => `· ${cut(r)}`).join('\n')}` : `${by}, picked to answer its ${picks.length > 1 ? 'questions' : 'question'} with:\n${picks.map(([q, labels]) => `· ${cut(q)} ${labels.join(', ')}${g.why?.[q] ? ` (${g.why[q]})` : ''}`).join('\n')}`;
  return (
    <Chip className="ca-suggestedchip" title={title}>
      <Icon name="sparkles" size={12} title="Suggested" />
    </Chip>
  );
}

/**
 * One session in the Sessions view. On two lines: what it's about first (its title, what it waits
 * on you for, and what it's doing or said last), then where and why (its worktree, todo and
 * insights, its account, and the worktree's PR and diff). On one line (`slim`): what it's about,
 * then only what would change which one you open next, at the line's end (RowEnd.tsx): its panel
 * has the rest. A helper under the session it works for is on one line either way, and says only
 * what the session's row doesn't: its worktree only when it works in another, and no PR or diff.
 * Under its worktree's heading (`inWorktree`) it leaves those to the heading too. A search that
 * found it by what was said in it adds the line that has the words, under the first.
 */
function AgentRowView({ lane, session: s, domId, now, age, slim = false, selected, onSelect, onOpen, pinned, onContextMenu, prs, onPrMenu, onPrShow, onPrOpen, drag, todos, onShowTodo, onFilterLabel, helpers, helpersShown, onToggleHelpers, helperActions, runs, runsShown, onToggleRuns, sides, sidesShown, onToggleSides, sideActions, nested, elsewhere, tree, inWorktree = false, inRepo = false, said, movedTo, startedBy, onShowBot, onShowMoved }: AgentRowProps) {
  const started = age === 'started';
  const byCpu = age === 'cpu';
  const oneLine = slim || nested;
  // Where it works, said where neither its session's row nor its heading says it: under a repo's
  // heading, main checkouts and disposable worktrees don't repeat the repo, while non-main
  // reusable slots still name themselves.
  const where = nested ? !!elsewhere : !inWorktree && (!inRepo || (!!lane.reuse && lane.origin !== 'main') || !!lane.device || !!s.orchestrator || !!s.bot);
  const runSince = !started && !byCpu && listedStatus(s) === 'working' ? workingSince(s) : null;
  const shownPrs = nested ? [] : rowPrsOf(lane, prs, inWorktree);
  // One line has them at its end, the one that needs something first (SessionPrs.tsx).
  const rowPrs = useRowPrs(shownPrs);
  const leadPr = shownPrs[0];
  const morePrs = shownPrs.slice(1);
  const prChip = leadPr && (
    <PrChip
      pr={leadPr}
      compact
      onMenu={onPrMenu && (() => onPrMenu(leadPr))}
      onShow={onPrShow && (() => onPrShow(leadPr))}
      onOpen={onPrOpen && (() => onPrOpen(leadPr))}
      inRow
    />
  );
  const pr = leadPr && (
    morePrs.length > 0 ? (
      <span className="ca-row-prs">
        {prChip}
        <MoreChip names={morePrs.map((p) => `#${p.number} ${p.title}`)} />
      </span>
    ) : (
      prChip
    )
  );
  // Another device's session says so outside its chips, which fold away when the row is short of
  // room; under its worktree's heading, or its session's row for a helper, that says it already.
  // A teammate's says whose it is the same way.
  const device = !nested && !inWorktree && (lane.device ? <DeviceBadge device={lane.device} now={now} /> : lane.teammate ? <TeammateBadge teammate={lane.teammate} /> : null);
  return (
    <Row
      id={domId}
      selected={selected}
      className={cx('ca-lane', 'is-item', 'is-agent', oneLine && 'is-slim', `is-${s.status === 'error' ? 'needs' : s.status}`, s.snoozedUntil != null && 'is-snoozed', pinned && 'is-pinned', away(lane) && 'is-away', nested && 'is-nested', tree && 'is-tree')}
      style={treeStyle(tree)}
      drag={drag}
      // ⌘ adds it to the ones picked or leaves it out, ⇧ picks the rows up to it.
      onSelect={(e) => onSelect(selectHow(e))}
      onOpen={(e) => {
        if (!cmd(e) && !e.shiftKey) onOpen();
      }}
      onMenu={onContextMenu}
    >
      {/* One line leaves the account out: the status says it when pointed at. */}
      <div className="ca-seg ca-seg-glyph" title={oneLine ? `${waitingOnHelpers(s) ? waitingHelpersWords(s.waitingHelpers!) : STATUS_WORD[s.status]} · ${s.account}` : undefined}>
        <TreeLines tree={tree} />
        <SessionGlyph s={s} done={isDone(s, now)} />
      </div>
      {oneLine ? (
        <div className="ca-seg ca-seg-main">
          <div className="ca-agentrow-line1">
            <SessionText s={s} now={now} flag={false} stripFor={runSince != null} />
            <RowEnd
              s={s}
              lane={lane}
              now={now}
              prs={rowPrs}
              prActs={{ onMenu: onPrMenu, onShow: onPrShow, onOpen: onPrOpen }}
              place={inWorktree || inRepo ? 'none' : where ? 'said' : 'room'}
              onFilterLabel={onFilterLabel}
              byCpu={byCpu}
            >
              {!nested && <IncognitoChip session={s} brief />}
              <MovedChip to={movedTo} onShow={onShowMoved} inRow />
              <HelperChip session={s} nested={nested} />
              <Listens sessionKey={s.key} />
              <DoneAfterChip session={s} compact />
              <PeerChatterChip session={s} />
              {!nested && !inWorktree && lane.teammate && <TeammateBadge teammate={lane.teammate} />}
              <HelpersChip helpers={helpers} now={now} shown={helpersShown} onToggle={onToggleHelpers} actions={helperActions} bot={!!s.bot?.current} atWork />
              <RunsChip runs={runs} shown={runsShown} onToggle={onToggleRuns} actions={helperActions} now={now} />
              <SidesChip sides={sides} shown={sidesShown} unread={!!s.sideAnswer} onToggle={onToggleSides} actions={sideActions} now={now} />
              <PausedChip bot={s.bot} />
              <SnoozeChip until={s.snoozedUntil} now={now} forRoom={s.snoozedForRoom} />
              <DoneChip s={s} now={now} />
            </RowEnd>
          </div>
          {said && <SaidText said={said} className="ca-agentrow-said" />}
        </div>
      ) : (
        <div className="ca-seg ca-seg-main">
          <SessionLines
            s={s}
            now={now}
            byCpu={byCpu}
            stripFor={runSince != null}
            device={device}
            where={where && <PlaceChip session={s} lane={lane} />}
            end={
              (pr || (!inWorktree && lane.git)) && (
                <>
                  {pr}
                  {!inWorktree && <Diff git={lane.git} />}
                </>
              )
            }
            todos={todos}
            onShowTodo={onShowTodo}
            onFilterLabel={onFilterLabel}
            onOpen={onOpen}
            helpers={helpers}
            helpersShown={helpersShown}
            onToggleHelpers={onToggleHelpers}
            helperActions={helperActions}
            runs={runs}
            runsShown={runsShown}
            onToggleRuns={onToggleRuns}
            sides={sides}
            sidesShown={sidesShown}
            onToggleSides={onToggleSides}
            sideActions={sideActions}
            said={said}
            movedTo={movedTo}
            startedBy={nested ? undefined : startedBy}
            onShowBot={onShowBot}
            onShowMoved={onShowMoved}
          />
        </div>
      )}
      <div
        className="ca-seg ca-seg-age"
        title={
          byCpu ? undefined : started
            ? `Started ${absolute(startedOf(s))}, which sets its place in the list. Last active ${agoPhrase(s.lastActivity, now)}.`
            : runSince != null
              ? `Working for ${duration(runSince, now)}. Last active ${agoPhrase(s.lastActivity, now)}.`
              : `Last active ${absolute(s.lastActivity)}. You last sent it a prompt ${agoPhrase(s.lastPromptAt, now)}, which sets its place in the list.`
        }
      >
        {byCpu ? <CpuColumn sessionKey={s.key} /> : started ? ago(startedOf(s), now) : runSince != null ? elapsedShort(runSince, now) : ago(s.lastActivity, now)}
      </div>
    </Row>
  );
}

/** Whether two copies of a lane show the same things on an `AgentRow`: everything it reads, without
 *  `lane.sessions` or session-derived fields (`headline`, `lastActivity`…), so one session changing
 *  in a busy worktree skips re-rendering its siblings. */
export function sameAgentLane(a: Lane, b: Lane): boolean {
  if (a === b) return true;
  return (
    a.id === b.id &&
    a.path === b.path &&
    a.project === b.project &&
    a.repo === b.repo &&
    a.callsign === b.callsign &&
    a.branch === b.branch &&
    a.detached === b.detached &&
    a.origin === b.origin &&
    a.reuse === b.reuse &&
    looseEqual(a.device, b.device, 2) &&
    looseEqual(a.teammate, b.teammate, 2) &&
    looseEqual(a.pr, b.pr, 3) &&
    looseEqual(a.git, b.git, 2)
  );
}

export const AgentRow = memoRow(AgentRowView, [], 4, { lane: sameAgentLane });

interface SideRowProps {
  /** The session it's about. */
  sessionKey: string;
  side: SideGlance;
  now: number;
  /** Shows it: its session selected, and it above the session's box. */
  onShow: (sessionKey: string, side: SideGlance) => void;
  tree?: TreeLine;
}

/** A side conversation listed under its session (lanes.ts `sidesListed`), as a helper is: on
 *  one line, its status in a bubble where a helper has a ring (`SideGlyph`), what it was first
 *  asked and how many questions it's had, and when it was last asked. It's no session of its own, so a press shows it above its
 *  session's box, its session selected; it has no menu and isn't picked or dragged. */
function SideRowView({ sessionKey, side: g, now, onShow, tree }: SideRowProps) {
  const asked = g.asked === 1 ? '1 question' : `${g.asked} questions`;
  return (
    <Row
      label={`On the side: ${sideTitle(g)}`}
      className={cx('ca-lane', 'is-item', 'is-agent', 'is-slim', 'is-nested', 'is-side', g.running ? 'is-working' : 'is-idle', tree && 'is-tree')}
      style={treeStyle(tree)}
      onSelect={(e) => {
        if (!cmd(e) && !e.shiftKey) onShow(sessionKey, g);
      }}
    >
      <div className="ca-seg ca-seg-glyph" title={g.running ? 'Answering' : 'Answered'}>
        <TreeLines tree={tree} />
        <SideGlyph status={sideStatus(g)} />
      </div>
      <div className="ca-seg ca-seg-main">
        <div className="ca-agentrow-line1" title={`On the side: ${g.question}\nA throwaway copy of the session's conversation ${g.running ? 'is answering' : 'answered'}; the session never sees it. Click to show it above the session's box.`}>
          <span className="ca-agentline-title">{sideTitle(g)}</span>
          <span className="ca-sideline-meta">{g.running ? `answering · ${asked}` : asked}</span>
        </div>
      </div>
      <div className="ca-seg ca-seg-age" title={`Last asked ${absolute(g.lastAt)}`}>
        {ago(g.lastAt, now)}
      </div>
    </Row>
  );
}

export const SideRow = memoRow(SideRowView);

interface StartingListRowProps {
  starting: Starting;
  now: number;
  selected: boolean;
  onShow: (starting: Starting) => void;
  onContextMenu?: (starting: Starting) => void;
  tree?: TreeLine;
}

/** A start whose session isn't here yet (`Board.starting`), listed nested under the session that
 *  started it, as its helpers are: its status (starting, or waiting in its terminal), its title
 *  from how its prompt opens, and how long since it started. A click shows its panel
 *  (`StartingPanel.tsx`) to answer its prompt, show its tab or mark it done. */
function StartingListRowView({ starting: s, now, selected, onShow, onContextMenu, tree }: StartingListRowProps) {
  const state = startingState(s);
  const who = `${s.harness} on ${s.account}`;
  const where = s.terminal ? `in ${s.terminal}, in ${s.place}` : `in ${s.place}`;
  const title = `${s.helper ? 'Its helper' : 'Started'}: ${startingTitle(s)}\n${who} ${s.stuck ? 'waits' : 'is starting'} ${where}. Click to show it.`;
  return (
    <Row
      label={`${s.helper ? 'Its helper' : 'Started'}: ${startingTitle(s)}`}
      selected={selected}
      className={cx('ca-lane', 'is-item', 'is-agent', 'is-slim', 'is-nested', 'is-starting', s.stuck ? 'is-needs' : 'is-working', s.stuck && 'is-stuck', tree && 'is-tree')}
      style={treeStyle(tree)}
      onSelect={(e) => {
        if (!cmd(e) && !e.shiftKey) onShow(s);
      }}
      onMenu={onContextMenu && (() => onContextMenu(s))}
    >
      <div className="ca-seg ca-seg-glyph" title={state}>
        <TreeLines tree={tree} />
        <SessionGlyph s={{ status: s.stuck ? 'needs' : 'working' }} />
      </div>
      <div className="ca-seg ca-seg-main">
        <div className="ca-agentrow-line1" title={title}>
          <span className="ca-agentline-title">{startingTitle(s)}</span>
          <span className="ca-startingline-state">{state}</span>
        </div>
      </div>
      <div className="ca-seg ca-seg-age" title={`Started ${absolute(s.at)}`}>
        {ago(s.at, now)}
      </div>
    </Row>
  );
}

export const StartingListRow = memoRow(StartingListRowView);

/** The end of what's listed under a session where you asked to see every one of a kind (`Fold`,
 *  lanes.ts `foldsOf`): a click lists only the ones at work again, as the kind's chip's
 *  double-click does, so the way back is in sight while it would take any away. `head` is
 *  whether it's for the session at the family's head, which needs no name. */
export function FoldRow({ fold, head, onFold, tree }: { fold: Fold; head: boolean; onFold: (fold: Fold) => void; tree?: TreeLine }) {
  return (
    <div className={cx('ca-lane', 'is-item', 'is-agent', 'is-slim', 'is-nested', 'is-fold', tree && 'is-tree')} style={treeStyle(tree)} role="presentation">
      <div className="ca-seg ca-seg-glyph" aria-hidden="true">
        <TreeLines tree={tree} />
        <Icon name="chevron-up" size={12} />
      </div>
      <div className="ca-seg ca-seg-main">
        <button type="button" className="ca-linkbtn ca-foldrow-btn" onClick={() => onFold(fold)}>
          {foldWords(fold, head)}
        </button>
      </div>
    </div>
  );
}

/** How far in a nested row of a family is set (`--tree-depth`, LaneRow.css): one level a
 *  session it's under. */
function treeStyle(tree: TreeLine | undefined): CSSProperties | undefined {
  return tree && tree.depth > 0 ? ({ '--tree-depth': tree.depth } as CSSProperties) : undefined;
}

/** The thread a row of a family draws in its status column (treeLines.ts): each level's that
 *  goes on past it, the turn into its glyph from the level above, and, when a row of its own
 *  follows, its own level's from under its glyph. */
function TreeLines({ tree }: { tree?: TreeLine }) {
  if (!tree) return null;
  const at = (level: number) => ({ '--tree-level': level }) as CSSProperties;
  return (
    <>
      {tree.past.map((level) => (
        <span key={level} className="ca-treeline" style={at(level)} aria-hidden="true" />
      ))}
      {tree.depth > 0 && <span className="ca-treeline is-turn" style={at(tree.depth - 1)} aria-hidden="true" />}
      {tree.opens && <span className="ca-treeline is-down" style={at(tree.depth)} aria-hidden="true" />}
    </>
  );
}
