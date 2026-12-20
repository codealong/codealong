// scripts/prune-target.sh, which the scripts that build start on the shared build directory: what it
// deletes, and with --if-over when, and how far it goes. It runs here on a build directory made for
// the test, from a copy of it beside a scripts/target-dir.sh that prints that one. It's here rather
// than beside the script so that typecheck and lint read it, as within.test.ts is.
// The project has no types for node (the tests are the only code that runs there).
// @ts-expect-error no @types/node
import { spawnSync } from 'node:child_process';
// @ts-expect-error no @types/node
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
// @ts-expect-error no @types/node
import { tmpdir } from 'node:os';
// @ts-expect-error no @types/node
import { join } from 'node:path';
// @ts-expect-error no @types/node
import { fileURLToPath } from 'node:url';
import { afterEach, beforeEach, expect, test } from 'vitest';

const script: string = fileURLToPath(new URL('../scripts/prune-target.sh', import.meta.url));
// @ts-expect-error no @types/node
const env: Record<string, string | undefined> = process.env;
const HOUR = 3600;
const DAY = 24 * HOUR;

// The checkout whose scripts run, the build directory, and its one profile.
let checkout = '';
let target = '';
let debug = '';

beforeEach(() => {
  checkout = mkdtempSync(join(tmpdir(), 'ca-prune-target-'));
  target = join(checkout, 'target');
  debug = join(target, 'debug');
  mkdirSync(join(debug, 'deps'), { recursive: true });
  writeFileSync(join(debug, '.cargo-lock'), '');
  mkdirSync(join(checkout, 'scripts'));
  copyFileSync(script, join(checkout, 'scripts', 'prune-target.sh'));
  writeFileSync(join(checkout, 'scripts', 'target-dir.sh'), `#!/bin/sh\nprintf '%s\\n' '${target}'\n`);
  chmodSync(join(checkout, 'scripts', 'target-dir.sh'), 0o755);
});
afterEach(() => rmSync(checkout, { recursive: true, force: true }));

// Runs it with limits in MB, which it takes in GB: by itself a cap and a floor nothing here
// reaches, and a volume that's never short, nor nearly out.
type Limits = { cap?: number; free?: number; keep?: number; last?: number };
function prune(arg: string, { cap = 1000, free = 0, keep = 0, last = 0 }: Limits = {}): string {
  const gb = (mb: number) => String(mb / 1024);
  const run = spawnSync('bash', [join(checkout, 'scripts', 'prune-target.sh'), arg], {
    encoding: 'utf8',
    env: { ...env, CODEALONG_TARGET_CAP_GB: gb(cap), CODEALONG_TARGET_FREE_GB: gb(free), CODEALONG_TARGET_KEEP_GB: gb(keep), CODEALONG_TARGET_LAST_GB: gb(last) },
  });
  expect(run.stderr).toBe('');
  expect(run.status).toBe(0);
  return run.stdout;
}

function log(): string {
  return existsSync(join(target, 'prune.log')) ? readFileSync(join(target, 'prune.log'), 'utf8') : '';
}

// A time `ago` seconds before now, as a file's last read and write.
function age(path: string, ago: number): void {
  const when = Date.now() / 1000 - ago;
  utimesSync(path, when, when);
}

// An incremental folder last built in `ago` seconds before now, with a session's file in it.
function incremental(name: string, ago: number): string {
  const dir = join(debug, 'incremental', name);
  mkdirSync(join(dir, 's-session'), { recursive: true });
  writeFileSync(join(dir, 's-session', 'dep-graph.bin'), 'x'.repeat(4096));
  age(join(dir, 's-session'), ago);
  age(dir, ago);
  return dir;
}

// A library of 10 MB last read `ago` seconds before now.
function library(name: string, ago: number): string {
  const path = join(debug, 'deps', `lib${name}.rlib`);
  writeFileSync(path, 'x'.repeat(10 * 1024 * 1024));
  age(path, ago);
  return path;
}

// What a crate's build script made when it last ran, `ago` seconds before now.
function scriptRun(name: string, ago: number): string {
  const dir = join(debug, 'build', name);
  mkdirSync(join(dir, 'out'), { recursive: true });
  const files = ['out/made.a', 'output', 'invoked.timestamp'].map((f) => join(dir, f));
  for (const f of files) writeFileSync(f, 'x'.repeat(4096));
  for (const path of [...files, join(dir, 'out'), dir]) age(path, ago);
  return dir;
}

