// Quick-panel bot targets (bots.ts, quick.ts, route.ts): the bots a prompt is offered to by default
// (a project's default bot, by its bare id on this Mac or a linked one, then those you write to
// most) without waiting for the decision model, listing non-archived bots
// (including stand-in and linked bots) at the top of Send to, and finding stand-in bots in
// search. Kept free of React so the rules have tests.

import { deviceLabel, replyUnavailable, shortOf } from './devices';
import { ALL_PROJECTS, CHATS, hasWords, queryWords, titleMarks, type PrRow, type SessionRow, type TodoRow } from './quick';
import { suggestedApart, type MoreRow, type Row, type SendToRow, type SuggestRow } from './quickRows';
import { modelName } from './start';
import type { Board, BotItem, DeviceView, DevicesView, Lane, RoutePick, Session } from './types';

/** A bot row in the quick panel: one a prompt is offered to by default (`handoff`), one of those to
 *  open and write to while New session has nothing typed (`write`), an `@` mention
 *  completion candidate (`mention`), a target in Send to's Bots group (`bots`), or a stand-in bot
 *  found by search (`found`) or in a list of bots alone (`idle`). */
export interface BotRow {
  kind: 'bot';
  key: string;
  group: 'handoff' | 'write' | 'mention' | 'bots' | 'found' | 'idle';
  bot: BotItem;
  /** The bot's current session when one exists on the board or a connected machine. */
  session: { lane: Lane; session: Session } | null;
  /** The linked machine the bot lives on, or null for this machine. */
  device: DeviceView | null;
  /** Where search words matched the bot's name, for underlining. */
  marks: [number, number][];
  /** Probability from Jev when Jev also scored this bot. */
  p?: number;
  /** Captured window screenshots carried with Improve Codealong. */
  shots?: number;
  /** Whether pasted/attached files or images are ready to send with an `@` mention. */
  hasAttachment?: boolean;
  /** Handle inserted by Tab/Enter completion on an `@` mention candidate (`<slug>` or `<device>/<slug>`). */
  mentionHandle?: string;
  /** Stripped prompt body when triggered by an `@<slug> <prompt>` mention (empty while waiting). */
  mentionPrompt?: string;
  /** Reason a completed `@<handle>` matching a known bot cannot send (ambiguous slug or offline/locked Mac). */
  mentionBlocked?: string;
  /** Custom title for a blocked `@<handle>` row (e.g. when a bare slug matches bots on multiple machines). */
  mentionBlockedTitle?: string;
}

/** Whether a bot's row only shows the bot, with no session of its to send to or to see first. */
export const standsIn = (r: Pick<BotRow, 'group'>) => r.group === 'found' || r.group === 'idle';

/** Normalizes any bot id (`b-1`, `bot:b-1`, `@mini:b-1`, `@mini:bot:b-1`) to its bare id (`b-1`),
 *  which stays stable when a bot moves between linked machines. */
export function bareBotId(id: string): string {
  const trimmed = id.trim();
  const short = shortOf(trimmed);
  const own = short ? trimmed.slice(short.length + 2) : trimmed;
  return own.startsWith('bot:') ? own.slice(4) : own;
}

/** The linked device `bot` runs on, or null when it runs on this machine. */
export function botDevice(bot: Pick<BotItem, 'id'>, devices: DevicesView | null | undefined): DeviceView | null {
  const short = shortOf(bot.id);
  if (!short || !devices) return null;
  return devices.devices.find((d) => d.short === short) ?? null;
}

/** Non-archived bots reachable from this window: local bots first, then online connected Macs'
 *  bots, deduplicated by bare id so a bot in transit never shows twice. */
export function availableBots(board: Pick<Board, 'bots'> | null | undefined, devices: DevicesView | null | undefined): BotItem[] {
  const out: BotItem[] = [];
  const seen = new Set<string>();
  const add = (bot: BotItem) => {
    if (bot.archivedAt != null) return;
    const bare = bareBotId(bot.id);
    if (!bare || seen.has(bare)) return;
    seen.add(bare);
    out.push(bot);
  };
  for (const b of board?.bots ?? []) add(b);
  if (devices?.enabled) {
    const online = new Set(devices.devices.filter((d) => d.online).map((d) => d.short));
    for (const b of devices.bots ?? []) {
      const short = shortOf(b.id);
      if (short && online.has(short)) add(b);
    }
  }
  return out;
}

