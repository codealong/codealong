// Teammates' shared sessions for Sessions (teammates.ts): read from the team as lanes while
// Sessions or PRs shows, in the project shown or all of them, and which of them are listed by whose
// are picked. PRs lists the ones that worked on a PR whoever is picked (`prs`, `all`). A late answer
// can't change another project's rows, and a failed read keeps the last.
import { useCallback, useEffect, useMemo, useState } from 'react';
import { teamLanes } from './api';
import { ageListingChain, chainOf, revealing, sessionItemsOf } from './boardLists';
import { AGES, type Age } from './mainViews';
import { includePerson, listsMine, teammateLanes, toggleWhose, WHOSE_START, whosePicked } from './teammates';
import { ALL_PROJECTS } from './quick';
import { useLatest } from './latest';
import { strings, useStored } from './stored';
import type { Lane, TeamLanes } from './types';

interface Read extends TeamLanes {
  project: string;
  error?: string;
}

const NO_LANES: Lane[] = [];
const NO_PRS: TeamLanes['prs'] = {};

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
        // What reads as the last did stays it, so nothing is drawn again for it.
        const next: Read = { project, ...got };
        if (!stopped) setRead((prior) => (JSON.stringify(prior) === JSON.stringify(next) ? prior : next));
      } catch (e) {
        if (!stopped) setRead((prior) => (prior?.project === project ? { ...prior, error: String(e) } : { project, people: [], lanes: [], prs: {}, error: String(e) }));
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
  const revealed = useMemo(() => (found && pending ? { lane: found, key: pending } : null), [found, pending]);
  const revealDone = useCallback(() => setPending(null), []);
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
    /** Every teammate's worktree, whoever is picked. */
    all,
    /** The sessions of theirs that worked on each PR, by its key in lowercase. */
    prs: current?.prs ?? NO_PRS,
    error: current?.error,
    /** A teammate's session shown from elsewhere, by its key, till it's listed or given up. */
    pending,
    /** The worktree it's in, once it's read. */
    revealed,
    reveal: (key: string) => setPending(key),
    revealDone,
    /** Lists your own again, for one of yours shown from elsewhere. */
    revealMine: () => pick((was) => (listsMine(was, people) ? was : [...was, 'mine'])),
    toggle: (id: string) => pick((was) => toggleWhose(whosePicked(was, people).length ? was : WHOSE_START, id)),
  };
}

/** What showing a teammate's session goes by and does, as the main window has it. */
export interface TeammateReveal {
  age: Age;
  setAge: (age: Age) => void;
  /** The sessions whose helpers are listed under them (mainPrefs.ts). */
  setHelpersShownList: (f: (shown: string[]) => string[]) => void;
  /** Every row Sessions lists now, folded away or not, by key (sectionFolds.ts `activeSessionRows`). */
  listed: readonly { key: string }[];
  select: (key: string) => void;
  report: (message: string) => void;
}

/** How long a teammate's session asked for is waited on to be listed: a read of their lanes or
 *  two, then it's said that it can't be shown. */
const REVEAL_WAIT_MS = 15_000;

/** A teammate's session shown from elsewhere (Team, where what's said about it led), once its lanes
 *  are read and its person picked: the age filter widened as far as it needs, the helpers it's
 *  under opened, and its row selected once Sessions lists it, its section or group opening for it
 *  (`select`). One that isn't listed in time (no longer shared, say) is said so. */
export function useTeammateReveal(team: ReturnType<typeof useTeammates>, how: TeammateReveal) {
  const { revealed, revealDone, pending } = team;
  const ask = useLatest(how);
  useEffect(() => {
    if (!revealed) return;
    const items = sessionItemsOf([revealed.lane]);
    const item = items.find((r) => r.session.key === revealed.key);
    if (!item) return;
    const { age, setAge, setHelpersShownList } = ask.current;
    const wider = ageListingChain(chainOf(item, items).map((r) => r.session), new Set<string>(), AGES, age, Date.now());
    if (wider) setAge(wider);
    setHelpersShownList((shown) => revealing(shown, items, item));
  }, [revealed, ask]);
  const row = revealed ? `${revealed.lane.id}::${revealed.key}` : null;
  const listed = !!row && how.listed.some((r) => r.key === row);
  useEffect(() => {
    if (!row || !listed) return;
    ask.current.select(row);
    revealDone();
  }, [row, listed, ask, revealDone]);
  useEffect(() => {
    if (!pending) return;
    const timer = setTimeout(() => {
      revealDone();
      ask.current.report('That session can’t be shown here: it may no longer be shared.');
    }, REVEAL_WAIT_MS);
    return () => clearTimeout(timer);
  }, [pending, ask, revealDone]);
}