// What a step of a build left as Cargo 1.100 and later keep it, in build/<package>/<hash>: `files` in
// its out folder, each last read `ago` seconds before now, or for a build script's run (`ran`) all of
// it written then.
function step(pkg: string, hash: string, files: string[], ago: number, { ran = false, exe = false } = {}): string {
  const dir = join(debug, 'build', pkg, hash.padStart(16, '0'));
  mkdirSync(join(dir, 'fingerprint'), { recursive: true });
  mkdirSync(join(dir, 'out'));
  const paths = files.map((f) => join(dir, 'out', f));
  if (ran) {
    mkdirSync(join(dir, 'run'));
    paths.push(join(dir, 'run', 'invoked.timestamp'));
  }
  for (const f of paths) writeFileSync(f, 'x'.repeat(10 * 1024 * 1024), { mode: exe ? 0o755 : 0o644 });
  // Cargo made the folders when it first built this: a later read or run doesn't write them again.
  for (const path of [...paths, join(dir, 'fingerprint'), join(dir, 'out'), ...(ran ? [join(dir, 'run')] : []), dir]) age(path, ago);
  age(join(debug, 'build', pkg), ago);
  return dir;
}

test("a crate's incremental folders other than the last built go after an hour, and the last after the days asked", () => {
  const last = incremental('codealong_engine-1a', 300);
  const stillBuilding = incremental('codealong_engine-2b', 20 * 60);
  const superseded = incremental('codealong_engine-3c', 3 * HOUR);
  const dayOld = incremental('codealong_engine-4d', 30 * HOUR);
  const onlyOne = incremental('codealong_vt-5e', 30 * HOUR);
  const unbuilt = incremental('codealong_peer-6f', 3 * DAY);

  expect(prune('2')).toMatch(/^Pruned .*: \d+\.\d GB freed\.\n$/);

  expect(existsSync(last)).toBe(true);
  expect(existsSync(stillBuilding)).toBe(true);
  expect(existsSync(superseded)).toBe(false);
  expect(existsSync(dayOld)).toBe(false);
  expect(existsSync(onlyOne)).toBe(true);
  expect(existsSync(unbuilt)).toBe(false);
});

test("a build script's output goes a week after the script last ran, and no sooner however far over the folder is", () => {
  const thisWeek = scriptRun('ghostty-1a', 6 * DAY);
  const old = scriptRun('ghostty-2b', 8 * DAY);
  library('a', 60);

  prune('--if-over', { cap: 1 });

  expect(existsSync(thisWeek)).toBe(true);
  expect(existsSync(old)).toBe(false);
  expect(existsSync(`${old}.gone`)).toBe(false);
});

// Cargo 1.100 has no deps folder: each library and binary is in a folder of the step that made it.
test("a profile Cargo 1.100 made is pruned, a step's folder whole once nothing reads what's in it", () => {
  rmSync(join(debug, 'deps'), { recursive: true });
  const unread = step('serde', '1a', ['libserde.rlib', 'libserde.rmeta', 'serde.d'], 3 * DAY);
  const read = step('serde', '2b', ['libserde.rlib', 'libserde.rmeta', 'serde.d'], 30 * DAY);
  age(join(read, 'out', 'libserde.rlib'), HOUR);
  const binary = step('codealong-engine', '3c', ['codealong_engine-3c'], 3 * DAY, { exe: true });
  const oldBinary = step('codealong-engine', '4d', ['codealong_engine-4d'], 15 * DAY, { exe: true });

  prune('2');

  expect(existsSync(unread)).toBe(false);
  expect(existsSync(`${unread}.gone`)).toBe(false);
  // In a package's folder no one has written to for a month, what a build still reads stays.
  expect(existsSync(join(read, 'out', 'libserde.rmeta'))).toBe(true);
  expect(existsSync(join(read, 'fingerprint'))).toBe(true);
  expect(existsSync(binary)).toBe(true);
  expect(existsSync(oldBinary)).toBe(false);
});

test("in Cargo 1.100's folders a build script's output goes a week after it last ran, and object files after an hour", () => {
  const thisWeek = step('ghostty-sys', '1a', ['libghostty.a'], 6 * DAY, { ran: true });
  const old = step('ghostty-sys', '2b', ['libghostty.a'], 8 * DAY, { ran: true });
  const ranAgain = step('ghostty-sys', '3c', ['libghostty.a'], 30 * DAY, { ran: true });
  age(join(ranAgain, 'run', 'invoked.timestamp'), DAY);
  const engine = step('codealong-engine', '4d', ['engine.1a2b.rcgu.o', 'libengine.rlib'], 2 * HOUR);
  age(join(engine, 'out', 'libengine.rlib'), 60);

  prune('--if-over', { cap: 1 });

  expect(existsSync(join(thisWeek, 'out', 'libghostty.a'))).toBe(true);
  expect(existsSync(old)).toBe(false);
  expect(existsSync(join(ranAgain, 'out', 'libghostty.a'))).toBe(true);
  expect(existsSync(join(engine, 'out', 'engine.1a2b.rcgu.o'))).toBe(false);
  expect(existsSync(join(engine, 'out', 'libengine.rlib'))).toBe(true);
});

test('what a link in the build directory leads to is left as it is', () => {
  const old = scriptRun('ghostty-1a', 30 * DAY);
  const elsewhere = join(checkout, 'elsewhere');
  renameSync(join(debug, 'build'), elsewhere);
  symlinkSync(elsewhere, join(debug, 'build'));

  prune('0');

  expect(existsSync(old)).toBe(true);
});

