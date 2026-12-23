// Dashboards (the engine's dashboards/): a project's as the sidebar lists them, one whole, a change
// to one, the event that says one changed, and where a custom section's page is served.

import { convertFileSrc } from '@tauri-apps/api/core';
import type { DashApplied, Dashboard, DashListed, DashOp, DashSharing } from '../types';
import { inTauri, onWindowEvent, serverCall } from './core';

export async function dashboardsList(project: string): Promise<DashListed[]> {
  if (!inTauri) return [];
  return (await serverCall('dashboards_list', { project })) ?? [];
}

export async function dashboardGet(id: string): Promise<Dashboard | null> {
  if (!inTauri) return null;
  return serverCall('dashboard_get', { id });
}

/** A change to a dashboard (dashboards/mod.rs `apply`). Every window then reads its project's
 *  dashboards again. */
export async function dashboardOp(op: DashOp): Promise<DashApplied | null> {
  if (!inTauri) return null;
  return serverCall('dashboard_op', { op });
}

/** Who on its project's team would have a dashboard, and what of it (engine
 *  sharing/network/dashboards.rs), for the dialog that shares it or stops (`teamChange`). */
export function dashboardSharing(id: string): Promise<DashSharing> {
  return serverCall('dashboard_sharing', { id });
}

/** Calls `cb` when a dashboard changed: from another window, the command, or this window (`from`
 *  names it; null for the command). */
export function onDashboardsChanged(cb: (changed: { project: string; id: string; from: string | null }) => void, listening?: () => void): () => void {
  return listening ? onWindowEvent('dashboards-changed', cb, listening) : onWindowEvent('dashboards-changed', cb);
}

/** Where the app serves a custom section's page (dashpage.rs), with `version` saying which of its
 *  pages it is, so a new page is loaded afresh and new data alone isn't. */
export function dashPageUrl(id: string, section: string, version: string): string {
  return `${convertFileSrc(`${id}.${section}`, 'codealong-dash')}?v=${version}`;
}
