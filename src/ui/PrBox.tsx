// A PR's box, at the foot of its card (PrCard.tsx) and of its panel (PrInspector.tsx), fixed there
// while its details scroll: the one component both draw, with what it holds kept by `usePrBox` so
// a window's own keys can give its verdicts. Over it, always, a line saying where the PR's review
// stands (an agent's round, what the agent suggests, your draft review on GitHub), which a click
// takes to the PR's Reviews tab. When GitHub didn't answer the PR's reads (its details, merge box
// and your review, PrInspector.tsx), a card over the box says so once, with Try again
// (`Unanswered`), as a session's reply box has its failures over it (SessionBlocker.tsx).
//
// The box has two sides, Review and Ask, a switch at its foot, each with a draft of its own kept
// per PR while the window goes from one PR to the next. Once you've reviewed the PR, the line
// leads with your last review (`PrItem.lastReview`, shown as you give it): of the commit it's at,
// it says so, Approve reads Approved (another press is another approval) and the agent's
// suggestion goes — unless your review was asked for again on that commit, when a tag on the line
// says who asked and when and Approve stays filled as Approve again; of an earlier one, a pill
// beside the line says how many commits came since and shows what they changed under Changes
// (since.ts).
// Review's verdicts are Request changes,
// Comment and Approve, the one the agent suggests (`AutoReview.suggests`) marked so; a comment or
// a request for changes needs something to say, which your draft review on GitHub can hold, and a
// verdict on a PR you have a draft of submits it, comments and all, what's written going before
// its text (prDraft.ts). When the agent suggests asking for changes or commenting, and its review
// of the commit the PR's at waits to be submitted, that verdict is the filled button and submits
// the agent's review in one press, with nothing written needed (agentReview.ts `agentsVerdict`,
// autoreview.rs `submit_now`): your draft review, else the review itself or a link to it as
// posted, what you wrote going first. Approve steps back beside it, and ⌘⏎ still approves. Ask puts questions about the PR to an agent (side.rs `ask_pr`), which
// reads its description, discussion and whole diff, and the code around them in a checkout of the
// repo here, and changes nothing: ⏎ asks, and the answers show above the box, in the strip a
// session's side conversations show in (SideStrip.tsx), kept to read again after it's closed.
// Neither GitHub nor the PR hears of it. `/side` and a question (or `/btw`) asks from Review too,
// as in a session's box. Who answers is the agent menu beside Ask (AgentMenu.tsx): Auto's account,
// or one picked there with its model and effort (review.ts `askOn`). A verdict goes with Review's
// text from either side, so asking never loses a review half written.
//
// What the PR asks you itself shows over the box too, with answers suggested (PrAsked.tsx): while a
// card of it waits, its button is the filled one and ⌘⏎ is its key, and Approve steps back to a
// click. Once you've picked an answer to each, a verdict here takes them with it, ahead of what's
// written: Approve reads Approve with reply.
//
// A window says what a verdict does to it (`PrBoxHost`): a card goes on to what waits next at
// once and brings the PR back with what was written if GitHub refuses it; the panel stays, the
// box empty and sending, what was written back in it with why if GitHub refuses it. A verdict on
// its way is the PR's, not the box's (ahead.ts `reviewOnItsWay`): a box shown for the PR again
// before GitHub answers is still sending and takes no second one, and what was written, kept by
// PR, comes back to whichever box shows the PR then; with none, the window says why.

import { useEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent, type RefObject } from 'react';
import { reviewAhead, reviewOnItsWay, useReviewOnItsWay } from '../ahead';
import { agentsVerdict, agentsWords, type PrTab } from '../agentReview';
import { prSideAsk } from '../api';
import { agoPhrase } from '../format';
import { commentsWord, notReviewedWords, readAgain, reviewedWords, saysSomething, useYourReview, verdictWords } from '../prDraft';
import { mayApprove, wordedAsks, yourApproval, yourReview, yourVerdictStands } from '../prStatus';
import { reloadWindow } from '../reload';
import { errorText, type Report } from '../report';
import { againFor, againTitle, approvedWords, askAccounts, askOn, reAskedWords, reviewLineWords, sinceWords, suggestWords, tryAgain, type ReviewLineWords } from '../review';
import { showSince, useSince } from '../since';
import { askedSide, beingRead, notAsked, showSides, startingSide, useClosing, useKept, useSide, useSideView, type SideView } from '../side';
import { useStartAccounts, useStartOptions } from '../startAccounts';
import { AUTO, effortPhrase, isAuto, modelName, ownModels } from '../start';
import { asText, readStored, writeStored } from '../stored';
import type { Draft, PrItem, Side, SideKept, StartAccount, StartOptions, TeamAsk, Usage, Verdict } from '../types';
import { AgentMenu, type AgentPick } from './AgentMenu';
import { prIsOpen } from './PrsView';
import { BoxText, Button, cx, Icon, Seg } from './primitives';
import { BlockerCard } from './SessionBlocker';
import { prSides, SideStrip } from './SideStrip';
import { answeredBy, PrAsked, usePrAsked, type Asked } from './PrAsked';
import { TeamAsks, usePrAsks, type AsksLeft, type PrAsks } from './TeamAsks';
import { PR_CHORDS } from '../menus';
import { bare, chordPressed, keysIn } from '../platform';

