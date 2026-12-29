// The PRs view: every PR in the project's repos, under tabs for yours, everyone else's and all of
// them (`PrsWhose`), each tab counting the PRs in it that need you. The ones you pinned come first
// in every tab, in your order; then, sorted by status, what needs you, flagged: the reviews asked of
// you (Approve is in the PR's panel and its menu), then your own PRs ready to merge, then your own
// that need work; then the reviews Codealong's agent is still on, which are yours once it's done;
// then the PRs an agent of yours is at work on, Fixing what came of their review and Working on
// the ones not ready for it (`prAgentWork`); then the rest under headings of the tab's own
// (`prSections`), the reviews you snoozed among them, the soonest back first.
// Sorted by when opened (`PR_SORTS`, in the bar over the list), each heading has the newest first;
// with no groups (`PR_GROUPS`), they're one list under no heading. Merged and closed ones fold at
// the end. Each row names its repo (a chip whose
// double-click shows only that repo's PRs), the local worktree and the sessions that worked on
// the PR. Drag a PR up among the pinned ones to pin it there, a pinned one down to the list to
// unpin it, and any out of the window to pin it to the desktop (useRowDrag.tsx). ⌘-click and
// ⇧-click (or ⇧↑ ⇧↓, ⌘A) pick several, to open, approve, snooze, pin or copy together (picks.ts,
// PrPickPanel.tsx). Rows, in the bar over the list, puts each PR on one line (`PR_ROWS`), and Group
// by puts the PRs under the worktrees that hold them or under their repos (groups.ts, Groups.tsx;
// `prPlace`), the ones no worktree here holds under a heading of their own, and Merged & closed
// grouped among themselves.

import { newestFirst } from '../days';
import { absolute, ago, count } from '../format';
import { ALL_ROWS, groupOptions, groupsOf, noneLabel, placeIn, type GroupBy, type Grouped, type ListGroup, type ListGroupBy, type Place, type PlaceBy } from '../groups';
import { selectHow, type SelectHow } from '../picks';
import { helpsAnAgent, listedStatus } from '../lanes';
import { asksYou, heldForAgent, prFlag, prPills, prStand, type PrPrimary } from '../prStatus';
import { prEndWord } from '../rowEnds';
import type { GitInfo, Lane, PrItem, Session } from '../types';
import { WHOSE_WORDS } from '../whose';
import { rowsOptions, Whose, type RowLines } from './ListBar';
import { PinnedSection, type SnoozedPins } from './PinnedSection';
import { PrLabels } from './PrLabels';
import { PrPills } from './PrPills';
import { ProjectSaidHere } from './ProjectSaid';
import { cx, HarnessChip, Icon, MoreChip, PR_ICON, PR_WORD, RepoChip, Row, SectionHeader, WorktreeChip } from './primitives';
import { GroupBlock, useGroupDrag, type GroupActs } from './Groups';
import { SnoozeChip } from './LaneRow';
import { PrBotFace } from './PrBot';
import { EndWords, ProjectTile } from './RowEnd';
import { useRowDrag, type DragProps } from './useRowDrag';
import { cmd } from '../platform';

export interface PrRowItem {
  kind: 'pr';
  key: string;
  pr: PrItem;
  /** The first worktree that holds the PR, if one does. */
  lane: Lane | null;
  /** The sessions that worked on the PR, with the worktrees they're listed under; `viaHelper`
   *  for one listed only through a helper of its own (`PrSession.viaHelper`), here or on the
   *  machine it's on. */
  sessions: { lane: Lane; session: Session; viaHelper?: boolean }[];
  /** The same, as the PR panel shows them: each worktree with its sessions. */
  places: PrPlace[];
  /** Its primary session, the one a nudge tells: this Mac's, else another machine's
   *  (boardLists.ts `prRowOf`). */
  primary: PrPrimary | null;
}

