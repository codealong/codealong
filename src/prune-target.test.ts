// scripts/prune-target.sh, which relaunch.sh runs once a day on the shared build directory: which
// incremental caches it deletes. Its program runs here on a build directory made for the test, as
// the script runs it on the one scripts/target-dir.sh prints. It's here rather than beside the
// script so that typecheck and lint read it, as within.test.ts is.
// The project has no types for node (the tests are the only code that runs there).
// @ts-expect-error no @types/node
import { spawnSync } from 'node:child_process';
// @ts-expect-error no @types/node
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, utimesSync, writeFileSync } from 'node:fs';
// @ts-expect-error no @types/node
import { tmpdir } from 'node:os';
// @ts-expect-error no @types/node
import { join } from 'node:path';
// @ts-expect-error no @types/node
import { fileURLToPath } from 'node:url';
import { expect, test } from 'vitest';

const script: string = fileURLToPath(new URL('../scripts/prune-target.sh', import.meta.url));

// The Python the script hands its target and days to, between its heredoc's markers.
function program(): string {
  const text: string = readFileSync(script, 'utf8');
  const start = text.indexOf("<<'EOF'\n");
  const end = text.lastIndexOf('\nEOF');
  expect(start).toBeGreaterThan(0);
  expect(end).toBeGreaterThan(start);
  return text.slice(start + "<<'EOF'\n".length, end + 1);
}

// An incremental folder last built in `ago` seconds before now, with a session's file in it.
function folder(profile: string, name: string, ago: number): string {
  const dir = join(profile, 'incremental', name);
  mkdirSync(join(dir, 's-session'), { recursive: true });
  writeFileSync(join(dir, 's-session', 'dep-graph.bin'), 'x'.repeat(4096));
  const when = Date.now() / 1000 - ago;
  utimesSync(join(dir, 's-session'), when, when);
  utimesSync(dir, when, when);
  return dir;
}

test("a crate's incremental folders other than the last built go after an hour, and the last after the days asked", () => {
  const target = mkdtempSync(join(tmpdir(), 'ca-prune-target-'));
  try {
    const debug = join(target, 'debug');
    mkdirSync(join(debug, 'deps'), { recursive: true });
    writeFileSync(join(debug, '.cargo-lock'), '');
    const hour = 3600;
    const last = folder(debug, 'codealong_engine-1a', 300);
    const stillBuilding = folder(debug, 'codealong_engine-2b', 20 * 60);
    const superseded = folder(debug, 'codealong_engine-3c', 3 * hour);
    const dayOld = folder(debug, 'codealong_engine-4d', 30 * hour);
    const onlyOne = folder(debug, 'codealong_vt-5e', 30 * hour);
    const unbuilt = folder(debug, 'codealong_peer-6f', 3 * 24 * hour);

    const run = spawnSync('python3', ['-I', '-', target, '2'], { input: program(), encoding: 'utf8' });

    expect(run.stderr).toBe('');
    expect(run.status).toBe(0);
    expect(run.stdout).toMatch(/^Pruned .*: \d+\.\d GB freed\.\n$/);
    expect(existsSync(last)).toBe(true);
    expect(existsSync(stillBuilding)).toBe(true);
    expect(existsSync(superseded)).toBe(false);
    expect(existsSync(dayOld)).toBe(false);
    expect(existsSync(onlyOne)).toBe(true);
    expect(existsSync(unbuilt)).toBe(false);
  } finally {
    rmSync(target, { recursive: true, force: true });
  }
});
