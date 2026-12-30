// Action handlers for the quick panel: opening/showing/answering sessions, PRs, and todos,
// starting a new session, sending a prompt to a running session, saving a todo, and keeping
// default start places.

import type { Dispatch, RefObject, SetStateAction } from 'react';
import { flushSync } from 'react-dom';
import type { PrTab } from '../agentReview';
import { sendBotAhead, sendTargetAhead, startedAhead } from '../ahead';
import { hideQuick, keepStartPlace, openUrl, showMain, showQuick, showWaiting, startFromQuick, tellOpener, todoOp } from '../api';
import { floatingLanes } from '../devices';
import { sessionHomes } from '../lanes';
import { showsStart } from '../newSession';
import { openWhere, where } from '../open';
import type { TodoRow } from '../quick';
import { botParentRef } from '../quickBots';
import { errorText } from '../report';
import { todoTitle, type Suggestion } from '../route';
import { writtenFor, type SkillRow } from '../skills';
import { keepPlaceFailed, newSessionPlaces, onModelWords, ownModels, startDoes, startingLabel, startsOnFirstSend, withChosen, worktreeMaker, type ChosenStart, type ModelOption } from '../start';
import { newTodo, primaryHolds, todoPrompt, withAttachments } from '../todos';
import type { Attachment, Board, BotItem, DeviceView, Harness, Lane, PrItem, RouteChoice, RouteNote, Session, StartAccount, StartOptions, StartPlace, StartSpec, TeammatePick, Todo } from '../types';
import { COMPOSE } from '../quickRows';
import type { useStartPicks } from '../useStartChoice';
import { cantBeIncognito } from './IncognitoBits';
import { useAppStart } from './startInApp';
import type { Heard } from './useQuickDictation';

export interface QuickActionsArgs {
  board: Board | null;
  input: RefObject<HTMLTextAreaElement | null>;
  shownNow: RefObject<boolean>;
  text: string;
  textNow: RefObject<string>;
  attached: Attachment[];
  attachedNow: RefObject<Attachment[]>;
  fullPrompt: string;
  fullPromptNow: RefObject<string>;
  loadPrompt: (raw: string) => string;
  clearPrompt: () => void;
  keepPrompt: (prompt: string) => void;
  setText: Dispatch<SetStateAction<string>>;
  setAttached: Dispatch<SetStateAction<Attachment[]>>;
  setTodoIds: Dispatch<SetStateAction<string[]>>;
  setLaneId: Dispatch<SetStateAction<string | null>>;
  setNewWorktree: (v: boolean) => void;
  setImprove: Dispatch<SetStateAction<{ shots: Attachment[] } | null>>;
  setActiveKey: Dispatch<SetStateAction<string | null>>;
  setError: Dispatch<SetStateAction<string | null>>;
  setInfo: Dispatch<SetStateAction<string | null>>;
  setOptions: Dispatch<SetStateAction<StartOptions | null>>;
  cachedOptions: RefObject<{ at: number; options: StartOptions } | null>;
  hearingHere: Heard | null;
  addingNow: { name: string } | null;
  startLane: Lane | null;
  account: string | null;
  accountInfo: StartAccount | undefined;
  harness: Harness | null;
  placeNow: StartPlace | null;
  places: StartAccount['places'];
  modelNow: string | null;
  effortNow: string | null;
  harnessMakesWorktree: boolean;
  newWorktree: boolean;
  models: ModelOption[];
  onModel: string;
  terminalName: string;
  behind: boolean;
  showOn: boolean;
  skillNow: SkillRow | null;
  forTodos: Todo[];
  todoIds: string[];
  startUnder: BotItem | null;
  allowUnderBoundary?: boolean;
  resetUnderBoundary?: () => void;
  improve: { shots: Attachment[] } | null;
  withShots: (words: string) => string;
  deviceInfo: DeviceView | null;
  opener: string | null;
  choiceForAgent: (suggestedAgent: string | undefined, overWorktree: boolean, only?: string[] | null, at?: Lane | null) => ChosenStart | null;
  noteDone: (did: RouteChoice, via: RouteNote['via']) => void;
}

