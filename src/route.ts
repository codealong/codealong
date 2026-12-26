// What the quick panel suggests from Jev's answer (route.rs): at most five rows above the
// search results, the likeliest first, so ⏎ does it. Jev gives probabilities; how sure a row
// sounds, and which runners-up are worth a row, is decided here. Kept free of React so the rules
// have tests.

import { agoPhrase } from './format';
import { homeOf, sessionWhy, stuckMidTurn, waitsOnYou } from './lanes';
import { ALL_PROJECTS, repoWorktrees, startLaneIn } from './quick';
import { availableBots, bareBotId, botDevice, botRowWhy, botSession } from './quickBots';
import { replyUnavailable, shortOf } from './devices';
import { JOIN_AT, joinsWork, newWorkIn } from './reusable';
import { agentId, autoPick, pickFromGroup, startChoice, startDoes, startTitleWords, startWhereWords, type AgentOption, type AutoPick, type ChosenStart, type ModelOption, type StartPicks } from './start';
import type { Board, BotItem, DeviceView, DevicesView, Lane, NeedPick, Route, RouteChoice, RoutePick, RoutingGroup, Session, StartAccount, StartPlace, TeammatePick, Usage } from './types';
import { scopeWords } from './orchestrators';

/** How likely a suggestion is, as the panel says it. */
export type Sureness = 'sure' | 'likely' | 'unsure';

export type Suggestion =
  | { kind: 'send'; key: string; lane: Lane; session: Session; p: number }
  | { kind: 'open'; key: string; lane: Lane; session: Session; p: number }
  | { kind: 'bot'; key: string; bot: BotItem; session: { lane: Lane; session: Session } | null; device: DeviceView | null; p: number }
  | { kind: 'start'; key: string; lane: Lane; newWorktree: boolean; p: number; agent?: string; needs?: Pick<NeedPick, 'name' | 'accounts'> }
  | { kind: 'todo'; key: string; lane: Lane; p: number }
  /** A teammate's session that may already be doing it: to look at, never to send to. */
  | { kind: 'look'; key: string; teammate: TeammatePick; p: number };

/** Optional context for combining the engine's `bot` decision question with `session` picks. */
export interface BotRouteContext {
  devices?: DevicesView | null;
  /** Current quick-panel project scope (`All projects` restricts bot-question promotion to the
   *  likeliest repo's project). */
  project?: string;
}

/** Resolves a Jev `route.agents` id (a routing group name or `<account-or-harness>[:<model>]`) to an account and model.
 *  With `only` (the accounts that reach the service the work needs, `Route.needs`), it picks
 *  among those: an account of them it names as it's named, since the engine picked it by room
 *  and Auto's rules already, and when the group or harness asked for has none of them, the one
 *  of them with room: the service is what the work can't do without. With `group` (the target
 *  project's effective Auto group), a harness/model pick stays inside that group whenever the
 *  group has an account of that harness. */
export function resolveSuggestedAgent(
  agent: string | undefined,
  accounts: StartAccount[],
  groups: RoutingGroup[],
  usage: Usage[],
  now: number,
  lanes: Lane[] = [],
  only: string[] | null = null,
  group: RoutingGroup | null = null,
): { account: string; model: string | null } | null {
  if (!agent) return null;
  const allowed = only && only.length > 0 ? accounts.filter((a) => only.includes(a.name)) : accounts;
  const anyAllowed = () => {
    const picked = (group ? autoPick(allowed, usage, now, null, group, lanes) : null) ?? autoPick(allowed, usage, now, null, null, lanes);
    return picked ? { account: picked.account, model: picked.model ?? null } : null;
  };
  const g = groups.find((x) => x.name === agent);
  if (g) {
    const gp = pickFromGroup(g, allowed, usage, now, null, null, lanes);
    return gp ? { account: gp.account, model: gp.model ?? null } : only ? anyAllowed() : null;
  }
  const at = agent.indexOf(':');
  const target = at < 0 ? agent : agent.slice(0, at);
  const model = at < 0 ? null : agent.slice(at + 1) || null;
  const byName = accounts.find((a) => a.name === target && a.places.length > 0);
  if (only && byName && only.includes(byName.name)) return { account: byName.name, model };
  const harness = byName ? byName.harness : target;
  const matching = allowed.filter((a) => a.harness === harness && a.places.length > 0);
  const picked = (group ? pickFromGroup(group, matching, usage, now, model, null, lanes) : null) ?? autoPick(matching, usage, now, model, null, lanes);
  if (picked) return { account: picked.account, model: model ?? picked.model ?? null };
  return only ? anyAllowed() : null;
}

