// Collaboration is independent of personal links. These calls never go to a linked Mac.
import type { PublishOptions, TeamChange, TeamPresence } from '../types';
import { serverCall } from './core';

export function teamView(project: string, presence: TeamPresence | null) {
  return serverCall('team_view', { project, presence });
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
