// New bot's page (BotDialog.tsx), for someone who has never made one: one box that asks what it
// should take care of, starter jobs that fill it in (botJobs.ts) or, from words of your own, an
// account that works the rest out (useBotDraft.ts), then what comes of it, a line each to change, on
// the card Bot settings has too (BotCard.tsx), the rest of its settings under All settings. Made, it
// has the schedule that wakes it and does a first run while you're there. A session of yours made a bot
// (botDialog.ts `openBotOf`) has the page too, filled in from it, with nothing to start from and no
// first run: it goes on with what it was doing.

import { useRef, useState, type Dispatch, type ReactNode, type SetStateAction } from 'react';
import type { AutoKeeps } from '../boundary';
import { accountFor, BY_HAND, freeName, JOBS, jobOf, mainCheckout, makeOp, needOf, whenOf, type Job, type JobWhen, type Need } from '../botJobs';
import { FRESH_SIDES } from '../harness';
import { orchestratorFor } from '../orchestrators';
import { ALL_PROJECTS } from '../quick';
import type { Board, Bot, BotDraft, Harness, StartAccount } from '../types';
import { AllSettings, BotAsks, BotCard, CardRow, UsesRow, WhenFields } from './BotCard';
import { Button, CheckBox, cx } from './primitives';
import { QuestionSteps, useQuestionPicks } from './QuestionList';
import { useBotDraft } from './useBotDraft';
import type { useBotWatch } from './useBotWatch';
import { WorkingLine } from './Working';

interface NewBotFrom {
  board: Board;
  accounts: readonly StartAccount[];
  /** The boundary Auto keeps to where it works, which the page doesn't take it out of. */
  keeps: AutoKeeps | null;
  draft: Bot;
  setDraft: Dispatch<SetStateAction<Bot>>;
  /** A new bot's draft with nothing said of it, for a job to fill in. */
  blank: (folder: string) => Bot;
  /** Its face (BotFacePicker.tsx): one chosen here is left alone by a new name. */
  face: { auto: boolean; choose: (emoji: string) => void; letPick: () => void };
  watch: ReturnType<typeof useBotWatch>;
}

/** What the page filled in that isn't yours: another job, or words worked out again, may change it,
 *  where what you picked or typed over it stays. */
interface Lent {
  account: string;
  folder: string;
  name: string;
  emoji: string;
}
const NOTHING_LENT: Lent = { account: '', folder: '', name: '', emoji: '' };

/** What's yours in a field the page fills in: nothing while it's empty or as the page left it. */
const yoursIn = (value: string, lent: string) => (value.trim() && value !== lent ? value : '');

/** What a new bot is made of beside its settings: the job it was started from, or what was worked out
 *  from your words (useBotDraft.ts); when it runs, and whether it does a first run as it's made. */