/** Resolves the full start choice (`ChosenStart`) for a Jev-suggested agent/model, retaining the
 *  chosen place and effort only where the suggested account and model support them. */
export function suggestedChoice(
  suggestedAgent: string | undefined,
  accounts: StartAccount[],
  models: ModelOption[],
  efforts: { id: string; label: string }[],
  usage: Usage[],
  pick: AutoPick | null,
  agents: AgentOption[],
  first: string | null,
  picks: StartPicks,
  lastPlace: (choice: string) => StartPlace | undefined = () => undefined,
  groups: RoutingGroup[] = [],
  now = 0,
  lanes: Lane[] = [],
  only: string[] | null = null,
  group: RoutingGroup | null = null,
): ChosenStart | null {
  const sg = resolveSuggestedAgent(suggestedAgent, accounts, groups, usage, now, lanes, only, group);
  if (!sg) return null;
  return startChoice(
    accounts,
    models,
    efforts,
    usage,
    pick,
    agents,
    first,
    { ...picks, agent: agentId(sg.account, sg.model) },
    lastPlace,
    groups,
    now,
    lanes,
  );
}

/** Rows at most. */
const ROWS = 5;
/** A runner-up gets a row when it's at least this likely. */
const RUNNER_UP = 0.15;
/** The rows left after the likeliest go to more of the sessions Jev weighed, each at least this
 *  likely to be the one meant. */
const MORE_AT = 0.05;
/** New work gets its own worktree when Jev is at least this sure it wants one. */
const OWN_WORKTREE = 0.6;
/** Typed text shorter than this is a search, not worth asking about. */
export const MIN_ROUTE_CHARS = 8;

export function sureness(p: number): Sureness {
  return p >= 0.75 ? 'sure' : p >= 0.45 ? 'likely' : 'unsure';
}

/** Whether what's typed is worth asking Jev about: a few words, not a word or two of a search. */
export function worthRouting(text: string): boolean {
  const t = text.trim();
  return t.length >= MIN_ROUTE_CHARS && t.split(/\s+/).length >= 2;
}

/** A session Jev picked, on this machine's board or another's (`machines`, their worktrees as
 *  the main window lists them, each key with `@<short>:` in front). */
function findSession(board: Board, key: string, machines: Lane[] = []): { lane: Lane; session: Session } | null {
  return homeOf(board.lanes, key) ?? homeOf(machines, key);
}

/** What's typed going to a session, as a suggestion's row has it: opened when it waits on you to
 *  answer a prompt (lanes.ts `waitsOnYou`), since what's typed would answer that prompt, or with
 *  `find`; sent to otherwise, a stuck one too, and a bot's current session too (which queues via
 *  `Op::Send` when held at a prompt). Send to (Quick.tsx) sends to the session you pick by the
 *  same rule. */
export function toSessionSuggestion(lane: Lane, session: Session, p: number, find = false): Suggestion {
  const open = find || (waitsOnYou(session) && !session.bot?.current);
  return { kind: open ? 'open' : 'send', key: `${open ? 'open' : 'send'}:${session.key}`, lane, session, p };
}

/** A teammate's session that may already be doing what's typed, to look at before starting it. */
function lookAt(t: TeammatePick | null | undefined): Suggestion | null {
  return t ? { kind: 'look', key: `look:${t.key}`, teammate: t, p: t.p } : null;
}

/** Who may already be on what's typed, as a start's row leads with it: one of your sessions, a
 *  teammate's, or both. */
export function maybeOn(duplicate: { session: Pick<Session, 'title'> } | null, teammate: Pick<TeammatePick, 'person' | 'title'> | null | undefined): string {
  const who = [duplicate && `“${duplicate.session.title}”`, teammate && `${teammate.person}’s “${teammate.title}”`].filter(Boolean);
  return who.length > 0 ? `${who.join(' and ')} may already be on this. ` : '';
}

/** A suggestion as the routing log keeps it (routelog.rs `Choice`): what it does, to which
 *  session, bot (bare `bot:<id>`), or worktree, and how likely. */
export function routeChoice(sg: Suggestion): RouteChoice {
  if (sg.kind === 'send' || sg.kind === 'open') return { kind: sg.kind, target: sg.session.key, p: sg.p };
  if (sg.kind === 'bot') return { kind: 'send', target: `bot:${bareBotId(sg.bot.id)}`, p: sg.p };
  if (sg.kind === 'start') return { kind: 'start', target: sg.lane.id, newWorktree: sg.newWorktree, p: sg.p };
  if (sg.kind === 'look') return { kind: 'other', target: null, p: sg.p };
  return { kind: 'todo', target: sg.lane.id, p: sg.p };
}

