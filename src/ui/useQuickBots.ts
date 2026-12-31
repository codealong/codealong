// Quick-panel bot targets controller (quickBots.ts, Quick.tsx): resolves the project's default
// coordinator bot and lists it at once with who else a prompt could go to, beside Jev's
// suggestions; lists reachable bots at the top of Send to (deduplicating their sessions below); and
// finds stand-in bots during search.

import { useCallback, useEffect, useMemo, useState, type Dispatch, type SetStateAction } from 'react';
import { botBoundaryCheck } from '../api';
import { ALL_PROJECTS, FOUND_SESSIONS, sendTargets, type Archived, type PrRow, type SessionRow, type TodoRow } from '../quick';
import { composePromptRows, findStandInBots, projectDefaultBot, sendBotTargets, startUnderTarget, withoutListedBotSessions } from '../quickBots';
import type { MoreRow, SendToRow, SuggestRow } from '../quickRows';
import { worthRouting } from '../route';
import type { Board, BotItem, DeviceView, DevicesView, Lane, RoutePick, TextHit } from '../types';
import { withArchivedSendCount } from '../useArchivedSessions';

export interface UnderBotOption {
  bot: BotItem;
  device: DeviceView | null;
  standalone: boolean;
  onToggle: () => void;
}

export interface StartUnderBoundary {
  bot: BotItem;
  account: string;
  boundaries: string[];
  allowed: boolean;
  onToggle: () => void;
}

export interface QuickBotsArgs {
  board: Board | null;
  searchBoard: Board | null;
  devicesOn: DevicesView | null;
  deviceLanes: readonly Lane[];
  start: { incognito: boolean; standalone: boolean; setStandalone: Dispatch<SetStateAction<boolean>>; deviceNow: string | null; lane: Lane | null; forTodosCount: number; appSelected: boolean; current: string; account: string | null; opens: number };
  prompt: { query: string; asPrompt: boolean; attachedCount: number; todo: boolean; slash: boolean; listen: boolean; searching: boolean; improve: boolean; improveProject: string | null; improveShots: number };
  send: { inSendTo: boolean; sendTo: string | null; jevPicks: readonly RoutePick[] | undefined; said: ReadonlyMap<string, TextHit>; archivedMode: Archived; withArchived: boolean; extraCount: number; now: number; sendableSessions: number };
  list: { suggested: SuggestRow[]; ranked: SessionRow[]; showAll: boolean; moreRow: MoreRow[]; foundTodos: TodoRow[]; foundPrs: PrRow[] };
}

export function useQuickBots({ board, searchBoard, devicesOn, deviceLanes, start, prompt, send, list }: QuickBotsArgs) {
  const { incognito, standalone, setStandalone, deviceNow, lane, forTodosCount, appSelected, current, account, opens } = start;
  const { query, asPrompt, attachedCount, todo, slash, listen, searching, improve, improveProject, improveShots } = prompt;
  const { inSendTo, sendTo, jevPicks, said, archivedMode, withArchived, extraCount, now, sendableSessions } = send;
  const { suggested, ranked, showAll, moreRow, foundTodos, foundPrs } = list;

  // Reset On its own when switching projects; fresh opens reset it in useQuickOpen so kept opens
  // (unfolding a folded draft or reopening after a failed start) preserve the user's opt-out.
  useEffect(() => {
    setStandalone(false);
  }, [current, setStandalone]);

  const knownLanes = useMemo(() => [...(searchBoard?.lanes ?? []), ...deviceLanes], [searchBoard?.lanes, deviceLanes]);
  // While Improve Codealong is open, only route to the actual Codealong source project (local or
  // linked), never to whatever unrelated stored project `current` fell back to when no source exists.
  const botProject = improve ? improveProject : current;
  const defaultBot = useMemo(() => projectDefaultBot(board, devicesOn, botProject), [board, devicesOn, botProject]);
  const startProject = improve ? improveProject : lane && !lane.startsChats ? lane.project : current;
  const startBot = useMemo(() => projectDefaultBot(board, devicesOn, startProject), [board, devicesOn, startProject]);
  // An incognito session reports to no bot: it's kept apart from the bot's session too.
  const underCandidate = useMemo(() => (incognito ? null : startUnderTarget(startBot, devicesOn, { deviceNow, lane, forTodos: forTodosCount, listen, appSelected })), [incognito, startBot, devicesOn, deviceNow, lane, forTodosCount, listen, appSelected]);
  const startUnder = underCandidate && !standalone ? underCandidate : null;
  const underBotOption: UnderBotOption | null = underCandidate ? { ...underCandidate, standalone, onToggle: () => setStandalone((v) => !v) } : null;

  const localUnderBot = startUnder && !startUnder.device && !deviceNow ? startUnder.bot : null;
  const localUnderBotId = localUnderBot?.id ?? null;
  const [underBoundaries, setUnderBoundaries] = useState<string[]>([]);
  const [allowUnderBoundary, setAllowUnderBoundary] = useState(false);
  useEffect(() => {
    setAllowUnderBoundary(false);
    if (!localUnderBotId || !account) {
      setUnderBoundaries([]);
      return;
    }
    let live = true;
    botBoundaryCheck(localUnderBotId, null, account).then(
      (res) => {
        if (live) setUnderBoundaries(res?.boundaries ?? []);
      },
      // Preflight is advisory; the engine re-checks boundaries on start.
      () => {
        if (live) setUnderBoundaries([]);
      },
    );
    return () => {
      live = false;
    };
  }, [localUnderBotId, account, opens]);
  const toggleUnderBoundary = useCallback(() => setAllowUnderBoundary((v) => !v), []);
  const resetUnderBoundary = useCallback(() => setAllowUnderBoundary(false), []);
  const startUnderBoundary: StartUnderBoundary | null =
    localUnderBot && account && underBoundaries.length > 0
      ? { bot: localUnderBot, account, boundaries: underBoundaries, allowed: allowUnderBoundary, onToggle: toggleUnderBoundary }
      : null;
  const sendScope = improve ? (improveProject ?? ALL_PROJECTS) : current;
  const foundStandInBots = useMemo(() => (searchBoard && searching ? findStandInBots(searchBoard, devicesOn, knownLanes, current, query) : []), [searchBoard, devicesOn, knownLanes, current, query, searching]);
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
    defaultBot: promptLike && !incognito ? defaultBot : null,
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
  });

  return {
    defaultBot,
    startUnder,
    startUnderBoundary,
    resetUnderBoundary,
    underBotOption,
    foundStandInBots,
    sendable,
    sendBots,
    sendList,
    hasPromptInput,
    promptRows,
  };
}
