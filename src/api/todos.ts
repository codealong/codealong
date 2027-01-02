// Todos, schedules, bots, attachments, local file operations, and drag-and-drop.

import { convertFileSrc } from '@tauri-apps/api/core';
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';
import type { TodoOp } from '../todos';
import type { Attachment, Bot, BotArchived, BotConversation, BotDraft, BotDraftAsk, BotHomeChoice, BotHomePlan, BotMerged, BotNotes, BotOp, BotOpResult, DrawnFace, Harness, HarnessSchedule, PathKind, PendingMove, Profile, Schedule, ScheduleOp, ScheduleTimes, Sent, SentState, TodoSuggested } from '../types';
import { appCall, serverCall, inPreview, inTauri } from './core';

/** A change to a todo or the labels. Resolves with the time of the first board that shows it. */
export async function todoOp(op: TodoOp): Promise<number> {
  if (!inTauri) return 0;
  return serverCall('todo_op', { op });
}

/** What Jev suggests for a todo being written: its project, labels and what it waits on. */
export async function suggestTodo(id: string | null, title: string, description: string, project: string): Promise<TodoSuggested> {
  if (!inTauri) throw new Error('Suggestions need the app.');
  return serverCall('suggest_todo', { id, title, description, project });
}

/** Says a todo doesn't look done after all, until something linked to it moves on. */
export async function dismissTodoHint(id: string): Promise<void> {
  if (!inTauri) return;
  await serverCall('dismiss_todo_hint', { id });
}

/** A change to the schedules: what it came to (the schedule saved). The board shows it once the
 *  engine reads the file again. */
export async function scheduleOp(op: ScheduleOp): Promise<unknown> {
  if (!inTauri) return null;
  return serverCall('schedule_op', { op });
}

export function botMoveStatus(bot: string): Promise<PendingMove | null> {
  return serverCall('bot_move_status', { bot });
}

export function cancelBotMove(bot: string, ticket: string): Promise<string> {
  return serverCall('cancel_bot_move', { bot, ticket });
}

/** Checks the destination again on commit. A successful request queues the handoff. */
export function botHome(choice: BotHomeChoice): Promise<BotHomePlan> {
  return serverCall('bot_home', { choice });
}

/** Wake schedules read from their current home. Saving returns the updated list. */
export function botSchedules(bot: string, save: Schedule | null = null): Promise<Schedule[]> {
  return serverCall('bot_schedules', { bot, save });
}

/** A linked bot's settings, read from its home machine; with `save`, saved there first (what may
 *  change from here: bots/home.rs `edit_bot`). Answers the bot as its home has it. */
export function botSettings(bot: string, save: Bot | null = null): Promise<Bot> {
  return serverCall('bot_settings', { bot, save });
}

/** A linked bot's notes, read from its home machine. A bot's here are its `notes` file (`fileText`). */
export function botNotes(bot: string): Promise<BotNotes> {
  return serverCall('bot_notes', { bot });
}

/** A change to the bots (bots/mod.rs `Op`): what it came to. The board shows it once the engine
 *  reads bots.json again. A bot saved with a picture drawn in its settings (`face`) wears it. */
export async function botOp(op: BotOp, face: DrawnFace | null = null): Promise<BotOpResult | null> {
  if (!inTauri) return null;
  return serverCall('bot_op', { op, face });
}

/** Sends a user message to a bot (local or linked), letting the engine choose live session
 *  delivery vs `Op::Send` at send time (`calls.rs` `send_to_bot`). */
export async function deliverToBot(id: string, text: string, now = false): Promise<Sent> {
  if (!inTauri) return { message: 'Not sent (preview mode).', opened: false };
  return serverCall('send_to_bot', { id, text, now });
}

/** Your click on the choice of a bot's ask that merges a PR (calls.rs `bot_merge`), the ask as
 *  shown at `head`: Codealong merges it, or puts it in its queue, under your GitHub sign-in when
 *  GitHub says it may. A refusal is the error, which says why; the ask stays open. */
export async function botMerge(bot: string, ask: string, head: string): Promise<BotMerged> {
  if (!inTauri) throw new Error('Merging needs the app.');
  return serverCall('bot_merge', { bot, ask, head });
}

/** Your click on the choice of a bot's ask that archives idle sessions (calls.rs `bot_archive`):
 *  Codealong re-checks each checked session on the live board, archives the ones still idle and
 *  unchanged in one batch, and records your answer. A refusal is the error; the ask stays open. */
export async function botArchive(bot: string, ask: string, keys: string[]): Promise<BotArchived> {
  if (!inTauri) throw new Error('Archiving needs the app.');
  return serverCall('bot_archive', { bot, ask, keys });
}