/** What doing a suggestion did, as the routing log keeps it: ⌥ on a send shows the session or bot
 *  rather than sending to it (Quick.tsx `suggest`). */
export function routeDone(sg: Suggestion, alt: boolean): RouteChoice {
  const { p: _, ...did } = routeChoice(sg);
  return (sg.kind === 'send' || sg.kind === 'bot') && alt ? { ...did, kind: 'open' } : did;
}

/** The agent the starts Jev suggests start on, and the service they need: work that needs a
 *  service only some accounts reach starts on one of them, Jev's agent when it has one, else the
 *  one Auto would pick of them. When `project` has its own entry in `route.projectAgents` (in All
 *  projects, from `[[projects]] routing_prompt`), that overrides `route.agents` for starts in that
 *  project. Quick.tsx asks it too, for where that agent's place starts. */
export function startAgentOf(route: Route, project?: string): { agent?: string; needs?: Pick<NeedPick, 'name' | 'accounts'> } {
  const picks = project && route.projectAgents && Object.prototype.hasOwnProperty.call(route.projectAgents, project) ? route.projectAgents[project] : route.agents;
  const top = picks?.[0];
  const agentFor = (account: string, model: string | null | undefined) => (model ? `${account}:${model}` : account);
  const firstNeeding = route.needs?.accounts[0];
  const agent = top ? agentFor(top.account, top.model) : firstNeeding ? agentFor(firstNeeding, route.needs?.model) : undefined;
  return { ...(agent ? { agent } : {}), ...(route.needs ? { needs: { name: route.needs.name, accounts: route.needs.accounts } } : {}) };
}

/** A worktree's repo by the id the engine sums Jev's picks under (route.rs `read`). */
function repoId(l: Pick<Lane, 'project' | 'repo'>): string {
  return `${l.project}/${l.repo}`;
}

/** A repo's worktrees as the panel's repo menu has them (Quick.tsx `lanes`). */
function lanesOfRepo(id: string, lanes: Lane[]): Lane[] {
  return lanes.filter((l) => !l.startsChats && repoId(l) === id);
}

/** The worktree a repo is known by, which a todo for new work in it links to: its main checkout,
 *  else where a session starts in it (a repo of plain folders has no main checkout). */
function repoHome(lanes: Lane[]): Lane | null {
  return repoWorktrees(lanes, []).main ?? startLaneIn(lanes, false);
}

/** Where a todo saved from a start in `lane` links, as a todo Jev suggests does: the worktree,
 *  when the start joins the work under way there (reusable.ts `joinsWork`) or it's the chats',
 *  else its repo (`repoHome`). */
export function todoLaneFor(lane: Lane, lanes: Lane[]): Lane {
  if (lane.startsChats || joinsWork(lane)) return lane;
  return repoHome(lanesOfRepo(repoId(lane), lanes.filter((l) => (l.device?.short ?? null) === (lane.device?.short ?? null)))) ?? lane;
}

/**
 * The rows for an answer. The likeliest action on its likeliest target leads, sureness from
 * both probabilities multiplied. Runners-up follow: the same session opened rather than sent to
 * (or the other way) when what's typed may be a search for it, another likely session, or
 * starting new work when that's likely too, so a wrong guess is one ↓ away from the right one;
 * the rows left go to more of the sessions Jev weighed, in its order, so there's more than one
 * guess to pick from. A search that fits none of the sessions Jev weighed (Jev's own odds for a
 * search, route.rs `read`) is for something the panel finds by its words, a PR or an older
 * session, so nothing is suggested and ⏎ opens what the search found. A session that
 * waits on you for a prompt is opened, never sent to: what's typed would answer the prompt. One
 * whose reply asks you something is sent to: what's typed is its answer.
 *
 * New work starts in a repo: Jev's likeliest, where the start row starts in it (quick.ts
 * `startLaneIn`, with the place's `isolatesIn`), so it's the start row when that's the repo the
 * panel has. A worktree of its own is the exception (asked 2026-11-17): Jev is sure the work
 * belongs with the work under way in one (reusable.ts `JOIN_AT`, `joinsWork`), and it joins it
 * there. A new worktree only where you often start in one (route.rs `with_habit`), or when the
 * repo has no reusable worktree at all.
 *
 * A session on another of your machines (`machines`; route.rs offers a connected machine's) is
 * suggested as one here is: sent to, or shown in Codealong, which is all it is when its machine
 * doesn't take what's sent from here (`sends`: remote control off there, devices.ts
 * `replyUnavailable`). New work starts on this one.
 */
