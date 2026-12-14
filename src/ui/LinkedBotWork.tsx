// Remote cards deliberately omit prompts and schedules. Fetch those for the open bot only,
// and always send edits back to the owning computer.
import { useEffect, useState } from 'react';
import { botSchedules } from '../api';
import { closeBotDialog } from '../botDialog';
import { deviceOf, deviceLabel } from '../devices';
import { whenIcon } from '../schedules';
import type { Board, BotItem, DevicesView, Schedule } from '../types';
import { Button, Dialog, Icon } from './primitives';
import { ScheduleDialog } from './ScheduleDialog';

function cadence(s: Schedule) {
  const w = s.when;
  if (s.finishedAt) return 'Finished';
  if (s.paused) return 'Paused';
  if (w.kind === 'time') return w.rule;
  if (w.kind === 'watch') return `Every ${w.every}`;
  if (w.kind === 'event') return w.event.replaceAll('-', ' ');
  return 'When fired';
}

export function LinkedBotWork({ bot, board, devices, now }: { bot: BotItem; board: Board; devices: DevicesView | null; now: number }) {
  const [list, setList] = useState<Schedule[] | null>(null);
  const [error, setError] = useState('');
  const [edit, setEdit] = useState<Schedule | null>(null);
  const [filter, setFilter] = useState('');
  const [revision, refresh] = useState(0);
  const home = deviceOf(devices, bot.id);
  const name = home ? deviceLabel(home.name) : 'its home machine';
  useEffect(() => {
    let live = true;
    setError('');
    botSchedules(bot.id).then(
      (items) => { if (live) setList(items); },
      (e: unknown) => { if (live) setError(String(e)); },
    );
    return () => { live = false; };
  }, [bot.id, revision, home?.online]);
  if (edit) {
    return <ScheduleDialog schedule={edit} board={board} devices={devices} now={now} onClose={() => setEdit(null)} onSaved={() => {}} linked={{
      name: `${bot.name} on ${name}`,
      save: async (schedule) => { setList(await botSchedules(bot.id, schedule)); },
    }} />;
  }
  const matches = list?.filter((s) => s.name.toLowerCase().includes(filter.trim().toLowerCase()));
  return (
    <Dialog
      title={`${bot.name} schedules`} className="ca-scheddlg"
      lede={`These run on ${name}. Open a schedule to edit it there.`}
      onClose={closeBotDialog}
      foot={<Button size="sm" variant="ghost" onClick={closeBotDialog}>Done</Button>}
    >
      <div className="ca-dialog-body ca-scheddlg-body">
        {error ? <div className="ca-field"><span role="alert" className="ca-form-error">{error}</span><Button size="sm" variant="ghost" onClick={() => refresh((n) => n + 1)}>Try again</Button></div> :
          !list ? <div role="status">Loading schedules…</div> :
          list.length === 0 ? <div>No schedules wake this bot.</div> :
          <>
            <label className="ca-field"><input aria-label="Find schedule" placeholder="Find schedule" value={filter} onChange={(e) => setFilter(e.target.value)} /></label>
            <section className="ca-botwakes">
              {matches?.length === 0 && <p className="ca-schedinsp-note">No schedules match.</p>}
              {matches?.map((s) => <button key={s.id} type="button" className="ca-sessinsp-kin ca-botface-trigger" onClick={() => setEdit(s)}>
                <Icon name={s.paused ? 'player-pause' : whenIcon(s.when)} size={12} />
                <span className="ca-sessinsp-kin-title">{s.name}</span>
                <span className="ca-sessinsp-kin-state">{cadence(s)}</span>
                <Icon name="chevron-right" size={12} />
              </button>)}
            </section>
          </>}
      </div>
    </Dialog>
  );
}
