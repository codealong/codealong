// A card's face: a worktree, session, todo or PR, rendered at varying levels of detail across
// Canvas (`compact`, two lines), Kanban (`standard`, wrapped title + slot for todo sessions),
// Map (`rich`, action beacon, 2-line summary and repo/PR/timer/helper footer), and desktop pins
// (`compact` + `is-desk`). Each host adds only where the card goes and what interaction does.

import type { CSSProperties, HTMLAttributes, ReactNode } from 'react';
import { dueWords } from '../../due';
import { ago, duration } from '../../format';
import type { RefItem } from '../../canvas/model';
import type { Pr, Session } from '../../types';
import { BranchLabel, cx, Drift, Icon, LaneGlyph, PR_ICON, PR_WORD, PrChip, Rich, SessionEmblem, SessionGlyph } from '../primitives';
import { DUE_ICON, LabelDot, TodoGlyph } from '../TodoBits';
import { DeviceBadge } from '../DeviceBadge';
import { ProviderFlagChip } from '../InsightBits';
import { sessionLine, type CardData } from './data';

/** Visual density preset shared across Board views and desktop pins. */
export type CardDetail = 'compact' | 'standard' | 'rich';

/** Extra live context rendered on a session card at `detail="rich"` (Map). */
export interface SessionCardMeta {
  action: {
    tier: 'urgent' | 'handoff' | 'decision' | 'working' | 'quiet';
    label: string;
    deadline?: string;
  };
  /** As the engine writes a line, its commands in backticks and its times to fill in (`Rich`). */
  summary: string;
  scheduleName?: string;
  pinned?: boolean;
  prs?: Pr[];
  timers?: { scheduleId: string; name: string; words: string }[];
  helpers?: { session: Session }[];
  onShelve?: () => void;
}

interface CardFaceProps {
  item: Pick<RefItem, 'ref' | 'key' | 'title'>;
  data: CardData | null;
  now: number;
  /** How much detail the card draws: `compact` (Canvas/desktop), `standard` (Kanban), `rich` (Map). */
  detail?: CardDetail;
  /** Rich session metadata shown when `detail="rich"`. */
  meta?: SessionCardMeta;
  style?: CSSProperties;
  /** More of the card's classes. */
  className?: string;
  /** Extra host attributes / pointer handlers placed directly on the card root. */
  domProps?: Omit<HTMLAttributes<HTMLDivElement>, 'className' | 'style' | 'children'> & Record<`data-${string}`, string | undefined>;
  /** Drawn under the card's lines: a Kanban todo's or desktop card's sessions. */
  children?: ReactNode;
  /** A click on the worktree's PR chip shows the PR in Codealong, and a double-click opens it on
   *  GitHub: on the desktop, Kanban or Map, where a card takes clicks. */
  onPrShow?: (pr: Pr) => void;
  onPrOpen?: (pr: Pr) => void;
}

/** A card before the board has been read: its shape, and that it's on its way. */
export function CardWaiting({ className }: { className?: string }) {
  return (
    <div className={cx('ca-cv-card', className, 'is-gone')}>
      <div className="ca-cv-l2">Reading sessions…</div>
    </div>
  );
}

