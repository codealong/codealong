// A schedule's panel, beside the Schedules view's list: in its head (PanelHead.tsx) its name, the
// switch that turns it on and off, when it runs next, and Run now and Edit, as what's commonly done
// to a session, a PR or a todo is in theirs, its Next staying dimmed: schedules don't wait on you.
// Under it, when it runs, the sessions its runs started or sent to, a line each (as
// a PR's or a todo's panel has theirs), what it does and what it's told, which of your machines runs it next, how its
// watch's last look went, the session it keeps going, and its latest runs (ScheduleRuns.tsx).
// Its menu (menus.ts `scheduleMenu`) has those and the rest.

import { useState, type ReactNode } from 'react';
import { scheduleSessions } from '../boardLists';
import { absolute, ago, agoPhrase, tildePath } from '../format';
import { HARNESS_APP, HARNESS_WORD } from '../harness';
import type { Placed } from '../lanes';
import { commandStand, nextWords, scheduleLane, scheduleMark, unreadKey, unreadName, whenIcon, type ScheduleMark } from '../schedules';
import type { BotItem, HarnessSchedule, Lane, ScheduleItem, Session, UnreadSchedule } from '../types';
import { DeleteUnreadDialog } from './DeleteUnreadDialog';
import { LaneName } from './LaneName';
import { PanelSessions, type PlaceActs } from './PanelSession';
import { prPlaces } from './PrsView';
import { Icon, SessionEmblem, SessionGlyph, cx, headerMenu } from './primitives';
import { ScheduleAskPanel } from './ScheduleAsk';
import { ScheduleRuns } from './ScheduleRuns';
import type { StripAction } from './Hotkey';
import { QueueStrip } from './SessionPanel';
import { NOWHERE } from '../viewQueue';

/** A schedule's panel's head (PanelHead.tsx): its name, when it runs next under it, and its Next
 *  dimmed, there being no order to go through. */
function ScheduleHead({ buttons, next, mark, name, after, onMenu }: { buttons: StripAction[]; next: string; mark: ReactNode; name: string; after?: ReactNode; onMenu?: SchedulePanelProps['onMenu'] }) {
  return (
    <QueueStrip
      hotkeys={{ nowhere: NOWHERE.schedules }}
      buttons={buttons}
      of="this schedule"
      say={next}
      head={{
        mark,
        name: (
          <>
            <h3 className="ca-schedinsp-name" title={name}>
              {name}
            </h3>
            {after}
          </>
        ),
        onMenu,
        menuTitle: 'Run, pause, change or delete it',
      }}
    />
  );
}

/** A session and its worktree by key, where the board has it. */
type SessionOf = (key: string) => { lane: Lane; session: Session } | null;

export interface SchedulePanelProps {
  item: ScheduleItem | null;
  now: number;
  /** Where each session is, archived ones too (useBoardLists.ts `allHomes`): the ones it names,
   *  and the sessions its runs started or sent to (boardLists.ts `scheduleSessions`). */
  homes: ReadonlyMap<string, Placed>;
  /** What those sessions and their worktrees do (MainPanel.tsx), as in a PR's or a todo's panel. */
  places: PlaceActs;
  onShowSession: (lane: Lane, session: Session) => void;
  /** A bot by its id, for a schedule that wakes one (bots.ts). */
  botOf?: (id: string) => BotItem | undefined;
  onRun: () => void;
  onPause: (paused: boolean) => void;
  onEdit: () => void;
  onMenu: (at?: { x: number; y: number }) => void;
  /** Allows the shell commands an agent gave it, or doesn't (ScheduleAsk.tsx). */
  onAnswer: (allow: boolean) => Promise<unknown>;
}

