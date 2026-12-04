// A dashboard's sections (DashboardsHost.tsx): each a card, its head saying what it is, who wrote
// it and when (dimmed and dashed once it's stale), and what its kind draws: headline numbers with
// their lines, items in their groups, a feed, a note. A live section is LiveSection.tsx's, a
// custom one CustomSection.tsx's. An item picked shows in the panel (ItemPanel.tsx).

import type { CSSProperties, ReactNode } from 'react';
import { dueSaid, groupItems, isStale, linkOf, SEVERITY, sinceSaid, sparkPoints, spanOf, STATUS, trendOf, writerIcon, writerWords } from '../../dashboards/model';
import { ago, agoPhrase } from '../../format';
import type { DashContent, DashEntry, DashItem, DashSection, DashStat } from '../../types';
import { Link, Markdown } from '../Markdown';
import { cx, Icon } from '../primitives';
import { SessionLink, TodoLink } from '../SessionLink';

/** How many items an items section shows before Show all. */
export const ITEMS_SHOWN = 8;

/** A section's card: its head, then what its kind draws. */
export function SectionCard({ s, now, kind, count, foot, onMenu, children }: { s: DashSection; now: number; kind?: ReactNode; count?: string; foot?: ReactNode; onMenu: () => void; children: ReactNode }) {
  const stale = isStale(s, now);
  const by = `${writerWords(s.written.by)} · ${ago(s.written.at, now)}`;
  return (
    <section
      className={cx('ca-dash-sec', stale && 'is-stale')}
      style={{ '--span': spanOf(s.width, s.content.kind) } as CSSProperties}
      aria-label={s.title}
      data-section={s.id}
      onContextMenu={(e) => {
        e.preventDefault();
        onMenu();
      }}
    >
      <header className="ca-dash-sec-head">
        <span className="ca-dash-sec-title">{s.title}</span>
        {count && <span className="ca-dash-sec-count">{count}</span>}
        {kind}
        <span className={cx('ca-dash-sec-by', stale && 'is-stale')} title={`Written by ${writerWords(s.written.by)} ${agoPhrase(s.written.at, now)}${s.source ? `, from ${s.source}` : ''}${s.staleAfter ? `. Written every ${s.staleAfter} at most` : ''}`}>
          <Icon name={stale ? 'clock' : writerIcon(s.written.by)} size={12} />
          {stale ? `Not updated since ${agoPhrase(s.written.at, now)} · ${writerWords(s.written.by)}` : by}
        </span>
        <button type="button" className="ca-btn ca-btn--ghost ca-btn--sm is-icon" aria-label={`${s.title}'s menu`} title="Undo, earlier versions, remove" onClick={onMenu}>
          <Icon name="dots" size={14} />
        </button>
      </header>
      <div className="ca-dash-sec-body">{children}</div>
      {foot && <footer className="ca-dash-sec-foot">{foot}</footer>}
    </section>
  );
}

/** A link as a dashboard writes it: a PR or a web page, a session or a todo, as the app shows each. */
export function DashLinkView({ text }: { text: string }) {
  const l = linkOf(text);
  if (!l) return <span>{text}</span>;
  switch (l.kind) {
    case 'url':
    case 'pr':
      return <Link url={l.url} />;
    case 'session':
      return <SessionLink name={l.key} unknown={<code className="ca-ic">{l.key}</code>} />;
    case 'todo':
      return <TodoLink id={l.id} unknown={<code className="ca-ic">{l.id}</code>} />;
  }
}

function Spark({ values }: { values: number[] }) {
  const w = 76;
  const h = 26;
  const pts = sparkPoints(values, w, h);
  const last = pts.split(' ').pop()?.split(',') ?? ['0', '0'];
  return (
    <svg className="ca-dash-spark" width={w} height={h} viewBox={`0 0 ${w} ${h}`} aria-hidden="true">
      <polyline points={pts} />
      <circle cx={last[0]} cy={last[1]} r={2.2} />
    </svg>
  );
}

function StatTile({ s, stat, onLink }: { s: DashSection; stat: DashStat; onLink: (link: string) => void }) {
  const trend = trendOf(s, stat);
  const inner = (
    <>
      <span className="ca-dash-stat-label">{stat.label}</span>
      <span className="ca-dash-stat-row">
        <span className="ca-dash-stat-value">{stat.value}</span>
        {trend.length > 0 && <Spark values={trend} />}
      </span>
      {stat.detail && <span className="ca-dash-stat-detail">{stat.detail}</span>}
    </>
  );
  const cls = cx('ca-dash-stat', stat.tone && `is-${stat.tone}`);
  return stat.link ? (
    <button type="button" className={cls} title={stat.link} onClick={() => onLink(stat.link!)}>
      {inner}
    </button>
  ) : (
    <div className={cls}>{inner}</div>
  );
}

export function StatsBody({ s, stats, onLink }: { s: DashSection; stats: DashStat[]; onLink: (link: string) => void }) {
  return (
    <div className="ca-dash-stats">
      {stats.map((stat) => (
        <StatTile key={stat.id} s={s} stat={stat} onLink={onLink} />
      ))}
    </div>
  );
}

