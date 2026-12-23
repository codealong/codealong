// Only the main window owns subscriptions. Under All projects the sidebar lists every team's
// channels and people whichever view shows, so each joined team is read, on one timer for all of
// them and more slowly while Team doesn't show; what you look at is told only while it does.
import { useEffect, useRef, useState } from 'react';
import { teamCounts, teamView } from './api';
import { useLatest } from './latest';
import { ALL_PROJECTS } from './quick';
import { teamPresence, topicKey, type Destination } from './team';
import type { TeamTopic, TeamView } from './types';

export interface Place {
  project: string;
  room: string;
  to: Destination;
  message?: string;
  thread?: boolean;
  detail?: TeamTopic;
  sideReply?: string;
  /** The row of Inbox or Threads it shows beside (team.ts `InboxRow.key`), the list staying up. */
  peek?: string;
}

interface Feed { view?: TeamView | null; error?: string }

function useTeamIndex(all: boolean, shown: boolean) {
  const [counts, setCounts] = useState<Map<string, number>>();
  const [error, setError] = useState('');
  const serial = useRef(0);
  async function read() {
    const generation = ++serial.current;
    try {
      const items = await teamCounts();
      if (generation !== serial.current) return;
      setCounts(new Map(Object.entries(items)));
      setError('');
    } catch (e) {
      if (generation === serial.current) setError(String(e));
    }
  }
  const interval = !shown && counts?.size === 0 ? 60000 : 6000;
  useEffect(() => {
    if (!all) return;
    void read();
    const timer = setInterval(() => void read(), interval);
    return () => clearInterval(timer);
  }, [all, shown, interval]);
  return { counts, error: all ? error : '', read };
}

export function useTeamFeeds(scope: string, names: string[], shown: boolean, chosen: Place | null | undefined, settings: string | undefined, covered: boolean) {
  const all = scope === ALL_PROJECTS;
  const index = useTeamIndex(all, shown);
  const [feeds, setFeeds] = useState(new Map<string, Feed>());
  const serial = useRef(new Map<string, number>());
  const typing = useRef<{room: string; key: string; at: number} | null>(null);
  // The board omits projects without local worktrees. Keep its order for
  // projects it knows, then include the rest of our memberships.
  const joined = names.filter((p) => index.counts?.has(p));
  for (const p of index.counts?.keys() ?? []) if (!names.includes(p)) joined.push(p);
  const wanted = new Set(all ? joined : names.filter((p) => p === scope));
  if (settings) wanted.add(settings);
  const key = JSON.stringify([...wanted].sort());
  const single = feeds.get(scope)?.view;
  const place = chosen === undefined && single && !all
    ? { project: scope, room: single.room, to: { kind: 'channel', name: 'general' }, detail: undefined } as Place : chosen;
  const active = shown && !covered ? place?.project : undefined;
  const refresh = useLatest(async (project: string) => {
    const generation = (serial.current.get(project) ?? 0) + 1;
    serial.current.set(project, generation);
    const last = typing.current;
    const recent = last && last.room === place?.room && Date.now() - last.at < 4000 ? last.key : null;
    const presence = active === project && !document.hidden && place?.project === project
      ? teamPresence(place.to, place.detail, recent) : null;
    let next: Feed;
    try { next = { view: await teamView(project, presence ? place!.room : null, presence) }; }
    catch (e) { next = { error: String(e) }; }
    if (serial.current.get(project) === generation) setFeeds((m) => new Map(m).set(project, next));
  });
  useEffect(() => {
    const projects: string[] = JSON.parse(key);
    const requests = serial.current;
    // Keep histories only for projects this window is using. Invalidate late
    // responses too, including those for a project we just left.
    setFeeds((m) => m.size && [...m.keys()].some((p) => !projects.includes(p))
      ? new Map([...m].filter(([p]) => projects.includes(p))) : m);
    const background = projects.filter((p) => p !== active);
    const read = () => { for (const name of background) void refresh.current(name); };
    read();
    // Outside Team the sidebar's chats and badges can lag a little; inside, they're its page.
    const slow = setInterval(read, shown ? 6000 : 15000);
    const fast = active && projects.includes(active) ? () => void refresh.current(active) : undefined;
    fast?.();
    const timer = fast && setInterval(fast, 2000);
    return () => {
      clearInterval(slow);
      clearInterval(timer);
      for (const p of projects) requests.set(p, (requests.get(p) ?? 0) + 1);
    };
  }, [key, active, shown, refresh]);
  const onType = (room: string, t: TeamTopic) => {
    typing.current = t.kind === 'direct' ? null : {room, key: topicKey(t), at: Date.now()};
  };
  const reload = async (project: string, membership: boolean) => {
    await Promise.all([refresh.current(project), membership && all && index.read()]);
  };
  const loading = all && !index.error && (!index.counts || joined.some((p) => !feeds.has(p)));
  return { feeds, joined, loading, index, onType, reload, stopTyping: () => { typing.current = null; } };
}
