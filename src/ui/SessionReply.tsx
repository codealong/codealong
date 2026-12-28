// Answering a session from Codealong: a box that sends it a message where it runs (send.rs), and
// its approval/question prompts above the box (SessionApproval.tsx). The session panel, floating
// bar's peek, and waiting window all end with `Reply`.
//
// Sending clears the box at once and the thread shows the message on its way (ahead.ts), so you
// can go on writing the next; messages to one session go in the order you sent them. One that
// doesn't go is back in the box, with why. What you wrote is kept per session across every window
// (drafts.ts) until sent.
//
// The box supports slash commands (`/fork`, `/side`) and session skills (`skills.ts`), `!` shell
// commands (`runCommand` or ⌥⏎ into the session's shell), voice dictation and calls (`VoiceButtons`), stop
// shortcuts (⌘. or Escape twice within `STOP_AGAIN_MS`), suggested replies (`SuggestedReplies`),
// and mid-turn send-now (`⌃⏎`).

import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ClipboardEvent, type ReactNode } from 'react';
import { sendAhead, sending, useAhead } from '../ahead';
import { awayOf } from '../away';
import { shortOf } from '../devices';
import { refreshTheirs } from '../terminals';
import { dismissSuggestions, forkSession, moveSessionWhenFree, runCommand, sessionAckReturned, sessionCancel, setSessionDoneAfter, sideAsk, sideStop, sideWindow, switchSessionEffort, switchSessionMode, switchSessionModel, switchSessionPlace } from '../api';
import { filesToAttach, keepFiles, useFileDrop } from '../attachInput';
import { addToDraft, onDraftChange, readDraft, returnQueuedLocked, sideDraft, writeDraft } from '../drafts';
import { noteDraftTaken } from '../typingTrace';
import { asideable, seenable, stoppable } from '../lanes';
import { askedSide, beingRead, notAsked, shownSide, showSides, startingSide, useAside, usePopped, useSideAnswer, useSideRunning } from '../side';
import { COMMANDS, commandWords, doneCommandRefused, slashCommand, slashMatches } from '../slash';
import { usePromptMentions } from './ProjectTeam';
import { completed, matching, mentionsIn, sessionSkills, skillNamed, typedAt, writtenFor } from '../skills';
import { rememberResumed, resumeChoice, resumedIn, resumeIn, withResumePlace, type ResumePicks } from '../start';
import { switchPlacesFor, type PlaceSwitch } from '../switchPlace';
import { accountOf, useDeviceStartAccounts } from '../startAccounts';
import { useSessionSkills } from '../useSkills';
import { mergeAttachments, splitAttachments, withAttachments } from '../todos';
import type { Attachment, DeviceView, Sent, Session, StartPlace } from '../types';
import { bangCommand } from './RunButton';
import { AttachmentStrip } from './DescriptionEditor';
import { ModeControls, nextMode } from './ModeLabel';
import { BoxText, cx, OneLine } from './primitives';
import { BoxPlace, offersResume, SessionAgent } from './SessionAgent';
import { ContextMeter } from './ContextMeter';
import { dialogUp } from './focusTrap';
import { SESSION_SIDES, SideStrip, type SideWindowCan } from './SideStrip';
import { SlashList, type SlashOption } from './SlashList';
import { chordedReply, SuggestedReplies, type Denies, type PickHow } from './SuggestedReplies';
import { useLatest } from '../latest';
import { enterEndsTalk } from '../talk';
import { callee, REPLY_CHORDS, signInTo, type AccountMoves } from '../menus';
import { clickAdvances, type QueueAdvance } from '../queue';
import type { MoveFollow } from '../handoff';
import { errorText } from '../report';
import { bare, chordPressed, cmd, held, keysIn, platform, typed } from '../platform';
import { useKeysAlways } from '../keysShown';
import { Approval, type CallKeys } from './SessionApproval';
import { SessionAwayFoot } from './AwayBox';
import { DeviceBadge } from './DeviceBadge';
import { HostAppFoot } from './HostAppBits';
import { asideTitle, SendButton, sendButtonTitle, VoiceButtons } from './SendButton';
import { bangSays, bangTitle, boxAnswers, boxHint, boxPlace, clearLanded, hint, land, peekLanded, replyPlaceholder, runsWhere, stopTimedOutNote, subscribeLanded, takesReply, typesCommands, useShellWay, useWay, type Note } from './replyWays';

export { asideHint, asideTitle, sendTitle, VoiceButtons } from './SendButton';

export { bangSays, bangTitle, boxAnswers, boxPlace, replyPlaceholder, stopTimedOutNote, takesReply, typesCommands, useShellWay, useWay } from './replyWays';
export { remoteAnswerWhere } from './SessionApproval';

/** Nothing picked for a resume: it goes on where it went on last, on the account's own model. */
const NO_PICKS: ResumePicks = { agent: null, effort: null, place: null };

/** The box grows to this many lines, then scrolls. */
const LINES = 8;
/** How long a Stop waits for the turn to end before saying it hasn't. */
const STOP_WAIT_MS = 8000;
/** How long after an Escape in the box a second one stops its turn. */
const STOP_AGAIN_MS = 2000;

/** What the box says of the device a session runs on (DeviceBadge.tsx), and whether it's reached. */
type DeviceBadgeTag = Pick<DeviceView, 'name' | 'short' | 'color' | 'online' | 'lastSeen' | 'linkedBack' | 'cutOff'>;

interface ComposerProps {
  session: Session;
  project?: string;
  terminal: string;
  /** The device it runs on, when that's another of yours: said beside its account, which is that
   *  device's, so a message isn't sent thinking it goes to this one. */
  machine?: DeviceBadgeTag | null;
  /** Puts the cursor in the box as it shows. */
  autoFocus?: boolean;
  /** The box is the side conversation's whatever shows: it's in the side conversation's own
   *  window (`SideReply`). */
  onlyAside?: boolean;
  /** While a bot reconnects, or nothing reaches its device (AwayBox.tsx), let typing continue
   *  without acting on its session. */
  draftOnly?: boolean;
  /** The session waits on you (Approval above says for what): what you write waits too. */
  waiting?: boolean;
  /** As a message goes on its way: the box is clear and the thread shows it. */
  onSending?: () => void;
  /** After a message went through, with what happened. */
  onSent?: (sent: Sent) => void;
  /** A message didn't go and no box on its session was showing to say so. It's back in the
   *  session's draft. */
  onFailed?: (why: string) => void;
  /** Advances the queue on ⌘⏎, ⌘-click, or discrete prompt clicks (`queue.ts`). */
  advance?: QueueAdvance;
  /** ⌘⏎ asking its side conversation: it asks with what it's handed, and the session leaves what
   *  waits on you until the side conversation answers (menus.ts `askAside`). */
  onAsked?: (ask: (seen: boolean) => Promise<boolean>) => void;
  /** The window's keyboard works through what waits on you (the notch, the waiting window): the
   *  keys of the replies suggested for it work from anywhere in it, not only from the box. */
  keyed?: boolean;
  /** ⌘⏎ with nothing written allows the call the session waits on, then goes on where there's a
   *  next. */
  onAllow?: () => void;
  /** ⌘⌫ in an empty box denies it, and stays: what to do instead goes in the box. */
  onDeny?: () => void;
  /** Sending while it waits denies the call and tells it what you wrote instead, then with `next`
   *  goes on as ⌘⏎ does. Resolves with why it didn't go, or null once it did. */
  onDenySaying?: (words: string, next: boolean) => Promise<string | null>;
  /** What it waits on is questions it asks, which a send declines rather than denies: for the
   *  box's words. */
  asked?: boolean;
  /** Where a command led by `!` written in the box runs: the folder the session works in, on its
   *  Mac (RunButton.tsx `runFolder`). It runs in a terminal of yours and the session is told what
   *  it printed (api.ts `runCommand`), or with ⌥⏎ in the session's own shell where its harness
   *  takes it (`useShellWay`). None for a session on an older device that doesn't accept remote
   *  runs, where `!` goes as any message does. */
  runIn?: string;
  /** That terminal is one of Codealong's own under the session, not a new tab of your terminal
   *  app (`[apps] run_in`). */
  runsUnder?: boolean;
  /** The window is worked from the keyboard and says its keys on a strip (SessionPanel.tsx
   *  `QueueStrip`), so the box's foot says the box's own keys too when it has nothing else to say. */
  sayKeys?: boolean;
  /** The accounts it can move or hand off to: its account selector lists all their models, and
   *  picking one opens the quick confirmation dialog (`onMove`, MoveAccount.tsx). */
  moves?: AccountMoves;
  onMove?: (to: string, model?: string | null, modelLabel?: string | null) => void;
  /** Follows a confirmed agent self-move in place once its copy lands on the board. */
  onFollowMove?: (copy: Promise<MoveFollow>) => void;
  /** What its panel offers above the box, with the replies suggested for it: a snooze until the
   *  time its last reply says the work goes on (SnoozeSuggestion.tsx). Not over a side
   *  conversation's box. */
  above?: ReactNode;
}

