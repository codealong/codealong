// Presentational pills for the floating bar and notch (Bar.tsx): session, folded-group, PRs,
// listening, recent, snoozed, todos, project selector, and status notes.

import type { MouseEvent, PointerEvent } from 'react';
import { plain, type Group, type WaitCounts } from '../bar';
import { dueWords } from '../due';
import { ago } from '../format';
import { loudWords, pagedWords, urgentWords } from '../raised';
import { hearingSays } from '../said';
import { snoozedWords } from '../snooze';
import type { BarItem, BarListening, BarRecent, BarReview, BarSnoozed, BarTodo, Status } from '../types';
import { cx, Icon, SessionEmblem, STATUS_WORD, StatusGlyph } from './primitives';
import { usePlaceWords, type PlaceWords } from './ProjectSaid';

export const GROUP_GLYPH: Record<Group, Status> = { needs: 'needs', unread: 'unread', working: 'working' };
export const GROUP_WORD: Record<Group, string> = { needs: 'need you', unread: 'your turn', working: 'working' };

/** The pill's class for a status: errors are red, the rest of Needs you amber. */
function tone(status: Status): string {
  return status === 'error' ? 'is-error' : `is-${status}`;
}

/** What a pill says to a screen reader; the peek shows the rest. `place` says its worktree, after
 *  its project where the bar lists every project (ProjectSaid.tsx), on the device it's on when
 *  that's another. */
function sessionLabel(i: BarItem, now: number, place: PlaceWords): string {
  const device = i.device ? `On ${i.device.name} · ` : '';
  const where = `${STATUS_WORD[i.status]} · ${device}${place(i.project, i.callsign)} · ${i.account}`;
  return [i.title, i.paged && pagedWords(i.paged, now), i.urgent && urgentWords(i.urgent), i.loud && loudWords(i.loud), where, i.detail ? plain(i.detail, now) : ''].filter(Boolean).join('. ');
}

export interface SessionPillProps {
  item: BarItem;
  now: number;
  /** The peek shows this session, or the notch does under its pills. */
  peeked?: boolean;
  /** Says the rest in a tooltip, where no peek does (docked in the notch). */
  told?: boolean;
  onOpen?: (e: MouseEvent<HTMLButtonElement>) => void;
  onMenu?: () => void;
  /** The pointer came onto the pill or moved on it. */
  onHover?: (e: PointerEvent<HTMLElement>) => void;
  onLeave?: () => void;
  /** The button went down on the pill, and the pointer moved with it down: a drag off the bar. */
  onPress?: (e: PointerEvent<HTMLElement>) => void;
  onDrag?: (e: PointerEvent<HTMLElement>) => void;
  /** Being dragged off the bar. */
  dragged?: boolean;
  measure?: boolean;
}

export function SessionPill({ item, now, peeked, told, onOpen, onMenu, onHover, onLeave, onPress, onDrag, dragged, measure }: SessionPillProps) {
  const place = usePlaceWords();
  return (
    <button
      type="button"
      className={cx('ca-hud-pill', tone(item.status), item.paged ? 'is-paged' : item.urgent && 'is-urgent', peeked && 'is-peeked', dragged && 'is-dragged')}
      aria-label={measure ? undefined : sessionLabel(item, now, place)}
      title={told && !measure && !peeked ? sessionLabel(item, now, place) : undefined}
      aria-pressed={measure ? undefined : peeked}
      data-pill={measure ? item.group : undefined}
      data-key={measure ? undefined : item.key}
      onClick={onOpen}
      onPointerDown={onPress}
      onPointerEnter={onHover}
      onPointerMove={(e) => {
        onDrag?.(e);
        onHover?.(e);
      }}
      onPointerLeave={onLeave}
      onContextMenu={
        onMenu
          ? (e) => {
              e.preventDefault();
              e.stopPropagation();
              onMenu();
            }
          : undefined
      }
    >
      <StatusGlyph status={item.status} waiting={item.waiting} title="" />
      <SessionEmblem emblem={item.emblem} of={item.key} size={14} />
      {(item.paged || item.urgent) && <Icon name={item.paged ? 'bell-ringing' : 'urgent'} size={12} />}
      <span>{item.title}</span>
      {item.device && <i className={`ca-labeldot is-${item.device.color}`} aria-hidden="true" />}
    </button>
  );
}

export function FoldPill({ group, label, title, onOpen, peeked, measure }: { group: Group; label: string; title?: string; onOpen?: (e: MouseEvent<HTMLButtonElement>) => void; peeked?: boolean; measure?: boolean }) {
  return (
    <button
      type="button"
      className={cx('ca-hud-pill', 'ca-hud-fold', `is-${group}`, peeked && 'is-peeked')}
      title={title}
      data-fold={measure ? group : undefined}
      onClick={onOpen}
      onContextMenu={
        onOpen
          ? (e) => {
              e.preventDefault();
              e.stopPropagation();
              onOpen(e);
            }
          : undefined
      }
    >
      <StatusGlyph status={GROUP_GLYPH[group]} title="" />
      <span>{label}</span>
    </button>
  );
}

