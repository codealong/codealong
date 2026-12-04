// A live section's sessions (dashboards/live.ts): the sessions on one of the project's boards, the
// work that moved on latest first, each as its status, its title, where it works and how long ago.
// A click shows it in Codealong, a double-click opens it where it lives: a click waits a moment for
// a second (`chipHandlers`), since showing it leaves this view and the second would land nowhere.

import { boardNamed, liveSessions } from '../../dashboards/live';
import type { BoardDoc } from '../../boards/model';
import type { Subject } from '../../boards/rules';
import { ago } from '../../format';
import type { Placed } from '../../lanes';
import { useRef } from 'react';
import { chipHandlers, SessionGlyph, WorktreeChip, type ClickWait } from '../primitives';

export interface LiveProps {
  board: string;
  since: string | null;
  /** The dashboard's project, whose board of that name goes first. */
  project: string;
  boards: readonly BoardDoc[];
  subjects: ReadonlyMap<string, Subject>;
  homes: ReadonlyMap<string, Placed>;
  now: number;
  onShow: (p: Placed) => void;
  onOpen: (p: Placed) => void;
}

/** What a live section draws, and how many it lists, for its head. */
export function liveOf(p: LiveProps): { doc: BoardDoc | null; rows: Placed[]; more: number } {
  const doc = boardNamed(p.boards, p.board, p.project);
  if (!doc) return { doc, rows: [], more: 0 };
  return { doc, ...liveSessions(doc, p.subjects, p.homes, p.now, p.since) };
}

export function LiveBody({ p, live }: { p: LiveProps; live: ReturnType<typeof liveOf> }) {
  if (!live.doc) return <div className="ca-dash-said">There's no board called {p.board} in this project: its writer names one of the project's boards.</div>;
  if (live.rows.length === 0) return <div className="ca-dash-said">No sessions on {live.doc.name}{p.since ? ` moved on within ${p.since}` : ''}.</div>;
  return (
    <>
      {live.rows.map((r) => (
        <LiveRow key={r.session.key} r={r} p={p} />
      ))}
      {live.more > 0 && <div className="ca-dash-said">and {live.more} more on {live.doc.name}</div>}
    </>
  );
}

export function LiveRow({ r, p }: { r: Placed; p: Pick<LiveProps, 'now' | 'onShow' | 'onOpen'> }) {
  const wait: ClickWait = useRef(null);
  return (
    <button type="button" className="ca-dash-live-row" title="Click to show it, double-click to open it where it lives" {...chipHandlers(() => p.onShow(r), false, { run: () => p.onOpen(r), wait })}>
      <SessionGlyph s={r.session} size={12} />
      <span className="ca-dash-live-title">{r.session.title || 'Untitled session'}</span>
      <span className="ca-chips">
        <WorktreeChip lane={r.lane} short />
        <span className="ca-dash-age">{ago(r.session.lastActivity, p.now)}</span>
      </span>
    </button>
  );
}