/** What's written for each PR, kept while the window goes from one to the next and back: the
 *  review, and the question being written on Ask. The review's is every box's for the PR, so one
 *  that comes back after GitHub refused it shows in whichever box shows the PR. */
const drafts = new Map<string, string>();
const draftWatchers = new Set<() => void>();
const askDrafts = new Map<string, string>();

function watchDrafts(cb: () => void): () => void {
  draftWatchers.add(cb);
  return () => void draftWatchers.delete(cb);
}

function setDraft(key: string, text: string) {
  if (text) drafts.set(key, text);
  else drafts.delete(key);
  for (const cb of draftWatchers) cb();
}

/** Which side each PR's box is on, kept the same way. */
type BoxSide = 'review' | 'ask';
const boxSides = new Map<string, BoxSide>();

/** The account picked to answer questions about PRs, in every window, none for Auto's; and the
 *  model and effort picked with it, none for the account's own. */
const ASK_ACCOUNT = 'codealong.prask.account';
const ASK_MODEL = 'codealong.prask.model';
const ASK_EFFORT = 'codealong.prask.effort';

/** Who was picked to answer, as kept; Auto's for none. */
function readAsker(): AgentPick {
  const account = readStored(ASK_ACCOUNT, asText, '');
  return account ? { account, model: readStored(ASK_MODEL, asText, '') || null, effort: readStored(ASK_EFFORT, asText, '') || null } : { account: AUTO, model: null, effort: null };
}

/** `/side` or `/btw` at the start of what's written, and the question after it. */
const SIDE_COMMAND = /^\/(?:side|btw)(?:\s+([\s\S]*))?$/;

/** What a window does as a verdict goes. */
export interface PrBoxHost {
  report: Report;
  usage: Usage[];
  now: number;
  /** The verdict is on its way: a card's window goes on at once, and the box sends nothing more. */
  onSent?: (verdict: Verdict) => void;
  /** GitHub refused a verdict a card went on from: the window says why, with the PR back. */
  onFailed?: (why: string) => void;
  /** The last of what teammates' agents asked about it was put away or answered. */
  onAsksLeft?: AsksLeft;
  /** Puts the cursor in the box. */
  autoFocus?: boolean;
  /** The board doesn't list the PR: there's no Ask, which reads it by the board's record. */
  unlisted?: boolean;
}

/** What a box holds, and what it does, for the box and a window's keys. */
export interface PrBox {
  unlisted: boolean;
  side: BoxSide;
  asking: boolean;
  reviewText: string;
  setReviewText: (text: string) => void;
  askText: string;
  setAskText: (text: string | ((was: string) => string)) => void;
  note: { text: string; error?: boolean } | null;
  setNote: (note: { text: string; error?: boolean } | null) => void;
  box: RefObject<HTMLTextAreaElement | null>;
  /** Your draft review on GitHub, which a verdict submits. */
  draft: Draft | null;
  /** Any open PR but your own takes a review; anything open takes a comment. */
  reviewable: boolean;
  stillOpen: boolean;
  conversation: Side | null;
  shown: SideView;
  kept: SideKept[];
  /** The account that answers: the agent's of the conversation a question goes on in, where it
   *  has one, else the one picked or Auto's. */
  answerer: string | null;
  /** The conversation a question goes on in on the agent it has: the open one, or one read
   *  that's closed and still answering. None when a question starts a new copy, on what's
   *  picked. */
  bound: Side | null;
  /** Who was picked beside Ask, Auto's or an account's. */
  asker: AgentPick;
  starting: boolean;
  /** The verdict being sent from a box that stays (the panel's). */
  sending: Verdict | null;
  /** The verdict that submits the agent's review in one press (`agentsVerdict`). */
  agents: Verdict | null;
  /** What teammates' agents asked you about it. */
  teamAsks: PrAsks;
  /** What it asks you itself. */
  asked: Asked;
  /** What a verdict says of yours: your answers to what the PR asks, then what's written. */
  saying: string;
  report: Report;
  /** The bot's draft of a reply Comment posts, with nothing of yours to say. */
  reply: TeamAsk | null;
  accounts: StartAccount[];
  /** Where each account starts sessions, with whom Auto and a review go to now; null until read. */
  options: StartOptions | null;
  /** The accounts' usage, for the agent menu beside Ask. */
  usage: Usage[];
  now: number;
  switchTo: (to: BoxSide) => void;
  /** Gives a verdict with what's written on Review. */
  review: (verdict: Verdict) => void;
  ask: (question: string) => void;
  pickAnswerer: (pick: AgentPick) => void;
  /** Tries the agent's review that didn't get done again (review.ts `tryAgain`). */
  tryAgain: () => void;
}

