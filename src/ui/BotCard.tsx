// What New bot's page (BotNew.tsx) and Bot settings (BotDialog.tsx) both ask of a bot, in the same
// words and the same places: the box that says what it takes care of, then a card with a line for
// when it runs, where it works and what it uses, and the rest of its settings put away under All
// settings, which stays as you left it.

import type { ReactNode } from 'react';
import type { AutoKeeps } from '../boundary';
import { DAYS, needSays, OFTEN, ruleOf, takesTime, type JobWhen, type Need } from '../botJobs';
import { flag, useStored } from '../stored';
import type { Board, StartAccount } from '../types';
import { nextTime, useRuleTimes } from '../useRuleTimes';
import { cx, Icon, Select } from './primitives';

/** The box that says what it takes care of, under the words that ask. */
export function BotAsks({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="ca-botform-ask">
      <h3>{title}</h3>
      {children}
    </section>
  );
}

export function BotCard({ children }: { children: ReactNode }) {
  return (
    <section className="ca-botform" aria-label="The bot">
      {children}
    </section>
  );
}

export function CardRow({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="ca-botform-row">
      <span>{label}</span>
      {children}
    </div>
  );
}

interface WhenFieldsProps {
  when: JobWhen;
  setWhen: (when: JobWhen) => void;
  /** It keeps watch over a project, which wakes it whatever this says. */
  watching: boolean;
  /** What's said of one that only you wake. */
  idle: string;
  /** Said under its times. */
  children?: ReactNode;
}

/** When it runs, by the words people use for it, and what that comes to. */
export function WhenFields({ when, setWhen, watching, idle, children }: WhenFieldsProps) {
  const often = watching ? OFTEN.map((o) => (o.id === 'never' ? { ...o, label: 'When something needs a look' } : o)) : OFTEN;
  return (
    <div className="ca-botform-when">
      <div className="ca-botform-times">
        <Select label="When it runs" value={when.often} options={often} onPick={(o) => setWhen({ ...when, often: o })} />
        {when.often === 'weekly' && <Select label="On which day" value={when.day} options={DAYS} onPick={(day) => setWhen({ ...when, day })} />}
        {takesTime(when.often) && <input type="time" className="ca-botform-field" aria-label="At what time" value={when.at} onChange={(e) => setWhen({ ...when, at: e.target.value })} />}
        {when.often === 'other' && <input className="ca-botform-field is-rule" aria-label="Times" value={when.rule} spellCheck={false} onChange={(e) => setWhen({ ...when, rule: e.target.value })} />}
      </div>
      <WhenSays when={when} idle={watching ? 'A session waiting on you, a pull request that’s stuck, two agents in one place.' : idle} />
      {children}
    </div>
  );
}

/** The line under its times: when it next runs, or what's wrong with them. */
function WhenSays({ when, idle }: { when: JobWhen; idle: string }) {
  const times = useRuleTimes(ruleOf(when));
  if (when.often === 'never') return <small>{idle}</small>;
  if (times?.problem) return <small className="ca-form-error">{times.problem}</small>;
  const next = times?.next[0];
  const how = when.often === 'other' ? 'Written like “mon,thu 10:30”, “every 2h” or “monthly last 17:00”.' : '';
  return <small>{[next != null && `Next: ${nextTime(next)}.`, how].filter(Boolean).join(' ') || 'While this machine is on.'}</small>;
}

/** The connectors its job needs, each there or missing for the account it starts on, or, on Auto, for
 *  the boundary Auto keeps to (`keeps`). */
export function UsesRow({ needs, board, accounts, account, keeps }: { needs?: readonly Need[]; board: Board; accounts: readonly StartAccount[]; account: string; keeps: AutoKeeps | null }) {
  const says = (needs ?? []).flatMap((n) => needSays(n, board.mcp, accounts, account, keeps) ?? []);
  if (!says.length) return null;
  return (
    <CardRow label="Uses">
      <div className="ca-botform-uses">
        {says.map((s) => (
          <p key={s.text} className={cx('ca-botform-needs', !s.ok && 'is-missing')}>
            <Icon name={s.ok ? 'check' : 'alert'} size={13} />
            {s.text}
          </p>
        ))}
      </div>
    </CardRow>
  );
}

/** The rest of its settings: put away until you open them, and then for every bot till you put them
 *  away again. */
export function AllSettings({ children }: { children: ReactNode }) {
  const [open, setOpen] = useStored('codealong.botAllSettings', flag, false);
  return (
    <details className="ca-botform-all" open={open} onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>All settings</summary>
      <div className="ca-botform-settings">{children}</div>
    </details>
  );
}
