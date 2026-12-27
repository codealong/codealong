// The waiting window's page (waiting.rs has its window): what waits on you, one at a time, in a
// window of its own that you size and keep where you like. It shows the first session that needs
// you, with its conversation and the box that answers it (SessionCard.tsx), or a PR waiting on
// your review with the box that reviews it (PrCard.tsx), or a todo due with the box that starts a
// session on it (TodoCard.tsx, as the notch shows one), and goes on to the next as each is dealt
// with: every session in every project that needs you, then the PRs waiting on your review, then
// the todos due, then the sessions whose turn ended, by default (`[queue] order`), each the
// longest wait first (quick.ts `windowRows`, queue.ts `byPlace`), snoozed ones left out. With nothing waiting it says so, and once you're through
// with the last one, how that went (QueueEnd.tsx, as the notch says it); the first that comes to
// wait on you then shows by itself.
//
// It works through them as a session's panel in Sessions and the notch do, with the same keys,
// from the same code (queue.ts, useWaitingQueue.ts): ⏎ sends and stays to watch the reply, ⌘⏎
// sends (or allows the call the session waits on) and goes on to the next, ⌘E marks a finished
// turn seen and goes on, ⌘] or ⌥⇧↓ skips to the next and ⌘[ or ⌥⇧↑ goes back, ⌥↑ ⌥↓ step
// along what waits, and ⌃- ⌃⇧- go back and forward through the ones looked at here
// (history.ts). The session's own shortcuts (⌃⌘A, ⌃⌘R, ⌃⌘P) are its card's.
//
// What's around a session (its worktree and todos) shows in the main window, which comes forward
// beside this one; a session it came from, or that came of it, shows here in its place, and so
// does a PR from its chip or from a link to it in the conversation: its card leads back to the
// session, and once the PR is merged, reviewed or snoozed the window goes back there rather than
// on (PrCard.tsx `from`), as the main window's panel does.
//
// The window has no title bar (waiting.rs): the card's head is one, and with nothing shown the
// whole window drags.

import { useEffect, useMemo, useRef, useState } from 'react';
import { onReloadMenu, onWaitingHidden, onWaitingOpen, showMain, waitingAsked, type WaitingOpen } from '../api';
import { boardAhead, useAhead } from '../ahead';
import { useKeyPerf } from '../perf';
import { useTypingTrace } from '../typingTrace';
import { followBoard } from '../followBoard';
import { useViewKeys } from '../mainKeys';
import { clearNotice, failedNotice, reportNotice } from '../notices';
import { ALL_PROJECTS } from '../quick';
import { reuse } from '../reuse';
import type { Board } from '../types';
import { useDeviceLanes, useDevices, useObserve } from '../useDevices';
import { reloadCard } from './cardHost';
import { MachinesShown } from './MachineChip';
import { ProjectIcons, projectIconMap, ProjectShown } from './ProjectSaid';
import { useTheme } from './ThemeSwitch';
import { useKeysShown } from '../keysShown';
import { useToolDisplaySync } from '../toolDisplay';
import { WaitingWork, type WaitingHandle } from './WaitingWork';

/** Where the sessions looked at here are kept, for ⌃- and ⌃⇧- (history.ts), apart from the other
 *  windows'. */
const LOOKED_KEY = 'codealong.sessionHistory:waiting';
const BOARD_NOTICE = 'waiting-board';

export function Waiting() {
  const [engineBoard, setBoard] = useState<Board | null>(null);
  // Changes made in any window that the engine hasn't shown yet (ahead.ts), on top of the board.
  const ahead = useAhead();
  const board = useMemo(() => (engineBoard ? boardAhead(engineBoard, ahead) : null), [engineBoard, ahead]);
  // What moves the caret in its box, for the perf log (typingTrace.ts).
  useTypingTrace(engineBoard?.perfLog ?? false);
  // How long typed keys take to show, for it too (perf.ts).
  useKeyPerf(engineBoard?.perfLog ?? false);
  // Up, or put away: the page follows the board only while it's up.
  const [up, setUp] = useState(true);
  // Counts the times it was brought up after being put away, and the one the board was last read
  // for: what it shows first goes by a board read since, not the one it had when put away.
  const [opened, setOpened] = useState(0);
  const [readFor, setReadFor] = useState(-1);
  useTheme(board?.theme ?? 'system');
  useKeysShown(board?.showKeys);
  useToolDisplaySync(board?.tools);

  // Followed afresh each time it's brought up (followBoard.ts): any board that comes then, read or
  // pushed, was made since it came up.
  useEffect(() => {
    if (!up) return;
    const following = followBoard(
      (b) => {
        setBoard((prev) => (prev ? reuse(prev, b) : b));
        setReadFor(opened);
        clearNotice(BOARD_NOTICE);
      },
      (e) => reportNotice(failedNotice(BOARD_NOTICE, 'Can’t read sessions', 'The waiting window couldn’t read your sessions', e)),
    );
    return following.off;
  }, [up, opened]);
  // Your other devices' sessions wait here too (WaitingWork.tsx), with what any window changed of
  // them (useDevices.ts).
  const devices = useDevices(up);
  const deviceLanes = useDeviceLanes(devices, ahead);
  // What it knows of the changes ahead of the engine follows the board while it's up.
  useObserve(engineBoard, devices, up && !!engineBoard);

  // What the latest open asked is read as the page comes up, and each open after that comes as an
  // event. Whether it's up as the events say, at once: put away and brought up again in one go, it
  // starts afresh, before a render would say it was put away.
  const work = useRef<WaitingHandle>(null);
  const upNow = useRef(true);
  useEffect(() => {
    const apply = (asked: WaitingOpen | null) => {
      const wasUp = upNow.current;
      upNow.current = true;
      setUp(true);
      if (!wasUp) setOpened((n) => n + 1);
      work.current?.open(asked, wasUp);
    };
    const offOpen = onWaitingOpen(apply);
    const offHidden = onWaitingHidden(() => {
      upNow.current = false;
      setUp(false);
    });
    void waitingAsked().then(apply, () => apply(null));
    return () => {
      offOpen();
      offHidden();
    };
  }, []);
  // A view's keys: Codealong's window comes forward over this one, as Open in main window has it.
  useViewKeys();
  // View › Reload with this window in front reloads it as ⌘R on its card does.
  useEffect(() => onReloadMenu(() => work.current && void reloadCard(work.current.report)), []);

  const projectIcons = useMemo(() => projectIconMap(board?.projects), [board?.projects]);
  // What waits comes from every project, so a session says its project before its worktree.
  return (
    <ProjectShown.Provider value={ALL_PROJECTS}>
      <ProjectIcons.Provider value={projectIcons}>
        <MachinesShown devices={devices} usage={board?.usage}>
          <WaitingWork handle={work} engineBoard={engineBoard} board={board} devices={devices} deviceLanes={deviceLanes} project={ALL_PROJECTS} up={up} read={readFor === opened} lookedKey={LOOKED_KEY} ownWindow showMain={(r) => void showMain(r)} />
        </MachinesShown>
      </ProjectIcons.Provider>
    </ProjectShown.Provider>
  );
}
