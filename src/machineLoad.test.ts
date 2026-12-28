import { describe, expect, it } from 'vitest';
import { byteRate, calmerMachine, diskBytes, repoOnMachine, loadAlert, loadHead, loadMeters, loadNumbers, loadSays, loadSentence, loadSummary, loadWorst, meterNote } from './machineLoad';
import { repoKey } from './quick';
import * as fx from './testing/fixtures';
import type { DeviceView, Lane, Load, LoadLevel } from './types';

const load = (level: LoadLevel, perCpu: number | null = level === 'calm' ? 0.3 : level === 'busy' ? 2 : 27): Load => ({ level, perCpu, cpus: 10, memoryFree: 40, memoryShort: false });

const mac = (short: string, name: string, l: Load | null, over: Partial<DeviceView> = {}): DeviceView => ({
  key: short.repeat(4),
  short,
  name,
  color: 'teal',
  online: true,
  via: 'tailscale',
  since: 0,
  lastSeen: null,
  remoteControl: true,
  app: '0.25.0',
  linkedBack: true,
  loading: false,
  usage: [],
  kind: 'mac',
  load: l,
  ...over,
});

// This machine's lanes, and another machine's, which come with `@<short>:` before their ids.
const here: Lane[] = [fx.lane({ id: '/r/app', project: 'Acme', repo: 'app' }), fx.lane({ id: '/r/chats', project: 'Acme', repo: 'chats', startsChats: true })];
const there = (short: string, repo = 'app'): Lane[] => [fx.lane({ id: `@${short}:/m/${repo}`, project: 'Acme', repo, repoSlug: `acme/${repo}` }), fx.lane({ id: `@${short}:/m/chats`, project: 'Acme', repo: 'chats', repoSlug: null, startsChats: true })];

