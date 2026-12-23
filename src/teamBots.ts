// The bots your teams share (engine sharing/teambots.rs): each has one name and set of instructions,
// and everyone runs a copy of their own. Read while anything shows them, one read for all of it, and
// again once you change one here (`refreshTeamBots`). What a bot's settings, the sidebar and a
// team's threads work out of them is here too, as plain functions.

import { useSyncExternalStore } from 'react';
import { teamBots as read } from './api';
import { ALL_PROJECTS } from './quick';
import type { Bot, BotTeam, TeamBot, TeamMemory, TeamMessage } from './types';

const EVERY_MS = 6000;
let known: { teams: readonly BotTeam[]; bots: readonly TeamBot[] } = { teams: [], bots: [] };
let seen = '';
let asked = 0;
let timer: ReturnType<typeof setTimeout> | undefined;
const listeners = new Set<() => void>();

/** Reads them again now. A failed read keeps what was last read: Team says what's wrong with it. */
export async function refreshTeamBots(): Promise<void> {
  const mine = ++asked;
  try {
    const got = await read();
    // Nothing to say, from a server that has no teams to read.
    if (mine !== asked || !got) return;
    const text = JSON.stringify(got);
    if (text === seen) return;
    seen = text;
    known = got;
    listeners.forEach((l) => l());
  } catch {
    // Read again in a moment.
  }
}

function subscribe(l: () => void): () => void {
  listeners.add(l);
  if (listeners.size === 1) {
    const again = () => void refreshTeamBots().finally(() => {
      if (listeners.size) timer = setTimeout(again, EVERY_MS);
    });
    clearTimeout(timer);
    again();
  }
  return () => {
    listeners.delete(l);
    if (!listeners.size) clearTimeout(timer);
  };
}

export function useTeamBots(): readonly TeamBot[] {
  return useSyncExternalStore(subscribe, () => known.bots, () => known.bots);
}

/** The projects with a team here, and your name in each. */
export function useBotTeams(): readonly BotTeam[] {
  return useSyncExternalStore(subscribe, () => known.teams, () => known.teams);
}

/** Your copy of a shared bot, on whichever of your computers: since when you have had one. */
export function yourCopy(b: TeamBot) {
  return b.people.find((p) => p.who.mine && p.since != null);
}

/** The shared bots of `project` (every one's, under All projects) you have no copy of. */
export function toAdd(all: readonly TeamBot[], project: string): TeamBot[] {
  return all.filter((b) => !yourCopy(b) && (project === ALL_PROJECTS || b.project === project));
}

/** The shared bot `bot` is your copy of. */
export function teamBotOf(all: readonly TeamBot[], bot: Pick<Bot, 'shared'> | null | undefined): TeamBot | undefined {
  const of = bot?.shared;
  return of ? all.find((b) => b.id === of.id && b.room === of.room) : undefined;
}

/** Where your copy stands on the shared instructions: going by them as they are, or behind a change
 *  that waits for you (`new`) or that you chose not to take (`passed`). */
export function standing(b: TeamBot, bot: Pick<Bot, 'shared'>): 'current' | 'new' | 'passed' {
  if (!bot.shared || bot.shared.version === b.version) return 'current';
  return bot.shared.passed === b.version ? 'passed' : 'new';
}

/** The names in a list as a sentence has them. */
export function names(list: string[]): string {
  return list.length < 2 ? list.join('') : `${list.slice(0, -1).join(', ')} and ${list[list.length - 1]}`;
}

/** Who shares a bot you haven't added, and who has it too. */
export function sharedWords(b: TeamBot): string {
  const others = b.people.filter((p) => p.since != null && !p.who.mine && p.who.person !== b.sharedBy.person).map((p) => p.who.name);
  const by = `Shared by ${b.sharedBy.mine ? 'you' : b.sharedBy.name}`;
  return others.length ? `${by} · ${names(others)} ${others.length === 1 ? 'has' : 'have'} a copy too` : by;
}

/** Whether a bot's answer in a thread (teamMentions.ts `botAnswer`) is a shared bot's: every copy
 *  answers under one id, the start of the shared bot's (engine network/copies.rs `answers_as`). */
export function answeredBy(all: readonly TeamBot[], id: string): TeamBot | undefined {
  return all.find((b) => b.id.slice(0, 32) === id);
}

/** What copies added to team memory in the thread `root` starts, by the bot's answer it shows under:
 *  the latest that copy had given by then, else its first after, among `messages`. */
