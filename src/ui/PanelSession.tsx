// The worktrees and sessions behind a PR, a todo or a schedule, as their panels show them
// (`PanelPlaces`): as chips at first, a worktree's chip and its sessions' after it, as the lists'
// rows name them, the primary session's worktree and that session leading (`primaryFirst`); and
// with the panel's details open, drawn like the sidebar's tree (`PanelPlace`), each session under
// its worktree (`PanelSession`) with its title, then who runs it and what it's doing, as the
// Sessions view says it. A worktree on another of your Macs wears that Mac's badge in both. In
// the main window, the pointer resting on a session, chip or row, shows it in the peek beside
// the panel (`usePeekOnHover`, peek.rs `beside`), as resting on a pill of the floating bar does,
// the panel staying as it was; a click shows it in Sessions (`ShowSession`), as the peek's Main
// window button does (a schedule's, in Schedules, in its schedule's panel's place). On a row, double-click or the arrow opens it where it runs, as
// double-click does in every list, a click waiting a moment for the second, but for one on
// another Mac, which has nowhere here to open. A click on a worktree shows it in Worktrees; a
// right-click on either gives its menu.

import { createContext, useContext, useEffect, useRef, type PointerEvent as ReactPointerEvent } from 'react';
import { PEEK_AFTER_MS } from '../api';
import { absolute, ago } from '../format';
import { sessionWhy } from '../lanes';
import { useLatest } from '../latest';
import { flag, useStored } from '../stored';
import type { Lane, Session } from '../types';
import { DeviceBadge } from './DeviceBadge';
import { Button, chipHandlers, cx, HarnessChip, Icon, LaneGlyph, SessionEmblem, SessionGlyph, WorktreeChip, type ClickWait, type HoverHandlers } from './primitives';
import { ProjectSaidHere } from './ProjectSaid';

/** What the Primary tag on a todo's session means. */
export const TODO_PRIMARY = "The todo's primary session: where the work on it goes on. Sessions started for it while this one runs work alongside it.";

/** A click on one of a panel's sessions: the main window shows it in Sessions (MainPanel.tsx
 *  `showFromPanel`), a PR's card in the session's place (PrCard.tsx). */
export type ShowSession = (lane: Lane, session: Session) => void;

/** The pointer resting on one of a panel's sessions. `at` is what it rests on, its row, its chip
 *  or a review's Session link, which the main window opens the peek level with (MainPanel.tsx
 *  `peekFromPanel`). */
export type PeekSession = (lane: Lane, session: Session, at: Element) => void;

/** What the window does with a session the pointer rests on in a panel: the main window shows it
 *  in the peek. The windows that show a PR as a card (PrCard.tsx) don't say, and there a hover
 *  does nothing. */
export const PeekOnHover = createContext<PeekSession | null>(null);

/** The handlers that show a session in the peek once the pointer has rested a moment on what they
 *  go on (`PEEK_AFTER_MS`), where the window says what a hover does (`PeekOnHover`). A press, or
 *  leaving before then, shows nothing; the engine puts the peek away once the pointer has left it
 *  and what it rested on (peek.rs `watch_pointer`). One wait for all a component's sessions, as
 *  the pointer rests on one at a time. */
export function usePeekOnHover(): (lane: Lane, session: Session) => HoverHandlers {
  const peek = useLatest(useContext(PeekOnHover));
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const stop = () => {
    if (timer.current != null) clearTimeout(timer.current);
    timer.current = null;
  };
  useEffect(() => stop, []);
  return (lane, session) =>
    peek.current
      ? {
          onPointerEnter: (e: ReactPointerEvent<HTMLElement>) => {
            // Pressed on its way in: a drag, not a look.
            if (e.buttons & 1) return;
            stop();
            const at = e.currentTarget;
            timer.current = setTimeout(() => {
              timer.current = null;
              peek.current?.(lane, session, at);
            }, PEEK_AFTER_MS);
          },
          onPointerLeave: stop,
          onPointerDown: stop,
        }
      : {};
}

interface PanelSessionProps {
  lane: Lane;
  session: Session;
  now: number;
  onShow: ShowSession;
  onOpen: (lane: Lane, session: Session) => void;
  onMenu: (lane: Lane, session: Session) => void;
  /** It's the todo's or the PR's primary session: what its Primary tag says that means. */
  primary?: string;
}