/** What the box has to say: how something done in it went, or what what's typed will do; or, with
 *  `keys`, only the keys that aren't a chat box's usual ones, which only a window that says its
 *  keys on a strip shows (`ComposerProps.sayKeys`). With `attn`, what the next key does, in amber. */
interface BoxSays {
  text: string;
  error: boolean;
  /** It says keys, so it shows only in a window that says them (`sayKeys`). */
  keys: boolean;
  /** It says nothing but keys, so it shows only where keys do (keysShown.ts). */
  keysOnly?: boolean;
  attn?: boolean;
}

/** Stop control shared by a session's composer and its open side conversation: tracks `stopping`
 *  (with `STOP_WAIT_MS` timeout), double-Escape arming (`STOP_AGAIN_MS`), and the window-wide `⌘.`
 *  chord. Stopping a side conversation drains and returns any queued questions to its draft box. */
/** Moving where a running or hosted session runs, from its box's place chip (switchPlace.ts):
 *  at once; while it's busy, once it's free, to the place picked, or with where it runs picked
 *  again, staying there; and with Move now (`now`), to that place at once, stopped first. Which
 *  place it's moving to while that's asked, for the box's note. */
function usePlaceMove(s: Session, placeSwitch: PlaceSwitch | null, setNote: (n: Note | null) => void, onFailed?: (why: string) => void) {
  const [movingPlace, setMovingPlace] = useState<string | null>(null);
  const movePlace = (to: StartPlace, now = false) => {
    if (movingPlace || !placeSwitch || (to === placeSwitch.current && !placeSwitch.moving)) return;
    const key = s.key;
    const target = placeSwitch.places.find((p) => p.place === to)?.label ?? to;
    const later = !now && (!!placeSwitch.busy || to === placeSwitch.current);
    setMovingPlace(target);
    setNote(null);
    (later ? moveSessionWhenFree(key, to) : switchSessionPlace(key, to, now))
      .then(
        (sent) => {
          if (to !== placeSwitch.current) rememberResumed(s.account, to);
          land(key, { text: sent.message, error: false });
        },
        (e: unknown) => {
          const why = errorText(e);
          if (!land(key, { text: why, error: true })) onFailed?.(why);
        },
      )
      .finally(() => setMovingPlace(null));
  };
  return { movingPlace, movePlace };
}

