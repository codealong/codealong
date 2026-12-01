// Listen-now controller for the quick panel (meetings.rs `now`, listening.ts): loads calendar
// meetings and hearing status on open, persists the chosen listening options, and starts a
// meeting session with failure rollback.

import { useEffect, useState, type Dispatch, type RefObject, type SetStateAction } from 'react';
import { hearingStatus, hideQuick, listenNow, meetingsAhead, tellOpener } from '../api';
import { useLatest } from '../latest';
import { askProblem, LISTEN_KEPT, listenKept, nowAsk, nowMeeting, nowRow, type ListenKept } from '../listening';
import { nextDraft, type QuickDraft } from '../quick';
import { errorText } from '../report';
import { useStored } from '../stored';
import type { Attachment, HearingStatus, Lane, ListenAsk, MeetingAhead } from '../types';
import type { Heard } from './useQuickDictation';

/** How Listen now was last asked: what its session does with what it hears, and what's heard
 *  (listening.ts `ListenKept`). */
const LISTEN_KEY = 'codealong.quick.listen';

export interface QuickListenState {
  listen: boolean;
  setListen: Dispatch<SetStateAction<boolean>>;
  listenWas: RefObject<boolean>;
  listenHow: ListenKept;
  setMeetings: Dispatch<SetStateAction<MeetingAhead[]>>;
  setNotMeeting: Dispatch<SetStateAction<string | null>>;
  setAskedMeeting: Dispatch<SetStateAction<MeetingAhead | null>>;
  hearing: HearingStatus | null;
  calendarMeeting: MeetingAhead | null;
  itsMeeting: MeetingAhead | null;
  listenAsk: ListenAsk;
  setListenAsk: (next: Partial<ListenAsk>) => void;
  listenProblem: string | null;
  /** The listen row for the worktree the panel is on now (`lane`), which the panel works out
   *  after this hook has run, so it's handed in rather than kept from an earlier render. */
  listenRowAt: (lane: Lane | null) => ReturnType<typeof nowRow>;
  listenToIt: (ctx: {
    /** Where its session starts: the worktree the panel is on as ⏎ is pressed. */
    lane: Lane | null;
    hearingHere: Heard | null;
    addingNow: { name: string } | null;
    attached: Attachment[];
    project: string;
    laneId: string | null;
    device: string | null;
    opener: string | null;
    fullPromptNow: RefObject<string>;
    todoIdsNow: RefObject<string[]>;
    improveNow: RefObject<{ shots: Attachment[] } | null>;
    clearPrompt: () => void;
    setError: (e: string | null) => void;
    setInfo: (i: string | null) => void;
    setActiveKey: (k: string | null) => void;
    setDraft: Dispatch<SetStateAction<QuickDraft | null>>;
    setAsChat: (v: boolean) => void;
    setImprove: (v: { shots: Attachment[] } | null) => void;
    setTodoIds: (v: string[]) => void;
    setSendTo: (v: string | null) => void;
    setRecall: (v: number | null) => void;
    setProject: (v: string) => void;
    setLaneId: (v: string | null) => void;
    setDevice: (v: string | null) => void;
    setText: (v: string) => void;
    setAttached: (v: Attachment[]) => void;
    reopen: (restore: () => void) => void;
  }) => void;
}

