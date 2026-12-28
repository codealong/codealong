// New bot's page (BotDialog.tsx), for someone who has never made one: one box that asks what it
// should take care of, starter jobs that fill it in (botJobs.ts), then what comes of it, a line
// each to change: its face and name, when it runs, where it works and what it reads. The rest of a
// bot's settings are under All settings, as they are in Bot settings. Made, it has the schedule
// that wakes it and does a first run while you're there. A session of yours made a bot
// (botDialog.ts `openBotOf`) has the page too, filled in from it, with nothing to start from and no
// first run: it goes on with what it was doing.

import { useRef, useState, type Dispatch, type ReactNode, type SetStateAction } from 'react';
import { accountsWith, BY_HAND, DAYS, freeBotName, JOBS, jobOf, makeOp, needSays, OFTEN, ruleOf, takesTime, type Job, type JobWhen } from '../botJobs';
import { orchestratorFor } from '../orchestrators';
import { ALL_PROJECTS } from '../quick';
import type { Board, Bot, StartAccount } from '../types';
import { nextTime, useRuleTimes } from '../useRuleTimes';
import { CheckBox, cx, Icon, Select } from './primitives';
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
    setDraft((d) => ({ ...blank(d.folder), account: yours || reads, model: yours ? d.model : null, effort: yours ? d.effort : null, name: from.watches ? '' : freeBotName(from.name, board.bots), prompt: from.prompt }));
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
  const needs = made.job?.needs && needSays(made.job.needs, board.mcp, accounts, draft.account);
  return (
    <>
      <section className="ca-botnew-ask">
        <h3 id="ca-botnew-ask">What should it take care of?</h3>
        {box}
        {!ofSession && <Starters made={made} board={board} />}
      </section>
      <section className="ca-botnew-card" aria-label="The bot">
        <div className="ca-botnew-row">
          <span>Name</span>
          {who}
        </div>
        {!ofSession && <WhenRow made={made} />}
        <div className="ca-botnew-row">
          <span>Where</span>
          {where}
        </div>
        {needs && (
          <div className="ca-botnew-row">
            <span>Reads</span>
            <p className={cx('ca-botnew-needs', !needs.ok && 'is-missing')}>
              <Icon name={needs.ok ? 'check' : 'alert'} size={13} />
              {needs.text}
            </p>
          </div>
        )}
      </section>
      <details className="ca-botnew-all">
        <summary>All settings</summary>
        <div className="ca-botnew-settings">{settings}</div>
      </details>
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

/** When it runs, by the words people use for it, and what that comes to. */
function WhenRow({ made }: { made: NewBot }) {
  const { when, setWhen, watching, first, setFirst } = made;
  const often = watching ? OFTEN.map((o) => (o.id === 'never' ? { ...o, label: 'When something needs a look' } : o)) : OFTEN;
  return (
    <div className="ca-botnew-row">
      <span>Runs</span>
      <div className="ca-botnew-when">
        <div className="ca-botnew-times">
          <Select label="When it runs" value={when.often} options={often} onPick={(o) => setWhen({ ...when, often: o })} />
          {when.often === 'weekly' && <Select label="On which day" value={when.day} options={DAYS} onPick={(day) => setWhen({ ...when, day })} />}
          {takesTime(when.often) && <input type="time" className="ca-botnew-field" aria-label="At what time" value={when.at} onChange={(e) => setWhen({ ...when, at: e.target.value })} />}
          {when.often === 'other' && <input className="ca-botnew-field is-rule" aria-label="Times" value={when.rule} spellCheck={false} onChange={(e) => setWhen({ ...when, rule: e.target.value })} />}
        </div>
        <WhenSays when={when} watching={watching} />
        {!watching && (
          <label className="ca-check" title="It starts on its job as soon as it's made, so you see how it goes and can answer what it asks">
            <CheckBox checked={first} onChange={setFirst} />
            <span>Do a first run now</span>
          </label>
        )}
      </div>
    </div>
  );
}

/** The line under a new bot's times: when it next runs, or what's wrong with them. */
function WhenSays({ when, watching }: { when: JobWhen; watching: boolean }) {
  const times = useRuleTimes(ruleOf(when));
  if (when.often === 'never') return <small>{watching ? 'A session waiting on you, a pull request that’s stuck, two agents in one place.' : 'It does nothing by itself. You can give it a schedule later.'}</small>;
  if (times?.problem) return <small className="ca-form-error">{times.problem}</small>;
  const next = times?.next[0];
  const how = when.often === 'other' ? 'Written like “mon,thu 10:30”, “every 2h” or “monthly last 17:00”.' : '';
  return <small>{[next != null && `Next: ${nextTime(next)}.`, how].filter(Boolean).join(' ') || 'While this machine is on.'}</small>;
}