/** Checks which boundary groups keep `session` from `bot` (Put under bot), or a new session on
 *  `account` (calls.rs `bot_boundary_check`). */
export async function botBoundaryCheck(bot: string, session: string | null = null, account: string | null = null): Promise<{ boundaries: string[] }> {
  if (!inTauri) return { boundaries: [] };
  return serverCall('bot_boundary_check', { bot, session, account });
}

/** Puts an existing local session under a bot as its helper (calls.rs `attach_bot_session`),
 *  reporting its turns to the bot as they finish, and optionally wakes the bot with a handoff
 *  message (and an optional note). With `allowBoundary`, also lets the bot (across its future
 *  sessions while attached) read the session across its boundary. */
export async function attachBotSession(
  bot: string,
  session: string,
  note: string | null = null,
  wake = true,
  allowBoundary = false,
): Promise<number | null> {
  if (!inTauri) return null;
  return serverCall('attach_bot_session', allowBoundary ? { bot, session, note, wake, allowBoundary } : { bot, session, note, wake });
}

/** A page of a bot's conversation (bots/voice.rs): its last `limit` entries, or those before its
 *  `before`th. */
export async function botConversation(bot: string, before: number | null, limit: number): Promise<BotConversation> {
  if (!inTauri) return { entries: [], start: 0 };
  return serverCall('bot_conversation', { bot, before, limit });
}

/** Works out a new bot from what you say it should take care of (calls.rs `draft_bot`): what New
 *  bot's page fills in with, nothing made of it. Takes some seconds. */
export async function draftBot(ask: BotDraftAsk): Promise<BotDraft> {
  if (!inTauri) throw new Error('Codealong works it out.');
  return serverCall('draft_bot', { ask });
}

/** Draws a bot's face now, from its name and standing prompt and what you ask for (`ask`), by the
 *  account that draws emblems (calls.rs `draw_bot_face`): the picture, to pick. Takes as long as
 *  the drawing does, a minute or so. */
export async function drawBotFace(bot: Bot, ask: string | null): Promise<DrawnFace> {
  if (!inTauri) throw new Error('Codealong draws it.');
  return serverCall('draw_bot_face', { bot, ask });
}

/** The emoji Bot settings offers a bot as it's named, likeliest first, those your other bots
 *  wear last (emblems.rs `suggest_for_bot`). */
export async function botEmoji(bot: Bot): Promise<string[]> {
  if (!inTauri) return [];
  return serverCall('bot_emoji', { bot });
}

/** What a new bot that keeps watch over `project` (null: All projects) is made as, for Bot settings
 *  to fill in as it's picked (calls.rs `bot_template`). */
export async function botTemplate(project: string | null): Promise<Bot | null> {
  if (!inTauri) return null;
  return serverCall('bot_template', { project });
}

/** The schedules the harnesses keep themselves (schedules/harnesses.rs), read as asked. */
export async function harnessSchedules(): Promise<HarnessSchedule[]> {
  if (!inTauri) return [];
  return serverCall('harness_schedules');
}

/** Opens a schedule a harness keeps in its app, by the link it gave. */
export async function openHarnessLink(harness: Harness, url: string): Promise<void> {
  if (!inTauri) return;
  await appCall('open_harness_link', { harness, url });
}

/** A schedule's time as it's being written: in words, its next few times, or why it can't be read. */
export async function scheduleTimes(rule: string): Promise<ScheduleTimes> {
  if (!inTauri) return { words: rule, next: [] };
  return appCall('schedule_times', { rule });
}

/** Keeps a pasted or picked file and says how text refers to it. The bytes go as they are,
 *  not as JSON, and the name in a header. */
export async function saveAttachment(file: Blob, name: string): Promise<Attachment> {
  if (!inTauri) throw new Error('Attachments need the app.');
  return appCall('save_attachment', new Uint8Array(await file.arrayBuffer()), { headers: { 'x-name': encodeURIComponent(name) } });
}

/** Keeps a copy of a file dropped from the Finder. */
export async function importAttachment(path: string): Promise<Attachment> {
  if (!inTauri) throw new Error('Attachments need the app.');
  return appCall('import_attachment', { path });
}

/** Opens the system's file picker attached to this window: the paths of the files picked, none when
 *  cancelled. `importAttachment` keeps each. */
export async function pickFiles(): Promise<string[]> {
  if (!inTauri) return [];
  return (await appCall('pick_files')) ?? [];
}

/** The text with each attachment as its full path, for pasting into an agent. */
export async function expandAttachments(text: string): Promise<string> {
  if (!inTauri) return text;
  return appCall('expand_attachments', { text });
}

