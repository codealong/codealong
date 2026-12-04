// A bot's own face (bots.ts): its standing prompt, the schedules that wake it, its notes, its
// sessions (the one it keeps going and those before it, each with why it was taken over from), what
// came of what was sent to it lately, and how it's set up (`BotFace`). With no session, a bot's
// panel is its face, under a strip with Wake now, Pause and Edit and over a box that writes to it
// and so starts its session (`BotPanel`); with one, the session's panel switches between its
// conversation and its bot (SessionHeader.tsx, `BotLine` and `BotChips` over the title).

import { useEffect, useState } from 'react';
import { editFile, readMarkdown, revealFile } from '../api';
import { botActions, botHandle, endedWords, noSessionWords, sendToBot, triggersOf } from '../bots';
import { absolute, ago, agoPhrase, resetsPhrase, tildePath } from '../format';
import { errorText, type Report } from '../report';
import { OUTCOME_ICON, OUTCOME_WORD, whenIcon } from '../schedules';
import type { BotItem, ScheduleItem } from '../types';
import { Button, Chip, Icon, Seg, SessionEmblem, cx } from './primitives';
import { QueueStrip, type Hotkeys, type Queue } from './SessionPanel';
import { SessionLink } from './SessionLink';

/** The first lines of a bot's notes, read again when it writes them. */
function useNotes(path: string, at: number | undefined): string | null {
  const [text, setText] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    readMarkdown(path).then(
      (r) => live && setText(r.kind === 'text' ? r.text : null),
      // Notes not written yet, or a folder macOS hasn't let Codealong read: the path says where.
      () => live && setText(null),
    );
    return () => {
      live = false;
    };
  }, [path, at]);
  return text;
}

/** How many of the notes' lines show before Open. */
const NOTES_LINES = 12;

export interface BotFaceProps {
  bot: BotItem;
  /** The schedules, as the Schedules view has them, for the ones that wake it. */
  schedules: readonly ScheduleItem[] | undefined;
  now: number;
  onShowSchedule?: (id: string) => void;
  onEdit?: () => void;
}

/** A section's heading, with what's done to it at its end. */
function Head({ label, action, onAction }: { label: string; action?: string; onAction?: () => void }) {
  return (
    <h4 className="ca-label ca-botface-head">
      <span>{label}</span>
      {action && onAction && (
        <button type="button" className="ca-linkbtn ca-botface-act" onClick={onAction}>
          {action}
        </button>
      )}
    </h4>
  );
}

/** How a bot is set up, in a sentence each. */
function setupWords(b: BotItem): string[] {
  const out: string[] = [];
  out.push(b.folder.trim() ? `Its sessions start in ${tildePath(b.folder.trim())}.` : 'Its sessions start in a chat of their own, in no project.');
  const on = [b.account.trim() || 'Auto', b.model, b.effort && `${b.effort} effort`].filter(Boolean).join(', ');
  out.push(`On ${on}, ${b.place ? `in ${b.place.replace('-', ' ')}` : 'out of sight'}.`);
  out.push(b.freshAfter.trim() ? `A new session takes over once one is ${b.freshAfter.trim()} old, never while it waits on you.` : 'One session, for as long as it goes on.');
  if (b.quiet) out.push('Its sessions are quiet: they show only when they ask you something.');
  const may = [b.may.start && 'start sessions', b.may.send && 'message sessions'].filter(Boolean);
  out.push(`${may.length ? `It may ${may.join(' and ')}; it` : 'It'} never merges, reviews, archives or removes worktrees.`);
  return out;
}

