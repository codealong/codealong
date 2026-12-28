// The sidebar: the places the window shows. The views, with the boards and dashboards pinned
// under Board and Dashboards (all of them while that view shows), the bots, and Team's channels and
// people, then your machines and whether each is online (SideMachines.tsx), above Settings,
// Analytics, the link to Codealong on GitHub and the theme switch at its foot.
// What narrows a view (its devices, how recent, statuses, agents, repos, labels, people) and the
// views you saved are in its View menu (ListBar.tsx `ViewMenu`, ViewFilters.tsx), with the
// filters on as chips beside it (`FilterChips`). Collapsed, it's a rail of the views' icons, the
// bots' and people's faces, and your other machines. Going anywhere from it leaves a bot's
// settings, the page in the view's place (botDialog.ts). The project stays in the switcher at top
// left.

import { Fragment, type ReactNode } from 'react';
import type { SideDashboards } from '../dashboards/useDashboardsView';
import { cx, Icon, NavItem } from './primitives';
import { isBotPage, leaveBotPage, useBotDialog } from '../botDialog';
import { SideBots, type SideBotsProps } from './SideBots';
import { SideMachines, type SideMachinesProps } from './SideMachines';
import { TeamNav, useTeamBadge, useTeamFaces, useTeamOverview, useTeamRowLit, useTeamTodosShown } from './ProjectTeam';
import { viewLit } from '../sideLists';
import { SidebarUpdate } from './Updates';
import { joinKeys, keysIn, platform } from '../platform';

export interface SideView {
  id: string;
  label: string;
  icon: string;
  count: number | string;
  /** What asks for you there (PRs waiting on your review), in a solid badge. */
  badge?: number;
  badgeTitle?: string;
  /** The keys that go to it (`mainKeys.ts` `VIEW_CHORDS`), one sign at a time: ⇧ ⌘ S. */
  kbd?: string[];
}

/** A board of the project's, under the Board view (boards/model.ts). */
export interface SideBoard {
  id: string;
  name: string;
  /** Its project, when it isn't the one shown: under All projects, every project's boards are listed. */
  project?: string;
  /** What it takes in, in words. */
  title: string;
  /** Its count, while the Board view shows it. */
  count?: number | string;
  /** The keys that go to it: the Board view's, while it's the board that view shows. */
  kbd?: string[];
}

/** The Board view, and the project's boards under it: every one while it shows (sideLists.ts
 *  `sideBoardsOf`), else the ones pinned to the sidebar, and New board while it shows. */
function SideBoardsList({ v, p }: { v: SideView; p: SidebarProps }) {
  // The project's boards go under the Board view, which is one of them, or none while there are none.
  return (
    <Fragment>
      {/* The Board view's keys go to the board it shows: they're said beside that one, or beside
          the view while that one isn't listed (it isn't pinned, and another view shows). */}
      <NavItem
        icon={v.icon}
        label={v.label}
        count={v.count === '' || p.loading ? undefined : (v.count as number)}
        kbd={p.boards.some((b) => b.id === p.board) ? undefined : v.kbd}
        active={p.view === 'board' && p.board === null}
        title={keysIn('⌃Tab goes to the next view')}
        onClick={() => p.onBoard(null)}
        onContextMenu={() => p.onBoardMenu(null)}
      />
      {p.boards.map((b) => (
        <NavItem
          key={b.id}
          className="ca-side-subboard"
          label={b.name}
          note={b.project}
          count={b.count === '' || b.count == null || p.loading ? undefined : (b.count as number)}
          kbd={b.kbd}
          active={p.view === 'board' && p.board === b.id}
          title={`${b.title}. Right-click for its settings`}
          onClick={() => p.onBoard(b.id)}
          onContextMenu={() => p.onBoardMenu(b.id)}
        />
      ))}
      {p.view === 'board' && (
        <button type="button" className="ca-nav ca-side-subboard ca-side-newboard" onClick={p.onNewBoard}>
          <Icon name="plus" size={12} />
          <span className="ca-nav-label">New board</span>
        </button>
      )}
    </Fragment>
  );
}

/** The Dashboards view, and the project's dashboards under it, as boards are under Board: each
 *  with how many of its items are flagged for you, and saying when sections of it are out of date. */