/** Finds `bot`'s current session across local and linked lanes, if it has one. */
export function botSession(bot: Pick<BotItem, 'session'>, lanes: readonly Lane[]): { lane: Lane; session: Session } | null {
  if (!bot.session) return null;
  for (const lane of lanes) {
    for (const session of lane.sessions) {
      if (!session.visitor && session.key === bot.session) return { lane, session };
    }
  }
  return null;
}

/** Whether this window can send a message to `bot`: always true locally, and on a linked Mac only
 *  when it is online, supports bot delegation, and has remote control enabled (`devices.ts`). */
export function canSendBot(bot: Pick<BotItem, 'id'>, devices: DevicesView | null | undefined): boolean {
  const short = shortOf(bot.id);
  if (!short) return true;
  const dev = botDevice(bot, devices);
  return !!dev && !replyUnavailable(dev, true);
}

/** Resolves a project's configured `default_bot` (stored as a bare id) against sendable local and
 *  linked bots. Returns null for `All projects` / `General chat`, or when the bot's linked Mac
 *  does not accept remote bot sends. */
export function projectDefaultBot(
  board: Pick<Board, 'projects' | 'bots'> | null | undefined,
  devices: DevicesView | null | undefined,
  project: string | null | undefined,
  fallbackProject?: string | null,
): BotItem | null {
  if (!board) return null;
  const target = project && project !== ALL_PROJECTS && project !== CHATS ? project : (fallbackProject ?? null);
  if (!target || target === ALL_PROJECTS || target === CHATS) return null;
  const configured = board.projects.find((p) => p.name === target)?.defaultBot;
  if (!configured) return null;
  const want = bareBotId(configured);
  return availableBots(board, devices).find((b) => bareBotId(b.id) === want && canSendBot(b, devices)) ?? null;
}

/** The most bots a prompt is offered to without asking for more. */
const OFFERED = 3;
/** One you've written to within this long is one you use. */
const LATELY_MS = 30 * 24 * 3600e3;

/** The bots a prompt is offered to by default, there before the decision model answers and whatever
 *  it does: the project's default bot, then the ones of it you've written to most in the last
 *  month. On General chat, which is in no project, they're the ones you write to in any. */
export function offeredBots(board: Pick<Board, 'projects' | 'bots'> | null | undefined, devices: DevicesView | null | undefined, lanes: readonly Lane[], project: string | null, now: number): BotItem[] {
  if (!board || !project) return [];
  const scope = project === CHATS ? ALL_PROJECTS : project;
  const first = projectDefaultBot(board, devices, scope);
  const used = availableBots(board, devices)
    .filter((b) => b.id !== first?.id && b.wrote && now - b.wrote.at < LATELY_MS && canSendBot(b, devices) && botInProject(b, scope, null, botSession(b, lanes)))
    .sort((a, b) => (b.wrote?.times ?? 0) - (a.wrote?.times ?? 0) || (b.wrote?.at ?? 0) - (a.wrote?.at ?? 0));
  return [...(first ? [first] : []), ...used].slice(0, OFFERED);
}

/** What a bot answers on, which the box's own settings have no say in: its session's account and
 *  model, or with no session yet those it would start on, which another machine keeps to itself
 *  (nothing then: its badge says which machine). */
export function botRunsOn(bot: Pick<BotItem, 'id' | 'account' | 'model'>, session: Pick<Session, 'account' | 'model'> | null): string {
  if (!session && shortOf(bot.id)) return '';
  const model = session ? session.model : bot.model;
  return [session?.account ?? (bot.account || 'Auto'), model && modelName(model, [])].filter(Boolean).join(' · ');
}

/** How many items are currently ahead of a new message sent to `bot`: queued messages/triggers plus
 *  an in-flight turn when its live session is actively working. */