/** A bot's sections, under its header: in its panel with no session, and in a session's of it. */
export function BotFace({ bot, schedules, now, onShowSchedule, onEdit }: BotFaceProps) {
  const notes = useNotes(bot.notes, bot.notesAt);
  const triggers = triggersOf(bot, schedules);
  const shown = notes?.split('\n').slice(0, NOTES_LINES).join('\n').trimEnd();
  return (
    <div className="ca-botface">
      <section className="ca-insp-sec">
        <Head label="Standing prompt" action="Edit" onAction={onEdit} />
        <div className="ca-schedinsp-prompt">{bot.prompt}</div>
      </section>
      <section className="ca-insp-sec">
        <Head label="Woken by" />
        {triggers.length === 0 && <p className="ca-schedinsp-note">Nothing wakes it yet: a schedule can (Wakes a bot, in its dialog), and so does what you write to it.</p>}
        {triggers.map((s) => (
          <button key={s.id} type="button" className="ca-sessinsp-kin ca-botface-trigger" title={`${s.name}: ${s.whenWords}`} disabled={!onShowSchedule} onClick={() => onShowSchedule?.(s.id)}>
            <Icon name={s.paused ? 'player-pause' : whenIcon(s.when)} size={11} />
            <span className="ca-sessinsp-kin-title">{s.name}</span>
            <span className="ca-sessinsp-kin-age">{s.whenWords}</span>
            {s.nextAt != null && !s.paused && <span className="ca-sessinsp-kin-age">{resetsPhrase(s.nextAt, now)}</span>}
          </button>
        ))}
      </section>
      <section className="ca-insp-sec">
        <Head label="Notes" action="Open" onAction={() => void editFile(bot.notes, null)} />
        <p className="ca-schedinsp-line" title={bot.notes}>
          {tildePath(bot.notes)}
          {bot.notesAt != null ? ` · written ${agoPhrase(bot.notesAt, now)}` : ' · none yet'}
        </p>
        {shown ? <pre className="ca-schedinsp-code ca-botface-notes">{shown}</pre> : null}
        {bot.notesAt != null && (
          <button type="button" className="ca-linkbtn ca-botface-reveal" onClick={() => void revealFile(bot.notes)}>
            Show in Finder
          </button>
        )}
      </section>
      <section className="ca-insp-sec">
        <Head label="Sessions" />
        <p className="ca-schedinsp-line">{bot.session ? `Session ${bot.n}${bot.since ? `, since ${agoPhrase(bot.since, now)}` : ''}` : bot.starting ? 'A session is starting for it.' : 'None now: what’s sent to it next starts one.'}</p>
        {bot.past.length > 0 && (
          <div className="ca-schedruns">
            {bot.past.map((p) => (
              <div key={p.key} className="ca-schedrun">
                <Icon name="archive" size={12} className="ca-schedrun-icon" />
                <div className="ca-schedrun-main">
                  <div className="ca-schedrun-line">
                    <b>Session {p.n}</b>
                    <span className="ca-schedrun-why">{endedWords(p)}</span>
                    <span className="ca-schedrun-at" title={`${absolute(p.from)} to ${absolute(p.to)}`}>
                      {agoPhrase(p.to, now)}
                    </span>
                  </div>
                  <span className="ca-schedrun-said">
                    <SessionLink name={p.key} unknown={<code>{p.key}</code>} />
                  </span>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>
      {bot.runs.length > 0 && (
        <section className="ca-insp-sec">
          <Head label="Lately" />
          <div className="ca-schedruns">
            {bot.runs.slice(0, 8).map((r) => (
              <div key={`${r.at}-${r.why}`} className={cx('ca-schedrun', `is-${r.outcome}`)}>
                <Icon name={OUTCOME_ICON[r.outcome]} size={12} className="ca-schedrun-icon" />
                <div className="ca-schedrun-main">
                  <div className="ca-schedrun-line">
                    <b>{OUTCOME_WORD[r.outcome]}</b>
                    <span className="ca-schedrun-why">{r.why}</span>
                    <span className="ca-schedrun-at" title={absolute(r.at)}>
                      {ago(r.at, now)}
                    </span>
                  </div>
                  {r.said && <span className="ca-schedrun-said">{r.said}</span>}
                </div>
              </div>
            ))}
          </div>
        </section>
      )}
      <section className="ca-insp-sec">
        <Head label="Setup" action="Edit" onAction={onEdit} />
        <ul className="ca-schedinsp-settings">
          {setupWords(bot).map((w) => (
            <li key={w}>{w}</li>
          ))}
        </ul>
        {bot.problem && <p className="ca-schedinsp-check is-failing">{bot.problem}</p>}
      </section>
    </div>
  );
}

/** The panel's two faces for a bot's session: its conversation, or its bot. */
export type BotFaceShown = 'conversation' | 'bot';

/** Over a bot's session's title, where an orchestrator's says what it keeps watch over: that it's a
 *  bot's, which, and which of its sessions this is; a click shows its bot's face. */
export function BotLine({ bot, n, current, onShow }: { bot: Pick<BotItem, 'name' | 'slug'>; n: number; current: boolean; onShow?: () => void }) {
  return (
    <button type="button" className="ca-sessinsp-kin is-parent is-bot" title={`${current ? 'The session' : 'An earlier session'} of the bot ${bot.name} (${botHandle(bot)})${onShow ? '. Click to show the bot.' : ''}`} disabled={!onShow} onClick={onShow}>
      <span className="ca-sessinsp-kin-phrase">Bot</span>
      <Icon name="robot" size={11} />
      <span className="ca-sessinsp-kin-title ca-botline-handle">{botHandle(bot)}</span>
      <span className="ca-sessinsp-kin-age">{current ? `session ${n}` : `session ${n}, taken over from`}</span>
    </button>
  );
}

/** A bot's chips in its session's header: which of its sessions this is, what wakes it, its notes
 *  and what it may do, then the switch between the session's conversation and its bot. */
export function BotChips({ bot, n, now, face, onFace }: { bot: BotItem; n: number; now: number; face: BotFaceShown; onFace: (face: BotFaceShown) => void }) {
  return (
    <div className="ca-botchips">
      <Chip className="ca-botchip" title={bot.past.length ? `Its earlier sessions are under Bot: ${bot.past.length}` : 'Its first session'}>
        <Icon name="history" size={12} />
        Session {n}
        {bot.since != null ? ` · ${ago(bot.since, now)}` : ''}
      </Chip>
      <Chip className="ca-botchip" title="The schedules that wake it, under Bot">
        <Icon name="bolt" size={12} />
        {bot.triggers.length === 1 ? '1 trigger' : `${bot.triggers.length} triggers`}
      </Chip>
      {!bot.may.start && !bot.may.send ? null : (
        <Chip className="ca-botchip" title="A bot never merges, reviews, archives or removes worktrees">
          <Icon name="lock" size={12} />
          Never merges
        </Chip>
      )}
      <Seg
        className="ca-botface-seg"
        label="Show its conversation or its bot"
        options={[
          { id: 'conversation', label: 'Conversation' },
          { id: 'bot', label: 'Bot' },
        ]}
        value={face}
        onPick={(f) => onFace(f as BotFaceShown)}
        look="text"
      />
    </div>
  );
}

/** What writes to a bot with no session: what's sent starts one, from its standing prompt and notes. */
function BotBox({ bot, report }: { bot: BotItem; report: Report }) {
  const [text, setText] = useState('');
  const [sending, setSending] = useState(false);
  const send = () => {
    const t = text.trim();
    if (!t || sending) return;
    setSending(true);
    sendToBot(bot, t).then(
      () => {
        setText('');
        setSending(false);
        report.info(`Sent to ${bot.name}: a session starts for it.`);
      },
      (e: unknown) => {
        setSending(false);
        report.error(errorText(e));
      },
    );
  };
  return (
    <div className="ca-composer ca-botbox">
      <div className="ca-composer-field">
        <textarea
          className="ca-botbox-text"
          rows={2}
          value={text}
          placeholder={`Write to ${bot.name}: a session starts, from its standing prompt and notes, with this`}
          aria-label={`Write to ${bot.name}`}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              send();
            }
          }}
        />
        <div className="ca-composer-footrow">
          <span className="ca-botbox-who">{botHandle(bot)}</span>
          <Button size="sm" icon="arrow-up" aria-label="Send" title="Send: a session starts for it" disabled={!text.trim() || sending} onClick={send} />
        </div>
      </div>
    </div>
  );
}

export interface BotPanelProps extends BotFaceProps {
  report: Report;
  queue?: Queue;
  hotkeys?: Hotkeys;
}

/** A bot's panel while it has no session: its face, under a strip with what's done to it, over a
 *  box that writes to it. */
export function BotPanel({ bot, schedules, now, onShowSchedule, onEdit, report, queue, hotkeys }: BotPanelProps) {
  const acts = botActions(bot, report, onEdit);
  return (
    <aside className="ca-insp ca-schedinsp ca-botinsp" aria-label="Bot">
      <QueueStrip
        queue={queue}
        hotkeys={hotkeys}
        of="this bot"
        say={noSessionWords(bot, now)}
        buttons={[
          { label: acts.fresh.label, title: 'Start a session for it now, from its standing prompt and notes', run: acts.fresh.run },
          { label: acts.pause.label, title: bot.paused ? 'Let its schedules wake it again' : 'Its schedules are skipped until you resume it; what you write still reaches it', run: acts.pause.run },
          { label: 'Edit', title: 'Change its standing prompt, where it works and what it may do', run: onEdit },
        ]}
      />
      <div className="ca-insp-body">
        <header>
          <div className="ca-insp-title">
            <Icon name="robot" size={14} />
            <span className="ca-botline-handle">{botHandle(bot)}</span>
            <span className="ca-tag">{bot.paused ? 'Paused' : bot.starting ? 'Starting' : 'No session'}</span>
          </div>
          <h3 className="ca-schedinsp-name">
            {bot.emoji && <SessionEmblem emblem={{ emoji: bot.emoji, name: bot.name }} of={bot.id} size={20} />}
            <span>{bot.name}</span>
          </h3>
          <div className="ca-schedinsp-meta">
            <span title={absolute(bot.createdAt)}>Added {agoPhrase(bot.createdAt, now)}</span>
            {bot.past.length > 0 && <span>· {bot.past.length === 1 ? '1 session' : `${bot.past.length} sessions`} before</span>}
          </div>
        </header>
        <BotFace bot={bot} schedules={schedules} now={now} onShowSchedule={onShowSchedule} onEdit={onEdit} />
      </div>
      <BotBox bot={bot} report={report} />
    </aside>
  );
}