export function learnedIn(all: readonly TeamBot[], root: string, messages: readonly TeamMessage[], answers: (m: TeamMessage) => string | null, samePerson: (computer: string, person: string) => boolean): Map<string, TeamMemory[]> {
  const out = new Map<string, TeamMemory[]>();
  for (const b of all) {
    for (const k of b.memory) {
      if (k.byHand || !k.thread || !root.startsWith(k.thread)) continue;
      const own = messages.filter((m) => answers(m) === b.id.slice(0, 32) && samePerson(m.author, k.who.person));
      const under = own.filter((m) => m.at <= k.at).pop() ?? own[0];
      if (under) out.set(under.id, [...(out.get(under.id) ?? []), k]);
    }
  }
  return out;
}

/** What in a bot's instructions only fits the person sharing it: folders under someone's home, and
 *  their own name (`mine`, whole or its first word). Each once, in the order it comes. */
export function onlyYours(text: string, mine: readonly string[]): string[] {
  const found: { at: number; word: string }[] = [];
  for (const m of text.matchAll(/(?:~|\/Users\/[^\s/`'")]+|\/home\/[^\s/`'")]+)(?:\/[^\s,;:`'")\]]*)*/g)) {
    const word = m[0].replace(/[./]+$/, '');
    if (word.length > 1) found.push({ at: m.index, word });
  }
  const called = [...new Set(mine.flatMap((n) => [n.trim(), n.trim().split(/\s+/)[0]]))].filter((n) => n.length > 1);
  for (const name of called.sort((a, b) => b.length - a.length)) {
    const at = new RegExp(`(?<![\\p{L}\\p{N}_@/.-])${name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}(?![\\p{L}\\p{N}_/-])`, 'gu');
    for (const m of text.matchAll(at)) {
      if (!found.some((f) => m.index >= f.at && m.index < f.at + f.word.length)) found.push({ at: m.index, word: m[0] });
    }
  }
  return [...new Set(found.sort((a, b) => a.at - b.at).map((f) => f.word))];
}

/** Instructions with each sentence that names one of `words` taken out, and those sentences, which go
 *  with your copy: a line at a time, so a list stays one. */
export function moveOut(text: string, words: readonly string[]): { shared: string; own: string } {
  const moved: string[] = [];
  const kept: string[] = [];
  for (const line of text.split('\n')) {
    if (!words.some((w) => line.includes(w))) {
      kept.push(line);
      continue;
    }
    const lead = /^\s*(?:[-*+]|\d+[.)])\s+/.exec(line)?.[0] ?? '';
    const parts = line.slice(lead.length).split(/(?<=[.!?])\s+(?=\p{Lu}|`)/u);
    const theirs = parts.filter((p) => words.some((w) => p.includes(w)));
    const rest = parts.filter((p) => !theirs.includes(p));
    moved.push(lead.trimStart() + theirs.join(' '));
    if (rest.length) kept.push(lead + rest.join(' '));
  }
  return { shared: kept.join('\n').replace(/\n{3,}/g, '\n\n').trim(), own: moved.join('\n').trim() };
}

/** The points a bot's notes make, one a line, for picking what the team's memory starts with: its
 *  list items, a sentence or two each, none twice. */
export function points(notes: string, most = 40): string[] {
  const out: string[] = [];
  for (const line of notes.split('\n')) {
    const said = /^\s*(?:[-*+]|\d+[.)])\s+(?:\[[ xX]\]\s+)?(.+)$/.exec(line)?.[1].trim();
    if (said && said.length >= 12 && said.length <= 400 && !out.includes(said)) out.push(said);
    if (out.length === most) break;
  }
  return out;
}

export interface Change {
  kind: 'same' | 'old' | 'new';
  text: string;
}

/** What changed between two versions of instructions, by their sentences and lines, in order. */
export function changes(from: string, to: string): Change[] {
  const cut = (t: string) => t.split(/(?<=[.!?])\s+(?=\p{Lu})|\n+/u).map((s) => s.trim()).filter(Boolean);
  const [a, b] = [cut(from), cut(to)];
  // The longest run of parts both have, worked out from the end.
  const best = Array.from({ length: a.length + 1 }, () => new Array<number>(b.length + 1).fill(0));
  for (let i = a.length - 1; i >= 0; i--) for (let j = b.length - 1; j >= 0; j--) best[i][j] = a[i] === b[j] ? best[i + 1][j + 1] + 1 : Math.max(best[i + 1][j], best[i][j + 1]);
  const out: Change[] = [];
  let [i, j] = [0, 0];
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) {
      out.push({ kind: 'same', text: a[i] });
      i++;
      j++;
    } else if (i < a.length && (j === b.length || best[i + 1][j] >= best[i][j + 1])) out.push({ kind: 'old', text: a[i++] });
    else out.push({ kind: 'new', text: b[j++] });
  }
  return out;
}
