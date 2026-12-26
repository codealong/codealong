// Jev quick-panel routing controller: debounces `routeQuick` calls, caches answers per open,
// filters suggestions matching the start row, tracks duplicate-work notes, and logs routing
// outcomes (routelog.rs).

import { useEffect, useMemo, useRef, useState } from 'react';
import { noteRoute, routeQuick } from '../api';
import { deviceOf, replyUnavailable } from '../devices';
import { bareBotId } from '../quickBots';
import { suggestRows, type Row } from '../quickRows';
import { errorText } from '../report';
import { alreadyOnWords, duplicateOf, routeChoice, routeDone, sameStart, startAgentOf, suggestionWords, toSessionSuggestion, worthRouting, type StartFacts, type Suggestion } from '../route';
import { onModelWords, ownModels, type ChosenStart, type ModelOption } from '../start';
import type { Board, DevicesView, Lane, Route, RouteChoice, RouteNote, Session, StartAccount, StartPlace } from '../types';
import { useTallest } from './useTallest';

/** How long typing has to pause before what's typed goes to Jev. */
const ROUTE_AFTER_MS = 350;

export interface QuickRoutingArgs {
  board: Board | null;
  /** Your other machines' worktrees, whose sessions Jev may pick too (route.rs `kept_elsewhere`),
   *  and the machines, which say whether one takes what's sent from here. */
  machines: { lanes: Lane[]; devices: DevicesView | null };
  current: string;
  text: string;
  routePrompt: string;
  todo: boolean;
  talking: boolean;
  chatting: boolean;
  deviceNow: string | null;
  now: number;
  isolatesIn: string[];
  startLane: Lane | null;
  inNewWorktree: boolean;
  account: string | null;
  modelNow: string | null;
  effortNow: string | null;
  placeNow: StartPlace | null;
  harnessMakesWorktree: boolean;
  models: ModelOption[];
  places: StartAccount['places'];
  onModel: string;
  terminalName: string;
  choiceForAgent: (suggestedAgent: string | undefined, overWorktree: boolean, only?: string[] | null, at?: Lane | null) => ChosenStart | null;
}

