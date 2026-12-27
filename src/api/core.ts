// Shared Tauri IPC bridge, event helpers, and window utilities used by src/api/*.ts.
// Outside Tauri (a browser preview of a snapshot), actions are no-ops and reads fall back
// to static JSON snapshots.

import { invoke as tauriInvoke, type InvokeArgs, type InvokeOptions } from '@tauri-apps/api/core';
import { emit, listen } from '@tauri-apps/api/event';
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';
import type { AppCommandName, AppCommands, AppEventName, AppEvents, ServerCommandName, ServerCommands } from '../wire/commands';
import type { FieldOk } from '../testing/wireCompat';
import type { Notice, PointerProbe } from '../types';
import { pageZoom } from '../zoom';

export const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

/** A browser preview of the UI (scripts/preview.sh), where Tauri's IPC is a stand-in. */
export const inPreview = typeof window !== 'undefined' && '__CODEALONG_PREVIEW__' in window;

type ServerArgs<K extends ServerCommandName> = [ServerCommands[K]['args']] extends [Record<string, never>] ? [] : [args: ServerCommands[K]['args']];

type WireResult<K extends ServerCommandName, R> = FieldOk<ServerCommands[K]['result'], R> extends true ? R : { readonly __wireMismatch: FieldOk<ServerCommands[K]['result'], R> };

/** Calls a server command from `calls.rs` (`calls!`), checking its name, arguments, and return
 *  shape against the manifest generated in `src/wire/commands.ts`. */
export function serverCall<K extends ServerCommandName, R = ServerCommands[K]['result']>(cmd: K, ...args: ServerArgs<K>): Promise<R | WireResult<K, R>> {
  return tauriInvoke<R>(cmd, args[0] as InvokeArgs | undefined);
}

type RawByteArgs = Uint8Array | ArrayBuffer;

type AppArgs<K extends AppCommandName> = [AppCommands[K]['args']] extends [Record<string, never>]
  ? []
  : [AppCommands[K]['args']] extends [RawByteArgs]
    ? [args: AppCommands[K]['args'], options?: InvokeOptions]
    : Record<never, never> extends AppCommands[K]['args']
      ? [args?: AppCommands[K]['args'], options?: InvokeOptions]
      : [args: AppCommands[K]['args'], options?: InvokeOptions];

type AppWireResult<K extends AppCommandName, R> = FieldOk<AppCommands[K]['result'], R> extends true ? R : { readonly __wireMismatch: FieldOk<AppCommands[K]['result'], R> };

/** Calls an app-side Tauri command registered in `src-tauri/src/app_commands.rs` (`app_commands!`),
 *  checking its name, arguments, and return shape against `AppCommands` in `commands.ts`. */
export function appCall<K extends AppCommandName, R = AppCommands[K]['result']>(cmd: K, ...args: AppArgs<K>): Promise<R | AppWireResult<K, R>> {
  return tauriInvoke<R>(cmd, args[0] as InvokeArgs | undefined, args[1]);
}

type EventPayloadOk<K extends AppEventName, T> = [unknown] extends [AppEvents[K]] ? true : FieldOk<AppEvents[K], T>;

type EventRest<K extends AppEventName, T> = EventPayloadOk<K, T> extends true ? [listening?: () => void] : [__wireMismatch: EventPayloadOk<K, T>];

/** Listens for an event sent to this window only (`emit_to` or `emitTo`); a plain `listen`
 *  would hear ones sent to any window. Returns an unsubscribe function. */