describe('the machine the quick panel offers', () => {
  it('is a calm one with the repo, while the start goes to a strained one', () => {
    const offered = calmerMachine({ on: null, lane: here[0] }, { name: 'MacBook', load: load('strained'), lanes: here }, [mac('aa', 'Mac mini', load('calm'))], there('aa'));
    expect(offered?.on).toBe('aa');
    expect(offered?.name).toBe('Mac mini');
    expect(offered?.lane.id).toBe('@aa:/m/app');
  });

  it('is none while the start goes to a machine that isn’t strained', () => {
    for (const l of [load('calm'), load('busy'), null]) expect(calmerMachine({ on: null, lane: here[0] }, { name: 'MacBook', load: l, lanes: here }, [mac('aa', 'Mac mini', load('calm'))], there('aa'))).toBeNull();
  });

  it('is never a busy or strained machine, nor one whose load isn’t known', () => {
    for (const l of [load('busy'), load('strained'), null]) expect(calmerMachine({ on: null, lane: here[0] }, { name: 'MacBook', load: load('strained'), lanes: here }, [mac('aa', 'Mac mini', l)], there('aa'))).toBeNull();
  });

  it('needs the same repo there, or chats for a chat, and a repo picked', () => {
    const strained = { name: 'MacBook', load: load('strained'), lanes: here };
    expect(calmerMachine({ on: null, lane: here[0] }, strained, [mac('aa', 'Mac mini', load('calm'))], there('aa', 'web'))).toBeNull();
    expect(calmerMachine({ on: null, lane: here[1] }, strained, [mac('aa', 'Mac mini', load('calm'))], there('aa', 'web'))?.lane.id).toBe('@aa:/m/chats');
    expect(calmerMachine({ on: null, lane: null }, strained, [mac('aa', 'Mac mini', load('calm'))], there('aa'))).toBeNull();
  });

  it('goes by the GitHub repo, not the name each machine gives it, and prefers its main checkout', () => {
    const strained = { name: 'MacBook', load: load('strained'), lanes: here };
    const from = fx.lane({ id: '/r/api', project: 'Acme', repo: 'api', repoSlug: 'northwind/api' });
    const other = fx.lane({ id: '@aa:/m/api', project: 'Acme', repo: 'api', repoSlug: 'kestrel/api' });
    const mini = [mac('aa', 'Mac mini', load('calm'))];
    expect(calmerMachine({ on: null, lane: from }, strained, mini, [other])).toBeNull();
    // Renamed since that machine cloned it, under another folder name there.
    const renamed = fx.lane({ id: '@aa:/m/old-api', project: 'Acme', repo: 'old-api', repoSlug: 'northwind/old-api', repoSlugNow: 'Northwind/API', origin: 'main' });
    const worktree = fx.lane({ id: '@aa:/m/api-wt', project: 'Acme', repo: 'old-api', repoSlug: 'northwind/old-api', repoSlugNow: 'northwind/api', origin: 'script' });
    expect(calmerMachine({ on: null, lane: from }, strained, mini, [worktree, renamed, other])?.lane.id).toBe('@aa:/m/old-api');
    // A folder with no GitHub repo goes by its project and name.
    const folder = fx.lane({ id: '/r/notes', project: 'Acme', repo: 'notes', repoSlug: null });
    expect(calmerMachine({ on: null, lane: folder }, strained, mini, [fx.lane({ id: '@aa:/m/notes', project: 'Acme', repo: 'notes', repoSlug: null })])?.lane.id).toBe('@aa:/m/notes');
    expect(calmerMachine({ on: null, lane: folder }, strained, mini, [fx.lane({ id: '@aa:/m/notes', project: 'Acme', repo: 'notes', repoSlug: 'kestrel/notes' })])).toBeNull();
  });

  it('can be started on from here: connected and taking remote control', () => {
    const strained = { name: 'MacBook', load: load('strained'), lanes: here };
    expect(calmerMachine({ on: null, lane: here[0] }, strained, [mac('aa', 'Mac mini', load('calm'), { online: false })], there('aa'))).toBeNull();
    expect(calmerMachine({ on: null, lane: here[0] }, strained, [mac('aa', 'Mac mini', load('calm'), { remoteControl: false })], there('aa'))).toBeNull();
  });

  it('is the least loaded of the calm ones', () => {
    const macs = [mac('aa', 'Mac mini', load('calm', 0.7)), mac('bb', 'Studio', load('calm', 0.1))];
    expect(calmerMachine({ on: null, lane: here[0] }, { name: 'MacBook', load: load('strained'), lanes: here }, macs, [...there('aa'), ...there('bb')])?.on).toBe('bb');
  });

  it('is the one whose CPUs are most idle, whatever their load averages', () => {
    const macs = [mac('aa', 'Mac mini', { ...load('calm', 0.4), cpuIdle: 30 }), mac('bb', 'Studio', { ...load('calm', 6), cpuIdle: 70 })];
    expect(calmerMachine({ on: null, lane: here[0] }, { name: 'MacBook', load: load('strained'), lanes: here }, macs, [...there('aa'), ...there('bb')])?.on).toBe('bb');
  });

  it('is this machine when the start goes to another that’s strained', () => {
    const offered = calmerMachine({ on: 'aa', lane: there('aa')[0] }, { name: 'MacBook', load: load('calm'), lanes: here }, [mac('aa', 'Mac mini', load('strained'))], there('aa'));
    expect(offered?.on).toBeNull();
    expect(offered?.lane.id).toBe('/r/app');
  });
});