export function useNewBot({ board, accounts, keeps, draft, setDraft, blank, face, watch }: NewBotFrom) {
  const [job, setJob] = useState<Job | null>(null);
  const [needs, setNeeds] = useState<Need[]>([]);
  const [when, setWhen] = useState<JobWhen>(BY_HAND);
  // Its times are as you set them, which words worked out again leave be.
  const [timed, setTimed] = useState(false);
  // As the checkbox was left; until it's touched, one that runs by itself does a first run.
  const [ticked, setTicked] = useState<boolean | null>(null);
  const [lent, setLent] = useState(NOTHING_LENT);
  const box = useRef<HTMLTextAreaElement>(null);
  const watching = !!watch.value;
  // Its watch's first look is its first run (schedules/mod.rs `orchestrate_in`).
  const first = !watching && (ticked ?? when.often !== 'never');
  // The account you picked, or one that has what the job needs, inside the boundary Auto keeps to.
  const onAccount = (d: Bot, for_: readonly Need[]) => {
    const yours = yoursIn(d.account, lent.account);
    const has = yours ? '' : accountFor(for_, board.mcp, accounts, keeps);
    return { has, on: { account: yours || has, model: yours ? d.model : null, effort: yours ? d.effort : null } };
  };
  // That's its project's Auto, and is read after the page opens: what the page put it on follows, as
  // it renders, so no account outside shows meanwhile. What you put it on, Auto too, stays.
  const kept = JSON.stringify(keeps);
  const [keptAt, setKeptAt] = useState(kept);
  if (kept !== keptAt) {
    setKeptAt(kept);
    const has = draft.account === lent.account ? accountFor(needs, board.mcp, accounts, keeps) : draft.account;
    if (has !== draft.account) {
      setLent({ ...lent, account: has });
      setDraft((d) => ({ ...d, account: has, model: null, effort: null }));
    }
  }
  const start = (from: Job) => {
    const { has, on } = onAccount(draft, from.needs ?? []);
    const name = from.watches ? '' : freeName(from.name, board.bots);
    setJob(from);
    setNeeds(from.needs ?? []);
    setWhen(from.when);
    setTimed(false);
    setTicked(null);
    setLent({ account: has, folder: '', name, emoji: from.emoji });
    setDraft((d) => ({ ...blank(d.folder), ...on, name, prompt: from.prompt }));
    face.choose(from.emoji);
    // Its instructions and the rest are the watch's own, filled in as they come (useBotWatch.ts).
    watch.pick(from.watches ? ALL_PROJECTS : '');
    // At the end of what's filled in, where one that asks for something (a page's link) asks for it.
    requestAnimationFrame(() => {
      const el = box.current;
      el?.focus();
      el?.setSelectionRange(el.value.length, el.value.length);
    });
  };
  // What the page held before words of yours were worked out, to go back to.
  const [before, setBefore] = useState<{ draft: Bot; when: JobWhen; timed: boolean; needs: Need[]; lent: Lent; auto: boolean } | null>(null);
  const fill = (d: BotDraft, again: boolean) => {
    if (!again) setBefore({ draft, when, timed, needs, lent, auto: face.auto });
    const uses = d.uses.map(needOf);
    const { has, on } = onAccount(draft, uses);
    const own = { name: yoursIn(draft.name, lent.name), folder: yoursIn(draft.folder, lent.folder) };
    // Only what isn't yours is lent: filled in again, yours would be the page's to change.
    const name = own.name ? '' : freeName(d.name, board.bots);
    const folder = own.folder ? '' : mainCheckout(d.project, board.lanes);
    const faced = !!d.emoji && (face.auto || draft.emoji === lent.emoji);
    setNeeds(uses);
    if (!timed) setWhen(d.when ? whenOf(d.when) : BY_HAND);
    setLent({ account: has, folder, name, emoji: faced ? d.emoji : lent.emoji });
    setDraft((now) => ({ ...now, ...on, name: own.name || name, folder: own.folder || folder, prompt: d.instructions }));
    if (faced) face.choose(d.emoji);
  };
  const back = () => {
    if (!before) return;
    setDraft(before.draft);
    setWhen(before.when);
    setTimed(before.timed);
    setNeeds(before.needs);
    setLent(before.lent);
    if (before.auto) face.letPick();
    setBefore(null);
  };
  const working = useBotDraft({ prompt: draft.prompt, on: { account: draft.account, folder: draft.folder, lent: !!draft.account && draft.account === lent.account }, onDraft: fill, onBack: back });
  // Clearing the box ends what it was started from, and what came with it but the name: what's
  // written next is a job of its own.
  const write = (prompt: string) => {
    const over = !prompt.trim();
    const watched = over && !!job?.watches;
    setDraft((d) => {
      const account = over ? yoursIn(d.account, lent.account) : d.account;
      const folder = over ? yoursIn(d.folder, lent.folder) : d.folder;
      return watched ? { ...blank(folder), name: d.name, account, model: d.model, effort: d.effort } : { ...d, account, folder, prompt };
    });
    if (!over) return;
    setJob(null);
    setNeeds([]);
    setLent((l) => ({ ...l, account: '', folder: '' }));
    if (watched) watch.pick('');
  };
  return {
    box,
    /** The job it was started from, till the box is cleared. */
    job,
    /** The connectors what it was started from needs. */
    needs,
    start,
    write,
    /** The box has words of your own in it, which a press on a job would lose. */
    written: !!draft.prompt.trim() && !jobOf(draft.prompt) && !watch.wrote(draft.prompt),
    /** Working the rest out from them; none where no account here can. */
    working: accounts.some((a) => FRESH_SIDES.includes(a.harness as Harness)) ? working : null,
    when,
    setWhen: (w: JobWhen) => {
      setTimed(true);
      setWhen(w);
    },
    watching,
    first,
    setFirst: setTicked,
    op: (bot: Bot) => makeOp(bot, when, first),
  };
}

export type NewBot = ReturnType<typeof useNewBot>;

interface BotNewProps {
  made: NewBot;
  board: Board;
  accounts: readonly StartAccount[];
  keeps: AutoKeeps | null;
  draft: Bot;
  /** It's made of a session of yours, which goes on as its first. */
  ofSession: boolean;
  /** The box, with the account it runs on at its foot (AgentPromptBox.tsx). */
  box: ReactNode;
  /** Its face and its name. */
  who: ReactNode;
  where: ReactNode;
  /** The rest of its settings. */
  settings: ReactNode;
}

export function BotNew({ made, board, accounts, keeps, draft, ofSession, box, who, where, settings }: BotNewProps) {
  return (
    <>
      <BotAsks title="What should it take care of?">
        {box}
        {!ofSession && <Starters made={made} board={board} />}
      </BotAsks>
      <BotCard>
        <CardRow label="Name">{who}</CardRow>
        {!ofSession && (
          <CardRow label="Runs">
            <WhenFields when={made.when} setWhen={made.setWhen} watching={made.watching} idle="It does nothing by itself. You can give it a schedule later.">
              {!made.watching && (
                <label className="ca-check" title="It starts on its job as soon as it's made, so you see how it goes and can answer what it asks">
                  <CheckBox checked={made.first} onChange={made.setFirst} />
                  <span>Do a first run now</span>
                </label>
              )}
            </WhenFields>
          </CardRow>
        )}
        <CardRow label="Where">{where}</CardRow>
        <UsesRow needs={made.needs} board={board} accounts={accounts} account={draft.account} keeps={keeps} />
      </BotCard>
      <AllSettings>{settings}</AllSettings>
    </>
  );
}

