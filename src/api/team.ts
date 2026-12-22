// Collaboration is independent of personal links. These calls never go to a linked Mac.
import type { PersonAction, PublishOptions, TeamChange, TeamPresence, VaultAction } from '../types';
import { serverCall } from './core';

export function personIdentity(action: PersonAction) {
  return serverCall('person_identity', { action });
}

export function personVault(action: VaultAction) {
  return serverCall('person_vault', { action });
}

export function teamCounts() {
  return serverCall('team_counts');
}

/** Puts away what teammates' agents asked you about a PR (`PrItem.teamAsks`), by id: it no longer
 *  waits on you for them, and nobody is told. */
export function teamAsksDone(ids: string[]) {
  return serverCall('team_asks_done', { ids });
}

/** Teammates' shared work in a project, or every project's, as lanes beside yours
 *  (sharing/teamlanes.rs), with each person. */
export function teamLanes(project: string | null) {
  return serverCall('team_lanes', { project });
}

/** The teammate's session an agent names by its id in `sessions team`, for a window to show. */
export function teamNamed(id: string) {
  return serverCall('team_named', { id });
}

export function teamView(project: string, room: string | null, presence: TeamPresence | null) {
  return serverCall('team_view', { project, room, presence });
}

export function teamChange(project: string, room: string | null, change: TeamChange) {
  return serverCall('team_change', { project, room, change });
}

export function teamPreview(project: string, options: PublishOptions) {
  return serverCall('team_preview', { project, options });
}

export function teamPage(project: string, member: string, session: string, before: number | null) {
  return serverCall('team_page', { project, member, session, before });
}
