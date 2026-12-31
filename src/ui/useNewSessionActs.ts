// What New session's box and the rows over it do (NewSession.tsx): start what's written in it, send
// that to a bot or a session instead, show one of those, and get it ready for a todo. What's sent
// goes at once and the window goes to who it was sent to, whose conversation shows it on its way; one
// that fails says so and puts the words back in New session's box, for the next open of it.

import { sendBotAhead, sendTargetAhead } from '../ahead';
import type { Reveal } from '../api';
import { readDraft, writeDraft } from '../drafts';
import { sessionHomes } from '../lanes';
import type { NewSession, SentStart } from '../newSession';
import type { TodoRow } from '../quick';
import type { BotRow } from '../quickBots';
import type { Row } from '../quickRows';
import { errorText, type Report } from '../report';
import { toSessionSuggestion, type Suggestion } from '../route';
import { writtenFor } from '../skills';
import { startsOnFirstSend } from '../start';
import { primaryHolds, todoAgent, todoPrompt } from '../todos';
import type { Board, BotItem, Lane, Session, StartSpec } from '../types';
import type { StartBox } from '../useStartBox';
import { cantBeIncognito } from './IncognitoBits';
import { activateBotRow } from './useQuickMentions';

export interface NewSessionActsArgs {
  box: StartBox;
  picks: Parameters<typeof cantBeIncognito>[0];
  board: Board | null;
  text: string;
  /** What's written with what's attached (todos.ts `withAttachments`), and the same with a skill's
   *  name as the account's agent takes it (`attach`). */
  written: string;
  attach: (words: string) => string;
  todos: readonly string[];
  /** Where its words are kept (newSession.ts `newSessionDraft`). */
  kept: string;
  clear: () => void;
  /** What the box is set to, for New session on something else (a todo). */
  asked: { readonly current: NewSession };
  /** Finishes the name of the bot an `@` starts, and has the box find who the prompt goes to. */
  pickMention: (row: BotRow) => void;
  openSendTo: () => void;
  setError: (error: string | null) => void;
  onStart: (start: SentStart) => void;
  onShow: (reveal: Reveal) => void;
  report: Report;
}

export function useNewSessionActs(args: NewSessionActsArgs) {
  const { box, picks, board, text, written, attach, todos, kept, clear, asked, pickMention, openSendTo, setError, onStart, onShow, report } = args;
  const { startLane, account, placeNow, modelNow, effortNow, harness, skillNow, deviceInfo, addingNow, inNewWorktree } = box;
  const prompted = !!written.trim();

  /** Whether ⏎ starts anything: with nothing written, only where the place opens something to write
   *  the prompt in. */
  const ready = !!startLane && !!account && !!placeNow && !startsOnFirstSend(placeNow, prompted);

  const start = () => {
    const cant = cantBeIncognito(picks, deviceInfo);
    if (cant) return setError(cant);
    if (!ready || !startLane || !account || !placeNow) return;
    if (addingNow) return setError(`Still adding ${addingNow.name}; start again in a moment.`);
    const prompt = skillNow && harness ? attach(writtenFor(text, [skillNow.skill], harness)) : written;
    const spec: StartSpec = { laneId: startLane.id, account, place: placeNow, prompt, model: modelNow, effort: effortNow, worktree: inNewWorktree, todos: [...todos], incognito: picks.incognito || undefined };
    onStart({ spec, written });
  };

  /** Sends what's written with `run`, and shows who it goes to. */
  const deliver = (name: string, run: () => Promise<unknown>, to: Reveal) => {
    clear();
    onShow(to);
    run().catch((e: unknown) => {
      if (!readDraft(kept)) writeDraft(kept, written);
      report.error(`${name} didn’t get it: ${errorText(e)} What you wrote is in New session.`);
    });
  };
  const showSession = (lane: Lane, session: Session) => onShow({ kind: 'session', laneId: lane.id, key: session.key });
  const showBot = (bot: BotItem) => onShow({ kind: 'bot', id: bot.id });
  const send = (lane: Lane, session: Session) => deliver(session.title, () => sendTargetAhead(session, written, { toDraft: false }), { kind: 'session', laneId: lane.id, key: session.key });
  /** `words`: what's sent, where that isn't all that's written (an `@` mention's, without the name). */
  const sendBot = (bot: BotItem, session: Session | null, words?: string) => deliver(bot.name, () => sendBotAhead(bot.id, session, words === undefined ? written : attach(words), { toDraft: false }), { kind: 'bot', id: bot.id });

  /** A todo's own session, shown, or New session on it: its prompt, in its worktree. */
  const openTodo = (r: TodoRow) => {
    const at = todoAgent(r.item);
    if (at) showSession(at.lane, at.session);
    else onShow({ kind: 'new', ask: { ...asked.current, laneId: r.item.lane?.id ?? asked.current.laneId, todos: [r.item.todo.id], prompt: todoPrompt(r.item.todo, board ? primaryHolds(r.item.todo, sessionHomes(board.lanes), Date.now()) : undefined) } });
  };

  /** Sends to who a suggestion names, or shows it (`alt`, or one that waits on your answer). */
  const suggest = (sg: Suggestion, alt: boolean) => {
    if (sg.kind === 'bot') (alt ? showBot(sg.bot) : sendBot(sg.bot, sg.session?.session ?? null));
    else if (sg.kind === 'send' && !alt) send(sg.lane, sg.session);
    else if (sg.kind === 'send' || sg.kind === 'open') showSession(sg.lane, sg.session);
  };

  /** Does a row: with nothing typed it shows a bot or gets ready for a todo, and with a prompt it
   *  sends it, ⌥ (`alt`) only showing who to. */
  const doRow = (row: Row, alt: boolean) => {
    if (row.kind === 'bot' && row.group === 'write') showBot(row.bot);
    else if (row.kind === 'bot') activateBotRow(row, alt, { pickMention, showBot, revealBot: showBot, sendBot });
    else if (row.kind === 'suggest') suggest(row.s, alt);
    else if (row.kind === 'session') suggest(toSessionSuggestion(row.lane, row.session, row.p ?? 0), alt);
    else if (row.kind === 'sendto') openSendTo();
    else if (row.kind === 'skill') box.pickSkill(row);
    else if (row.kind === 'todo') openTodo(row);
  };

  return { ready, start, showSession, doRow };
}
