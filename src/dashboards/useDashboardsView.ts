// The Dashboards view as the main window has it (App.tsx): the project's dashboards
// (useDashboards.ts), what the sidebar lists of them, and what both the sidebar and the view do
// with one: show it, its menu, Refresh (its keeper woken or run), the dialogs that make, rename or
// delete one, and what a section or an item asks for (a link followed, the quick panel opened on
// an item). One asked for from elsewhere (a bot's settings list the ones it keeps) is shown here
// too, in its project (`show`, a `dashboard` reveal: `withDashboards`). The view itself is
// ui/dashboards/DashboardsHost.tsx.

import { useEffect, useState } from 'react';
import { openUrl, scheduleOp, showQuick, windowLabel, type Reveal } from '../api';
import type { BoardDoc } from '../boards/model';
import type { Subject } from '../boards/rules';
import { sendToBot } from '../bots';
import { showContextMenu } from '../contextMenu';
import type { Placed } from '../lanes';
import { prRefOf } from '../prLinks';
import type { View } from '../mainViews';
import { ALL_PROJECTS } from '../quick';
import { errorText, type Report } from '../report';
import type { Board, BotItem, Dashboard, DashListed, DashOp, DashSection, ProjectSummary, ScheduleItem } from '../types';
import { dashboardMenu } from './menus';
import { linkOf, refreshMessage, sideDashboardsOf } from './model';
import { followPrLink } from '../ui/PrLink';
import { useDashboards, type DashboardsHandle } from './useDashboards';

/** A dialog the view asked for. */
export type DashAsking = { kind: 'new' } | { kind: 'rename'; d: DashListed } | { kind: 'delete'; d: DashListed } | { kind: 'share'; d: DashListed } | { kind: 'remove'; dashboard: string; s: DashSection };

/** The dashboards under the Dashboards view in the sidebar (model.ts `sideDashboardsOf`). */
export interface SideDashboards {
  items: { id: string; name: string; note?: string; flagged: number; stale: number }[];
  /** How many there are, listed or not, for the view's count. */
  count: number;
  /** How many items are flagged for you in the dashboards it doesn't list, for the view's row. */
  flagged: number;
  /** The one the view shows, while it shows. */
  shown: string | null;
  /** Shows one, or with none the view. */
  onPick: (id: string | null) => void;
  onMenu: (id: string | null) => void;
  onNew: () => void;
}

export interface DashboardsViewInput {
  on: boolean;
  view: View;
  setView: (v: View) => void;
  current: string;
  projects: readonly ProjectSummary[];
  board: Board | null;
  boards: readonly BoardDoc[];
  subjects: ReadonlyMap<string, Subject>;
  homes: ReadonlyMap<string, Placed>;
  reveal: { readonly current: (r: Reveal) => void };
  pickProject: (name: string) => void;
  open: (lane: Placed['lane'], target: string) => void;
  report: Report;
  now: number;
}

export interface DashboardsView {
  dash: DashboardsHandle;
  side: SideDashboards;
  project: string;
  projects: readonly string[];
  now: number;
  boards: readonly BoardDoc[];
  subjects: ReadonlyMap<string, Subject>;
  homes: ReadonlyMap<string, Placed>;
  bots: readonly BotItem[];
  schedules: readonly ScheduleItem[];
  asking: DashAsking | null;
  setAsking: (a: DashAsking | null) => void;
  /** A dashboard's menu, or with none the view's (the dashboards to show, a new one): at the
   *  pointer, or dropped from a button at `at`. */
  menu: (d: DashListed | null, at?: { x: number; y: number }) => void;
  refresh: (d: { id: string; keeper?: Dashboard['keeper']; name: string }) => void;
  /** Asks who on the project's team would have a dashboard, to share it or stop. */
  share: (d: DashListed) => void;
  /** Shows a dashboard in the view, in its project (`dashboardHome`); nothing while they're off. */
  show: (id: string, project: string) => void;
  /** Follows a link a dashboard wrote: a web page in the browser, a PR, session or todo here. */
  showRef: (ref: string) => void;
  /** The quick panel, with a prompt, in the dashboard's project. */
  start: (prompt: string, of: Dashboard) => void;
  reveal: (r: Reveal) => void;
  openSession: (p: Placed) => void;
  /** Makes a change, saying `said` once it's made, or what went wrong. */
  apply: (op: DashOp, said?: string) => Promise<unknown>;
  report: Report;
}