export function PrsPill({ kind, prs, peeked, onOpen, measure }: { kind: 'reviews' | 'merges'; prs: BarReview[]; peeked?: boolean; onOpen?: (e: MouseEvent<HTMLButtonElement>) => void; measure?: boolean }) {
  const place = usePlaceWords();
  return (
    <button
      type="button"
      className={cx('ca-hud-pill', kind === 'merges' ? 'is-merges' : 'is-reviews', peeked && 'is-peeked')}
      title={measure ? undefined : prs.map((p) => reviewLabel(p, place)).join('\n')}
      data-reviews={measure && kind === 'reviews' ? '' : undefined}
      data-merges={measure && kind === 'merges' ? '' : undefined}
      onClick={onOpen}
      onContextMenu={
        onOpen
          ? (e) => {
              e.preventDefault();
              e.stopPropagation();
              onOpen(e);
            }
          : undefined
      }
    >
      <Icon name={kind === 'merges' ? 'merge' : 'pr'} size={12} stroke={1.75} />
      <span>
        {prs.length} {kind === 'merges' ? 'to merge' : 'to review'}
      </span>
    </button>
  );
}

/** A PR that waits on you as its menu item and tooltip line say it: its number and title, its
 *  repo (after its project, as `place` says it), who asked, and that it's a sign-off when
 *  Codealong's agent approves it. */
export function reviewLabel(p: BarReview, place: PlaceWords): string {
  return [`#${p.number} ${p.title}`, place(p.project, p.repo), p.requestedBy ? `asked by ${p.requestedBy}` : '', p.approves ? 'agent approves' : ''].filter(Boolean).join(' · ');
}

/** A session that's hearing, first on the bar for as long as it does, whatever project the bar
 *  shows: a click shows it, as a click on a session's pill does. It's this pill's alone while it
 *  listens, but when it needs you (barfeed.rs `feed`): its turns come and go every few seconds.
 *  One started ahead of its session (no key yet) is heard all the same, with nothing to show. */
export function ListeningPill({ listening: l, peeked, onOpen, measure }: { listening: BarListening; peeked?: boolean; onOpen?: () => void; measure?: boolean }) {
  return (
    <button
      type="button"
      className={cx('ca-hud-pill is-hearing', peeked && 'is-peeked')}
      title={measure || peeked ? undefined : `${hearingSays([l])}${l.key ? '\nShow it' : ''}`}
      aria-pressed={measure ? undefined : peeked}
      data-listening={measure ? '' : undefined}
      data-key={measure ? undefined : l.key}
      onClick={onOpen}
    >
      <span className="ca-live-dot" aria-hidden="true" />
      <span>{l.title}</span>
    </button>
  );
}

/** The rest of the sessions started in the last day, as one pill: a click drops a menu of them. */
export function RecentPill({ items, now, onOpen, measure }: { items: BarRecent[]; now: number; onOpen?: (e: MouseEvent<HTMLButtonElement>) => void; measure?: boolean }) {
  const place = usePlaceWords();
  return (
    <button
      type="button"
      className="ca-hud-pill is-recent"
      title={measure ? undefined : `${items.length === 1 ? '1 other session' : `${items.length} other sessions`} from the last 24 hours:\n${items.map((i) => `${i.title} · ${place(i.project, i.callsign)} · ${ago(i.since, now)}`).join('\n')}`}
      data-recent={measure ? '' : undefined}
      onClick={onOpen}
      onContextMenu={
        onOpen
          ? (e) => {
              e.preventDefault();
              e.stopPropagation();
              onOpen(e);
            }
          : undefined
      }
    >
      <Icon name="clock" size={12} stroke={1.75} />
      <span>{items.length} recent</span>
    </button>
  );
}

/** The sessions you snoozed, as one pill: a click drops a menu to open or wake them. */
export function SnoozedPill({ items, now, onOpen, measure }: { items: BarSnoozed[]; now: number; onOpen?: (e: MouseEvent<HTMLButtonElement>) => void; measure?: boolean }) {
  const place = usePlaceWords();
  return (
    <button
      type="button"
      className="ca-hud-pill is-snoozed"
      title={measure ? undefined : `${items.length === 1 ? '1 session' : `${items.length} sessions`} snoozed, back on the bar when their time comes:\n${items.map((i) => `${i.title} · ${place(i.project, i.callsign)} · until ${snoozedWords(i, now)}`).join('\n')}`}
      data-snoozed={measure ? '' : undefined}
      onClick={onOpen}
      onContextMenu={
        onOpen
          ? (e) => {
              e.preventDefault();
              e.stopPropagation();
              onOpen(e);
            }
          : undefined
      }
    >
      <Icon name="moon" size={12} stroke={1.75} />
      <span>{items.length} snoozed</span>
    </button>
  );
}