export function botAheadCount(bot: Pick<BotItem, 'waiting'>, session: Session | null): number {
  return (bot.waiting ?? 0) + (session?.live && session.status === 'working' ? 1 : 0);
}

/** Subtitle line for a bot hand-off or Send to target row. */
export function botRowWhy(bot: BotItem, session: Session | null, shots = 0): string {
  const parts: string[] = [];
  const ahead = botAheadCount(bot, session);
  const promptHeld = !!session?.live && session.status === 'needs' && !session.asks;
  if (promptHeld) {
    parts.push(ahead > 0 ? `Queues until its prompt is answered · ${ahead} ahead of this` : 'Queues until its prompt is answered');
  } else if (ahead > 0) {
    parts.push(`${ahead} ahead of this`);
  }
  const detail = bot.status?.line.trim() || bot.takes?.trim() || '';
  if (detail) {
    parts.push(detail);
  } else if (!session) {
    parts.push('Starts a session out of sight');
  } else if (!session.live) {
    parts.push('Resumes out of sight');
  } else if (ahead === 0 && !promptHeld) {
    parts.push('Coordinates this or hands off to a helper');
  }
  if (shots > 0) {
    parts.push(`includes ${shots} window ${shots === 1 ? 'picture' : 'pictures'}`);
  }
  return parts.join(' · ');
}

/** Builds the row that sends a prompt to a bot at once. */
export function handOffRow(bot: BotItem, lanes: readonly Lane[], devices: DevicesView | null | undefined, opts: { p?: number; shots?: number } = {}): BotRow {
  return {
    kind: 'bot',
    key: `bot-handoff:${bot.id}`,
    group: 'handoff',
    bot,
    session: botSession(bot, lanes),
    device: botDevice(bot, devices),
    marks: [],
    ...(opts.p != null ? { p: opts.p } : {}),
    ...(opts.shots ? { shots: opts.shots } : {}),
  };
}

/** Whether `bot` belongs to `project` (matching its worktree project, its current session's
 *  project, watching that project or All projects as an orchestrator, or named as its default bot). */
export function botInProject(
  bot: BotItem,
  project: string,
  defaultBotBare: string | null,
  found: { lane: Lane; session: Session } | null,
): boolean {
  if (project === ALL_PROJECTS) return true;
  if (defaultBotBare && bareBotId(bot.id) === defaultBotBare) return true;
  if (bot.project && bot.project.toLowerCase() === project.toLowerCase()) return true;
  if (found?.lane && !found.lane.startsChats && found.lane.project.toLowerCase() === project.toLowerCase()) return true;
  if (found?.session.orchestrator) {
    const scope = found.session.orchestrator.project;
    return !scope || scope.toLowerCase() === project.toLowerCase();
  }
  return false;
}

function botSearchHay(bot: BotItem, session: Session | null, device: DeviceView | null): string {
  return [bot.name, bot.slug, `bot:${bot.slug}`, bot.takes ?? '', bot.project ?? '', bot.status?.line ?? '', session?.title ?? '', device ? deviceLabel(device.name) : ''].join('\n').toLowerCase();
}

/** Bots listed at the top of Send to (`⌘F`), including stand-in bots (`session: null`) and online
 *  linked bots. With nothing typed: the project's default bot first, then its bots (or every bot
 *  in All projects). With words typed: every matching bot across projects, project matches first. */