/** An item's lead: its due date when its section goes by them, else its severity. */
function ItemLead({ i, byDue, now }: { i: DashItem; byDue: boolean; now: number }) {
  const due = i.due ? dueSaid(i.due, now) : null;
  if (byDue && due)
    return (
      <span className={cx('ca-dash-due', due.tone && `is-${due.tone}`)}>
        {due.day}
        <small>{due.off}</small>
      </span>
    );
  if (i.severity) return <span className={cx('ca-tag ca-dash-sev', SEVERITY[i.severity].tone && `is-${SEVERITY[i.severity].tone}`)}>{SEVERITY[i.severity].label}</span>;
  if (due) return <span className={cx('ca-dash-due', due.tone && `is-${due.tone}`)}>{due.day}</span>;
  return <span />;
}

/** An item's row: a click anywhere on it picks it for the panel, but on a link it holds, which
 *  does what that link does. Its lead and title are a button, for the keyboard. */
export function ItemRow({ i, byDue, lead, now, selected, onPick }: { i: DashItem; byDue: boolean; lead: boolean; now: number; selected: boolean; onPick: () => void }) {
  const status = i.status ? STATUS[i.status] : null;
  const since = sinceSaid(i.since, now);
  return (
    <div className={cx('ca-dash-item', !lead && 'is-leadless', selected && 'is-selected')} data-item={i.id} onClick={onPick}>
      <button type="button" className="ca-dash-item-pick" aria-pressed={selected}>
        {lead && <ItemLead i={i} byDue={byDue} now={now} />}
        <span className="ca-dash-item-main">
          <span className="ca-dash-item-title">
            {i.flag && <span className="ca-dash-flag" title="Flagged for you" />}
            <span>{i.title}</span>
          </span>
          {(i.sub || i.tags.length > 0) && <span className="ca-dash-item-sub">{[...i.tags, i.sub].filter(Boolean).join(' · ')}</span>}
        </span>
      </button>
      <span className="ca-dash-item-end">
        {status && i.status !== 'open' && <span className={cx('ca-chip ca-dash-tone', status.tone && `is-${status.tone}`)}>{status.label}</span>}
        {i.links.length > 0 && (
          <span className="ca-dash-links">
            {i.links.slice(0, 2).map((l) => (
              <DashLinkView key={l} text={l} />
            ))}
          </span>
        )}
        {since && <span className="ca-dash-age">{since}</span>}
      </span>
    </div>
  );
}

export function ItemsBody({ content, now, all, picked, onPick }: { content: Extract<DashContent, { kind: 'items' }>; now: number; all: boolean; picked: string | null; onPick: (item: DashItem) => void }) {
  const byDue = content.groupBy === 'due';
  const lead = content.items.some((i) => i.severity || i.due);
  let left = all ? Infinity : ITEMS_SHOWN;
  const groups = groupItems(content.items, content.groupBy, now).map((g) => {
    const shown = g.items.slice(0, Math.max(0, left));
    left -= shown.length;
    return { ...g, shown };
  });
  if (content.items.length === 0) return <div className="ca-dash-said">Nothing here.</div>;
  return (
    <>
      {groups.map((g) =>
        g.shown.length === 0 && g.items.length > 0 ? null : (
          <div key={g.id} role="group" aria-label={g.label ?? undefined}>
            {g.label && (
              <div className="ca-dash-group">
                {g.label}
                {g.items.length === 0 && g.none && <span className="is-none">· {g.none}</span>}
              </div>
            )}
            {g.shown.map((i) => (
              <ItemRow key={i.id} i={i} byDue={byDue} lead={lead} now={now} selected={picked === i.id} onPick={() => onPick(i)} />
            ))}
          </div>
        ),
      )}
    </>
  );
}

function EntryRow({ e, now }: { e: DashEntry; now: number }) {
  return (
    <div className="ca-dash-entry">
      <span className={cx('ca-dash-entry-dot', e.tone && `is-${e.tone}`)} />
      <span className="ca-dash-entry-text">
        <span>{e.text}</span>
        {e.links.length > 0 && (
          <span className="ca-dash-links">
            {e.links.map((l) => (
              <DashLinkView key={l} text={l} />
            ))}
          </span>
        )}
        {e.by && <span className="ca-dash-entry-by">{writerWords(e.by)}</span>}
      </span>
      <span className="ca-dash-age" title={new Date(e.at).toLocaleString()}>
        {ago(e.at, now)}
      </span>
    </div>
  );
}

export function FeedBody({ entries, now, all }: { entries: DashEntry[]; now: number; all: boolean }) {
  const latest = [...entries].reverse().slice(0, all ? undefined : ITEMS_SHOWN);
  if (latest.length === 0) return <div className="ca-dash-said">Nothing yet.</div>;
  return (
    <>
      {latest.map((e, n) => (
        <EntryRow key={`${e.at}-${n}`} e={e} now={now} />
      ))}
    </>
  );
}

export function NoteBody({ text }: { text: string }) {
  return (
    <div className="ca-dash-note">
      <Markdown text={text} />
    </div>
  );
}
