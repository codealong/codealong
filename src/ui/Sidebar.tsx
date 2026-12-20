// The sidebar: what the window shows and what narrows it. The view, the devices, how recently
// things were active, their statuses, what else the view narrows by (`SideFacetChips`: agents,
// repos, labels, authors) and views you saved, above Settings, Analytics, the link to Codealong on
// GitHub and the theme switch at its foot.
// How Sessions, PRs and Todo are sorted, and how much a row says, is the bar over the list
// (ListBar.tsx `ViewMenu`), which also shows the filters on as chips to take off (`FilterChips`).
// Devices, statuses and facets toggle, any number of each: none picked shows all. Collapsed, as it starts, it's a rail of the views and devices, whose filter button
// carries a badge while a filter narrows the view. The project stays in the switcher at top left.

import { Fragment, useState, type CSSProperties, type ReactNode } from 'react';
import type { FacetId, FacetOption } from '../boardLists';
import type { SideDashboards } from '../dashboards/useDashboardsView';
import type { DeviceFilter } from '../devices';
import { agoPhrase } from '../format';
import type { Filter } from '../lanes';
import type { SavedView } from '../savedViews';
import type { DevicesView, LabelColor, Status } from '../types';
import { cx, Icon, NavItem, PickChip, Seg, StatusGlyph } from './primitives';
import { LabelDot } from './TodoBits';
import { TeamNav, useTeamBadge, useTeamInbox, useTeamRowLit, useTeamTodosShown } from './ProjectTeam';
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

export interface SideAge {
  id: string;
  label: string;
  title: string;
}

export interface SideStatus {
  id: Filter;
  label: string;
  glyph?: Status;
  icon?: string;
  count: number;
  tone?: 'attn' | 'alert';
  title?: string;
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
  onExpand: () => void;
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
  /** Linked devices; the device filter shows only with at least one. */
  devices: DevicesView | null | undefined;
  /** The devices picked: `here` for this one, the others by short id. */
  deviceFilter: DeviceFilter;
  /** Picks a device, or unpicks it. */
  onDevice: (id: string) => void;
  onClearDevices: () => void;
  deviceNeeds: Map<string | null, number>;
  deviceWorking: Map<string | null, number>;
  ages: SideAge[];
  age: string;
  /** Todo and Canvas show everything, whatever its age. */
  ageApplies: boolean;
  onAge: (id: string) => void;
  statuses: SideStatus[];
  filter: readonly Filter[];
  /** Picks a status, or unpicks it. */
  onFilter: (f: Filter) => void;
  onClearFilters: () => void;
  /** What else narrows the view showing (boardLists.ts `facetsIn`): agents, repos, labels. */
  facets: SideFacet[];
  /** Picks one of a facet's options, or unpicks it. */
  onFacet: (id: FacetId, pick: string) => void;
  onClearFacet: (id: FacetId) => void;
  saved: SavedView[];
  /** The saved view the window shows, if it shows one. */
  savedOn: string | null;
  onApplySaved: (v: SavedView) => void;
  onSavedMenu: (v: SavedView) => void;
  /** A name for the view as it is, offered when you save it. */
  suggestion: string;
  onSave: (name: string) => void;
  /** The filters narrowing the view (age, statuses, facets), for the rail's badge and tooltip. */
  filters: string[];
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

/** What the Analytics buttons at the sidebar's foot and on its rail say. Its key is the View menu's,
 *  which only macOS has (the README's keys for Linux), so it's said only there. */
export function analyticsTitle(): string {
  const what = 'Analytics: what sessions used and cost';
  return platform() === 'mac' ? keysIn(`${what} (⇧⌘U)`) : what;
}

export function Sidebar(props: SidebarProps) {
  const badge = useTeamBadge();
  const views = props.views.map((v) => v.id === 'team' ? { ...v, badge } : v);
  return props.collapsed ? <Rail {...props} views={views} /> : <Open {...props} views={views} />;
}

/** Goes to a view from its row or icon. Team from the team's todos, which Todo's switch shows in
 *  Team's page, goes to Team's Inbox: its own row is a way back to its own pages. */
function useGoToView(onView: (id: string) => void, teamTodos: boolean) {
  const inbox = useTeamInbox();
  return (id: string) => (id === 'team' && teamTodos ? inbox() : onView(id));
}

function Open(p: SidebarProps) {
  // One row is lit at a time: Team's while it shows, unless a row under it is (sideLists.ts `viewLit`).
  const team = { rowLit: useTeamRowLit(), todos: useTeamTodosShown() };
  const go = useGoToView(p.onView, team.todos);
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
        {p.view === 'team' ? <TeamNav /> : <ViewFilters {...p} />}
      </div>
      <SidebarUpdate />
      {p.foot}
    </nav>
  );
}