/** Whether `id` is a `bot:<id>` or `@<device>:bot:<id>` key emitted for a stand-in bot hit. */
function isBotSessionId(id: string): boolean {
  const short = shortOf(id);
  const own = short ? id.slice(short.length + 2) : id;
  return own.startsWith('bot:');
}

/** Whether a bot can accept messages from this window (local, or an online linked Mac with
 *  delegation and remote control enabled). */
function botAcceptsSends(bot: Pick<BotItem, 'id'>, devices: DevicesView | null | undefined): boolean {
  const short = shortOf(bot.id);
  if (!short) return true;
  const dev = botDevice(bot, devices);
  return !!dev && !replyUnavailable(dev, true);
}

/** Whether `bot` may be promoted from the `bot` choice question under `project`: in `All projects`,
 *  only bots belonging to the likeliest repo's project (or all-projects orchestrators) promote. */
function botMatchesScope(bot: BotItem, session: Session | null, project: string | undefined, topRepoProject: string | null): boolean {
  if (project !== ALL_PROJECTS || !topRepoProject) return true;
  if (bot.project) return bot.project.toLowerCase() === topRepoProject.toLowerCase();
  if (session?.orchestrator) return !session.orchestrator.project || session.orchestrator.project.toLowerCase() === topRepoProject.toLowerCase();
  return true;
}

/** Finds the sendable parent bot of a helper session `s`, when `s` helps one of `bots`. */
function helperParentBot(s: Session, bots: readonly BotItem[], allLanes: Lane[], devices: DevicesView | null | undefined): (Suggestion & { kind: 'bot' }) | null {
  if (!s.helper || s.helper.yours || !s.helper.parent) return null;
  let at: string | null = s.helper.parent;
  const seen = new Set<string>();
  for (let i = 0; i < 8 && at && !seen.has(at); i++) {
    seen.add(at);
    const hit = isBotSessionId(at)
      ? bots.find((b) => bareBotId(b.id) === bareBotId(at!))
      : bots.find((b) => b.session === at || b.past.some((p) => p.key === at));
    if (hit) return { kind: 'bot', key: `bot:${bareBotId(hit.id)}`, bot: hit, session: botSession(hit, allLanes), device: botDevice(hit, devices), p: 0 };
    const parent: Session | undefined = homeOf(allLanes, at)?.session;
    if (parent?.bot) {
      const byId = bots.find((b) => bareBotId(b.id) === bareBotId(parent.bot!.id));
      if (byId) return { kind: 'bot', key: `bot:${bareBotId(byId.id)}`, bot: byId, session: botSession(byId, allLanes), device: botDevice(byId, devices), p: 0 };
    }
    at = parent?.helper?.parent ?? null;
  }
  return null;
}

/** Combines `P(send) * P(session is bot or helper)` and `P(start) * P(bot question)` for every
 *  sendable bot, returning ranked bot suggestions, `standalone` weight for own-session starts,
 *  and the set of bot session keys already covered so a bot isn't listed twice. */
function scoreBots(
  route: Route,
  board: Board,
  machines: Lane[],
  prob: (a: string) => number,
  topRepoProject: string | null,
  ctx?: BotRouteContext,
): { bots: (Suggestion & { kind: 'bot' })[]; standalone: number; covered: Set<string>; sendableBots: BotItem[] } {
  const hasBotQ = (route.bots?.length ?? 0) > 0;
  const hasStandInHit = route.sessions.some((s) => isBotSessionId(s.id));
  const devices = ctx?.devices;
  const sendableBots = availableBots(board, devices).filter((b) => botAcceptsSends(b, devices));
  if (route.action === 'find' || (!hasBotQ && !hasStandInHit) || sendableBots.length === 0) {
    return { bots: [], standalone: 1, covered: new Set(), sendableBots };
  }
  const allLanes = [...board.lanes, ...machines];
  const pSend = prob('send');
  const pStart = prob('start');
  const rawStandalone = hasBotQ ? (route.standalone ?? 1) : 1;
  const bots: (Suggestion & { kind: 'bot' })[] = [];
  const covered = new Set<string>();
  const keptBotIds = new Set<string>();
  for (const bot of sendableBots) {
    const bare = bareBotId(bot.id);
    const found = botSession(bot, allLanes);
    const pSession = route.sessions.reduce((sum, s) => sum + ((found && s.id === found.session.key) || (isBotSessionId(s.id) && bareBotId(s.id) === bare) ? s.p : 0), 0);
    const rawBotQ = route.bots?.find((x) => bareBotId(x.id) === bare)?.p ?? 0;
    const inScope = botMatchesScope(bot, found?.session ?? null, ctx?.project, topRepoProject);
    const pBotQ = inScope ? rawBotQ : 0;
    if (inScope && rawBotQ > 0) keptBotIds.add(bare);
    const p = Math.min(1, pSend * pSession + pStart * pBotQ);
    if (p >= MORE_AT) {
      bots.push({ kind: 'bot', key: `bot:${bare}`, bot, session: found, device: botDevice(bot, devices), p });
      if (found) covered.add(found.session.key);
    }
  }
  // Return probability mass from out-of-scope or unsendable bots back to standalone so filtering a
  // bot never artificially depresses the standalone start row.
  const droppedBotQ = (route.bots ?? []).reduce((sum, x) => sum + (keptBotIds.has(bareBotId(x.id)) ? 0 : x.p), 0);
  const standalone = Math.min(1, rawStandalone + droppedBotQ);
  bots.sort((a, b) => b.p - a.p || a.key.localeCompare(b.key));
  return { bots, standalone, covered, sendableBots };
}

