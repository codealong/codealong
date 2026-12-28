// New bot's page (BotDialog.tsx), for someone who has never made one: one box that asks what it
// should take care of, starter jobs that fill it in (botJobs.ts), then what comes of it, a line
// each to change, on the card Bot settings has too (BotCard.tsx), the rest of its settings under
// All settings. Made, it has the schedule
// that wakes it and does a first run while you're there. A session of yours made a bot
// (botDialog.ts `openBotOf`) has the page too, filled in from it, with nothing to start from and no
// first run: it goes on with what it was doing.

import { useRef, useState, type Dispatch, type ReactNode, type SetStateAction } from 'react';
import { accountsWith, BY_HAND, freeName, JOBS, jobOf, makeOp, type Job, type JobWhen } from '../botJobs';
import { orchestratorFor } from '../orchestrators';
import { ALL_PROJECTS } from '../quick';
import type { Board, Bot, StartAccount } from '../types';
import { AllSettings, BotAsks, BotCard, CardRow, ReadsRow, WhenFields } from './BotCard';
import { CheckBox, cx } from './primitives';
import type { useBotWatch } from './useBotWatch';

interface NewBotFrom {
  board: Board;
  accounts: readonly StartAccount[];
  draft: Bot;
  setDraft: Dispatch<SetStateAction<Bot>>;
  /** A new bot's draft with nothing said of it, for a job to fill in. */
  blank: (folder: string) => Bot;
  /** Wears an emoji that a new name leaves alone (BotFacePicker.tsx). */
  chooseFace: (emoji: string) => void;
  watch: ReturnType<typeof useBotWatch>;
}

/** What a new bot is made of beside its settings: the job it was started from, when it runs, and
 *  whether it does a first run as it's made. */
export function useNewBot({ board, accounts, draft, setDraft, blank, chooseFace, watch }: NewBotFrom) {
  const [job, setJob] = useState<Job | null>(null);
  const [when, setWhen] = useState<JobWhen>(BY_HAND);
  // As the checkbox was left; until it's touched, one that runs by itself does a first run.
  const [ticked, setTicked] = useState<boolean | null>(null);
  // The account a job put it on, which goes with the job.
  const [lent, setLent] = useState('');
  const box = useRef<HTMLTextAreaElement>(null);
  const watching = !!watch.value;
  // Its watch's first look is its first run (schedules/mod.rs `orchestrate_in`).
  const first = !watching && (ticked ?? when.often !== 'never');
  const start = (from: Job) => {
    setJob(from);
    setWhen(from.when);
    setTicked(null);
    // What you picked stays: where it works, and on what. Without an account of yours, a job that
    // reads something goes on one that can.
    const yours = draft.account === lent ? '' : draft.account;
    const reads = (from.needs && !yours && accountsWith(from.needs, board.mcp, accounts)[0]?.account) || '';
    setLent(reads);
    setDraft((d) => ({ ...blank(d.folder), account: yours || reads, model: yours ? d.model : null, effort: yours ? d.effort : null, name: from.watches ? '' : freeName(from.name, board.bots), prompt: from.prompt }));
    chooseFace(from.emoji);
    // Its instructions and the rest are the watch's own, filled in as they come (useBotWatch.ts).
    watch.pick(from.watches ? ALL_PROJECTS : '');
    // At the end of what's filled in, where one that asks for something (a page's link) asks for it.
    requestAnimationFrame(() => {
      const el = box.current;
      el?.focus();
      el?.setSelectionRange(el.value.length, el.value.length);
    });
  };
  // Clearing the box ends the job it was started from, and what came with it but the name: what's
  // written next is a job of its own.
  const write = (prompt: string) => {
    const over = !prompt.trim() && !!job;
    const watched = over && !!job?.watches;
    setDraft((d) => {
      const account = over && lent && d.account === lent ? '' : d.account;
      return watched ? { ...blank(d.folder), name: d.name, account, model: d.model, effort: d.effort } : { ...d, account, prompt };
    });
    if (!over) return;
    setJob(null);
    setLent('');
    if (watched) watch.pick('');
  };
  return {
    box,
    /** The job it was started from, till the box is cleared. */
    job,
    start,
    write,
    /** The box has words of your own in it, which a press on a job would lose. */
    written: !!draft.prompt.trim() && !jobOf(draft.prompt) && !watch.wrote(draft.prompt),
    when,
    setWhen,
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

export function BotNew({ made, board, accounts, draft, ofSession, box, who, where, settings }: BotNewProps) {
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
        <ReadsRow need={made.job?.needs} board={board} accounts={accounts} account={draft.account} />
      </BotCard>
      <AllSettings>{settings}</AllSettings>
    </>
  );
}

/** The jobs to start from, each a press that fills the page in. With words of your own in the box
 *  they wait, so none is lost to a press. */
function Starters({ made, board }: Pick<BotNewProps, 'made' | 'board'>) {
  const { written } = made;
  // Kept by another bot already, a watch over everything would be taken from it.
  const jobs = JOBS.filter((j) => !j.watches || !orchestratorFor(board.schedules, null));
  return (
    <>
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
