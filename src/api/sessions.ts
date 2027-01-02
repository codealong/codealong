// Session triage, lifecycle (start/fork/move/resume/done), transcript, control, skills, and routing.

import type { AnswerResult, Answers, ArchivedPage, ArchivedQuery, CloseOutcome, ForkPoint, HostedStream, IdlePlan, ModeSwitched, Pending, ResumeIn, Route, RouteNote, Sent, SkillsListed, SnoozeWake, StaleOutcome, StalePlan, Started, StartOptions, StartPlace, StartSpec, ToolOutput, TranscriptPage, Unqueued, Way } from '../types';
import { startMade } from '../startsMade';
import { serverCall, inTauri, onServerEvent, onWindowEvent } from './core';

/** Answers what the terminal of a start that hasn't made its session waits on with one of the
 *  choices its line shows (starting.rs `answer`): what the screen `asked`, and the choice. */
export async function answerStart(at: number, asked: string, number: number, said: string): Promise<void> {
  if (!inTauri) return;
  await serverCall('start_answer', { at, asked, number, said });
}

/** Stops a start that hasn't made its session: its tab closed, and nothing waits for it. */
export async function stopStart(at: number): Promise<void> {
  if (!inTauri) return;
  await serverCall('start_stop', { at });
}

/** Marks sessions seen. Returns the time of the board that shows it, or null when the engine
 *  didn't say (sessions on other devices). Windows mark seen through ahead.ts, which shows it at once. */
export async function markSeen(keys: string[]): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  return (await serverCall('mark_seen', { keys })) ?? null;
}

/** Marks sessions unread, each on the device it's on: each is Your turn again until it's seen or
 *  prompted. Returns the time of the board that shows it, as `markSeen` does; windows mark unread
 *  through ahead.ts, which shows it at once. */
export async function markUnread(keys: string[]): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  return (await serverCall('mark_unread', { keys })) ?? null;
}

/** Snoozes sessions until `until` (ms since the epoch), or wakes them now with null, each on the
 *  device it's on; with `wake` (or legacy `room`), wakes early when that event happens, `until` at
 *  the latest. Returns the time of the board that shows it, as `markSeen` does, and rejects with
 *  why when a device didn't; windows snooze through ahead.ts. */
export async function snoozeSessions(keys: string[], until: number | null, room = false, wake?: SnoozeWake): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  const wakeOn = wake ?? (room ? 'room' : undefined);
  const forRoom = room || wakeOn === 'room';
  return (await serverCall('snooze_sessions', { keys, until, ...(forRoom && { room: true }), ...(wakeOn && { wake: wakeOn }) })) ?? null;
}

/** Sets sessions that need you aside until their side conversations answer, each on the device
 *  it's on. Returns the time of the board that shows it, as `markSeen` does, and rejects with why
 *  when a device didn't; windows set them aside through ahead.ts. */
export async function asideSessions(keys: string[]): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  return (await serverCall('aside_sessions', { keys })) ?? null;
}

/** Quiets sessions, or makes them heard again with false, each on the device it's on: a quiet
 *  one's turns don't wait on you. Returns the time of the board that shows it, as `markSeen`
 *  does, and rejects with why when a device didn't; windows quiet through ahead.ts. */
export async function quietSessions(keys: string[], quiet: boolean): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  return (await serverCall('quiet_sessions', { keys, quiet })) ?? null;
}

/** Puts labels on sessions and takes others off, by name, each on the device it's on, whose labels
 *  they are: a name that's no label there yet is made one. Returns the time of the board that shows
 *  it, as `markSeen` does, and rejects with why when a device didn't; windows label through
 *  ahead.ts. */
export async function labelSessions(keys: string[], add: string[], remove: string[]): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  return (await serverCall('label_sessions', { keys, add, remove })) ?? null;
}