/** Builds the duplicate-work suggestion for `route.duplicate`: if the live session already doing
 *  the work is a bot's helper, suggests handing off to its parent bot instead of poking the helper. */
function duplicateSuggestion(
  route: Route,
  board: Board,
  machines: Lane[],
  sendableBots: readonly BotItem[],
  prob: (a: string) => number,
  toSession: (pick: RoutePick | undefined, p: number, find: boolean) => Suggestion | null,
  devices: DevicesView | null | undefined,
): Suggestion | null {
  if (!route.duplicate) return null;
  const found = findSession(board, route.duplicate.id, machines);
  if (!found) return null;
  const p = prob('send') * route.duplicate.p;
  const parentBot = helperParentBot(found.session, sendableBots, [...board.lanes, ...machines], devices);
  return parentBot ? { ...parentBot, p } : toSession(route.duplicate, p, false);
}

/** Resolves start-action builders (`startInRepo`, `startWork`, `startChat`, `startNew`, `joined`,
 *  `inChat`, `chats`) from `route`'s weighed repos/lanes. */
function startBuilders(route: Route, board: Board, isolatesIn: readonly string[] | ((lane: Lane) => readonly string[])) {
  const [r1, r2] = route.repos;
  const [l1] = route.lanes;
  const noRepo = route.noRepo ?? 0;
  const pickP = (s: RoutePick | undefined) => s?.p ?? 0;
  const ownWorktree = (repo: RoutePick | undefined) => repo === r1 && route.ownWorktree >= OWN_WORKTREE;
  const repoLanes = (repo: RoutePick | undefined) => (repo ? lanesOfRepo(repo.id, board.lanes) : []);
  const startInRepo = (repo: RoutePick | undefined, actionP: number, p = pickP(repo)): Suggestion | null => {
    const lanes = repoLanes(repo);
    if (!lanes[0]) return null;
    const isolated = typeof isolatesIn === 'function' ? isolatesIn(lanes[0]) : isolatesIn;
    const newWorktree = !!repoWorktrees(lanes, []).from && (ownWorktree(repo) || !newWorkIn(lanes[0], lanes));
    const lane = startLaneIn(lanes, newWorktree, isolated);
    return lane && { kind: 'start', key: newWorktree ? `start:new:${lane.project}/${lane.repo}` : `start:${lane.id}`, lane, newWorktree, p: actionP * p, ...startAgentOf(route, lane.project) };
  };
  const l1Lane = l1 ? (board.lanes.find((l) => l.id === l1.id) ?? null) : null;
  const joined = l1Lane && !ownWorktree(r1) && pickP(l1) >= JOIN_AT && joinsWork(l1Lane) ? l1Lane : null;
  const startWork = (actionP: number): Suggestion | null =>
    joined ? { kind: 'start', key: `start:${joined.id}`, lane: joined, newWorktree: false, p: actionP * pickP(l1), ...startAgentOf(route, joined.project) } : startInRepo(r1, actionP);
  const chats = board.lanes.find((l) => l.startsChats && !l.device) ?? null;
  const startChat = (actionP: number): Suggestion | null => (chats && noRepo > 0 ? { kind: 'start', key: 'start:chat', lane: chats, newWorktree: false, p: actionP * noRepo, ...startAgentOf(route) } : null);
  const inChat = !!chats && noRepo > pickP(r1);
  const startNew = (actionP: number) => (inChat ? startChat(actionP) : startWork(actionP));
  return { r1, r2, l1, noRepo, chats, joined, inChat, repoLanes, startInRepo, startWork, startChat, startNew };
}