export function usePrBox(pr: PrItem, { report, usage, now, onSent, onFailed, onAsksLeft, autoFocus, unlisted = false }: PrBoxHost): PrBox {
  const [picked, setSide] = useState<BoxSide>(() => boxSides.get(pr.key) ?? 'review');
  const side = unlisted ? 'review' : picked;
  const asking = side === 'ask';
  const reviewText = useSyncExternalStore(watchDrafts, () => drafts.get(pr.key) ?? '');
  const setReviewText = (text: string) => setDraft(pr.key, text);
  const [askText, setAskText] = useState(() => askDrafts.get(pr.key) ?? '');
  // A verdict went from a card: it's on its way out, and a second ⌘⏎ sends nothing.
  const sent = useRef(false);
  const sending = useReviewOnItsWay(pr.key);
  // Whether this box is still up as GitHub answers: one that isn't can't say why it refused.
  const up = useRef(true);
  useEffect(() => {
    up.current = true;
    return () => void (up.current = false);
  }, []);
  const [note, setNote] = useState<{ text: string; error?: boolean } | null>(null);
  const box = useRef<HTMLTextAreaElement>(null);
  const accounts = useStartAccounts();
  // Whom Auto and the reviewer Settings names come to now.
  const options = useStartOptions();
  const reviewable = mayApprove(pr);
  const stillOpen = prIsOpen(pr);
  const draft = useYourReview(pr, stillOpen)?.review?.draft ?? null;

  useEffect(() => {
    askDrafts.set(pr.key, askText);
  }, [pr.key, askText]);
  useEffect(() => {
    boxSides.set(pr.key, picked);
  }, [pr.key, picked]);
  useEffect(() => {
    if (autoFocus) box.current?.focus();
  }, [autoFocus, pr.key]);

  // Ask's conversation, and the account that answers: the open conversation's, else the one
  // picked, else Auto's. A question asked while one from before is read goes on in that one
  // (side.ts `beingRead`): on its own agent while it's still answering, else in a new copy on
  // the one picked.
  const conversation = useSide(pr.key);
  const shown = useSideView(pr.key);
  const kept = useKept(pr.key);
  const closing = useClosing();
  const [asker, setAsker] = useState<AgentPick>(readAsker);
  const asks = askOn(accounts, options?.autoPicks ?? [], isAuto(asker.account) ? null : asker);
  const read = shown?.kind === 'past' ? shown.id : null;
  // One answering that this window hasn't heard from yet is answering by what's kept, which
  // doesn't say on what.
  const bound = read ? (closing.get(read) ?? (kept.some((k) => k.id === read && k.answering) ? { id: read, key: pr.key, turns: [], running: true, ended: false } : null)) : conversation && !conversation.ended ? conversation : null;
  const answerer = bound ? (bound.account ?? null) : (asks?.account ?? null);
  const [starting, setStarting] = useState(false);

  const switchTo = (to: BoxSide) => {
    setSide(to);
    setNote(null);
    box.current?.focus();
  };

  // The verdict that submits the agent's review in one press, what it suggests asking or saying:
  // it needs nothing written, the review saying it (agentReview.ts `agentsVerdict`).
  const agents = agentsVerdict(pr, !!draft);
  const teamAsks = usePrAsks(pr, report, onAsksLeft);
  const asked = usePrAsked(pr, onAsksLeft);
  const saying = [asked.reply, reviewText.trim()].filter(Boolean).join('\n\n');
  const reply = agents === 'comment' || saysSomething('comment', saying, draft) ? null : (teamAsks.asks.find((a) => a.draft?.text) ?? null);
  const review = (verdict: Verdict) => {
    if (sent.current || reviewOnItsWay(pr.key)) return;
    const body = saying;
    const withAgents = verdict === agents;
    if (verdict === 'comment' && reply) {
      teamAsks.post(reply);
      return;
    }
    if (!withAgents && !saysSomething(verdict, body, draft)) {
      setSide('review');
      setNote({ text: verdict === 'comment' ? 'Write the comment first.' : 'Say what to change first.', error: true });
      box.current?.focus();
      return;
    }
    setNote(null);
    // What's written goes with it: out of the box now, and back if GitHub refuses it.
    setDraft(pr.key, '');
    const answers = answeredBy(pr, asked, body);
    if (onSent) {
      sent.current = true;
      onSent(verdict);
    }
    reviewAhead(pr, verdict, body, withAgents, draft?.commit ?? (withAgents ? (pr.autoReview?.head ?? null) : null))
      .then(
        (done) => {
          answers?.went();
          report.info(reviewedWords(verdict, pr.number, done, withAgents));
          if (!onSent) readAgain(pr);
        },
        (e: unknown) => {
          answers?.refused();
          const why = notReviewedWords(verdict, pr.number, errorText(e));
          // Before anything written since.
          setDraft(pr.key, [reviewText, drafts.get(pr.key) ?? ''].filter((t) => t.trim()).join('\n\n'));
          if (!onSent) {
            // The window shows another PR now: it says why, with what was written kept for this one.
            if (up.current) setNote({ text: why, error: true });
            else report.error(why);
            return;
          }
          if (onFailed) onFailed(why);
          else report.error(why);
        },
      );
  };

  /** Asks the PR's conversation `question` (on Ask, or `/side` from Review), making one on the
   *  account that answers when there's none. The box clears at once and the question shows above
   *  it; one that can't be asked is back in Ask's box, with why. No question
   *  shows the ones kept from before. */
  const ask = (question: string) => {
    if (starting) return;
    setSide('ask');
    setNote(null);
    if (!question) {
      showSides(pr.key, { kind: 'list' });
      return;
    }
    if (!answerer && !bound) {
      setAskText(question);
      setNote({ text: 'No account here can answer questions about a PR: a Claude Code or Codex one can.', error: true });
      return;
    }
    setAskText('');
    // Asked while one is read, it goes on in that one.
    const from = beingRead(pr.key);
    startingSide(pr.key, question);
    setStarting(true);
    // One with an agent goes on on what it was made on.
    prSideAsk(pr.key, asks && !bound ? asks : { account: answerer ?? asks?.account ?? '', model: null, effort: null }, question, from)
      .then((side) => askedSide(pr.key, side))
      .catch((e: unknown) => {
        setAskText((now_) => [question, now_].filter((t) => t.trim()).join('\n\n'));
        notAsked(pr.key);
        setNote({ text: errorText(e), error: true });
      })
      .finally(() => setStarting(false));
  };

  /** Picks who answers, from beside Ask: Auto, or one of the accounts that can with its model and
   *  effort, kept for every window. */
  const pickAnswerer = (pick: AgentPick) => {
    setAsker(pick);
    const auto = isAuto(pick.account);
    writeStored(ASK_ACCOUNT, asText, auto ? '' : pick.account);
    writeStored(ASK_MODEL, asText, auto ? '' : (pick.model ?? ''));
    writeStored(ASK_EFFORT, asText, auto ? '' : (pick.effort ?? ''));
  };

  return { unlisted, side, asking, reviewText, setReviewText, askText, setAskText, note, setNote, box, draft, reviewable, stillOpen, conversation, shown, kept, answerer, bound, asker, starting, sending, agents, teamAsks, asked, saying, report, reply, accounts, options, usage, now, switchTo, review, ask, pickAnswerer, tryAgain: () => tryAgain(pr, report) };
}

