// The sessions behind a PR, a todo or a schedule, and a worktree's, as their panels list them
// (`PanelSessions`): a line each under the header (a worktree's, under a heading of their own), as a session's header lists what came of it, and by the same rules
// (lineage.ts `workTree`): the primary session first, then what waits on you, with what's finished
// folded under Show N finished. They're side by side, since none came of the PR or the todo; one
// hangs from another only where that one started it. The header's line says the worktree the work is
// in (`home`), and a line says its own only where it's another, or on another of your Macs. In
// the main window, the pointer resting on a session shows it in the peek beside
// the panel (`usePeekOnHover`, peek.rs `beside`), as resting on a pill of the floating bar does,
// the panel staying as it was; a click shows it in Sessions (`ShowSession`), as the peek's Main
// window button does (a schedule's, in Schedules, in its schedule's panel's place), and a
// double-click opens it where it runs, as it does in every list, a click waiting a moment for the
// second, but for one on another Mac, which has nowhere here to open. A click on a worktree shows
// it in Worktrees; a right-click on either gives its menu. A teammate's session (a PR's) says whose
// it is where another's worktree would be, since theirs is no place here, and no peek shows it.
//
// `PanelSession` is one session on two lines, who runs it and what it's doing under its title: the
// card of a link to it (SessionLink.tsx) or to its PR (PrLink.tsx), where nothing else says so.

import { createContext, useContext, useEffect, useRef, useState, type PointerEvent as ReactPointerEvent, type ReactNode } from 'react';
import { PEEK_AFTER_MS } from '../api';
import { absolute, ago, duration } from '../format';
import { HARNESS_WORD } from '../harness';
import { sessionWhy } from '../lanes';
import { useLatest } from '../latest';
import { kinWaits, originWord, workTree, type WorkRow } from '../lineage';
import type { Lane, Session } from '../types';
import { TeammateBadge } from './DeviceBadge';
import { FlagChip } from './InsightBits';
import { FinishedFold, KinIcon, KinList } from './KinList';
import { LaneName } from './LaneName';
import { chipHandlers, cx, Icon, SessionEmblem, SessionGlyph, STATUS_WORD, type ClickWait, type HoverHandlers } from './primitives';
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

/** What a panel's worktrees and sessions do: a click shows one, a double-click opens a session where
 *  it runs, and a right-click gives either's menu. */
export interface PlaceActs {
  onShowLane: (lane: Lane) => void;
  onLaneMenu: (lane: Lane) => void;
  onShowSession: ShowSession;
  onOpenSession: (lane: Lane, session: Session) => void;
  onSessionMenu: (lane: Lane, session: Session) => void;
}

/** A worktree and the sessions listed in it, behind a PR or a todo. */
export interface Place {
  lane: Lane;
  sessions: Session[];
  /** What the panel says of the worktree: its PR or branch, how it stands. */
  note?: string | null;
}

interface PanelSessionsProps extends PlaceActs {
  places: Place[];
  /** What a screen reader calls the list. */
  label: string;
  /** The project of the PR or todo the panel is about, which its header says, so its worktrees
   *  don't say it again (ProjectSaid.tsx). */
  project?: string;
  now: number;
  /** The worktree the header's line says, which its sessions' lines leave out. */
  home?: string | null;
  /** The todo's primary session, while it runs, or the PR's: its key, and what that means. */
  primary?: { key: string; means: string } | null;
  /** Kept in sight though it's finished (a schedule's latest run). */
  keeps?: (key: string) => boolean;
  /** Listed after the rest under words of their own: a reusable worktree's earlier work. */
  apart?: { of: (s: Session) => boolean; says: string; title: string };
  /** What goes after Show N finished: a todo's Link. */
  children?: ReactNode;
}

/** One session's line: how it stands, its title, what it waits on you for, the worktree it's in
 *  where the header's line says another, and how long since it moved. */