/** What a suggestion's row can do with what's typed. */
interface SuggestionActs {
  revealSession: (lane: Lane, session: Session) => void;
  revealBot: (bot: BotItem) => void;
  openSession: (lane: Lane, session: Session) => void;
  showSession: (lane: Lane, session: Session) => void;
  lookAt: (t: TeammatePick) => void;
  send: (session: Session) => void;
  sendBot: (bot: BotItem, session?: Session | null) => void;
  start: (over: { lane: Lane; newWorktree: boolean; agent?: string; only?: string[] }) => void;
  saveTodo: (lane: Lane) => void;
}

/** Does a suggestion: ⌥ on a send shows the session or bot rather than sending to it, and on an
 *  open opens it where it lives. */
function doSuggestion(sg: Suggestion, alt: boolean, acts: SuggestionActs) {
  if (sg.kind === 'send') alt ? acts.revealSession(sg.lane, sg.session) : acts.send(sg.session);
  else if (sg.kind === 'bot') alt ? acts.revealBot(sg.bot) : acts.sendBot(sg.bot, sg.session?.session ?? null);
  else if (sg.kind === 'open') (alt ? acts.openSession : acts.showSession)(sg.lane, sg.session);
  else if (sg.kind === 'look') acts.lookAt(sg.teammate);
  else if (sg.kind === 'start') acts.start({ lane: sg.lane, newWorktree: sg.newWorktree, agent: sg.agent, only: sg.needs?.accounts });
  else acts.saveTodo(sg.lane);
}

/** Helper fields added to `StartSpec` when the bottom start row starts under a coordinator bot. */
function startUnderFields(over: unknown, startUnder: BotItem | null): Partial<StartSpec> {
  return !over && startUnder ? { from: botParentRef(startUnder), helper: true, report: true } : {};
}

/** Whether the bottom start row opted into a user-confirmed bot boundary override. */
function underBoundaryAllowed(over: unknown, startUnder: BotItem | null, allowUnderBoundary: boolean | undefined): boolean {
  return !over && !!startUnder && !!allowUnderBoundary;
}

/** Composes the prompt to deliver for a session or bot, stripping the `@slug` prefix when present. */
function deliveryPrompt(words: string, overrideText: string | undefined, attached: Attachment[], withShots: (s: string) => string): string {
  return withShots(withAttachments(overrideText ?? words, attached));
}

