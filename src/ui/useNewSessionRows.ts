// The rows over New session's box (NewSession.tsx): who else could be written to, and the todos ready
// to start. With nothing typed they're the bots you write to most, to open, and the first ready
// todos; with a prompt, who could take it instead, as under the quick panel's box: those bots at once,
// the sessions the decision model suggests, and a way to find any other (`sendTo`). A name typed after
// a / or an @ lists the skills or the bots it could be, and a start for a todo lists nobody: it's the
// todo's.

import { useMemo, type RefObject } from 'react';
import { readyTodos, sendTargets } from '../quick';
import { composePromptRows, handOffRow, offeredBots, sendBotTargets, withoutListedBotSessions, type BotRow } from '../quickBots';
import { rowSections, suggestedApart, type Row, type SendToRow } from '../quickRows';
import { worthRouting } from '../route';
import { withAttachments } from '../todos';
import type { Attachment, Board, DevicesView, Lane } from '../types';
import type { StartBox } from '../useStartBox';
import { useQuickMentions } from './useQuickMentions';
import { useQuickRouting } from './useQuickRouting';

export interface NewSessionRowsArgs {
  board: Board | null;
  devices: DevicesView | null;
  deviceLanes: Lane[];
  box: StartBox;
  text: string;
  textNow: RefObject<string>;
  setText: (text: string) => void;
  caret: number;
  setCaret: (caret: number) => void;
  input: RefObject<HTMLTextAreaElement | null>;
  attached: Attachment[];
  /** It's for a todo. */
  todo: boolean;
  /** What finds the bot or session the prompt goes to, while that's looked for. */
  sendTo: string | null;
  incognito: boolean;
  now: number;
  setActiveKey: (key: string | null) => void;
  setError: (error: string | null) => void;
}

export function useNewSessionRows({ board, devices, deviceLanes, box, text, textNow, setText, caret, setCaret, input, attached, todo, sendTo, incognito, now, setActiveKey, setError }: NewSessionRowsArgs) {
  const { current, slash, skillsListed } = box;
  const inSendTo = sendTo !== null;
  const lanes = useMemo(() => [...(board?.lanes ?? []), ...deviceLanes], [board?.lanes, deviceLanes]);
  const mentions = useQuickMentions({ board, devicesOn: devices, knownLanes: lanes, current, text, textNow, caret, setCaret, setText, input, disabled: todo || slash || inSendTo, improveShots: 0, attachedCount: attached.length, setActiveKey, setError });
  const { mentionActive, mentionRows } = mentions;

  const query = todo || slash || mentionActive ? '' : text.trim();
  // An incognito prompt is kept apart from your bots and sessions, so nobody is asked who could take it.
  const routing = useQuickRouting({
    board,
    machines: { lanes: deviceLanes, devices },
    current,
    text,
    routePrompt: incognito ? '' : query && withAttachments(query, attached),
    todo,
    talking: false,
    chatting: box.chatting,
    deviceNow: box.deviceNow,
    now,
    isolatesIn: box.isolatesIn,
    startLane: box.startLane,
    inNewWorktree: box.inNewWorktree,
    account: box.account,
    modelNow: box.modelNow,
    effortNow: box.effortNow,
    placeNow: box.placeNow,
    harnessMakesWorktree: box.harnessMakesWorktree,
    models: box.models,
    places: box.places,
    onModel: box.onModel,
    terminalName: box.terminalName,
    choiceForAgent: box.choiceForAgent,
  });

  const offered = useMemo(() => (incognito ? [] : offeredBots(board, devices, lanes, current, now)), [incognito, board, devices, lanes, current, now]);
  const ready = useMemo(() => (board ? readyTodos(board, current) : null), [board, current]);
  const bots = useMemo(() => (board && !incognito ? sendBotTargets(board, devices, lanes, current, sendTo ?? '', []) : []), [board, devices, lanes, current, sendTo, incognito]);
  const sendList = useMemo(() => (board && inSendTo ? withoutListedBotSessions(sendTargets(board, current, sendTo, [...((routing.route ?? routing.lastRoute)?.sessions ?? [])], now), bots) : null), [board, current, inSendTo, sendTo, routing.route, routing.lastRoute, now, bots]);
  /** How many bots and sessions the prompt could go to. */
  const sendable = useMemo(() => (board && !incognito && !inSendTo && worthRouting(query) ? bots.length + sendTargets(board, current, '', [], now, undefined, 'without', 0).count : 0), [board, incognito, inSendTo, query, bots.length, current, now]);
  const another: SendToRow[] = sendable > 0 ? [{ kind: 'sendto', key: 'sendto', group: 'suggested', count: sendable, ...(bots.length > 0 ? { bots: bots.length } : {}) }] : [];

  const prompted = !!query || attached.length > 0;
  const listed = (): Row[] => {
    if (inSendTo) return [...bots, ...(sendList?.rows ?? [])];
    if (slash) return skillsListed;
    if (mentionActive) return mentionRows;
    if (todo) return [];
    if (!prompted) return [...offered.map((b): BotRow => ({ ...handOffRow(b, lanes, devices), key: `write:${b.id}`, group: 'write' })), ...(ready?.rows ?? [])];
    // What else could be done with it is the quick panel's to offer: here it's a new session's.
    const sends = suggestedApart(routing.suggested, true).sends;
    return composePromptRows({ offered, prompt: true, improveShots: 0, suggested: sends, allLanes: lanes, devices, sendToRow: another, ranked: [], standInBots: [], showAll: false, foundLimit: 0, moreRow: [], foundTodos: [], foundPrs: [] });
  };
  const stale = suggestedApart(routing.lastSuggested, true).sends;
  const sections = rowSections(listed(), { routed: !!routing.routeFor && !inSendTo, searching: false, inSendTo, stale: stale.length > 0 ? ['suggested'] : [] });

  return {
    ...mentions,
    routing,
    sections,
    rows: sections.flatMap((s) => s.rows),
    stale,
    sendList,
    prompted,
    /** How many there are of a group, for a heading over the first few. */
    countOf: (group: string, shown: number) => (group === 'ready' ? (ready?.count ?? shown) : group === 'sendto' ? (sendList?.count ?? shown) : shown),
  };
}