/** What a schedule does besides start or send, in a sentence each. */
function settingsWords(s: ScheduleItem): string[] {
  const out: string[] = [];
  const r = s.run;
  if (r.to === 'command') {
    const folder = (s.runsIn ?? r.folder).trim();
    out.push(folder ? `Runs in ${tildePath(folder)} through your login shell.` : 'Runs in your home folder through your login shell.');
  } else if (r.to === 'bot') {
    out.push('While the bot is at work or waits on you, this waits, and goes with its next message.');
    out.push('With no session, it starts one for the bot, from its standing prompt and notes.');
    out.push('Where it works, on what account, and what it may do are the bot’s.');
  } else if (r.to !== 'session') {
    const on = [r.account.trim() || 'Auto', r.model, r.effort].filter(Boolean).join(', ');
    out.push(`On ${on}, ${r.place ? `in ${r.place.replace('-', ' ')}` : 'out of sight'}${r.worktree ? ', in a new worktree each time' : ''}.`);
  }
  if (r.to === 'thread' && r.freshAfter.trim()) out.push(`A new session once its session is ${r.freshAfter.trim()} old.`);
  if (r.to === 'session') out.push('If it’s Done or Archived, the run wakes it and brings it back to Your turn. If that session is gone, a new one starts in its place, told where its conversation is.');
  if (s.once) out.push('Stops after its first run. Run now doesn’t count.');
  if (r.to !== 'command' && r.to !== 'bot' && s.quiet) out.push('Its sessions are quiet: they wait on you only when they need you.');
  if (r.to !== 'command' && r.to !== 'bot' && s.notes) out.push('Each run reads and adds to its notes.');
  // One on spare usage has no times to miss, and holds an account's run for the last one to end
  // rather than skip it, as its room is there until the reset (schedules/spare.rs `due`).
  const spare = s.when.kind === 'spare';
  if (r.to === 'new') out.push(s.overlap === 'allow' ? 'Starts another while the last run still works.' : spare ? 'While the last run still works or waits on you, the next waits for it.' : 'Skips a run while the last one still works or waits on you.');
  if (!spare) out.push(s.catchUp === 'once' ? 'A time missed while the machine slept or Codealong was closed runs once when it’s back.' : 'A time missed while the machine slept or Codealong was closed is skipped.');
  if (s.perDay) out.push(`At most ${s.perDay} run${s.perDay === 1 ? '' : 's'} a day.`);
  return out;
}

/** When it runs, on the header's first line, which otherwise holds only an icon and a tag. Long
 *  words (a watch's command) are cut there; the whole on hover. When next is the head's. */
function WhenLine({ words }: { words: string }) {
  return (
    <span className="ca-schedinsp-when" title={words}>
      {words}
    </span>
  );
}

/** Whether it runs, after its name: a switch, and beside it what it says,
 *  in place of the tag a finished one, or a harness's, has. On, it runs at its times; off, nothing
 *  runs it until it's turned back on. One on that can't run says so, and the panel why. */
function OnSwitch({ paused, problem, onPause }: { paused: boolean; problem: boolean; onPause: (paused: boolean) => void }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={!paused}
      className={cx('ca-schedinsp-switch', problem && !paused && 'is-problem')}
      title={paused ? 'Turn it on: it runs again from its next time' : 'Turn it off: its times don’t run it until you turn it back on'}
      onClick={() => onPause(!paused)}
    >
      <span>{paused ? 'Paused' : problem ? 'Can’t run' : 'Active'}</span>
      <span className={cx('ca-switch', 'is-lg', !paused && 'is-on')} aria-hidden="true" />
    </button>
  );
}

/** What's after a schedule's name: its switch, or that it's finished. One whose shell commands wait
 *  for you has neither, as no switch would have it run: the line under its name says so. */
function ScheduleState({ item: s, onPause }: { item: ScheduleItem; onPause: (paused: boolean) => void }) {
  if (s.finished != null) return <span className="ca-tag">Finished</span>;
  if (commandStand(s)) return null;
  return <OnSwitch paused={s.paused} problem={!!s.problem} onPause={onPause} />;
}

/** A schedule a harness keeps, beside the list: what it is and where, when it runs, what keeps it
 *  going, what it's told, and the way to it where it lives. Read only: it's changed there. */
