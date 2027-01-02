// Quick-panel open/fold/hide bridge with quick.rs (`window.__quickOpen`, `window.__quickFold`,
// `window.__quickPending`, `onQuickHidden`) plus start-options and devices refresh.

import { useEffect, type Dispatch, type RefObject, type SetStateAction } from 'react';
import { flushSync } from 'react-dom';
import { aimedAtNothing, type Aim } from '../aim';
import { boardSeen, getBoard, getDevices, inPreview, onQuickHidden, startOptions, type QuickOpen } from '../api';
import { shortOf } from '../devices';
import { sessionHomes } from '../lanes';
import { useLatest } from '../latest';
import { clearNotice, failedNotice, reportNotice } from '../notices';
import { ALL_PROJECTS, CHATS, nextDraft, type QuickDraft } from '../quick';
import type { PickerKind } from '../quickKeys';
import { errorText } from '../report';
import { agentId, START_OPTIONS_NOTICE, startOptionsFailed } from '../start';
import { asText, flag, readStored } from '../stored';
import { primaryHolds, todoItem, todosPrompt } from '../todos';
import type { Attachment, Board, DevicesView, MeetingAhead, Route, StartOptions, StartPlace } from '../types';
import { onStartMade } from '../startsMade';
import { OPTIONS_FOR_MS } from '../useRemoteOptions';
import type { HeldRepo } from '../useStartChoice';
import { NO_DEV_KEY } from './useQuickImprove';
import { MARGIN } from './useQuickSize';

declare global {
  interface Window {
    /** Opens the panel for what Codealong asks, with the board, and returns its height once it's
     *  laid out (quick.rs calls it). */
    __quickOpen?: (context: QuickOpen | null, board: Board | null) => number;
    /** An open that came before the page was up, for the page to do once it is. */
    __quickPending?: [QuickOpen | null, Board | null];
    /** Folds the panel to the chip that holds your prompt, and returns the size its window is to
     *  be, or null when there's no prompt to hold (quick.rs `put_aside` calls it). */
    __quickFold?: () => [number, number] | null;
  }
}

export interface QuickOpenArgs {
  projectKey: string;
  cachedOptions: RefObject<{ at: number; options: StartOptions } | null>;
  shownNow: RefObject<boolean>;
  setOptions: Dispatch<SetStateAction<StartOptions | null>>;
  setBoard: Dispatch<SetStateAction<Board | null>>;
  setDevices: Dispatch<SetStateAction<DevicesView | null>>;
  setShown: Dispatch<SetStateAction<boolean>>;
  setFolded: Dispatch<SetStateAction<boolean>>;
  foldedNow: RefObject<boolean>;
  foldChip: RefObject<HTMLDivElement | null>;
  caretKept: RefObject<boolean>;
  openedToHear: RefObject<boolean>;
  heldRepo: RefObject<HeldRepo>;
  setOpens: Dispatch<SetStateAction<number>>;
  setRoom: Dispatch<SetStateAction<number | null>>;
  setOpener: Dispatch<SetStateAction<string | null>>;
  setPicker: Dispatch<SetStateAction<PickerKind | null>>;
  setError: Dispatch<SetStateAction<string | null>>;
  routes: RefObject<Map<string, Route>>;
  addTurn: RefObject<number>;
  setAdding: Dispatch<SetStateAction<{ name: string; from: string | null; laneId: string | null } | null>>;
  setImprove: Dispatch<SetStateAction<{ shots: Attachment[] } | null>>;
  setDevAsk: Dispatch<SetStateAction<boolean>>;
  recalledOver: RefObject<{ improve: { shots: Attachment[] } | null; place: { project: string; laneId: string | null; device: string | null; asChat: boolean } | null } | null>;
  improveFollowed: RefObject<boolean>;
  setListen: Dispatch<SetStateAction<boolean>>;
  setNotMeeting: Dispatch<SetStateAction<string | null>>;
  setAskedMeeting: Dispatch<SetStateAction<MeetingAhead | null>>;
  setMeetings: Dispatch<SetStateAction<MeetingAhead[]>>;
  setAsChat: Dispatch<SetStateAction<boolean>>;
  setProject: Dispatch<SetStateAction<string>>;
  setLaneId: Dispatch<SetStateAction<string | null>>;
  setTodoIds: Dispatch<SetStateAction<string[]>>;
  listenWas: RefObject<boolean>;
  fullPromptNow: RefObject<string>;
  todoIdsNow: RefObject<string[]>;
  improveNow: RefObject<{ shots: Attachment[] } | null>;
  setDraft: Dispatch<SetStateAction<QuickDraft | null>>;
  loadPrompt: (raw: string) => string;
  setSendTo: Dispatch<SetStateAction<string | null>>;
  setRecall: Dispatch<SetStateAction<number | null>>;
  setType: (type: null) => void;
  setAgent: (v: string | null) => void;
  setEffort: (v: string | null) => void;
  setPlace: (v: StartPlace | null) => void;
  setDevice: Dispatch<SetStateAction<string | null>>;
  setNewWorktree: (v: boolean) => void;
  setIncognito: Dispatch<SetStateAction<boolean>>;
  setActiveKey: Dispatch<SetStateAction<string | null>>;
  aim: RefObject<Aim | null>;
  opening: RefObject<'script' | 'page' | null>;
  reported: RefObject<number>;
  holdsPromptNow: RefObject<boolean>;
}