export function sendBotTargets(
  board: Pick<Board, 'projects' | 'bots'> | null | undefined,
  devices: DevicesView | null | undefined,
  lanes: readonly Lane[],
  project: string,
  words: string,
  picks: readonly RoutePick[] = [],
  fallbackProject?: string | null,
): BotRow[] {
  const bots = availableBots(board, devices).filter((b) => canSendBot(b, devices));
  if (bots.length === 0) return [];
  const defaultBot = projectDefaultBot(board, devices, project, fallbackProject);
  const defaultBare = defaultBot ? bareBotId(defaultBot.id) : null;
  const query = queryWords(words);
  const pickProb = new Map(picks.map((x) => [x.id, x.p]));
  const pickRank = new Map(picks.map((x, i) => [x.id, i]));
  const entries = bots
    .map((bot) => {
      const found = botSession(bot, lanes);
      const device = botDevice(bot, devices);
      const inProj = botInProject(bot, project, defaultBare, found);
      return { bot, found, device, inProj, isDefault: !!defaultBare && bareBotId(bot.id) === defaultBare };
    })
    .filter(({ bot, found, device, inProj }) => {
      if (query.length === 0) return inProj;
      return hasWords(botSearchHay(bot, found?.session ?? null, device), query);
    });
  entries.sort((a, b) => {
    const pa = a.found ? (pickRank.get(a.found.session.key) ?? Infinity) : Infinity;
    const pb = b.found ? (pickRank.get(b.found.session.key) ?? Infinity) : Infinity;
    if (pa !== pb) return pa - pb;
    if (a.isDefault !== b.isDefault) return a.isDefault ? -1 : 1;
    if (a.inProj !== b.inProj) return a.inProj ? -1 : 1;
    const la = a.found?.session.lastActivity ?? a.bot.updatedAt;
    const lb = b.found?.session.lastActivity ?? b.bot.updatedAt;
    return lb - la || a.bot.name.localeCompare(b.bot.name);
  });
  return entries.map(({ bot, found, device }) => {
    const p = found ? pickProb.get(found.session.key) : undefined;
    return {
      kind: 'bot',
      key: `bot:${bot.id}`,
      group: 'bots',
      bot,
      session: found,
      device,
      marks: query.length > 0 ? titleMarks(bot.name, query) : [],
      ...(p != null ? { p } : {}),
    };
  });
}

/** Stand-in bots (bots without a current session on the board/devices) matching a quick-panel
 *  search query, so searching by bot name, `bot:<slug>`, or `takes` finds idle bots too. */
export function findStandInBots(
  board: Pick<Board, 'projects' | 'bots'> | null | undefined,
  devices: DevicesView | null | undefined,
  lanes: readonly Lane[],
  project: string,
  query: string,
  limit = 4,
): BotRow[] {
  const words = queryWords(query);
  if (words.length === 0) return [];
  const defaultBot = projectDefaultBot(board, devices, project);
  const defaultBare = defaultBot ? bareBotId(defaultBot.id) : null;
  const matched = availableBots(board, devices)
    .filter((bot) => !botSession(bot, lanes))
    .map((bot) => {
      const device = botDevice(bot, devices);
      const hay = botSearchHay(bot, null, device);
      const inName = hasWords(bot.name.toLowerCase(), words) || hasWords(`bot:${bot.slug}`.toLowerCase(), words);
      const inProj = botInProject(bot, project, defaultBare, null);
      return { bot, device, matched: inName || hasWords(hay, words), inName, inProj };
    })
    .filter((x) => x.matched);
  matched.sort((a, b) => Number(b.inName) - Number(a.inName) || Number(b.inProj) - Number(a.inProj) || Number(!a.device) - Number(!b.device) || a.bot.name.localeCompare(b.bot.name));
  return matched.slice(0, limit).map(({ bot, device }) => ({
    kind: 'bot',
    key: `bot:${bot.id}`,
    group: 'found',
    bot,
    session: null,
    device,
    marks: titleMarks(bot.name, words),
  }));
}

/** Options for Settings › Projects' Default bot picker: `None`, every reachable non-archived bot
 *  stored by bare id (showing its machine name when linked), plus a fallback entry when the saved
 *  bare id is currently offline or missing so saving other fields never clears it. */
export function defaultBotProfiles(
  bots: readonly BotItem[],
  devices: DevicesView | null | undefined,
  selected: string,
): { id: string; name: string }[] {
  const seen = new Set<string>();
  const list: { id: string; name: string }[] = [{ id: '', name: 'None' }];
  for (const b of bots) {
    if (b.archivedAt != null) continue;
    const bare = bareBotId(b.id);
    if (!bare || seen.has(bare)) continue;
    seen.add(bare);
    const dev = botDevice(b, devices);
    const label = dev ? `${b.name} · ${deviceLabel(dev.name)}` : b.name;
    list.push({ id: bare, name: label });
  }
  const trimmed = selected.trim();
  if (trimmed && !seen.has(bareBotId(trimmed))) {
    list.push({ id: trimmed, name: `${trimmed} (offline or missing)` });
  }
  return list;
}

