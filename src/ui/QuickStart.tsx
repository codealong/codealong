// Starting a session from the quick panel's box: Start, at the right of the box's foot, and what's
// said of the start. The box is the new session: its foot (QuickBar.tsx) sets what Start starts,
// and what else could be done with what's typed is under it. Start carries ⏎ while ⏎ is its own
// and ⌘⏎, which always starts, once a row has it; its words say when it's incognito, its tooltip all
// of it, the caret beside it whether you go to the session as it starts, and the line under the box
// what can't wait for a tooltip: why it can't start, or that someone may be on it already. It only
// ever starts a session of its own: a bot has one already, on settings of its own, so sending to
// one is under the box (asked 2026-12-31).

import { useLayoutEffect, useRef, type KeyboardEvent, type MouseEvent } from 'react';
import { keysIn } from '../platform';
import { COMPOSE } from '../quickRows';
import { startHappens, startWhereWords, type StartPlan } from '../start';
import type { Lane } from '../types';
import { cx, Icon, Kbd } from './primitives';
import type { AppStartChoice } from './startInApp';
import { useDismiss } from './useDismiss';

/** What's said of a start besides its plan. */
export interface StartExtras {
  codexProjects: string[] | undefined;
  /** The app picked to take the prompt, in place of a session of Codealong's own. */
  app: AppStartChoice | null;
  /** Where it starts. */
  title: string;
  incognito: boolean;
  /** The bot an `@` names, which ⏎ sends to: its session isn't incognito, whatever the box is. */
  named: string | null;
  /** What's typed is a prompt, which an incognito start keeps from everyone else. */
  prompt: boolean;
  /** Who may be on it already, the skill it runs, and the like, each a sentence or nothing. */
  notes: (string | null | undefined | false)[];
  /** What goes with it that needs no more than a mention: how files are sent. */
  also: string | false;
}

const sentences = (parts: (string | null | undefined | false)[]) => parts.map((p) => (p || '').trim()).filter(Boolean).join(' ');

/** Whether Start can start, what its tooltip says it does, and the line under the box: nothing, for
 *  most starts. In another app, that app says whether it can. */
export function startSaid(plan: StartPlan & { lane: Lane | null }, x: StartExtras): { ready: boolean; tip: string; note: string } {
  const { lane, account, place, prompted, onModel } = plan;
  const app = x.app?.selected ? x.app : null;
  const ready = app ? !app.why : !!lane && !!account && !!place;
  const happens = app ? (app.why ?? `Starts ${account}${onModel} in ${app.name}.`) : startHappens(plan);
  const newToCodex = !app && place === 'codex-app' && !prompted && !!lane && !!x.codexProjects && !x.codexProjects.includes(lane.path);
  const apart = x.incognito && (x.named ? `Sent to ${x.named}, this isn’t incognito.` : x.prompt ? 'Kept apart from your other sessions, so there’s no one else to send it to.' : 'Kept apart from your other sessions.');
  return {
    ready,
    tip: `${lane ? `${x.title} · ${startWhereWords(lane)}` : x.title}\n${sentences([happens, !app && x.also])}`,
    // Why it can't, unless it's only that what it would start from is still being read.
    note: sentences([!ready && !plan.reading && happens, ...x.notes, newToCodex && 'Codex adds this folder as a project if it isn’t one yet.', apart]),
  };
}

/** Whether a start brings the main window forward on its session, where nothing of the session's own
 *  opens (`[sessions] show_started`), and what changes it. */
export interface ShowChoice {
  on: boolean;
  onFlip: (on: boolean) => void;
}

/** Where you are once it has started. The keyboard is the menu's while it's open, as in the box's
 *  other menus: ↑ and ↓ go between the two and ⏎ picks one, none of them reaching the rows behind
 *  it. */