export function suggestions(
  route: Route,
  board: Board,
  isolatesIn: readonly string[] | ((lane: Lane) => readonly string[]) = [],
  machines: Lane[] = [],
  sends: (s: Session) => boolean = () => true,
  botCtx?: BotRouteContext,
): Suggestion[] {
  const prob = (a: string) => route.actions.find(([x]) => x === a)?.[1] ?? 0;
  const out: Suggestion[] = [];
  const seen = new Set<string>();
  const add = (s: Suggestion | null) => {
    if (!s || seen.has(s.key) || out.length >= ROWS) return;
    seen.add(s.key);
    out.push(s);
  };

  const { r1, r2, l1, noRepo, chats, joined, inChat, repoLanes, startInRepo, startWork, startChat, startNew } = startBuilders(route, board, isolatesIn);
  const topRepoProject = r1 && r1.id.includes('/') ? r1.id.slice(0, r1.id.indexOf('/')) : null;
  const { bots: scoredBots, standalone, covered, sendableBots } = scoreBots(route, board, machines, prob, topRepoProject, botCtx);
  const toSession = (pick: RoutePick | undefined, p: number, find: boolean): Suggestion | null => {
    if (!pick || (!find && covered.has(pick.id))) return null;
    const found = findSession(board, pick.id, machines);
    return found ? toSessionSuggestion(found.lane, found.session, p, find || !sends(found.session)) : null;
  };
  const visibleSessions = route.sessions.filter((s) => route.action === 'find' || (!covered.has(s.id) && !isBotSessionId(s.id)));
  const [s1, s2] = visibleSessions;
  const sessionP = (s: RoutePick | undefined) => s?.p ?? 0;
  const ownStartP = (actionP: number) => actionP * standalone;

  const find = route.action === 'find';
  // A search for none of the sessions: what the search found leads.
  if (find && route.noSession > sessionP(route.sessions[0])) return out;

  const [b1, b2] = scoredBots;

  switch (route.action) {
    case 'send':
    case 'find': {
      const p = prob(route.action);
      const topSess = toSession(s1, p * sessionP(s1), find);
      const botFirst = !find && !!b1 && (!topSess || b1.p >= topSess.p);
      if (botFirst) add(b1);
      add(topSess);
      if (!find && !botFirst && b1 && b1.p >= RUNNER_UP) add(b1);
      // A few words can be a search for a session or a message to it: the other is next.
      const other = find ? 'send' : 'find';
      if (prob(other) >= RUNNER_UP) add(toSession(s1, prob(other) * sessionP(s1), !find));
      if (sessionP(s2) >= RUNNER_UP) add(toSession(s2, p * sessionP(s2), find));
      const startP = ownStartP(find ? prob('start') : Math.max(prob('start'), route.noSession));
      if (startP >= RUNNER_UP) add(startNew(startP));
      break;
    }
    case 'start': {
      const p = ownStartP(prob('start'));
      const own = startNew(p);
      const botLeads = !!b1 && (!own || b1.p > own.p);
      if (botLeads) add(b1);
      if (!botLeads || p >= RUNNER_UP) add(own);
      if (!botLeads && b1 && b1.p >= RUNNER_UP) add(b1);
      if (b2 && b2.p >= RUNNER_UP) add(b2);
      // The session (or parent bot of a working helper) that may already be doing it comes next.
      add(duplicateSuggestion(route, board, machines, sendableBots, prob, toSession, botCtx?.devices));
      add(lookAt(route.teammate));
      // The repo Jev liked best after a chat, or a chat after it, when either is likely; after
      // the worktree it joins, the rest of its repo, when the work may be new work there instead.
      if (inChat && sessionP(r1) >= RUNNER_UP) add(startWork(p));
      if (!inChat && noRepo >= RUNNER_UP) add(startChat(p));
      if (joined && sessionP(r1) - sessionP(l1) >= RUNNER_UP) add(startInRepo(r1, p, sessionP(r1) - sessionP(l1)));
      if (sessionP(r2) >= RUNNER_UP) add(startInRepo(r2, p));
      if (prob('send') >= RUNNER_UP && sessionP(s1) >= RUNNER_UP) add(toSession(s1, prob('send') * sessionP(s1), false));
      if (prob('find') >= RUNNER_UP && sessionP(s1) >= RUNNER_UP) add(toSession(s1, prob('find') * sessionP(s1), true));
      break;
    }
    case 'todo': {
      // Linked where its start would go: Codealong's chats for a question that needs no repo,
      // the worktree whose work it joins, else its repo (as `todoLaneFor` links one from a
      // start's menu).
      const [lane, p] = inChat ? [chats, noRepo] : joined ? [joined, sessionP(l1)] : [repoHome(repoLanes(r1)), sessionP(r1)];
      if (lane) add({ kind: 'todo', key: `todo:${lane.id}`, lane, p: prob('todo') * p });
      add(startNew(ownStartP(prob('start'))));
      break;
    }
  }
  // Fill remaining slots with additional weighed bots and sessions.
  const moreP = prob(find ? 'find' : 'send');
  for (const b of scoredBots) if (b.p >= MORE_AT) add(b);
  for (const s of visibleSessions) if (sessionP(s) >= MORE_AT) add(toSession(s, moreP * sessionP(s), find));
  return out;
}

