// The panel of an item picked on a dashboard (DashboardsHost.tsx): what it is (its severity, status,
// due date, age and tags), its detail, its links, its history, and where its words came from; and
// what can be done from it: start a session on it (the quick panel, with the item quoted as what
// the dashboard says rather than as instructions), or, on a dashboard a bot keeps, ask the bot.

import { useState } from 'react';
import { dueSaid, SEVERITY, sinceSaid, STATUS, writerWords } from '../../dashboards/model';
import { agoPhrase } from '../../format';
import type { Dashboard, DashItem, DashSection } from '../../types';
import { Markdown } from '../Markdown';
import { Button, cx, Icon } from '../primitives';
import { DashLinkView } from './Sections';

export interface ItemPanelProps {
  d: Dashboard;
  s: DashSection;
  item: DashItem;
  now: number;
  /** The bot the dashboard's Refresh wakes, which can be asked about it; none without one. */
  bot: { name: string; slug: string } | null;
  onClose: () => void;
  onStart: () => void;
  /** Sends the bot what was written, with the item; resolves once it's sent. */
  onAsk: (text: string) => Promise<unknown>;
}

export function ItemPanel({ d, s, item, now, bot, onClose, onStart, onAsk }: ItemPanelProps) {
  const [ask, setAsk] = useState('');
  const [sending, setSending] = useState(false);
  const due = item.due ? dueSaid(item.due, now) : null;
  const since = sinceSaid(item.since, now);
  const status = item.status ? STATUS[item.status] : null;
  const sev = item.severity ? SEVERITY[item.severity] : null;
  const send = () => {
    if (!ask.trim() || sending) return;
    setSending(true);
    onAsk(ask).then(
      () => {
        setAsk('');
        setSending(false);
      },
      () => setSending(false),
    );
  };
  return (
    <aside className="ca-insp ca-dash-panel" aria-label={item.title}>
      <div>
        <div className="ca-insp-title">
          <span className="ca-insp-call" title={item.title}>
            {item.title}
          </span>
          <Button variant="ghost" size="sm" icon="x" aria-label="Close" title="Close" onClick={onClose} />
        </div>
        <div className="ca-insp-path">
          <Icon name="layout-dashboard" size={12} />
          {d.name} · {s.title}
        </div>
      </div>
      <div className="ca-chips">
        {sev && <span className={cx('ca-tag ca-dash-sev', sev.tone && `is-${sev.tone}`)}>{sev.label}</span>}
        {status && <span className={cx('ca-chip ca-dash-tone', status.tone && `is-${status.tone}`)}>{status.label}</span>}
        {due && <span className={cx('ca-chip ca-dash-tone', due.tone && `is-${due.tone}`)}>{`Due ${due.day}, ${due.off}`}</span>}
        {since && (
          <span className="ca-chip">
            <Icon name="clock" size={12} />
            <span>{`Open ${since}`}</span>
          </span>
        )}
        {item.flag && <span className="ca-chip ca-dash-tone is-warn">Flagged for you</span>}
        {item.tags.map((t) => (
          <span key={t} className="ca-chip">
            <span>{t}</span>
          </span>
        ))}
      </div>
      <div className="ca-insp-actions">
        <Button variant="primary" size="sm" icon="plus" title="The quick panel, with this item quoted, to say what to do with it" onClick={onStart}>
          Start a session on this
        </Button>
      </div>
      {item.detail && (
        <section className="ca-insp-sec">
          <div className="ca-label">What it is</div>
          <Markdown text={item.detail} />
        </section>
      )}
      {item.links.length > 0 && (
        <section className="ca-insp-sec">
          <div className="ca-label">Links</div>
          <div className="ca-dash-links">
            {item.links.map((l) => (
              <DashLinkView key={l} text={l} />
            ))}
          </div>
        </section>
      )}
      {item.log.length > 0 && (
        <section className="ca-insp-sec">
          <div className="ca-label">History</div>
          <div className="ca-dash-hist">
            {item.log.map((l, n) => [<span key={`a${n}`}>{l.at}</span>, <span key={`t${n}`}>{l.text}</span>])}
          </div>
        </section>
      )}
      {bot && (
        <section className="ca-insp-sec">
          <div className="ca-label">Ask bot:{bot.slug}</div>
          <form
            className="ca-dash-ask"
            onSubmit={(e) => {
              e.preventDefault();
              send();
            }}
          >
            <label className="ca-field">
              <textarea rows={3} value={ask} placeholder={`What should ${bot.name} do about it?`} aria-label={`Ask ${bot.name}`} onChange={(e) => setAsk(e.target.value)} />
            </label>
            <div>
              <Button variant="secondary" size="sm" type="submit" icon="send" disabled={!ask.trim() || sending}>
                Send to bot:{bot.slug}
              </Button>
            </div>
          </form>
        </section>
      )}
      <section className="ca-insp-sec">
        <div className="ca-label">Where it's from</div>
        <div className="ca-dash-from">
          <p>
            Written by {writerWords(s.written.by)} {agoPhrase(s.written.at, now)}
            {s.source ? `, from ${s.source}` : ''}.
          </p>
          <p>Its words are its writer's, and may come from outside: starting a session or asking the bot passes them on quoted, as what the dashboard says, never as your instructions.</p>
        </div>
      </section>
    </aside>
  );
}
