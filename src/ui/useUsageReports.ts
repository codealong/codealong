// Read only while Analytics is open. One slow or older computer must not hold up the others,
// nor may a response to a previous filter land under a new one.

import { useEffect, useMemo, useRef, useState } from 'react';
import { analyticsReport, deviceReport, tokenReport } from '../api';
import { combinedAnalytics, combinedCost, computers, requests, type Source } from '../deviceReports';
import { useLatest } from '../latest';
import type { DeviceReport, DevicesView, Usage } from '../types';

interface Result {
  data?: DeviceReport;
  error?: string;
}

async function read(id: string, days: number, account: string | null, analytics: boolean): Promise<Result> {
  try {
    if (id !== 'here') return { data: await deviceReport(id, days, account, analytics) };
    let error: string | undefined;
    const [cost, part] = await Promise.all([
      tokenReport(days, account),
      analytics ? analyticsReport(days, account).catch((e: unknown) => { error = String(e); return null; }) : null,
    ]);
    return { data: { cost, analytics: part }, error };
  } catch (e) {
    return { error: String(e) };
  }
}

// Each computer keeps its own pending read and refresh clock across changes on the others.
function watch(id: string, days: number, name: string | null, analytics: boolean, receive: (r: Result) => void) {
  let live = true;
  let busy = false;
  const refresh = async () => {
    if (busy) return;
    busy = true;
    const result = await read(id, days, name, analytics);
    busy = false;
    if (live) receive(result);
  };
  void refresh();
  const timer = setInterval(refresh, 30_000);
  return () => {
    live = false;
    clearInterval(timer);
  };
}

export function useUsageReports(usage: Usage[], devices: DevicesView | null, picked: string, account: string | null, days: number, analyticsOn: boolean) {
  const [known, setKnown] = useState(new Map<string, string[]>());
  const linked = devices?.enabled ? devices.devices : null;
  const machines = useMemo(() => computers(usage, linked, known), [usage, linked, known]);
  const order = useMemo(() => {
    const selected = machines.filter((m) => !picked || picked === m.id);
    return [...new Set(selected.flatMap((m) => [...m.names.values()]))];
  }, [machines, picked]);
  const queries = useMemo(() => requests(machines, picked, account).map((q) => ({
    ...q, key: JSON.stringify([q.id, q.account, days, analyticsOn]),
  })), [machines, picked, account, days, analyticsOn]);
  const signature = JSON.stringify(queries.filter((q) => q.online).map((q) => q.key));
  const latest = useLatest(queries);
  const watches = useRef(new Map<string, () => void>());
  const [results, setResults] = useState(new Map<string, Result>());

  useEffect(() => {
    const active = watches.current;
    return () => {
      for (const stop of active.values()) stop();
      active.clear();
    };
  }, []);

  useEffect(() => {
    const active = watches.current;
    const wanted = latest.current.filter((q) => q.online);
    for (const [key, stop] of active) {
      if (wanted.some((q) => q.key === key)) continue;
      stop();
      active.delete(key);
    }
    setResults((prev) => prev.size === 0 ? prev : new Map([...prev].filter(([key]) => wanted.some((q) => q.key === key))));
    for (const { id, key, account: name } of wanted) {
      if (active.has(key)) continue;
      active.set(key, watch(id, days, name, analyticsOn, (result) => {
        const data = result.data;
        if (data && name === null) {
          const names = new Set([...data.cost.accounts.map((a) => a.key), ...data.cost.paying.map((p) => p.account), ...(data.analytics?.part.accounts.map((a) => a.key) ?? [])]);
          setKnown((prev) => new Map(prev).set(id, [...names].sort()));
        }
        setResults((prev) => new Map(prev).set(key, result));
      }));
    }
  }, [signature, days, analyticsOn, latest]);

  const combined = useMemo(() => {
    const sources: Source[] = [];
    const missing: string[] = [];
    const waiting: string[] = [];
    const off: string[] = [];
    for (const m of machines) {
      const query = queries.find((q) => q.id === m.id);
      if (!query) continue;
      const result = results.get(query.key);
      if (m.unlinked) missing.push(m.name + ' no longer has this computer linked.');
      else if (!m.online) missing.push(m.name + ' is offline.');
      else if (!result) waiting.push(m.name);
      else if (result.error) missing.push(m.name + ' — ' + result.error);
      if (m.online && result?.data) {
        sources.push({ computer: m, ...result.data });
        if (analyticsOn && result.data.analytics?.on === false) off.push(m.name);
      }
    }
    const report = combinedCost(sources);
    const analytics = combinedAnalytics(sources);
    return { report, analytics, waiting, missing, off };
  }, [analyticsOn, machines, queries, results]);

  // Hold the previous numbers dimmed while changing days or accounts. Never carry them over
  // to another computer selection or keep a disconnected computer in the totals.
  const scope = JSON.stringify([picked, analyticsOn, machines.map((m) => [m.id, m.online])]);
  const last = useRef({ scope, combined });
  const loading = !combined.report && combined.waiting.length > 0 && !combined.missing.length;
  useEffect(() => {
    if (!loading || last.current.scope !== scope) last.current = { scope, combined };
  }, [loading, scope, combined]);
  const shown = loading && last.current.scope === scope ? last.current.combined : combined;
  return { machines, order, ...combined, report: shown.report, analytics: shown.analytics };
}