describe('the repo a start keeps on another machine', () => {
  const R = 'repo:';
  const lane = (id: string, over: Partial<Lane> = {}): Lane => fx.lane({ id, path: id, branch: id, ...over });
  const on = (short: string, l: Lane): Lane => ({ ...l, id: `@${short}:${l.id}`, device: { name: short, short, color: 'teal', online: true, lastSeen: null } });
  const site = lane('/me/site', { repo: 'site', repoSlug: 'acme/site', origin: 'main' });
  const api = lane('/me/api', { repo: 'api', repoSlug: 'acme/api', origin: 'main' });
  const chats = lane('/me/chats', { startsChats: true, project: '' });
  const here = [site, api, chats];

  it('keeps the repo on the machine the start moves to, and back', () => {
    const mini = [on('mini', site), on('mini', api), on('mini', chats)];
    expect(repoOnMachine(api, 'mini', here, mini, R)).toBe(`${R}${repoKey(api)}`);
    // From a worktree of the repo, not only its main checkout.
    expect(repoOnMachine(lane('/me/api-task', { repo: 'api', repoSlug: 'acme/api' }), 'mini', here, [on('mini', site), on('mini', lane('/m/api-2', { repo: 'api', repoSlug: 'acme/api' }))], R)).toBe(`${R}${repoKey(api)}`);
    // Back to this machine (null), from the mini's.
    expect(repoOnMachine(mini[1], null, here, mini, R)).toBe(`${R}${repoKey(api)}`);
    // Only the machine moved to is looked at.
    expect(repoOnMachine(api, 'mini', here, [on('studio', api)], R)).toBeNull();
  });

  it('finds the repo by its GitHub repo, as a calmer machine is found', () => {
    // Cloned into a folder of another name, in a project named otherwise there.
    const renamed = on('mini', lane('/m/acme-api', { repo: 'acme-api', repoSlug: 'acme/api', project: 'Work' }));
    expect(repoOnMachine(api, 'mini', here, [on('mini', site), renamed], R)).toBe(`${R}${repoKey(renamed)}`);
    // Its name written in other capitals, and a repo GitHub has renamed since.
    const capitals = on('mini', lane('/m/api', { repo: 'api', repoSlug: 'Acme/API' }));
    expect(repoOnMachine(api, 'mini', here, [capitals], R)).toBe(`${R}${repoKey(capitals)}`);
    const moved = on('mini', lane('/m/api', { repo: 'api', repoSlug: 'acme/old-api', repoSlugNow: 'acme/api' }));
    expect(repoOnMachine(api, 'mini', here, [moved], R)).toBe(`${R}${repoKey(moved)}`);
    // A plain folder of the same name isn't it, nor the same name of another GitHub repo, and
    // neither wins over the repo kept under another name.
    const plain = on('mini', lane('/m/api', { repo: 'api', repoSlug: null }));
    const other = on('mini', lane('/m/api-g', { repo: 'api', repoSlug: 'globex/api' }));
    expect(repoOnMachine(api, 'mini', here, [plain, other], R)).toBeNull();
    expect(repoOnMachine(api, 'mini', here, [plain, other, renamed], R)).toBe(`${R}${repoKey(renamed)}`);
    // Without a GitHub repo, a plain folder of its name in its project.
    const notes = lane('/me/notes', { repo: 'notes', repoSlug: null });
    const notesThere = on('mini', lane('/m/notes', { repo: 'notes', repoSlug: null }));
    expect(repoOnMachine(notes, 'mini', here, [notesThere], R)).toBe(`${R}${repoKey(notesThere)}`);
    // In two projects there, the one in the same project.
    const inOther = on('mini', lane('/m/api-o', { repo: 'api', repoSlug: 'acme/api', project: 'Other' }));
    expect(repoOnMachine(api, 'mini', here, [inOther, on('mini', api)], R)).toBe(`${R}${repoKey(api)}`);
  });

  it('finds Codealong’s source only among worktrees that are Codealong’s, a fork of it too', () => {
    const source = lane('/me/codealong', { repo: 'codealong', repoSlug: 'me/codealong', codealong: true });
    const fork = on('mini', lane('/m/codealong-fork', { repo: 'codealong-fork', repoSlug: 'codealong/codealong', codealong: true }));
    // An unrelated folder named so, or its plain copy, isn't the source.
    const unrelated = on('mini', lane('/m/codealong', { repo: 'codealong', repoSlug: 'me/codealong' }));
    expect(repoOnMachine(source, 'mini', here, [unrelated, on('mini', site), fork], R)).toBe(`${R}${repoKey(fork)}`);
    expect(repoOnMachine(source, 'mini', here, [unrelated, on('mini', site)], R)).toBeNull();
  });

  it('leaves the machine its own default from a chat, nothing, or a repo it hasn’t got', () => {
    const mini = [on('mini', site), on('mini', chats)];
    expect(repoOnMachine(chats, 'mini', here, mini, R)).toBeNull();
    expect(repoOnMachine(null, 'mini', here, mini, R)).toBeNull();
    expect(repoOnMachine(api, 'mini', here, mini, R)).toBeNull();
  });
});

