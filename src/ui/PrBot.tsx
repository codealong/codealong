// The bot a PR is with (`Board.prBots`, the engine's bots/owner.rs): the one it was handed to, or
// whose helper works on it, which alone asks you about it. Its face is on the PR's row, and the chip a
// dashboard's bot has in the PR's panel, a click on which shows the bot. A PR that's no bot's has neither.
import { createContext, useContext, useMemo, type ReactNode } from 'react';
import { useLatest } from '../latest';
import type { Board, PrBot, PrItem } from '../types';
import { BotChip } from './BotFace';
import { Icon, SessionEmblem } from './primitives';

/** The board's word for which bot each PR is with, and what shows one, for the PRs a window lists. */
export const PrBots = createContext<{ of: Board['prBots']; onShow?: (id: string) => void } | null>(null);

/** Says which bot each PR is with to what's in it, where a click on one goes to `onShow`. */
export function PrBotsShown({ of, onShow, children }: { of: Board['prBots']; onShow: (id: string) => void; children: ReactNode }) {
  const show = useLatest(onShow);
  const bots = useMemo(() => ({ of, onShow: (id: string) => show.current(id) }), [of, show]);
  return <PrBots.Provider value={bots}>{children}</PrBots.Provider>;
}

/** Why the PR is the bot's, and what that comes to. */
export function prBotWords(b: Pick<PrBot, 'name' | 'handOver' | 'from'>): string {
  const how = b.handOver ? `${b.from ?? 'You'} handed it to ${b.name}` : `${b.name} or one of its helpers works on it`;
  return `With ${b.name}: ${how}, so it’s the bot that asks you about it`;
}

/** Its face alone, at the end of the PR's row, its name in the tooltip: a chip there would be left
 *  out whole on a row with no room for it. */
export function PrBotFace({ pr }: { pr: Pick<PrItem, 'key'> }) {
  const b = useContext(PrBots)?.of?.[pr.key];
  if (!b) return null;
  return (
    <span className="ca-rowend-bot" role="img" aria-label={b.name} title={prBotWords(b)}>
      {b.face?.picture || b.face?.emoji ? <SessionEmblem emblem={b.face} of={b.id} size={16} /> : <Icon name="robot" size={14} />}
    </span>
  );
}

/** The bot's chip, as a dashboard it keeps has it (BotFace.tsx `BotChip`). */
export function PrBotChip({ pr }: { pr: Pick<PrItem, 'key'> }) {
  const bots = useContext(PrBots);
  const b = bots?.of?.[pr.key];
  if (!b) return null;
  return <BotChip bot={b} face={b.face} title={prBotWords(b)} does={`show ${b.name}`} onOpen={bots.onShow && (() => bots.onShow?.(b.id))} />;
}