/** Moves sessions to the top of what waits on you, or back to their places with false, each on
 *  the device it's on: every queue goes to them first until you take them up. Returns the time of
 *  the board that shows it, as `markSeen` does, and rejects with why when a device didn't; windows
 *  move them through ahead.ts. */
export async function raiseSessions(keys: string[], raised: boolean): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  return (await serverCall('raise_sessions', { keys, raised })) ?? null;
}

/** Says sessions' work is urgent, or clears it with false, each on the device it's on. Returns the
 *  time of the board that shows it, as `markSeen` does, and rejects with why when a device didn't
 *  (one on an older Codealong can't); windows go through ahead.ts. */
export async function urgentSessions(keys: string[], urgent: boolean): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  return (await serverCall('urgent_sessions', { keys, urgent })) ?? null;
}

/** Makes sessions Loud, or takes that off with false, each on the device it's on. Returns the time
 *  of the board that shows it, as `markSeen` does, and rejects with why when a device didn't (one on
 *  an older Codealong can't); windows go through ahead.ts. */
export async function loudSessions(keys: string[], loud: boolean): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  return (await serverCall('loud_sessions', { keys, loud })) ?? null;
}

/** Makes helpers sessions of your own, for good, each on the device it's on (Session.helper).
 *  Returns the time of the board that shows it, and rejects with why when a device didn't. */
export async function ownSessions(keys: string[]): Promise<number | null> {
  if (!inTauri || keys.length === 0) return null;
  return (await serverCall('own_sessions', { keys })) ?? null;
}

/** Closes one session: its terminal tab, or a background job stopped. Says what happened. */
export async function closeSession(key: string): Promise<string> {
  if (!inTauri) return '';
  return serverCall('close_session', { key });
}

/** What being done with a session came to (actions.rs `done`): whether it was done, or held by
 *  work under way that `stop` would end too, what happened in a sentence, and the time of the
 *  board that shows it. */
export interface Done {
  done: boolean;
  message: string;
  /** Something didn't go as asked: a terminal left open, or one that didn't close. */
  noted?: boolean;
  at?: number | null;
}

/** What you chose for a session's helpers whose work isn't over (lanes.ts `unfinished`) as it's
 *  marked done, by their keys, as you were shown them: those to end with it, and those to make
 *  your own. The engine makes the rest of those yours (actions.rs `ends_with_it`). */
export interface HelpersChosen {
  end: string[];
  keep: string[];
}

/** Nothing chosen: the engine's own way (`HelpersChosen`). */
export const NONE_CHOSEN: HelpersChosen = { end: [], keep: [] };

/** Done with a session: it ends as far as Codealong can end it (its terminal tab closes, its
 *  background job stops), and is marked seen and archived. `stop` ends work under way too, and
 *  its helpers go as `helpers` chose. With `cleanUp` it's Archive, which removes the worktree
 *  made for it now; Mark as done keeps it a few days, and the session is Done until then. */
export async function sessionDone(key: string, stop: boolean, helpers: HelpersChosen = NONE_CHOSEN, cleanUp = false): Promise<Done> {
  if (!inTauri) return { done: true, message: '', at: null };
  return serverCall('session_done', { key, stop, endHelpers: helpers.end, keepHelpers: helpers.keep, cleanUp });
}

/** What you chose for a session's helpers as it's deleted (`sessionDelete`): `delete` names
 *  helpers to delete with it (finished, archived, or unfinished), and `keep` names unfinished
 *  helpers to make sessions of your own. */
export interface DeleteHelpers {
  delete: string[];
  keep: string[];
}

/** Deletes a session for good, once you've said so (ui/DeleteSessionDialog.tsx): it ends as
 *  Archive ends it, work under way stopped, and its conversation is deleted where its harness
 *  keeps it, along with the helpers named in `helpers.delete`. Only a session on this device, of
 *  a harness that can (harness.ts `DELETES`). */