test('a folder under its cap, on a volume with room, is left as it is', () => {
  const old = library('old', 30 * DAY);

  expect(prune('--if-over', { cap: 20 })).toBe('');

  expect(existsSync(old)).toBe(true);
  expect(log()).toBe('');
});

test('a folder over its cap loses what went unused longest, and only until it is under', () => {
  const threeDays = library('a', 3 * DAY);
  const thirtyHours = library('b', 30 * HOUR);
  const threeHours = library('c', 3 * HOUR);
  const now = library('d', 60);

  // Down to 28 of the 35 MB: the 3 days' alone leave 30.
  prune('--if-over', { cap: 35 });

  expect(existsSync(threeDays)).toBe(false);
  expect(existsSync(thirtyHours)).toBe(false);
  expect(existsSync(threeHours)).toBe(true);
  expect(existsSync(now)).toBe(true);
  expect(log()).toMatch(/^\d{4}-\d\d-\d\d \d\d:\d\d 0\.0 GB, with \d+ GB free on its volume: pruned what went unused for 24 hours, to 0\.0 GB, with \d+ GB free\.\n$/);
});

test('what a build read within the hour stays, however far over the folder is', () => {
  const hourAgo = library('a', 90 * 60);
  const now = library('b', 30 * 60);

  prune('--if-over', { cap: 1 });

  expect(existsSync(hourAgo)).toBe(false);
  expect(existsSync(now)).toBe(true);
  expect(log()).toContain(': pruned what went unused for an hour, to ');
});

// The Mac's volume ran out on 2026-12-17 with 38 GB in the folder, all of it read within the hour.
test('a volume nearly out of space loses what a build read within the hour too, down to five minutes', () => {
  const out = 1024 ** 3;
  const halfHour = library('a', 30 * 60);
  const quarter = library('b', 15 * 60);
  const now = library('c', 2 * 60);

  // Down to 12 of the 15 MB it may hold: the half hour's goes at 20 minutes and leaves 20, the
  // quarter's at 10 and leaves 10.
  prune('--if-over', { cap: 15, last: out });

  expect(existsSync(halfHour)).toBe(false);
  expect(existsSync(quarter)).toBe(false);
  expect(existsSync(now)).toBe(true);
  expect(log()).toContain(': pruned what went unused for 10 minutes, to ');
});

test('the hour holds on a volume with room, and past it the prune stops once the folder is under', () => {
  const halfHour = library('a', 30 * 60);
  const quarter = library('b', 15 * 60);

  // Nearly out by a measure no volume is under: the hour is as far as it goes.
  prune('--if-over', { cap: 1, last: 0 });
  expect(existsSync(halfHour)).toBe(true);

  // And by one every volume is under, with a cap the first of them brings it under.
  rmSync(join(target, 'prune-checked'));
  prune('--if-over', { cap: 15, last: 1024 ** 3 });
  expect(existsSync(halfHour)).toBe(false);
  expect(existsSync(quarter)).toBe(true);
  expect(log()).toContain(': pruned what went unused for 20 minutes, to ');
});

test('a volume short of space has a folder under its cap pruned, but not below what it keeps', () => {
  const short = 1024 ** 3;
  const old = library('a', 3 * DAY);
  const newer = library('b', 30 * HOUR);

  prune('--if-over', { free: short, keep: 25 });
  expect(existsSync(old)).toBe(true);

  rmSync(join(target, 'prune-checked'));
  prune('--if-over', { free: short, keep: 15 });
  expect(existsSync(old)).toBe(false);
  expect(existsSync(newer)).toBe(true);
});

test('it looks at most once every ten minutes', () => {
  const old = library('a', 3 * DAY);
  const checked = join(target, 'prune-checked');
  writeFileSync(checked, '');

  age(checked, 5 * 60);
  prune('--if-over', { cap: 1 });
  expect(existsSync(old)).toBe(true);

  age(checked, 11 * 60);
  prune('--if-over', { cap: 1 });
  expect(existsSync(old)).toBe(false);
});

test('it leaves a prune that is under way to it', () => {
  const old = library('a', 3 * DAY);
  const held = `import fcntl, subprocess, sys
turn = open(sys.argv[1], 'w')
fcntl.flock(turn, fcntl.LOCK_EX)
sys.exit(subprocess.run(['bash', sys.argv[2], '--if-over'], env={'PATH': sys.argv[3], 'CODEALONG_TARGET_CAP_GB': '0.001'}).returncode)`;
  const run = spawnSync('python3', ['-I', '-c', held, join(target, 'prune.lock'), join(checkout, 'scripts', 'prune-target.sh'), env.PATH], { encoding: 'utf8' });

  expect(run.stderr).toBe('');
  expect(run.status).toBe(0);
  expect(existsSync(old)).toBe(true);
  expect(log()).toBe('');
});
