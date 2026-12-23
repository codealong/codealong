// What the sidebar's bots (ui/SideBots.tsx) show and do in the main window: which one Sessions has in
// its panel, showing the one picked, its menu, and moving one in your order (bots.ts `useBotOrder`).

import type { Reveal } from './api';
import { leaveBotPage } from './botDialog';
import type { useBotOrder } from './bots';
import type { Board, BotItem } from './types';
import type { SideBotsProps } from './ui/SideBots';
import type { SessionItem } from './ui/SessionsView';
import type { useBoardLists } from './useBoardLists';
import type { useListPicks } from './useListPicks';

const NO_BOTS: readonly BotItem[] = [];

interface SideBotsDeps {
  view: string;
  selectedKey: string | undefined;
  now: number;
  board: Board | null;
  /** The project shown, or All projects. */
  project: string;
  lists: Pick<ReturnType<typeof useBoardLists>, 'sideBots' | 'sideUnder' | 'sessionParts'>;
  botOrder: ReturnType<typeof useBotOrder>;
  picks: ReturnType<typeof useListPicks>;
  reveal: { current: (r: Reveal) => void };
  /** A press on the row whose panel shows something else in its place brings the row's back. */
  pressRow: (key: string, how: 'one') => void;
  unfoldSection: (id: string) => void;
  focusBox: () => void;
  onMenu: (row: SessionItem) => void;
}

export function useSideBots({ view, selectedKey, now, board, project, lists, botOrder, picks, reveal, pressRow, unfoldSection, focusBox, onMenu }: SideBotsDeps): SideBotsProps {
  /** Its row in Sessions, selected as a click on it does, whatever narrows the list; from another
   *  view, or where Sessions lists none of your bots (only teammates picked), as what's asked of
   *  the window from elsewhere is. */
  const onSelect = (r: SessionItem) => {
    if (view !== 'sessions' || !lists.sessionParts.leads?.some((x) => x.key === r.key)) {
      if (r.session.bot) reveal.current({ kind: 'bot', id: r.session.bot.id });
      return;
    }
    pressRow(r.key, 'one');
    unfoldSection('orchestrators');
    picks.worktrees.clear();
    picks.sessions.select(r, 'one');
    leaveBotPage();
    focusBox();
  };
  return {
    rows: lists.sideBots,
    under: lists.sideUnder,
    selectedKey: view === 'sessions' ? (selectedKey ?? null) : null,
    now,
    onSelect,
    onMenu,
    project,
    bots: board?.bots ?? NO_BOTS,
    onPlace: (key, index) => botOrder.move(board?.bots ?? [], lists.sideBots, key, index),
  };
}