export async function sessionDelete(key: string, helpers?: DeleteHelpers): Promise<Done> {
  if (!inTauri) return { done: true, message: '', at: null };
  const args: { key: string; stop: boolean; deleteHelpers?: string[]; keepHelpers?: string[] } = { key, stop: true };
  if (helpers && helpers.delete.length > 0) args.deleteHelpers = helpers.delete;
  if (helpers && helpers.keep.length > 0) args.keepHelpers = helpers.keep;
  return serverCall('session_delete', args);
}

/** Archives or unarchives a session; Codex threads are archived in Codex itself. Returns the
 *  time of the board that shows it, as `markSeen` does. */
export async function archiveSession(key: string, archived: boolean): Promise<number | null> {
  if (!inTauri) return null;
  return (await serverCall('archive_session', { key, archived })) ?? null;
}

/** Names a session where its harness keeps its name, so the harness shows it too. Returns the
 *  time of the board that shows it, as `markSeen` does. */
export async function renameSession(key: string, name: string): Promise<number | null> {
  if (!inTauri) return null;
  return (await serverCall('rename_session', { key, name })) ?? null;
}

/** Takes away the replies suggested for a session, on the device it's on. Returns the time of the
 *  board that shows it, as `markSeen` does. */
export async function dismissSuggestions(key: string): Promise<number | null> {
  if (!inTauri) return null;
  return (await serverCall('dismiss_suggestions', { key })) ?? null;
}

/** Where each account can start a session, for the new-session sheet. */
export async function startOptions(): Promise<StartOptions> {
  if (inTauri) return serverCall('start_options');
  const res = await fetch('./start-options.json');
  return res.ok ? ((await res.json()) as StartOptions) : { accounts: [], codexProjects: [], claudeModels: [] };
}

/** Where each account on another of your devices can start a session, asked of that device. */
export async function deviceStartOptions(device: string): Promise<StartOptions> {
  if (inTauri) return serverCall('device_start_options', { device });
  return startOptions();
}

/** Starts a session in a worktree: in the terminal, or in the Claude or Codex app. */
export async function startSession(spec: StartSpec): Promise<Started | null> {
  if (!inTauri) throw new Error('Starting a session needs the app.');
  const started = await serverCall('start_session', { spec });
  startMade();
  return started;
}

/** Opens a copy at a conversation boundary, without opening a terminal. */
export async function forkConversation(key: string, point: ForkPoint, prompt?: string): Promise<Started> {
  if (!inTauri) throw new Error('Forking a session needs the app.');
  return serverCall('fork_conversation', { key, point, prompt });
}

/** Forks a session: the copy goes on from what it had written. Into a new terminal in its
 *  folder, or, `background`, where no window comes forward (a background job, or a session a
 *  service or Codealong runs), on `prompt` when there's one. With `from`, a prompt of yours'
 *  cursor, the copy goes only up to just before that prompt and starts on `prompt` in its place
 *  (start.rs `fork_from`). With `side`, one of its side conversations' id, the background copy is
 *  told what was said there first (side.rs `fork_prompt`). */
export async function forkSession(key: string, { background = false, prompt = '', from, side }: { background?: boolean; prompt?: string; from?: number; side?: string } = {}): Promise<Started | null> {
  if (!inTauri) throw new Error('Forking a session needs the app.');
  return serverCall('fork_session', { key, background, prompt, from, side });
}

/** Optional launch and lifecycle settings for a cross-provider or customized handoff. */
export interface MoveOptions {
  model?: string | null;
  effort?: string | null;
  place?: StartPlace | null;
  prompt?: string;
  /** Keep the original session running and unarchived (non-destructive handoff copy). */
  keep?: boolean;
}

/** Moves or hands off a session to `account` (same harness or cross-provider, handoff.rs):
 *  same-harness Claude Code moves keep lossless `--resume --fork-session`; every other pair or
 *  customized handoff launches a fresh session seeded with a handoff brief and transcript file. */