/** A worktree on this Mac that holds a PR, or one on any of your Macs that the PR's sessions
 *  worked in. */
export interface PrPlace {
  lane: Lane;
  /** The worktree holds the PR: the Worktrees view shows the PR on it. */
  holds: boolean;
  sessions: Session[];
}

/** Puts each session under its worktree. Worktrees that hold the PR come first. */
export function prPlaces(holding: Lane[], sessions: { lane: Lane; session: Session }[]): PrPlace[] {
  const places: PrPlace[] = holding.map((lane) => ({ lane, holds: true, sessions: [] }));
  for (const { lane, session } of sessions) {
    let place = places.find((p) => p.lane.id === lane.id);
    if (!place) {
      place = { lane, holds: false, sessions: [] };
      places.push(place);
    }
    place.sessions.push(session);
  }
  return places;
}

/** How a worktree that holds a PR stands against its branch on GitHub. */
export function syncWords(g: GitInfo | null): string | null {
  if (!g) return null;
  const parts = [
    g.ahead > 0 ? count(g.ahead, 'unpushed commit') : null,
    g.behind > 0 ? `${count(g.behind, 'commit')} behind` : null,
    g.dirty > 0 ? count(g.dirty, 'uncommitted file') : null,
  ].filter((p): p is string => p !== null);
  if (parts.length > 0) return parts.join(' · ');
  // Without an upstream, git can't say whether the branch is pushed.
  return g.upstream ? 'pushed · clean' : 'clean';
}

/** How much each PR's row says: its repo, branch, author, sessions and worktree on a second line,
 *  or one line with its repo and standing at the end. */
export const PR_ROWS = rowsOptions('under each PR, its standing, repo, branch, author, sessions, worktree and size', 'each PR with its repo and standing at the end');

/** How the PRs that aren't pinned are ordered. */
export type PrSort = 'status' | 'opened';

/** Whose PRs the view lists: every one, yours, or everyone else's. */
export type PrTab = 'all' | 'mine' | 'others';

export const PR_TABS: readonly PrTab[] = ['mine', 'others', 'all'];

/** What each tab lists first, for its tooltip. */
const PR_TAB_SAYS: Record<PrTab, string> = {
  mine: 'the ones ready to merge or needing work first, then the ones waiting on others, then your drafts',
  others: 'the reviews asked of you first, then the ones Codealong’s agent is reviewing, the ones you snoozed, and the ones that don’t ask for you',
  all: 'what needs you first',
};

/** The view's tabs, in the bar over it: whose PRs it lists, each with how many of them need you.
 *  The list is the picked one's panel, `ca-prtabs-<tab>`. */
export function PrsWhose({ tab, counts, onPick }: { tab: PrTab; counts: Record<PrTab, number>; onPick: (tab: PrTab) => void }) {
  return <Whose of="PRs" who={PR_TABS} says={PR_TAB_SAYS} counts={counts} tabs="ca-prtabs" picked={[tab]} onPick={onPick} />;
}

/** Whether a PR is listed under a tab. */
export function inPrTab(pr: Pick<PrItem, 'mine'>, tab: PrTab): boolean {
  return tab === 'all' || (tab === 'mine') === pr.mine;
}

/** How many PRs under each tab need you (`prMove`), as the tab counts them. */
export function prTabCounts(rows: PrRowItem[]): Record<PrTab, number> {
  const move = rows.filter((r) => prMove(r) !== null);
  return { all: move.length, mine: move.filter((r) => r.pr.mine).length, others: move.filter((r) => !r.pr.mine).length };
}

export const PR_SORTS: { id: PrSort; label: string; icon: string; title: string }[] = [
  { id: 'status', label: 'Status', icon: 'sort-descending-shapes', title: 'Sort by status: what needs you first, then the reviews Codealong’s agent is on, then the rest' },
  { id: 'opened', label: 'Opened', icon: 'sort-descending-numbers', title: 'Sort by when opened: the newest PR first' },
];

