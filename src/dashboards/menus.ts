// The menus of a dashboard and of a section of one, as pure functions of what the window has and
// what a pick asks of it (wired in ui/dashboards/DashboardsHost.tsx). Apart from menus.ts, which
// has the menus of sessions, worktrees, PRs and todos, as boards/menus.ts is.

import type { MenuSpec } from '../contextMenu';
import { agoPhrase } from '../format';
import type { DashListed, DashSection } from '../types';
import { heldWords, isCopy, writerWords } from './model';

export interface DashCan {
  /** The project's dashboards, to show one of. */
  listed: readonly DashListed[];
  /** The one the view shows now; none while another view shows. */
  showing: string | null;
  /** The project the window shows: a dashboard of another says its own, as in the sidebar. */
  current: string;
  /** The projects a dashboard can move to. */
  projects: readonly string[];
  show: (id: string) => void;
  create: () => void;
  rename: (d: DashListed) => void;
  /** Pins it to the sidebar, which then lists it whatever view shows, or unpins it. */
  pin: (d: DashListed, pinned: boolean) => void;
  move: (d: DashListed, project: string) => void;
  /** Asks who on its project's team would have it and shares it, or stops. */
  share: (d: DashListed) => void;
  /** Its keeper woken or run; none for a dashboard with none. */
  refresh: ((d: DashListed) => void) | null;
  remove: (d: DashListed) => void;
}

/** A dashboard's menu, or with none the Dashboards view's: the project's dashboards to show, a new
 *  one, and the dashboard's Refresh, renaming it, pinning it to the sidebar, sharing it with its
 *  project's team where there's one, moving it to another project, deleting it. Another computer's
 *  copy has none of those. */
export function dashboardMenu(d: DashListed | null, can: DashCan): MenuSpec {
  return [
    ...can.listed.map((x) => ({ label: x.project === can.current ? x.name : `${x.name} · ${x.project}`, checked: x.id === can.showing, run: () => can.show(x.id) })),
    ...(can.listed.length > 0 ? ['separator' as const] : []),
    { label: 'New dashboard…', run: can.create },
    ...(d && !isCopy(d)
      ? [
          ...(d.keeper && can.refresh ? [{ label: 'Refresh', run: () => can.refresh?.(d) }] : []),
          { label: `Rename ${d.name}…`, run: () => can.rename(d) },
          d.pinned ? { label: 'Unpin from sidebar', run: () => can.pin(d, false) } : { label: 'Pin to sidebar', run: () => can.pin(d, true) },
          ...(d.team ? [{ label: d.team.kind === 'shared' ? 'Stop sharing with the team…' : `Share with ${d.project}’s team…`, run: () => can.share(d) }] : []),
          { label: 'Move to project', items: can.projects.map((p) => ({ label: p, checked: d.project === p, run: () => can.move(d, p) })) },
          'separator' as const,
          { label: `Delete ${d.name}…`, run: () => can.remove(d) },
        ]
      : []),
  ];
}

export interface SectionCan {
  /** Puts back an earlier version, by its number: one rolled out of the history meanwhile is
   *  turned down rather than another put back. */
  restore: (s: DashSection, version: number) => void;
  remove: (s: DashSection) => void;
}

/** A section's menu: Undo, its earlier versions with who wrote each and when, and taking it off. */
export function sectionMenu(s: DashSection, now: number, can: SectionCan): MenuSpec {
  const last = s.history.length - 1;
  return [
    ...(last >= 0 ? [{ label: `Undo: back to ${writerWords(s.history[last].written.by)}'s, ${agoPhrase(s.history[last].written.at, now)}`, run: () => can.restore(s, s.history[last].written.rev) }] : []),
    ...(last > 0
      ? [
          {
            label: 'Earlier versions',
            items: s.history
              .map((v) => ({ label: `${writerWords(v.written.by)}, ${agoPhrase(v.written.at, now)} · ${heldWords(v.content)}`, run: () => can.restore(s, v.written.rev) }))
              .reverse(),
          },
        ]
      : []),
    ...(last >= 0 ? ['separator' as const] : []),
    { label: `Remove ${s.title}`, run: () => can.remove(s) },
  ];
}