export function HarnessSchedulePanel({ item: h, now, sessionOf, onShowSession, onOpen }: { item: HarnessSchedule; now: number; sessionOf: SessionOf; onShowSession: SchedulePanelProps['onShowSession']; onOpen: () => void }) {
  const session = h.session ? sessionOf(h.session) : null;
  const next = nextWords({ paused: h.paused, nextAt: h.nextAt, when: { kind: 'time', rule: '' }, problem: h.problem }, now, 'strip');
  return (
    <aside className="ca-insp ca-schedinsp" aria-label="Schedule details">
      <ScheduleHead
        mark={session?.session.emblem ? <SessionEmblem emblem={session.session.emblem} of={session.session.key} size={20} /> : <Icon name="clock" size={16} />}
        name={h.name}
        next={next}
        buttons={[{ label: h.link ? `Open in ${HARNESS_APP[h.harness]}` : 'Open its session', inHead: 'main', title: h.link ? `Open it in ${HARNESS_APP[h.harness]}` : session ? 'Open its session where it runs' : 'Its session isn’t on the board', run: h.link || session ? onOpen : undefined }]}
      />
      <div className="ca-insp-body">
      <header>
        <div className="ca-insp-title">
          <WhenLine words={h.whenWords} />
          <span className="ca-tag">{h.problem ? 'Can’t run' : h.paused ? 'Paused' : 'Active'}</span>
        </div>
        <div className="ca-schedinsp-meta">
          <span>
            {HARNESS_WORD[h.harness]} {h.kind.toLowerCase()}, on {h.account}
          </span>
        </div>
      </header>
      {h.problem && (
        <div className="ca-schedproblem" role="alert">
          <Icon name="alert" size={14} />
          <span>{h.problem}</span>
        </div>
      )}
      <p className="ca-schedinsp-note">{HARNESS_WORD[h.harness]} keeps it, not Codealong: it’s listed here, and changed where it lives.</p>
      {h.lasts && <p className="ca-schedinsp-note">{h.lasts}</p>}
      <section className="ca-insp-sec">
        <h4 className="ca-label">Does</h4>
        {session ? (
          <button type="button" className="ca-sessinsp-kin" title={`Show “${session.session.title}”`} onClick={() => onShowSession(session.lane, session.session)}>
            <span className="ca-sessinsp-kin-phrase">{h.kind === 'Automation' ? 'Started' : 'Wakes'}</span>
            <SessionGlyph s={session.session} size={11} />
            <span className="ca-sessinsp-kin-title">{session.session.title}</span>
          </button>
        ) : h.kind === 'Automation' ? (
          <p className="ca-schedinsp-line">Starts a new thread each run{h.folders?.length ? ` in ${h.folders.map(tildePath).join(', ')}` : ''}.</p>
        ) : (
          // One whose session is gone says so above.
          !h.problem && <p className="ca-schedinsp-line">Its session isn’t on the board.</p>
        )}
        {h.prompt && <div className="ca-schedinsp-prompt">{h.prompt}</div>}
      </section>
      </div>
    </aside>
  );
}

/** One in schedules.json this version can't read (schedules/unread.rs), beside the list: why, that
 *  it's kept as it is and doesn't run, and deleting it, once you've said so (DeleteUnreadDialog.tsx),
 *  the one change made to it, which takes its id: one whose id doesn't read is deleted by editing
 *  the file. `onDeleted` says what went. */
