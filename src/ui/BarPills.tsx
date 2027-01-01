// What the floating bar and the notch show beside the line of what waits on you (QueueLine.tsx): a
// pill for each session that's hearing, the counts of what isn't on the line (snoozed, recent, todos
// ready to start), the project button and notes; and what each thing on the bar says in words.

import type { MouseEvent } from 'react';
import { plain, type WaitCounts } from '../bar';
import { dueWords } from '../due';
import { ago } from '../format';
import { loudWords, pagedWords, urgentWords } from '../raised';
import { hearingSays } from '../said';
import { snoozedWords } from '../snooze';
import type { BarItem, BarListening, BarRecent, BarReview, BarSnoozed, BarTodo, Emblem } from '../types';
import { cx, Icon, SessionEmblem, STATUS_WORD } from './primitives';
import { usePlaceWords, type PlaceWords } from './ProjectSaid';

/** What a session on the bar says to a screen reader; the peek shows the rest. `place` says its worktree, after
 *  its project where the bar lists every project (ProjectSaid.tsx), on the device it's on when
 *  that's another. */
export function sessionLabel(i: BarItem, now: number, place: PlaceWords): string {
  const device = i.device ? `On ${i.device.name} · ` : '';
  const where = `${STATUS_WORD[i.status]} · ${device}${place(i.project, i.callsign)} · ${i.account}`;
  return [i.title, i.paged && pagedWords(i.paged, now), i.urgent && urgentWords(i.urgent), i.loud && loudWords(i.loud), where, i.detail ? plain(i.detail, now) : ''].filter(Boolean).join('. ');
}

/** A PR that waits on you as its menu item and tooltip line say it: its number and title, its
 *  repo (after its project, as `place` says it), who asked, and that it's a sign-off when
 *  Codealong's agent approves it. */
export function reviewLabel(p: BarReview, place: PlaceWords): string {
  return [`#${p.number} ${p.title}`, place(p.project, p.repo), p.requestedBy ? `asked by ${p.requestedBy}` : '', p.approves ? 'agent approves' : ''].filter(Boolean).join(' · ');
}

/** A session that's hearing, first on the bar for as long as it does, whatever project the bar
 *  shows: a click shows it, as a click on a session on the line does. It's this pill's alone while it
 *  listens, but when it needs you (barfeed.rs `feed`): its turns come and go every few seconds.
 *  One started ahead of its session (no key yet) is heard all the same, with nothing to show. */
export function ListeningPill({ listening: l, peeked, onOpen }: { listening: BarListening; peeked?: boolean; onOpen: () => void }) {
  return (
    <button
      type="button"
      className={cx('ca-hud-pill is-hearing', peeked && 'is-peeked')}
      title={peeked ? undefined : `${hearingSays([l])}${l.key ? '\nShow it' : ''}`}
      aria-pressed={peeked}
      data-key={l.key}
      onClick={onOpen}
    >
      <span className="ca-live-dot" aria-hidden="true" />
      <span>{l.title}</span>
    </button>
  );
}

type Opens = (e: MouseEvent<HTMLButtonElement>) => void;

/** What isn't on the line, by its glyph and how many there are, set apart after it. A click opens
 *  it, and so does a right-click, or its own menu with `onMenu`. */
function AsideCount({ kind, icon, n, words, title, shown, onOpen, onMenu = onOpen }: { kind: string; icon: string; n: number; words: string; title: string; shown?: boolean; onOpen: Opens; onMenu?: Opens }) {
  return (
    <button
      type="button"
      className={cx('ca-quiet', 'ca-hud-aside', `is-${kind}`, shown && 'is-shown')}
      aria-label={`${n} ${words}`}
      title={title}
      onClick={onOpen}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        onMenu(e);
      }}
    >
      <Icon name={icon} size={12} stroke={1.75} />
      <span>{n}</span>
    </button>
  );
}