/** The model and effort an open conversation about a PR answers on, as its chip says them; null
 *  for the account's own. */
function conversationOn(c: Side, accounts: StartAccount[]): string | null {
  const a = accounts.find((x) => x.name === c.account);
  const model = c.model ? modelName(c.model, ownModels(a, accounts.flatMap((x) => x.models ?? []))) : null;
  return [model, c.effort ? effortPhrase(c.effort) : null].filter(Boolean).join(' · ') || null;
}

/** Where the PR's review stands, in a capsule of one line over its box: a click shows its Reviews
 *  tab. Your own last review leads once you've given one, and where commits came after it, a pill
 *  says how many and shows what they changed under Changes (since.ts). An agent review that didn't
 *  get done says why on hover, and has Try again beside it (`againFor`). With no review to speak
 *  of, there's no line (`reviewLineWords`). */
function ReviewLine({ pr, words, now, onShow, onTryAgain, reviewsShown }: { pr: PrItem; words: ReviewLineWords; now: number; onShow: (tab: PrTab) => void; onTryAgain: () => void; reviewsShown: boolean }) {
  const { icon, says, busy, approved, agent, since } = words;
  const changed = useSince(pr.repoSlug, since, since ? (pr.headOid ?? null) : null);
  // The agent's suggestion, unless your own approval or request for changes of the commit the
  // PR's at has said what you'd do.
  const suggests = yourVerdictStands(pr) || pr.autoReview?.submitted ? null : pr.autoReview?.suggests;
  // When yours was given: beside it where it's of the commit the PR's at (it confirms the one you
  // just gave), else on hover, the pill and the agent's suggestion having the room.
  const yours = yourReview(pr);
  const at = yours?.review.at ?? null;
  const when = at != null ? agoPhrase(at, now) : null;
  const again = againFor(pr);
  const why = again ? [pr.autoReview?.note, pr.autoReview?.flagged].filter(Boolean).join(' ') : null;
  const pill = since ? sinceWords(since, changed?.since ?? null) : null;
  const reAsked = reAskedWords(pr, now);
  return (
    <div className="ca-prbox-standing">
      <button type="button" className={cx('ca-prbox-line', busy && 'is-busy', yours?.current && `is-${yours.review.state}`)} title={[when ? `${says}, ${when}` : says, reAsked?.text, agent, suggests && `The agent ${suggestWords(suggests).toLowerCase()}`, why, 'Show its Reviews tab'].filter(Boolean).join('\n\n')} onClick={() => onShow('review')}>
        <Icon name={icon} size={12} />
        <span className="ca-prbox-line-says">{says}</span>
        {when && yours?.current && <span className="ca-prbox-line-when">{when}</span>}
        {reAsked && (
          <span className="ca-prbox-reasked">
            <Icon name={reAsked.icon} size={12} />
            <span>{reAsked.text}</span>
          </span>
        )}
        {agent && busy && <span className="ca-prbox-suggests">Agent reviewing</span>}
        {suggests && <span className={cx('ca-prbox-suggests', `is-${suggests}`)}>{agent ? `Agent ${suggestWords(suggests).toLowerCase()}` : suggestWords(suggests)}</span>}
        {approved && !suggests && (
          <span className="ca-prbox-suggests is-approve" title={`The agent approved ${approved}, a commit before the one this review is of`}>
            {suggestWords('approve')} {approved}
          </span>
        )}
      </button>
      {since && pill && (
        <button
          type="button"
          className="ca-prbox-since"
          title={pill.title}
          onClick={() => {
            showSince(pr.key, true);
            onShow('changes');
          }}
        >
          <Icon name="commit" size={12} />
          {pill.text}
        </button>
      )}
      {again && (
        <button type="button" className="ca-linkbtn ca-prbox-again" title={againTitle(again)} onClick={onTryAgain}>
          Try again
        </button>
      )}
      {/* Not while the Reviews tab is what shows: it would show what's there. */}
      {!reviewsShown && (
        <button type="button" className="ca-prbox-line-go" title="Show its Reviews tab" tabIndex={-1} onClick={() => onShow('review')}>
          <span>Review</span>
          <Icon name="chevron-right" size={11} />
        </button>
      )}
    </div>
  );
}

