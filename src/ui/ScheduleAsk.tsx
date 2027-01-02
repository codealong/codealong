// The shell commands an agent gave a schedule, which wait for you to allow them once
// (`Pending.schedule`, `ScheduleItem.asks`, the engine's schedules/asks.rs): what the schedule is,
// when it runs, and each command whole under what it's for. On the card of the session that asked
// (SessionApproval.tsx) and in the schedule's panel (SchedulePanel.tsx), which has its own Allow and
// Deny, as the session may be gone.

import { useState } from 'react';
import { commandStand } from '../schedules';
import type { PendingSchedule, ScheduleItem } from '../types';
import { CodeBlock } from './CopyButton';
import { Button, cx, Icon } from './primitives';

/** Each command under what it's for, which a schedule's only command of its own doesn't need said. */
export function ScheduleCommands({ ask }: { ask: PendingSchedule }) {
  const plain = ask.commands.length === 1 && ask.commands[0].says === 'Run';
  return (
    <div className="ca-schedask-commands">
      {ask.commands.map((c) => (
        <div key={c.says}>
          {!plain && <span className="ca-label">{c.says}</span>}
          <CodeBlock text={c.command} className="ca-approval-input" />
        </div>
      ))}
    </div>
  );
}

/** What the card says of the schedule over its commands: its name, when it runs, and what it does
 *  besides. */
export function ScheduleAskLine({ ask }: { ask: PendingSchedule }) {
  return (
    <p className="ca-schedask-line">
      <b>{ask.name}</b> · {[ask.when, ask.does].filter(Boolean).join(' · ')}
    </p>
  );
}

/** Where its commands run, and as whom: on the card's foot and in the panel. */
const ranAs = (ask: PendingSchedule): string => `In ${[ask.cwd, ask.machines].filter(Boolean).join(' ')}, as you, outside any sandbox. Its runs don’t ask again.`;

/** The card's own words (SessionApproval.tsx `approvalCopy`), with the device that runs it where
 *  that's another of yours. */
export const scheduleAskCopy = (ask: PendingSchedule, device?: string) => ({
  icon: 'clock' as const,
  head: device ? `Run on a schedule on ${device}` : 'Run on a schedule',
  prose: false,
  says: ranAs(ask),
  warn: false,
  denies: 'Keep the schedule off: its agent is told',
  allows: 'Let the schedule run by itself from now on',
  allowLabel: 'Allow',
  alwaysLabel: 'Always',
  allowIcon: 'check' as const,
  busy: 'Answering…',
});

/** The ask in the schedule's own panel. One you denied can still be allowed there. */
export function ScheduleAskPanel({ item, onAnswer }: { item: ScheduleItem; onAnswer: (allow: boolean) => Promise<unknown> }) {
  const [busy, setBusy] = useState(false);
  const stand = commandStand(item);
  const { asks } = item;
  if (!stand || !asks) return null;
  const these = asks.commands.length > 1 ? 'these shell commands' : 'this shell command';
  const answer = (allow: boolean) => {
    setBusy(true);
    void onAnswer(allow).finally(() => setBusy(false));
  };
  return (
    <section className={cx('ca-schedask', stand.denied && 'is-denied')} aria-label="Shell commands to allow">
      <div className="ca-schedask-head">
        <Icon name="terminal" size={14} />
        <span>{stand.denied ? `You didn’t allow ${these}, so it doesn’t run.` : `An agent gave it ${these}. It doesn’t run until you allow ${asks.commands.length > 1 ? 'them' : 'it'}.`}</span>
      </div>
      <ScheduleCommands ask={asks} />
      <div className="ca-schedask-foot">
        <span>{ranAs(asks)}</span>
        {!stand.denied && (
          <Button size="sm" disabled={busy} title="Keep it off: its agent is told" onClick={() => answer(false)}>
            Deny
          </Button>
        )}
        <Button variant="primary" size="sm" icon="check" disabled={busy} title="Let it run by itself from now on, without asking again" onClick={() => answer(true)}>
          Allow
        </Button>
      </div>
    </section>
  );
}
