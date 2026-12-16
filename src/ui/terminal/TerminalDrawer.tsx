// A session's terminals of Codealong's own, in a drawer under its box (terminals.rs): a strip of
// tabs, one a terminal, with + for another, and the one picked under them. Folded, it's the strip
// alone; with no terminals, nothing, until one is opened (the session's New terminal, ⌃`, or Run
// on a command). The drawer is as tall as you left it last, dragged by its top edge, in every
// session. What a box sends goes to the session, never to a terminal: the terminal takes its keys
// itself, so the drawer sits under the box rather than between it and the conversation. A session
// on another Mac has its drawer here too, of its terminals there (terminals.ts
// `useSessionTerminals`), which stay in this window: a window of their own is this Mac's.

import { useEffect, useRef, useState } from 'react';
import { errorText } from '../../report';
import { terminalPutBack, terminalWindow } from '../../api';
import { shortOf } from '../../devices';
import { useStored, type Codec } from '../../stored';
import { askingNow, closeTerminal, drawerOf, openTerminal, setDrawer, shownOf, startedAsking, terminalName, useDrawer, usePoppedTerminals } from '../../terminals';
import type { Session, TerminalGlance } from '../../types';
import { Button, cx, Icon } from '../primitives';
import { TerminalView } from './TerminalView';

const HEIGHT: Codec<number> = {
  parse: (raw) => {
    const n = Number(raw);
    return Number.isFinite(n) && n > 0 ? n : undefined;
  },
  format: (n) => String(Math.round(n)),
};
const DEFAULT_HEIGHT = 260;
const LEAST_HEIGHT = 96;

export interface TerminalDrawerProps {
  session: Session;
  /** Where a new one starts: the session's folder on this Mac; for one on another Mac, nothing,
   *  as it starts in the folder the session works in there. */
  folder: string;
  terminals: TerminalGlance[];
  /** ⌃` in a terminal: the keyboard goes back to the box. */
  onLeave: () => void;
}

/** What a tab says of how its terminal stands, beside its name. */
function stateOf(t: TerminalGlance): { word: string; tone: 'quiet' | 'busy' | 'asks' | 'failed' | 'ended' } | null {
  if (!t.running) return { word: t.exit === 0 ? 'done' : `exit ${t.exit ?? '?'}`, tone: t.exit === 0 ? 'ended' : 'failed' };
  if (t.asks) return { word: 'needs input', tone: 'asks' };
  if (t.program) return { word: t.program, tone: 'busy' };
  if (t.runner) {
    if (t.busy) return { word: 'running', tone: 'busy' };
    if (t.exit !== undefined) return { word: t.exit === 0 ? 'done' : `exit ${t.exit}`, tone: t.exit === 0 ? 'ended' : 'failed' };
  }
  return null;
}