export function useDashboardsView(i: DashboardsViewInput): DashboardsView {
  const dash = useDashboards(i.current, i.on);
  const [asking, setAsking] = useState<DashAsking | null>(null);
  const bots = i.board?.bots ?? [];
  const schedules = i.board?.schedules ?? [];
  const failed = (e: unknown) => i.report.error(errorText(e));
  const apply = (op: DashOp, said?: string) => dash.apply(op).then(() => said && i.report.info(said), failed);
  const projects = i.projects.map((p) => p.name);

  const refresh = (of: { id: string; keeper?: Dashboard['keeper']; name: string }) => {
    const k = of.keeper;
    if (!k) return;
    if (k.kind === 'bot') {
      const bot = bots.find((b) => b.id === k.id);
      if (!bot) return i.report.error("The bot that keeps this dashboard isn't there any more.");
      void sendToBot(bot, refreshMessage(of)).then(() => i.report.info(`Asked bot:${bot.slug} to refresh ${of.name}.`), failed);
      return;
    }
    const s = schedules.find((x) => x.id === k.id);
    void scheduleOp({ op: 'run', id: k.id }).then(() => i.report.info(`“${s?.name ?? 'Its schedule'}” runs in a few seconds.`), failed);
  };
  const showView = () => i.view !== 'dashboards' && i.setView('dashboards');
  const show = (id: string, project: string) => {
    if (!i.on) return;
    const home = dashboardHome(i.current, project, projects);
    if (home !== i.current) i.pickProject(home);
    dash.pick(id, home);
    showView();
  };
  // A dialog shows in the Dashboards view, which a menu in the sidebar may be asked from
  // elsewhere: it goes there with it, and one left open goes when the view does.
  const ask = (a: DashAsking) => {
    showView();
    setAsking(a);
  };
  useEffect(() => {
    if (i.view !== 'dashboards') setAsking(null);
  }, [i.view]);
  const menu = (d: DashListed | null, at?: { x: number; y: number }) =>
    void showContextMenu(
      dashboardMenu(d, {
        listed: dash.listed,
        showing: i.view === 'dashboards' ? dash.shownId : null,
        current: i.current,
        projects: [...projects, ALL_PROJECTS],
        show: (id) => {
          dash.pick(id);
          showView();
        },
        create: () => ask({ kind: 'new' }),
        rename: (x) => ask({ kind: 'rename', d: x }),
        // An unpinned one leaves the sidebar but while Dashboards shows, which the toast says.
        pin: (x, pinned) => void apply({ op: 'pin', id: x.id, pinned }, pinned ? undefined : `Unpinned ${x.name}: the sidebar lists it while Dashboards shows.`),
        share: (x) => ask({ kind: 'share', d: x }),
        // A team has only its own project's, which the toast says of one that leaves it.
        move: (x, project) => void apply({ op: 'project', id: x.id, project }, `Moved ${x.name} to ${project}.${x.team?.kind === 'shared' ? ` ${x.project}’s team no longer has it.` : ''}`),
        refresh: (x) => refresh(x),
        remove: (x) => ask({ kind: 'delete', d: x }),
      }),
      at,
    ).catch(failed);
  const reveal = (r: Reveal) => i.reveal.current(r);
  const showRef = (ref: string) => {
    const l = linkOf(ref);
    if (!l) return;
    if (l.kind === 'url') void openUrl(l.url).catch(failed);
    else if (l.kind === 'pr') {
      // As a PR's link does anywhere: shown here when the window lists it, else on GitHub.
      const ref = prRefOf(l.url);
      if (ref) followPrLink(l.url, ref, false);
      else void openUrl(l.url).catch(failed);
    }
    else if (l.kind === 'todo') reveal({ kind: 'todo', id: l.id });
    else {
      const home = i.homes.get(l.key);
      if (home) reveal({ kind: 'session', laneId: home.lane.id, key: home.session.key });
      else i.report.error("That session isn't on the board.");
    }
  };
  const start = (prompt: string, of: Dashboard) => void showQuick({ prompt, project: of.project === ALL_PROJECTS ? null : of.project, opener: windowLabel() }).catch(failed);

  const side: SideDashboards = {
    ...sideDashboardsOf(dash.listed, { current: i.current, showing: i.view === 'dashboards' }),
    shown: i.view === 'dashboards' ? dash.shownId : null,
    onPick: (id) => {
      if (id) dash.pick(id);
      showView();
    },
    onMenu: (id) => menu(dash.listed.find((d) => d.id === id) ?? null),
    onNew: () => ask({ kind: 'new' }),
  };

  return {
    dash,
    side,
    project: i.current,
    projects,
    now: i.now,
    boards: i.boards,
    subjects: i.subjects,
    homes: i.homes,
    bots,
    schedules,
    asking,
    setAsking,
    menu,
    refresh,
    share: (d) => ask({ kind: 'share', d }),
    show,
    showRef,
    start,
    reveal,
    openSession: (p) => p.session.openTarget && i.open(p.lane, p.session.openTarget),
    apply,
    report: i.report,
  };
}

/** Where a dashboard asked for from elsewhere is shown: in its own project, or under All projects,
 *  which lists every one, while the window shows that or its project isn't one there is (renamed
 *  or gone since it was moved there, or All projects itself). */
export function dashboardHome(current: string, project: string, projects: readonly string[]): string {
  return current === ALL_PROJECTS || !projects.includes(project) ? ALL_PROJECTS : project;
}

/** The main window's reveal (useMainReveal.ts) with a dashboard's shown in the Dashboards view. */
export function withDashboards(rest: (r: Reveal) => void, show: DashboardsView['show']): (r: Reveal) => void {
  return (r) => (r.kind === 'dashboard' ? show(r.id, r.project) : rest(r));
}