export function UnreadSchedulePanel({ item: u, botName, onDeleted }: { item: UnreadSchedule; botName?: (id: string) => string | null; onDeleted: (said: string) => void }) {
  // The one Delete asks about, by its key: another picked meanwhile isn't asked about.
  const [asking, setAsking] = useState<string | null>(null);
  const bot = u.bot ? (botName?.(u.bot) ?? u.bot) : null;
  return (
    <aside className="ca-insp ca-schedinsp" aria-label="Schedule details">
      <ScheduleHead mark={<Icon name="alert" size={16} />} name={unreadName(u)} next="Not run by this version" buttons={[{ label: 'Delete', headIcon: 'trash', title: u.id ? 'Delete it from schedules.json' : 'Its id doesn’t read: delete it by editing schedules.json', run: u.id ? () => setAsking(unreadKey(u)) : undefined }]} />
      <div className="ca-insp-body">
        {u.id && u.name && (
          <header className="ca-schedinsp-meta">
            <span>{u.id}</span>
          </header>
        )}
        <div className="ca-schedproblem" role="alert">
          <Icon name="alert" size={14} />
          <span>{u.why}</span>
        </div>
        <p className="ca-schedinsp-note">This version of Codealong can’t read it, so it doesn’t run it. It keeps it in schedules.json as it is, with what’s noted of its runs, and runs your other schedules. A version that reads it runs it again.</p>
        {bot && <p className="ca-schedinsp-line">It wakes {bot}.</p>}
        {!u.id && <p className="ca-schedinsp-note">Its id doesn’t read either, so it’s deleted by editing schedules.json, where it’s entry {u.entry}.</p>}
      </div>
      {u.id && asking === unreadKey(u) && (
        <DeleteUnreadDialog
          id={u.id}
          item={u}
          onClose={() => setAsking(null)}
          onDone={(said) => {
            setAsking(null);
            onDeleted(said);
          }}
        />
      )}
    </aside>
  );
}

/** What a schedule that starts its own sessions does with them, in a sentence; a bot's are its bot's
 *  (`WakesBot`). */
function startsWords(to: ScheduleItem['run']['to']) {
  if (to === 'bot') return null;
  const words = to === 'thread' ? 'Keeps one session going: the first run starts it, and the rest are sent to it. Once it’s archived (Mark as done), the next run starts a new one.' : 'Starts a new session each time.';
  return <p className="ca-schedinsp-line">{words}</p>;
}

/** The bot a schedule wakes (`To::Bot`), a click from its session: how it stands now. */
function WakesBot({ bot, sessionOf, onShowSession }: { bot: BotItem | undefined; sessionOf: SessionOf; onShowSession: SchedulePanelProps['onShowSession'] }) {
  if (!bot) return <p className="ca-schedinsp-line">Wakes a bot that’s gone.</p>;
  const home = bot.session ? sessionOf(bot.session) : null;
  const stands = bot.archivedAt != null ? 'archived' : bot.paused ? 'paused' : bot.session ? `session ${bot.n}` : 'no session';
  return (
    <>
      <p className="ca-schedinsp-line">Wakes a bot, with this:</p>
      <button type="button" className="ca-sessinsp-kin is-parent" title={`The bot ${bot.name}${home ? ': show its session' : ''}`} disabled={!home} onClick={() => home && onShowSession(home.lane, home.session)}>
        <span className="ca-sessinsp-kin-phrase">Bot</span>
        <Icon name="robot" size={11} />
        {bot.face && <SessionEmblem emblem={bot.face} of={bot.id} size={12} />}
        <span className="ca-sessinsp-kin-title">{bot.name}</span>
        <span className="ca-sessinsp-kin-age">{stands}</span>
      </button>
    </>
  );
}

/** The sessions its runs started or sent to, and the ones those started (boardLists.ts
 *  `scheduleSessions`), a line each: the latest run's and any at work or waiting on you, the rest
 *  under Show N finished. `home` is the worktree it runs in, which the header's line says. */
function ScheduleSessions({ item, homes, places, home, now }: { item: ScheduleItem; homes: ReadonlyMap<string, Placed>; places: PlaceActs; home: Lane | undefined; now: number }) {
  const { rows } = scheduleSessions(item, homes, true);
  const listed = new Set(scheduleSessions(item, homes, false).rows.map((p) => p.session.key));
  return <PanelSessions {...places} places={prPlaces([], rows)} label="Its sessions" now={now} home={home?.id} keeps={(key) => listed.has(key)} />;
}

/** What marks a schedule in its panel's head (schedules.ts `scheduleMark`): the emblem of what it
 *  wakes, its kind's icon (terminal for a command, robot for a bot without a face), else when it runs. */