/** The todos due (`waits` due), or ready to start, as one pill beside the reviews: in the notch a
 *  click shows the first of them under the pills, its card there to start it from
 *  (NotchTodo.tsx); on the floating bar it opens the quick panel ready to start one (the only
 *  one, or the one picked from its menu). */
export function TodosPill({ todos, waits = 'ready', peeked, onOpen, onMenu, measure }: { todos: BarTodo[]; waits?: 'due' | 'ready'; peeked?: boolean; onOpen?: (e: MouseEvent<HTMLButtonElement>) => void; onMenu?: (e: MouseEvent<HTMLButtonElement>) => void; measure?: boolean }) {
  const place = usePlaceWords();
  const many = todos.length === 1 ? '1 todo' : `${todos.length} todos`;
  return (
    <button
      type="button"
      className={cx('ca-hud-pill', waits === 'due' ? 'is-due' : 'is-todos', peeked && 'is-peeked')}
      title={measure ? undefined : `${many} ${waits === 'due' ? (todos.length === 1 ? 'is due' : 'are due') : 'ready to start'}:\n${todos.map((t) => todoLabel(t, place)).join('\n')}`}
      data-todos={measure && waits === 'ready' ? '' : undefined}
      data-due={measure && waits === 'due' ? '' : undefined}
      onClick={onOpen}
      onContextMenu={
        onMenu
          ? (e) => {
              e.preventDefault();
              e.stopPropagation();
              onMenu(e);
            }
          : undefined
      }
    >
      <Icon name={waits === 'due' ? 'calendar-due' : 'list-check'} size={12} stroke={1.75} />
      <span>
        {todos.length} {waits}
      </span>
    </button>
  );
}

/** A todo as its menu item and tooltip line say it: its title, where it starts, and when it's
 *  due. */
export function todoLabel(t: BarTodo, place: PlaceWords): string {
  const where = t.callsign ? place(t.project, t.callsign) : t.project;
  const due = t.due ? dueWords(t.due, Date.now())?.text : undefined;
  return [t.title || 'Untitled', where, due && due[0].toLowerCase() + due.slice(1)].filter(Boolean).join(' · ');
}

/** The project the bar shows, beside the mark. Other projects' sessions that need you badge it,
 *  and their finished turns put a dot on it, so nothing waits unseen behind it. */
export function ProjectButton({ name, others, open, onOpen, measure }: { name: string; others: WaitCounts; open?: boolean; onOpen?: (e: MouseEvent<HTMLButtonElement>) => void; measure?: boolean }) {
  const note = others.needs > 0 ? `${others.needs} in other projects ${others.needs === 1 ? 'needs' : 'need'} you` : others.unread > 0 ? `${others.unread} finished in other projects` : '';
  return (
    <button
      type="button"
      className="ca-hud-project"
      title={measure ? undefined : `Project the bar shows${note ? `. ${note}.` : ''}`}
      aria-haspopup="menu"
      aria-expanded={open}
      data-project={measure ? '' : undefined}
      onClick={onOpen}
      onContextMenu={
        onOpen
          ? (e) => {
              e.preventDefault();
              e.stopPropagation();
              onOpen(e);
            }
          : undefined
      }
    >
      <span>{name}</span>
      {others.needs > 0 ? <span className="ca-projswitch-badge">{others.needs}</span> : others.unread > 0 ? <span className="ca-projswitch-dot" /> : null}
      <Icon name="chevron-down" size={12} />
    </button>
  );
}

/** What went wrong opening something, or what a send from the peek did that you should know
 *  (the prompt is on the clipboard, say), in the place of the pill it came from. A click clears it. */
export function NotePill({ message, tone: kind, onDismiss, measure }: { message: string; tone: 'error' | 'info'; onDismiss?: () => void; measure?: boolean }) {
  return (
    <button
      type="button"
      className={`ca-hud-pill ${kind === 'error' ? 'is-failed' : 'is-info'}`}
      role={measure ? undefined : kind === 'error' ? 'alert' : 'status'}
      title={measure ? undefined : message}
      data-note={measure ? '' : undefined}
      onClick={onDismiss}
    >
      <Icon name={kind === 'error' ? 'alert' : 'check'} size={12} stroke={1.75} />
      <span>{message}</span>
    </button>
  );
}

/** Where a menu dropped from a pill goes: under its left edge. */
export function below(e: MouseEvent<HTMLElement>): { x: number; y: number } {
  const r = e.currentTarget.getBoundingClientRect();
  return { x: r.left, y: r.bottom + 4 };
}