/** Display label for a project's configured `default_bot` bare id in Settings › Projects. */
export function defaultBotName(id: string | null | undefined, bots: readonly BotItem[], devices: DevicesView | null | undefined): string | null {
  const trimmed = id?.trim();
  if (!trimmed) return null;
  const want = bareBotId(trimmed);
  const found = bots.find((b) => bareBotId(b.id) === want);
  if (!found) return `${trimmed} (offline or missing)`;
  const dev = botDevice(found, devices);
  return dev ? `${found.name} · ${deviceLabel(dev.name)}` : found.name;
}

export interface PromptRowsArgs {
  /** The bots offered by default, where what's typed could go to one (`offeredBots`). */
  offered: BotItem[];
  /** What's typed is a prompt, not a search. */
  prompt: boolean;
  improveShots: number;
  suggested: SuggestRow[];
  allLanes: readonly Lane[];
  devices: DevicesView | null | undefined;
  sendToRow: SendToRow[];
  ranked: SessionRow[];
  standInBots: BotRow[];
  showAll: boolean;
  foundLimit: number;
  moreRow: MoreRow[];
  foundTodos: TodoRow[];
  foundPrs: PrRow[];
  /** Schedules, dashboards and boards (quickTypes.ts `findOthers`). */
  foundOthers?: Row[];
}

/** The rows under what's typed. A prompt's are who else it could go to, then what the search found
 *  for its words, then what else could be done with it; a search's are what it found, then the
 *  rest. The bots offered by default are there without waiting for Jev, first and in an order of
 *  their own, so they hold still as its answers come, each once however Jev suggests it. */
export function composePromptRows(args: PromptRowsArgs): Row[] {
  const { offered, prompt, improveShots, suggested, allLanes, devices, sendToRow, ranked, standInBots, showAll, foundLimit, moreRow, foundTodos, foundPrs, foundOthers = [] } = args;
  const listed = showAll ? ranked : ranked.slice(0, foundLimit);
  const { likely, sends, otherwise } = suggestedApart(suggested, prompt, new Set(listed.map((r) => r.session.key)));
  const botOf = (r: SuggestRow) => (r.s.kind === 'bot' ? bareBotId(r.s.bot.id) : r.s.kind === 'send' && r.s.session.bot?.current ? bareBotId(r.s.session.bot.id) : null);
  const bots = offered.map((bot) => handOffRow(bot, allLanes, devices, { p: sends.find((r) => botOf(r) === bareBotId(bot.id))?.s.p, shots: improveShots }));
  const shown = new Set(offered.map((b) => bareBotId(b.id)));
  const others = sends.filter((r) => !shown.has(botOf(r) ?? ''));
  const alternatives: Row[] = [...bots, ...others, ...sendToRow];
  const found: Row[] = [...listed, ...standInBots, ...moreRow, ...foundTodos, ...foundPrs, ...foundOthers];
  return prompt ? [...alternatives, ...found, ...otherwise] : [...found, ...likely, ...alternatives, ...otherwise];
}

/** Filters out sessions that belong to bots already listed in Send to's top Bots group so the same
 *  bot isn't offered twice (once under Bots and again under Send to). */
export function withoutListedBotSessions(list: { rows: SessionRow[]; count: number } | null, botRows: readonly BotRow[]): { rows: SessionRow[]; count: number } | null {
  if (!list || botRows.length === 0) return list;
  const shown = new Set(botRows.map((b) => bareBotId(b.bot.id)));
  const rows = list.rows.filter((r) => !(r.session.bot?.current && shown.has(bareBotId(r.session.bot.id))));
  return { rows, count: Math.max(rows.length, list.count - (list.rows.length - rows.length)) };
}