/** A card's face: shared across Canvas, Kanban, Map and desktop pins. */
export function CardFace({ item, data, now, detail = 'compact', meta, style, className, domProps, children, onPrShow, onPrOpen }: CardFaceProps) {
  const detailClass = detail === 'standard' ? 'is-kanban' : detail === 'rich' ? 'is-rich' : false;
  const cls = (kind: string, extra?: string | false) => cx('ca-cv-card', `is-${kind}`, detailClass, className, extra);
  const id = `${item.ref}:${item.key}`;
  const prChip = (pr: Pr | null | undefined) => pr && <PrChip pr={pr} compact onShow={onPrShow && (() => onPrShow(pr))} onOpen={onPrOpen && (() => onPrOpen(pr))} />;
  if (!data) {
    return (
      <div {...domProps} className={cls(item.ref, 'is-gone')} style={style} data-id={id}>
        <div className="ca-cv-l1">
          <Icon name={item.ref === 'worktree' ? 'folder' : item.ref === 'pr' ? 'pr' : item.ref === 'todo' ? 'list-check' : 'terminal'} size={12} />
          <span className="ca-cv-title">{item.title ?? item.key}</span>
        </div>
        <div className="ca-cv-l2">No longer on the board</div>
        {children}
      </div>
    );
  }
  switch (data.ref) {
    case 'worktree': {
      const l = data.lane;
      return (
        // A worktree heads its column: a folder, not a status, which its sessions below show.
        <div {...domProps} className={cls('worktree', l.device && !l.device.online && 'is-away')} style={style} data-id={id}>
          <div className="ca-cv-l1">
            {(l.bay === 'review' || l.bay === 'merged') && l.pr ? <LaneGlyph lane={l} /> : <Icon name="folder" size={14} />}
            <span className="ca-cv-title ca-cv-callsign">{l.callsign}</span>
            {l.device && <DeviceBadge device={l.device} now={now} />}
            {prChip(l.pr)}
          </div>
          <div className="ca-cv-l2">
            {l.branch && l.branch !== l.callsign ? (
              <BranchLabel branch={l.branch} />
            ) : (
              <span className="ca-cv-headline">
                <Rich text={l.headline} now={now} />
              </span>
            )}
            <Drift git={l.git} />
            <span className="ca-cv-age">{ago(l.lastActivity, now)}</span>
          </div>
          {children}
        </div>
      );
    }
    case 'session': {
      const s = data.session;
      const age = s.status === 'working' && s.statusSince ? duration(s.statusSince, now) : ago(s.lastActivity, now);
      if (detail === 'rich') {
        const tier = meta?.action.tier;
        const prs = meta?.prs ?? (data.lane.pr ? [data.lane.pr] : []);
        const timers = meta?.timers ?? [];
        const helpers = meta?.helpers ?? [];
        return (
          <div {...domProps} className={cls('session', cx(`st-${s.status}`, tier && `tier-${tier}`, data.lane.device && !data.lane.device.online && 'is-away'))} style={style} data-id={id}>
            <div className="ca-cv-top">
              {meta && <span className={cx('ca-cv-beacon', `tier-${meta.action.tier}`)}>{meta.action.label}</span>}
              {meta?.action.deadline && <span className="ca-cv-deadline">{meta.action.deadline}</span>}
              {meta?.scheduleName && (
                <span className="ca-cv-sched" title={`From schedule: ${meta.scheduleName}`}>
                  <Icon name="clock" size={10} />
                </span>
              )}
              <span className="ca-cv-age">{age}</span>
              {meta?.pinned && <Icon name="pin" size={11} className="ca-cv-pin" />}
              {meta?.onShelve && (
                <button
                  type="button"
                  className="ca-cv-shelve"
                  title="Remove from board (⌫)"
                  aria-label={`Shelve ${s.title}`}
                  onPointerDown={(e) => e.stopPropagation()}
                  onClick={(e) => {
                    e.stopPropagation();
                    meta.onShelve?.();
                  }}
                >
                  <Icon name="x" size={12} />
                </button>
              )}
            </div>
            <div className="ca-cv-l1">
              <SessionGlyph s={s} size={13} />
              <SessionEmblem emblem={s.emblem} of={s.key} size={15} />
              <span className="ca-cv-title">{s.title}</span>
              {data.lane.device && <DeviceBadge device={data.lane.device} now={now} />}
            </div>
            <div className="ca-cv-summary">
              <Rich text={meta ? meta.summary : sessionLine(s)} now={now} />
            </div>
            <div className="ca-cv-foot">
              <span className="ca-cv-chip">{data.lane.repo || data.lane.callsign}</span>
              {s.hostApp && <span className="ca-cv-chip">{s.hostApp.name}</span>}
              {prs.slice(0, 1).map((pr) => (
                <PrChip key={pr.url} pr={pr} compact onShow={onPrShow && (() => onPrShow(pr))} onOpen={onPrOpen && (() => onPrOpen(pr))} />
              ))}
              <ProviderFlagChip session={s} />
              {timers.slice(0, 1).map((t) => (
                <span key={t.scheduleId} className="ca-cv-timer" title={`${t.name}${timers.length > 1 ? ` (+${timers.length - 1} more)` : ''}`}>
                  <Icon name="alarm" size={11} />
                  {t.words}
                  {timers.length > 1 ? ` +${timers.length - 1}` : ''}
                </span>
              ))}
              {helpers.length > 0 && (
                <span className="ca-cv-chip is-muted" title={helpers.map((h) => h.session.title).join(', ')}>
                  +{helpers.length}
                </span>
              )}
              <span className="ca-cv-account">{s.account}</span>
            </div>
            {children}
          </div>
        );
      }
      return (
        <div {...domProps} className={cls('session', cx(`st-${s.status}`, data.lane.device && !data.lane.device.online && 'is-away'))} style={style} data-id={id}>
          <div className="ca-cv-l1">
            <SessionGlyph s={s} />
            <SessionEmblem emblem={s.emblem} of={s.key} size={16} />
            <span className="ca-cv-title">{s.title}</span>
            <span className="ca-cv-age">{age}</span>
          </div>
          <div className="ca-cv-l2">
            {data.lane.device && <DeviceBadge device={data.lane.device} now={now} />}
            <span className="ca-cv-account">
              <Icon name={s.hostApp || s.surface !== 'cli' ? 'app' : 'terminal'} size={11} />
              {s.account}
            </span>
            {s.hostApp && <span className="ca-cv-chip">{s.hostApp.name}</span>}
            <span className="ca-cv-headline">
              <Rich text={sessionLine(s)} now={now} />
            </span>
            <ProviderFlagChip session={s} />
            {prChip(data.lane.pr)}
          </div>
          {children}
        </div>
      );
    }
    case 'todo': {
      const t = data.todo;
      const due = t.due && t.status !== 'done' ? dueWords(t.due, now) : null;
      return (
        <div {...domProps} className={cls('todo', `td-${t.status}`)} style={style} data-id={id}>
          <div className="ca-cv-l1">
            <TodoGlyph status={t.status} waiting={data.section ? data.section === 'waiting' : !!t.waiting} review={data.section ? data.section === 'review' : !!t.review && t.status === 'in-progress'} />
            <span className="ca-cv-title">{t.title || 'Untitled'}</span>
          </div>
          <div className="ca-cv-l2">
            {due && (
              <span className={`ca-cv-due is-${due.tone}`} title={`Due ${due.long}`}>
                <Icon name={DUE_ICON} size={11} />
                {due.text}
              </span>
            )}
            <span className="ca-cv-headline">
              {data.sessions.length > 0
                ? `${data.sessions.length} ${data.sessions.length === 1 ? 'session' : 'sessions'}${data.lane ? ` · ${data.lane.callsign}` : ''}`
                : data.lane
                  ? data.lane.callsign
                  : 'Todo'}
            </span>
            {/* At the line's end, away from the box: a swatch is square too. */}
            {data.labels.length > 0 && (
              <span className="ca-cv-labels" title={data.labels.map((l) => l.name).join(', ')}>
                {data.labels.slice(0, 4).map((l) => (
                  <LabelDot key={l.id} label={l} />
                ))}
              </span>
            )}
          </div>
          {children}
        </div>
      );
    }
    case 'pr': {
      const p = data.pr;
      return (
        <div {...domProps} className={cls('pr', `pr-${p.state}`)} style={style} data-id={id}>
          <div className="ca-cv-l1">
            <span className={cx('ca-lane-pricon', `ca-pr--${p.state}`)}>
              <Icon name={PR_ICON[p.state]} size={13} stroke={1.75} />
            </span>
            <span className="ca-cv-title">
              <span className="ca-cv-num">#{p.number}</span> {p.title}
            </span>
          </div>
          <div className="ca-cv-l2">
            <span>{PR_WORD[p.state]}</span>
            {p.checks.failed > 0 && <span className="ca-cv-bad">{p.checks.failed} failing</span>}
            <span className="ca-cv-age">{ago(p.updatedAt, now)}</span>
          </div>
          {children}
        </div>
      );
    }
  }
}
