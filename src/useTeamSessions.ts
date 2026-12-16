// Sessions needs the roster and the public session index, even in All projects.
// Poll only while the list is open. A late answer can't change another project's rows.
import { useEffect, useMemo, useState } from 'react';
import { teamSessions } from './api';
import { facetsOn, teamSessionList, toggleSessionPerson, type Facets } from './boardLists';
import type { DeviceFilter } from './devices';
import type { Filter } from './lanes';
import { ALL_PROJECTS } from './quick';
import { strings, useStored } from './stored';
import type { TeamSessions } from './types';

export function useTeamSessions(project: string, open: boolean | undefined, query: string,
  cutoff: number, filters: readonly Filter[], facets: Facets, devices: DeviceFilter) {
  const [chosen, choose] = useStored('codealong.session-people', strings, [] as string[]);
  const [index, setIndex] = useState<{project: string; feeds: TeamSessions[]; error?: string}>();
  useEffect(() => {
    if (!open) { setIndex(undefined); return; }
    let stopped = false;
    let timer: ReturnType<typeof setTimeout>;
    async function read() {
      try {
        const feeds = await teamSessions(project === ALL_PROJECTS ? null : project);
        if (!stopped) setIndex({project, feeds});
      } catch (e) {
        if (!stopped) setIndex((prior) => ({
          project, feeds: prior?.project === project ? prior.feeds : [], error: String(e),
        }));
      }
      if (!stopped) timer = setTimeout(read, 6000);
    }
    void read();
    return () => { stopped = true; clearTimeout(timer); };
  }, [project, open]);
  const active = open && index?.project === project ? index : undefined;
  const list = useMemo(() => {
    const feeds = (active?.feeds ?? []).filter((f) => project === ALL_PROJECTS || f.project === project);
    return teamSessionList(feeds, chosen, query, cutoff, filters, devices.length > 0 || facetsOn(facets, 'sessions').length > 0);
  }, [active, project, chosen, query, cutoff, filters, devices, facets]);
  // A reveal can come from a different view, before the index has loaded.
  // Consult the saved selection even when no people are currently listed.
  const revealMine = () => {
    if (chosen.length && !chosen.includes('mine')) choose([]);
  };
  return {...list, error: active?.error, revealMine, toggle: (id: string) => choose(toggleSessionPerson(list.picked, id))};
}
