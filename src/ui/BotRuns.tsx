// When a bot there is runs, on its settings' card (BotDialog.tsx). A bot woken by nothing, or by one
// schedule at set times, has its times there to change, as New bot has them (BotCard.tsx
// `WhenFields`), saved with the rest: a schedule is made for the first, and the other's is changed,
// what it asks of the bot kept. Set to run only when you write to it, that schedule is paused, not
// removed, so picking a time again has it as it was. A bot with several, or one that something else
// sets off (a watch, a PR that merges), lists them, each a click from Schedules. One that runs once
// (a follow-up a bot sets itself) is never the bot's times: it's listed under them, left as it is.

import { useState, type ReactNode } from 'react';
import { scheduleOp } from '../api';
import { BY_HAND, EACH_RUN, freeName, ruleOf, whenOf, type JobWhen } from '../botJobs';
import { triggersOf } from '../bots';
import { resetsPhrase } from '../format';
import { blankSchedule, commandStand, runsOnce, scheduleOf, whenIcon } from '../schedules';
import type { Board, BotItem, Schedule, ScheduleItem } from '../types';
import { WhenFields } from './BotCard';
import { Icon } from './primitives';

/** The schedules that wake a bot, but the finished and its watch's, which it has under All
 *  settings (Keeps watch over). */
function wakesOf(bot: BotItem | null, schedules: ScheduleItem[] | undefined): ScheduleItem[] {
  return bot ? triggersOf(bot, schedules).filter((s) => s.finished == null && !s.orchestrates) : [];
}

/** Whether the card has its times to change, and the one schedule they're of, if it has one: none
 *  that goes on waking it, or one, at set times. */
function timesOf(wakes: ScheduleItem[]): { timed: boolean; one: ScheduleItem | null } {
  const going = wakes.filter((s) => !runsOnce(s));
  const one = going.length === 1 && going[0].when.kind === 'time' ? going[0] : null;
  return { timed: going.length === 0 || !!one, one };
}

function whenNow(one: ScheduleItem | null): JobWhen {
  if (one?.when.kind !== 'time') return BY_HAND;
  const when = whenOf(one.when.rule);
  return one.paused ? { ...when, often: 'never' } : when;
}

/** The times on a bot's card, and what saving them does. */
export function useBotRuns(bot: BotItem | null, board: Board) {
  const wakes = wakesOf(bot, board.schedules);
  // As the page opened: what saving compares with, however the board moves on under it.
  const [was] = useState(() => {
    const times = timesOf(wakes);
    return { ...times, when: whenNow(times.one) };
  });
  const [when, setWhen] = useState(was.when);
  const rule = ruleOf(when);
  const changed = was.timed && rule !== ruleOf(was.when);
  return {
    when,
    setWhen,
    /** Its times are the card's to change; else its schedules are listed. */
    timed: was.timed,
    /** The schedule they're of, once it has one. */
    one: was.one,
    /** The schedules it lists: all of them, or with its times there to change, those that run once. */
    listed: was.timed ? wakes.filter(runsOnce) : wakes,
    changed,
    /** Saves them for bot `id`, once the bot is. */
    apply: async (id: string, name: string): Promise<void> => {
      if (!changed) return;
      const one = was.one && (wakes.find((s) => s.id === was.one?.id) ?? was.one);
      if (rule === null) return void (one && (await scheduleOp({ op: 'pause', id: one.id, paused: true })));
      const schedule: Schedule = one ? scheduleOf(one) : { ...blankSchedule(''), name: freeName(name, board.schedules), run: { ...blankSchedule('').run, to: 'bot', bot: id, prompt: EACH_RUN } };
      await scheduleOp({ op: 'save', schedule: { ...schedule, paused: false, when: { kind: 'time', rule } } });
    },
  };
}

interface BotRunsProps {
  runs: ReturnType<typeof useBotRuns>;
  watching: boolean;
  now: number;
  /** It's paused (`Bot::paused`), its schedules skipped, and how to have them run again. */
  paused: boolean;
  onResume: () => void;
  onShowSchedule?: (id: string) => void;
}

export function BotRuns({ runs, watching, now, paused, onResume, onShowSchedule }: BotRunsProps) {
  const { one, listed } = runs;
  const rows = listed.length > 0 && (
    <div>
      {listed.map((s) => (
        <WakeRow key={s.id} schedule={s} paused={paused} now={now} onShow={onShowSchedule} />
      ))}
    </div>
  );
  // Said of a first schedule before it's saved too: made for a paused bot, it would only be skipped.
  const held = paused && (!!one || listed.length > 0 || watching || runs.changed) && (
    <small>
      It’s paused, so these are skipped.{' '}
      <button type="button" className="ca-linkbtn" onClick={onResume}>
        Resume
      </button>
    </small>
  );
  if (!runs.timed) {
    return (
      <div className="ca-botform-when">
        {rows}
        {held}
      </div>
    );
  }
  return (
    <WhenFields when={runs.when} setWhen={runs.setWhen} watching={watching} idle={one ? 'It does nothing by itself. Its schedule stays, paused, to pick a time for again.' : 'It does nothing by itself.'}>
      {held}
      {one && onShowSchedule && (
        <button type="button" className="ca-linkbtn ca-botform-more" title="What it's asked each time, and the rest of its schedule" onClick={() => onShowSchedule(one.id)}>
          Open in Schedules
        </button>
      )}
      {rows}
    </WhenFields>
  );
}

/** A schedule that wakes a bot, a click from Schedules: on its card, and in Its work. */
export function WakeRow({ schedule: s, paused, now, onShow }: { schedule: ScheduleItem; paused: boolean; now: number; onShow?: (id: string) => void }): ReactNode {
  const stand = s.finished == null ? commandStand(s) : null;
  return (
    <button type="button" className="ca-sessinsp-kin ca-botface-trigger" title={`${s.name}: ${s.whenWords}${stand ? `. ${stand.title}` : ''}${onShow ? '. Click to show it in Schedules.' : ''}`} disabled={!onShow} onClick={() => onShow?.(s.id)}>
      <Icon name={s.finished != null ? 'check' : s.paused || paused || stand?.denied ? 'player-pause' : whenIcon(s.when)} size={11} />
      <span className="ca-sessinsp-kin-title">{s.name}</span>
      <span className="ca-sessinsp-kin-age">{s.finished != null ? 'Finished' : (stand?.text ?? s.whenWords)}</span>
      {s.nextAt != null && s.finished == null && !s.paused && !paused && <span className="ca-sessinsp-kin-age">{resetsPhrase(s.nextAt, now)}</span>}
    </button>
  );
}
