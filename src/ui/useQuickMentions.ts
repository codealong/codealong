// Leading `@` bot mention controller for the quick panel (quickMentions.ts, Quick.tsx):
// mirrors `useQuickSkills.ts` so typing `@` at the start of the box offers non-archived sendable
// bots for Tab/Enter completion and sends `@<slug> <prompt>` straight to that bot on Enter without
// waiting for Jev.

import { useMemo, type RefObject } from 'react';
import { canSendBot, standsIn, type BotRow } from '../quickBots';
import { blockedMentionRow, botMentionAt, completedBotMention, knownBotsFor, mentionBotRows, mentionedHandOffRow, resolvedBotMention, sendableBotsFor } from '../quickMentions';
import type { Board, DevicesView, Lane } from '../types';

export interface QuickMentionsArgs {
  board: Board | null;
  devicesOn: DevicesView | null;
  knownLanes: readonly Lane[];
  current: string;
  text: string;
  textNow: RefObject<string>;
  caret: number;
  setCaret: (caret: number) => void;
  setText: (text: string) => void;
  input: RefObject<HTMLTextAreaElement | null>;
  disabled: boolean;
  improveShots: number;
  attachedCount: number;
  setActiveKey: (key: string | null) => void;
  setError: (error: string | null) => void;
}

export function useQuickMentions(args: QuickMentionsArgs) {
  const { board, devicesOn, knownLanes, current, text, textNow, caret, setCaret, setText, input, disabled, improveShots, attachedCount, setActiveKey, setError } = args;

  const knownBots = useMemo(() => (disabled ? [] : knownBotsFor(board, devicesOn)), [board, devicesOn, disabled]);
  const sendableBots = useMemo(() => (disabled ? [] : sendableBotsFor(board, devicesOn)), [board, devicesOn, disabled]);
  const typingMention = useMemo(() => (disabled || sendableBots.length === 0 ? null : botMentionAt(text, Math.min(caret, text.length))), [disabled, sendableBots.length, text, caret]);
  const mentionCandidates = useMemo(
    () => (typingMention ? mentionBotRows(board, devicesOn, knownLanes, current, typingMention.query) : []),
    [board, devicesOn, knownLanes, current, typingMention],
  );
  const resolvedMention = useMemo(() => {
    if (disabled || typingMention || knownBots.length === 0) return null;
    const hit = resolvedBotMention(text, knownBots, knownLanes, devicesOn);
    return hit && canSendBot(hit.bot, devicesOn) ? hit : null;
  }, [disabled, typingMention, knownBots, text, knownLanes, devicesOn]);
  const blockedMention = useMemo(
    () => (disabled || typingMention || resolvedMention || knownBots.length === 0 ? null : blockedMentionRow(text, knownBots, knownLanes, devicesOn)),
    [disabled, typingMention, resolvedMention, knownBots, text, knownLanes, devicesOn],
  );
  const mentionActive = !!typingMention || !!resolvedMention || !!blockedMention;
  const mentionRows: BotRow[] = useMemo(() => {
    if (typingMention) return mentionCandidates;
    if (resolvedMention) return [mentionedHandOffRow(resolvedMention, knownLanes, devicesOn, improveShots, attachedCount > 0)];
    if (blockedMention) return [blockedMention];
    return [];
  }, [typingMention, mentionCandidates, resolvedMention, blockedMention, knownLanes, devicesOn, improveShots, attachedCount]);

  const pickMention = (r: BotRow) => {
    const at = typingMention ?? botMentionAt(textNow.current, textNow.current.length);
    if (!at) return;
    const next = completedBotMention(textNow.current, at, r.bot, r.mentionHandle);
    setText(next.text);
    setCaret(next.caret);
    window.requestAnimationFrame(() => {
      input.current?.focus();
      input.current?.setSelectionRange(next.caret, next.caret);
      setCaret(next.caret);
    });
    setActiveKey(null);
    setError(null);
  };

  const mentionEmptyNote = typingMention && mentionRows.length === 0 ? `No bot matches “@${typingMention.query}”.` : null;

  return {
    typingMention,
    resolvedMention,
    mentionActive,
    mentionRows,
    mentionEmptyNote,
    pickMention,
  };
}

/** Handles activating a bot row in the quick panel: Tab/Enter completion for `@` candidates,
 *  opening a stand-in bot found in search, revealing on ⌥⏎, or sending to the bot. */
export function activateBotRow(
  row: BotRow,
  alt: boolean,
  acts: { pickMention: (r: BotRow) => void; showBot: (b: BotRow['bot']) => void; revealBot: (b: BotRow['bot']) => void; sendBot: (b: BotRow['bot'], s: BotRow['session'] extends { session: infer S } | null ? S | null : never, overrideText?: string) => void },
) {
  if (row.mentionBlocked) return;
  if (row.group === 'mention') {
    if (alt) acts.revealBot(row.bot);
    else acts.pickMention(row);
    return;
  }
  if (standsIn(row)) {
    acts.showBot(row.bot);
    return;
  }
  if (alt) acts.revealBot(row.bot);
  else if (row.mentionPrompt === undefined || row.mentionPrompt.trim() || (row.shots ?? 0) > 0 || row.hasAttachment) acts.sendBot(row.bot, row.session?.session ?? null, row.mentionPrompt);
}