/** Whether PRs are grouped, and by what, as the other lists are. */
export type PrGroupBy = ListGroupBy;

/** Group by's buttons over PRs (groups.ts). */
export const PR_GROUPS: { id: PrGroupBy; label: string; icon: string; title: string }[] = groupOptions('PRs', 'what needs you first, under what it needs, then the reviews Codealong’s agent is on, the PRs an agent of yours is at work on, and the rest');

/** What the heading over PRs that no worktree here holds says. */
export const PR_NONE = 'No worktree here';

/** The sessions listed on a PR whose status it takes on (the status filters, Fixing and Working):
 *  as on the board, not one from another worktree, since one agent that made many worktrees would
 *  otherwise put all of their PRs in Working, nor an archived one, nor a teammate's, whose agent
 *  works for them. */
export function prSessionsNow(r: Pick<PrRowItem, 'pr' | 'sessions'>): Session[] {
  return r.sessions.flatMap(({ lane, session, viaHelper }) => {
    if (session.visitor || session.archived || lane.teammate) return [];
    // A parent/bot listed only via a helper isn't working on this PR unless it took over as primary.
    if (viaHelper && !(r.pr.takenOver && r.pr.primary === session.key)) return [];
    return [session];
  });
}

/** What an agent of yours is doing on an open PR, while one of its sessions, here or on another
 *  machine (`prSessionsNow`), is working: Working on it while it isn't ready for review (a draft),
 *  or Fixing it once it's out for review, where what an agent does is answer what came of that
 *  (changes asked for, comments, failing checks, a conflict or a branch behind its base). Not a
 *  session of Codealong's own review of it (`Helper.pr`) while it works for that review, which is
 *  Agent reviewing's; one you're talking to works for you (lanes.ts `helpsAnAgent`). None with no
 *  session working. */
export function prAgentWork(r: Pick<PrRowItem, 'pr' | 'sessions'>): 'fixing' | 'working' | null {
  const reviewing = (s: Session) => !!s.helper?.pr && helpsAnAgent(s);
  if (!prIsOpen(r.pr) || !prSessionsNow(r).some((s) => !reviewing(s) && listedStatus(s) === 'working')) return null;
  return r.pr.state === 'draft' ? 'working' : 'fixing';
}

/** Why a PR is your move in the list (`prFlag`): a review asked of you whatever else is going on,
 *  but not a merge or work of yours while an agent of yours is at work on it (`prAgentWork`),
 *  which that waits on. Its section, its tab's count and whether its group folds it away all go by
 *  this; its row has no mark of it, its icon and its section saying enough (asked 2026-12-20). */
export function prMove(r: Pick<PrRowItem, 'pr' | 'sessions'>): ReturnType<typeof prFlag> {
  const flag = prFlag(r.pr);
  return flag && (asksYou(r.pr) || !prAgentWork(r)) ? flag : null;
}

/** Where a PR goes, grouped: the worktree that holds it, or none here; its repo, by its slug on
 *  GitHub; or its project. */
export function prPlace(r: PrRowItem, by: PlaceBy): Place {
  if (by === 'worktree') return placeIn(r.lane, by);
  if (by === 'project') return r.pr.project ? { key: r.pr.project, lane: null, repo: null, project: r.pr.project } : { key: '', lane: null, repo: null, project: null };
  const slug = r.pr.repoSlug;
  return { key: slug, lane: null, repo: { name: r.pr.repo, slug, project: r.pr.project }, project: null };
}

export interface PrSection {
  id: 'requested' | 'ready' | 'work' | 'agent' | 'fixing' | 'working' | 'mine' | 'others' | 'waiting' | 'drafts' | 'unasked' | 'snoozed' | 'done' | typeof ALL_ROWS;
  label: string;
  rows: PrRowItem[];
}

