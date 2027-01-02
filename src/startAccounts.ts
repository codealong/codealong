// This Mac's accounts as a start or a resume offers them (`start-options`: where each can start a
// session, what its command line takes, where one of its sessions that isn't running can go on),
// read once a window needs them and kept a minute: the cards, boxes and menus that offer them
// would each ask the engine again otherwise. Another device's are asked of it and kept the same
// way, for the box of a session that's on it.

import { onReload, useReloads } from './reload';
import { useEffect, useMemo, useState } from 'react';
import { deviceStartOptions, getConfig, startOptions } from './api';
import { autoKeeps, type AutoKeeps } from './boundary';
import { autoGroupIn, autoPicksIn, withLists } from './start';
import { onStartMade } from './startsMade';
import type { AutoPick, Config, RoutingGroup, Session, SignIn, StartAccount, StartOptions } from './types';

const FRESH_MS = 60_000;

// ⌘R forgets what's kept, and a read on its way, whose answer is then not kept: the boxes that
// offer the accounts read them again (reload.ts).
let generation = 0;
onReload(() => {
  read = null;
  reading = null;
  generation += 1;
});
// Whom Auto starts next may be another by then: what's kept stands till it's read again.
onStartMade(() => {
  if (read) read = { ...read, at: 0 };
});
/** How long a box that has no start options waits to ask again (`useStartOptions`). */
const RETRY_MS = 5_000;
/** What's kept, and whether the read that answered failed (what's kept is then from before). */
type Read = { accounts: StartAccount[]; groups: RoutingGroup[]; options: StartOptions | null; failed?: boolean };
let read: (Read & { at: number }) | null = null;
let reading: Promise<Read> | null = null;

/** Reads them again once what's kept is a minute old, and resolves with what's kept. */
function refresh(): Promise<Read> {
  if (read && Date.now() - read.at < FRESH_MS) return Promise.resolve(read);
  const mine = generation;
  const asked = (reading ??= startOptions()
    .then(
      (o) => {
        const got = { at: Date.now(), accounts: withLists(o), groups: o.groups ?? [], options: o };
        // One asked for before a reload isn't kept: the reload asked again.
        if (mine === generation) read = got;
        return got;
      },
      // The last read stands, and what offers them goes without until a read works: the quick
      // panel and the main window say so when start options can't be read.
      () => ({ accounts: read?.accounts ?? [], groups: read?.groups ?? [], options: read?.options ?? null, failed: true }),
    )
    .finally(() => {
      if (mine === generation) reading = null;
    }));
  return asked;
}

/** What's kept, for a menu that's built at once; a stale list is read again meanwhile. */
export function startAccountsNow(): StartAccount[] {
  void refresh();
  return read?.accounts ?? [];
}

/** This Mac's accounts, as they're read; read only while `wanted`. */
export function useStartAccounts(wanted = true): StartAccount[] {
  const [accounts, setAccounts] = useState<StartAccount[]>(() => read?.accounts ?? []);
  useEffect(() => {
    if (!wanted) return;
    let live = true;
    void refresh().then((r) => {
      if (live) setAccounts(r.accounts);
    });
    return () => {
      live = false;
    };
  }, [wanted]);
  return accounts;
}

/** This Mac's routing groups, read alongside its accounts. */
export function useStartGroups(wanted = true): RoutingGroup[] {
  const [groups, setGroups] = useState<RoutingGroup[]>(() => read?.groups ?? []);
  useEffect(() => {
    if (!wanted) return;
    let live = true;
    void refresh().then((r) => {
      if (live) setGroups(r.groups);
    });
    return () => {
      live = false;
    };
  }, [wanted]);
  return groups;
}

/** Every start option, read alongside the accounts: for a box that starts a session as the quick
 *  panel does (useStartChoice.ts), the todo card's. Read again each minute it's wanted, and as a
 *  session is started from this window, since whom Auto and the groups would start moves. */
export function useStartOptions(wanted = true): StartOptions | null {
  const [options, setOptions] = useState<StartOptions | null>(() => read?.options ?? null);
  const reloads = useReloads();
  useEffect(() => {
    if (!wanted) return;
    let live = true;
    let again: ReturnType<typeof setTimeout> | undefined;
    // One that couldn't be read is asked again a few seconds on, for as long as it's wanted: the
    // box it's for can't start anything without.
    const ask = () =>
      void refresh().then((r) => {
        if (!live) return;
        setOptions(r.options);
        clearTimeout(again);
        again = setTimeout(ask, r.failed || !r.options ? RETRY_MS : FRESH_MS);
      });
    ask();
    const off = onStartMade(ask);
    return () => {
      live = false;
      clearTimeout(again);
      off();
    };
  }, [wanted, reloads]);
  return options;
}