export function PanelSession({ lane, session: s, now, onShow, onOpen, onMenu, primary }: PanelSessionProps) {
  // One on another of your Macs has nowhere here to open it: a click shows it at once.
  const opens = !!s.openTarget;
  // A click waiting for a second, which opens it where it runs instead, so the main window doesn't
  // go to Sessions on its way.
  const wait: ClickWait = useRef(null);
  const hover = usePeekOnHover();
  return (
    <div
      role="treeitem"
      className={cx('ca-psess', s.visitor && 'is-visitor', s.archived && 'is-archived')}
      onContextMenu={(e) => {
        e.preventDefault();
        onMenu(lane, s);
      }}
    >
      <button
        type="button"
        className="ca-psess-main"
        title={`${s.title}\nClick to show it${opens ? ' · double-click to open it where it runs' : ''}`}
        {...hover(lane, s)}
        {...chipHandlers(() => onShow(lane, s), false, opens ? { run: () => onOpen(lane, s), wait } : undefined)}
      >
        <SessionGlyph s={s} size={10} />
        <span className="ca-psess-text">
          <span className="ca-psess-line1">
            <SessionEmblem emblem={s.emblem} of={s.key} size={14} />
            <span className="ca-psess-title">{s.title}</span>
            {primary && (
              <span className="ca-tag ca-psess-primary" title={primary}>
                Primary
              </span>
            )}
            <span className="ca-tree-age" title={absolute(s.lastActivity)}>
              {ago(s.lastActivity, now)}
            </span>
          </span>
          <span className="ca-psess-line2">
            <span className="ca-tree-acct">{s.account}</span>
            <span className="ca-psess-headline">{s.visitor ?? sessionWhy(s.detail, s.headline, now)}</span>
          </span>
        </span>
      </button>
      <button type="button" className="ca-psess-open" aria-label="Open where it runs" title="Open it where it runs" disabled={!opens} onClick={() => onOpen(lane, s)}>
        <Icon name="arrow-up-right" size={12} />
      </button>
    </div>
  );
}

interface PanelPlaceProps {
  lane: Lane;
  /** The sessions listed under it. */
  sessions: Session[];
  /** What the panel says after the worktree's name: its PR or branch, how it stands. */
  note?: string | null;
  now: number;
  onShowLane: (lane: Lane) => void;
  /** A right-click on the worktree. */
  onLaneMenu: (lane: Lane) => void;
  onShowSession: ShowSession;
  onOpenSession: (lane: Lane, session: Session) => void;
  onSessionMenu: (lane: Lane, session: Session) => void;
  /** The todo's primary session, while it runs, or the PR's: its key, and what its Primary tag
   *  says that means. */
  primary?: { key: string; means: string } | null;
}

/** What a panel's worktrees and sessions do: a click shows one, a double-click (or the arrow)
 *  opens a session where it runs, and a right-click gives either's menu. */
export type PlaceActs = Pick<PanelPlaceProps, 'onShowLane' | 'onLaneMenu' | 'onShowSession' | 'onOpenSession' | 'onSessionMenu'>;

/** A worktree and its sessions in a panel, as the sidebar's tree draws them. */
export function PanelPlace({ lane, sessions, note, now, onShowLane, onLaneMenu, onShowSession, onOpenSession, onSessionMenu, primary = null }: PanelPlaceProps) {
  return (
    <div role="treeitem" aria-expanded={sessions.length > 0 ? true : undefined}>
      <div
        className="ca-tree-node"
        onContextMenu={(e) => {
          e.preventDefault();
          onLaneMenu(lane);
        }}
      >
        <button type="button" className="ca-tree-label" title={`${lane.device ? `On ${lane.device.name}: ` : ''}${lane.path}. Click to show it in Worktrees.`} onClick={() => onShowLane(lane)}>
          <LaneGlyph lane={lane} />
          <span className="ca-nav-label">{lane.callsign}</span>
          {lane.device && <DeviceBadge device={lane.device} now={now} />}
          {note && <span className="ca-tree-note">{note}</span>}
        </button>
      </div>
      {sessions.length > 0 && (
        <div className="ca-tree-children" role="group">
          {sessions.map((s) => (
            <PanelSession key={s.key} lane={lane} session={s} now={now} onShow={onShowSession} onOpen={onOpenSession} onMenu={onSessionMenu} primary={s.key === primary?.key ? primary.means : undefined} />
          ))}
        </div>
      )}
    </div>
  );
}