export function prIsOpen(pr: PrItem): boolean {
  return pr.state !== 'merged' && pr.state !== 'closed';
}

/** Your review is asked for, or a teammate's agent asked you something about it, you haven't
 *  snoozed it, and Codealong's agent isn't still reviewing it: it waits on you now. */
export function waitsOnReview(pr: PrItem): boolean {
  return asksYou(pr) && !pr.snoozedUntil && !heldForAgent(pr) && prIsOpen(pr);
}

/** Your review is asked for, or it's yours and waits on you to merge it (the engine snoozes no
 *  other of yours: board.rs `apply_review_snoozes`), and you snoozed it until a time still to come. */
export function reviewSnoozed(pr: PrItem): pr is PrItem & { snoozedUntil: number } {
  return (asksYou(pr) || pr.mine) && !!pr.snoozedUntil && prIsOpen(pr);
}

/** The section a snoozed PR is out of until its time: a review's, or a merge's. */
export function snoozedFrom(pr: Pick<PrItem, 'reviewRequested' | 'teamAsks'>): string {
  return asksYou(pr) ? 'Review requested' : 'Ready to merge';
}

type Standing = 'requested' | 'ready' | 'work' | 'agent' | 'fixing' | 'working' | 'rest';

/** Where an open PR whose review isn't snoozed stands, sorted by status: by what it needs of you
 *  (`prMove`), a review, a merge or work; asked of you but with Codealong's agent's review to come
 *  first; an agent of yours at work on it (`prAgentWork`); or nothing yet. */
function standing(r: PrRowItem): Standing {
  const { pr } = r;
  const flag = prMove(r);
  if (flag && asksYou(pr)) return 'requested';
  if (flag === 'ready') return 'ready';
  if (flag) return 'work';
  if (pr.reviewRequested && heldForAgent(pr)) return 'agent';
  return prAgentWork(r) ?? 'rest';
}

/** The PRs of a tab (`PrTab`). What needs you comes first, under what it needs:
 *  Review requested (the reviews asked of you), Ready to merge and Needs work (your own PRs that
 *  could be merged now, or whose checks fail, with changes asked for, conflicts or an out-of-date
 *  branch); then Agent reviewing (asked of you, but the agent's review comes first:
 *  `heldForAgent`); then Fixing and Working, the PRs an agent of yours is at work on
 *  (`prAgentWork`), out of the sections above but Review requested, since what they'd ask of you
 *  waits on the agent; then the rest under headings of the tab's own: All under Mine and Others,
 *  Mine under Waiting on others and Drafts, Others under Not asking you, after Snoozed (the
 *  soonest back first) there. By when opened, each heading has the newest first. With `flat` (no
 *  groups, or grouped by place) the open ones are one section under no heading (`ALL_ROWS`): by
 *  status in the headings' order, by when opened the newest first. Either way Merged & closed
 *  (newest first) come last. */
export function prSections(rows: PrRowItem[], sort: PrSort = 'status', tab: PrTab = 'all', flat = false): PrSection[] {
  const listed = rows.filter((r) => inPrTab(r.pr, tab));
  const done = listed.filter((r) => !prIsOpen(r.pr)).sort((a, b) => (b.pr.mergedAt ?? b.pr.closedAt ?? 0) - (a.pr.mergedAt ?? a.pr.closedAt ?? 0));
  const doneSection: PrSection = { id: 'done', label: 'Merged & closed', rows: done };
  const newest = (rs: PrRowItem[]) => newestFirst(rs, (r) => r.pr.createdAt, (r) => r.key);
  const headed = byStanding(listed, tab).map((s) => (sort === 'opened' ? { ...s, rows: newest(s.rows) } : s));
  const open: PrSection[] = flat ? [{ id: ALL_ROWS, label: '', rows: sort === 'opened' ? newest(headed.flatMap((s) => s.rows)) : headed.flatMap((s) => s.rows) }] : headed;
  return [...open, doneSection].filter((s) => s.rows.length > 0);
}

