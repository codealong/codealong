// The board what waits on you is worked out from (quick.ts `windowRows`): this Mac's, with your other
// devices' sessions that wait here too, the connected ones' (devices.ts `floatingLanes`), and their
// bots. For what works through it (ui/WaitingWork.tsx) and for the main window's count of it.

import { useMemo } from 'react';
import { floatingBots, floatingLanes, withBots } from './devices';
import type { Board, DevicesView, Lane } from './types';

/** `board` with the changes made here on top, `engineBoard` without. `there` is the other devices'
 *  part of it. */
export function useWaitingBoard(engineBoard: Board | null, board: Board | null, devices: DevicesView | null, deviceLanes: Lane[]): { everywhere: Board | null; there: Lane[] } {
  const there = useMemo(() => floatingLanes(engineBoard?.devices, deviceLanes), [engineBoard?.devices, deviceLanes]);
  const theirBots = useMemo(() => floatingBots(engineBoard?.devices, devices), [engineBoard?.devices, devices]);
  const everywhere = useMemo(() => (board && there.length > 0 ? withBots({ ...board, lanes: board.lanes.concat(there) }, theirBots) : board), [board, there, theirBots]);
  return { everywhere, there };
}
