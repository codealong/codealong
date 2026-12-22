// A schedule's panel, beside the Schedules view's list: when it runs next (at the start of the
// strip over it), when it runs (on the header's first line, beside its icon) and the switch that
// turns it on and off at that line's end, the sessions its runs started or sent to (as a PR's or a
// todo's panel has theirs: chips under its header, or with its details open, under their
// worktrees), what it does and what it's told, which of your machines runs it next, how its
// watch's last look went, the session it keeps going, and its latest runs (ScheduleRuns.tsx). Run now and Edit are on the strip over it, as what's commonly done to a
// session, a PR or a todo is over theirs (SessionPanel.tsx `QueueStrip`), whose Next stays dimmed:
// schedules don't wait on you. Its menu (menus.ts `scheduleMenu`) has those and the rest.

import { useState } from 'react';
import { scheduleSessions } from '../boardLists';
import { absolute, ago, agoPhrase, tildePath } from '../format';
import { HARNESS_APP, HARNESS_WORD } from '../harness';
import type { Placed } from '../lanes';
import { nextWords, unreadKey, unreadName, whenIcon } from '../schedules';
import type { BotItem, HarnessSchedule, Lane, ScheduleItem, Session, UnreadSchedule } from '../types';
import { DeleteUnreadDialog } from './DeleteUnreadDialog';
import { DetailsButton, PanelPlaces, useDetailsOpen, type PlaceActs } from './PanelSession';
import { prPlaces } from './PrsView';
import { Button, Icon, SessionEmblem, SessionGlyph, cx, headerMenu } from './primitives';
import { ScheduleRuns } from './ScheduleRuns';
import { QueueStrip, type StripAction } from './SessionPanel';
import { NOWHERE } from '../viewQueue';

/** The strip over a schedule's panel: when it runs next at its start, and its Next dimmed, there
 *  being no order to go through. */
function ScheduleStrip({ buttons, of, next }: { buttons: StripAction[]; of: string; next: string }) {
  return <QueueStrip hotkeys={{ nowhere: NOWHERE.schedules }} buttons={buttons} of={of} say={next} />;
}

/** A session and its worktree by key, where the board has it. */
type SessionOf = (key: string) => { lane: Lane; session: Session } | null;

