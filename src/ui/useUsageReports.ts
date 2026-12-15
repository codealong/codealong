// Read only while Analytics is open. One slow or older computer must not hold up the others,
// nor may a response to a previous filter land under a new one.

import { useEffect, useMemo, useState } from 'react';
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

export function useUsageReports(usage: Usage[], devices: DevicesView | null, picked: string, account: string | null, days: number, analyticsOn: boolean) {
  const [known, setKnown] = useState(new Map<string, string[]>());
  const linked = devices?.enabled ? devices.devices : null;
  const machines = useMemo(() => computers(usage, linked, known), [usage, linked, known]);
  const order = useMemo(() => {
    const selected = machines.filter((m) => !picked || picked === m.id);
    return [...new Set(selected.flatMap((m) => [...m.names.values()]))];
  }, [machines, picked]);
  const queries = useMemo(() => requests(machines, picked, account), [machines, picked, account]);
  // A device feed can change many times a second. Only changes to the actual queries or
  // connectivity should start another read.
  const signature = JSON.stringify([days, analyticsOn, queries]);
  const latest = useLatest(queries);
  const [state, setState] = useState({ signature, results: new Map<string, Result>() });

  useEffect(() => {
    let live = true;
    const busy = new Set<string>();
    const refresh = () => {
      for (const { id, online, account: name } of latest.current) {
        if (!online || busy.has(id)) continue;
        busy.add(id);
        void read(id, days, name, analyticsOn).then((result) => {
          busy.delete(id);
          if (!live) return;
          const data = result.data;
          if (data && name === null) {
            const names = new Set([...data.cost.accounts.map((a) => a.key), ...data.cost.paying.map((p) => p.account), ...(data.analytics?.part.accounts.map((a) => a.key) ?? [])]);
            setKnown((prev) => new Map(prev).set(id, [...names].sort()));
          }
          setState((prev) => ({ signature, results: new Map(prev.signature === signature ? prev.results : []).set(id, result) }));
        });
      }
    };
    refresh();
    const timer = setInterval(refresh, 30_000);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [signature, days, analyticsOn, latest]);

  const combined = useMemo(() => {
    const sources: Source[] = [];
    const missing: string[] = [];
    const waiting: string[] = [];
    const off: string[] = [];
    for (const m of machines) {
      if (!queries.some((q) => q.id === m.id)) continue;
      const result = state.signature === signature ? state.results.get(m.id) : undefined;
      if (!m.online) missing.push(m.name + ' is offline.');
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
  }, [analyticsOn, machines, queries, signature, state]);

  return { machines, order, ...combined };
}