export function useQuickListen(shown: boolean, opens: number, text: string): QuickListenState {
  // Opened to listen (`[shortcuts] listen`, Listen now in the windows): the box asks what the
  // meeting is, nothing is listed, and ⏎ has Codealong hear it from then on, with a session
  // started for it, in a chat of its own until a worktree is picked.
  const [listen, setListen] = useState(false);
  const listenWas = useLatest(listen);
  // How it was last asked, kept for the next meeting.
  const [listenHow, setListenHow] = useStored(LISTEN_KEY, listenKept, LISTEN_KEPT);
  // What this Mac can hear with, and the meetings in the day ahead, read as the panel opens to
  // listen; and the one of them you said this isn't, by its id.
  const [hearing, setHearing] = useState<HearingStatus | null>(null);
  const [meetings, setMeetings] = useState<MeetingAhead[]>([]);
  const [notMeeting, setNotMeeting] = useState<string | null>(null);
  // The meeting it was opened for, picked in your meetings, whatever its time (`nowMeeting`).
  const [askedMeeting, setAskedMeeting] = useState<MeetingAhead | null>(null);

  // Opened to listen: what this Mac can hear with, for what macOS will ask, and the meetings in
  // the day ahead, for the one going on. Not said when a read fails: Listen now then offers no
  // meeting from the calendar and says nothing of what macOS will ask, and listens all the same.
  useEffect(() => {
    if (!shown || !listen) return;
    let over = false;
    meetingsAhead().then(
      (all) => !over && setMeetings(all),
      () => {},
    );
    hearingStatus().then(
      (h) => !over && setHearing(h),
      () => {},
    );
    return () => {
      over = true;
    };
  }, [shown, listen, opens]);

  // The meeting in your calendar it would be of, the one it was opened for or one going on or
  // about to start, unless you said it isn't that one; what it asks for, from how it was last
  // asked and what's typed.
  const calendarMeeting = listen ? nowMeeting(meetings, askedMeeting) : null;
  const itsMeeting = calendarMeeting && calendarMeeting.id !== notMeeting ? calendarMeeting : null;
  const listenAsk = nowAsk(listenHow, text);
  const setListenAsk = (next: Partial<ListenAsk>) => setListenHow((how) => ({ role: next.role ?? how.role, mic: next.mic ?? how.mic, system: next.system ?? how.system, start: next.start ?? how.start }));
  // Why it can't listen as it stands: this Mac can't transcribe, or nothing is picked to hear.
  const listenProblem = hearing?.status.why ?? askProblem(listenAsk);
  const listenRowAt = (lane: Lane | null) => nowRow({ kept: listenHow, meeting: itsMeeting, where: lane && !lane.startsChats ? `in ${lane.callsign}` : 'as a chat of its own' });

  /** Listen now: Codealong hears the meeting from this moment, with a session started for it,
   *  which shows on the board once it has the listening. The panel closes at once; a start that
   *  fails brings it back with what you wrote and why. Files attached aren't passed on. */
  const listenToIt: QuickListenState['listenToIt'] = (ctx) => {
    // Not while a press is heard into the box, as a start isn't.
    if (ctx.hearingHere) return;
    if (listenProblem) {
      ctx.setError(listenProblem);
      return;
    }
    // The worktree picked below is still coming onto the board: its session would start in
    // another one meanwhile, as a new session's would (`start`).
    if (ctx.addingNow) {
      ctx.setInfo(`Still adding ${ctx.addingNow.name}; listen again in a moment.`);
      return;
    }
    // What the panel was set to, for a start that fails: it may be open for something else by then.
    const kept = { text, attached: ctx.attached, project: ctx.project, laneId: ctx.laneId, device: ctx.device, notMeeting, askedMeeting };
    const id = Date.now();
    const to = ctx.opener ?? 'main';
    const named = itsMeeting?.title.trim() || listenAsk.prompt.split('\n')[0].trim();
    ctx.clearPrompt();
    ctx.setError(null);
    ctx.setActiveKey(null);
    void tellOpener(to, { phase: 'begin', id, label: named ? `Starting a session to listen to ${named}…` : 'Starting a session to listen…' });
    void hideQuick();
    const lane = ctx.lane;
    listenNow({ meeting: itsMeeting?.id, lane: lane && !lane.startsChats ? lane.id : undefined, ask: listenAsk })
      .then((listening) => tellOpener(to, { phase: 'end', id, key: listening?.session ?? null, message: null }))
      .catch((e: unknown) => {
        void tellOpener(to, { phase: 'end', id, key: null, message: null });
        // Back as it was set to listen, whatever it has been opened for since (the hearing can
        // fail many seconds on): a meeting's name put back into a panel that finds sessions
        // would be looked for, sent to Jev and kept as a prompt's draft.
        ctx.reopen(() => {
          // A prompt written there since, not sent, is kept as a draft, as an open keeps one: ↑
          // brings it back once the panel finds and starts again.
          if (!listenWas.current) {
            const typed = ctx.fullPromptNow.current;
            const typedFor = ctx.todoIdsNow.current;
            const typedOver = ctx.improveNow.current?.shots;
            ctx.setDraft((d) => nextDraft(typed, typedFor, d, typedOver));
          }
          setListen(true);
          ctx.setAsChat(true);
          ctx.setImprove(null);
          ctx.setTodoIds([]);
          ctx.setSendTo(null);
          ctx.setRecall(null);
          ctx.setProject(kept.project);
          ctx.setLaneId(kept.laneId);
          ctx.setDevice(kept.device);
          setNotMeeting(kept.notMeeting);
          setAskedMeeting(kept.askedMeeting);
          ctx.setText(kept.text);
          ctx.setAttached(kept.attached);
          ctx.setError(errorText(e));
        });
      });
  };

  return {
    listen,
    setListen,
    listenWas,
    listenHow,
    setMeetings,
    setNotMeeting,
    setAskedMeeting,
    hearing,
    calendarMeeting,
    itsMeeting,
    listenAsk,
    setListenAsk,
    listenProblem,
    listenRowAt,
    listenToIt,
  };
}
