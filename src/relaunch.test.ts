// scripts/relaunch.sh's last line names the commit the app it opened was built from, which agents
// report to the user. HEAD isn't that commit by then: the script ends by catching the main checkout
// up to origin/main (catch-up-main.sh), and in the main checkout another session's catch-up can
// move it during the build. On 2026-12-02 it said "Relaunched Codealong Dev from 7b267966 (2
// commits behind origin/main)" of an app built from 192e6dce, as two commits had landed during the
// build. Running the script builds and swaps the app, so this reads it. It's here rather than
// beside the script so that typecheck and lint read it, as land.test.ts is.
// The project has no types for node (the tests are the only code that runs there).
// @ts-expect-error no @types/node
import { readFileSync } from 'node:fs';
// @ts-expect-error no @types/node
import { fileURLToPath } from 'node:url';
import { expect, test } from 'vitest';

const lines: string[] = readFileSync(fileURLToPath(new URL('../scripts/relaunch.sh', import.meta.url)), 'utf8').split('\n');
const code = (l: string) => l.replace(/^\s*#.*$/, '');
const readsHead = (l: string) => /\bHEAD\b/.test(code(l));

test('once the build has started, the script names the commit it recorded, never HEAD', () => {
  const build = lines.findIndex((l) => /\bnpx tauri build\b/.test(code(l)));
  expect(build).toBeGreaterThan(0);
  expect(lines.slice(build).filter(readsHead)).toEqual([]);
  expect(lines.filter((l) => /echo "Relaunched Codealong Dev from /.test(l))).toEqual(['echo "Relaunched Codealong Dev from $(git rev-parse --short "$from") ($where)"']);
});

test('nothing after a catch-up of the main checkout reads HEAD before the script ends', () => {
  const catchUps = lines.flatMap((l, i) => (code(l).trim() === 'scripts/catch-up-main.sh' ? [i] : []));
  expect(catchUps.length).toBeGreaterThanOrEqual(2);
  for (const at of catchUps) {
    const rest = lines.slice(at + 1);
    const end = rest.findIndex((l) => /^\s*exit\b/.test(l));
    expect(rest.slice(0, end < 0 ? rest.length : end + 1).filter(readsHead)).toEqual([]);
  }
});

test('a held build stands in for a relaunch only when it was built clean', () => {
  // One kept aside with uncommitted changes names the commit they were made on, which it isn't.
  const already = lines.filter((l) => /^elif .*held_app/.test(code(l)));
  expect(already).toHaveLength(1);
  expect(already[0]).toContain('[ "$(held_field clean)" = true ]');
});