export function TerminalDrawer({ session, folder, terminals, onLeave }: TerminalDrawerProps) {
  const sessionKey = session.key;
  const [error, setError] = useState<string | null>(null);
  const onError = (e: unknown) => setError(errorText(e));
  const drawer = useDrawer(sessionKey);
  const [height, setHeight] = useStored('terminal-drawer-height', HEIGHT, DEFAULT_HEIGHT);
  const shown = shownOf(drawer, terminals);
  const popped = usePoppedTerminals();
  const self = useRef<HTMLDivElement>(null);

  // A terminal that closed elsewhere leaves the tab it was for: the drawer shows another.
  useEffect(() => {
    if (drawer.active && !terminals.some((t) => t.id === drawer.active)) setDrawer(sessionKey, { active: terminals[terminals.length - 1]?.id ?? null });
  }, [drawer.active, terminals, sessionKey]);

  // One that opens while the session is shown (Run on a command, an agent's you allowed) or a
  // reused runner that starts a new command shows itself, leaving the keyboard where it was (no
  // `focusAt`: a terminal mounted with one takes the keyboard, and the drawer's last one would
  // stand); those it had when it was shown stay as they were.
  const seen = useRef<Map<string, number> | null>(null);
  useEffect(() => {
    const now = new Map(terminals.map((t) => [t.id, t.runAt ?? 0]));
    if (seen.current) {
      const fresh = terminals.filter((t) => {
        const prev = seen.current?.get(t.id);
        if (prev === undefined) return Date.now() - t.startedAt < 15_000;
        return !!t.runAt && t.runAt > prev && Date.now() - t.runAt < 15_000;
      });
      const last = fresh[fresh.length - 1];
      if (last && (drawerOf(sessionKey).active !== last.id || !drawerOf(sessionKey).open)) setDrawer(sessionKey, { open: true, active: last.id, focusAt: 0 });
    }
    seen.current = now;
  }, [terminals, sessionKey]);

  // One whose command stops at a question shows itself, as the drawer shows or once it asks,
  // so what it asks is in front of you; the keyboard stays where it was (⌃` takes it there).
  // Folded while it still asks, it stays folded.
  const asked = useRef(new Map<string, string>());
  useEffect(() => {
    const asking = startedAsking(terminals, asked.current);
    const last = asking[asking.length - 1];
    if (last) setDrawer(sessionKey, { open: true, active: last.id, focusAt: 0 });
    asked.current = askingNow(terminals);
  }, [terminals, sessionKey]);

  if (!terminals.length) return null;
  const open = drawer.open && !!shown;
  // Popped out into a window of its own, it's drawn there, not here too.
  const away = !!shown && popped.includes(shown.id);
  const another = () => void openTerminal(sessionKey, shown?.folder || folder).catch(onError);
  const close = (t: TerminalGlance) => void closeTerminal(t).catch(onError);
  const theirs = !!shortOf(sessionKey);
  const drag = (e: React.PointerEvent<HTMLDivElement>) => {
    const start = e.clientY;
    const from = height;
    const panel = self.current?.parentElement?.getBoundingClientRect().height ?? 800;
    const handle = e.currentTarget;
    handle.setPointerCapture(e.pointerId);
    const move = (m: PointerEvent) => setHeight(Math.min(panel * 0.8, Math.max(LEAST_HEIGHT, from + start - m.clientY)));
    const up = () => {
      handle.removeEventListener('pointermove', move);
      handle.removeEventListener('pointerup', up);
    };
    handle.addEventListener('pointermove', move);
    handle.addEventListener('pointerup', up);
  };
  return (
    <section ref={self} className={cx('ca-termdrawer', open && 'is-open')} aria-label="Terminals" style={open ? { height } : undefined}>
      {open && <div className="ca-termdrawer-grip" role="separator" aria-orientation="horizontal" aria-label="Drag to resize the terminals" onPointerDown={drag} onDoubleClick={() => setHeight(DEFAULT_HEIGHT)} />}
      <div className="ca-termdrawer-tabs" role="tablist" aria-label="Terminals">
        {terminals.map((t) => {
          const state = stateOf(t);
          const active = open && t.id === shown?.id;
          return (
            <div key={t.id} className={cx('ca-termtab', active && 'is-active', !t.running && 'is-ended')}>
              <button
                type="button"
                role="tab"
                aria-selected={active}
                className="ca-termtab-name"
                title={t.running && t.asks ? `${terminalName(t)} asks: ${t.asks}` : `${terminalName(t)} · ${t.folder}`}
                onClick={() => setDrawer(sessionKey, active ? { open: false } : { open: true, active: t.id, focusAt: Date.now() })}
              >
                <Icon name="terminal" size={12} />
                <span className="ca-termtab-label">{terminalName(t)}</span>
                {state && <span className={cx('ca-termtab-state', `is-${state.tone}`)}>{state.word}</span>}
              </button>
              <button type="button" className="ca-termtab-close" aria-label={`Close ${terminalName(t)}`} title={t.running && t.program ? `Close it, ending ${t.program}` : 'Close it'} onClick={() => close(t)}>
                <Icon name="x" size={12} />
              </button>
            </div>
          );
        })}
        <button type="button" className="ca-termdrawer-act" aria-label="New terminal" title={theirs ? 'New terminal in this session’s folder, on its machine' : 'New terminal in this session’s folder'} onClick={another}>
          <Icon name="plus" size={14} />
        </button>
        <span className="ca-termdrawer-gap" />
        {open && shown && !away && !theirs && (
          <button type="button" className="ca-termdrawer-act" aria-label="Pop it out" title="Pop it out into a window of its own" onClick={() => void terminalWindow(sessionKey, shown.id, true).catch(onError)}>
            <Icon name="picture-in-picture-on" size={14} />
          </button>
        )}
        <button type="button" className="ca-termdrawer-act" aria-label={open ? 'Fold the terminals' : 'Show the terminals'} title={open ? 'Fold the terminals' : 'Show the terminals'} onClick={() => setDrawer(sessionKey, { open: !open, focusAt: open ? drawer.focusAt : Date.now() })}>
          <Icon name={open ? 'chevron-down' : 'chevron-up'} size={14} />
        </button>
      </div>
      {error && (
        <p className="ca-term-failed" role="status">
          {error}
        </p>
      )}
      {open && shown && away && (
        <div className="ca-term-away">
          <span>It’s in a window of its own.</span>
          <Button size="sm" variant="ghost" onClick={() => void terminalWindow(sessionKey, shown.id, true).catch(onError)}>
            Show its window
          </Button>
          <Button size="sm" onClick={() => void terminalPutBack(shown.id).catch(onError)}>
            Put it back here
          </Button>
        </div>
      )}
      {open && shown && !away && <TerminalView key={shown.id} id={shown.id} focusAt={drawer.focusAt} onLeave={onLeave} session={shown.hosts ? undefined : session} />}
    </section>
  );
}