function SessionLine({ row, under, goesOn, note, now, home, primary, acts }: { row: WorkRow; under: boolean; goesOn: boolean; note?: string | null; now: number; home?: string | null; primary: PanelSessionsProps['primary']; acts: PlaceActs }) {
  const { lane, session: s } = row;
  const opens = !!s.openTarget;
  // A click waiting for a second, which opens it where it runs instead, so the main window doesn't
  // go to Sessions on its way.
  const wait: ClickWait = useRef(null);
  const hover = usePeekOnHover();
  const main = s.key === primary?.key;
  const from = row.from ? `${originWord(row.from.how)} “${row.from.session.title}”\n` : '';
  const theirs = lane.teammate;
  const about = theirs
    ? `${theirs.name}’s · ${STATUS_WORD[s.status]}${s.excerpt ? `\n${s.excerpt}` : ''}`
    : `${s.account} (${HARNESS_WORD[s.harness]}) · ${s.archived ? 'Archived' : STATUS_WORD[s.status]}\n${s.visitor ?? sessionWhy(s.detail, s.headline, now)}`;
  return (
    <div
      role="listitem"
      className={cx('ca-psline', under && 'ca-sessinsp-kid', goesOn && 'goes-on', s.visitor && 'is-visitor', s.archived && 'is-archived')}
      onContextMenu={(e) => {
        e.preventDefault();
        acts.onSessionMenu(lane, s);
      }}
    >
      <button
        type="button"
        className="ca-sessinsp-kin"
        title={`${s.title}\n${about}\n${from}${main ? `Primary: ${primary?.means}\n` : ''}Click to show it${opens ? ', double-click to open it where it runs' : ''}`}
        {...hover(lane, s)}
        {...chipHandlers(() => acts.onShowSession(lane, s), false, opens ? { run: () => acts.onOpenSession(lane, s), wait } : undefined)}
      >
        {under && <span className="ca-sessinsp-elbow" aria-hidden="true" />}
        <SessionGlyph s={s} size={under ? 11 : 12} />
        <SessionEmblem emblem={s.emblem} of={s.key} size={14} />
        <span className="ca-sessinsp-kin-title">{s.title}</span>
        {row.from && <KinIcon how={row.from.how} />}
        {kinWaits(s) && <FlagChip session={s} />}
        {main && <span className="ca-psline-primary">primary</span>}
      </button>
      {theirs ? <TeammateBadge teammate={theirs} /> : lane.id !== home && <LaneName lane={lane} withDevice note={note} onShow={() => acts.onShowLane(lane)} onMenu={() => acts.onLaneMenu(lane)} />}
      <span className="ca-sessinsp-kin-age" title={absolute(s.lastActivity)}>
        {s.status === 'working' && s.statusSince ? duration(s.statusSince, now) : ago(s.lastActivity, now)}
      </span>
    </div>
  );
}

/** The sessions behind a PR, a todo or a schedule, or in a worktree, a line each. */
export function PanelSessions({ places, label, project, now, home, primary = null, keeps, apart, children, ...acts }: PanelSessionsProps) {
  const [finished, setFinished] = useState(false);
  const { shown, all, folded } = workTree(places.flatMap(({ lane, sessions }) => sessions.map((session) => ({ lane, session }))), { primary: primary?.key, keeps, apart: apart?.of });
  const rows = finished ? all : shown;
  // A worktree with no session of its own, which no line would say.
  const bare = places.filter((p) => p.sessions.length === 0 && p.lane.id !== home);
  const notes = new Map(places.map((p) => [p.lane.id, p.note]));
  const isApart = (row: WorkRow | undefined) => !!row && !!apart && [row, ...row.kids].every((r) => apart.of(r.session));
  if (rows.length + bare.length === 0 && !children) return null;
  const line = (row: WorkRow, under: boolean, goesOn: boolean) => <SessionLine key={row.session.key} row={row} under={under} goesOn={goesOn} note={notes.get(row.lane.id)} now={now} home={home} primary={primary} acts={acts} />;
  return (
    <ProjectSaidHere project={project}>
      <div className="ca-sessinsp-tree ca-pslines">
        {rows.length + bare.length > 0 && (
          <KinList label={label} rows={[...rows.flatMap((r) => [r.session.key, ...r.kids.map((k) => k.session.key)]), ...bare.map((p) => p.lane.id)]}>
            {rows.flatMap((row, at) => [
              apart && isApart(row) && !isApart(rows[at - 1]) && (
                <div key="apart" className="ca-pslines-apart" title={apart.title}>
                  {apart.says}
                </div>
              ),
              line(row, false, false),
              ...row.kids.map((kid, i) => line(kid, true, i < row.kids.length - 1)),
            ])}
            {bare.map((p) => (
              <div key={p.lane.id} role="listitem" className="ca-psline is-bare">
                <LaneName lane={p.lane} withDevice note={p.note} onShow={() => acts.onShowLane(p.lane)} onMenu={() => acts.onLaneMenu(p.lane)} />
              </div>
            ))}
          </KinList>
        )}
        {(folded.length > 0 || children) && (
          <div className="ca-pslines-foot">
            {folded.length > 0 && <FinishedFold open={finished} folded={folded.map((s) => s.title)} onToggle={() => setFinished(!finished)} />}
            {children}
          </div>
        )}
      </div>
    </ProjectSaidHere>
  );
}
