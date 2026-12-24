// Your other devices (src-tauri/crates/engine/src/peers.rs): their worktrees and sessions come in with
// `@<short>:` in front of every lane id and session key, so which device something is on can be
// read off its key, and a click on it goes back to that device.

import { agoPhrase } from './format';
import { unattended } from './lanes';
import type { Board, BotItem, DevicesCfg, DeviceView, DevicesView, Lane, Session } from './types';

/** The short id of the device a lane id or session key is on; null when it's this device's. */
export function shortOf(key: string): string | null {
  if (!key.startsWith('@')) return null;
  const end = key.indexOf(':');
  return end > 1 ? key.slice(1, end) : null;
}

/** A remote conversation remains readable while sending needs an update or permission. */
export function replyUnavailable(d: DeviceView | null | undefined, bot: boolean): string | null {
  if (!d) return null;
  if (!d.online) return `${d.name} isn't connected, so nothing can reach this session from here right now.`;
  if (bot && !d.delegation) return `Update Codealong on ${d.name} to write to its bots from here.`;
  if (!d.remoteControl) return `To send from here, turn on “Let my linked devices act on sessions here” in Settings › Devices on ${d.name}.`;
  return null;
}

/** Whether a linked device is connected, and how, or when it last was. */
export function connectionWords(d: Pick<DeviceView, 'online' | 'via' | 'lastSeen'>, now: number): string {
  if (d.online) return d.via === 'iroh' ? 'Connected through iroh' : 'Connected on your tailnet';
  return d.lastSeen ? `Last seen ${agoPhrase(d.lastSeen, now)}` : 'Not connected';
}

/** Why another device's screen can't be opened from here, where it can't: the engine says where it
 *  is (peers/view.rs `screen_of`) only for a Mac that's up on your tailnet. */
export function screenUnavailable(d: Pick<DeviceView, 'name' | 'online' | 'screen'>): string | null {
  if (d.screen) return null;
  return d.online ? 'Screen sharing opens from here for a Mac on your tailnet.' : `${d.name} is away.`;
}

/** The linked device a lane id or session key is on, when it's another device's. */
export function deviceOf(devices: DevicesView | null | undefined, key: string): DeviceView | null {
  const short = shortOf(key);
  if (!short || !devices) return null;
  return devices.devices.find((d) => d.short === short) ?? null;
}

/** Which devices' work the views show: the ones picked, `here` for this one and the others by
 *  short id. None picked shows every device's. */
export type DeviceFilter = readonly string[];

/** This device's worktrees and the linked devices', as the filter says. */
export function withDevices(here: Lane[], there: Lane[], picked: DeviceFilter): Lane[] {
  if (picked.length === 0) return there.length === 0 ? here : here.concat(there);
  const mine = picked.includes('here') ? here : [];
  const theirs = there.filter((l) => picked.includes(shortOf(l.id) ?? ''));
  return theirs.length === 0 ? mine : mine.concat(theirs);
}

/** Of your other devices' worktrees, the ones the windows that float list beside this device's, as
 *  the bar's feed has them (barfeed.rs `feed`): those of the devices connected now, unless
 *  `[devices] in_bar` is off. One that's away can't be answered from here. */
export function floatingLanes(cfg: DevicesCfg | undefined, lanes: Lane[]): Lane[] {
  if (!cfg?.enabled || cfg.in_bar === false) return [];
  return lanes.filter((l) => l.device?.online);
}

/** The bots of those devices, which come with their sessions: what each says it's at and asks you
 *  (`BotCard` in codealong-peer). */
export function floatingBots(cfg: DevicesCfg | undefined, devices: DevicesView | null): BotItem[] {
  if (!cfg?.enabled || cfg.in_bar === false) return [];
  return (devices?.bots ?? []).filter((b) => deviceOf(devices, b.id)?.online);
}

/** `board` with your other devices' bots (`theirs`) after its own, by ids with their device's
 *  (`@mini:watch`), as their sessions name them; the same board where there are none. */