/** Wires `window.__quickOpen`, `window.__quickFold`, `window.__quickPending`, and `onQuickHidden`. */
export function useQuickOpen(args: QuickOpenArgs): void {
  const {
    projectKey,
    cachedOptions,
    shownNow,
    setOptions,
    setBoard,
    setDevices,
    setShown,
    setFolded,
    foldedNow,
    foldChip,
    caretKept,
    openedToHear,
    heldRepo,
    setOpens,
    setRoom,
    setOpener,
    setPicker,
    setError,
    routes,
    addTurn,
    setAdding,
    setImprove,
    setDevAsk,
    recalledOver,
    improveFollowed,
    setListen,
    setNotMeeting,
    setAskedMeeting,
    setMeetings,
    setAsChat,
    setProject,
    setLaneId,
    setTodoIds,
    listenWas,
    fullPromptNow,
    todoIdsNow,
    improveNow,
    setDraft,
    loadPrompt,
    setSendTo,
    setRecall,
    setType,
    setAgent,
    setEffort,
    setPlace,
    setDevice,
    setNewWorktree,
    setIncognito,
    setActiveKey,
    aim,
    opening,
    reported,
    holdsPromptNow,
  } = args;

  const loadPromptNow = useLatest(loadPrompt);

  // Opening. Codealong opens the panel with a script that calls `window.__quickOpen` with what
  // it opens for and the board, and shows the panel at the height it returns. WebKit runs that
  // script at the page's full priority, and whatever a hidden page does after it at background
  // priority, which a busy Mac starves for seconds (quick.rs): so the whole open, laid out and
  // measured, happens before the script returns. Where accounts can start comes from a copy
  // read earlier, and a stale one is read again after.
  useEffect(() => {
    let reading = false;
    const readOptions = () => {
      if (reading) return;
      reading = true;
      startOptions()
        .then((o) => {
          cachedOptions.current = { at: Date.now(), options: o };
          setOptions(o);
          clearNotice(START_OPTIONS_NOTICE);
        })
        // A failed read leaves the copy there is, and says so until a read works.
        .catch((e: unknown) => reportNotice(startOptionsFailed(e)))
        .finally(() => {
          reading = false;
        });
    };
    const apply = (ctx: QuickOpen, b: Board | null) => {
      caretKept.current = !!ctx.keep && foldedNow.current;
      openedToHear.current = !!ctx.talk;
      setFolded(false);
      setPicker(null);
      setRoom(ctx.room ?? null);
      if (!ctx.keep) {
        routes.current.clear();
        // It starts where work is by now, whatever it opens with.
        heldRepo.current = null;
        setOpener(ctx.opener ?? null);
        setError(null);
        // A folder still being added is no longer what's picked.
        addTurn.current += 1;
        setAdding(null);
        // Improve Codealong (improve.ts) opens on Codealong's own project and worktree, as the
        // board has them, with the pictures the engine took of the windows.
        const improving = ctx.improve && typeof ctx.improve === 'object' ? ctx.improve : null;
        setImprove(improving);
        setDevAsk(!!improving && !readStored(NO_DEV_KEY, flag, false));
        recalledOver.current = null;
        improveFollowed.current = false;
        // Listening starts a chat of its own too, until a worktree is picked for it.
        setListen(!!ctx.listen);
        setNotMeeting(null);
        setAskedMeeting(ctx.listen ? (ctx.meeting ?? null) : null);
        // Opened for a meeting picked elsewhere: what an earlier open read of the day ahead
        // said of it (that it was being heard, say) may be so no longer, and only this open's
        // read is to say otherwise (`nowMeeting`).
        if (ctx.listen && ctx.meeting) setMeetings([]);
        setAsChat(!!ctx.chat || !!ctx.listen);
        const at = improving ? (b?.improve?.laneId ?? null) : (ctx.laneId ?? null);
        // The chat shortcut opens on General chat for this open alone, the project picked before
        // being where the next opens.
        setProject(improving && b?.improve?.project ? b.improve.project : ctx.chat ? CHATS : (ctx.project ?? readStored(projectKey, asText, ALL_PROJECTS)));
        setLaneId(at);
        setTodoIds(ctx.todos ?? (ctx.todo ? [ctx.todo] : []));
        // What was typed to name a meeting is no prompt to keep as a draft.
        const typed = listenWas.current ? '' : fullPromptNow.current;
        const typedFor = todoIdsNow.current;
        const typedOver = improveNow.current?.shots;
        setDraft((d) => nextDraft(typed, typedFor, d, typedOver));
        loadPromptNow.current(ctx.prompt ?? '');
        setSendTo(null);
        setRecall(null);
        setType(null);
        setAgent(ctx.account ? agentId(ctx.account, null) : null);
        setEffort(null);
        setPlace(null);
        setDevice(at ? shortOf(at) : null);
        setNewWorktree(false);
        setIncognito(false);
        setActiveKey(null);
      }
      if (b) {
        setBoard(b);
        // A todo asked for without its prompt (by the floating bar, which doesn't have it)
        // starts the way the Todo view starts it: as its prompt, in its worktree.
        const ids = ctx.todos ?? (ctx.todo ? [ctx.todo] : []);
        const ts = !ctx.keep && ctx.prompt === undefined ? ids.flatMap((id) => b.todos.find((x) => x.id === id) ?? []) : [];
        if (ts.length > 0) {
          const homes = sessionHomes(b.lanes);
          const now = Date.now();
          loadPromptNow.current(todosPrompt(ts, (t) => primaryHolds(t, homes, now)));
          const laneById = new Map(b.lanes.map((l) => [l.id, l]));
          if (!ctx.laneId) setLaneId(ts.map((t) => todoItem(t, laneById, homes, new Map()).lane?.id).find(Boolean) ?? null);
        }
      }
      // Whatever the pointer rests on as the panel shows wasn't aimed at.
      aim.current = aimedAtNothing(aim.current);
      setShown(true);
      setOpens((n) => n + 1);
    };
    const refresh = (b: Board | null) => {
      if (!cachedOptions.current || Date.now() - cachedOptions.current.at >= OPTIONS_FOR_MS) readOptions();
      // Your other machines, for starting there and for a search to find their sessions, when
      // there are any; while the panel is up it follows them.
      if (b?.devices?.enabled)
        getDevices()
          .then((d) => {
            if (d) setDevices(d);
            clearNotice('quick-devices');
          })
          .catch((e: unknown) => reportNotice(failedNotice('quick-devices', 'Can’t read your other devices', 'The quick panel couldn’t read your other machines, so it can’t start sessions there', e)));
    };
    const openNow = (by: 'script' | 'page', ctx: QuickOpen, b: Board | null) => {
      opening.current = by;
      try {
        flushSync(() => apply(ctx, b));
      } finally {
        opening.current = null;
      }
      refresh(b);
    };
    // Opened by Codealong's script: laid out and measured before it returns. Its board is the one
    // the next push changes, so the panel doesn't read it again for that.
    window.__quickOpen = (ctx, b) => {
      if (b) boardSeen(b);
      openNow('script', ctx ?? {}, b);
      return reported.current;
    };
    // Folded by Codealong as another window takes the keyboard: the chip is drawn before this
    // returns, where the card's top was, and the window shrinks round it after.
    window.__quickFold = () => {
      if (!holdsPromptNow.current) return null;
      flushSync(() => {
        setFolded(true);
        setPicker(null);
      });
      const r = foldChip.current?.getBoundingClientRect();
      return r ? [Math.ceil(r.width) + 2 * MARGIN, Math.ceil(r.height) + 2 * MARGIN] : null;
    };
    // Opened some other way (the preview, or a script that came before the page was up): the
    // page reads the board itself if it has to, and sends its height once it's laid out.
    const openLater = (ctx: QuickOpen, b: Board | null) => {
      (b ? Promise.resolve(b) : getBoard())
        .then((fresh) => openNow('page', ctx, fresh))
        .catch((e: unknown) => {
          setError(errorText(e));
          openNow('page', ctx, null);
        });
    };
    readOptions();
    // Whom Auto and the groups start moves with usage, and with each start: read again as one goes,
    // and each minute the panel is up.
    const offStarts = onStartMade(readOptions);
    const again = setInterval(() => shownNow.current && readOptions(), OPTIONS_FOR_MS);
    // Within the script that says so, like an open: the board pushes stop at once, not whenever
    // the hidden page next gets to run.
    const offHidden = onQuickHidden(() =>
      flushSync(() => {
        setShown(false);
        setFolded(false);
        setPicker(null);
      }),
    );
    const early = window.__quickPending;
    delete window.__quickPending;
    if (early) openLater(early[0] ?? {}, early[1]);
    // A browser preview has no engine to open it.
    else if (inPreview) openLater({}, null);
    return () => {
      delete window.__quickOpen;
      delete window.__quickFold;
      offHidden();
      offStarts();
      clearInterval(again);
    };
    // Once: the refs and setters are the same objects on every render.
  }, [
    projectKey,
    cachedOptions,
    shownNow,
    setOptions,
    setBoard,
    setDevices,
    setShown,
    setFolded,
    foldedNow,
    foldChip,
    caretKept,
    openedToHear,
    heldRepo,
    setOpens,
    setRoom,
    setOpener,
    setPicker,
    setError,
    routes,
    addTurn,
    setAdding,
    setImprove,
    setDevAsk,
    recalledOver,
    improveFollowed,
    setListen,
    setNotMeeting,
    setAskedMeeting,
    setMeetings,
    setAsChat,
    setProject,
    setLaneId,
    setTodoIds,
    listenWas,
    fullPromptNow,
    todoIdsNow,
    improveNow,
    setDraft,
    loadPromptNow,
    setSendTo,
    setRecall,
    setType,
    setAgent,
    setEffort,
    setPlace,
    setDevice,
    setNewWorktree,
    setIncognito,
    setActiveKey,
    aim,
    opening,
    reported,
    holdsPromptNow,
  ]);
}
