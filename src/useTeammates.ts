// Teammates' shared sessions for Sessions (teammates.ts): read from the team as lanes while
// Sessions shows, in the project shown or all of them, and which of them are listed by whose are
// picked. A late answer can't change another project's rows, and a failed read keeps the last.
import { useCallback, useEffect, useMemo, useState } from 'react';
import { teamLanes } from './api';
import { ageListingChain } from './boardLists';
import { AGES, type Age } from './mainViews';
import { includePerson, listsMine, teammateLanes, toggleWhose, WHOSE_START, whosePicked } from './teammates';
import { ALL_PROJECTS } from './quick';
import { strings, useStored } from './stored';
import type { Lane, Teammate } from './types';

interface Read {
  project: string;
  people: Teammate[];
  lanes: Lane[];
  error?: string;
}

const NO_LANES: Lane[] = [];

/** `personalOnly`: what narrows Sessions goes by what only your own sessions have (a device, an
 *  agent, a label), so no teammate's is listed. */
export function useTeammates(project: string, open: boolean | undefined, personalOnly: boolean) {
  const [picked, pick] = useStored('codealong.session-whose', strings, WHOSE_START as string[]);
  const [read, setRead] = useState<Read>();
  // A teammate's session shown from elsewhere (Team), by its key: listed once it's read.
  const [pending, setPending] = useState<string | null>(null);
  useEffect(() => {
    if (!open) return;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout>;
    async function again() {
      try {
        const got = await teamLanes(project === ALL_PROJECTS ? null : project);
        if (!stopped) setRead({ project, people: got.people, lanes: got.lanes });
      } catch (e) {
        if (!stopped) setRead((prior) => (prior?.project === project ? { ...prior, error: String(e) } : { project, people: [], lanes: [], error: String(e) }));
      }
      if (!stopped) timer = setTimeout(again, 6000);
    }
    void again();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [project, open]);
  const current = read?.project === project ? read : undefined;
  const people = useMemo(() => new Map((current?.people ?? []).map((p) => [p.person, p.name])), [current]);
  const all = current?.lanes ?? NO_LANES;
  const lanes = useMemo(() => teammateLanes(all, picked, people, personalOnly), [all, picked, people, personalOnly]);
  // Once it's read, the session asked for is listed: its person picked too, whoever else is.
  const found = pending ? all.find((l) => l.sessions.some((s) => s.key === pending)) : undefined;
  const mine = listsMine(picked, people);
  // What's yours, where yours are listed, else `none`: with only teammates picked, nothing of yours
  // is (your sessions, bots and archive alike).
  const yours = useCallback(<T,>(own: T, none: T): T => (mine ? own : none), [mine]);
  useEffect(() => {
    if (!found?.teammate) return;
    pick((was) => includePerson(was, found.teammate!.person));
  }, [found, pick]);
  return {
    people,
    picked: whosePicked(picked, people),
    mine,
    yours,
    lanes,
    error: current?.error,
    /** The worktree a teammate's session shown from elsewhere is in, once it's read. */
    revealed: found && pending ? { lane: found, key: pending } : null,
    reveal: (key: string) => setPending(key),
    revealDone: () => setPending(null),
    /** Lists your own again, for one of yours shown from elsewhere. */
    revealMine: () => pick((was) => (listsMine(was, people) ? was : [...was, 'mine'])),
    toggle: (id: string) => pick((was) => toggleWhose(whosePicked(was, people).length ? was : WHOSE_START, id)),
  };
}

/** A teammate's session shown from elsewhere (Team, where what's said about it led), once its lanes
 *  are read and its person picked: its row selected and in view, the age filter widened as far as
 *  it needs to list it. */
export function useTeammateReveal(team: ReturnType<typeof useTeammates>, age: Age, setAge: (age: Age) => void, select: (key: string) => void) {
  const { revealed, revealDone } = team;
  useEffect(() => {
    if (!revealed) return;
    const session = revealed.lane.sessions.filter((s) => s.key === revealed.key);
    const wider = ageListingChain(session, new Set<string>(), AGES, age, Date.now());
    if (wider) setAge(wider);
    select(`${revealed.lane.id}::${revealed.key}`);
    revealDone();
  }, [revealed, revealDone, age, setAge, select]);
}
