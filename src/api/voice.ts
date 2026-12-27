// Voice listening, dictation (push-to-talk), calendar meetings, and meeting notes.

import { emitTo } from '@tauri-apps/api/event';
import type { ListenAsked } from '../listening';
import type { CalendarStatus, CallAnswer, CallNow, CallPlan, Hearing, HearingStatus, KeptMeeting, ListenAsk, ListeningTail, Loudness, MeetingAhead, MeetingFiles, Talk, Talked } from '../types';
import { appCall, serverCall, inTauri, onServerEvent, onWindowEvent } from './core';

/** Has a session listen to what `ask` names (listen.rs), on the Mac it runs on. Rejects with why
 *  when it can't: the microphone isn't allowed, the session waits on you, voice is off. */
export async function startListening(key: string, ask: ListenAsk): Promise<void> {
  if (!inTauri) return;
  await serverCall('listen', { key, on: true, ask });
}

/** Ends a session's listening. Its session is told the last of it. */
export async function stopListening(key: string): Promise<void> {
  if (!inTauri) return;
  await serverCall('listen', { key, on: false });
}

/** Where a session's listening stands, the one that's hearing or else its latest; null for a
 *  session that never listened. */
export async function listeningOf(key: string): Promise<ListeningTail | null> {
  if (!inTauri) return null;
  return (await serverCall('listening', { key })) ?? null;
}

/** Takes the meeting on offer (meetings.rs), with a session that listens and keeps its notes, or
 *  with `take` false passes on it. Taking resolves once the session is hearing. */
export async function answerMeeting(id: string, take: boolean): Promise<{ session?: string } | null> {
  if (!inTauri) return null;
  // Taken, the listening it started, whose `session` is the one that takes its notes.
  return (await serverCall('meeting', { id, take })) ?? null;
}

/** Listen now (meetings.rs `now`): Codealong hears a meeting from this moment, with a session
 *  started for it in `lane`, a worktree's id, or as a chat of its own without one. `meeting` is
 *  the one in your calendar it is, by its id, when it's one; `ask.prompt` is what you typed.
 *  Resolves once the session has the listening; rejects with why when it can't. */
export async function listenNow(now: { meeting?: string; lane?: string; ask: ListenAsk }): Promise<{ session?: string } | null> {
  if (!inTauri) return null;
  return (await serverCall('listen_now', { meeting: now.meeting ?? null, lane: now.lane ?? null, ask: now.ask })) ?? null;
}

/** The meetings in the day ahead, the first to start first: none while they aren't offered. */
export async function meetingsAhead(): Promise<MeetingAhead[]> {
  if (!inTauri) return [];
  return (await serverCall('meetings_ahead')) ?? [];
}

/** Your meetings, the latest first: the folders among them that say which meeting they are. */
export async function keptMeetings(): Promise<KeptMeeting[]> {
  if (!inTauri) return [];
  return (await serverCall('meetings_kept')) ?? [];
}

/** A kept meeting's notes and transcript, by its folder. */
export async function meetingFiles(folder: string): Promise<MeetingFiles> {
  if (!inTauri) return { notes: null, transcript: null };
  return (await serverCall('meeting_files', { folder })) ?? { notes: null, transcript: null };
}

/** Has macOS ask whether Codealong may read your calendar, when it hasn't yet, and says where the
 *  calendar stands. It waits on your answer. */
export async function askForCalendar(): Promise<CalendarStatus | null> {
  if (!inTauri) return null;
  return (await serverCall('calendar_access')) ?? null;
}

/** What this Mac can hear with, and the apps that record or play now. Asks the person nothing. */
export async function hearingStatus(): Promise<HearingStatus | null> {
  if (!inTauri) return null;
  return (await serverCall('hearing')) ?? null;
}

/** Hands a session's Listen… to the main window, brought forward on the session: it has the room
 *  for the dialog, which a card floating over another app doesn't. */