export function useQuickRouting(args: QuickRoutingArgs) {
  const {
    board,
    machines: { lanes: machines, devices },
    current,
    text,
    routePrompt,
    todo,
    talking,
    chatting,
    deviceNow,
    now,
    isolatesIn,
    startLane,
    inNewWorktree,
    account,
    modelNow,
    effortNow,
    placeNow,
    harnessMakesWorktree,
    models,
    places,
    onModel,
    terminalName,
    choiceForAgent,
  } = args;

  // Jev's answers by project and text, so going back to what you typed doesn't ask again. Each
  // open starts afresh: sessions come and go.
  const routes = useRef(new Map<string, Route>());

  // Not while it's being said: the words change until the key comes up. On General chat a prompt
  // starts a chat, with no worktree for Jev to weigh, so it isn't asked and the start row leads.
  const routeFor = board?.decisions?.quick_panel && !todo && !talking && !chatting && worthRouting(routePrompt) ? `${current}\n${routePrompt}` : null;
  const [routed, setRouted] = useState<{ for: string; route: Route } | null>(null);
  const [routeError, setRouteError] = useState<{ for: string; message: string } | null>(null);

  useEffect(() => {
    if (!routeFor) {
      // Nothing goes to Jev now, so the last answer stands in for no later one.
      setRouted(null);
      return;
    }
    const cached = routes.current.get(routeFor);
    if (cached) {
      setRouted({ for: routeFor, route: cached });
      return;
    }
    let live = true;
    const at = routeFor.indexOf('\n');
    const id = window.setTimeout(() => {
      routeQuick(routeFor.slice(0, at), routeFor.slice(at + 1))
        .then((r) => {
          routes.current.set(routeFor, r);
          if (live) setRouted({ for: routeFor, route: r });
        })
        .catch((e: unknown) => live && setRouteError({ for: routeFor, message: errorText(e) }));
    }, ROUTE_AFTER_MS);
    return () => {
      live = false;
      window.clearTimeout(id);
    };
  }, [routeFor]);

  const route = routeFor && routed?.for === routeFor ? routed.route : null;
  const routeProblem = routeFor && routeError?.for === routeFor ? routeError.message : null;
  const routing = !!routeFor && !route && !routeProblem;
  // While the next answer is worked out, the last one's suggestions in this project stay where
  // they are, dimmed and doing nothing: they were for what you'd typed before. Taking them away at
  // every key moved every row under them twice each time typing paused.
  const lastRoute = routing && routed && routed.for.slice(0, routed.for.indexOf('\n')) === current ? routed.route : null;
  // Where the place each suggested start opens in moves the session out of the main checkout:
  // resolved per suggested repo's own project, agent and place (including Auto starts), and
  // serialized by repo id so useMemo stays stable across renders.
  const isolatedFor = (r: Route | null) => {
    if (!r || !board) return '';
    const byRepo: Record<string, readonly string[]> = {};
    for (const repo of r.repos) {
      const firstLane = board.lanes.find((l) => !l.startsChats && `${l.project}/${l.repo}` === repo.id);
      if (!firstLane) continue;
      const to = startAgentOf(r, firstLane.project);
      const c = choiceForAgent(to.agent, false, to.needs?.accounts ?? null, firstLane);
      byRepo[repo.id] = c ? c.isolatesIn : isolatesIn;
    }
    return JSON.stringify(byRepo);
  };
  const isolated = isolatedFor(route);
  const lastIsolated = isolatedFor(lastRoute);
  // A session on a machine that doesn't let this one act on its sessions is shown, not sent to,
  // as its panel's box says (SessionPanel.tsx).
  const sends = useMemo(() => (s: Session) => !replyUnavailable(deviceOf(devices, s.key), false), [devices]);
  const botCtx = useMemo(() => ({ devices, project: current }), [devices, current]);
  const jevSuggested = useMemo(() => suggestRows(route, board, !!deviceNow, isolated ? (JSON.parse(isolated) as Record<string, readonly string[]>) : {}, machines, sends, botCtx), [board, route, deviceNow, isolated, machines, sends, botCtx]);
  const jevLastSuggested = useMemo(() => suggestRows(lastRoute, board, !!deviceNow, lastIsolated ? (JSON.parse(lastIsolated) as Record<string, readonly string[]>) : {}, machines, sends, botCtx), [board, lastRoute, deviceNow, lastIsolated, machines, sends, botCtx]);

  /** Whether a suggested start makes a new worktree, as `start` makes it: only where its account
   *  makes worktrees and the worktree isn't for chats. */
  const startsTree = (sg: Suggestion & { kind: 'start' }) => {
    const c = choiceForAgent(sg.agent, sg.newWorktree, sg.needs?.accounts, sg.lane);
    return (c ? c.makesWorktree : harnessMakesWorktree) && !sg.lane.startsChats && sg.newWorktree;
  };
  // A start Jev suggests that would start just what the start row does is left out: the start row
  // says how likely Jev thinks it is, and ⏎ goes to it when that start led. What a suggested
  // start starts is what `start` makes of it.
  const startRowFacts: StartFacts | null = startLane ? { laneId: startLane.id, newWorktree: inNewWorktree, account, model: modelNow, effort: effortNow, place: placeNow } : null;
  const isStartRow = (sg: Suggestion) => {
    if (sg.kind !== 'start' || !startRowFacts) return false;
    const c = choiceForAgent(sg.agent, sg.newWorktree, sg.needs?.accounts, sg.lane);
    return sameStart({ laneId: sg.lane.id, newWorktree: startsTree(sg), account: c ? c.account : account, model: c ? c.modelNow : modelNow, effort: c ? c.effortNow : effortNow, place: c ? c.placeNow : placeNow }, startRowFacts);
  };
  const startRowSuggested = jevSuggested.find((r) => isStartRow(r.s))?.s ?? null;
  const startLeads = (!!jevSuggested[0] && isStartRow(jevSuggested[0].s)) || (chatting && !todo && worthRouting(routePrompt));
  const suggested = jevSuggested.filter((r) => !isStartRow(r.s));
  const lastSuggested = jevLastSuggested.filter((r) => !isStartRow(r.s));

  // What Jev said beyond where it goes: a session that may already be on it.
  const duplicate = board ? duplicateOf(route, board, machines) : null;
  const alreadyOn = alreadyOnWords(duplicate, route?.teammate);

  // The Suggested group is there while what's typed goes to Jev, and only grows meanwhile: an
  // answer with fewer suggestions than the last leaves room where they were, so the rows under it
  // stay put. It lets go once what's typed no longer goes to Jev. Laid out before where the rows
  // sit is compared, below.
  const suggestedGroup = useTallest<HTMLDivElement>();

  /** Keeps what you did with what you typed beside what Jev suggested for it, to measure how often
   *  its first suggestion is what you did (routelog.rs). Only for what went to Jev. */
  const noteDone = (did: RouteChoice, via: RouteNote['via']) => {
    if (!routeFor) return;
    const at = routeFor.indexOf('\n');
    const note = { project: routeFor.slice(0, at), text: routeFor.slice(at + 1), suggested: route ? jevSuggested.map((r) => logged(routeChoice(r.s), r.s)) : null, did, via };
    // A note that isn't kept only leaves this one out of the measure; the engine says why as a
    // notice when the file won't take it.
    noteRoute(note).catch(() => {});
  };

  /** A suggestion's start as `start` makes it, in a new worktree or not (`startsTree`), so a
   *  start from the new session's row compares with it. */
  const logged = (c: RouteChoice, sg: Suggestion): RouteChoice => (sg.kind === 'start' ? { ...c, newWorktree: startsTree(sg) } : c);

  /** What a row did, for the routing log: the new session's row is noted as it starts. Its
   *  menu's items that take what's typed are noted as they run (`rowMenu`). */
  const noteRow = (row: Row, alt: boolean) => {
    if (row.kind === 'suggest') noteDone(logged(routeDone(row.s, alt), row.s), 'suggested');
    else if (row.kind === 'bot') {
      const target = `bot:${bareBotId(row.bot.id)}`;
      const via: RouteNote['via'] = row.group === 'handoff' ? 'suggested' : row.group === 'bots' ? 'send-to' : 'found';
      const kind = row.group === 'found' || alt ? 'open' : 'send';
      noteDone({ kind, target }, via);
    } else if (row.kind === 'session') noteDone(row.group === 'sendto' ? routeDone(toSessionSuggestion(row.lane, row.session, 0), alt) : { kind: 'open', target: row.session.key }, row.group === 'sendto' ? 'send-to' : 'found');
    else if (row.kind === 'todo' || row.kind === 'pr' || row.kind === 'review') noteDone({ kind: 'other', target: null }, 'found');
  };

  /** A suggestion's row: what ⏎ does, and where. */
  const describe = (sg: Suggestion) => {
    const startsChats = sg.kind !== 'look' && sg.kind !== 'bot' && sg.lane.startsChats;
    const sgChoice = sg.kind === 'start' ? choiceForAgent(sg.agent, sg.newWorktree, sg.needs?.accounts, sg.lane) : null;
    const sgAccount = sgChoice ? sgChoice.account : account;
    const sgPlace = sgChoice ? sgChoice.placeNow : placeNow;
    const sgMakesWorktree = (sgChoice ? sgChoice.makesWorktree : harnessMakesWorktree) && !startsChats;
    const sgOnModel = sgChoice ? onModelWords(sgChoice.startsOn, sgChoice.effortWord, ownModels(sgChoice.accountInfo, models)) : onModel;
    const sgBehind = (sgChoice ? sgChoice.places : places).find((p) => p.place === 'background')?.behind ?? false;
    return suggestionWords(sg, { now, text, account: sgAccount, onModel: sgOnModel, place: sgPlace, makesWorktree: sgMakesWorktree, terminal: terminalName, behind: sgBehind, duplicate, teammate: route?.teammate });
  };

  return {
    routes,
    routeFor,
    route,
    routeProblem,
    routing,
    lastRoute,
    startsTree,
    startRowSuggested,
    startLeads,
    suggested,
    lastSuggested,
    alreadyOn,
    suggestedGroup,
    noteDone,
    noteRow,
    describe,
  };
}
