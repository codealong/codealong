// The dashboards of the project a window shows (under All projects, every project's), and the one
// it shows, whole: read from the engine as the project changes and whenever one changes, here, in
// another window or from the command (dashboards/mod.rs `changed`). A change made here goes to
// the engine and is read back, so what's shown is always what the engine kept.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { dashboardGet, dashboardOp, dashboardsList, onDashboardsChanged } from '../api';
import { useLatest } from '../latest';
import { ALL_PROJECTS } from '../quick';
import { errorText } from '../report';
import { textByName, useStored } from '../stored';
import type { DashApplied, Dashboard, DashListed, DashOp } from '../types';

/** The dashboard each project shows, by project. */
const SHOWN_KEY = 'codealong.dashboard';

export interface DashboardsHandle {
  /** The project's dashboards as the sidebar lists them. */
  listed: DashListed[];
  /** Whether they've been read, so that none means the project has none. */
  read: boolean;
  /** Why they couldn't be read, or the one shown couldn't. */
  error: string | null;
  /** The one shown: the one picked last, else the first; null while the project has none. */
  shownId: string | null;
  /** The one shown, whole, once it's read. */
  dashboard: Dashboard | null;
  /** Shows one: in this project, or in `project` when the window is about to show that. */
  pick: (id: string, project?: string) => void;
  /** Makes a change in the engine, then reads what it kept; rejects with what it said. */
  apply: (op: DashOp) => Promise<DashApplied | null>;
  /** Reads the list again: how one stands with its team changed here. */
  again: () => void;
}

interface Held {
  project: string;
  listed: DashListed[];
  error: string | null;
}

export function useDashboards(project: string, on: boolean): DashboardsHandle {
  const [held, setHeld] = useState<Held | null>(null);
  const [whole, setWhole] = useState<{ dashboard: Dashboard | null; error: string | null } | null>(null);
  const [picked, setPicked] = useStored(SHOWN_KEY, textByName, {} as Record<string, string>);
  const projectNow = useLatest(project);
  // Each read's number: an answer to a read made before another's is let go, so an older answer
  // that comes in last never puts back what a newer one showed.
  const listRead = useRef(0);
  const wholeRead = useRef(0);

  const readList = useCallback(
    (p: string) => {
      const n = ++listRead.current;
      const latest = () => n === listRead.current && p === projectNow.current;
      dashboardsList(p).then(
        (listed) => latest() && setHeld({ project: p, listed, error: null }),
        // A list that doesn't read leaves what's shown, and says why.
        (e: unknown) => latest() && setHeld((h) => ({ project: p, listed: h?.project === p ? h.listed : [], error: errorText(e) })),
      );
    },
    [projectNow],
  );

  const here = held?.project === project ? held : null;
  const listed = useMemo(() => here?.listed ?? [], [here]);
  const shownId = listed.find((d) => d.id === picked[project])?.id ?? listed[0]?.id ?? null;
  const shownNow = useLatest(shownId);
  // The one shown is read again when it changed, as the list says (`updatedAt`), however it was
  // told: by its event, or a list read for another reason.
  const shownAt = listed.find((d) => d.id === shownId)?.updatedAt ?? 0;

  const readWhole = useCallback(
    (id: string | null) => {
      const n = ++wholeRead.current;
      if (!id) return setWhole(null);
      const latest = () => n === wholeRead.current && id === shownNow.current;
      dashboardGet(id).then(
        (dashboard) => latest() && setWhole({ dashboard, error: null }),
        (e: unknown) => latest() && setWhole({ dashboard: null, error: errorText(e) }),
      );
    },
    [shownNow],
  );

  useEffect(() => {
    if (on) readList(project);
  }, [on, project, readList]);
  useEffect(() => {
    if (on) readWhole(shownId);
  }, [on, shownId, shownAt, readWhole]);
  // The one shown is read again on its own change, however its time reads: two writes in one
  // millisecond leave `updatedAt` as it was. The list is read once more as the listener is up, so
  // a change between the first read and then isn't missed.
  useEffect(() => {
    if (!on) return undefined;
    return onDashboardsChanged(
      (c) => {
        if (!c.project || c.project === project || project === ALL_PROJECTS) readList(project);
        if (!c.id && shownNow.current?.startsWith('@')) readWhole(shownNow.current);
        else if (c.id === shownNow.current) readWhole(c.id);
      },
      () => readList(project),
    );
  }, [on, project, readList, readWhole, shownNow]);

  const pick = useCallback((id: string, inProject: string = project) => setPicked((p) => ({ ...p, [inProject]: id })), [project, setPicked]);

  const apply = useCallback(
    async (op: DashOp) => {
      try {
        return await dashboardOp(op);
      } finally {
        readList(projectNow.current);
        readWhole(shownNow.current);
      }
    },
    [readList, readWhole, projectNow, shownNow],
  );

  const again = useCallback(() => readList(projectNow.current), [readList, projectNow]);

  const dashboard = whole?.dashboard && whole.dashboard.id === shownId ? whole.dashboard : null;
  return { listed, read: !!here, error: here?.error ?? whole?.error ?? null, shownId, dashboard, pick, apply, again };
}