function ViewFilters(p: SidebarProps) {
  const [naming, setNaming] = useState<string | null>(null);
  const showDevices = !!p.devices?.enabled && p.devices.devices.length > 0;
  const save = () => {
    if (naming === null) return;
    p.onSave(naming.trim() || p.suggestion);
    setNaming(null);
  };
  return <>
        {showDevices && p.devices && (
          <>
            <SideLabel label="Devices" onClear={p.deviceFilter.length > 0 ? p.onClearDevices : undefined} />
            <DeviceRow
              lead={<Icon name="device-desktop" size={14} />}
              name={p.devices.me.name || 'This device'}
              sub={p.loading ? 'This machine · reading sessions…' : `This machine · ${p.deviceWorking.get(null) ?? 0} working`}
              needs={p.deviceNeeds.get(null) ?? 0}
              active={p.deviceFilter.includes('here')}
              onClick={() => p.onDevice('here')}
            />
            {p.devices.devices.map((d) => (
              <DeviceRow
                key={d.key}
                lead={<i className={`ca-labeldot ca-side-devdot is-${d.color}`} aria-hidden="true" />}
                name={d.name}
                sub={d.online ? `${p.deviceWorking.get(d.short) ?? 0} working` : d.lastSeen ? `Away · seen ${agoPhrase(d.lastSeen, p.now)}` : 'Away'}
                title={d.online ? `Connected ${d.via === 'iroh' ? 'through iroh' : 'on your tailnet'}` : undefined}
                away={!d.online}
                needs={p.deviceNeeds.get(d.short) ?? 0}
                active={p.deviceFilter.includes(d.short)}
                onClick={() => p.onDevice(d.short)}
              />
            ))}
            {p.devices.phones.map((d) => (
              <DeviceRow
                key={d.key}
                lead={<Icon name="device-mobile" size={14} />}
                name={d.name}
                sub={d.online ? 'Watches' : d.lastSeen ? `Watches · seen ${agoPhrase(d.lastSeen, p.now)}` : 'Watches'}
                title="Phones and tablets watch; they run no sessions of their own"
                away={!d.online}
              />
            ))}
          </>
        )}
        <div className="ca-label ca-side-label">Active in</div>
        <Seg
          className={cx('ca-side-ages', !p.ageApplies && 'is-off')}
          label="Active in"
          title={p.ageApplies ? undefined : 'This view shows everything, whatever its age'}
          options={p.ageApplies ? p.ages : p.ages.map((a) => ({ ...a, title: undefined }))}
          value={p.age}
          disabled={!p.ageApplies}
          onPick={p.onAge}
        />
        <SideLabel label="Status" onClear={p.filter.length > 0 ? p.onClearFilters : undefined} />
        <div className="ca-side-chips">
          {p.statuses.map((s) => (
            <PickChip key={s.id} on={p.filter.includes(s.id)} title={s.title} onPick={() => p.onFilter(s.id)}>
              {s.glyph ? <StatusGlyph status={s.glyph} size={9} title="" /> : s.icon ? <Icon name={s.icon} size={12} /> : null}
              <span>{s.label}</span>
              {!p.loading && <span className={cx('ca-side-chip-count', s.tone && s.count > 0 && `is-${s.tone}`)}>{s.count}</span>}
            </PickChip>
          ))}
        </div>
        {p.facets.map((f) => (
          <SideFacetChips key={f.id} facet={f} loading={p.loading} onPick={(pick) => p.onFacet(f.id, pick)} onClear={() => p.onClearFacet(f.id)} />
        ))}
        <div className="ca-label ca-side-label">Saved views</div>
        {p.saved.map((v) => (
          <NavItem key={v.id} icon="star" label={v.name} active={p.savedOn === v.id} title="Right-click to update or delete it" onClick={() => p.onApplySaved(v)} onContextMenu={() => p.onSavedMenu(v)} />
        ))}
        {naming !== null ? (
          <input
            className="ca-side-name"
            autoFocus
            value={naming}
            placeholder={p.suggestion}
            aria-label="Name this view"
            spellCheck={false}
            onChange={(e) => setNaming(e.target.value)}
            onBlur={() => setNaming(null)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                save();
              } else if (e.key === 'Escape') {
                e.preventDefault();
                setNaming(null);
              }
            }}
          />
        ) : (
          p.savedOn === null && (
            <button type="button" className="ca-nav ca-side-save" onClick={() => setNaming(p.suggestion)}>
              <Icon name="plus" size={14} />
              <span className="ca-nav-label">Save this view</span>
            </button>
          )
        )}
  </>;
}

