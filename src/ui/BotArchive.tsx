// Archive keeps a bot's conversation and schedules. Only its header offers Restore, on the machine it
// lives on: no other is told of an archived one.
import { useContext, useState } from 'react';
import { botHandle, setBotArchived, triggersOf } from '../bots';
import { below } from '../contextMenu';
import { agoPhrase } from '../format';
import { WindowReport, errorText } from '../report';
import type { Board, BotItem } from '../types';
import type { BotPanelProps } from './BotFace';
import { BotConversation } from './BotConversation';
import { QueueStrip } from './SessionPanel';
import { Button, Dialog, Icon, SessionEmblem, headerMenu } from './primitives';

export function BotArchiveDialog({ bot, board, machine, onClose }: { machine?: string; bot: BotItem; board: Board; onClose: () => void }) {
  const report = useContext(WindowReport);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const session = board.lanes.flatMap((l) => l.sessions).find((s) => s.key === bot.session);
  const working = session && (session.status === 'working' || (session.status === 'needs' && !session.asks));
  const back = () => !busy && onClose();
  const archive = () => {
    if (busy) return;
    setBusy(true);
    setError('');
    setBotArchived(bot, true, report).then(onClose, (e: unknown) => {
      setBusy(false);
      setError(errorText(e));
    });
  };
  return (
    <Dialog
      className="ca-renamedlg ca-botarchive"
      title={`Archive ${bot.name}?`}
      lede={machine ? `It’s archived on ${machine}, where it lives, once its current turn is over. Its conversation, notes, settings and schedules stay there. Messages and schedules won’t wake it.` : `${working ? 'Its current turn will finish first. ' : ''}Its conversation, notes, settings and schedules stay. Messages and schedules won’t wake it. ${bot.paused ? 'Its schedules will stay paused after you restore it.' : 'Missed runs won’t replay.'}`}
      busy={busy}
      onClose={back}
      onSubmit={archive}
      aside={error ? <span className="ca-form-error">{error}</span> : undefined}
      foot={
        <>
          <Button variant="ghost" size="sm" disabled={busy} onClick={back}>Cancel</Button>
          <Button variant="primary" size="sm" type="submit" autoFocus disabled={busy}>{working ? 'Archive after this turn' : 'Archive bot'}</Button>
        </>
      }
    >
      <div className="ca-dialog-body">
        <p className="ca-schedinsp-line">{machine ? `To see or restore it, open Codealong on ${machine}.` : <>Find it later in <b>View → Show archived bots</b>.</>}</p>
      </div>
    </Dialog>
  );
}

type ArchivedPanelProps = Pick<BotPanelProps, 'bot' | 'schedules' | 'now' | 'onMenu' | 'report' | 'queue' | 'hotkeys'> & { archivedAt: number };

export function ArchivedBotPanel({ bot, archivedAt, schedules, now, onMenu, report, queue, hotkeys }: ArchivedPanelProps) {
  const [busy, setBusy] = useState(false);
  const wakes = triggersOf(bot, schedules);
  const restore = () => {
    setBusy(true);
    setBotArchived(bot, false, report).catch((e: unknown) => {
      report.error(errorText(e));
      setBusy(false);
    });
  };
  return (
    <aside className="ca-insp ca-sessinsp ca-botinsp" aria-label={`Archived bot ${bot.name}`}>
      <QueueStrip queue={queue} hotkeys={hotkeys} of="this bot" say="Messages and schedules are off" buttons={[]} />
      <header className="ca-sessinsp-head ca-archived-bot-head" onContextMenu={headerMenu(onMenu && (() => onMenu()))}>
        <div className="ca-sessinsp-top">
          <SessionEmblem emblem={bot.face} of={bot.id} size={20} />
          <h3 className="ca-sessinsp-title">{bot.name}</h3>
          <div className="ca-sessinsp-tools">
            <Button size="sm" disabled={busy} onClick={restore} aria-label={`Restore ${bot.name}`}>Restore</Button>
            {onMenu && <Button variant="ghost" size="sm" icon="dots" aria-label="More" aria-haspopup="menu" onClick={(e) => onMenu(below(e.currentTarget))} />}
          </div>
        </div>
        <div className="ca-sessinsp-meta">
          <Icon name="archive" size={14} />
          <span>Archived {agoPhrase(archivedAt, now)}</span>
          <span>·</span>
          <span>{botHandle(bot)}</span>
        </div>
        {wakes.length > 0 && (
          <details className="ca-archived-wakes">
            <summary>{wakes.length} {wakes.length === 1 ? 'schedule' : 'schedules'} · {bot.paused ? 'Stays paused after restore' : 'Skipped while archived'}</summary>
            {wakes.map((s) => <p key={s.id}>{s.name} · {s.whenWords}{s.paused ? ' · Paused' : ''}</p>)}
          </details>
        )}
      </header>
      {bot.said != null ? <BotConversation bot={bot} session={null} now={now} /> : <div className="ca-thread ca-botinsp-empty"><p className="ca-empty">No messages yet.</p></div>}
      <p className="ca-sessinsp-remote">Read-only conversation</p>
    </aside>
  );
}