/** The rest of the sessions started in the last day: a click drops a menu of them. */
export function RecentCount({ items, now, onOpen }: { items: BarRecent[]; now: number; onOpen: Opens }) {
  const place = usePlaceWords();
  const title = `${items.length === 1 ? '1 other session' : `${items.length} other sessions`} from the last 24 hours:\n${items.map((i) => `${i.title} · ${place(i.project, i.callsign)} · ${ago(i.since, now)}`).join('\n')}`;
  return <AsideCount kind="recent" icon="clock" n={items.length} words="recent" title={title} onOpen={onOpen} />;
}

/** The sessions you snoozed: a click drops a menu to open or wake them. */
export function SnoozedCount({ items, now, onOpen }: { items: BarSnoozed[]; now: number; onOpen: Opens }) {
  const place = usePlaceWords();
  const title = `${items.length === 1 ? '1 session' : `${items.length} sessions`} snoozed, back on the bar when their time comes:\n${items.map((i) => `${i.title} · ${place(i.project, i.callsign)} · until ${snoozedWords(i, now)}`).join('\n')}`;
  return <AsideCount kind="snoozed" icon="moon" n={items.length} words="snoozed" title={title} onOpen={onOpen} />;
}

/** The todos ready to start: in the notch a click shows the first of them under the line, its card
 *  there to start it from (NotchTodo.tsx); on the floating bar it opens the quick panel ready to
 *  start one (the only one, or the one picked from its menu). */
export function ReadyCount({ todos, shown, onOpen, onMenu }: { todos: BarTodo[]; shown: boolean; onOpen: Opens; onMenu: Opens }) {
  const place = usePlaceWords();
  const title = `${todos.length === 1 ? '1 todo' : `${todos.length} todos`} ready to start:\n${todos.map((t) => todoLabel(t, place)).join('\n')}`;
  return <AsideCount kind="ready" icon="list-check" n={todos.length} words="ready to start" title={title} shown={shown} onOpen={onOpen} onMenu={onMenu} />;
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
export function ProjectButton({ name, others, open, onOpen }: { name: string; others: WaitCounts; open: boolean; onOpen: Opens }) {
  const note = others.needs > 0 ? `${others.needs} in other projects ${others.needs === 1 ? 'needs' : 'need'} you` : others.unread > 0 ? `${others.unread} finished in other projects` : '';
  return (
    <button
      type="button"
      className="ca-quiet ca-hud-project"
      title={`Project the bar shows${note ? `. ${note}.` : ''}`}
      aria-haspopup="menu"
      aria-expanded={open}
      onClick={onOpen}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        onOpen(e);
      }}
    >
      <span>{name}</span>
      {others.needs > 0 ? <span className="ca-projswitch-badge">{others.needs}</span> : others.unread > 0 ? <span className="ca-projswitch-dot" /> : null}
      <Icon name="chevron-down" size={12} />
    </button>
  );
}

/** What went wrong opening something, or what a send from the peek did that you should know
 *  (the prompt is on the clipboard, say), at the end of the bar, with the emblem of what it's
 *  about (`of`) when that's a session, and its title in the tooltip. A click clears it. */
export function NotePill({ message, tone: kind, of, onDismiss }: { message: string; tone: 'error' | 'info'; of?: { key: string; title: string; emblem?: Emblem }; onDismiss: () => void }) {
  return (
    <button type="button" className={`ca-hud-pill ${kind === 'error' ? 'is-failed' : 'is-info'}`} role={kind === 'error' ? 'alert' : 'status'} title={[of?.title, message].filter(Boolean).join('\n')} onClick={onDismiss}>
      <Icon name={kind === 'error' ? 'alert' : 'check'} size={12} stroke={1.75} />
      {of?.emblem && <SessionEmblem emblem={of.emblem} of={of.key} size={14} />}
      <span>{message}</span>
    </button>
  );
}

/** Where a menu dropped from something on the bar goes: under its left edge. */
export function below(e: MouseEvent<HTMLElement>): { x: number; y: number } {
  const r = e.currentTarget.getBoundingClientRect();
  return { x: r.left, y: r.bottom + 4 };
}