/** A worktree and the sessions listed under it, in a PR's or a todo's panel. */
export interface Place {
  lane: Lane;
  sessions: Session[];
  /** What the panel says of the worktree: its PR or branch, how it stands. */
  note?: string | null;
}

interface PanelPlacesProps extends Omit<PanelPlaceProps, 'lane' | 'sessions' | 'note'> {
  places: Place[];
  /** The tree, each session's title and what it's doing said; else the chips. */
  open: boolean;
  /** What a screen reader calls the list. */
  label: string;
  /** The project of the PR or todo the panel is about, which its header says, so its worktrees'
   *  chips don't say it again (ProjectSaid.tsx). */
  project?: string;
}

/** The places with the primary session's worktree first and that session first in it, the one the
 *  work goes on in; the rest keep their order. */
export function primaryFirst(places: Place[], key: string | null | undefined): Place[] {
  const at = places.findIndex((p) => p.sessions.some((s) => s.key === key));
  if (at < 0) return places;
  const p = places[at];
  const lifted = { ...p, sessions: [...p.sessions.filter((s) => s.key === key), ...p.sessions.filter((s) => s.key !== key)] };
  return [lifted, ...places.slice(0, at), ...places.slice(at + 1)];
}

/** The worktrees and sessions behind a PR or a todo: chips, or with `open` the tree. */
export function PanelPlaces({ places: given, open, label, project, now, onShowLane, onLaneMenu, onShowSession, onOpenSession, onSessionMenu, primary = null }: PanelPlacesProps) {
  const places = primaryFirst(given, primary?.key);
  // A session's chip opens the peek level with its own line, the chips wrapping.
  const hover = usePeekOnHover();
  if (open) {
    return (
      <div className="ca-tree" role="tree" aria-label={label}>
        {places.map((p) => (
          <PanelPlace
            key={p.lane.id}
            lane={p.lane}
            sessions={p.sessions}
            note={p.note}
            now={now}
            onShowLane={onShowLane}
            onLaneMenu={onLaneMenu}
            onShowSession={onShowSession}
            onOpenSession={onOpenSession}
            onSessionMenu={onSessionMenu}
            primary={primary}
          />
        ))}
      </div>
    );
  }
  return (
    <div className="ca-places" role="list" aria-label={label}>
      {places.map(({ lane, sessions, note }) => (
        <span key={lane.id} className="ca-places-group" role="listitem">
          <ProjectSaidHere project={project}>
            <WorktreeChip lane={lane} short alwaysName note={note} onShow={() => onShowLane(lane)} onMenu={() => onLaneMenu(lane)} />
          </ProjectSaidHere>
          {sessions.map((s) => {
            const main = s.key === primary?.key;
            return (
              <HarnessChip
                key={s.key}
                session={s}
                named
                className={cx(s.visitor && 'is-visitor', s.archived && 'is-archived')}
                detail={`${s.visitor ?? sessionWhy(s.detail, s.headline, now)}${main ? `\nPrimary: ${primary.means}` : ''}`}
                onShow={() => onShowSession(lane, s)}
                onMenu={() => onSessionMenu(lane, s)}
                hover={hover(lane, s)}
              >
                {main && <span className="ca-places-primary">primary</span>}
              </HarnessChip>
            );
          })}
        </span>
      ))}
    </div>
  );
}

/** Whether a panel's details are open, kept for every PR or todo as you left it, under `key`. */
export function useDetailsOpen(key: string): [boolean, () => void] {
  const [open, setOpen] = useStored(key, flag, false);
  return [open, () => setOpen((o) => !o)];
}

/** The button that opens a panel's details and closes them again. `says` is what they add, for
 *  its tooltip: "each session's title and what it's doing". */
export function DetailsButton({ open, says, onToggle, className }: { open: boolean; says: string; onToggle: () => void; className?: string }) {
  return (
    <Button
      variant="ghost"
      size="sm"
      icon={open ? 'chevron-up' : 'chevron-down'}
      aria-label="Details"
      aria-expanded={open}
      title={open ? 'Fewer details' : `More details: ${says}`}
      className={cx('ca-detailsbtn', open && 'is-on', className)}
      onClick={onToggle}
    />
  );
}