/** The open PRs of a tab under the headings for where they stand (`prSections`), each in the
 *  order sorting by status has them. */
function byStanding(listed: PrRowItem[], tab: PrTab): PrSection[] {
  // Each row's standing once: it reads the PR's sessions.
  const stood = listed.filter((r) => prIsOpen(r.pr) && !reviewSnoozed(r.pr)).map((r) => ({ r, at: standing(r) }));
  const under = (id: Standing) => stood.filter((x) => x.at === id).map((x) => x.r);
  const rest = under('rest');
  const needs: PrSection[] = [
    { id: 'requested', label: 'Review requested', rows: under('requested') },
    { id: 'ready', label: 'Ready to merge', rows: under('ready') },
    { id: 'work', label: 'Needs work', rows: under('work') },
    { id: 'agent', label: 'Agent reviewing', rows: under('agent') },
    { id: 'fixing', label: 'Fixing', rows: under('fixing') },
    { id: 'working', label: 'Working', rows: under('working') },
  ];
  const snoozed: PrSection = {
    id: 'snoozed',
    label: 'Snoozed',
    rows: listed.filter((r) => reviewSnoozed(r.pr)).sort((a, b) => (a.pr.snoozedUntil ?? 0) - (b.pr.snoozedUntil ?? 0) || a.key.localeCompare(b.key)),
  };
  return tab === 'mine'
    ? [...needs, { id: 'waiting', label: 'Waiting on others', rows: rest.filter((r) => r.pr.state !== 'draft') }, { id: 'drafts', label: 'Drafts', rows: rest.filter((r) => r.pr.state === 'draft') }, snoozed]
    : tab === 'others'
      ? [...needs, snoozed, { id: 'unasked', label: 'Not asking you', rows: rest }]
      : [...needs, { id: 'mine', label: WHOSE_WORDS.mine, rows: rest.filter((r) => r.pr.mine) }, { id: 'others', label: WHOSE_WORDS.others, rows: rest.filter((r) => !r.pr.mine) }, snoozed];
}

export function PrGlyph({ pr }: { pr: PrItem }) {
  return (
    <span className={`ca-lane-pricon ca-pr--${pr.state}`}>
      <Icon name={PR_ICON[pr.state]} size={14} stroke={1.75} title={PR_WORD[pr.state]} />
    </span>
  );
}

/** On one line its icon says where it stands too, in color only where that's yours to fix. */
function PrStandGlyph({ pr }: { pr: PrItem }) {
  const st = prStand(pr);
  const tone = !pr.mine && (st.tone === 'alert' || st.tone === 'attn') ? 'plain' : st.tone;
  return (
    <span className={`ca-prglyph is-${tone}`} title={PR_WORD[pr.state]}>
      <Icon name={st.icon} size={14} stroke={1.75} />
    </span>
  );
}

interface PrRowProps {
  item: PrRowItem;
  domId: string;
  now: number;
  /** On one line: its number and title, then whose move it is and its project (rowEnds.ts). */
  slim: boolean;
  /** Sorted by when opened, its age says when it was opened, not when it was last updated. */
  opened: boolean;
  /** A double-click on its repo's chip: only that repo's PRs, by its slug. */
  onShowRepo?: (slug: string) => void;
  selected: boolean;
  /** A press: alone, or with ⌘ or ⇧ held, picking it with others (picks.ts). */
  onSelect: (how: SelectHow) => void;
  onOpen: () => void;
  onOpenSession: (lane: Lane, session: Session) => void;
  onContextMenu: () => void;
  /** Starts a drag of the row; with a `pinIndex`, it's one of the pinned ones. */
  drag?: DragProps;
  /** Under its worktree's or its repo's heading, which says that for it. */
  under?: GroupBy;
  /** The status section it's listed in, whose heading may say what one of its pills would. */
  section?: PrSection['id'];
}