/** The jobs to start from, each a press that fills the page in. With words of your own in the box
 *  they wait, so none is lost to a press, and the rest can be worked out from the words instead. */
function Starters({ made, board }: Pick<BotNewProps, 'made' | 'board'>) {
  const { written, working } = made;
  // Kept by another bot already, a watch over everything would be taken from it.
  const jobs = JOBS.filter((j) => !j.watches || !orchestratorFor(board.schedules, null));
  if (written && working?.done) return <Filled working={working} />;
  return (
    <>
      {written && working && <OwnWords working={working} />}
      <p className="ca-botnew-or">{written ? 'Clear the box to start from one of these instead.' : 'Say it in your own words, or start from one of these.'}</p>
      <div className="ca-botnew-jobs" role="group" aria-label="Start from">
        {jobs.map((j) => (
          <button key={j.id} type="button" className={cx('ca-botnew-job', made.job === j && 'is-on')} aria-pressed={made.job === j} disabled={written} onClick={() => made.start(j)}>
            <span aria-hidden="true">{j.emoji}</span>
            <strong>{j.name}</strong>
            <small>{j.says}</small>
          </button>
        ))}
      </div>
    </>
  );
}

type WorkingOut = ReturnType<typeof useBotDraft>;

/** While it works, how long it has been and a way to stop it. */
function Working({ since, onStop }: { since: number; onStop: () => void }) {
  return (
    <div className="ca-botnew-own">
      <WorkingLine since={since} word="Working out the rest" />
      <Button variant="ghost" size="sm" onClick={onStop}>
        Stop
      </Button>
    </div>
  );
}

/** Under words of your own: works the rest out from them. */
function OwnWords({ working }: { working: WorkingOut }) {
  if (working.since !== null) return <Working since={working.since} onStop={working.stop} />;
  return (
    <>
      <div className="ca-botnew-own">
        <Button size="sm" icon="sparkles" title="An account of yours writes them, on its usage. Nothing is made until you press Make bot." onClick={working.run}>
          Fill in the rest
        </Button>
        <span>Its name, instructions and times, from what you said.</span>
      </div>
      {working.error && <p role="alert" className="ca-form-error">{working.error}</p>}
    </>
  );
}

/** Under what was written from your words: the way back to them, and what it asks. */
function Filled({ working }: { working: WorkingOut }) {
  return (
    <>
      <p className="ca-botnew-or">
        Written from what you said. Change anything you like.{' '}
        <button type="button" className="ca-linkbtn" onClick={working.back}>
          Back to your words
        </button>
      </p>
      {working.questions.length > 0 && <BotQuestions key={working.questions.map((q) => q.question).join('\n')} working={working} />}
      {working.error && <p role="alert" className="ca-form-error">{working.error}</p>}
    </>
  );
}

/** What it asks to get the job right, which can be left: it's written as if you'd picked the ones
 *  it recommends. Your answers stay while they're gone by, to use again where that fails. */
function BotQuestions({ working }: { working: WorkingOut }) {
  const { questions, since } = working;
  const p = useQuestionPicks(questions, () => ({ picks: {}, own: {}, at: 0 }));
  const given = questions.flatMap((q) => {
    const a = p.answers[q.question];
    return a === undefined ? [] : [{ question: q.question, answer: [a].flat().join(', ') }];
  });
  const answer = () => {
    if (p.next !== null) p.go(p.next);
    else if (given.length > 0 && since === null) working.answer(given);
  };
  return (
    <section
      className="ca-botnew-asks"
      aria-label={questions.length > 1 ? 'Questions, if you like' : 'A question, if you like'}
      // Return in an answer of your own answers nothing by itself, and never makes the bot.
      onKeyDown={(e) => e.key === 'Enter' && e.target instanceof HTMLInputElement && e.preventDefault()}
    >
      <QuestionSteps questions={questions} picks={p} busy={since !== null} onAnswer={answer} />
      {since !== null ? (
        <Working since={since} onStop={working.stop} />
      ) : (
        <div className="ca-botnew-asksfoot">
          <Button variant="ghost" size="sm" onClick={working.skip}>
            Skip
          </Button>
          {p.next !== null && (
            <Button size="sm" onClick={() => p.next !== null && p.go(p.next)}>
              Next
            </Button>
          )}
          <Button variant="primary" size="sm" disabled={!given.length} onClick={() => working.answer(given)}>
            Use my {given.length > 1 ? 'answers' : 'answer'}
          </Button>
        </div>
      )}
    </section>
  );
}