export function useQuickActions(args: QuickActionsArgs, opensNow: RefObject<number>, picks: ReturnType<typeof useStartPicks>) {
  const {
    board,
    input,
    shownNow,
    text,
    textNow,
    attached,
    attachedNow,
    fullPrompt,
    fullPromptNow,
    loadPrompt,
    clearPrompt,
    keepPrompt,
    setText,
    setAttached,
    setTodoIds,
    setLaneId,
    setNewWorktree,
    setImprove,
    setActiveKey,
    setError,
    setInfo,
    setOptions,
    cachedOptions,
    hearingHere,
    addingNow,
    startLane,
    account,
    accountInfo,
    harness,
    placeNow,
    places,
    modelNow,
    effortNow,
    harnessMakesWorktree,
    newWorktree,
    models,
    onModel,
    terminalName,
    behind,
    showOn,
    skillNow,
    forTodos,
    todoIds,
    startUnder,
    allowUnderBoundary,
    resetUnderBoundary,
    improve,
    withShots,
    deviceInfo,
    opener,
    choiceForAgent,
    noteDone,
  } = args;

  /** Brings the panel back as you left it, with why what you asked failed. What's put back is
   *  drawn first: the script that reopens the panel lays out the open's own changes at once, and
   *  changes made outside the page's events would come a moment after (`opening`). */
  const reopen = (restore: () => void) => {
    flushSync(restore);
    void showQuick({ keep: true });
  };

  /** Opens a session where it lives. The search that found it is done with. One on another
   *  machine opens there, not from here, so Codealong shows it, as its header has no open
   *  (SessionHeader.tsx). */
  const openSession = (l: Lane, session: Session) => (l.device ? showSession(l, session) : openHere(l, session.openTarget));

  /** Opens one of a worktree's targets where it lives (open.ts): the panel puts itself away,
   *  and comes back as it was if the open fails. */
  const openHere = (l: Lane, target: string) => {
    const kept = fullPromptNow.current;
    openWhere(where(l, target), {
      from: 'panel',
      report: {
        error: (message) =>
          shownNow.current
            ? setError(message)
            : reopen(() => {
                loadPrompt(kept);
                setError(message);
              }),
        info: setInfo,
      },
      before: () => {
        clearPrompt();
        setActiveKey(null);
        setError(null);
        void hideQuick();
      },
    });
  };

  const revealSession = (l: Lane, session: Session, find?: string) => {
    void hideQuick();
    void showMain({ kind: 'session', laneId: l.id, key: session.key, find });
  };

  const revealBot = (bot: BotItem) => {
    void hideQuick();
    void showMain({ kind: 'bot', id: bot.id });
  };

  const showBot = (bot: BotItem) => {
    clearPrompt();
    setActiveKey(null);
    setError(null);
    revealBot(bot);
  };

  /** A teammate's session that may already be what's typed, shown in the main window. What's typed
   *  stays, to start once you've looked. */
  const lookAt = (t: TeammatePick) => {
    void hideQuick();
    void showMain({ kind: 'teammate', key: t.key, project: t.project });
  };

  /** What picking a session does: Codealong shows it, with its conversation, rather than the
   *  terminal or app it runs in. */
  const showSession = (l: Lane, session: Session, find?: string) => {
    clearPrompt();
    setActiveKey(null);
    setError(null);
    revealSession(l, session, find);
  };

  /** Answers a session, or reviews a PR waiting on your review, in the waiting window
   *  (Waiting.tsx). */
  const answerIn = (key: string, rename = false) => {
    clearPrompt();
    setActiveKey(null);
    setError(null);
    void hideQuick();
    void showWaiting({ key, rename });
  };

  /** Answers a session in the waiting window, which lists another machine's only while it's
   *  connected and `[devices] in_bar` is on (devices.ts `floatingLanes`). */
  const inWaiting = (l: Lane) => !l.device || floatingLanes(board?.devices, [l]).length > 0;
  const answerSession = (l: Lane, session: Session) => (inWaiting(l) ? answerIn(session.key) : showSession(l, session));

  /** Makes the new session the todo's: its prompt, its worktree, and linked to it. */
  const prepareTodo = (r: TodoRow) => {
    setTodoIds([r.item.todo.id]);
    loadPrompt(todoPrompt(r.item.todo, board ? primaryHolds(r.item.todo, sessionHomes(board.lanes), Date.now()) : undefined));
    if (r.item.lane) setLaneId(r.item.lane.id);
    setActiveKey(COMPOSE);
    setError(null);
    window.requestAnimationFrame(() => {
      const el = input.current;
      if (!el) return;
      el.focus();
      el.setSelectionRange(el.value.length, el.value.length);
      el.scrollTop = 0;
    });
  };

  const revealTodo = (r: TodoRow) => {
    void hideQuick();
    void showMain({ kind: 'todo', id: r.item.todo.id });
  };

  /** A web link opens in the browser, with the panel out of the way. */
  const openLink = (url: string) => {
    void hideQuick();
    openUrl(url).catch((e: unknown) => reopen(() => setError(errorText(e))));
  };

  /** A PR opens where it lives: on GitHub. */
  const openPr = (pr: PrItem) => openLink(pr.url);

  const revealPr = (pr: PrItem, tab?: PrTab | null) => {
    void hideQuick();
    void showMain({ kind: 'pr', key: pr.key, tab: tab ?? undefined });
  };

  /** What picking a PR does: Codealong shows it, as a session is shown, rather than GitHub. */
  const showPr = (pr: PrItem) => {
    clearPrompt();
    setActiveKey(null);
    setError(null);
    revealPr(pr);
  };

  /** Keeps a place as its accounts' `start` in config.toml (`keepPlaceFor`). */
  const keepPlace = (names: string[], p: StartPlace) => {
    if (names.length === 0) return;
    keepStartPlace(names, p)
      .then(() => {
        const cached = cachedOptions.current;
        if (cached) cachedOptions.current = { ...cached, options: withChosen(cached.options, names, p) };
        setOptions((o) => o && withChosen(o, names, p));
      })
      .catch((e: unknown) => setError(keepPlaceFailed(e)));
  };

  const appStart = useAppStart(args, picks, reopen, opensNow);
  const destinations = appStart ? [...places, { place: 'app' as const, label: appStart.name }] : places;

  /** Starts a session: in the worktree chosen below, or where a suggestion says; on what's typed,
   *  or on a `prompt` of the panel's own (Switch to Codealong Dev?'s). */
  const start = (over?: { lane: Lane; newWorktree: boolean; agent?: string; only?: string[]; prompt?: string }, flip = false) => {
    if (hearingHere) return;
    const { incognito } = picks;
    const cant = cantBeIncognito(picks, deviceInfo, over?.lane);
    if (cant) return setError(cant);
    if (appStart?.selected) {
      if (!over) void appStart.launch();
      return;
    }
    const whereLane = over?.lane ?? startLane;
    const sgChoice = over ? choiceForAgent(over.agent, over.newWorktree, over.only, over.lane) : null;
    const target = sgChoice ?? { account, placeNow, modelNow, effortNow, makesWorktree: harnessMakesWorktree };
    const { account: targetAccount, placeNow: targetPlace, modelNow: targetModel, effortNow: targetEffort, makesWorktree: targetMakesWorktree } = target;
    if (!whereLane || !targetAccount || !targetPlace) return;
    if (!over && addingNow) {
      setInfo(`Still adding ${addingNow.name}; start again in a moment.`);
      return;
    }
    const newTree = targetMakesWorktree && !whereLane.startsChats && (over ? over.newWorktree : newWorktree);
    const base = skillNow && harness && !over ? writtenFor(text, [skillNow.skill], harness) : text;
    const written = withAttachments(base, attached);
    const prompt = over?.prompt ?? withShots(written);
    const spec: StartSpec = { laneId: whereLane.id, account: targetAccount, place: targetPlace, prompt, model: targetModel, effort: targetEffort, worktree: newTree, todos: forTodos.map((t) => t.id), ...startUnderFields(over, startUnder), incognito: incognito || undefined };
    const allowBoundary = underBoundaryAllowed(over, startUnder, allowUnderBoundary);
    if (!over) noteDone({ kind: 'start', target: whereLane.id, newWorktree: newTree }, 'start-row');
    const targetOnModel = sgChoice ? onModelWords(sgChoice.startsOn, sgChoice.effortWord, ownModels(sgChoice.accountInfo, models)) : onModel;
    const shows = !!prompt.trim() && showsStart(targetPlace, showOn, flip);
    if (startsOnFirstSend(targetPlace, !!prompt.trim()) || shows) {
      const doesIn = (place: StartPlace) => startDoes({ lane: whereLane, who: `${targetAccount}${targetOnModel}`, onModel: targetOnModel, place, newWorktree: newTree, prompted: true, terminal: terminalName, behind });
      const does = doesIn(targetPlace);
      const targetInfo = sgChoice ? sgChoice.accountInfo : accountInfo;
      const switchable = shows ? undefined : newSessionPlaces(spec, sgChoice ? sgChoice.places : places, whereLane.path, (p) => worktreeMaker(targetInfo, p), doesIn);
      if (shows) keepPrompt(fullPrompt);
      clearPrompt();
      setTodoIds([]);
      setNewWorktree(false);
      picks.setIncognito(false);
      setImprove(null);
      setError(null);
      setActiveKey(null);
      resetUnderBoundary?.();
      void hideQuick();
      void showMain({ kind: 'new', draft: { spec, does, placeLabel: places.find((p) => p.place === targetPlace)?.label ?? targetPlace, harness: harness ?? null, places: switchable, ...(shows && { sent: over?.prompt ?? fullPrompt }), allowBoundary } });
      return;
    }
    const label = startingLabel(targetPlace, targetAccount, targetOnModel, whereLane, newTree, deviceInfo?.name ?? null);
    const id = Date.now();
    const to = opener ?? 'main';
    const kept = { text, attached, todoIds, newWorktree, incognito, improve };
    keepPrompt(fullPrompt);
    clearPrompt();
    setTodoIds([]);
    setNewWorktree(false);
    picks.setIncognito(false);
    setImprove(null);
    setError(null);
    setActiveKey(null);
    resetUnderBoundary?.();
    void tellOpener(to, { phase: 'begin', id, label });
    void hideQuick();
    startFromQuick(spec, allowBoundary)
      .then((started) => {
        startedAhead(started?.key, prompt, id);
        return tellOpener(to, { phase: 'end', id, key: started?.key ?? null, message: started?.message ?? null });
      })
      .catch((e: unknown) => {
        void tellOpener(to, { phase: 'end', id, key: null, message: null });
        reopen(() => {
          setText(kept.text);
          setAttached(kept.attached);
          setTodoIds(kept.todoIds);
          setNewWorktree(kept.newWorktree);
          picks.setIncognito(kept.incognito);
          setImprove(kept.improve);
          setError(errorText(e));
        });
      });
  };

  /** Delivers what's typed (plus attachments and Improve screenshots) to a session or bot.
   *  `overrideText` lets `@<slug> <prompt>` mentions strip the leading handle before delivery
   *  while preserving the original box text for history and error restoration. */
  const deliver = (label: string, run: (prompt: string) => Promise<{ message: string }>, overrideText?: string) => {
    const words = textNow.current;
    const keptAttached = attachedNow.current;
    const prompt = deliveryPrompt(words, overrideText, keptAttached, withShots);
    const kept = improve;
    const id = Date.now();
    const to = opener ?? 'main';
    keepPrompt(withAttachments(words, keptAttached));
    clearPrompt();
    setImprove(null);
    setActiveKey(null);
    setError(null);
    void tellOpener(to, { phase: 'begin', id, label });
    void hideQuick();
    run(prompt)
      .then((sent) => tellOpener(to, { phase: 'end', id, key: null, message: sent.message }))
      .catch((e: unknown) => {
        void tellOpener(to, { phase: 'end', id, key: null, message: null });
        reopen(() => {
          setText(words);
          setAttached(keptAttached);
          setImprove(kept);
          setError(errorText(e));
        });
      });
  };

  /** Sends what's typed to a session that's already going. */
  const send = (session: Session) => deliver(`Sending to ${session.title}…`, (prompt) => sendTargetAhead(session, prompt, { toDraft: false }));

  /** Sends what's typed (including Improve Codealong screenshots) to a bot, local or linked. */
  const sendBot = (bot: BotItem, session: Session | null = null, overrideText?: string) =>
    deliver(`Sending to ${bot.name}…`, (prompt) => sendBotAhead(bot.id, session, prompt, { toDraft: false }), overrideText);

  /** Keeps what's typed as a todo, linked to the worktree. */
  const saveTodo = (whereLane: Lane) => {
    const words = textNow.current.trim();
    const keptAttached = attachedNow.current;
    const full = withAttachments(words, keptAttached);
    const prompt = withShots(full);
    const title = todoTitle(words || full);
    const t = newTodo({ title, description: prompt === title ? '' : prompt, project: whereLane.project, worktrees: [whereLane.id] }, Date.now());
    const to = opener ?? 'main';
    const kept = improve;
    keepPrompt(full);
    clearPrompt();
    setImprove(null);
    setActiveKey(null);
    setError(null);
    void hideQuick();
    todoOp({ op: 'create', todo: t })
      .then(() => tellOpener(to, { phase: 'end', id: Date.now(), key: null, message: `Saved “${title}” as a todo in ${whereLane.project}.` }))
      .catch((e: unknown) =>
        reopen(() => {
          setText(words);
          setAttached(keptAttached);
          setImprove(kept);
          setError(errorText(e));
        }),
      );
  };

  const suggest = (sg: Suggestion, alt: boolean) => doSuggestion(sg, alt, { revealSession, revealBot, openSession, showSession, lookAt, send, sendBot, start, saveTodo });

  return {
    barActions: { keepPlace, appStart, destinations },
    reopen,
    openSession,
    openHere,
    revealSession,
    revealBot,
    showBot,
    suggest,
    showSession,
    answerIn,
    inWaiting,
    answerSession,
    prepareTodo,
    revealTodo,
    openLink,
    openPr,
    revealPr,
    showPr,
    start,
    send,
    sendBot,
    saveTodo,
  };
}