/** A PR in the list: its number, title and labels, then its repo's chip, its standing (pills), its
 *  branch and author, a session that worked on it and its worktree, and its size. On one line
 *  (`slim`): its number and title, then its labels as they fit, and its repo, standing and size at
 *  the line's end. */
function PrRow({ item, domId, now, slim, opened, onShowRepo, selected, onSelect, onOpen, onOpenSession, onContextMenu, drag, under, section }: PrRowProps) {
  const { pr } = item;
  // Under Ready to merge, its Ready to merge pill only said the heading again.
  const omit = section === 'ready' ? 'ready' : undefined;
  const requested = waitsOnReview(pr);
  // One session, named by its title: the PR's primary one, else the first. Two titles side by side
  // leave neither readable on a row's line; the +n names the rest, and the PR panel lists them all.
  const primary = item.primary?.key;
  const sessions = [...item.sessions].sort((a, b) => Number(b.session.key === primary) - Number(a.session.key === primary));
  const shown = sessions.slice(0, 1);
  const repo = under !== 'repo' && <RepoChip repo={pr.repo} slug={pr.repoSlug} project={pr.project} onShowOnly={onShowRepo && (() => onShowRepo(pr.repoSlug))} />;
  const snooze = reviewSnoozed(pr) && <SnoozeChip until={pr.snoozedUntil} now={now} away={`out of ${snoozedFrom(pr)} and off the floating bar`} />;
  const diff = (
    <span className="ca-diff">
      +{pr.additions.toLocaleString('en-US')} −{pr.deletions.toLocaleString('en-US')}
    </span>
  );
  return (
    <Row
      id={domId}
      selected={selected}
      className={cx('ca-lane', 'is-item', 'ca-prrow', slim && 'is-slim', requested && 'is-requested', drag?.pinIndex != null && 'is-pinned', reviewSnoozed(pr) && 'is-snoozed')}
      drag={drag}
      // ⌘ adds it to the ones picked or leaves it out, ⇧ picks the rows up to it.
      onSelect={(e) => onSelect(selectHow(e))}
      onOpen={(e) => {
        if (!cmd(e) && !e.shiftKey) onOpen();
      }}
      onMenu={onContextMenu}
    >
      <div className="ca-seg ca-seg-glyph">
        {slim ? <PrStandGlyph pr={pr} /> : <PrGlyph pr={pr} />}
      </div>
      <div className="ca-seg ca-seg-main">
        <div className="ca-lane-line1">
          <span className="ca-prrow-num">#{pr.number}</span>
          <span className="ca-lane-headline" title={pr.title}>
            {pr.title}
          </span>
          {slim ? (
            <span className="ca-rowend">
              <span className="ca-rowend-words">
                <EndWords word={prEndWord(pr, section)} title={prPills(pr).map((p) => p.title || p.text).join('\n')} />
                {snooze}
              </span>
              <PrBotFace pr={pr} />
              {under !== 'repo' && <ProjectTile project={pr.project} repo={pr.repo} more={[pr.head && `${pr.head}${pr.base ? ` → ${pr.base}` : ''}`]} />}
            </span>
          ) : (
            <PrLabels labels={pr.labels} />
          )}
        </div>
        {!slim && (
          <div className="ca-lane-line2">
            {/* Shows what fits: the agents and the worktree tag drop out whole when there's no
                room (see .ca-prrow-fit), and the PR panel lists them all. */}
            <div className="ca-prrow-fit">
              {/* The branch · author line comes after the repo and the pills, so it's the one
                  that drops out of the lead. */}
              <span className="ca-prrow-lead">
                {repo}
                {snooze}
                <PrPills pr={pr} omit={omit} />
                <span className="ca-prrow-meta" title={`${pr.head}${pr.base ? ` → ${pr.base}` : ''}`}>
                  {pr.head} · {pr.mine ? 'you' : (pr.author ?? 'unknown')}
                </span>
              </span>
              {shown.length > 0 && (
                <span className="ca-prrow-agents">
                  {/* One on another of your Macs, or a teammate's, opens nowhere from here: its row shows it in the panel. */}
                  {shown.map(({ lane, session }) => (
                    <HarnessChip key={session.key} session={session} named whose={lane.teammate?.name} onOpen={session.openTarget ? () => onOpenSession(lane, session) : undefined} inRow />
                  ))}
                  <MoreChip names={sessions.slice(shown.length).map(({ lane, session }) => `${session.title} · ${lane.teammate?.name ?? session.account}`)} />
                </span>
              )}
              {item.lane && item.lane.reuse && item.lane.origin !== 'main' && under !== 'worktree' && (
                <ProjectSaidHere project={repo ? pr.project : null}>
                  <WorktreeChip lane={item.lane} short />
                </ProjectSaidHere>
              )}
            </div>
            <span className="ca-lane-right">
              <PrBotFace pr={pr} />
              {diff}
            </span>
          </div>
        )}
      </div>
      <div className="ca-seg ca-seg-age" title={opened ? `Opened ${absolute(pr.createdAt)}, which sets its place in the list. Updated ${absolute(pr.updatedAt)}.` : `Updated ${absolute(pr.updatedAt)}`}>
        {ago(opened ? pr.createdAt : pr.updatedAt, now)}
      </div>
    </Row>
  );
}