/** The name of the routing group Auto starts from in `project` (start.ts `autoGroupIn`), read
 *  alongside the accounts. */
export function useAutoGroupIn(project: string | null, wanted = true): string {
  const [options, setOptions] = useState<StartOptions | null>(() => read?.options ?? null);
  useEffect(() => {
    if (!wanted) return;
    let live = true;
    void refresh().then((r) => {
      if (live) setOptions(r.options);
    });
    return () => {
      live = false;
    };
  }, [wanted]);
  return autoGroupIn(options, project);
}

/** Whom Auto would start now in `project`, in order (start.ts `autoPicksIn`). */
export function useAutoPicks(project: string | null, wanted = true): AutoPick[] {
  const options = useStartOptions(wanted);
  return useMemo(() => autoPicksIn(options, project), [options, project]);
}

/** The boundary Auto keeps to where it goes by `autoGroup` (`useAutoGroupIn`), read from the settings
 *  once; none till then. */
export function useAutoKeeps(autoGroup: string, signIns: SignIn[] | undefined, wanted = true): AutoKeeps | null {
  const [cfg, setCfg] = useState<Config | null>(null);
  useEffect(() => {
    if (!wanted) return;
    let live = true;
    getConfig().then(
      (v) => live && setCfg(v.config),
      // Unread, a bot is put where what it needs is, as with no boundary, and the page shows where.
      () => {},
    );
    return () => {
      live = false;
    };
  }, [wanted]);
  return useMemo(() => (cfg && wanted ? autoKeeps(cfg, autoGroup, signIns ?? []) : null), [cfg, wanted, autoGroup, signIns]);
}

/** What another device starts sessions on: its accounts and its routing groups. */
type DeviceRead = { accounts: StartAccount[]; groups: RoutingGroup[]; autoPicks: AutoPick[] };
const NOTHING: DeviceRead = { accounts: [], groups: [], autoPicks: [] };

/** Other devices' accounts and groups, by their short ids, and the reads under way. */
const devices = new Map<string, DeviceRead & { at: number }>();
const devicesReading = new Map<string, Promise<DeviceRead>>();

/** Asks a device for its accounts again once what's kept is a minute old. */
function refreshDevice(device: string): Promise<DeviceRead> {
  const kept = devices.get(device);
  if (kept && Date.now() - kept.at < FRESH_MS) return Promise.resolve(kept);
  let reading = devicesReading.get(device);
  if (!reading) {
    reading = deviceStartOptions(device)
      .then(
        (o) => {
          const got = { accounts: withLists(o), groups: o.groups ?? [], autoPicks: autoPicksIn(o) };
          devices.set(device, { at: Date.now(), ...got });
          return got;
        },
        // A device that can't be asked now (offline, say) offers what it did last, or nothing,
        // and the box says its sessions' models without a menu until it answers.
        () => devices.get(device) ?? NOTHING,
      )
      .finally(() => devicesReading.delete(device));
    devicesReading.set(device, reading);
  }
  return reading;
}

/** What the device whose short id is `device` starts on, as it's read; read only while `wanted`. */
function useDeviceRead(device: string | null, wanted: boolean): DeviceRead {
  const [there, setThere] = useState<{ device: string; read: DeviceRead } | null>(null);
  useEffect(() => {
    if (!wanted || !device) return;
    let live = true;
    void refreshDevice(device).then((read) => {
      if (live) setThere({ device, read });
    });
    return () => {
      live = false;
    };
  }, [wanted, device]);
  if (!device) return NOTHING;
  return there?.device === device ? there.read : (devices.get(device) ?? NOTHING);
}

/** The accounts of the device whose short id is `device` (this Mac's for null), as they're
 *  read; read only while `wanted`. */
export function useDeviceStartAccounts(device: string | null, wanted = true): StartAccount[] {
  const here = useStartAccounts(wanted && !device);
  const there = useDeviceRead(device, wanted);
  return device ? there.accounts : here;
}

/** The routing groups of the device whose short id is `device`, read alongside its accounts. */
export function useDeviceStartGroups(device: string | null, wanted = true): RoutingGroup[] {
  return useDeviceRead(device, wanted).groups;
}

/** Whom Auto would start now on the device whose short id is `device`, in no project of its own. */
export function useDeviceAutoPicks(device: string | null, wanted = true): AutoPick[] {
  return useDeviceRead(device, wanted).autoPicks;
}

/** A session's account among them: its name and harness. */
export function accountOf(accounts: StartAccount[], s: Pick<Session, 'account' | 'harness'>): StartAccount | undefined {
  return accounts.find((a) => a.name === s.account && a.harness === s.harness);
}