function useStopControl(s: Session, aside: boolean, setNote: (n: Note | null) => void, draftOnly?: boolean) {
  const sideRun = useSideRunning(s.key);
  const canStop = !draftOnly && (aside ? sideRun.running : stoppable(s));
  const hosted = !!s.hosted;
  const [stopping, setStopping] = useState(false);
  useEffect(() => {
    if (!stopping) return;
    if (!canStop) {
      setStopping(false);
      return;
    }
    const t = window.setTimeout(() => {
      setStopping(false);
      setNote({ text: aside ? 'It hasn’t stopped yet. Press Stop again to end its copy.' : stopTimedOutNote({ hosted }), error: true });
    }, STOP_WAIT_MS);
    return () => window.clearTimeout(t);
  }, [stopping, canStop, hosted, aside, setNote]);
  const stop = () => {
    if (stopping) return;
    setStopping(true);
    setNote(null);
    if (aside) {
      sideStop(s.key, sideRun.from).then(
        (returned) => {
          if (returned.length > 0) addToDraft(sideDraft(s.key), returned.join('\n\n'), true);
        },
        (e: unknown) => {
          setStopping(false);
          setNote({ text: errorText(e), error: true });
        },
      );
      return;
    }
    sessionCancel(s.key).then(
      (said) => setNote({ text: said, error: false }),
      (e: unknown) => {
        setStopping(false);
        setNote({ text: errorText(e), error: true });
      },
    );
  };
  const stopNow = useRef(stop);
  stopNow.current = stop;
  // An Escape while it can be stopped, waiting on a second to stop it.
  const [escaped, setEscaped] = useState(false);
  const stopsAgain = escaped && canStop && !stopping;
  // It's taken back once that's long ago, or the turn has ended, so the next turn's first Escape
  // doesn't stop it.
  useEffect(() => {
    if (!escaped) return;
    if (!canStop) {
      setEscaped(false);
      return;
    }
    const t = window.setTimeout(() => setEscaped(false), STOP_AGAIN_MS);
    return () => window.clearTimeout(t);
  }, [escaped, canStop]);
  // ⌘. stops it too, as it stops things in the Mac's own apps, wherever the focus is in the window.
  useEffect(() => {
    if (!canStop) return;
    const onKey = (e: KeyboardEvent) => {
      if (!chordPressed(REPLY_CHORDS.stop, e) || e.defaultPrevented || dialogUp()) return;
      e.preventDefault();
      stopNow.current();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [canStop]);
  return { sideRun, canStop, stopping, stop, stopsAgain, setEscaped };
}

function Composer({ session: s, project, terminal, machine, autoFocus, onlyAside = false, draftOnly, waiting, onSending, onSent, onFailed, advance, onAsked, keyed = false, onAllow, onDeny, onDenySaying, asked = false, runIn, runsUnder = false, sayKeys = false, moves, onMove, above }: ComposerProps) {
  const away = awayOf(machine);
  // A side conversation shows above the box, in this window and every other, so the box is its.
  const aside = useAside(s.key) || onlyAside;
  // Out in a window of its own, where what's asked of it here shows.
  const popped = usePopped(s.key) && !onlyAside;
  // The box holds the draft for where it sends: the session's, or its side conversation's, kept
  // apart so what's typed for one never goes to the other.
  const draft = aside ? sideDraft(s.key) : s.key;
  const draftNow = useLatest(draft);
  const [draftInit] = useState(() => splitAttachments(readDraft(draft)));
  const [text, setTextNow] = useState(draftInit.text);
  const [attached, setAttachedNow] = useState<Attachment[]>(draftInit.attachments);
  const [drafting, setDrafting] = useState(draft);
  if (drafting !== draft) {
    const next = splitAttachments(readDraft(draft));
    setDrafting(draft);
    setTextNow(next.text);
    setAttachedNow(next.attachments);
  }
  // A message to this session on its way, from this box or any other.
  const going = sending(useAhead(), s.key);
  const [note, setNote] = useState<Note | null>(() => peekLanded(s.key));
  const box = useRef<HTMLTextAreaElement>(null);
  const field = useRef<HTMLDivElement>(null);
  const latest = useRef(text);
  latest.current = text;
  const attachedNow = useRef(attached);
  attachedNow.current = attached;
  const way = useWay(s);
  // The suggestions (by when they were made) that what this box sent answered, or that were
  // dismissed here: they go at once, the board saying so a moment later.
  const [answered, setAnswered] = useState<number | null>(null);
  const suggestionList = useRef<HTMLDivElement>(null);
  const root = useRef<HTMLDivElement>(null);

  // Where a session on this Mac that isn't running goes on, and on what (SessionAgent.tsx), when
  // its account offers a choice; without one, a send resumes it in a terminal. The place and the
  // model are chips beside Send, where a running one's model is. A session on another device is
  // switched there, with the accounts that device has.
  const device = shortOf(s.key);
  const resumable = way?.kind === 'resume' && !device;
  // A Cursor app chat is set to its model, the Codex app starts a thread's turn on the model and
  // effort it's on (codex/ipc.rs `codex_start_request`), and OpenCode's service runs a prompt on
  // the session's (opencode.rs `model_and_effort`), so where a send goes to one of those it says
  // them between turns too.
  const goesOnWithIt = way?.kind === 'cursor' || way?.kind === 'codex-app' || way?.kind === 'opencode';
  const allAccounts = useDeviceStartAccounts(device, resumable || s.live || !!s.hosted || goesOnWithIt || !!moves);
  const account = accountOf(allAccounts, s);
  const [resumePicks, setResumePicks] = useState<ResumePicks>(NO_PICKS);
  useEffect(() => setResumePicks(NO_PICKS), [s.key]);
  const resumeChosen = resumable && account ? resumeChoice(account, [], resumePicks, resumedIn(account.name), s.model) : null;
  const resuming = offersResume(resumeChosen) ? resumeChosen : null;
  const resumeHow = resuming ? resumeIn(resuming) : null;
  const resumePlace = resumeHow ? resuming?.places.find((p) => p.place === resumeHow.place) : undefined;
  const resumeWhere = resumeHow && { place: resumeHow.place, behind: !!resumePlace?.behind };
  const place = boxPlace(s, terminal, way, resumeHow && resumePlace ? { place: resumeHow.place, label: resumePlace.label } : null);
  const placeSwitch = !resuming ? switchPlacesFor(s, account, way) : null;
  const { movingPlace, movePlace } = usePlaceMove(s, placeSwitch, setNote, onFailed);
  // A running one says what model and effort it's on, beside Send, and where Codealong can switch
  // them (SessionAgent.tsx): one it runs (loaded or unloaded, since acp::switch picks it up
  // again), or one whose terminal or background job's box it types into, by its harness's
  // commands. One whose app goes on with it is switched in the app, running or not, from its next
  // turn (the Codex app's, codex/ipc.rs `codex_settings_request`).
  const inApp = goesOnWithIt && !!account?.switchesInApp;
  // Where its harness runs the commands it types at once, a turn needn't end first (Claude
  // Code's; send.rs `switch`); Codealong's own agents queue a switch for after the current turn.
  const midTurn = !s.hosted && !!account?.switchesMidTurn;
  const switchable = !!s.hosted || (s.live && typesCommands(way));
  const switches = !!account && (account.models?.length ?? 0) > 0 && (inApp || (switchable && (!!s.hosted || !!account.switchesModel)));
  const switchesEffort = !!account && (account.efforts?.length ?? 0) > 0 && (inApp || (switchable && (!!s.hosted || !!account.switchesEffort)));
  const saysModel = !resuming && (s.live || !!s.hosted || goesOnWithIt) && (switches || switchesEffort || !!s.model);
  const [switching, setSwitching] = useState(false);
  const switchTo = (switched: Promise<string>, failed?: () => void) => {
    setSwitching(true);
    setNote(null);
    switched
      .then(
        (said) => setNote({ text: said, error: false }),
        (e: unknown) => {
          failed?.();
          setNote({ text: errorText(e), error: true });
        },
      )
      .finally(() => setSwitching(false));
  };
  // Its mode switches here, any time (ModeLabel.tsx), on whichever device runs it: through the
  // agent of one Codealong runs, or by ⇧⇥ pressed in its terminal (cycle.rs). The one picked
  // shows at once, then the one the engine says it's in, which may be another (Accept edits for
  // Auto, on a model that doesn't take it), until the board has it, so a second ⇧⇥ steps on from
  // it.
  const modes = s.modes ?? [];
  const switchesMode = s.live && modes.length > 1;
  const [modePicked, setModePicked] = useState<string | null>(null);
  useEffect(() => setModePicked(null), [s.key, s.mode?.id]);
  const mode = (modePicked ? modes.find((m) => m.id === modePicked) : null) ?? s.mode;
  const switchMode = (id: string) => {
    setModePicked(id);
    const switched = switchSessionMode(s.key, id).then((r) => {
      setModePicked(r.mode);
      return r.message;
    });
    switchTo(switched, () => setModePicked(null));
  };

  const setText = (t: string) => {
    setTextNow(t);
    latest.current = t;
    writeDraft(draftNow.current, withAttachments(t, attachedNow.current));
  };
  const setAttached = (next: Attachment[]) => {
    setAttachedNow(next);
    attachedNow.current = next;
    writeDraft(draftNow.current, withAttachments(latest.current, next));
  };
  const clearBox = () => {
    setTextNow('');
    latest.current = '';
    setAttachedNow([]);
    attachedNow.current = [];
    writeDraft(draftNow.current, '');
  };
  const loadDraft = (raw: string): string => {
    const next = splitAttachments(raw);
    setTextNow(next.text);
    latest.current = next.text;
    setAttachedNow(next.attachments);
    attachedNow.current = next.attachments;
    return next.text;
  };

  // Another window wrote to this draft too, or sent what was written, or a prompt the session
  // took back was put back here.
  useEffect(
    () =>
      onDraftChange(draft, (raw, focus) => {
        noteDraftTaken(box.current, latest.current, splitAttachments(raw).text);
        const t = loadDraft(raw);
        const el = box.current;
        if (!focus || !el) return;
        el.focus();
        window.requestAnimationFrame(() => el.setSelectionRange(t.length, t.length));
      }),
    [draft],
  );

  // Queued prompts not sent because a hosted turn was stopped or failed come back into the
  // session's own reply box once per id, and are acknowledged to the server once durably saved.
  const returnedQueued = s.returnedQueued;
  useEffect(() => {
    void returnQueuedLocked(s.key, returnedQueued ?? []).then((ack) => {
      if (ack.length > 0) {
        // Failure is harmless: the ids are already recorded in localStorage so they won't replay,
        // and the next open or board update retries acknowledging them.
        void sessionAckReturned(s.key, ack).catch(() => {});
      }
    });
  }, [s.key, returnedQueued]);

  // How this session's sends go, whichever box sent them. A message that didn't go is back in the
  // draft, so the box takes the draft again.
  useEffect(() => {
    // Said here, so no later box says it again. (An effect, not the initializer: StrictMode
    // mounts a box twice in development and keeps the second.)
    clearLanded(s.key);
    return subscribeLanded(s.key, (n) => {
      setNote(n);
      if (!n.error) return;
      loadDraft(readDraft(draftNow.current));
      box.current?.focus();
    });
  }, [s.key, draftNow]);

  useLayoutEffect(() => {
    const el = box.current;
    if (!autoFocus || !el) return;
    el.focus();
    el.setSelectionRange(el.value.length, el.value.length);
  }, [autoFocus]);

  const { sideRun, canStop, stopping, stop, stopsAgain, setEscaped } = useStopControl(s, aside, setNote, draftOnly);
  const sendMenuOpen = useRef(false);

  // Where the caret is, for the `/name` being typed there; moved as the text is typed, the
  // caret moved, or a name finished.
  const [caret, setCaret] = useState(0);
  const team = usePromptMentions(aside ? undefined : project, s.key, text, setText);
  const mention = typedAt(text, Math.min(caret, text.length));
  // The session's skills, read once a slash is typed (its worktree's and its account's, on the
  // device it runs on, once that can be asked: one typed while it's away is sent after).
  const slash = !!mention || mentionsIn(text).length > 0;
  const skills = sessionSkills(useSessionSkills(s.key, slash && !away), s.harness);

  const canSendDone = doneCommandRefused(s, { aside, waiting: !!waiting, hasPrompt: true }) === null;

  /** Sends what's in the box, or a suggested reply that was `chosen` (the box keeping what's in
   *  it), into the turn it's taking at once with `now`, or arming Done after turn with
   *  `doneAfter`; says whether there was anything to send. A deny it sends goes on to the next
   *  with `next` once it's in. */
  const send = (now = false, next = false, chosen?: string, doneAfter = false, overrideText?: string): boolean => {
    // A skill's name goes as the session's harness takes it.
    const raw = overrideText ?? text;
    const words = chosen?.trim() ?? writtenFor(raw.trim(), skills, s.harness);
    const t = chosen !== undefined ? words : withAttachments(words, attached);
    if (draftOnly || !t) return false;
    if (waiting) return denySaying(t, next, chosen !== undefined);
    setNote(null);
    if (chosen === undefined) clearBox();
    // What happens next is told to whichever box is showing then: this one may be gone by then
    // (the peek closes as it sends).
    const key = s.key;
    // What's sent answers what was suggested, which goes from here at once rather than when the
    // board says.
    const suggestedAt = s.suggestions?.at;
    if (resumeHow) rememberResumed(s.account, resumeHow.place);
    sendAhead(s, t, { now, doneAfter, resume: resumeHow ?? undefined }).then(
      (sent) => {
        if (suggestedAt !== undefined && !sent?.opened) setAnswered(suggestedAt);
        const base = sent?.message ?? 'Sent.';
        land(key, { text: doneAfter && !sent?.opened ? `${base} Marks done when finished.` : base, error: false });
        onSent?.(sent);
      },
      (e: unknown) => {
        const why = errorText(e);
        if (!land(key, { text: why, error: true })) onFailed?.(why);
      },
    );
    onSending?.();
    return true;
  };

  // The keyboard and Send button advance only when the message actually left the box.
  const submitMessage = (how: 'send' | 'next' | 'done') => {
    if (waiting) return void send(false, how === 'next');
    if (send(false, false, undefined, how === 'done') && how !== 'send') advance?.onDone(how === 'done' ? 'sent · marks done when finished.' : 'sent.');
  };

  /** Runs `/done`: with a prompt, sends it and arms Done after turn; alone, arms or cancels Done
   *  after turn on a running session. Guards via `doneCommandRefused` just like ⌥⌘⏎. */
  const runDoneCommand = (rest: string, goNext = false): boolean => {
    const hasPrompt = !!(rest.trim() || attached.length > 0);
    const refused = doneCommandRefused(s, { aside, waiting: !!waiting, hasPrompt });
    if (refused) {
      setNote({ text: refused, error: true });
      return false;
    }
    if (hasPrompt) {
      const went = send(false, false, undefined, true, rest);
      if (went && goNext) advance?.onDone('sent · marks done when finished.');
      return went;
    }
    const key = s.key;
    setNote(null);
    clearBox();
    setSessionDoneAfter(key, !s.doneAfter).then(
      (said) => land(key, { text: said, error: false }),
      (e: unknown) => {
        const why = errorText(e);
        if (!land(key, { text: why, error: true })) onFailed?.(why);
      },
    );
    return true;
  };

  /** While it waits on a call or questions that can be answered here: denies or declines it with
   *  `t` as what to do instead. The box clears at once, and has what you wrote back, with why, if
   *  it doesn't go. A suggested reply that was `chosen` leaves the box as it is, and is put in it
   *  if it doesn't go. */
  const denySaying = (t: string, next: boolean, chosen = false): boolean => {
    if (!onDenySaying) return false;
    const key = s.key;
    const typed = chosen ? t : withAttachments(text, attached);
    const suggestedAt = s.suggestions?.at;
    setNote(null);
    if (!chosen) clearBox();
    void onDenySaying(t, next).then((why) => {
      if (why == null) {
        if (suggestedAt !== undefined) setAnswered(suggestedAt);
        return;
      }
      writeDraft(key, [typed, readDraft(key)].filter((x) => x.trim()).join('\n\n'));
      if (!land(key, { text: why, error: true })) onFailed?.(why);
    });
    return true;
  };

  // `/fork`, and what follows it for the copy. The box clears at once, as a send does, and has it
  // back, with why, if the fork doesn't go. Typed in a side conversation's box, the copy is told
  // what was asked and answered in the one shown, which the session never saw.
  const [forking, setForking] = useState(false);
  const fork = (prompt: string) => {
    if (forking) return;
    const key = s.key;
    const full = withAttachments(prompt, attached);
    const typed = withAttachments(text, attached);
    // It goes back where it was typed: the session's draft or its side conversation's.
    const from = draft;
    const side = (aside && shownSide(key)) || undefined;
    setForking(true);
    setNote(null);
    clearBox();
    forkSession(key, { background: true, prompt: full, side })
      .then(
        (started) => void land(key, { text: started?.message ?? 'Forked in the background.', error: false }),
        (e: unknown) => {
          const why = errorText(e);
          writeDraft(from, [typed, readDraft(from)].filter((t) => t.trim()).join('\n\n'));
          if (!land(key, { text: why, error: true })) onFailed?.(why);
        },
      )
      .finally(() => setForking(false));
  };

  // Its account signed in again in your terminal, as the usage bar's chip does: the session isn't
  // sent anything, and those its sign-in stopped are told to carry on once it's done
  // (reconnect.rs).
  const signInHere = (rest: string) => {
    const key = s.key;
    // It takes nothing after it, and what was typed stays to be sent another way.
    if (rest) return void setNote({ text: '/login takes nothing after it: it signs the account in.', error: true });
    setNote(null);
    setText('');
    if (device) return void setNote({ text: `${s.account} signs in on the Mac this session runs on: /login in its box there, or its chip in the usage bar.`, error: true });
    signInTo(s.account).then(
      (said) => land(key, { text: said, error: false }),
      (e: unknown) => {
        const why = errorText(e);
        if (!land(key, { text: why, error: true })) onFailed?.(why);
      },
    );
  };

  // A command led by `!`, which runs in a new tab of yours for the session to be told what it
  // printed once it ends, as Run on a `!` block does. It doesn't reach the session meanwhile, so
  // it goes while the session waits on you too. The box clears at once, and has it back, with
  // why, if it doesn't start.
  const [starting, setStarting] = useState(false);
  const runs = !aside && !!runIn && bangCommand(text);
  const runOwn = (): boolean => {
    if (!runIn || starting) return false;
    const t = text.trim();
    const key = s.key;
    setNote(null);
    setText('');
    setStarting(true);
    runCommand(key, runIn, t)
      .then(
        (said) => {
          if (shortOf(key)) refreshTheirs(key);
          land(key, { text: said, error: false });
        },
        (e: unknown) => {
          const why = errorText(e);
          writeDraft(key, [t, readDraft(key)].filter((x) => x.trim()).join('\n\n'));
          if (!land(key, { text: why, error: true })) onFailed?.(why);
        },
      )
      .finally(() => setStarting(false));
    return true;
  };

  // ⌥⏎ hands it to the session's harness instead, to run in the session's own shell as its own `!`
  // does (send.rs `shell_routes`): Claude Code's bash mode, Codex's terminal, OpenCode's service.
  // It goes as a message does, the box clearing at once and having it back, with why, if it
  // doesn't go. Whether the session takes a turn on it is its harness's (Claude Code's agent
  // does), so the board says when it's working.
  const shellWay = useShellWay(s, runs);
  const handOver = (): boolean => {
    const yours = `⏎ runs it ${runsWhere(terminal, runsUnder, machine?.name)}, as you.`;
    // Before the engine has said, it goes and the engine turns it down where it must; a session
    // Codealong runs has no shell of its own to hand it to (send.rs `deliver`).
    if (shellWay === null || s.hosted) {
      setNote({ text: keysIn(`Codealong can’t hand ${s.account} a command to run in its own shell from here; ${yours}`), error: true });
      return false;
    }
    if (waiting) {
      setNote({ text: keysIn(`It waits on you, so its shell can’t take a command now; ${yours}`), error: true });
      return false;
    }
    const t = text.trim();
    const key = s.key;
    setNote(null);
    setText('');
    sendAhead(s, t, { starts: false }).then(
      (sent) => {
        land(key, { text: sent?.message ?? 'Sent.', error: false });
        onSent?.(sent);
      },
      (e: unknown) => {
        const why = errorText(e);
        if (!land(key, { text: why, error: true })) onFailed?.(why);
      },
    );
    onSending?.();
    return true;
  };

  // `/side`, and the question after it. The box clears at once and the question shows above
  // it; one that can't be asked is back in the box, which stays the
  // side conversation's, with why. With no question it shows the side conversations kept from
  // before. ⌘⏎'s `onAsked` asks it, as it takes the session out of what waits on you.
  const [asking, setAsking] = useState(false);
  const askAside = (question: string, asked?: (ask: (seen: boolean) => Promise<boolean>) => void, now = false) => {
    if (asking) return;
    const key = s.key;
    const full = withAttachments(question, attached);
    setNote(null);
    clearBox();
    // Out in a window of its own, that comes forward to show it, leaving the keyboard here. It's
    // up already: only a window gone meanwhile fails, and the next `side-windows` puts it back
    // above this box.
    if (popped) void sideWindow(key, false).catch(() => {});
    if (!full) {
      showSides(key, { kind: 'list' });
      return;
    }
    // Asked while one is read, it goes on in that one, which is the open one from then on. That
    // shows, and until the engine says its copy started the box is still the side conversation's,
    // in every window.
    const from = beingRead(key);
    startingSide(key, full);
    setAsking(true);
    // Its answer shows as the engine tells of it (side.ts): what this resolves with can be behind
    // what's been heard since.
    const ask = (seen: boolean) =>
      sideAsk(key, full, from, seen, now)
        .then(
          (side) => (askedSide(key, side), true),
          (e: unknown) => {
            const why = errorText(e);
            const side = sideDraft(key);
            writeDraft(side, [full, readDraft(side)].filter((t) => t.trim()).join('\n\n'));
            notAsked(key);
            if (!land(key, { text: why, error: true })) onFailed?.(why);
            return false;
          },
        )
        .finally(() => setAsking(false));
    if (asked) asked(ask);
    else void ask(false);
  };

  /** Runs what's in the box when it's one of Codealong's commands, else sends it: to the session,
   *  or to its side conversation while that shows. A question asked on the side goes through
   *  `asked`, where it's given (`askAside`). */
  const submit = (asked?: (ask: (seen: boolean) => Promise<boolean>) => void, now = false, goNext = false): boolean => {
    if (runs) return runOwn();
    const command = slashCommand(text, s);
    if (!command && aside) {
      if (empty) return false;
      askAside(text.trim(), asked, now);
      return true;
    }
    if (!command) return send();
    if (command.command.name === 'fork') fork(command.rest);
    if (command.command.name === 'side') askAside(command.rest, command.rest.trim() ? asked : undefined, now);
    if (command.command.name === 'done') return runDoneCommand(command.rest, goNext);
    if (command.command.name === 'login') signInHere(command.rest);
    return true;
  };

  // A pasted or dropped screenshot or file goes into the attachment strip above the box; the
  // agent gets it natively where the harness takes images, or as a path it can read.
  const addAttachments = (kept: Attachment[]) => {
    setAttached(mergeAttachments(attachedNow.current, kept));
    window.requestAnimationFrame(() => box.current?.focus());
  };
  useFileDrop(field, addAttachments, (why) => setNote({ text: why, error: true }));
  const paste = (e: ClipboardEvent<HTMLTextAreaElement>) => {
    const files = filesToAttach(e);
    if (files.length === 0) return;
    e.preventDefault();
    keepFiles(files)
      .then(addAttachments)
      .catch((err: unknown) => setNote({ text: errorText(err), error: true }));
  };

  const empty = !text.trim() && attached.length === 0;
  // A command goes even while the session waits on you: it doesn't reach the session.
  const command = slashCommand(text, s);
  const commands = slashMatches(text, s, aside);
  // While a name is being typed at the caret, what it could be: Codealong's own commands (at
  // the start of the box, where they run), then the session's skills, less any those commands
  // take the name of there. Escape puts the list away until the name changes or another is
  // typed. A side conversation's box, which takes what's typed as words, lists only the commands
  // with words for it there.
  const atStart = !!mention && mention.start === text.length - text.trimStart().length;
  const taken = new Set(atStart ? COMMANDS.flatMap((c) => [c.name, ...(c.aliases ?? [])]) : []);
  const ownOptions: SlashOption[] = (mention && atStart ? commands : []).map((c) => ({ name: c.name, hint: commandWords(c, aside).args, about: commandWords(c, aside).about, own: true }));
  const options: SlashOption[] = !mention ? [] : aside ? ownOptions : [...ownOptions, ...matching(skills.filter((k) => !taken.has(k.name)), mention.name).map((k) => ({ name: k.name, hint: k.hint, about: k.description }))];
  // The name being typed and where, as Escape puts the list away for it.
  const mentionKey = mention ? `${mention.start}:${mention.name}` : null;
  const [closedFor, setClosedFor] = useState<string | null>(null);
  const [picked, setPicked] = useState(0);
  const listing = !away && options.length > 0 && closedFor !== mentionKey;
  const at = Math.min(picked, options.length - 1);
  /** Finishes the name at the caret as the option's, with the cursor after it. */
  const complete = (o: SlashOption) => {
    if (!mention) return;
    const next = completed(text, mention, o);
    setText(next.text);
    setCaret(next.caret);
    setPicked(0);
    window.requestAnimationFrame(() => {
      box.current?.focus();
      box.current?.setSelectionRange(next.caret, next.caret);
      // Focusing puts the old selection back for a moment, which the box reports.
      setCaret(next.caret);
    });
  };
  // A skill the box names whole, with what may follow it, for what the box says.
  const skill = !command && !listing ? skillNamed(text, skills) : undefined;
  // Replies suggested for it, above the box, while they're the session's: not while the box is a
  // side conversation's, a message is on its way, or the slash list has the room.
  const suggested = !draftOnly && s.suggestions && s.suggestions.replies.length > 0 && !aside && !going && !listing && answered !== s.suggestions.at ? s.suggestions : null;
  // While it waits on a call that can't be answered here, a reply can only go in the box.
  const suggestionBlocked = waiting && !onDenySaying ? 'It waits on you for something that can’t be answered from here, so this can go once it doesn’t' : undefined;
  // What a send does to what it waits on, where it does something.
  const denies: Denies | undefined = waiting && onDenySaying ? (asked ? 'question' : 'call') : undefined;
  const pickSuggestion = (reply: string, how: PickHow) => {
    if (how === 'edit') {
      const now = latest.current.trim() ? `${latest.current.trimEnd()}\n\n${reply}` : reply;
      setText(now);
      window.requestAnimationFrame(() => {
        box.current?.focus();
        box.current?.setSelectionRange(now.length, now.length);
      });
      return;
    }
    const next = how === 'next' && !!advance;
    // Sent and on to the next as ⌘⏎ does: a deny goes on once it's in.
    if (send(false, next, reply) && next && !waiting) advance?.onDone('sent.');
  };
  const dismissSuggested = () => {
    const at = s.suggestions?.at;
    if (at === undefined) return;
    setAnswered(at);
    box.current?.focus();
    dismissSuggestions(s.key).catch((e: unknown) => {
      setAnswered(null);
      setNote({ text: errorText(e), error: true });
    });
  };
  /** Gives the keyboard to the reply nearest the box, from ↑ in the empty box. */
  const intoSuggestions = (): boolean => {
    const replies = suggestionList.current?.querySelectorAll<HTMLButtonElement>('.ca-suggest-reply');
    const last = replies?.[replies.length - 1];
    last?.focus();
    return !!last;
  };
  // Each reply's key (⌘ and its number, menus.ts `SUGGESTION_CHORDS`) sends it from the box or the
  // list, and from anywhere in a window whose keys work through what waits (`keyed`). Heard before
  // anything else in the window, so the main window's ⌘ and a digit, which open its list's row's
  // places, never also run; from that list they still do. The first box to hear one takes it, so
  // no key ever sends two.
  const chordsNow = useLatest({ suggested, blocked: suggestionBlocked, pick: pickSuggestion, keyed });
  const suggesting = !!suggested;
  useEffect(() => {
    if (!suggesting) return;
    const onKey = (e: KeyboardEvent) => {
      const now = chordsNow.current;
      if (e.defaultPrevented || e.isComposing || !now.suggested || dialogUp()) return;
      if (!now.keyed && !(e.target instanceof Node && root.current?.contains(e.target))) return;
      const reply = chordedReply(e, now.suggested.replies);
      if (reply === null) return;
      e.preventDefault();
      e.stopPropagation();
      if (now.blocked) setNote({ text: now.blocked, error: true });
      else now.pick(reply, 'send');
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [suggesting, chordsNow]);
  // With nothing in the box, the button stops a turn that can be stopped (the session's, or its
  // open side conversation's); with something, it sends or asks.
  const stopButton = canStop && empty;
  // Escape and ⌘. stopping a turn are said in the placeholder only where keys show all the time.
  const keysAlways = useKeysAlways();
  // Into the turn it's taking at once, where it can be reached that way.
  const canSendNow = aside ? sideRun.running : !!s.steerable && !waiting;
  const said = (text: string, keys = false, keysOnly = keys): BoxSays => ({ text, error: false, keys, keysOnly });
  const keys = hint(waiting, !!advance?.hasNext, !!onAllow, denies, !empty, !!suggested && !text);
  const says: BoxSays | null = stopsAgain
    ? { text: 'Esc again stops its turn', error: false, keys: false, attn: true }
    : note?.error
    ? { ...note, keys: false }
    : going
      ? said('Sending…')
      : forking
        ? said('Forking…')
        : switching
        ? said('Switching its model…')
        : movingPlace
          ? said(`Moving to ${movingPlace}…`)
          : asking
          ? said('Asking a copy of it…')
          : starting
          ? said('Starting it in your terminal…')
          : runs
          ? said(bangSays(s, terminal, runsUnder, shellWay ?? null, machine?.name))
          : listing
          ? said(keysIn('↑ ↓ choose · ⇥ finishes the name · esc puts the list away'), true)
          : commands.length > 0
          ? said(commands.map((c) => `/${c.name} ${commandWords(c, aside).args}: ${commandWords(c, aside).about}`).join(' · '))
          : skill
          ? said(`/${skill.name}${skill.hint ? ` ${skill.hint}` : ''}: ${skill.description}`)
          : note
          ? said(note.text)
          : stopping
          ? said('Stopping…')
          : aside
          ? // The placeholder and the strip above say it asks on the side: only its key is left to say.
            !onlyAside && onAsked && (seenable(s) || asideable(s))
            ? said(keysIn('⌘⏎ asks and goes on: the session’s back once it answers'), true)
            : null
          : keys
          ? // While it waits on you the line says what ⏎ does to that (denies it), and when what you
            // write goes: not keys alone, so it shows whatever the setting.
            said(keys, true, !waiting)
          : null;
  const saying = says && (!says.keys || sayKeys) ? says : null;
  return (
    <div ref={root} className={cx('ca-composer', aside && 'is-aside')}>
      {listing && <SlashList options={options} active={at} onPick={complete} onHover={setPicked} />}
      {!aside && !listing && above}
      {team.menu}
      {team.share}
      {suggested && (
        <SuggestedReplies
          ref={suggestionList}
          suggestions={suggested}
          onPick={pickSuggestion}
          onDismiss={dismissSuggested}
          blocked={suggestionBlocked}
          denies={denies}
          next={!!advance}
          keyed={keyed}
          onLeave={() => box.current?.focus()}
        />
      )}
      <div
        ref={field}
        className="ca-composer-field"
        onMouseDown={(e) => {
          // A press anywhere in the box but its buttons and its menus puts the cursor in it.
          if ((e.target as Element).closest('button, textarea, .ca-picker')) return;
          e.preventDefault();
          box.current?.focus();
        }}
      >
        {attached.length > 0 && <AttachmentStrip items={attached} onRemove={(a) => setAttached(attachedNow.current.filter((x) => x.path !== a.path))} />}
        <BoxText
          ref={box}
          value={text}
          lines={LINES}
          hint={boxHint(s, replyPlaceholder(s, terminal, way, resumeWhere), { away, side: aside ? { running: sideRun.running, keys: keysAlways } : null, denies, stops: canStop && keysAlways })}
          onChange={(e) => {
            setText(e.target.value);
            setCaret(e.target.selectionStart);
            setPicked(0);
            setEscaped(false);
            if (note && (!note.error || away)) setNote(null);
          }}
          onSelect={(e) => { setCaret(e.currentTarget.selectionStart); team.onSelect(e); }}
          onBlur={() => { setEscaped(false); team.close(); }}
          onKeyDown={(e) => {
            // ⏎ ends a press whose words are this box's (talk.ts `enterEndsTalk`).
            if (e.key === 'Enter' && (enterEndsTalk(e.currentTarget, e.nativeEvent.isComposing, (err) => setNote({ text: errorText(err), error: true })) || (draftOnly && !e.shiftKey && !e.nativeEvent.isComposing))) {
              e.preventDefault();
              return;
            }
            if (team.onKeyDown(e)) return;
            // Keep the draft editable. Return can't submit it to the session that just left.
            if (draftOnly) return;
            // The list's keys come first while it's up: the arrows choose, ⇥ finishes the name,
            // and so does ⏎ unless the name is already whole, which sends it as ⏎ does. Escape
            // puts the list away, and stops nothing.
            if (listing && !e.nativeEvent.isComposing && typed(e)) {
              const whole = options[at].name === mention?.name;
              if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
                e.preventDefault();
                setPicked((at + (e.key === 'ArrowDown' ? 1 : options.length - 1)) % options.length);
                return;
              }
              if ((e.key === 'Tab' && !e.shiftKey) || (e.key === 'Enter' && !e.shiftKey && !whole)) {
                e.preventDefault();
                complete(options[at]);
                return;
              }
              if (e.key === 'Escape') {
                e.preventDefault();
                e.stopPropagation();
                setClosedFor(mentionKey);
                return;
              }
            }
            // While its turn can be stopped, a second Escape stops it, and the first keeps the
            // keyboard here (the window's Escape skips a key taken), saying so. One held down
            // repeats, which is still one press. When the split Send menu is open, let Escape
            // dismiss the menu first rather than arming or triggering Stop.
            if (e.key === 'Escape' && canStop && !stopping && !sendMenuOpen.current && !e.nativeEvent.isComposing) {
              e.preventDefault();
              if (e.repeat) return;
              if (stopsAgain) {
                setEscaped(false);
                stop();
              } else setEscaped(true);
              return;
            }
            // ⇧⇥ steps to its next mode, where it offers its modes here.
            if (e.key === 'Tab' && held(e, 'Shift') && switchesMode && !aside && !e.nativeEvent.isComposing) {
              e.preventDefault();
              const to = nextMode(modes, mode);
              if (to?.id && !switching) switchMode(to.id);
              return;
            }
            // ↑ in the empty box goes to the replies suggested above it, and nowhere else: the
            // window's own keys would read it as the list's once the box no longer has the keyboard.
            if (e.key === 'ArrowUp' && !text && suggested && bare(e) && !e.nativeEvent.isComposing && intoSuggestions()) {
              e.preventDefault();
              e.stopPropagation();
              return;
            }
            // ⌘⌫ with nothing written denies the call it waits on; with words, it deletes them as
            // it does in any box.
            if (chordPressed(REPLY_CHORDS.deny, e) && onDeny && !aside && empty) {
              e.preventDefault();
              onDeny();
              return;
            }
            // ⌃⏎ is Ctrl+Shift+Enter on Linux (platform.ts), so ⇧ stops only the rest.
            // macOS takes ⌃⌥⏎ for it too, as it always has.
            const sendNow = chordPressed(REPLY_CHORDS.sendNow, e) || (platform() === 'mac' && held(e, 'Ctrl', 'Alt'));
            if (e.key !== 'Enter' || (e.shiftKey && !sendNow) || e.nativeEvent.isComposing) return;
            // ⌥⏎ hands a command led by `!` to the session's own shell instead (`handOver`).
            if (runs && chordPressed(REPLY_CHORDS.queue, e)) {
              e.preventDefault();
              handOver();
              return;
            }
            // To the side conversation, or a command run here (`/fork`, `/done`, one led by `!`),
            // whatever the keys: ⌃⏎ sends immediately to a running side conversation, and ⌘⏎ asking
            // on the side goes on once it has asked (`onAsked`).
            if (command || aside || runs) {
              e.preventDefault();
              submit(cmd(e) ? onAsked : undefined, sendNow && aside && !command, cmd(e));
              return;
            }
            // ⌥⌘⏎ sends and marks done once the turn finishes without follow-up (and goes on to
            // the next waiting session in queue windows).
            if (chordPressed(REPLY_CHORDS.sendDone, e) && canSendDone && !empty) {
              e.preventDefault();
              submitMessage('done');
              return;
            }
            // ⌃⏎ sends it now; the engine sends it as usual where it can't, or the turn has ended.
            if (sendNow) {
              e.preventDefault();
              send(true);
              return;
            }
            // While it waits on a call answered here, ⌘⏎ answers it and goes on: what you wrote
            // denies it and is sent instead, as with ⏎, and an empty box allows it. Questions are
            // declined with what you wrote the same way.
            if (cmd(e) && waiting && onDenySaying && !empty) {
              e.preventDefault();
              send(false, true);
              return;
            }
            if (cmd(e) && onAllow && empty) {
              e.preventDefault();
              onAllow();
              return;
            }
            // While it waits on you ⏎ denies it with what you wrote, where it can be answered here
            // (and sends nothing elsewhere), and ⌘⏎ goes on to Allow (the waiting window's).
            if (waiting && cmd(e)) return;
            e.preventDefault();
            submitMessage(cmd(e) ? 'next' : 'send');
          }}
          onPaste={paste}
          aria-label={aside ? `Question on the side about ${s.title}` : `Message to ${s.title}`}
        />
        {away && machine && <SessionAwayFoot away={away} session={s} account={account} machine={machine} place={aside ? null : place} drafted={!empty} problem={note?.error ? note.text : null} box={box} onFailed={(text) => setNote({ text, error: true })} />}
        {!away && <div className="ca-composer-footrow" inert={draftOnly}>
          {/* What the next Escape does takes this room for the moment it shows, so it reads whole
              in a narrow box, where the note gets only what's left between. */}
          {!saying?.attn && (
            <div className="ca-composer-tools ca-composer-who">
              {/* The mode it runs in now; a side conversation's copy has a mode of its own. */}
              {!aside && <ModeControls session={s} mode={mode} modes={modes} switchesMode={switchesMode} disabled={switching} onPickMode={switchMode} onSwitch={switchTo} onDone={() => box.current?.focus()} />}
              {!aside && (
                <BoxPlace
                  {...place}
                  pick={
                    resuming
                      ? { places: resuming.places, value: resuming.placeNow, onPick: (p) => setResumePicks((picks) => withResumePlace(picks, p)), resuming: true }
                      : placeSwitch
                        ? { places: placeSwitch.places, value: placeSwitch.current, onPick: movePlace, switching: true, busy: placeSwitch.busy, moving: placeSwitch.moving, onNow: placeSwitch.movesNow ? () => placeSwitch.moving && movePlace(placeSwitch.moving, true) : undefined, disabled: !!movingPlace }
                        : null
                  }
                  onDone={() => box.current?.focus()}
                />
              )}
            </div>
          )}
          {/* A line of keys shows where keys do (keysShown.ts). */}
          {saying && <OneLine className={cx('ca-composer-note', saying.error && 'is-error', saying.attn && 'is-attn', saying.keysOnly && 'ca-keyhint')} role="status" text={saying.text} />}
          <div className="ca-composer-buttons">
            {!aside && <ContextMeter session={s} />}
            {machine && <DeviceBadge device={machine} now={Date.now()} />}
            {/* A side conversation's copy runs on the session's account, model and effort: said, not picked. */}
            {aside ? (
              <SessionAgent session={s} account={account} onDone={() => box.current?.focus()} />
            ) : (
              <SessionAgent
                session={s}
                account={account}
                accounts={allAccounts}
                resume={resuming && account ? { picks: resumePicks, chosen: resuming, onPicks: setResumePicks } : null}
                live={
                  saysModel
                    ? {
                        switches,
                        switchesEffort,
                        busy: switching ? 'once this switch is done' : inApp || s.hosted ? null : waiting ? 'once you’ve answered it' : !midTurn && (s.status === 'working' || !!s.stalledSince) ? 'once its turn ends' : null,
                        nextTurn: inApp || (!!s.hosted && (s.status === 'working' || s.status === 'needs' || !!s.stalledSince)),
                        onSwitch: (model) => switchTo(switchSessionModel(s.key, model)),
                        onEffort: (effort) => switchTo(switchSessionEffort(s.key, effort)),
                      }
                    : null
                }
                moves={moves}
                onMove={onMove}
                onDone={() => box.current?.focus()}
              />
            )}
            <VoiceButtons box={box} who={onlyAside ? null : callee(s)} onFailed={(text) => setNote({ text, error: true })} />
            <SendButton
              stopButton={!!stopButton}
              stopping={stopping}
              onStop={stop}
              single={
                runs || command || aside
                  ? {
                      icon: runs ? 'terminal' : (command?.command.icon ?? 'help'),
                      label: runs ? 'Run in your terminal' : command ? `Run /${command.command.name}` : 'Ask on the side',
                      title: runs ? bangTitle(s, terminal, runsUnder, shellWay ?? null, machine?.name) : keysIn(command ? `Run /${command.command.name} (⏎)` : asideTitle(canSendNow)),
                      disabled: (empty && !command) || ((!!command || aside) && (forking || asking)) || (runs && starting),
                      onClick: (altKey) => (runs && altKey ? handOver() : submit()),
                    }
                  : null
              }
              disabled={draftOnly || empty || (!!waiting && !onDenySaying)}
              title={sendButtonTitle({ waiting, denies, canSendNow: !!canSendNow, canSendDone, advance })}
              canSendDone={canSendDone}
              canSendNow={!!canSendNow}
              hasNext={!!advance?.hasNext && !waiting}
              onSend={(e) => submitMessage(clickAdvances(advance, e) ? 'next' : 'send')}
              onSendNext={() => submitMessage('next')}
              onSendDone={() => submitMessage('done')}
              onSendNow={() => send(true)}
              onMenuClose={() => box.current?.focus()}
              onMenuOpenChange={(open) => {
                sendMenuOpen.current = open;
              }}
            />
          </div>
        </div>}
      </div>
    </div>
  );
}

export interface ReplyProps extends Pick<ComposerProps, 'session' | 'project' | 'terminal' | 'draftOnly' | 'autoFocus' | 'onSending' | 'onSent' | 'onFailed' | 'advance'> {
  /** The device the session runs on, when that's another of yours. */
  device?: DeviceBadgeTag | null;
  /** Where a command led by `!` in the box runs (`ComposerProps.runIn`). */
  runIn?: string;
  /** Commands run in a terminal of Codealong's own under the session (`ComposerProps.runsUnder`). */
  runsUnder?: boolean;
  /** Opens the session where it lives, to answer what can't be answered here. */
  onOpen: () => void;
  keys?: boolean;
  onAnswered?: (said: string) => void;
  /** ⌘⏎ in its side conversation's box (`ComposerProps.onAsked`). */
  onAsked?: (ask: (seen: boolean) => Promise<boolean>) => void;
  /** The box says its own keys too, where the window says its keys on a strip
   *  (`ComposerProps.sayKeys`). */
  sayKeys?: boolean;
  /** Its account selector lists other accounts' models (`ComposerProps.moves`). */
  moves?: AccountMoves;
  onMove?: (to: string, model?: string | null, modelLabel?: string | null) => void;
  /** Follows a confirmed agent self-move in place once its copy lands on the board. */
  onFollowMove?: (copy: Promise<MoveFollow>) => void;
  /** What its panel offers inside the composer right above the field (`ComposerProps.above`):
   *  moved note or snooze suggestion. */
  above?: ReactNode;
  /** Withholds `advance` from `Approval` (e.g. while a bot's open-asks tray is up on this session), keeping `Composer`'s explicit ⌘⏎ / ⌘-click Send advancing. */
  holdApprovalAdvance?: boolean;
  /** Docked card rendered alongside `Approval` over `SideStrip` and `Composer` (e.g. `BotAskOver`). */
  docked?: ReactNode;
}

/** A session's side conversation in a window of its own (kept.rs `pop_side`, Peek.tsx): the
 *  conversation, filling the window, and the box that asks it, which is the side conversation's
 *  whatever shows. */
export function SideReply({ session, terminal, inWindow }: { session: Session; terminal: string; inWindow: SideWindowCan }) {
  return (
    <>
      <SideStrip key={`side:${session.key}`} sideKey={session.key} words={SESSION_SIDES} inWindow={inWindow} />
      <Composer key={`box:${session.key}`} session={session} terminal={terminal} autoFocus onlyAside />
    </>
  );
}

/** The bottom of a session's panel: what it waits on you for, if anything, its side conversation
 *  while it has one, and the box that sends it a message. The box is the same one throughout, so
 *  it keeps what's in it as the session starts and stops waiting. */
export function Reply({ session, project, terminal, device, runIn, runsUnder, onOpen, autoFocus, draftOnly: reconnecting, keys, onSending, onSent, onFailed, onAnswered, advance, holdApprovalAdvance, onAsked, sayKeys, moves, onMove, onFollowMove, above, docked }: ReplyProps) {
  const draftOnly = reconnecting || !!awayOf(device);
  const waiting = !draftOnly && !takesReply(session);
  // What the box's ⌘⏎ and ⌘⌫ do, once there's a call to answer here.
  const [call, setCall] = useState<CallKeys | null>(null);
  const takeKeys = useCallback((keys: CallKeys | null) => setCall(keys), []);
  const callKeys = waiting ? call : null;
  useSideAnswer(session.key, session.sideAnswer);
  return (
    <>
      {waiting && <Approval key={`wait:${session.key}`} session={session} terminal={terminal} deviceName={device?.name} onOpen={onOpen} onAnswered={onAnswered} keys={keys} onKeys={takeKeys} advance={holdApprovalAdvance ? undefined : advance} onFollowMove={onFollowMove} />}
      {docked}
      <SideStrip key={`side:${session.key}`} sideKey={session.key} words={SESSION_SIDES} />
      {session.hostApp ? (
        <HostAppFoot app={session.hostApp} remote={!!device} waiting={waiting} onOpen={onOpen} above={above} />
      ) : (
        <Composer key={`box:${session.key}`} project={project} session={session} terminal={terminal} autoFocus={autoFocus} draftOnly={draftOnly} waiting={boxAnswers(session)} onSending={onSending} onSent={onSent} onFailed={onFailed} advance={advance} onAsked={onAsked} keyed={keys} onAllow={callKeys?.allow} onDeny={callKeys?.deny} onDenySaying={callKeys?.denySaying} asked={callKeys?.asked} runIn={runIn} runsUnder={runsUnder} sayKeys={sayKeys} moves={moves} onMove={onMove} above={above} machine={device} />
      )}
    </>
  );
}