export interface SideFacet {
  id: FacetId;
  label: string;
  options: FacetOption[];
  picked: readonly string[];
}

/** How many of a facet's options show before "more": the rest are a click away. */
const FACET_SHOWN = 8;

/** A facet's options as the statuses are, toggles with counts, each with what marks it: a repo's
 *  book, a label's dot in its color, an author's head. A long list shows its first few, the picked ones always. */
function SideFacetChips({ facet: f, loading, onPick, onClear }: { facet: SideFacet; loading: boolean; onPick: (pick: string) => void; onClear: () => void }) {
  const [all, setAll] = useState(false);
  if (f.options.length === 0) return null;
  const shown = all ? f.options : f.options.filter((o, i) => i < FACET_SHOWN || f.picked.includes(o.id));
  const more = f.options.length - shown.length;
  return (
    <>
      <SideLabel label={f.label} onClear={f.picked.length > 0 ? onClear : undefined} />
      <div className="ca-side-chips">
        {shown.map((o) => {
          const on = f.picked.includes(o.id);
          return (
            <PickChip key={o.id} on={on} title={o.title} onPick={() => onPick(o.id)}>
              {f.id === 'repos' && <Icon name="book" size={12} />}
              {f.id === 'authors' && <Icon name="user" size={12} />}
              {f.id === 'prLabels' && <i className="ca-labeldot ca-prlabel-dot" style={o.color ? ({ '--prlabel': `#${o.color}` } as CSSProperties) : undefined} aria-hidden="true" />}
              {(f.id === 'labels' || f.id === 'sessionLabels') && <LabelDot label={{ id: o.id, name: o.label, color: (o.color ?? 'gray') as LabelColor }} />}
              <span>{o.label}</span>
              {!loading && <span className="ca-side-chip-count">{o.count}</span>}
            </PickChip>
          );
        })}
        {(more > 0 || all) && (
          <button type="button" className="ca-linkbtn ca-side-more" onClick={() => setAll(!all)}>
            {all ? 'Fewer' : `${more} more`}
          </button>
        )}
      </div>
    </>
  );
}

/** A section's heading, with a way to unpick everything picked in it. */
function SideLabel({ label, onClear }: { label: string; onClear?: () => void }) {
  return (
    <div className="ca-label ca-side-label ca-side-label--row">
      <span>{label}</span>
      {onClear && (
        <button type="button" className="ca-side-clear" onClick={onClear}>
          Clear
        </button>
      )}
    </div>
  );
}