interface PrsViewProps {
  /** The PRs you pinned, in your order; they're left out of the sections. */
  pinned: PrRowItem[];
  /** The pinned ones snoozed out of sight, for the chip on Pinned's heading that lists them. */
  snoozedPins?: SnoozedPins;
  /** The rest under their headings, in `sort`'s order. */
  sections: PrSection[];
  /** The rest grouped instead, when the list is grouped (groups.ts), and what the groups' headings
   *  do. */
  groups?: Grouped<PrSection, PrRowItem> | null;
  groupActs?: GroupActs;
  /** Sorted by when opened, the rows show when each was opened. */
  sort: PrSort;
  /** A double-click on a row's repo chip: only that repo's PRs, by its slug. */
  onShowRepo?: (slug: string) => void;
  /** Two lines a PR, or one. */
  lines: RowLines;
  now: number;
  selectedKey: string | null;
  /** The rows picked together with the selected one, when there are several. */
  picked: ReadonlySet<string>;
  domId: (row: PrRowItem) => string;
  showDone: boolean;
  onToggleDone: () => void;
  /** A row pressed with the primary button, alone or with ⌘ or ⇧. */
  onSelect: (row: PrRowItem, how: SelectHow) => void;
  onOpen: (row: PrRowItem) => void;
  onOpenSession: (lane: Lane, session: Session) => void;
  onContextMenu: (row: PrRowItem) => void;
  /** Puts a PR at insertion point `index` among the pinned ones showing: a pinned one moves
   *  there, another is pinned there. */
  onPlacePinned: (key: string, index: number) => void;
  /** Unpins a PR: its row dragged from the pinned ones down to the list, or out of the window. */
  onUnpin: (key: string) => void;
}

