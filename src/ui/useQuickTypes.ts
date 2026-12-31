// The type the quick panel's list is kept to (quickTypes.ts has the rules), and what it lists of
// it. Schedules come with the board; dashboards and boards are read as the panel comes up, and again
// as one changes while it's up, since the panel's board has neither.

import { useEffect, useMemo, useState } from 'react';
import { boardsList, dashboardsList, onBoardsChanged, onDashboardsChanged } from '../api';
import { readBoard, type BoardDoc } from '../boards/model';
import { ALL_PROJECTS } from '../quick';
import { findOthers, typeList, TYPES, type QuickType, type TypedFrom, type TypeList } from '../quickTypes';
import type { Row } from '../quickRows';
import type { Board, DashListed, DevicesView, Lane } from '../types';

/** Every project's dashboards and boards, while the panel is up and they're on (Settings ›
 *  Experimental). */
function useKept(shown: boolean, dashboardsOn: boolean, boardsOn: boolean): { dashboards: DashListed[]; boards: BoardDoc[] } {
  const [dashboards, setDashboards] = useState<DashListed[]>([]);
  const [boards, setBoards] = useState<BoardDoc[]>([]);
  useEffect(() => {
    if (!dashboardsOn) return setDashboards([]);
    if (!shown) return undefined;
    // One that can't be read leaves what's listed: the Dashboards view says why.
    const read = () => void dashboardsList(ALL_PROJECTS).then(setDashboards, () => {});
    read();
    return onDashboardsChanged(read);
  }, [shown, dashboardsOn]);
  useEffect(() => {
    if (!boardsOn) return setBoards([]);
    if (!shown) return undefined;
    // As above: the Board view says why.
    const read = () => void boardsList(ALL_PROJECTS).then((l) => setBoards(l.map(readBoard)), () => {});
    read();
    return onBoardsChanged(read);
  }, [shown, boardsOn]);
  return { dashboards, boards };
}

export interface QuickTypesArgs {
  type: QuickType | null;
  board: Board | null;
  devices: DevicesView | null;
  /** The worktrees of every machine. */
  lanes: readonly Lane[];
  project: string;
  now: number;
  shown: boolean;
  /** Nothing is typed, so the list is all there is of the type. */
  listing: boolean;
  /** What's looked for, empty for nothing, and how many a list of one type has at most. */
  query: string;
  most: number;
  /** The types' menu is open, which says how many there are of each. */
  menuOpen: boolean;
}

export function useQuickTypes({ type, board, devices, lanes, project, now, shown, listing, query, most, menuOpen }: QuickTypesArgs): { typed: TypeList | null; foundOthers: Row[]; howMany: ReadonlyMap<QuickType, number> } {
  const { dashboards, boards } = useKept(shown, !!board?.experimental?.dashboards, !!board?.experimental?.boards);
  const from = useMemo((): TypedFrom | null => board && { board, devices, lanes, dashboards, boards }, [board, devices, lanes, dashboards, boards]);
  const typed = useMemo(() => (from && type && listing ? typeList(type, from, project, now) : null), [from, type, listing, project, now]);
  const foundOthers = useMemo(() => (from && query ? findOthers(from, project, query, type ? most : undefined) : []), [from, project, query, type, most]);
  const howMany = useMemo(() => new Map(from && menuOpen ? TYPES.map((t) => [t.id, typeList(t.id, from, project, now).total] as const) : []), [from, menuOpen, project, now]);
  return { typed, foundOthers, howMany };
}