function DeviceRow({ lead, name, sub, title, needs, away, active, onClick }: { lead: ReactNode; name: string; sub: string; title?: string; needs?: number; away?: boolean; active?: boolean; onClick?: () => void }) {
  const body = (
    <>
      {lead}
      <span className="ca-side-dev">
        <span className="ca-side-dev-name">{name}</span>
        <span className="ca-side-dev-sub">{sub}</span>
      </span>
      {needs ? <span className="ca-nav-badge">{needs}</span> : null}
    </>
  );
  if (!onClick) {
    return (
      <div className={cx('ca-nav ca-side-devrow is-static', away && 'is-away')} title={title}>
        {body}
      </div>
    );
  }
  return (
    <button type="button" className={cx('ca-nav ca-side-devrow', active && 'is-active', away && 'is-away')} aria-pressed={active} title={title} onClick={onClick}>
      {body}
    </button>
  );
}

function Rail(p: SidebarProps) {
  // The rail has no rows under Team: its icon is lit while Team shows, but for the team's todos.
  const team = { rowLit: false, todos: useTeamTodosShown() };
  const go = useGoToView(p.onView, team.todos);
  const showDevices = !!p.devices?.enabled && p.devices.devices.length > 0;
  const needs = p.loading ? 0 : (p.statuses.find((s) => s.id === 'needs')?.count ?? 0);
  const filtered = p.filters.length > 0;
  return (
    <nav className="ca-rail" aria-label="Sidebar">
      {p.views.map((v) => (
        <RailButton key={v.id} icon={v.icon} label={`${v.label}${v.kbd ? ` (${joinKeys(v.kbd)})` : ''}${v.id === 'prs' && v.badge ? ` · ${v.badgeTitle}` : ''}`} active={viewLit(v.id, p.view, team)} badge={v.id === 'sessions' ? needs : v.badge} onClick={() => go(v.id)} />
      ))}
      {p.view !== 'team' && showDevices && p.devices && (
        <>
          <span className="ca-rail-sep" aria-hidden="true" />
          <RailButton icon="device-desktop" label={`${p.devices.me.name || 'This device'} · this machine`} active={p.deviceFilter.includes('here')} badge={p.deviceNeeds.get(null)} onClick={() => p.onDevice('here')} />
          {p.devices.devices.map((d) => (
            <RailButton
              key={d.key}
              icon="device-desktop"
              dot={d.color}
              away={!d.online}
              label={d.online ? d.name : `${d.name} · away`}
              active={p.deviceFilter.includes(d.short)}
              badge={p.deviceNeeds.get(d.short)}
              onClick={() => p.onDevice(d.short)}
            />
          ))}
        </>
      )}
      <span className="ca-rail-sep" aria-hidden="true" />
      {p.view === 'team' ? <RailButton icon="message" label="Show channels and messages" onClick={p.onExpand} /> : <RailButton icon="filter" label={filtered ? `Filtered: ${p.filters.join(', ')}. Show the sidebar` : 'Filters: show the sidebar'} active={filtered} badge={p.filters.length} tone="ink" onClick={p.onExpand} />}
      <span className="ca-rail-fill" />
      <SidebarUpdate compact />
      <RailButton icon="chart-bar" label={analyticsTitle()} onClick={p.onAnalytics} />
      <RailButton icon="brand-github" label="Codealong on GitHub" onClick={p.onGitHub} />
      <RailButton icon="settings" label={keysIn('Settings (⌘,)')} onClick={p.onSettings} />
    </nav>
  );
}

function RailButton({ icon, label, active, badge, tone = 'attn', dot, away, alert, onClick }: { icon: string; label: string; active?: boolean; badge?: number; tone?: 'attn' | 'ink'; dot?: string; away?: boolean; alert?: boolean; onClick: () => void }) {
  return (
    <button type="button" className={cx('ca-rail-btn', active && 'is-on', away && 'is-away', alert && 'is-alert')} aria-label={label} title={label} aria-pressed={active} onClick={onClick}>
      <Icon name={icon} size={18} />
      {dot && <i className={`ca-labeldot ca-rail-dot is-${dot}`} aria-hidden="true" />}
      {badge ? <span className={`ca-rail-badge is-${tone}`}>{badge}</span> : null}
    </button>
  );
}
