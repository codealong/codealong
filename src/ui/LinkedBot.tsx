// A bot on another of your machines, in Bot settings (BotDialog.tsx `linked`), the page a bot
// here gets. A linked bot's card leaves out its standing prompt and schedules (peerfeed.rs
// `bot_cards`), so its settings are read from its machine as the dialog opens, and Save sends them
// back there (bots/home.rs `edit_bot` says what may change from here). It starts in that machine's
// worktrees, as its feed has them, and on its accounts, as it says it has them. Drawing its
// picture and moving it stay on that machine. Its work is the schedules that wake it,
// each opened over the page and saved there (ScheduleDialog's `linked`). A machine from
// before linked settings says to update it there (`proto::BOT_SETTINGS`), and still offers the
// schedules.

import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { botSchedules, botSettings } from '../api';
import { closeBotDialog, leaveBotPage } from '../botDialog';
import { deviceLabel, deviceOf, shortOf } from '../devices';
import { whenIcon } from '../schedules';
import { useDeviceAutoPicks, useDeviceStartAccounts, useDeviceStartGroups } from '../startAccounts';
import type { AutoPick, Board, Bot, BotItem, DevicesView, Lane, RoutingGroup, Schedule, StartAccount, Usage } from '../types';
import { BotDialog, botPageOf, type BotPagePlace } from './BotDialog';
import type { BotPause } from './BotFace';
import { Button, Dialog, Icon } from './primitives';
import { ScheduleDialog } from './ScheduleDialog';

/** What Bot settings has from a bot's own machine in place of this one's (BotDialog.tsx). */
export interface LinkedSettings {
  /** The machine it lives on, by name. */
  machine: string;
  /** That, said under the page's title. */
  lede: string;
  /** The accounts and routing groups it can start on there. */
  accounts: StartAccount[];
  groups: RoutingGroup[];
  /** Whom Auto would start there now. */
  autoPicks: AutoPick[];
  /** That machine's worktrees it can start in. */
  lanes: Lane[];
  usage: Usage[];
  /** Where its helpers can run, said from there. */
  helpers: { id: string; label: string }[];
  /** Saves it there. */
  save: (bot: Bot) => Promise<unknown>;
  /** Its work: the schedules that wake it, under Pause its schedules. */
  work: (pause: BotPause) => ReactNode;
  /** One of those schedules, open over the page; none when none is. */
  over: ReactNode;
}

function cadence(s: Schedule) {
  const w = s.when;
  if (s.finishedAt) return 'Finished';
  if (s.paused) return 'Paused';
  if (w.kind === 'time') return w.rule;
  if (w.kind === 'watch') return `Every ${w.every}`;
  if (w.kind === 'event') return w.event.replaceAll('-', ' ');
  return 'When fired';
}

/** Where a linked bot's helpers can run, said from its machine: there, wherever there's room, or
 *  this machine; one picked there for another machine stays as it is. */
function helpersFrom(machine: string, devices: DevicesView | null, current: string | null | undefined) {
  const options = [
    { id: '', label: `Helpers on ${machine}` },
    { id: 'auto', label: 'Helpers on any available machine' },
  ];
  if (devices) options.push({ id: devices.me.key, label: `Helpers on ${deviceLabel(devices.me.name)}` });
  if (current && !options.some((o) => o.id === current)) {
    const known = devices?.devices.find((d) => d.key === current);
    options.push({ id: current, label: `Helpers on ${known ? deviceLabel(known.name) : current.slice(0, 10)}` });
  }
  return options;
}

/** Bot settings for a bot whose id says it's on another machine (`@<short>:<id>`). */
export function LinkedBotDialog({ page, bot, board, devices, now }: { page: BotPagePlace; bot: BotItem; board: Board; devices: DevicesView | null; now: number }) {
  const home = deviceOf(devices, bot.id);
  const short = home?.short ?? shortOf(bot.id);
  const machine = home ? deviceLabel(home.name) : 'its home machine';
  const [loaded, setLoaded] = useState<Bot | null>(null);
  const [error, setError] = useState('');
  const [revision, refresh] = useState(0);
  const [wake, setWake] = useState<Schedule | null>(null);
  // Counts the schedules saved here, so the list under the editor is read again.
  const [wakesSaved, setWakesSaved] = useState(0);
  useEffect(() => {
    let live = true;
    setError('');
    botSettings(bot.id).then(
      (b) => live && setLoaded(b),
      (e: unknown) => live && setError(String(e)),
    );
    return () => {
      live = false;
    };
  }, [bot.id, revision, home?.online]);
  const accounts = useDeviceStartAccounts(short, !!loaded);
  const groups = useDeviceStartGroups(short, !!loaded);
  const autoPicks = useDeviceAutoPicks(short, !!loaded);
  const lanes = useMemo(() => (devices?.lanes ?? []).filter((l) => l.device?.short === short && !l.hidden && !l.startsChats && l.path), [devices?.lanes, short]);
  const work = (pause?: BotPause) => <LinkedWakes bot={bot} machine={machine} online={home?.online} pause={pause} saved={wakesSaved} onOpen={setWake} />;
  const over = wake && (
    <ScheduleDialog
      schedule={wake}
      board={board}
      devices={devices}
      now={now}
      onClose={() => setWake(null)}
      onSaved={() => setWakesSaved((n) => n + 1)}
      linked={{ name: `${bot.name} on ${machine}`, save: (s) => botSchedules(bot.id, s).then(() => {}) }}
    />
  );
  if (loaded) {
    const linked: LinkedSettings = {
      machine,
      lede: `Lives on ${machine}, where what you save here goes. Draw its picture or move it there.`,
      accounts,
      groups,
      autoPicks,
      lanes,
      usage: home?.usage ?? [],
      helpers: helpersFrom(machine, devices, loaded.helperDevice),
      save: (b) => botSettings(bot.id, b),
      work,
      over,
    };
    return <BotDialog page={page} bot={{ ...bot, ...loaded, id: bot.id }} board={board} devices={devices} now={now} linked={linked} />;
  }
  return (
    <>
    <Dialog page={botPageOf(page)} title="Bot settings" className="ca-scheddlg ca-botdlg" lede={`${bot.name} lives on ${machine}.`} onClose={leaveBotPage} foot={<Button size="sm" variant="ghost" onClick={closeBotDialog}>Close</Button>}>
      <div className="ca-dialog-body ca-scheddlg-body">
        {error ? (
          <>
            <div className="ca-scheddlg-row">
              <span role="alert" className="ca-form-error">{error}</span>
              <Button size="sm" variant="ghost" onClick={() => refresh((n) => n + 1)}>Try again</Button>
            </div>
            <div className="ca-botface">{work()}</div>
          </>
        ) : (
          <div role="status">Reading its settings from {machine}…</div>
        )}
      </div>
    </Dialog>
    {over}
    </>
  );
}

