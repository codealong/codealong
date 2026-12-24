// Collaboration is independent of personal links. These calls never go to a linked Mac.
import type { PersonAction, PublishOptions, TeamBotOp, TeamChange, TeamPresence, VaultAction } from '../types';
import { inTauri, serverCall } from './core';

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

/** Posts `text`, your bot's draft of a reply to question `id` as the window shows it on PR `pr`
 *  (`owner/name#number`), as your comment there. */
export function teamAskReply(id: string, pr: string, text: string) {
  return serverCall('team_ask_reply', { id, pr, text });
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

/** Your teams and the bots they share (engine sharing/teambots.rs): who has a copy, and what they all know. */
export async function teamBots() {
  return inTauri ? serverCall('team_bots') : { teams: [], bots: [] };
}

/** A change to them (engine sharing/network/copies.rs `Op`): your bot as it's saved, where it
 *  changed one. */
export function teamBotOp(op: TeamBotOp) {
  return serverCall('team_bot_op', { op });
}
