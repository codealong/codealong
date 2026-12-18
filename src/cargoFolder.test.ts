// Exercise the Mac build wrapper on Linux too. Its filesystem locks use Unix fcntl.
// @ts-expect-error no @types/node
import { spawnSync } from 'node:child_process';
// @ts-expect-error no @types/node
import { platform } from 'node:os';
// @ts-expect-error no @types/node
import { fileURLToPath } from 'node:url';
import { expect, test } from 'vitest';

test.skipIf(platform() === 'win32')('the shared Cargo folder syncs inputs and stages verified tests for the caller', () => {
  const cwd = fileURLToPath(new URL('..', import.meta.url));
  const check = spawnSync('python3', ['-I', 'scripts/cargo-folder-test.py'], { cwd, encoding: 'utf8' });
  expect(check.status, check.stderr).toBe(0);
});