/** Whether a schedule's sessions show their details, for every schedule, as you left them. */
const SESSIONS_KEY = 'codealong.scheduleSessionsOpen';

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
  if (r.to === 'session') out.push('If that session is gone, a new one starts in its place, told where its conversation is.');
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
 *  words (a watch's command) are cut there; the whole on hover. When next is the strip's. */
function WhenLine({ words }: { words: string }) {
  return (
    <span className="ca-schedinsp-when" title={words}>
      {words}
    </span>
  );
}

/** Whether it runs, at the end of its header's first line: a switch, and beside it what it says,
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

/** A schedule a harness keeps, beside the list: what it is and where, when it runs, what keeps it
 *  going, what it's told, and the way to it where it lives. Read only: it's changed there. */
export function HarnessSchedulePanel({ item: h, now, sessionOf, onShowSession, onOpen }: { item: HarnessSchedule; now: number; sessionOf: SessionOf; onShowSession: SchedulePanelProps['onShowSession']; onOpen: () => void }) {
  const session = h.session ? sessionOf(h.session) : null;
  const next = nextWords({ paused: h.paused, nextAt: h.nextAt, when: { kind: 'time', rule: '' }, problem: h.problem }, now, 'strip');
  return (
    <aside className="ca-insp ca-schedinsp" aria-label="Schedule details">
      <ScheduleStrip
        of="this schedule"
        next={next}
        buttons={[{ label: h.link ? `Open in ${HARNESS_APP[h.harness]}` : 'Open its session', title: h.link ? `Open it in ${HARNESS_APP[h.harness]}` : session ? 'Open its session where it runs' : 'Its session isn’t on the board', run: h.link || session ? onOpen : undefined }]}
      />
      <div className="ca-insp-body">
      <header>
        <div className="ca-insp-title">
          <Icon name="clock" size={14} />
          <WhenLine words={h.whenWords} />
          <span className="ca-tag">{h.problem ? 'Can’t run' : h.paused ? 'Paused' : 'Active'}</span>
        </div>
        <h3 className="ca-schedinsp-name">{h.name}</h3>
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
      <ScheduleStrip of="this schedule" next="Not run by this version" buttons={[{ label: 'Delete', title: u.id ? 'Delete it from schedules.json' : 'Its id doesn’t read: delete it by editing schedules.json', run: u.id ? () => setAsking(unreadKey(u)) : undefined }]} />
      <div className="ca-insp-body">
        <header>
          <div className="ca-insp-title">
            <Icon name="alert" size={14} />
            <span>Not run by this version</span>
          </div>
          <h3 className="ca-schedinsp-name">{unreadName(u)}</h3>
          {u.id && u.name && (
            <div className="ca-schedinsp-meta">
              <span>{u.id}</span>
            </div>
          )}
        </header>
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

/** The sessions its runs started or sent to, and the ones those started, listed as `listing`
 *  says (boardLists.ts `scheduleSessions`): as chips, or `open`, under their worktrees, with the
 *  way to the rest, or back to the latest run's and those at work. */
function ScheduleSessions({ listing: { rows, more }, open, all, onAll, places, now }: { listing: { rows: Placed[]; more: number }; open: boolean; all: boolean; onAll: () => void; places: PlaceActs; now: number }) {
  const shown = prPlaces([], rows).map(({ lane, sessions }) => ({ lane, sessions }));
  const fold = more > 0 && (
    <button type="button" className="ca-linkbtn ca-schedinsp-more" onClick={onAll}>
      {all ? 'List only the latest run’s and those at work' : `List ${more} more ${more === 1 ? 'session' : 'sessions'}`}
    </button>
  );
  if (!open) {
    return (
      <div className="ca-schedinsp-sessions">
        {shown.length > 0 && <PanelPlaces {...places} places={shown} open={false} label="Its sessions" now={now} />}
        {fold}
      </div>
    );
  }
  return (
    <section className="ca-insp-sec">
      <h4 className="ca-label">Worktrees and sessions</h4>
      {shown.length > 0 && <PanelPlaces {...places} places={shown} open label="Its sessions" now={now} />}
      {fold}
    </section>
  );
}

export function SchedulePanel({ item, now, homes, places, onShowSession, botOf, onRun, onPause, onEdit, onMenu }: SchedulePanelProps) {
  // Its sessions' details, open or not as you left them for every schedule; and the one whose
  // earlier runs' sessions are listed too.
  const [open, toggleOpen] = useDetailsOpen(SESSIONS_KEY);
  const [allOf, setAllOf] = useState<string | null>(null);
  if (!item) {
    return (
      <aside className="ca-insp ca-insp--empty" aria-label="Schedule details">
        Select a schedule to see when it runs and how its runs went.
      </aside>
    );
  }
  const s = item;
  const sessionOf: SessionOf = (key) => homes.get(key) ?? null;
  const all = allOf === s.id;
  const listing = scheduleSessions(s, homes, all);
  const sessions = listing.rows.length + listing.more > 0 && <ScheduleSessions listing={listing} open={open} all={all} onAll={() => setAllOf(all ? null : s.id)} places={places} now={now} />;
  const maker = s.createdBy ? sessionOf(s.createdBy) : null;
  const thread = s.thread ? sessionOf(s.thread) : null;
  const target = s.run.to === 'session' ? sessionOf(s.run.session) : null;
  const bot = s.run.to === 'bot' ? botOf?.(s.run.bot ?? '') : undefined;
  const archived = bot?.archivedAt != null;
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
      <ScheduleStrip
        of="this schedule"
        next={next}
        buttons={[
          { label: 'Run now', title: archived ? 'Restore the bot to run this schedule' : 'Run it now, as its time coming would', run: archived ? undefined : onRun },
          { label: 'Edit', title: 'Change when it runs and what it does', run: onEdit },
        ]}
      />
      <div className="ca-insp-body">
      <header onContextMenu={headerMenu(() => onMenu())}>
        <div className="ca-insp-title">
          <Icon name={whenIcon(s.when)} size={14} />
          <WhenLine words={s.whenWords} />
          {s.finished != null ? <span className="ca-tag">Finished</span> : <OnSwitch paused={s.paused} problem={!!s.problem} onPause={onPause} />}
          {sessions && <DetailsButton open={open} says="each of its sessions under its worktree, with what it’s doing" onToggle={toggleOpen} />}
          <Button variant="ghost" size="sm" icon="dots" aria-label="More" title="Run, pause, change or delete it" onClick={(e) => {
            const r = e.currentTarget.getBoundingClientRect();
            onMenu({ x: r.left, y: r.bottom });
          }} />
        </div>
        <h3 className="ca-schedinsp-name">
          <SessionEmblem emblem={s.emblem} of={s.id} size={20} />
          <span>{s.name}</span>
        </h3>
        <div className="ca-schedinsp-meta">
          <span title={absolute(s.createdAt)}>Added {agoPhrase(s.createdAt, now)}</span>
          {maker ? <span>by an agent, “{maker.session.title}”</span> : s.createdBy ? <span>by an agent</span> : null}
        </div>
        {!open && sessions}
      </header>
      {s.problem && (
        <div className="ca-schedproblem" role="alert">
          <Icon name="alert" size={14} />
          <span>{s.problem}</span>
        </div>
      )}
      {s.finished != null && (
        <p className="ca-schedinsp-note" title={absolute(s.finished)}>
          Finished {agoPhrase(s.finished, now)}: {s.once ? 'it ran once, as it was set to.' : 'its times are over.'} Only Run now runs it, unless you change when it runs.
        </p>
      )}
      {s.createdBy && <p className="ca-schedinsp-note">An agent made it, so what it sends goes as Codealong’s, not as yours, and the sessions it starts are that agent’s.</p>}
      {open && sessions}

      {/* The header says when; this is what more there is to it. */}
      {(s.when.kind === 'watch' || s.when.kind === 'fired' || s.onlyIf.trim()) && (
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
          {s.onlyIf.trim() && (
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
          target ? sessionButton(target, 'Sends to') : thread ? null : <p className="ca-schedinsp-line">Sends to a session that’s no longer on the board, so its next run starts a new one in its place.</p>
        ) : (
          startsWords(s.run.to)
        )}
        {s.run.to === 'bot' && <WakesBot bot={bot} sessionOf={sessionOf} onShowSession={onShowSession} />}
        {thread && sessionButton(thread, 'Its session')}
        <ul className="ca-schedinsp-settings">
          {settingsWords(s).map((w) => (
            <li key={w}>{w}</li>
          ))}
        </ul>
        {s.run.to === 'command' ? <code className="ca-schedinsp-code">{s.run.command}</code> : <div className="ca-schedinsp-prompt">{s.run.prompt}</div>}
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
