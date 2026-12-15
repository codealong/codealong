// A dashboard's sections (DashboardsHost.tsx): each a card, its head saying what it is, its foot
// where it's from and when it was written (dimmed and dashed once it's stale), and what its kind
// draws: headline numbers with their lines, items in their groups, a feed, a note. A live section is
// LiveSection.tsx's, a custom one CustomSection.tsx's. An item picked shows in the panel
// (ItemPanel.tsx).

import type { CSSProperties, ReactNode } from 'react';
import { COLUMNS, dueSaid, groupItems, isStale, linkOf, SEVERITY, sinceSaid, sparkPoints, spanOf, STATUS, trendOf, urlIcon, writerWords } from '../../dashboards/model';
import { ago, agoPhrase } from '../../format';
import type { DashContent, DashEntry, DashItem, DashSection, DashStat } from '../../types';
import { Link, Markdown } from '../Markdown';
import { Button, cx, Icon } from '../primitives';
import { SessionLink, TodoLink } from '../SessionLink';

/** How many items an items section shows before Show all. */
export const ITEMS_SHOWN = 8;

/** A section's card: its head, what its kind draws, and its foot. Headline numbers across the
 *  whole dashboard need no head: each tile says what it is, and their menu floats over the row's
 *  corner. The menu shows when the card is hovered or has focus (every card has the same one), and
 *  a right-click anywhere on it opens it too. */
export function SectionCard({ s, now, kind, count, more, onMenu, children }: { s: DashSection; now: number; kind?: ReactNode; count?: string; more?: ReactNode; onMenu?: () => void; children: ReactNode }) {
  const stale = isStale(s, now);
  const span = spanOf(s.width, s.content.kind);
  const headless = s.content.kind === 'stats' && span === COLUMNS;
  const menu = (floating: boolean) => onMenu && <Button variant="ghost" size="sm" icon="dots" className={cx('ca-dash-sec-menu', floating && 'is-floating')} aria-label={`${s.title}'s menu`} title="Undo, earlier versions, remove" onClick={onMenu} />;
  return (
    <section
      className={cx('ca-dash-sec', stale && 'is-stale')}
      style={{ '--span': span } as CSSProperties}
      aria-label={s.title}
      data-section={s.id}
      onContextMenu={(e) => {
        e.preventDefault();
        onMenu?.();
      }}
    >
      {!headless && (
        <header className="ca-dash-sec-head">
          <span className="ca-dash-sec-title">{s.title}</span>
          {count && <span className="ca-dash-sec-count">{count}</span>}
          {kind}
          {menu(false)}
        </header>
      )}
      <div className="ca-dash-sec-body">{children}</div>
      {/* After the body: a stale card's body is dimmed with opacity, which paints it in the floating
          menu's layer, in page order, so a menu before it would sit under its tiles. */}
      {headless && menu(true)}
      <SectionFoot s={s} now={now} stale={stale} more={more} />
    </section>
  );
}

/** A section's foot: Show all when it has more, and where it's from and when it was written, or
 *  since when it hasn't been. A section with neither a source nor a lapse has none. */
function SectionFoot({ s, now, stale, more }: { s: DashSection; now: number; stale: boolean; more?: ReactNode }) {
  if (!more && !s.source && !stale) return null;
  const who = writerWords(s.written.by);
  const said = `Written by ${who} ${agoPhrase(s.written.at, now)}${s.source ? `, from ${s.source}` : ''}${s.staleAfter ? `. Written every ${s.staleAfter} at most` : ''}`;
  return (
    <footer className="ca-dash-sec-foot">
      {more ?? <span />}
      {(s.source || stale) && (
        <span className={cx('ca-dash-sec-by', stale && 'is-stale')} title={said}>
          {stale && <Icon name="clock" size={12} />}
          <span>{[s.source, stale ? `Not updated since ${agoPhrase(s.written.at, now)} · ${who}` : agoPhrase(s.written.at, now)].filter(Boolean).join(' · ')}</span>
        </span>
      )}
    </footer>
  );
}

/** A link as a dashboard writes it: a PR or a web page, a session or a todo, as the app shows each.
 *  In a row (`icon`), a page is its icon and a session or a todo its mark, each saying the rest on
 *  hover, so a row's words stay its own; a PR stays the chip it always is. */
export function DashLinkView({ text, icon }: { text: string; icon?: boolean }) {
  const l = linkOf(text);
  if (!l) return <span>{text}</span>;
  switch (l.kind) {
    case 'url':
      return icon ? (
        <Link url={l.url}>
          <span className="ca-dash-linkicon">
            <Icon name={urlIcon(l.url)} size={14} />
          </span>
        </Link>
      ) : (
        <Link url={l.url} />
      );
    case 'pr':
      return <Link url={l.url} />;
    case 'session':
      return <SessionLink name={l.key} unknown={icon ? <UnknownMark name="message-circle" said={l.key} /> : <code className="ca-ic">{l.key}</code>}>{icon ? '' : undefined}</SessionLink>;
    case 'todo':
      return <TodoLink id={l.id} unknown={icon ? <UnknownMark name="list-check" said={l.id} /> : <code className="ca-ic">{l.id}</code>}>{icon ? '' : undefined}</TodoLink>;
  }
}

/** A session or a todo a row links to that the window doesn't know: its kind's icon, saying what
 *  was written on hover. */
function UnknownMark({ name, said }: { name: string; said: string }) {
  return (
    <span className="ca-dash-linkicon is-unknown" title={said}>
      <Icon name={name} size={14} />
    </span>
  );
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
          <span className="ca-dash-links is-icons">
            {i.links.slice(0, 3).map((l) => (
              <DashLinkView key={l} text={l} icon />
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
          <span className="ca-dash-links is-icons">
            {e.links.map((l) => (
              <DashLinkView key={l} text={l} icon />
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
