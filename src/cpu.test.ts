import { afterEach, describe, expect, it } from 'vitest';
import { coresWords, cpuRows, programName } from './cpu';
import { setPlatform } from './platform';
import type { CpuUse, SessionCpu } from './types';

const session = (key: string, cores: number, title: string | undefined = `Title ${key}`): SessionCpu => ({ key, cores, title, programs: [] });
const use = (over: Partial<CpuUse>): CpuUse => ({ cpus: 10, asOf: 1, sessions: [], codealong: 0, apps: [], other: 1.5, ...over });
const said = (u: CpuUse) => {
  const { sessions, rest } = cpuRows(u);
  return [sessions.map((s) => s.key), rest.map((r) => `${r.name} ${r.cores.toFixed(2)}`)];
};

afterEach(() => setPlatform(null));

describe('what the heartbeat’s card says of the CPU', () => {
  it('names the sessions that use the most and puts the rest together, so they come to the whole', () => {
    setPlatform('mac');
    const sessions = [3, 2, 1, 0.5, 0.4, 0.3, 0.02].map((n, i) => session(`s${i}`, n));
    const u = use({ sessions, codealong: 0.9, apps: [{ name: 'Docker', cores: 0.7 }] });
    expect(said(u)).toEqual([['s0', 's1', 's2', 's3', 's4'], ['2 other sessions 0.32', 'Codealong 0.90', 'Docker 0.70', 'macOS and other apps 1.50']]);
    const { sessions: named, rest } = cpuRows(u);
    expect([...named, ...rest].reduce((sum, r) => sum + r.cores, 0)).toBeCloseTo(7.22 + 0.9 + 0.7 + 1.5);
  });

  it('leaves out what uses next to nothing, and doesn’t name a session it has no title for', () => {
    setPlatform('linux');
    expect(said(use({ sessions: [session('gone', 1, ''), session('idle', 0.03)], codealong: 0.04 }))).toEqual([[], ['2 other sessions 1.03', 'The system and other apps 1.50']]);
    expect(said(use({ sessions: [session('a', 1), session('gone', 0.5, '')] }))[1]).toEqual(['1 other session 0.50', 'The system and other apps 1.50']);
  });
});

it('says cores to a tenth', () => {
  expect([2.14, 1, 0.96, 0.05, 0.04].map(coresWords)).toEqual(['2.1 cores', '1.0 cores', '1.0 cores', '0.1 cores', '<0.1 cores']);
  expect([programName({ name: 'rustc', cores: 1 }), programName({ name: null, cores: 1 })]).toEqual(['rustc', 'Short commands']);
});