export interface PrBoxProps {
  pr: PrItem;
  box: PrBox;
  /** The keys a verdict goes by, where they're said: a card's chords, or the box's own. */
  keys: { approve: string; comment: string };
  /** ⌘⏎ approves (else comments) and ⌥⌘⏎ comments from the box itself, where the window has no
   *  chords of its own for them (the panel). */
  ownKeys?: boolean;
  /** Where the window goes after a verdict: on to what waits next, or back to the session the PR
   *  was shown from (a card's window, PrCard.tsx). */
  after?: 'on' | 'back';
  /** Shows one of the PR's tabs: Reviews from the line over the box, Changes from its pill. */
  onShow: (tab: PrTab) => void;
  /** The tab the PR's panel or card shows. */
  tab?: PrTab;
  /** GitHub didn't answer the PR's reads (PrInspector.tsx `PrDetails`). */
  unanswered?: boolean;
  className?: string;
}

/** That GitHub didn't answer the PR's reads, over its box: once for all of them, with Try again,
 *  which reads them again as the window's reload does. */
export function Unanswered() {
  return (
    <div className="ca-blocker-stack">
      <BlockerCard
        icon="brand-github"
        title="GitHub didn’t answer"
        note="Some of this PR couldn’t be read."
        tooltip="Codealong asked GitHub for this PR and heard nothing back: this Mac’s connection, or GitHub having trouble (githubstatus.com)."
        actions={
          <Button size="sm" variant="primary" title="Read it again from GitHub, as the window’s reload does" onClick={() => reloadWindow({ usage: false })}>
            Try again
          </Button>
        }
      />
    </div>
  );
}

/** What Auto means beside Ask, on its line. */
const ASK_AUTO = 'The account the quick panel’s Auto would start, among those that can answer: one with room, the one whose week resets soonest. On its own model and effort.';

/** What each of the box's verdicts does by its key, under it. Where the agent's review goes in one
 *  press, or a teammate's agent waits on an answer, it says that press first, and that approving
 *  is still there. */
