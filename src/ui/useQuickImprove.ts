// Improve Codealong & Switch-to-Codealong-Dev controller for the quick panel (improve.ts,
// DevSetupDialog.tsx): manages captured window screenshots, follows Codealong's source worktree
// (locally or on a linked Mac), and handles adding the Codealong project or starting dev setup.

import { useEffect, useRef, useState, type RefObject } from 'react';
import { devSetupTask, type AgentTask } from '../agentTasks';
import { getConfig, saveConfig } from '../api';
import { shortOf } from '../devices';
import { CODEALONG_PROJECT, improvePrompt, improveWords, remoteImproveLane, withCodealongProject } from '../improve';
import { useLatest } from '../latest';
import { errorText } from '../report';
import { flag, writeStored } from '../stored';
import type { Attachment, Board, DevicesView, Lane } from '../types';

/** Don't suggest this again, ticked in Switch to Codealong Dev? (DevSetupDialog.tsx). */
export const NO_DEV_KEY = 'codealong.quick.no-dev-setup';

export interface QuickImproveArgs {
  board: Board | null;
  devices: DevicesView | null;
  setLaneId: (id: string | null) => void;
  setDevice: (d: string | null) => void;
  setProject: (p: string) => void;
  setError: (e: string | null) => void;
  setInfo: (i: string | null) => void;
  refocus: () => void;
  /** The panel's start as of its latest render, read at the moment Set it up is clicked: the
   *  panel can follow the source to another Mac before the config is read, and the session
   *  starts on the account the button named. */
  startNow: RefObject<StartFn>;
}

type StartFn = (over?: { lane: Lane; newWorktree: boolean; agent?: string; only?: string[]; prompt?: string }) => void;

export function useQuickImprove(args: QuickImproveArgs) {
  const { board, devices, setLaneId, setDevice, setProject, setError, setInfo, refocus, startNow } = args;

  // Improve Codealong (improve.ts): the pictures of the windows the engine took as it opened the
  // panel, which go into the prompt; null when the panel is open for anything else.
  const [improve, setImprove] = useState<{ shots: Attachment[] } | null>(null);
  const improveNow = useLatest(improve);
  // Opened for Improve Codealong in the installed app: Switch to Codealong Dev? is asked first
  // (DevSetupDialog.tsx), until it's answered; once you say not to again (`NO_DEV_KEY`), no open
  // asks it.
  const [devAsk, setDevAsk] = useState(false);

  // Improve Codealong's pictures of the windows, shown with the attachments and sent after them:
  // with a start, a send to a session, a todo saved.
  const shots = improve?.shots ?? [];
  const withShots = (words: string) => (improve ? improvePrompt(words, improve.shots) : words);
  // Improving with Codealong's source on none of this Mac's worktrees: the board says it's in
  // none of your projects (improve.ts), and a project can be made for it, after which the board
  // lists its worktrees and the panel moves onto them, once; or another of your Macs has it, and
  // the panel moves there once the board says this Mac has none, the pictures going with the
  // prompt (actions.rs `carry_attachments`).
  const remoteSource = improve && !board?.improve?.laneId ? remoteImproveLane(devices?.lanes ?? []) : null;
  const improveNote = improve ? improveWords(board?.improve, !board || board.loading, remoteSource) : null;
  const improveSource = board?.improve?.source ?? null;
  // In the installed app, Switch to Codealong Dev? first (DevSetupDialog.tsx). The session it
  // starts sets up this machine, so it goes to the source's checkout here, or to a chat of its
  // own here that clones one: never to another Mac's source, which the panel waits to move to.
  const askingDev = devAsk && !!improve && !!board?.improve?.installed;
  // An open while it's up leaves it the keyboard (useQuickSize), even one that finds it still up
  // from before the panel was put away.
  const askingDevNow = useLatest(askingDev);
  const devSourceLane = board?.improve?.laneId ? board.lanes.find((l) => l.id === board.improve?.laneId && !l.device) : undefined;
  const devSource = devSourceLane?.path ?? improveSource?.root ?? null;

  // A session Codealong offers (agentTasks.ts) that's asked for here, not opened on the panel by
  // another window: it starts as a Return would, in its worktree or this machine's chats.
  const startTask = (task: AgentTask, start: StartFn) => {
    const where = board?.lanes.find((l) => (task.laneId ? l.id === task.laneId : l.startsChats && !l.device));
    if (!where) {
      setError('There’s no place on this machine to start the session yet: try again once the board is read.');
      return;
    }
    start({ lane: where, newWorktree: false, prompt: task.prompt });
  };

  const setUpDev = (dontAsk: boolean) => {
    // The start as the panel stands at the click: once the dialog is gone the panel follows a
    // source on another Mac there (the effect below), before the config is read, and a start of
    // then would be that Mac's, with none of this one's accounts.
    const start = startNow.current;
    setDevAsk(false);
    if (dontAsk) writeStored(NO_DEV_KEY, flag, true);
    // The folders Codealong looks for repos in, for the clone; without them it's asked where.
    getConfig()
      .then((view) => view.config.scan)
      .catch(() => [])
      .then((scan) => startTask(devSetupTask(devSource, scan, devSourceLane?.id ?? null), start));
  };

  const closeDevAsk = (dontAsk: boolean) => {
    setDevAsk(false);
    if (dontAsk) writeStored(NO_DEV_KEY, flag, true);
    refocus();
  };

  // The source's worktree is taken from the board once per open: a worktree or Mac you pick
  // after that stands. Another Mac's waits for the board, which may yet find one here.
  const improveFollowed = useRef(false);
  const remoteSourceId = board && !board.loading && !board.improve?.source ? (remoteSource?.id ?? null) : null;
  const remoteSourceProject = remoteSource?.project ?? null;
  const improveProject = improve ? (board?.improve?.project ?? (remoteSourceId ? remoteSourceProject : null)) : null;
  const setLaneIdNow = useLatest(setLaneId);
  const setDeviceNow = useLatest(setDevice);
  const setProjectNow = useLatest(setProject);
  useEffect(() => {
    if (!improve || improveFollowed.current || askingDev) return;
    if (board?.improve?.laneId) {
      improveFollowed.current = true;
      setLaneIdNow.current(board.improve.laneId);
      setDeviceNow.current(null);
      if (board.improve.project) setProjectNow.current(board.improve.project);
    } else if (remoteSourceId) {
      improveFollowed.current = true;
      setLaneIdNow.current(remoteSourceId);
      setDeviceNow.current(shortOf(remoteSourceId));
      if (remoteSourceProject) setProjectNow.current(remoteSourceProject);
    }
  }, [improve, askingDev, board?.improve?.laneId, board?.improve?.project, remoteSourceId, remoteSourceProject, setLaneIdNow, setDeviceNow, setProjectNow]);

  const addCodealongProject = () => {
    if (!improveSource) return;
    const source = improveSource;
    setError(null);
    getConfig()
      .then((view) => saveConfig(withCodealongProject(view.config, source)))
      .then(() => setInfo(`Added the ${CODEALONG_PROJECT} project; its worktrees come onto the board in a moment.`))
      .catch((e: unknown) => setError(errorText(e)));
  };

  return {
    improve,
    setImprove,
    improveNow,
    setDevAsk,
    improveFollowed,
    improveProject,
    shots,
    withShots,
    improveNote,
    askingDev,
    askingDevNow,
    devSource,
    setUpDev,
    closeDevAsk,
    addCodealongProject,
  };
}