/** The schedules that wake a linked bot, as its machine has them, each opened to change it there,
 *  drawn as Its work's Woken by is for a bot here (BotFace.tsx `BotWork`), with Pause its
 *  schedules where its settings can be saved. */
function LinkedWakes({ bot, machine, online, pause, saved, onOpen }: { bot: BotItem; machine: string; online: boolean | undefined; pause?: BotPause; saved: number; onOpen: (s: Schedule) => void }) {
  const [list, setList] = useState<Schedule[] | null>(null);
  const [error, setError] = useState('');
  const [filter, setFilter] = useState('');
  const [revision, refresh] = useState(0);
  useEffect(() => {
    let live = true;
    setError('');
    botSchedules(bot.id).then(
      (items) => live && setList(items),
      (e: unknown) => live && setError(String(e)),
    );
    return () => {
      live = false;
    };
  }, [bot.id, revision, online, saved]);
  // The ones that go on running first, then the finished, as a bot here lists them (BotFace.tsx).
  const matches = list?.filter((s) => s.name.toLowerCase().includes(filter.trim().toLowerCase())).sort((a, b) => Number(a.finishedAt != null) - Number(b.finishedAt != null));
  return (
    <section className="ca-insp-sec" aria-label="Schedules that wake it">
      <h4 className="ca-label ca-botface-head">
        <span>Woken by</span>
        {pause && (
          <button type="button" className="ca-linkbtn ca-botface-act" onClick={() => pause.onPause(!pause.paused)}>
            {pause.paused ? 'Resume its schedules' : 'Pause its schedules'}
          </button>
        )}
      </h4>
      {pause?.paused && (
        <p className="ca-schedinsp-note">
          {pause.saved ? 'Its schedules are paused: each run is skipped.' : 'Its schedules are paused once you save: each run is skipped.'} What you and other sessions write, its helpers’ reports and Run now still reach it.
        </p>
      )}
      {pause && !pause.paused && !pause.saved && <p className="ca-schedinsp-note">Its schedules wake it again once you save.</p>}
      <p className="ca-schedinsp-note">These run on {machine}. Open one to change it there.</p>
      {error ? (
        <div className="ca-scheddlg-row">
          <span role="alert" className="ca-form-error">{error}</span>
          <Button size="sm" variant="ghost" onClick={() => refresh((n) => n + 1)}>Try again</Button>
        </div>
      ) : !list ? (
        <div role="status">Reading its schedules…</div>
      ) : list.length === 0 ? (
        <p className="ca-schedinsp-note">No schedules wake it.</p>
      ) : (
        <>
          <label className="ca-field ca-botface-find">
            <input
              aria-label="Find schedule"
              placeholder="Find schedule"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              // Return finds, and doesn't save the bot: the list is inside Bot settings' form.
              onKeyDown={(e) => e.key === 'Enter' && e.preventDefault()}
            />
          </label>
          {matches?.length === 0 && <p className="ca-schedinsp-note">No schedules match.</p>}
          {matches?.map((s) => (
            <button key={s.id} type="button" className="ca-sessinsp-kin ca-botface-trigger" title={`${s.name}: ${cadence(s)}. Open it to change it on ${machine}.`} onClick={() => onOpen(s)}>
              <Icon name={s.finishedAt != null ? 'check' : s.paused || pause?.paused ? 'player-pause' : whenIcon(s.when)} size={11} />
              <span className="ca-sessinsp-kin-title">{s.name}</span>
              <span className="ca-sessinsp-kin-age">{cadence(s)}</span>
            </button>
          ))}
        </>
      )}
    </section>
  );
}