function SideDashboardsList({ v, d, active, loading }: { v: SideView; d: SideDashboards; active: boolean; loading: boolean }) {
  return (
    <Fragment>
      <NavItem icon={v.icon} label={v.label} count={loading ? undefined : d.count} badge={d.flagged || undefined} badgeTitle={`${d.flagged} flagged for you`} active={active && d.shown === null} title={keysIn('⌃Tab goes to the next view')} onClick={() => d.onPick(null)} onContextMenu={() => d.onMenu(null)} />
      {d.items.map((x) => (
        <NavItem
          key={x.id}
          className="ca-side-subboard"
          label={x.name}
          note={x.note}
          badge={x.flagged || undefined}
          badgeTitle={`${x.flagged} flagged for you`}
          active={active && d.shown === x.id}
          title={`${x.name}${x.stale ? `: ${x.stale} section${x.stale === 1 ? '' : 's'} out of date` : ''}. Right-click for its menu`}
          onClick={() => d.onPick(x.id)}
          onContextMenu={() => d.onMenu(x.id)}
        />
      ))}
      {active && (
        <button type="button" className="ca-nav ca-side-subboard ca-side-newboard" onClick={d.onNew}>
          <Icon name="plus" size={12} />
          <span className="ca-nav-label">New dashboard</span>
        </button>
      )}
    </Fragment>
  );
}

interface SidebarProps {
  collapsed: boolean;
  now: number;
  views: SideView[];
  view: string;
  onView: (id: string) => void;
  /** The project's boards, listed under the Board view, and the one it shows: null while the
   *  project has none, when the view says how to make one. */
  boards: SideBoard[];
  board: string | null;
  /** Shows a board, or null for the Board view as it was last shown. */
  onBoard: (id: string | null) => void;
  /** A board's menu, or null for the Board view's. */
  onBoardMenu: (id: string | null) => void;
  onNewBoard: () => void;
  /** The project's dashboards, under the Dashboards view while dashboards are on. */
  dashboards?: SideDashboards | null;
  /** Every bot, and what's done to one (SideBots.tsx). */
  bots: SideBotsProps;
  /** This machine and the ones linked with it. */
  machines: SideMachinesProps;
  /** How many sessions need you, for the Sessions icon on the rail. */
  needs: number;
  onSettings: () => void;
  /** Opens the Analytics window (UsageDialog.tsx), from the rail; the open sidebar's foot has it. */
  onAnalytics: () => void;
  /** Opens Codealong's repo on GitHub, from the rail; the open sidebar's foot has it. */
  onGitHub: () => void;
  /** Settings, Analytics, the GitHub link and the theme switch, at the foot of the open sidebar. */
  foot: ReactNode;
  /** This Mac's board hasn't been read yet: no counts show, since they'd be other devices' alone. */
  loading: boolean;
}

/** What a view's icon on the rail says: its name, its keys, and what the number on it counts. The
 *  one on Sessions is the sessions that need you alone (`needs`), Queue's everything that waits. */
export function railLabel(v: Pick<SideView, 'id' | 'label' | 'kbd' | 'badge' | 'badgeTitle'>, needs: number): string {
  const counts = v.id === 'sessions' ? needs > 0 && `${needs} need${needs === 1 ? 's' : ''} you` : !!v.badge && v.badgeTitle;
  return `${v.label}${v.kbd ? ` (${joinKeys(v.kbd)})` : ''}${counts ? ` · ${counts}` : ''}`;
}

/** What the Analytics buttons at the sidebar's foot and on its rail say. Its key is the View menu's,
 *  which only macOS has (the README's keys for Linux), so it's said only there. */
export function analyticsTitle(): string {
  const what = 'Analytics: what sessions used and cost';
  return platform() === 'mac' ? keysIn(`${what} (⇧⌘U)`) : what;
}

export function Sidebar(props: SidebarProps) {
  const badge = useTeamBadge();
  const views = props.views.map((v) => v.id === 'team' ? { ...v, badge } : v);
  const d = props.dashboards;
  const leaving = <A extends unknown[]>(go: (...a: A) => void) => (...a: A) => {
    go(...a);
    leaveBotPage();
  };
  // No view's row is lit while a bot's settings show in its place: the bot's is.
  const view = isBotPage(useBotDialog()) ? '' : props.view;
  const p = { ...props, views, view, onView: leaving(props.onView), onBoard: leaving(props.onBoard), dashboards: d && { ...d, onPick: leaving(d.onPick) } };
  return props.collapsed ? <Rail {...p} /> : <Open {...p} />;
}