function verdictsLine(pr: PrItem, on: { asked: Asked; agents: Verdict | null; reply: TeamAsk | null; reviewable: boolean; stillOpen: boolean; notReviewable: string; approvedNow: boolean; withDraft: string; onward: string }, keys: PrBoxProps['keys']): string {
  const { agents, reviewable, stillOpen, withDraft, onward } = on;
  if (on.asked.reply) return `Your answers go with ${reviewable ? 'any of these' : 'a comment'} too`;
  if (on.asked.first) return `The questions above come first${reviewable ? '; Approve still works with a click' : ''}`;
  if (agents === 'request-changes') return `Request changes sends the agent’s review${onward} · ${keys.approve} approves anyway · ${keys.comment} comments`;
  if (agents === 'comment') return `${keys.comment} comments with the agent’s review${onward} · ${keys.approve} approves anyway`;
  if (!stillOpen) return 'It’s closed; a comment still goes to the PR';
  if (wordedAsks(pr).length) return `${keys.comment} posts ${on.reply ? 'the draft reply' : 'your answer'}${withDraft}${onward}${reviewable ? ` · ${keys.approve} approves` : ''}`;
  if (reviewable) return `${keys.approve} approves${on.approvedNow ? ' again' : ''}${withDraft}${onward} · ${keys.comment} comments`;
  return `${on.notReviewable}; ${keys.comment} comments${withDraft}`;
}

/** The filled button's verdict on a PR with no agent's to give: Comment answers a question, and
 *  none is with a draft of the answer to post from over the box. */
const answerLead = (question: boolean, reply: TeamAsk | null): Verdict | null => (!question ? 'approve' : reply ? null : 'comment');

/** The filled button's verdict: none while what the PR asks comes first, its card having the filled
 *  one, but for words of yours to post in answer (`writing`). */
function leadVerdict(b: PrBox, question: boolean, writing: boolean): Verdict | null {
  if (b.asked.first) return writing ? 'comment' : null;
  return b.agents ?? answerLead(question, b.reply);
}

/** Puts a bot's draft of a reply in Review, after what's written there. */
function editReply(b: PrBox, draft: string) {
  b.setReviewText([b.reviewText.trimEnd(), draft].filter(Boolean).join('\n\n'));
  b.switchTo('review');
}

/** Whether ⌘⏎ in the box (`approve`) isn't Approve's, as what the PR asks waits over it: it's the
 *  card's in a window whose keys are the card's from anywhere, but with words of yours in the box,
 *  which it might be meant for, or in a panel, it says what comes first. */
function questionsFirst(b: PrBox, e: KeyboardEvent<HTMLTextAreaElement>, approve: boolean, ownKeys: boolean): boolean {
  if (!approve || !b.asked.first) return false;
  if (ownKeys || e.currentTarget.value.trim()) {
    e.preventDefault();
    const answers = !!b.reviewText.trim();
    b.setNote({ text: answers ? `The questions above still wait. Comment posts this as your answer, or click Approve to approve with it.` : 'Answer or dismiss the questions above first, or click Approve.', error: true });
  }
  return true;
}

/** The switch between Review and Ask, and the way back to Ask's earlier questions, while nothing
 *  about them shows above the box (`sideShown`). A PR the board doesn't list has only Review. */
function BoxSides({ pr, box: b, sideShown }: { pr: PrItem; box: PrBox; sideShown: boolean }) {
  const earlier = b.kept.filter((k) => k.id !== b.conversation?.id);
  return (
    <div className="ca-composer-tools ca-prreview-sides">
      {!b.unlisted && (
        <Seg
          label="What the box is for"
          options={[
            { id: 'review', label: 'Review', title: 'Write the review that goes to GitHub' },
            { id: 'ask', label: 'Ask', title: 'Ask an agent about the PR. It reads the PR and its code, changes nothing, and GitHub never sees it.' },
          ]}
          value={b.side}
          onPick={b.switchTo}
        />
      )}
      {b.asking && !sideShown && earlier.length > 0 && (
        <button type="button" className="ca-linkbtn" title="The questions asked about this PR before, kept by Codealong" onClick={() => showSides(pr.key, { kind: 'list' })}>
          {earlier.length === 1 ? '1 earlier' : `${earlier.length} earlier`}
        </button>
      )}
    </div>
  );
}

interface VerdictButton {
  icon?: string;
  title: string;
  label: string;
}

/** The Approve button: with your answers to what the PR asks once you've picked them all, Approved
 *  or Approve again where you approved the commit the PR's at, else plain. */
function approveButton(button: (v: Verdict, label: string, base: string) => VerdictButton, pr: PrItem, b: PrBox, withDraft: string): VerdictButton {
  if (b.sending !== 'approve') {
    if (b.asked.reply) return button('approve', 'Approve with reply', 'Approve it, with your answers as the review’s text');
    const approved = b.reviewable ? yourApproval(pr) : null;
    if (approved) return { ...button('approve', pr.reviewRequested ? 'Approve again' : 'Approved', 'Approve'), title: approvedWords(approved, b.now, reAskedWords(pr, b.now)?.text, withDraft) };
  }
  return button('approve', 'Approve', 'Approve');
}