/** Opens a kept attachment in the app that opens its kind (Preview for an image, say). */
export async function openAttachment(path: string): Promise<void> {
  if (!inTauri) return;
  await appCall('open_attachment', { path });
}

/** Puts a picture a window shows on the clipboard as a picture (Copy image): a kept one
 *  (`images/<name>`) or one a conversation names on this Mac. */
export async function copyImage(path: string): Promise<void> {
  if (!inTauri) return;
  await appCall('copy_image', { path });
}

/** Opens a file a conversation names, on this Mac, in the app that opens its kind; one opening
 *  would run is shown in the Finder instead (launch.rs `open_file`). */
export async function openFile(path: string): Promise<void> {
  if (!inTauri) return;
  await appCall('open_file', { path });
}

/** Shows a file a conversation names in the Finder, selected. */
export async function revealFile(path: string): Promise<void> {
  if (!inTauri) return;
  await appCall('reveal_file', { path });
}

/** Opens a file a conversation names in your editor (`[apps] editor`), at `line` where it has one. */
export async function editFile(path: string, line: number | null): Promise<void> {
  if (!inTauri) return;
  await appCall('edit_file', { path, line });
}

/** Your editor, as a file's menu names it in Open in. */
export async function yourEditor(): Promise<Profile> {
  if (!inTauri) return { id: 'cursor', name: 'Cursor' };
  return appCall('your_editor');
}

/** Opens a new terminal in your terminal app (`[apps] terminal`) at `path`, or at its parent
 *  folder when `path` is a file. */
export async function terminalFile(path: string): Promise<void> {
  if (!inTauri) return;
  await appCall('terminal_file', { path });
}

/** Your terminal (`[apps] terminal`), as a file's menu names it. */
export async function yourTerminal(): Promise<Profile> {
  if (!inTauri) return { id: 'terminal', name: 'Terminal' };
  return appCall('your_terminal');
}

/** What each path is on this Mac, a file, a folder or nothing (launch.rs `path_kinds`). */
export async function pathKinds(paths: string[]): Promise<(PathKind | null)[]> {
  if (!inTauri) return paths.map(() => null);
  return appCall('path_kinds', { paths });
}

/** Where a window loads a kept image from. One a session on another device refers to is that
 *  device's (`from`, its short id; for the picture beside a teammate's session, its key:
 *  teammates.ts `pictureFrom`), which the engine asks for when it isn't here too
 *  (lib.rs `serve_image`); `again` counts the times it's asked anew after it didn't come, so
 *  WebKit doesn't answer from its first try. A preview serves them from ./images. */
export function imageUrl(name: string, from: string | null = null, again = 0): string {
  if (!inTauri || inPreview) return `./images/${name}`;
  return `codealong-image://localhost/${name}${from ? `?from=${encodeURIComponent(from)}${again ? `&again=${again}` : ''}` : ''}`;
}

/** What each file a session sent you is on this Mac (sentfiles.rs `states`), each only looked up. */
export async function sentFiles(paths: string[]): Promise<SentState[]> {
  if (!inTauri) return paths.map(() => 'here');
  return appCall('sent_files', { paths });
}

/** Where a window loads a picture, film or recording a session sent you, to show it in place
 *  (sentfiles.rs): its full path, as one piece, in the form the platform's webview takes. `at` is
 *  the call that sent it: an agent often sends a file again once it's changed it, and a later
 *  call's loads anew rather than from what WebKit kept of an earlier one. `asked` says you asked
 *  for one macOS asks about first. A preview serves them from ./files. */
export function sentFileUrl(path: string, at: number, asked: boolean): string {
  if (!inTauri || inPreview) return `./files/${encodeURIComponent(path)}`;
  return `${convertFileSrc(path, 'codealong-file')}?at=${at}${asked ? '&asked=1' : ''}`;
}

/** Calls `cb` with the paths of files dropped on this window and where they landed. */
export function onFileDrop(cb: (paths: string[], at: { x: number; y: number }) => void): () => void {
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void getCurrentWebviewWindow()
    .onDragDropEvent((e) => {
      if (e.payload.type !== 'drop') return;
      // Tauri reports physical pixels; the page works in CSS pixels. WebKit's devicePixelRatio
      // has the page's zoom in it (2.5 on a Retina screen at 125%, checked 2026-10-06).
      const scale = window.devicePixelRatio || 1;
      cb(e.payload.paths, { x: e.payload.position.x / scale, y: e.payload.position.y / scale });
    })
    .then((u) => {
      if (cancelled) u();
      else unlisten = u;
    });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}