/** What a start would start: its worktree, a new one of it or not, and the account, model,
 *  effort and place it starts on. */
export interface StartFacts {
  laneId: string;
  newWorktree: boolean;
  account: string | null;
  model: string | null;
  effort: string | null;
  place: StartPlace | null;
}

/** Whether two starts start the same: a start Jev suggests that's just what the start row would
 *  do is left out of the suggestions (Quick.tsx), its likelihood shown on the start row. */
export function sameStart(a: StartFacts, b: StartFacts): boolean {
  return a.laneId === b.laneId && a.newWorktree === b.newWorktree && a.account === b.account && a.model === b.model && a.effort === b.effort && a.place === b.place;
}

/** The session that may already be doing what's typed, when Jev thinks one is. */
export function duplicateOf(route: Route | null, board: Board, machines: Lane[] = []): { lane: Lane; session: Session } | null {
  return route?.duplicate ? findSession(board, route.duplicate.id, machines) : null;
}

/** Sessions found by the typed words, with the ones Jev scored first, in its order; the rest
 *  keep theirs. */
export function rankedBy<T extends { session: Session }>(found: T[], route: Route | null): T[] {
  if (!route) return found;
  const rank = new Map(route.sessions.map((s, i) => [s.id, i]));
  const at = (r: T) => rank.get(r.session.key) ?? Infinity;
  return found
    .map((r, i) => ({ r, i }))
    .sort((a, b) => at(a.r) - at(b.r) || a.i - b.i)
    .map((x) => x.r);
}

/** A todo's title from what's typed: its first line, without a "todo:" or "later," lead-in. */
export function todoTitle(text: string): string {
  const first = text.trim().split('\n')[0].trim();
  const stripped = first.replace(/^(todo|later|remember to|note)\b[\s:,-]*/i, '').trim();
  const title = stripped || first;
  return title.charAt(0).toUpperCase() + title.slice(1);
}

/** What the start row leads with when Jev thinks a session, yours or a teammate's, may already be doing
 *  what's typed. */
export function alreadyOnWords(duplicate: { lane: Pick<Lane, 'callsign'>; session: Pick<Session, 'title' | 'account'> } | null, teammate?: Pick<TeammatePick, 'person' | 'title' | 'repo'> | null): string {
  const yours = duplicate ? `“${duplicate.session.title}” (${duplicate.session.account} · ${duplicate.lane.callsign}) may already be doing this.` : '';
  const theirs = teammate ? `${teammate.person}’s “${teammate.title}” (${repoName(teammate.repo)}) may already be ${duplicate ? 'doing it too' : 'doing this'}.` : '';
  return [yours, theirs].filter(Boolean).join(' ');
}

/** A repo by its own name, without its owner's. */
const repoName = (repo: string) => repo.split('/').pop() || repo;

/** What a suggestion's row says goes on around it: how a new session would start, and what's typed. */
export interface SuggestionContext {
  now: number;
  /** What's typed, which a todo saved from it is titled by. */
  text: string;
  /** The account a session would start on, with what it starts on (start.ts `onModelWords`),
   *  the place it opens in, and whether its harness makes a worktree for it. */
  account: string | null;
  onModel: string;
  place: StartPlace | null;
  makesWorktree: boolean;
  /** What the terminal place is called, and whether Background opens it behind your windows
   *  (start.ts `StartPlan`). */
  terminal: string;
  behind: boolean;
  /** The session that may already be doing it (`duplicateOf`). */
  duplicate: { session: Pick<Session, 'title'> } | null;
  /** The teammate's session that may (`Route.teammate`). */
  teammate?: TeammatePick | null;
}