export function PrBoxView({ pr, box: b, keys, ownKeys = false, after, onShow, tab, unanswered, className }: PrBoxProps) {
  const { asking, draft, reviewable, stillOpen, conversation, shown, answerer, starting, note, sending, agents } = b;
  const text = asking ? b.askText : b.reviewText;
  const setText = asking ? b.setAskText : b.setReviewText;
  const suggests = pr.autoReview && !pr.autoReview.submitted && !yourVerdictStands(pr) ? pr.autoReview.suggests : null;
  // You approved the commit it's at: Approve steps back as Approved unless your review was asked
  // for again on it, when Approve stays filled as Approve again to clear the request.
  const approvedNow = reviewable ? yourApproval(pr) : null;
  const alreadyDone = !!approvedNow && !pr.reviewRequested;
  // The button the agent's suggestion is, marked as such.
  const suggested = (v: Verdict) => (suggests === v ? { icon: 'sparkles', why: `The agent suggests this. ` } : null);
  const notReviewable = pr.mine ? 'GitHub doesn’t let you approve your own PR' : 'It’s closed';
  // A teammate's agent's question over the box is answered with a comment, so that's the filled
  // button: Approve steps back, as it does beside the agent's own verdict, for an answer being
  // written not to go as an approval. With a bot's draft of one and nothing written, Post reply is
  // the filled one, over the box.
  const question = wordedAsks(pr).length > 0;
  const writing = saysSomething('comment', b.reviewText, null);
  const lead = leadVerdict(b, question, writing);
  const onward = after ? ` and goes ${after}` : '';
  const withDraft = draft ? ` with your draft review${draft.count > 0 ? ` and its ${commentsWord(draft.count)}` : ''}` : '';
  const verdicts = verdictsLine(pr, { asked: b.asked, agents, reply: b.reply, reviewable, stillOpen, notReviewable, approvedNow: !!approvedNow, withDraft, onward }, keys);
  const answering = conversation?.running && !asking ? `${conversation.account ?? 'Ask'} is answering on Ask · ` : '';
  const line = reviewLineWords(pr, draft);
  const said = note?.text ?? (sending ? 'Sending to GitHub…' : starting ? 'Reading the PR…' : asking ? [keysIn(`⏎ asks${answerer ? ` ${answerer}` : ''}`), reviewable && `${keys.approve} approves${onward}`].filter(Boolean).join(' · ') : answering + verdicts);
  // It says only keys: not what's happening, nor what the agent's review or your draft does, nor,
  // on Ask, that ⏎ asks where ⌘⏎ approves on GitHub.
  const keysOnly = !note && !sending && !starting && !answering && !draft && !asking && reviewable && !agents;
  const sideShown = !!conversation || (!!shown && shown.kind !== 'starting') || starting;
  const button = (v: Verdict, label: string, base: string): VerdictButton => {
    const s = suggested(v);
    const label2 = sending === v ? 'Sending…' : label;
    // The agent's verdict submits its review, what you wrote going first.
    if (v === agents) {
      const yours = b.reviewText.trim() ? ', what you wrote before it' : '';
      return { icon: 'sparkles', title: `${label} ${agentsWords(pr.autoReview?.stage ?? '', draft ? draft.count : null)}${yours}. The agent suggests this.`, label: label2 };
    }
    return { icon: s?.icon, title: `${s?.why ?? ''}${verdictWords(v, draft) ?? base}`, label: label2 };
  };
  const changes = button('request-changes', 'Request changes', 'Ask for changes, with what’s written');
  const comment = button('comment', 'Comment', 'Comment with what’s written');
  const approve = approveButton(button, pr, b, withDraft);
  return (
    <>
      {asking && <SideStrip key={`side:${pr.key}`} sideKey={pr.key} words={prSides(pr, answerer)} />}
      {unanswered && <Unanswered />}
      <PrAsked pr={pr} asked={b.asked} report={b.report} now={b.now} keys={!ownKeys} writing={writing} onEdit={(reply) => editReply(b, reply)} />
      <TeamAsks pr={pr} asks={b.teamAsks} now={b.now} main={agents ? null : b.reply} onAnswer={() => b.switchTo('review')} onEdit={(draft) => editReply(b, draft)} />
      <div className={cx('ca-composer', 'ca-prreview-box', asking && 'is-aside', className)}>
        {line && <ReviewLine pr={pr} words={line} now={b.now} onShow={onShow} onTryAgain={b.tryAgain} reviewsShown={tab === 'review'} />}
        <div
          className="ca-composer-field"
          onMouseDown={(e) => {
            if ((e.target as Element).closest('button, textarea, .ca-picker')) return;
            e.preventDefault();
            b.box.current?.focus();
          }}
        >
          <BoxText
            ref={b.box}
            value={text}
            lines={6}
            hint={asking ? `Ask about #${pr.number}: ${answerer ?? 'an agent'} reads it and its code to answer` : draft ? 'Your words, before your draft review’s text (optional)' : question ? (b.reply ? 'Or write your own answer: Comment posts it on the PR' : 'Your answer: Comment posts it on the PR') : reviewable ? 'Your review, if it says anything' : `Comment on #${pr.number}`}
            onChange={(e) => {
              setText(e.target.value);
              if (note?.error) b.setNote(null);
            }}
            onKeyDown={(e) => {
              if (e.key !== 'Enter' || e.nativeEvent.isComposing) return;
              // ⌘⏎ and ⌥⌘⏎ are the window's chords, or the box's own where it has none.
              const approve = chordPressed(PR_CHORDS.approve ?? '', e);
              if (approve || chordPressed(PR_CHORDS.comment ?? '', e)) {
                if (questionsFirst(b, e, approve, ownKeys) || !ownKeys) return;
                e.preventDefault();
                b.review(reviewable && approve ? 'approve' : 'comment');
                return;
              }
              if (!bare(e)) return;
              // ⏎ asks on Ask, and runs `/side` on Review; ⇧⏎ is a new line.
              const typed = e.currentTarget.value.trim();
              const command = asking || b.unlisted ? null : SIDE_COMMAND.exec(typed);
              if (!asking && !command) return;
              e.preventDefault();
              if (command) {
                b.setReviewText('');
                b.ask((command[1] ?? '').trim());
              } else if (typed) b.ask(typed);
            }}
            aria-label={asking ? `Question about #${pr.number}` : `Review of #${pr.number}`}
          />
          <BoxSides pr={pr} box={b} sideShown={sideShown} />
          {asking ? (
            <div className="ca-composer-buttons ca-prreview-buttons">
              {b.bound ? (
                <span className="ca-prreview-who" title={b.bound === conversation ? 'The open conversation’s agent answers. Close it above to ask another account, model or effort.' : 'Its agent is still answering, and takes the question next.'}>
                  {b.bound.account ?? 'Its agent'}
                  {conversationOn(b.bound, b.accounts) && <span className="ca-modelmenu-detail">{conversationOn(b.bound, b.accounts)}</span>}
                </span>
              ) : (
                <AgentMenu
                  accounts={askAccounts(b.accounts)}
                  usage={b.usage}
                  now={b.now}
                  value={b.asker}
                  auto={{ title: ASK_AUTO, picks: b.options?.autoPicks ?? [] }}
                  title="Who answers: Auto’s account, or one you pick with its model and effort"
                  disabled={askAccounts(b.accounts).length === 0}
                  onPick={b.pickAnswerer}
                  onDone={() => b.box.current?.focus()}
                />
              )}
              <button type="button" className="ca-composer-send" aria-label="Ask" title={keysIn('Ask (⏎)')} disabled={!b.askText.trim() || starting} onClick={() => b.ask(b.askText.trim())}>
                <Icon name="help" size={16} stroke={2} />
              </button>
            </div>
          ) : (
            <div className="ca-composer-buttons ca-prreview-buttons">
              {/* The agent's verdict, when its review goes in one press, is the filled one, and
                  needs nothing written; Approve steps back beside it. */}
              {reviewable && (
                <Button variant={lead === 'request-changes' ? 'primary' : 'secondary'} size="sm" icon={changes.icon} disabled={!!sending || (agents !== 'request-changes' && !saysSomething('request-changes', b.saying, draft))} title={changes.title} onClick={() => b.review('request-changes')}>
                  {changes.label}
                </Button>
              )}
              <Button variant={lead === 'comment' ? 'primary' : 'secondary'} size="sm" icon={comment.icon} disabled={!!sending || (agents !== 'comment' && !saysSomething('comment', b.saying, draft))} title={`${comment.title} (${keys.comment})`} onClick={() => b.review('comment')}>
                {comment.label}
              </Button>
              {reviewable && (
                <Button variant={lead !== 'approve' || alreadyDone ? 'secondary' : 'primary'} size="sm" icon={approve.icon ?? 'check'} disabled={!!sending} title={b.asked.first ? approve.title : `${approve.title} (${keys.approve})`} onClick={() => b.review('approve')}>
                  {approve.label}
                </Button>
              )}
            </div>
          )}
        </div>
        {/* A line of nothing but keys shows where keys do (keysShown.ts). */}
        <span className={cx('ca-composer-note', note?.error && 'is-error', keysOnly && 'ca-keyhint')} role="status">
          {said}
        </span>
      </div>
    </>
  );
}
