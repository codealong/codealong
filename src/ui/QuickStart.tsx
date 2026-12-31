// Starting a session from the quick panel's box: Start, at the right of the box's foot, and what's
// said of the start. The box is the new session: its foot (QuickBar.tsx) sets what Start starts,
// and what else could be done with what's typed is under it. Start carries ⏎ while ⏎ is its own
// and ⌘⏎, which always starts, once a row has it; its words say what isn't in the foot (whose
// helper it will be, that it's incognito), its tooltip all of it, and the line under the box what
// can't wait for a tooltip: why it can't start, or that someone may be on it already.

import { useLayoutEffect, useRef, type KeyboardEvent, type MouseEvent, type ReactNode } from 'react';
import { deviceLabel } from '../devices';
import { keysIn } from '../platform';
import { startUnderNote } from '../quickBots';
import { COMPOSE } from '../quickRows';
import { startHappens, startWhereWords, type StartPlan } from '../start';
import type { BotItem, Lane } from '../types';
import { cx, Icon, Kbd, SessionEmblem } from './primitives';
import type { AppStartChoice } from './startInApp';
import { useDismiss } from './useDismiss';
import type { UnderBotOption } from './useQuickBots';

/** What's said of a start besides its plan. */
export interface StartExtras {
  codexProjects: string[] | undefined;
  /** The app picked to take the prompt, in place of a session of Codealong's own. */
  app: AppStartChoice | null;
  /** Where it starts. */
  title: string;
  under: UnderBotOption | null;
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
  const under = x.under && !x.under.standalone && startUnderNote(x.under.bot, x.under.device);
  const apart = x.incognito && (x.named ? `Sent to ${x.named}, this isn’t incognito.` : x.prompt ? 'Kept apart from your other sessions, so there’s no one else to send it to.' : 'Kept apart from your other sessions.');
  return {
    ready,
    tip: `${lane ? `${x.title} · ${startWhereWords(lane)}` : x.title}\n${sentences([under, happens, !app && x.also])}`,
    // Why it can't, unless it's only that what it would start from is still being read.
    note: sentences([!ready && !plan.reading && happens, ...x.notes, newToCodex && 'Codex adds this folder as a project if it isn’t one yet.', apart]),
  };
}

function BotFace({ bot, size }: { bot: BotItem; size: number }) {
  return bot.face?.picture || bot.face?.emoji ? <SessionEmblem emblem={bot.face} of={bot.session ?? bot.id} size={size} /> : <Icon name="robot" size={size} />;
}

/** The two ways to start where the project has a default bot: reporting back to it, as its helper,
 *  or on its own. The keyboard is the menu's while it's open, as in the box's other menus: ↑ and ↓
 *  go between the two and ⏎ picks one, none of them reaching the rows behind it. */
function UnderMenu({ option, onPick, onLeave }: { option: UnderBotOption; onPick: (standalone: boolean) => void; onLeave: () => void }) {
  const { bot, device, standalone } = option;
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
  const line = (own: boolean, icon: ReactNode, title: string, detail: string) => (
    <button type="button" className={cx('ca-menu-item', own === standalone && 'is-on')} role="menuitemradio" aria-checked={own === standalone} onMouseDown={(e) => e.preventDefault()} onClick={() => onPick(own)}>
      {icon}
      <span className="ca-menu-label">
        <span>{title}</span>
        <span className="ca-menu-detail">{detail}</span>
      </span>
      {own === standalone && <Icon name="check" size={14} />}
    </button>
  );
  return (
    // The keyboard going elsewhere (another menu's key, a press in the box) puts it away.
    <div ref={menu} className="ca-menu ca-quick-startmenu" role="menu" aria-label="How it starts" onKeyDown={onKeyDown} onBlur={(e) => !e.currentTarget.contains(e.relatedTarget) && onLeave()}>
      {line(false, <BotFace bot={bot} size={16} />, `Under ${bot.name}`, `Reports back${device ? ` on ${deviceLabel(device.name)}` : ''} when its turn ends`)}
      {line(true, <Icon name="user" size={16} />, 'On its own', 'Reports to nobody')}
    </div>
  );
}

/** Start: what ⏎ does while `active`, else ⌘⏎'s. `under`: the bot it would report back to, with the
 *  way to start on its own beside it, in a menu that's one of the box's (`open`): one of them is up
 *  at a time, and the card makes room for it. */
export function StartButton({ active, ready, tip, under, incognito, onStart, open, onToggle, onClose, onLeave }: { active: boolean; ready: boolean; tip: string; under: UnderBotOption | null; incognito: boolean; onStart: (e: MouseEvent) => void; open: boolean; onToggle: () => void; onClose: () => void; onLeave: () => void }) {
  const wrap = useRef<HTMLDivElement>(null);
  const shown = open && !!under;
  useDismiss(wrap, onClose, { when: shown });
  const bot = under && !under.standalone ? under.bot : null;
  return (
    <div ref={wrap} className={cx('ca-quick-go', active && 'is-active', !ready && 'is-disabled')}>
      <button
        type="button"
        className="ca-quick-start"
        data-row={COMPOSE}
        aria-disabled={!ready}
        aria-label={bot ? `Start under ${bot.name}` : undefined}
        title={keysIn(`${tip}\n${active ? '⏎ or ⌘⏎' : '⌘⏎'} starts it`)}
        // The keyboard stays in the box.
        onMouseDown={(e) => e.preventDefault()}
        onClick={onStart}
      >
        <span>{incognito ? 'Start incognito' : bot ? 'Start under' : 'Start'}</span>
        {bot && <BotFace bot={bot} size={14} />}
        <Kbd keys={active ? ['⏎'] : ['⌘', '⏎']} />
      </button>
      {under && (
        <button type="button" className="ca-quick-startmore" aria-label="How it starts" aria-haspopup="menu" aria-expanded={shown} title={under.standalone ? 'Starts on its own' : `Reports back to ${under.bot.name}, or starts on its own`} onMouseDown={(e) => e.preventDefault()} onClick={onToggle}>
          <Icon name="chevron-down" size={11} stroke={2.25} />
        </button>
      )}
      {shown && (
        <UnderMenu
          option={under}
          onPick={(standalone) => {
            if (standalone !== under.standalone) under.onToggle();
            onClose();
          }}
          onLeave={onLeave}
        />
      )}
    </div>
  );
}