export async function moveSession(key: string, account: string, opts?: MoveOptions): Promise<Started | null> {
  if (!inTauri) throw new Error('Moving a session needs the app.');
  return serverCall('move_session', {
    key,
    account,
    ...(opts?.model ? { model: opts.model } : {}),
    ...(opts?.effort ? { effort: opts.effort } : {}),
    ...(opts?.place ? { place: opts.place } : {}),
    ...(opts?.prompt?.trim() ? { prompt: opts.prompt.trim() } : {}),
    ...(opts?.keep ? { keep: true } : {}),
  });
}

/** Moves a session to the worktree `laneId` (start.rs `move_to_folder`), or to a new chat when
 *  that's Codealong's chats: it's closed where it runs and goes on there as itself. */
export async function moveSessionTo(key: string, laneId: string): Promise<Started | null> {
  if (!inTauri) throw new Error('Moving a session needs the app.');
  return serverCall('move_session', { key, lane: laneId });
}

/** Arms or disarms marking a session done once its current turn finishes without follow-up work
 *  (`api::SESSION_DONE_AFTER`, agentdone.rs). Returns a short confirmation sentence. */
export async function setSessionDoneAfter(key: string, armed: boolean): Promise<string> {
  if (!inTauri) return armed ? 'Marks done once this turn finishes without follow-up.' : 'Won’t mark done automatically.';
  return serverCall('set_session_done_after', { key, armed });
}

/** Sends a prompt to a session that's already going, where it runs (send.rs); `now` sends it
 *  into the turn it's taking at once, where its harness can be reached that way. `doneAfter`
 *  arms marking it done once the turn started by this prompt finishes without follow-up work. */
export async function sendToSession(key: string, text: string, now = false, doneAfter = false): Promise<Sent> {
  if (!inTauri) return { message: 'Sent.', opened: false };
  return serverCall('send_to_session', doneAfter ? { key, text, now, doneAfter: true } : { key, text, now });
}

/** Goes on with a session that isn't running where `resume` says (start.rs `resume`), on
 *  `prompt` when there's one, else waiting for one. Says how it went, as a send does. `doneAfter`
 *  arms marking it done once the turn started by this prompt finishes without follow-up work. */
export async function resumeSession(key: string, resume: ResumeIn, prompt = '', doneAfter = false): Promise<Sent> {
  if (!inTauri) return { message: 'Resumed.', opened: false };
  return serverCall('resume_session', doneAfter ? { key, resume, prompt, doneAfter: true } : { key, resume, prompt });
}

/** Moves a session to another place (start.rs `switch_place`): releasing it from Codealong or
 *  closing its terminal/background job and resuming the same session ID at `place`. With `stop`,
 *  one that's busy is stopped first (its turn, or what it waits on you for) and moves now. */
export async function switchSessionPlace(key: string, place: StartPlace, stop = false): Promise<Sent> {
  if (!inTauri) return { message: 'Moved.', opened: false };
  return serverCall('switch_session_place', stop ? { key, place, stop } : { key, place });
}

/** Moves a busy session to `place` once its turn ends and nothing waits on you (placemove.rs), or
 *  with where it runs now, lets it stay there. Says what will happen. */
export async function moveSessionWhenFree(key: string, place: StartPlace): Promise<Sent> {
  if (!inTauri) return { message: 'It moves once it’s free.', opened: false };
  return serverCall('switch_session_place', { key, place, later: true });
}

/** Switches a running session to `model`, one of its account's, for that session alone
 *  (send.rs `switch_model`). Says what happened. */
export async function switchSessionModel(key: string, model: string): Promise<string> {
  if (!inTauri) return 'Switched.';
  return serverCall('switch_session_model', { key, model });
}

/** Switches a running session to `effort`, one of its account's levels, for that session alone
 *  (send.rs `switch_effort`). Says what happened. */
export async function switchSessionEffort(key: string, effort: string): Promise<string> {
  if (!inTauri) return 'Switched.';
  return serverCall('switch_session_effort', { key, effort });
}

