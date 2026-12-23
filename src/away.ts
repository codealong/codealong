// Why nothing reaches another of your devices from here just now, and what the panels of what's on
// it say of that: the line that ends a conversation cut off by it (ui/AwayLine.tsx), the box, which
// keeps what you write until it can go (ui/AwayBox.tsx), and what's done to it from its strip or head, which
// waits for it (ui/SessionPanel.tsx). The engine says when it's this machine that reaches nothing
// (`DeviceView.cutOff`, peers/view.rs), so no window works that out for itself.

import { agoPhrase } from './format';
import type { DeviceView } from './types';

/** `away`: it isn't connected. `tailnet`, `internet`: this machine is the one that's off them.
 *  `unlinked`: it's connected, and doesn't have this machine linked, so it answers nothing. */
export type AwayWhy = 'away' | 'tailnet' | 'internet' | 'unlinked';

export interface Away {
  why: AwayWhy;
  /** The device's name, whole. */
  name: string;
  lastSeen: number | null;
}

/** Why nothing reaches the device from here; null while it can be reached, and for this one's own. */
export function awayOf(d: Pick<DeviceView, 'name' | 'online' | 'lastSeen' | 'linkedBack' | 'cutOff'> | null | undefined): Away | null {
  if (!d || (d.online && d.linkedBack)) return null;
  return { why: d.online ? 'unlinked' : (d.cutOff ?? 'away'), name: d.name, lastSeen: d.lastSeen ?? null };
}

/** What happened to it, for the line across the end of a conversation. */
export function awayLine(a: Away, now: number): string {
  if (a.why === 'tailnet') return 'This Mac isn’t on your tailnet';
  if (a.why === 'internet') return 'This Mac isn’t online';
  if (a.why === 'unlinked') return `${a.name} doesn’t have this Mac linked any more`;
  return a.lastSeen ? `${a.name} went away ${agoPhrase(a.lastSeen, now)}` : `${a.name} is away`;
}

/** What shows of a conversation while its device is away: nothing, only its last words, as the
 *  board has them, or its last page. */
export type AwayShown = 'nothing' | 'words' | 'page';

/** What that means for the conversation, under the line, and whether Settings › Devices is where
 *  it's put right; null where the line says it all. */
export function awayMeans(a: Away, shown: AwayShown, working: boolean): { text: string; devices: boolean } | null {
  if (a.why === 'unlinked') return { text: 'Unlink it here, then link again.', devices: true };
  if (a.why !== 'away') return { text: `${a.name} can’t be reached until it is.`, devices: true };
  if (shown === 'nothing') return { text: 'The conversation shows as soon as it’s back.', devices: false };
  if (shown === 'words') return { text: 'The rest of the conversation shows as soon as it’s back.', devices: false };
  return working ? { text: 'The session was working then, and may still be.', devices: false } : null;
}

/** When it can be reached again, after "once" or "until". */
function again(a: Away): string {
  return a.why === 'away' ? 'it’s back' : a.why === 'unlinked' ? 'it’s linked again' : 'it’s connected';
}

/** What the empty box says: that you can write now, an answer to what it `asks` you. */
export function awayHint(a: Away, asks: boolean): string {
  return asks ? `Write your answer now, send it once ${again(a)}` : `Write now, send once ${again(a)}`;
}

/** What the box says of what's in it. */
export function awayKept(a: Away): string {
  return `Kept as a draft until ${again(a)}`;
}

/** Why Send doesn't, for its tooltip. */
export function awaySends(a: Away): string {
  return `Send works once ${a.name} is ${again(a).replace('it’s ', '')}`;
}

/** Why what's done to a session doesn't, for the strip's buttons. */
export function awayActs(a: Away): string {
  const why = a.why === 'away' ? `${a.name} is away` : a.why === 'unlinked' ? `${a.name} doesn’t have this Mac linked` : `${a.name} can’t be reached`;
  return `${why}, and it keeps its own sessions: this works once ${again(a)}`;
}

/** At the top of what shows of a conversation that has more before it. */
export function earlierWords(a: Away | null): string {
  return a ? `Earlier messages are on ${a.name}` : 'Loading earlier…';
}