export function withBots<B extends Pick<Board, 'bots'>>(board: B, theirs: readonly BotItem[]): B {
  return theirs.length === 0 ? board : { ...board, bots: [...(board.bots ?? []), ...theirs] };
}

/** How many of a device's sessions need you, for its row in the sidebar. */
export function needsOn(lanes: Lane[], short: string | null): number {
  return countOn(lanes, short, (s) => s.status === 'needs' || s.status === 'error');
}

/** How many of a device's sessions are working, for its row in the sidebar. */
export function workingOn(lanes: Lane[], short: string | null): number {
  return countOn(lanes, short, (s) => s.status === 'working');
}

/** A helper or a headless run counts only once it needs you, as in the status filters' counts
 *  (lanes.ts `inStatus`): a judge's runs a minute aren't agents at work. */
function countOn(lanes: Lane[], short: string | null, counts: (s: Session) => boolean): number {
  return lanes.filter((l) => shortOf(l.id) === short).reduce((n, l) => n + l.sessions.filter((s) => !s.visitor && !s.archived && !unattended(s) && counts(s)).length, 0);
}

/** Codealong for iPhone's source. It isn't on the App Store yet, so you build it with Xcode and
 *  install it on your phone yourself, as its README says. */
export const IPHONE_REPO = 'github.com/codealong/codealong-ios';

/** A device's name as its badge shows it: without its owner's name in front, so "Sam’s MacBook
 *  Pro" reads "MacBook Pro". */
export function deviceLabel(name: string): string {
  return name.replace(/^[^\s’']+[’']s\s+(?=\S)/, '') || name;
}

/** The machine a bot or session lives on, by name, where that's another of yours; none for this one's. */
export function machineOf(devices: DevicesView | null | undefined, id: string): string | undefined {
  if (!shortOf(id)) return undefined;
  const d = deviceOf(devices ?? null, id);
  return d ? deviceLabel(d.name) : 'its own machine';
}

/** A remote helper's owner is a session or a stable bot id on its home machine. Resolve it
 *  against the current cards every time either half changes, including after a bot rotates. */
export function linkedSessions(board: Board | null, devices: DevicesView | null, there: Lane[]) {
  if (!board || !devices?.enabled) return { board, deviceLanes: there };
  const remote = devices.bots ?? [];
  const bots = withBots(board, remote).bots;
  const home = devices.me.short;
  const resolve = (address: string) => {
    const short = shortOf(address);
    if (!short) return address;
    const key = address.slice(short.length + 2);
    const prefix = short === home ? '' : `@${short}:`;
    if (!key.startsWith('bot:')) return prefix + key;
    const id = prefix + key.slice(4);
    return bots?.find((b) => b.id === id)?.session ?? `bot:${id}`;
  };
  const moved = new Map<string, string>();
  for (const b of bots ?? []) {
    for (const key of b.carried ?? []) moved.set(key, b.session ?? `bot:${b.id}`);
  }
  const needsParent = (s: Session) => !!s.delegation || moved.has(s.key);
  // Each parent’s engine has already counted its reporting helpers, including linked ones.
  const update = (s: Session): Session => {
    const carried = moved.get(s.key);
    if (!s.helper || s.helper.yours || (!carried && (!s.delegation || !s.helper.parent))) return s;
    const parent = carried ?? resolve(s.helper.parent!);
    const origin = s.origin && s.origin.key === s.helper.parent ? { ...s.origin, key: parent } : s.origin;
    return { ...s, origin, helper: { ...s.helper, parent } };
  };
  const project = (lanes: Lane[]) => lanes.map((l) =>
    l.sessions.some(needsParent) ? { ...l, sessions: l.sessions.map(update) } : l);
  const here = board.lanes.some((l) => l.sessions.some(needsParent));
  return { board: remote.length || here ? { ...board, bots, lanes: here ? project(board.lanes) : board.lanes } : board, deviceLanes: project(there) };
}