/** Switches a session to `mode`, one of the modes it offers (`Session.modes`, by id), for that
 *  session alone (send.rs `switch_mode`): through the agent of one Codealong runs, or by Shift+Tab
 *  pressed in its terminal (cycle.rs). Says what happened, and the mode it's in now. */
export async function switchSessionMode(key: string, mode: string): Promise<ModeSwitched> {
  if (!inTauri) return { message: 'Switched.', mode };
  return serverCall('switch_session_mode', { key, mode });
}

/** Turns Codealong's automatic acceptance of tool-call permission requests on or off for a hosted
 *  session (`api::SESSION_ACCEPT_ALL`, acp/permissions.rs `set_accept_all`). Says what happened. */
export async function setSessionAcceptAll(key: string, on: boolean): Promise<string> {
  if (!inTauri) return on ? 'Accept all is on.' : 'Accept all is off.';
  return serverCall('set_session_accept_all', { key, on });
}

/** A page of a session's conversation (transcript.rs): the newest, or what came before `before`. */
export async function sessionPage(key: string, before: number | null): Promise<TranscriptPage> {
  if (!inTauri) return { items: [], before: null, after: 0 };
  return serverCall('session_page', { key, before });
}

/** What a session said and did after `after`. */
export async function sessionNewer(key: string, after: number): Promise<TranscriptPage> {
  if (!inTauri) return { items: [], before: null, after };
  return serverCall('session_newer', { key, after });
}

/** Full output of a single clipped tool item (`outputClipped`), read on demand when expanded. */
export async function sessionToolOutput(key: string, cursor: number, n: number): Promise<ToolOutput> {
  if (!inTauri) return { output: '', clipped: false };
  return serverCall('session_tool_output', { key, cursor, n });
}

/** A picture a session on another device shows in its item at `(cursor, n)`, by the path the
 *  item writes, fetched from there and kept here (actions.rs `picture_from`): its name among the
 *  kept images, which `imageUrl` loads. */
export async function sessionPicture(key: string, cursor: number, n: number, path: string): Promise<string> {
  if (!inTauri) throw new Error('Pictures come from another machine only in the app.');
  return serverCall('session_picture', { key, cursor, n, path });
}

/** How a message sent to a session would reach it, for its box to say (send.rs `way_in`); null
 *  for one Codealong runs, and from a device that can't say yet. */
export async function sessionWay(key: string): Promise<Way | null> {
  if (!inTauri) return null;
  return serverCall('session_way', { key });
}

/** How a command of yours led by `!` would reach a session to run in its own shell, for what ⌥⏎
 *  does in its box (send.rs `shell_way_in`); null where it can't. Only for this Mac's sessions. */
export async function sessionShellWay(key: string): Promise<Way | null> {
  if (!inTauri) return null;
  return serverCall('session_shell_way', { key });
}

/** What a session waiting on you wants to do, when Codealong can answer it for you. */
export async function sessionPending(key: string): Promise<Pending | null> {
  if (!inTauri) return null;
  return serverCall('session_pending', { key });
}

/** The reply a session is writing that its record doesn't have yet: one Codealong runs, or a
 *  Claude Code session whose plugin hands its replies over (`[sessions] live_replies`). */
export async function sessionStream(key: string): Promise<HostedStream | null> {
  if (!inTauri) return null;
  return serverCall('session_stream', { key });
}

/** Stops the turn a session is taking, as its harness's own Stop or Escape does; says what
 *  happened. */
export async function sessionCancel(key: string): Promise<string> {
  if (!inTauri) throw new Error('Stopping needs the app.');
  return serverCall('session_cancel', { key });
}

/** Sends a message a session's harness holds until its turn ends (`id`, one of `Session.queued`)
 *  into the turn it's taking now, as Steer beside a queued message in the Codex app does; says
 *  what happened. */