function ShowMenu({ on, onPick, onLeave }: { on: boolean; onPick: (on: boolean) => void; onLeave: () => void }) {
  const menu = useRef<HTMLDivElement>(null);
  const lines = () => Array.from(menu.current?.querySelectorAll<HTMLButtonElement>('[role=menuitemradio]') ?? []);
  useLayoutEffect(() => {
    menu.current?.querySelector<HTMLButtonElement>('[aria-checked=true]')?.focus();
  }, []);
  const onKeyDown = (e: KeyboardEvent) => {
    const at = lines().indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') lines()[e.key === 'ArrowDown' ? 1 : 0]?.focus();
    else if ((e.key === 'Enter' || e.key === ' ') && at >= 0) onPick(at === 1);
    else return;
    e.preventDefault();
  };
  const line = (shows: boolean, icon: string, title: string, detail: string) => (
    <button type="button" className={cx('ca-menu-item', on === shows && 'is-on')} role="menuitemradio" aria-checked={on === shows} onMouseDown={(e) => e.preventDefault()} onClick={() => onPick(shows)}>
      <Icon name={icon} size={16} />
      <span className="ca-menu-label">
        <span>{title}</span>
        <span className="ca-menu-detail">{detail}</span>
      </span>
      {on === shows ? <Icon name="check" size={14} /> : <Kbd keys={['⌥', '⌘', '⏎']} />}
    </button>
  );
  return (
    // The keyboard going elsewhere (another menu's key, a press in the box) puts it away.
    <div ref={menu} className="ca-menu ca-quick-startmenu" role="menu" aria-label="Once it starts" onKeyDown={onKeyDown} onBlur={(e) => !e.currentTarget.contains(e.relatedTarget) && onLeave()}>
      {line(false, 'eye-off', 'Stay where you are', 'It starts out of sight and joins your sessions')}
      {line(true, 'eye', 'Go to it in Codealong', 'The main window comes forward on it as it starts')}
    </div>
  );
}

/** Start: what ⏎ does while `active`, else ⌘⏎'s. `shows`: whether you go to the session as it
 *  starts, null where the place it starts in opens something of its own: the caret beside it says
 *  which, in a menu that's one of the box's (`open`): one of them is up at a time, and the card
 *  makes room for it. */
export function StartButton({ active, ready, tip, shows, incognito, onStart, open, onToggle, onClose, onLeave }: { active: boolean; ready: boolean; tip: string; shows: ShowChoice | null; incognito: boolean; onStart: (e: MouseEvent) => void; open: boolean; onToggle: () => void; onClose: () => void; onLeave: () => void }) {
  const wrap = useRef<HTMLDivElement>(null);
  const shown = open && !!shows;
  useDismiss(wrap, onClose, { when: shown });
  return (
    <div ref={wrap} className={cx('ca-quick-go', active && 'is-active', !ready && 'is-disabled')}>
      <button
        type="button"
        className="ca-quick-start"
        data-row={COMPOSE}
        aria-disabled={!ready}
        title={keysIn(`${tip}\n${active ? '⏎ or ⌘⏎' : '⌘⏎'} starts it`)}
        // The keyboard stays in the box.
        onMouseDown={(e) => e.preventDefault()}
        onClick={onStart}
      >
        <span>{incognito ? 'Start incognito' : 'Start'}</span>
        <Kbd keys={active ? ['⏎'] : ['⌘', '⏎']} />
      </button>
      {shows && (
        <button type="button" className="ca-quick-startmore" aria-label="Once it starts" aria-haspopup="menu" aria-expanded={shown} title={keysIn(shows.on ? 'Goes to it in Codealong as it starts. ⌥⌘⏎ stays where you are for one start' : 'Stays where you are as it starts. ⌥⌘⏎ goes to it for one start')} onMouseDown={(e) => e.preventDefault()} onClick={onToggle}>
          <Icon name="chevron-down" size={11} stroke={2.25} />
        </button>
      )}
      {shown && (
        <ShowMenu
          on={shows.on}
          onPick={(on) => {
            if (on !== shows.on) shows.onFlip(on);
            onClose();
          }}
          onLeave={onLeave}
        />
      )}
    </div>
  );
}