function ScheduleHeadMark({ mark, when }: { mark: ScheduleMark | null; when: ScheduleItem['when'] }) {
  if (mark?.kind === 'emblem') return <SessionEmblem emblem={mark.emblem} of={mark.of} size={20} />;
  if (mark?.kind === 'icon') return <Icon name={mark.icon} size={16} title={mark.title} />;
  return <Icon name={whenIcon(when)} size={16} />;
}

export function SchedulePanel({ item, now, homes, places, onShowSession, botOf, onRun, onPause, onEdit, onMenu, onAnswer }: SchedulePanelProps) {
  if (!item) {
    return (
      <aside className="ca-insp ca-insp--empty" aria-label="Schedule details">
        Select a schedule to see when it runs and how its runs went.
      </aside>
    );
  }
  const s = item;
  const sessionOf: SessionOf = (key) => homes.get(key) ?? null;
  const maker = s.createdBy ? sessionOf(s.createdBy) : null;
  const thread = s.thread ? sessionOf(s.thread) : null;
  const target = s.run.to === 'session' ? (thread ?? sessionOf(s.run.session)) : null;
  const bot = s.run.to === 'bot' ? botOf?.(s.run.bot ?? '') : undefined;
  const archived = bot?.archivedAt != null;
  // The worktree it runs in, where a session of its is there to say it.
  const home = scheduleLane(s, scheduleSessions(s, homes, true).rows.map((p) => p.lane), bot && [bot]) ?? undefined;
  const next = archived ? 'Skipped while the bot is archived' : nextWords(s, now, 'strip');
  const sessionButton = (found: { lane: Lane; session: Session }, phrase: string) => (
    <button type="button" className="ca-sessinsp-kin" title={`Show “${found.session.title}”`} onClick={() => onShowSession(found.lane, found.session)}>
      <span className="ca-sessinsp-kin-phrase">{phrase}</span>
      <SessionGlyph s={found.session} size={11} />
      <span className="ca-sessinsp-kin-title">{found.session.title}</span>
    </button>
  );
  return (
    <aside className="ca-insp ca-schedinsp" aria-label="Schedule details">
      <ScheduleHead
        mark={<ScheduleHeadMark mark={scheduleMark(s, { botOf })} when={s.when} />}
        name={s.name}
        next={next}
        after={<ScheduleState item={s} onPause={onPause} />}
        onMenu={onMenu}
        buttons={[
          { label: 'Run now', headIcon: 'player-play', inHead: 'main', title: archived ? 'Restore the bot to run this schedule' : (commandStand(s)?.title ?? 'Run it now, as its time coming would'), run: archived || s.commandAsk ? undefined : onRun },
          { label: 'Edit', headIcon: 'pencil', title: 'Change when it runs and what it does', run: onEdit },
        ]}
      />
      <div className="ca-insp-body">
      <header onContextMenu={headerMenu(() => onMenu())}>
        <div className="ca-insp-title">
          <Icon name={whenIcon(s.when)} size={14} />
          <WhenLine words={s.whenWords} />
        </div>
        <div className="ca-schedinsp-meta">
          {home && (
            <>
              <LaneName lane={home} onShow={() => places.onShowLane(home)} onMenu={() => places.onLaneMenu(home)} />
              <span aria-hidden="true">·</span>
            </>
          )}
          <span title={absolute(s.createdAt)}>Added {agoPhrase(s.createdAt, now)}</span>
          {maker ? <span>by an agent, “{maker.session.title}”</span> : s.createdBy ? <span>by an agent</span> : null}
        </div>
        <ScheduleSessions key={s.id} item={s} homes={homes} places={places} home={home} now={now} />
      </header>
      {s.problem && (
        <div className="ca-schedproblem" role="alert">
          <Icon name="alert" size={14} />
          <span>{s.problem}</span>
        </div>
      )}
      <ScheduleAskPanel key={s.commandAsk?.id} item={s} onAnswer={onAnswer} />
      {s.finished != null && (
        <p className="ca-schedinsp-note" title={absolute(s.finished)}>
          Finished {agoPhrase(s.finished, now)}: {s.once ? 'it ran once, as it was set to.' : 'its times are over.'} Only Run now runs it, unless you change when it runs.
        </p>
      )}
      {s.createdBy && <p className="ca-schedinsp-note">An agent made it, so what it sends goes as Codealong’s, not as yours, and the sessions it starts are that agent’s.</p>}

      {/* The header says when; this is what more there is to it, but for commands that wait for you,
          which are above. */}
      {(s.when.kind === 'fired' || (!s.asks && (s.when.kind === 'watch' || s.onlyIf.trim()))) && (
        <section className="ca-insp-sec">
          <h4 className="ca-label">When</h4>
          {s.when.kind === 'watch' && <code className="ca-schedinsp-code">{s.when.command}</code>}
          {s.when.kind === 'watch' && s.check && (
            <p className={cx('ca-schedinsp-check', !s.check.ok && 'is-failing')} title={absolute(s.check.at)}>
              {s.check.ok ? 'Last look' : s.check.failures > 1 ? `Its last ${s.check.failures} looks failed` : 'Its last look failed'} {agoPhrase(s.check.at, now)}: {s.check.said}
            </p>
          )}
          {s.when.kind === 'fired' && (
            <p className="ca-schedinsp-note">
              Run it from a script with <code>codealong schedule fire</code>; <code>codealong schedule fire --help</code> says how.
            </p>
          )}
          {!s.asks && s.onlyIf.trim() && (
            <>
              <p className="ca-schedinsp-note">Only when this succeeds and prints something:</p>
              <code className="ca-schedinsp-code">{s.onlyIf}</code>
            </>
          )}
        </section>
      )}

      {s.runsOnWords && (
        <section className="ca-insp-sec">
          <h4 className="ca-label">Runs on</h4>
          <p className="ca-schedinsp-line">
            {s.runsOn?.kind === 'every' ? 'Every one of your machines, each on its own' : 'One of your machines each time'}
            {s.runsOn?.kind === 'one' && <span className="ca-schedinsp-next"> · {s.runsOnWords}</span>}
          </p>
          {s.here && <p className="ca-schedinsp-note">Not on this machine: {s.here}</p>}
          {s.runsIn && <p className="ca-schedinsp-note">Here it runs in this machine’s checkout of its repo, {tildePath(s.runsIn)}.</p>}
        </section>
      )}

      <section className="ca-insp-sec">
        <h4 className="ca-label">Does</h4>
        {s.run.to === 'command' ? (
          <p className="ca-schedinsp-line">Runs a shell command, with no agent session.</p>
        ) : s.run.to === 'session' ? (
          target ? sessionButton(target, 'Sends to') : <p className="ca-schedinsp-line">Sends to a session that’s no longer on the board, so its next run starts a new one in its place.</p>
        ) : (
          startsWords(s.run.to)
        )}
        {s.run.to === 'bot' && <WakesBot bot={bot} sessionOf={sessionOf} onShowSession={onShowSession} />}
        {s.run.to !== 'session' && thread && sessionButton(thread, 'Its session')}
        <ul className="ca-schedinsp-settings">
          {settingsWords(s).map((w) => (
            <li key={w}>{w}</li>
          ))}
        </ul>
        {s.run.to === 'command' ? !s.asks && <code className="ca-schedinsp-code">{s.run.command}</code> : <div className="ca-schedinsp-prompt">{s.run.prompt}</div>}
      </section>

      {s.queued && (
        <section className="ca-insp-sec">
          <h4 className="ca-label">Waiting</h4>
          <p className="ca-schedinsp-line">
            Since {ago(s.queued.at, now)} ago, for its session’s turn to end: {s.queued.why.join('; ')}.
          </p>
        </section>
      )}

      <ScheduleRuns key={s.id} runs={s.runs} asked={s.asked} now={now} sessionOf={sessionOf} onShowSession={onShowSession} />
      </div>
    </aside>
  );
}