export async function sessionSteer(key: string, id: string): Promise<string> {
  if (!inTauri) throw new Error('Sending now needs the app.');
  return serverCall('session_steer', { key, id });
}

/** The last of what a command a session left running in the background printed (`id`, one of
 *  `Session.tasks`), read on the machine it runs on: as a terminal last showed it. */
export async function sessionTaskOutput(key: string, id: string): Promise<string> {
  if (!inTauri) throw new Error('Reading its output needs the app.');
  return serverCall('session_task_output', { key, id });
}

/** Stops a command a session left running in the background: ends its process and what that
 *  started, and its harness tells the agent it ended. Says how it went. */
export async function sessionTaskStop(key: string, id: string): Promise<string> {
  if (!inTauri) throw new Error('Stopping a command needs the app.');
  return serverCall('session_task_stop', { key, id });
}

/** Takes a message a session's harness holds until its turn ends (`id`, one of `Session.queued`)
 *  out of what it holds, so it never goes, as the trash beside a queued message in the Codex app
 *  does. */
export async function sessionUnqueue(key: string, id: string): Promise<Unqueued> {
  if (!inTauri) throw new Error('Removing a queued message needs the app.');
  return serverCall('session_unqueue', { key, id });
}

/** Acknowledges returned queued prompt ids once saved into the session's reply box draft so the
 *  server can clear them from `Session.returnedQueued` and `hosted.json`. */
export async function sessionAckReturned(key: string, ids: string[]): Promise<void> {
  if (!inTauri || ids.length === 0) return;
  return serverCall('session_ack_returned', { key, ids });
}

/** Allows or denies the call `id` a session waits on; says what happened (or a `MovedAnswer` for
 *  a local move confirmation). A deny with a `message` tells it what to do instead. */
export async function sessionAnswer(key: string, id: string, answer: 'allow' | 'deny' | 'always', answers?: Answers, message?: string): Promise<AnswerResult> {
  if (!inTauri) throw new Error('Answering needs the app.');
  return serverCall('session_answer', { key, id, answer, answers: (answers ?? null) as never, message: message ?? null });
}

/** Discards a message held in Codealong's outbox (`id`, one of `Pending.held`) while a session
 *  waits on you to answer a prompt. */
export async function sessionDiscardHeld(key: string, id: string): Promise<string> {
  if (!inTauri) throw new Error('Discarding a held message needs the app.');
  return serverCall('session_discard_held', { key, id });
}

/** Answers an open question (`pendingId`, bound to `pendingInstance` when present) with a message
 *  held in Codealong's outbox (`heldId`), atomically clearing it from the outbox so it isn't sent twice. */
export async function sessionUseHeld(key: string, pendingId: string, heldId: string, pendingInstance?: number | null): Promise<string> {
  if (!inTauri) throw new Error('Answering with a held message needs the app.');
  return serverCall('session_use_held', { key, pendingId, heldId, pendingInstance: pendingInstance ?? null });
}

/** Replies as sessions write them, ahead of their records: from sessions Codealong runs, and
 *  from Claude Code sessions whose plugin hands their replies over. */
export function onHostedStream(cb: (s: HostedStream) => void): () => void {
  return onServerEvent('hosted-stream', cb);
}

/** The sessions whose records just grew, of those on this device whose conversations windows read
 *  (reading.rs): there's more to read, ahead of a board that says so. */
export function onRecordGrew(cb: (key: string) => void): () => void {
  return onServerEvent('record-grew', (g) => cb(g.key));
}

/** Runs a command for a session in Codealong's terminal (reusing its idle runner unless `fresh`)
 *  or a new tab of your terminal in `folder`, as you, and has the session told what it printed
 *  once it ends (actions.rs `run_command`): one led by `!` as its box takes one, run as typed, or
 *  with `block` a shell block from its conversation, run without its comments (runcode.rs).
 *  Resolves with how it went, in a sentence. */