describe('a load in words', () => {
  const bars = (l: Parameters<typeof loadMeters>[0]) => loadMeters(l).map((m) => [m.label, m.fill === null ? null : Math.round(m.fill), m.value, m.detail, m.level]);

  it('puts its CPUs, memory and disk on the card as bars, how full each is in plain words', () => {
    const strained = { level: 'strained', perCpu: 42, cpus: 10, memoryFree: 50, memoryShort: true, cpuLevel: 'strained', memoryLevel: 'busy', disk: { free: 120e9, size: 995e9, level: 'calm' } } as const;
    expect(bars(strained)).toEqual([
      // Forty-two times what its CPUs can do: one task on each, 41 more waiting.
      ['CPUs', 100, '42×', 'All 10 busy, 41 more tasks waiting for each', 'strained'],
      ['Memory', 50, '50%', '50% free, getting short', 'busy'],
      ['Disk', 88, '88%', '120 GB free of 995 GB', 'calm'],
    ]);
    const calm = { level: 'calm', perCpu: 0.4, cpus: 10, memoryFree: 60, memoryShort: false, cpuLevel: 'calm', memoryLevel: 'calm', disk: { free: 8.3e9, size: 256e9, level: 'strained' } } as const;
    expect(bars(calm)).toEqual([
      ['CPUs', 40, '40%', 'About 4 of its 10 CPUs busy', 'calm'],
      ['Memory', 40, '40%', '60% free, enough', 'calm'],
      ['Disk', 97, '97%', '8.3 GB free of 256 GB, almost full', 'strained'],
    ]);
    expect(bars({ ...calm, perCpu: 1.5, cpuLevel: 'busy' })[0]).toEqual(['CPUs', 100, '1.5×', 'All 10 busy, some work waiting its turn', 'busy']);
    expect(bars({ ...calm, perCpu: 2, cpuLevel: 'busy' })[0][3]).toBe('All 10 busy, 1 more task waiting for each');
    expect(bars({ ...calm, perCpu: 0 })[0][3]).toBe('Next to nothing on its 10 CPUs');
  });

  it('goes by how much of their time its CPUs are in use, not the load average, where it knows', () => {
    const cpus = (cpuIdle: number, perCpu: number | null, over = {}) => bars({ level: 'calm', perCpu, cpus: 10, memoryFree: 60, memoryShort: false, cpuIdle, ...over })[0].slice(1, 4);
    // 32 for each CPU, with six of the ten idle.
    expect(cpus(60, 32)).toEqual([40, '40%', 'About 4 of its 10 CPUs busy']);
    expect(cpus(10, 32)).toEqual([90, '90%', 'About 9 of its 10 CPUs busy']);
    // How many wait counts once there's no CPU left for them.
    expect(cpus(5, 32)).toEqual([95, '95%', 'All 10 busy, 31 more tasks waiting for each']);
    expect(cpus(0, 1.2)).toEqual([100, '100%', 'All 10 busy']);
    expect(cpus(0, 2)[2]).toBe('All 10 busy, 1 more task waiting for each');
    expect(cpus(100, 0)[2]).toBe('Next to nothing on its 10 CPUs');
    // On few CPUs the count rounds up to all of them before they are.
    expect(cpus(25, 6, { cpus: 2 })[2]).toBe('About 2 of its 2 CPUs busy');
    // Windows keeps no load average, and says how idle they are.
    expect(cpus(5, null)).toEqual([95, '95%', 'All 10 busy']);
    const l = { level: 'calm', perCpu: null, cpus: 8, memoryFree: 60, memoryShort: false, cpuIdle: 75 } as const;
    expect(loadSays(l)).toMatch(/^CPUs to spare/);
    expect(meterNote(loadMeters(l)[0], l)).toBe('2 of 8 busy');
    expect(loadSentence(l, 'Mac mini')).toBe('Mac mini is calm: 25% of its 8 CPUs busy, 60% of memory free.');
  });

  it('says what it can of a machine that measured less, or sent less', () => {
    // Windows keeps no load average; memory not read; no disk.
    expect(bars({ level: 'calm', perCpu: null, cpus: 8, memoryFree: null, memoryShort: false })).toEqual([
      ['CPUs', null, '', '8 CPUs; Windows keeps no load average', 'calm'],
      ['Memory', null, '', 'Not read', 'calm'],
    ]);
    // A machine of an older build sends no level for its CPUs or memory: the machine's, and short memory as busy.
    expect(bars({ level: 'strained', perCpu: 9, cpus: 10, memoryFree: 45, memoryShort: true }).map((b) => b[4])).toEqual(['strained', 'busy']);
  });

  it('says a disk’s bytes as Finder does', () => {
    expect([diskBytes(8.34e9), diskBytes(120e9), diskBytes(994.66e9), diskBytes(1.2e12)]).toEqual(['8.3 GB', '120 GB', '995 GB', '1.2 TB']);
  });

  it('says how fast bytes come and go, never as a thousand of one unit', () => {
    expect([0, 499, 310_400, 999_499, 999_500, 4.24e6, 9.96e6, 312.4e6, 999.6e6, 1.12e9].map(byteRate)).toEqual(['0 KB/s', '0 KB/s', '310 KB/s', '999 KB/s', '1.0 MB/s', '4.2 MB/s', '10 MB/s', '312 MB/s', '1.0 GB/s', '1.1 GB/s']);
  });

  it('says in the usage bar only what needs saying: strained, or a disk almost full', () => {
    const l = { level: 'calm', perCpu: 0.4, cpus: 10, memoryFree: 60, memoryShort: false } as const;
    expect(loadAlert(l)).toBeNull();
    expect(loadAlert({ ...l, level: 'busy' })).toBeNull();
    expect(loadAlert({ ...l, level: 'strained', disk: { free: 5e9, size: 1e12, level: 'strained' } })).toBe('Machine strained');
    expect(loadAlert({ ...l, disk: { free: 5e9, size: 1e12, level: 'strained' } })).toBe('Disk almost full');
    expect(loadAlert({ ...l, disk: { free: 40e9, size: 1e12, level: 'busy' } })).toBeNull();
    // Its color goes by the fuller of the two.
    expect(loadWorst({ ...l, disk: { free: 40e9, size: 1e12, level: 'busy' } })).toBe('busy');
    expect(loadWorst({ ...l, level: 'strained', disk: { free: 40e9, size: 1e12, level: 'busy' } })).toBe('strained');
    expect(loadHead({ ...l, disk: { free: 5e9, size: 1e12, level: 'strained' } }, 'This machine')).toBe('This machine’s disk is almost full');
    expect(loadHead({ ...l, level: 'busy' }, 'Mac mini')).toBe('Mac mini is busy');
  });

  it('summarizes the highest pressure without blaming idle CPUs on an older reading', () => {
    const busy = { ...load('busy', 0.4), memoryShort: true };
    expect(loadSummary(busy)).toBe('Memory is getting short.');
    expect(loadSummary({ ...busy, disk: { free: 5e9, size: 1e12, level: 'strained' } })).toBe('The disk is almost full.');
    expect(loadSummary(load('strained'))).toBe('The CPUs have next to nothing to spare.');
    expect(loadSummary({ ...load('busy'), cpuIdle: 20 })).toBe('The CPUs are mostly in use.');
    // Strained for its memory alone, with CPUs to spare.
    expect(loadSummary({ ...load('strained'), cpuIdle: 60, cpuLevel: 'calm', memoryLevel: 'strained' })).toBe('Memory pressure is critical.');
  });

  it('says what its level means only as far as it was measured', () => {
    expect(loadSays({ level: 'calm', perCpu: 0.3, cpus: 8, memoryFree: 60, memoryShort: false })).toMatch(/^CPUs to spare/);
    // Windows: its memory alone, never "CPUs to spare".
    const windows = loadSays({ level: 'calm', perCpu: null, cpus: 8, memoryFree: 60, memoryShort: false });
    expect(windows).not.toMatch(/CPUs to spare/);
    expect(windows).toMatch(/isn’t known/);
    // Then its disk, once that's getting full.
    const full = loadSays({ level: 'calm', perCpu: 0.3, cpus: 8, memoryFree: 60, memoryShort: false, disk: { free: 5e9, size: 1e12, level: 'strained' } });
    expect(full).toMatch(/^CPUs to spare.* Its disk is almost full/);
  });

  it('says its level and numbers', () => {
    expect(loadSentence({ level: 'strained', perCpu: 27, cpus: 10, memoryFree: 40, memoryShort: true }, 'Mac mini')).toBe('Mac mini is strained: load 27 per CPU of 10, 40% of memory free, memory getting short.');
    // Windows keeps no load average.
    expect(loadNumbers({ level: 'calm', perCpu: null, cpus: 8, memoryFree: 55, memoryShort: false })).toBe('55% of memory free');
    expect(loadSentence({ level: 'calm', perCpu: null, cpus: 8, memoryFree: null, memoryShort: false }, 'This machine')).toBe('This machine is calm.');
    expect(loadNumbers({ level: 'calm', perCpu: 0.4, cpus: 10, memoryFree: 60, memoryShort: false, disk: { free: 8.3e9, size: 256e9, level: 'strained' } })).toBe('load 0.4 per CPU of 10, 60% of memory free, 8.3 GB of disk free, almost full');
  });
});