export function onWindowEvent<K extends AppEventName, T = AppEvents[K]>(name: K, cb: (payload: T) => void, ...rest: EventRest<K, T>): () => void {
  const listening = rest[0] as (() => void) | undefined;
  if (!inTauri) return () => {};
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void getCurrentWebviewWindow()
    .listen<T>(name, (e) => cb(e.payload))
    .then((u) => {
      if (cancelled) return u();
      unlisten = u;
      listening?.();
    });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Listens for an event broadcast to every window (views.rs `emit`). When `listening` is given,
 *  it runs once the listener is attached (or immediately outside Tauri / on listener failure) so
 *  an initial read made then cannot miss subsequent events. */
export function onServerEvent<K extends AppEventName, T = AppEvents[K]>(name: K, cb: (payload: T) => void, ...rest: EventRest<K, T>): () => void {
  const listening = rest[0] as (() => void) | undefined;
  if (!inTauri) {
    listening?.();
    return () => {};
  }
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void listen<T>(name, (e) => cb(e.payload)).then(
    (u) => {
      if (cancelled) return u();
      unlisten = u;
      listening?.();
    },
    () => {
      if (!cancelled) listening?.();
    },
  );
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** This window's label, which the quick panel reports back to. */
export function windowLabel(): string | null {
  return inTauri ? getCurrentWebviewWindow().label : null;
}

/** This is a window with the board's views, the main one or a project's (lib.rs `shows_board`),
 *  where "the main window" is this one, showing the thing in its own view. */
export function showsBoard(): boolean {
  const label = windowLabel();
  return label === 'main' || !!label?.startsWith('project-');
}

/** A timing line for ~/Library/Logs/Codealong/perf.log, while `[debug] perf_log` is on. */
export function perfMark(line: string): void {
  if (inTauri) void appCall('perf_mark', { line });
}

/** Hands the page its focus again, after a key typed into a text field while WebKit had the page
 *  as unfocused, which hides the text cursor (caret.ts). */
export async function pageUnfocused(): Promise<void> {
  if (inTauri) await appCall('page_unfocused');
}

/** Where the page has the pointer it rests on and its lists scrolled, for the engine to compare
 *  with macOS and WebKit's drawing side (pointerProbe.ts, pointer.rs). */
export async function pointerProbe(probe: PointerProbe): Promise<void> {
  if (inTauri) await appCall('pointer_probe', { probe });
}

/** Pops up a menu made with `Menu.new` at `at` (a spot on the page) or the pointer, and
 *  resolves when it has closed. The window takes points, which a zoomed page's pixels aren't. */
export async function popupMenu(rid: number, at?: { x: number; y: number }): Promise<void> {
  const z = pageZoom();
  await appCall('popup_menu', { rid, at: at ? { Logical: { x: at.x * z, y: at.y * z } } : null });
}

/** Whether this window has the keyboard, as the OS has it (lib.rs `window_keys`). */
export async function windowKeys(): Promise<boolean> {
  return appCall('window_keys');
}

/** Calls `cb` as this window gets the keyboard and as it loses it, as macOS says: Tauri's focus
 *  events, from AppKit's became-key and resigned-key notifications. Not as `document.hasFocus()`
 *  says, which a window that floats keeps true while it doesn't have it, so its page still gets
 *  the pointer (os/windows/macos.rs `is_key`). `listening` once it hears them, as `onBoard`'s: a
 *  read of where the keyboard is (`windowKeys`) is only as new as that. */
export function onWindowKeys(cb: (has: boolean) => void, listening?: () => void): () => void {
  if (!inTauri) {
    listening?.();
    return () => {};
  }
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  void getCurrentWebviewWindow()
    .onFocusChanged((e) => cb(e.payload))
    .then(
      (u) => {
        if (cancelled) u();
        else {
          unlisten = u;
          listening?.();
        }
      },
      // Failing, it hears no events, but the window still asks once.
      () => {
        if (!cancelled) listening?.();
      },
    );
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Tells every window about a change shown ahead of the engine (ahead.ts). */
export function emitAhead<T>(event: T): void {
  if (inTauri) void emit('ahead', event);
}

/** Calls `cb` with what other windows say about their changes shown ahead of the engine. */
export function onAhead<T>(cb: (event: T) => void): () => void {
  return onServerEvent('ahead', cb);
}

/** A notice from a window that doesn't draw them (the bar, the quick panel, the peek…), or its
 *  end, for the windows that do (notices.ts). */
export type WindowNotice = { notice: Notice } | { clear: string };

/** Hands a notice, or its end, to the windows that draw them. */
export function emitNotice(m: WindowNotice): void {
  if (inTauri) void emit('window-notice', m);
}

/** Calls `cb` with the notices other windows hand on, and their ends. */
export function onWindowNotice(cb: (m: WindowNotice) => void): () => void {
  return onServerEvent('window-notice', cb);
}

/** Codealong's website, which Help › Codealong Website opens. */
export const WEBSITE = 'https://www.codealong.com';

/** Help › Codealong Website, sent to the front board window (lib.rs `add_help_menu`). */
export function onWebsiteMenu(cb: () => void): () => void {
  return onWindowEvent('website', () => cb());
}