/** Goes to a view from its row or icon. Team's, pressed while Team shows (a channel, a person, or
 *  the team's todos that Todo's switch opens there), goes to Team's own page, its tabs. */
function useGoToView(onView: (id: string) => void, view: string) {
  const overview = useTeamOverview();
  return (id: string) => (id === 'team' && view === 'team' ? overview() : onView(id));
}

function Open(p: SidebarProps) {
  // One row is lit at a time: Team's while it shows, unless a row under it is (sideLists.ts `viewLit`).
  const team = { rowLit: useTeamRowLit(), todos: useTeamTodosShown() };
  const go = useGoToView(p.onView, p.view);
  return (
    <nav className="ca-side" aria-label="Sidebar">
      <div className="ca-side-scroll">
        <div className="ca-label ca-side-label">View</div>
        {p.views.map((v) =>
          v.id === 'dashboards' && p.dashboards ? (
            <SideDashboardsList key={v.id} v={v} d={p.dashboards} active={p.view === 'dashboards'} loading={p.loading} />
          ) : v.id !== 'board' ? (
            <NavItem key={v.id} icon={v.icon} label={v.label} count={v.count === '' || p.loading ? undefined : (v.count as number)} badge={v.badge} badgeTitle={v.badgeTitle} kbd={v.kbd} active={viewLit(v.id, p.view, team)} title={keysIn('⌃Tab goes to the next view')} onClick={() => go(v.id)} />
          ) : (
            <SideBoardsList key={v.id} v={v} p={p} />
          ),
        )}
        <SideBots {...p.bots} />
        <TeamNav />
        <SideMachines {...p.machines} now={p.now} />
      </div>
      <SidebarUpdate />
      {p.foot}
    </nav>
  );
}

function Rail(p: SidebarProps) {
  // The rail has no rows under Team: its icon is lit while Team shows, but for the team's todos.
  const team = { rowLit: false, todos: useTeamTodosShown() };
  const go = useGoToView(p.onView, p.view);
  const faces = useTeamFaces();
  const needs = p.loading ? 0 : p.needs;
  return (
    <nav className="ca-rail" aria-label="Sidebar">
      {p.views.map((v) => (
        <RailButton key={v.id} icon={v.icon} label={railLabel(v, needs)} active={viewLit(v.id, p.view, team)} badge={v.id === 'sessions' ? needs : v.badge} onClick={() => go(v.id)} />
      ))}
      <SideBots {...p.bots} rail />
      {faces.length > 0 && <span className="ca-rail-sep" aria-hidden="true" />}
      {faces.map((f) => (
        <RailButton key={f.key} lead={f.face} label={f.label} active={f.lit} badge={f.unread} onClick={f.open} />
      ))}
      <SideMachines {...p.machines} now={p.now} rail />
      <span className="ca-rail-fill" />
      <SidebarUpdate compact />
      <RailButton icon="chart-bar" label={analyticsTitle()} onClick={p.onAnalytics} />
      <RailButton icon="brand-github" label="Codealong on GitHub" onClick={p.onGitHub} />
      <RailButton icon="settings" label={keysIn('Settings (⌘,)')} onClick={p.onSettings} />
    </nav>
  );
}

/** A button on the rail: a view's icon, or a person's face (`lead`), and what waits there. */
function RailButton({ icon, lead, label, active, badge, tone = 'attn', dot, away, alert, onClick }: { icon?: string; lead?: ReactNode; label: string; active?: boolean; badge?: number; tone?: 'attn' | 'ink'; dot?: string; away?: boolean; alert?: boolean; onClick: () => void }) {
  return (
    <button type="button" className={cx('ca-rail-btn', active && 'is-on', away && 'is-away', alert && 'is-alert')} aria-label={label} title={label} aria-pressed={active} onClick={onClick}>
      {lead ?? (icon && <Icon name={icon} size={18} />)}
      {dot && <i className={`ca-labeldot ca-rail-dot is-${dot}`} aria-hidden="true" />}
      {badge ? <span className={`ca-rail-badge is-${tone}`}>{badge}</span> : null}
    </button>
  );
}
