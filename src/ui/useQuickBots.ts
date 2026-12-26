// Quick-panel bot targets controller (quickBots.ts, Quick.tsx): resolves the project's default
// coordinator bot, composes the instant `Hand to <Bot>` row alongside Jev suggestions, lists
// reachable bots at the top of Send to (deduplicating their sessions below), and finds stand-in
// bots during search.

import { useMemo } from 'react';
import { FOUND_SESSIONS, sendTargets, type Archived, type PrRow, type SessionRow, type TodoRow } from '../quick';
import { composePromptRows, findStandInBots, projectDefaultBot, sendBotTargets, withoutListedBotSessions } from '../quickBots';
import type { MoreRow, SendToRow, SuggestRow } from '../quickRows';
import { worthRouting } from '../route';
import type { Board, DevicesView, Lane, RoutePick, TextHit } from '../types';
import { withArchivedSendCount } from '../useArchivedSessions';

export interface QuickBotsArgs {
  board: Board | null;
  searchBoard: Board | null;
  devicesOn: DevicesView | null;
  deviceLanes: readonly Lane[];
  current: string;
  improve: boolean;
  improveShots: number;
  query: string;
  attachedCount: number;
  todo: boolean;
  slash: boolean;
  listen: boolean;
  searching: boolean;
  inSendTo: boolean;
  sendTo: string | null;
  jevPicks: readonly RoutePick[] | undefined;
  said: ReadonlyMap<string, TextHit>;
  archivedMode: Archived;
  withArchived: boolean;
  extraCount: number;
  now: number;
  suggested: SuggestRow[];
  asSearch: boolean;
  routeFor: string | null;
  ranked: SessionRow[];
  showAll: boolean;
  moreRow: MoreRow[];
  foundTodos: TodoRow[];
  foundPrs: PrRow[];
  sendableSessions: number;
}

export function useQuickBots(args: QuickBotsArgs) {
  const {
    board,
    searchBoard,
    devicesOn,
    deviceLanes,
    current,
    improve,
    improveShots,
    query,
    attachedCount,
    todo,
    slash,
    listen,
    searching,
    inSendTo,
    sendTo,
    jevPicks,
    said,
    archivedMode,
    withArchived,
    extraCount,
    now,
    suggested,
    asSearch,
    routeFor,
    ranked,
    showAll,
    moreRow,
    foundTodos,
    foundPrs,
    sendableSessions,
  } = args;

  const knownLanes = useMemo(() => [...(searchBoard?.lanes ?? []), ...deviceLanes], [searchBoard?.lanes, deviceLanes]);
  const improveProject = improve ? (board?.improve?.project ?? null) : null;
  const defaultBot = useMemo(() => projectDefaultBot(board, devicesOn, current, improveProject), [board, devicesOn, current, improveProject]);
  const foundStandInBots = useMemo(() => (searchBoard && searching ? findStandInBots(searchBoard, devicesOn, knownLanes, current, query) : []), [searchBoard, devicesOn, knownLanes, current, query, searching]);
  const sendableBots = useMemo(() => (board && !inSendTo && worthRouting(query) ? sendBotTargets(board, devicesOn, knownLanes, current, '', [], improveProject).length : 0), [board, devicesOn, knownLanes, current, query, inSendTo, improveProject]);
  const sendable = sendableSessions + sendableBots;
  const sendToRow: SendToRow[] = sendable > 0 ? [{ kind: 'sendto', key: 'sendto', group: routeFor && !asSearch ? 'suggested' : 'found', count: sendable, ...(sendableBots > 0 ? { bots: sendableBots } : {}) }] : [];
  const sendToIn = sendToRow[0]?.group ?? null;

  const sendBots = useMemo(() => (searchBoard && inSendTo ? sendBotTargets(searchBoard, devicesOn, knownLanes, current, sendTo ?? '', jevPicks ?? [], improveProject) : []), [searchBoard, devicesOn, knownLanes, current, inSendTo, sendTo, jevPicks, improveProject]);
  const sendList = useMemo(() => {
    if (!searchBoard || !inSendTo) return null;
    const base = sendTargets(searchBoard, current, sendTo ?? '', [...(jevPicks ?? [])], now, said, archivedMode);
    const full = withArchivedSendCount(base, withArchived && extraCount > 0 ? sendTargets(searchBoard, current, sendTo ?? '', [...(jevPicks ?? [])], now, said, 'without', 0).count : 0, extraCount, withArchived);
    return withoutListedBotSessions(full, sendBots);
  }, [searchBoard, current, inSendTo, sendTo, jevPicks, said, archivedMode, now, withArchived, extraCount, sendBots]);

  const hasPromptInput = !!query || (attachedCount > 0 && !todo && !slash && !listen);
  const promptLike = worthRouting(query) || attachedCount > 0 || (improve && !!query);
  const promptList = composePromptRows({
    defaultBot,
    promptLike,
    improveShots,
    suggested,
    asSearch,
    allLanes: knownLanes,
    devices: devicesOn,
    sendToRow,
    sendToIn,
    ranked,
    standInBots: foundStandInBots,
    showAll,
    foundLimit: FOUND_SESSIONS,
    moreRow,
    foundTodos,
    foundPrs,
  });

  return {
    defaultBot,
    foundStandInBots,
    sendable,
    sendToIn,
    sendBots,
    sendList,
    hasPromptInput,
    promptList,
  };
}
