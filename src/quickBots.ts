// Quick-panel bot targets (bots.ts, quick.ts, route.ts): resolving a project's default
// coordinator bot across this Mac and connected linked Macs by bare id, building the instant
// `Hand to <Bot>` row (without waiting for the decision model), listing non-archived bots
// (including stand-in and linked bots) at the top of Send to, and finding stand-in bots in
// search. Kept free of React so the rules have tests.

import { deviceLabel, replyUnavailable, shortOf } from './devices';
import { ALL_PROJECTS, CHATS, hasWords, queryWords, titleMarks, type PrRow, type SessionRow, type TodoRow } from './quick';
import { COMPOSE, type MoreRow, type Row, type SendToRow, type SuggestRow } from './quickRows';
import type { Board, BotItem, DeviceView, DevicesView, Lane, RoutePick, Session } from './types';

/** A bot row in the quick panel: the project's default hand-off target (`handoff`), an `@` mention
 *  completion candidate (`mention`), a target in Send to's Bots group (`bots`), or a stand-in bot
 *  found by search (`found`). */
export interface BotRow {
  kind: 'bot';
  key: string;
  group: 'handoff' | 'mention' | 'bots' | 'found';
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

/** Normalizes any bot id (`b-1`, `bot:b-1`, `@mini:b-1`, `@mini:bot:b-1`) to its bare id (`b-1`),
 *  which stays stable when a bot moves between linked machines. */
export function bareBotId(id: string): string {
  const trimmed = id.trim();
  const short = shortOf(trimmed);
  const own = short ? trimmed.slice(short.length + 2) : trimmed;
  return own.startsWith('bot:') ? own.slice(4) : own;
}

/** Parent reference placed in `StartSpec.from` when starting a reporting helper under `bot`
 *  (`bot:<id>` for a local bot, `@<device>:bot:<id>` for a linked bot). */
export function botParentRef(bot: Pick<BotItem, 'id'>): string {
  const short = shortOf(bot.id);
  const bare = bareBotId(bot.id);
  return short ? `@${short}:bot:${bare}` : `bot:${bare}`;
}

/** Resolves whether `⌘⏎` can start a reporting helper under `bot` (Cases A–D: local+local, same
 *  linked Mac, or either one local; skips incompatible 3-machine hops, general chats, todos,
 *  listening, and external app handoffs). */
export function startUnderTarget(
  bot: BotItem | null,
  devices: DevicesView | null | undefined,
  opts: { deviceNow: string | null; lane: Lane | null; forTodos: number; listen: boolean; appSelected: boolean },
): { bot: BotItem; device: DeviceView | null } | null {
  if (!bot || !canSendBot(bot, devices) || opts.listen || !opts.lane || opts.lane.startsChats || opts.forTodos > 0 || opts.appSelected) return null;
  const botShort = shortOf(bot.id);
  if (botShort && opts.deviceNow && botShort !== opts.deviceNow) return null;
  return { bot, device: botDevice(bot, devices) };
}

/** Note prepended to the start row's subtitle when `⌘⏎` starts a reporting helper under `bot`. */
export function startUnderNote(bot: Pick<BotItem, 'name'>, device: DeviceView | null): string {
  return `Reports back to ${bot.name}${device ? ` on ${deviceLabel(device.name)}` : ''}. `;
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

/** Builds the instant `Hand to <Bot>` row for a project's default coordinator bot. */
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
  defaultBot: BotItem | null;
  promptLike: boolean;
  improveShots: number;
  suggested: SuggestRow[];
  asSearch: boolean;
  allLanes: readonly Lane[];
  devices: DevicesView | null | undefined;
  sendToRow: SendToRow[];
  sendToIn: 'suggested' | 'found' | null;
  ranked: SessionRow[];
  standInBots: BotRow[];
  showAll: boolean;
  foundLimit: number;
  moreRow: MoreRow[];
  foundTodos: TodoRow[];
  foundPrs: PrRow[];
}

/** Composes the quick panel's prompt/search rows, inserting the project's default bot hand-off row
 *  without waiting for Jev when `defaultBot` is configured and deduplicating if Jev also suggested
 *  that same bot. Returns the ordered rows plus whether the hand-off row should take `⏎` over the
 *  bottom start row. */
export function composePromptRows(args: PromptRowsArgs): { rows: Row[]; handOffLeads: boolean; handOffKey: string | null } {
  const { defaultBot, promptLike, improveShots, suggested, asSearch, allLanes, devices, sendToRow, sendToIn, ranked, standInBots, showAll, foundLimit, moreRow, foundTodos, foundPrs } = args;
  const found: Row[] = [...(showAll ? ranked : ranked.slice(0, foundLimit)), ...standInBots, ...moreRow];
  if (!defaultBot || !promptLike) {
    return {
      rows: [...suggested, ...(sendToIn === 'suggested' ? sendToRow : []), ...found, ...(sendToIn === 'found' ? sendToRow : []), ...foundTodos, ...foundPrs],
      handOffLeads: false,
      handOffKey: null,
    };
  }
  const wantBare = bareBotId(defaultBot.id);
  const sameBot = (r: SuggestRow) =>
    (r.s.kind === 'bot' && bareBotId(r.s.bot.id) === wantBare) ||
    (r.s.kind === 'send' && !!r.s.session.bot?.current && bareBotId(r.s.session.bot.id) === wantBare);
  const matched = suggested.find(sameBot);
  const restSuggested = matched ? suggested.filter((r) => !sameBot(r)) : suggested;
  const handOff = handOffRow(defaultBot, allLanes, devices, { p: matched?.s.p, shots: improveShots });
  // Decide whether another session or bot leads from the original top suggestion before dedup,
  // so when Jev ranks the default bot #1 ahead of a runner-up the default bot keeps ⏎.
  const top = suggested[0];
  const otherSessionLeads = !asSearch && !!top && !sameBot(top) && (top.s.kind === 'send' || top.s.kind === 'open' || top.s.kind === 'bot');
  const topRows: Row[] = otherSessionLeads
    ? [...restSuggested, ...(sendToIn === 'suggested' ? sendToRow : []), handOff]
    : [handOff, ...restSuggested, ...(sendToIn === 'suggested' ? sendToRow : [])];
  return {
    rows: [...topRows, ...found, ...(sendToIn === 'found' ? sendToRow : []), ...foundTodos, ...foundPrs],
    handOffLeads: !asSearch && !otherSessionLeads,
    handOffKey: handOff.key,
  };
}

/** Resolves the active row key in the quick panel: explicit keyboard/pointer selection first,
 *  then an explicit Runs-in app start (`appLeads`) or leading native start row (`COMPOSE`), then
 *  the first search match (never falling back to `handOffKey` on an empty search), else `keys[0]`. */
export function quickActiveKey(args: {
  activeKey: string | null;
  keys: readonly string[];
  asSearch: boolean;
  inSendTo: boolean;
  handOffKey: string | null;
  handOffLeads: boolean;
  startLeads: boolean;
  appLeads: boolean;
}): string {
  const { activeKey, keys, asSearch, inSendTo, handOffKey, handOffLeads, startLeads, appLeads } = args;
  if (activeKey && keys.includes(activeKey)) return activeKey;
  if (!inSendTo && (appLeads || (!handOffLeads && startLeads))) return COMPOSE;
  if (asSearch && !inSendTo) {
    return keys.find((k) => k !== 'sendto' && k !== COMPOSE && k !== handOffKey) ?? keys.find((k) => k !== handOffKey) ?? keys[0];
  }
  return keys[0];
}

/** Filters out sessions that belong to bots already listed in Send to's top Bots group so the same
 *  bot isn't offered twice (once under Bots and again under Send to). */
export function withoutListedBotSessions(list: { rows: SessionRow[]; count: number } | null, botRows: readonly BotRow[]): { rows: SessionRow[]; count: number } | null {
  if (!list || botRows.length === 0) return list;
  const shown = new Set(botRows.map((b) => bareBotId(b.bot.id)));
  const rows = list.rows.filter((r) => !(r.session.bot?.current && shown.has(bareBotId(r.session.bot.id))));
  return { rows, count: Math.max(rows.length, list.count - (list.rows.length - rows.length)) };
}