export async function runCommand(key: string, folder: string, text: string, block = false, fresh = false): Promise<string> {
  if (!inTauri) throw new Error('Running a command needs the app.');
  return serverCall('run_command', { key, folder, text, block, fresh });
}

/** What a new terminal's shell takes as a command's first word: the programs on its PATH and a
 *  few of the shell's own (runcode.rs `commands`). */
export async function shellCommands(): Promise<string[]> {
  if (!inTauri) return [];
  return (await serverCall('shell_commands')) ?? [];
}

/** The skills a session in each of `folders` could be asked to run by name, and each of
 *  `accounts`' own (skills.rs). This Mac's folders and accounts only. */
export async function listSkills(folders: string[], accounts: string[]): Promise<SkillsListed> {
  return serverCall('skills', { folders, accounts });
}

/** The skills a session's box lists: its folder's and its account's, read where it runs. */
export async function sessionSkills(key: string): Promise<SkillsListed> {
  return serverCall('session_skills', { key });
}

/** Where what's typed in the quick panel should go, from Jev. */
export async function routeQuick(project: string, text: string): Promise<Route> {
  if (!inTauri) throw new Error('Routing needs the app.');
  return serverCall('route_quick', { project, text });
}

/** Keeps what you did with what you typed beside what Jev suggested for it (routelog.rs). */
export async function noteRoute(note: RouteNote): Promise<void> {
  if (inTauri) await serverCall('note_route', { note });
}

/** On-demand cursor-paginated query over archived sessions kept off `Board.lanes` (`archived.rs`). */
export async function archivedSessions(query: ArchivedQuery = {}): Promise<ArchivedPage> {
  if (!inTauri) return { items: [], total: 0 };
  return serverCall('archived_sessions', { query });
}

/** Which sessions have sat idle for `afterMs` with nothing asked of you, and which stay open;
 *  with `archive`, the ones that can't close are listed to be archived only. */
export async function idleSessions(afterMs: number, archive: boolean): Promise<IdlePlan> {
  if (!inTauri) return { afterMs, archive, close: [], kept: [] };
  return serverCall('idle_sessions', { afterMs, archive });
}

/** Closes these sessions, each checked again first, and with `archive` archives them. */
export async function closeIdleSessions(keys: string[], afterMs: number, archive: boolean): Promise<CloseOutcome[]> {
  if (!inTauri) return [];
  return serverCall('close_idle_sessions', { keys, afterMs, archive });
}

/** The terminal tabs nothing was typed or printed in for `afterMs` (stale.rs). */
export async function staleTerminals(afterMs: number): Promise<StalePlan> {
  if (!inTauri) return { afterMs, tabs: [], fresh: 0 };
  return serverCall('stale_terminals', { afterMs });
}

/** Closes these tabs, each looked at again first. */
export async function closeStaleTerminals(keys: string[], afterMs: number): Promise<StaleOutcome[]> {
  if (!inTauri) return [];
  return serverCall('close_stale_terminals', { keys, afterMs });
}

/** Calls `cb` when File › Close idle sessions… asks this window to show its dialog. */
export function onCloseIdle(cb: () => void): () => void {
  return onWindowEvent('close-idle', () => cb());
}

/** Calls `cb` when File › Close stale terminals… asks this window to show its dialog. */
export function onCloseStale(cb: () => void): () => void {
  return onWindowEvent('close-stale', () => cb());
}

/** A session (or batch of sessions) an agent marked done or archived from the command
 *  (server.rs, agentdone.rs): which, and what was done, saying which session did it. */
export interface AgentDone {
  key: string;
  /** All archived keys when an agent archived several sessions at once; falls back to `[key]`. */
  keys?: string[];
  /** The session that ran the command, when it ran inside one. */
  by?: string;
  title: string;
  message: string;
}

/** Calls `cb` as an agent marks a session done, which no window of yours did. */
export function onAgentDone(cb: (event: AgentDone) => void): () => void {
  return onWindowEvent('agent-done', cb);
}