export async function askMainToListen(asked: ListenAsked): Promise<void> {
  if (!inTauri) return;
  await appCall('show_main', { reveal: { kind: 'session', laneId: asked.laneId, key: asked.key } });
  await emitTo('main', 'listen-ask', asked);
}

/** Calls `cb` when another window hands this one a session's Listen…. */
export function onListenAsk(cb: (asked: ListenAsked) => void): () => void {
  return onWindowEvent('listen-ask', cb);
}

/** What the listenings hear, as they hear it: every session's, so a window takes its own. */
export function onHearing(cb: (h: Hearing) => void): () => void {
  return onServerEvent('hearing', cb);
}

/** How loud each source of every session's listening is, while it's heard: a window takes its own. */
export function onHearingLevel(cb: (l: Loudness) => void): () => void {
  return onServerEvent('hearing-level', cb);
}

/** Calls `cb` with a session's key when the notes its listening keeps were written. */
export function onListeningNotes(cb: (session: string) => void): () => void {
  return onServerEvent('listening-notes', (p) => cb(p.session));
}

/** What a key held to talk hears and where it went: for the bar, and for the window its words
 *  are for, which shows them where they'll land (talk.ts). */
export function onTalk(cb: (talk: Talk) => void): () => void {
  return onWindowEvent('talk', cb);
}

/** Talks to what you're looking at without the key held (the quick panel's microphone, a
 *  session's box's): begun with `on`, ended without, as the key held to talk going down and coming
 *  up (dictation.rs). `drop` ends the press of that id (`Talk.id`), however it began and wherever
 *  it has got to, with what it heard put nowhere. Resolves with the id of a press begun, null
 *  otherwise; rejects with why when it can't: voice is off. */
export async function talkTo(on: boolean, drop?: number): Promise<number | null> {
  if (!inTauri) return null;
  return (await appCall('talk', { on, drop: drop ?? null })) ?? null;
}

/** What was said for this window to put where its caret is (talk.ts). */
export function onTalked(cb: (talked: Talked) => void): () => void {
  return onWindowEvent('talked', cb);
}

/** Brings up the window that calls `who` (ui/Call.tsx): a session's key, or a bot's stand-in
 *  (bots.ts `standIn`). */
export async function openCall(who: string): Promise<void> {
  if (!inTauri) return;
  await appCall('open_call', { with: who });
}

/** Who the call window was made to call, for its page as it comes up; null once it's been told. */
export async function callAsked(): Promise<string | null> {
  if (!inTauri) return null;
  return (await appCall('call_asked')) ?? null;
}

/** Calls `cb` as the call window is asked to call someone. */
export function onCallOpen(cb: (who: string) => void): () => void {
  return onWindowEvent('call-open', cb);
}

/** Puts the call window away. */
export async function closeCall(): Promise<void> {
  if (!inTauri) return;
  await appCall('close_call');
}

/** Who a call would be with and on whose voice (the engine's call.rs). Rejects with why when there
 *  can't be one. */
export async function callPlan(who: string): Promise<CallPlan> {
  return serverCall('call_plan', { with: who });
}

/** Calls `who`, `offer` being this page's WebRTC offer. Resolves once its voice has answered. */
export async function callStart(who: string, offer: string): Promise<CallAnswer> {
  return serverCall('call_start', { with: who, offer });
}

/** Says this window is still there. False once the call is over. */
export async function callAlive(id: string): Promise<boolean> {
  return serverCall('call_alive', { id });
}

/** On a talk with your queue: stops something it's about to do or has it done now, by the act's id, or
 *  takes the talk to a row, by its key. */
export async function callQueue(ask: { call: string } & ({ cancel: string } | { now: string } | { show: string })): Promise<void> {
  if (!inTauri) return;
  await serverCall('call_queue', { ask: { cancel: null, now: null, show: null, ...ask } });
}

export async function callEnd(id: string): Promise<void> {
  if (!inTauri) return;
  await serverCall('call_end', { id });
}

/** How the call that's on goes, as it goes, and its end. */
export function onCall(cb: (call: CallNow) => void): () => void {
  return onServerEvent('call', cb);
}
