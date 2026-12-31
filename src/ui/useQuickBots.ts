// Quick-panel bot targets controller (quickBots.ts, Quick.tsx): lists the project's default bot and
// the ones you write to most at once with who else a prompt could go to, before Jev's
// suggestions; lists reachable bots at the top of Send to (deduplicating their sessions below); and
// finds stand-in bots during search.

import { useMemo } from 'react';
import { ALL_PROJECTS, CHATS, FOUND_SESSIONS, sendTargets, type Archived, type PrRow, type SessionRow, type TodoRow } from '../quick';
import { composePromptRows, findStandInBots, offeredBots, sendBotTargets, withoutListedBotSessions } from '../quickBots';
import type { MoreRow, Row, SendToRow, SuggestRow } from '../quickRows';
import { worthRouting } from '../route';
import type { Board, DevicesView, Lane, RoutePick, TextHit } from '../types';
import { withArchivedSendCount } from '../useArchivedSessions';

export interface QuickBotsArgs {
  board: Board | null;
  searchBoard: Board | null;
  devicesOn: DevicesView | null;
  deviceLanes: readonly Lane[];
  current: string;
  incognito: boolean;
  /** The list keeps to bots (quickTypes.ts), so a prompt is offered to every one of them, and a search
   *  finds as many as there are. */
  everyBot: boolean;
  prompt: { query: string; asPrompt: boolean; attachedCount: number; todo: boolean; slash: boolean; listen: boolean; searching: boolean; improve: boolean; improveProject: string | null; improveShots: number };
  send: { inSendTo: boolean; sendTo: string | null; jevPicks: readonly RoutePick[] | undefined; said: ReadonlyMap<string, TextHit>; archivedMode: Archived; withArchived: boolean; extraCount: number; now: number; sendableSessions: number };
  list: { suggested: SuggestRow[]; ranked: SessionRow[]; showAll: boolean; moreRow: MoreRow[]; foundTodos: TodoRow[]; foundPrs: PrRow[]; foundOthers: Row[] };
}

export function useQuickBots({ board, searchBoard, devicesOn, deviceLanes, current, incognito, everyBot, prompt, send, list }: QuickBotsArgs) {
  const { query, asPrompt, attachedCount, todo, slash, listen, searching, improve, improveProject, improveShots } = prompt;
  const { inSendTo, sendTo, jevPicks, said, archivedMode, withArchived, extraCount, now, sendableSessions } = send;
  const { suggested, ranked, showAll, moreRow, foundTodos, foundPrs, foundOthers } = list;

  const knownLanes = useMemo(() => [...(searchBoard?.lanes ?? []), ...deviceLanes], [searchBoard?.lanes, deviceLanes]);
  // While Improve Codealong is open, only route to the actual Codealong source project (local or
  // linked), never to whatever unrelated stored project `current` fell back to when no source exists.
  const botProject = improve ? improveProject : current;
  const offered = useMemo(
    () => (everyBot && botProject ? sendBotTargets(board, devicesOn, knownLanes, botProject === CHATS ? ALL_PROJECTS : botProject, '').map((r) => r.bot) : offeredBots(board, devicesOn, knownLanes, botProject, now)),
    [everyBot, board, devicesOn, knownLanes, botProject, now],
  );
  const sendScope = improve ? (improveProject ?? ALL_PROJECTS) : current;
  const foundStandInBots = useMemo(() => (searchBoard && searching ? findStandInBots(searchBoard, devicesOn, knownLanes, current, query, everyBot ? Infinity : undefined) : []), [searchBoard, devicesOn, knownLanes, current, query, searching, everyBot]);
  const sendableBots = useMemo(() => (board && !inSendTo && worthRouting(query) ? sendBotTargets(board, devicesOn, knownLanes, sendScope, '', []).length : 0), [board, devicesOn, knownLanes, sendScope, query, inSendTo]);
  // An incognito prompt is kept apart from your other sessions and bots, so it goes to none of them.
  const sendable = incognito ? 0 : sendableSessions + sendableBots;
  const sendToRow: SendToRow[] = sendable > 0 ? [{ kind: 'sendto', key: 'sendto', group: 'suggested', count: sendable, ...(sendableBots > 0 ? { bots: sendableBots } : {}) }] : [];

  const sendBots = useMemo(() => (searchBoard && inSendTo ? sendBotTargets(searchBoard, devicesOn, knownLanes, sendScope, sendTo ?? '', jevPicks ?? []) : []), [searchBoard, devicesOn, knownLanes, sendScope, inSendTo, sendTo, jevPicks]);
  const sendList = useMemo(() => {
    if (!searchBoard || !inSendTo) return null;
    const base = sendTargets(searchBoard, current, sendTo ?? '', [...(jevPicks ?? [])], now, said, archivedMode);
    const full = withArchivedSendCount(base, withArchived && extraCount > 0 ? sendTargets(searchBoard, current, sendTo ?? '', [...(jevPicks ?? [])], now, said, 'without', 0).count : 0, extraCount, withArchived);
    return withoutListedBotSessions(full, sendBots);
  }, [searchBoard, current, inSendTo, sendTo, jevPicks, said, archivedMode, now, withArchived, extraCount, sendBots]);

  const hasPromptInput = !!query || (attachedCount > 0 && !todo && !slash && !listen);
  const promptLike = worthRouting(query) || attachedCount > 0 || (improve && !!query);
  const promptRows = composePromptRows({
    offered: promptLike && !incognito ? offered : [],
    prompt: asPrompt,
    improveShots,
    suggested,
    allLanes: knownLanes,
    devices: devicesOn,
    sendToRow,
    ranked,
    standInBots: foundStandInBots,
    showAll,
    foundLimit: FOUND_SESSIONS,
    moreRow,
    foundTodos,
    foundPrs,
    foundOthers,
  });

  return {
    foundStandInBots,
    sendable,
    sendBots,
    sendList,
    hasPromptInput,
    promptRows,
  };
}
