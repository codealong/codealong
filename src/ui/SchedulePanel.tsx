// A schedule's panel, beside the Schedules view's list: when it runs next (at the start of the
// strip over it), when it runs (on the header's first line, beside its icon), what it does and what it's told, which of your machines
// runs it next, how its watch's last look went, the session it keeps going, and its latest runs,
// each with why it ran, how it went and on which machine, its session a click away. Run now,
// Pause and Edit are on the strip over it, as what's commonly done to a session, a PR or a todo is
// over theirs (SessionPanel.tsx `QueueStrip`), whose Next stays dimmed: schedules don't wait on
// you. Its menu (menus.ts `scheduleMenu`) has those and the rest.

import { absolute, ago, agoPhrase, tildePath } from '../format';
import { HARNESS_APP, HARNESS_WORD } from '../harness';
import { nextWords, OUTCOME_ICON, OUTCOME_WORD, whenIcon } from '../schedules';
import type { BotItem, HarnessSchedule, Lane, ScheduleItem, Session } from '../types';
import { Button, Icon, SessionEmblem, SessionGlyph, cx, headerMenu } from './primitives';
import { QueueStrip, type StripAction } from './SessionPanel';
import { NOWHERE } from '../viewQueue';

/** The strip over a schedule's panel: when it runs next at its start, and its Next dimmed, there
 *  being no order to go through. */
function ScheduleStrip({ buttons, of, next }: { buttons: StripAction[]; of: string; next: string }) {
  return <QueueStrip hotkeys={{ nowhere: NOWHERE.schedules }} buttons={buttons} of={of} say={next} />;
}

export interface SchedulePanelProps {
  item: ScheduleItem | null;
  now: number;
  /** A session and its worktree by key, where the board has it. */
  sessionOf: (key: string) => { lane: Lane; session: Session } | null;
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
  if (r.to === 'new') out.push(s.overlap === 'allow' ? 'Starts another while the last run still works.' : 'Skips a run while the last one still works or waits on you.');
  out.push(s.catchUp === 'once' ? 'A time missed while the machine slept or Codealong was closed runs once when it’s back.' : 'A time missed while the machine slept or Codealong was closed is skipped.');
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

/** A schedule a harness keeps, beside the list: what it is and where, when it runs, what keeps it
 *  going, what it's told, and the way to it where it lives. Read only: it's changed there. */
export function HarnessSchedulePanel({ item: h, now, sessionOf, onShowSession, onOpen }: { item: HarnessSchedule; now: number; sessionOf: SchedulePanelProps['sessionOf']; onShowSession: SchedulePanelProps['onShowSession']; onOpen: () => void }) {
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

/** What a schedule that starts its own sessions does with them, in a sentence; a bot's are its bot's
 *  (`WakesBot`). */
function startsWords(to: ScheduleItem['run']['to']) {
  if (to === 'bot') return null;
  const words = to === 'thread' ? 'Keeps one session going: the first run starts it, and the rest are sent to it. Once it’s archived (Mark as done), the next run starts a new one.' : 'Starts a new session each time.';
  return <p className="ca-schedinsp-line">{words}</p>;
}

/** The bot a schedule wakes (`To::Bot`), a click from its session: how it stands now. */
function WakesBot({ bot, sessionOf, onShowSession }: { bot: BotItem | undefined; sessionOf: SchedulePanelProps['sessionOf']; onShowSession: SchedulePanelProps['onShowSession'] }) {
  if (!bot) return <p className="ca-schedinsp-line">Wakes a bot that’s gone.</p>;
  const home = bot.session ? sessionOf(bot.session) : null;
  const stands = bot.paused ? 'paused' : bot.session ? `session ${bot.n}` : 'no session';
  return (
    <>
      <p className="ca-schedinsp-line">Wakes a bot, with this:</p>
      <button type="button" className="ca-sessinsp-kin is-parent" title={`The bot ${bot.name}${home ? ': show its session' : ''}`} disabled={!home} onClick={() => home && onShowSession(home.lane, home.session)}>
        <span className="ca-sessinsp-kin-phrase">Bot</span>
        <Icon name="robot" size={11} />
        {bot.emoji && <SessionEmblem emblem={{ emoji: bot.emoji, name: bot.name }} of={bot.id} size={12} />}
        <span className="ca-sessinsp-kin-title">{bot.name}</span>
        <span className="ca-sessinsp-kin-age">{stands}</span>
      </button>
    </>
  );
}

export function SchedulePanel({ item, now, sessionOf, onShowSession, botOf, onRun, onPause, onEdit, onMenu }: SchedulePanelProps) {
  if (!item) {
    return (
      <aside className="ca-insp ca-insp--empty" aria-label="Schedule details">
        Select a schedule to see when it runs and how its runs went.
      </aside>
    );
  }
  const s = item;
  const maker = s.createdBy ? sessionOf(s.createdBy) : null;
  const thread = s.thread ? sessionOf(s.thread) : null;
  const target = s.run.to === 'session' ? sessionOf(s.run.session) : null;
  const next = nextWords(s, now, 'strip');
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
          { label: 'Run now', title: 'Run it now, as its time coming would', run: onRun },
          { label: s.paused ? 'Resume' : 'Pause', title: s.paused ? 'Let it run again from its next time' : 'Nothing runs it until you resume it', run: () => onPause(!s.paused) },
          { label: 'Edit', title: 'Change when it runs and what it does', run: onEdit },
        ]}
      />
      <div className="ca-insp-body">
      <header onContextMenu={headerMenu(() => onMenu())}>
        <div className="ca-insp-title">
          <Icon name={whenIcon(s.when)} size={14} />
          <WhenLine words={s.whenWords} />
          <span className="ca-tag">{s.finished != null ? 'Finished' : s.problem ? 'Can’t run' : s.paused ? 'Paused' : 'Active'}</span>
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
        {s.run.to === 'bot' && <WakesBot bot={botOf?.(s.run.bot ?? '')} sessionOf={sessionOf} onShowSession={onShowSession} />}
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

      <section className="ca-insp-sec">
        <h4 className="ca-label">Runs</h4>
        {s.runs.length === 0 && <p className="ca-schedinsp-note">{s.asked > 0 ? 'Asked to run: it runs in a few seconds.' : 'It hasn’t run yet.'}</p>}
        <div className="ca-schedruns">
          {s.runs.map((r) => {
            const found = r.session ? sessionOf(r.session) : null;
            return (
              <div key={`${r.at}-${r.why}`} className={cx('ca-schedrun', `is-${r.outcome}`)}>
                <Icon name={OUTCOME_ICON[r.outcome]} size={12} className="ca-schedrun-icon" />
                <div className="ca-schedrun-main">
                  <div className="ca-schedrun-line">
                    <b>{OUTCOME_WORD[r.outcome]}</b>
                    <span className="ca-schedrun-why">{r.why}</span>
                    {r.machine && <span className="ca-schedrun-on">on {r.machine}</span>}
                    <span className="ca-schedrun-at" title={absolute(r.at)}>
                      {agoPhrase(r.at, now)}
                    </span>
                  </div>
                  {r.pending && <span className="ca-schedrun-said">Its session hasn’t shown yet.</span>}
                  {r.said && <span className="ca-schedrun-said">{r.said}</span>}
                  {found && sessionButton(found, 'Session')}
                </div>
              </div>
            );
          })}
        </div>
      </section>
      </div>
    </aside>
  );
}