/** Copy for sending to or opening a session suggestion. */
function sessionSuggestionWords(sg: Suggestion & { kind: 'send' | 'open' }, c: SuggestionContext): { icon: string; title: string; why: string; where: string } {
  const x = sg.session;
  // Every orchestrator is called Orchestrator: what it keeps watch over tells them apart.
  const where = `${x.account} · ${x.orchestrator ? scopeWords(x.orchestrator.project) : sg.lane.callsign}`;
  // How old it is leads, so an old session isn't mistaken for the one you started this morning.
  const age = x.startedAt != null ? `Started ${agoPhrase(x.startedAt, c.now)}. ` : '';
  if (sg.kind === 'open') {
    return waitsOnYou(x)
      ? { icon: 'external', title: `Answer “${x.title}”`, why: `${age}It’s waiting on you, so Codealong shows it and you answer there.`, where }
      : { icon: 'external', title: `Open “${x.title}”`, why: `${age}${sessionWhy(x.detail, x.headline, c.now)}`, where };
  }
  const why = !x.live
    ? x.bot?.current
      ? 'It isn’t running: Codealong resumes it out of sight with this message.'
      : (x.harness === 'claude' || x.harness === 'codex') && x.surface === 'cli'
        ? 'It isn’t running: it resumes in a new terminal with this prompt.'
        : 'It isn’t running: it opens with this prompt ready to send.'
    : waitsOnYou(x) && x.bot?.current
      ? 'It’s waiting on you, so this queues for it once that’s answered.'
      : x.status === 'working'
        ? 'It’s working, so this waits for its turn to end.'
        : stuckMidTurn(x)
          ? 'It looks stuck, so this waits for the step it’s stuck on to end.'
          : x.harness === 'claude' && x.surface === 'app'
            ? 'It gets this as a message from another session, in the Claude app.'
            : 'It gets this as its next message.';
  return { icon: 'send', title: `Send to “${x.title}”`, why: `${age}${why}`, where };
}

/** A suggestion's row: what ⏎ does, why, and where. */
export function suggestionWords(sg: Suggestion, c: SuggestionContext): { icon: string; title: string; why: string; where: string } {
  if (sg.kind === 'send' || sg.kind === 'open') return sessionSuggestionWords(sg, c);
  if (sg.kind === 'bot') {
    return {
      icon: 'robot',
      title: `Hand to ${sg.bot.name}`,
      why: botRowWhy(sg.bot, sg.session?.session ?? null),
      where: `bot:${sg.bot.slug}`,
    };
  }
  if (sg.kind === 'look') {
    const t = sg.teammate;
    return { icon: 'users', title: `Look at ${t.person}’s “${t.title}”`, why: `It may already be this work. Active ${agoPhrase(t.lastActivity, c.now)}. Your prompt stays here.`, where: [repoName(t.repo), t.branch].filter(Boolean).join(' · ') };
  }
  if (sg.kind === 'todo') {
    return { icon: 'list-check', title: `Save as a todo: “${todoTitle(c.text)}”`, why: `In ${sg.lane.project}, linked to ${sg.lane.callsign}. Start it when you’re ready.`, where: sg.lane.callsign };
  }
  const tree = c.makesWorktree && sg.newWorktree && !sg.lane.startsChats;
  const who = c.account ? `${c.account}${c.onModel}` : 'a session';
  // Why it starts on that account, when it's for a service only some reach.
  const reaches = sg.needs && c.account && sg.needs.accounts.includes(c.account) ? ` ${c.account} is connected to ${sg.needs.name}.` : '';
  // Said as the start row below says its own start (start.ts), so the two read alike.
  const why = startDoes({ lane: sg.lane, who, onModel: c.account ? c.onModel : '', place: c.place, newWorktree: tree, prompted: true, terminal: c.terminal, behind: c.behind });
  const title = startTitleWords(sg.lane, tree);
  const where = startWhereWords(sg.lane);
  if (sg.lane.startsChats) {
    return { icon: 'message-circle', title, why: `${maybeOn(c.duplicate, c.teammate)}${why}${reaches}`, where };
  }
  // What the worktree it starts in holds (reusable.ts): new work joins work under way only in a
  // worktree Jev matched it to, reusable or not, never the main checkout.
  const held = tree ? '' : sg.lane.reuse === 'free' ? ' It holds no work now.' : sg.lane.reuse === 'landed' ? ' Its last work landed.' : joinsWork(sg.lane) ? ' It joins the work under way there.' : '';
  // The warning leads: the row's line is cut short when it's long.
  return { icon: 'plus', title, why: `${maybeOn(c.duplicate, c.teammate)}${why}${reaches}${held}`, where };
}