export function PrsView(props: PrsViewProps) {
  const { pinned, snoozedPins, sections, groups, groupActs, sort, onShowRepo, lines, now, selectedKey, picked, domId, showDone, onToggleDone, onSelect, onOpen, onOpenSession, onContextMenu, onPlacePinned, onUnpin } = props;
  const byKey = (key: string) => pinned.find((r) => r.pr.key === key) ?? (groups ? groupsOf(groups).flatMap((g) => g.rows) : sections.flatMap((s) => s.rows)).find((r) => r.pr.key === key);
  const drag = useRowDrag({
    onPlace: onPlacePinned,
    joins: true,
    onLeave: onUnpin,
    desktop: (key) => ({ ref: 'pr', key }),
    label: (key) => {
      const r = byKey(key);
      return r ? `#${r.pr.number} ${r.pr.title}` : '';
    },
  });
  /** A PR's row: `index` is its place among the pinned ones; `under`, the heading it's under, and
   *  `section` the status section, whose heading says what a pill of the row's would again. */
  const row = (r: PrRowItem, index: number | null, under?: GroupBy, section?: PrSection['id']) => (
    <PrRow
      key={r.key}
      item={r}
      domId={domId(r)}
      now={now}
      slim={lines === 'one'}
      opened={sort === 'opened'}
      onShowRepo={onShowRepo}
      selected={r.key === selectedKey || picked.has(r.key)}
      onSelect={(how) => onSelect(r, how)}
      onOpen={() => onOpen(r)}
      onOpenSession={onOpenSession}
      onContextMenu={() => onContextMenu(r)}
      drag={drag.rowProps(r.pr.key, index, pinned.length)}
      under={under}
      section={section}
    />
  );
  // A section folds under its heading as a group does (groupPrefs.ts `sectionFold`), and Merged &
  // closed as it always has: out of sight each launch until you open it. Searching opens the rest.
  const shut = (id: PrSection['id'] | 'pinned') => (id === 'done' ? !showDone : !!groupActs?.sectionFolded?.(id));
  const foldFor = (id: PrSection['id'] | 'pinned') => {
    const fold = groupActs?.onFoldSection;
    return id === 'done' ? onToggleDone : fold && (() => fold(id));
  };
  /** A section's heading, which folds it. */
  const header = (s: { id: PrSection['id']; label: string }, count: number) => <SectionHeader label={s.label} count={count} folded={shut(s.id)} onToggle={foldFor(s.id)} />;
  const allGroups = groups ? groupsOf(groups) : [];
  const groupDrag = useGroupDrag(allGroups, groupActs);
  const reorderCount = groups ? groups.groups.filter((g) => g.key !== '').length : 0;
  /** A group: its collapsible heading and its PRs. A press on a worktree's heading shows the worktree. */
  const group = (g: ListGroup<PrRowItem>, acts: GroupActs, index: number | null, section?: PrSection['id']) => (
    <GroupBlock key={`group:${g.key}`} g={g} acts={acts} now={now} rows={false} drag={index != null ? groupDrag.rowProps(g.key, index, reorderCount) : undefined} none={noneLabel(g.by, PR_NONE)}>
      {g.rows.map((r) => row(r, null, g.key ? g.by : undefined, section))}
    </GroupBlock>
  );
  return (
    <>
      {/* The first pin lands at the top of the list. */}
      {pinned.length === 0 && drag.dropIndex === 0 && <div className="ca-dropline" />}
      {(pinned.length > 0 || snoozedPins) && <PinnedSection items={pinned} row={row} snoozed={snoozedPins} folded={shut('pinned')} onToggle={foldFor('pinned')} />}
      {drag.ghost}
      {groupDrag.ghost}
      {groups && groupActs ? (
        <>
          {groups.groups.map((g, i) => group(g, groupActs, g.key ? i : null))}
          {groups.apart.map((s) => (
            <section key={s.id} className="ca-bayblock">
              {header(s, s.count)}
              {!shut(s.id) && <div className="ca-bay-lanes">{s.groups.map((g) => group(g, groupActs, null, s.id))}</div>}
            </section>
          ))}
        </>
      ) : (
        sections.map((s) => (
          // With no groups, the open ones are one list under no heading, which nothing folds.
          <section key={s.id} className="ca-bayblock">
            {s.id !== ALL_ROWS && header(s, s.rows.length)}
            {(s.id === ALL_ROWS || !shut(s.id)) && <div className="ca-bay-lanes">{s.rows.map((r) => row(r, null, undefined, s.id))}</div>}
          </section>
        ))
      )}
    </>
  );
}
