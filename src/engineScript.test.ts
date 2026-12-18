// Run scripts/engine.sh against a tiny checkout. Cargo's stand-in leaves another build in
// the shared folder on the first try, just as another checkout can after Cargo drops its lock.
// @ts-expect-error no @types/node
import { spawnSync } from 'node:child_process';
// @ts-expect-error no @types/node
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
// @ts-expect-error no @types/node
import { platform, tmpdir } from 'node:os';
// @ts-expect-error no @types/node
import { dirname, join } from 'node:path';
// @ts-expect-error no @types/node
import { fileURLToPath } from 'node:url';
import { expect, test } from 'vitest';

test('the preview accepts only the engine built for these inputs, even after a successful cargo build', () => {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'ca-engine-')));
  try {
    const file = (path: string, content: string) => {
      const at = join(root, path);
      mkdirSync(dirname(at), { recursive: true });
      writeFileSync(at, content, { mode: 0o755 });
    };
    for (const name of ['engine.sh', 'engine-state.py', 'cargo.sh', 'cargo-folder.py']) {
      const script = fileURLToPath(new URL('../scripts/' + name, import.meta.url));
      file('scripts/' + name, readFileSync(script, 'utf8'));
    }
    file('scripts/target-dir.sh', '#!/bin/sh\necho "$PWD/target"\n');
    file('scripts/prune-target.sh', '#!/bin/sh\nexit 0\n');
    file('scripts/ear.sh', '#!/bin/sh\nexit 1\n');
    for (const p of ['Cargo.toml', 'Cargo.lock', 'build.rs', 'tauri.conf.json', 'crates/engine/src/lib.rs', 'peer/src/lib.rs', 'vt/src/lib.rs']) file('src-tauri/' + p, 'one');
    file('design/tokens.json', '{}');
    // Exercise the Mac wrapper on Linux CI too. Windows has no fcntl.
    const shared = platform() !== 'win32' &&
      spawnSync('python3', ['-I', '-c', 'import sys, tomllib; sys.exit(" " in sys.executable)']).status === 0;
    if (shared) file('.cargo/bin/uname', '#!/bin/sh\necho Darwin\n');
    expect(spawnSync('git', ['init', '-q'], { cwd: root }).status).toBe(0);
    file('.gitignore', '*.log\n');
    file('.cargo/bin/cargo', `#!/bin/sh
set -eu
mkdir -p "$CARGO_TARGET_DIR"
pwd >> "$CARGO_TARGET_DIR/folders"
cd "$CARGO_TARGET_DIR"
mkdir -p debug
echo "\${CODEALONG_PREVIEW_STATE-plain}" >> calls
state="\${CODEALONG_PREVIEW_STATE-}"
if [ ! -f debug/codealong-engine ] || [ "$FOREIGN" = yes ]; then state=another; fi
if [ "$FOREIGN" = edit ] && [ ! -f edited ]; then
  echo changed >> "$HOME/src-tauri/crates/engine/src/lib.rs"
  touch edited
fi
printf '#!/bin/sh\\n[ "$*" = "--snapshot --checkout state" ] || exit 1\\necho "%s"\\n' "$state" > debug/codealong-engine
chmod +x debug/codealong-engine
`);
    const run = (foreign = 'no') => spawnSync('bash', ['scripts/engine.sh'], {
      cwd: root, encoding: 'utf8',
      // @ts-expect-error no @types/node
      env: { HOME: root, PATH: process.env.PATH, FOREIGN: foreign },
    });
    const first = run();
    expect(first.status, first.stderr).toBe(0);
    const calls = () => readFileSync(join(root, 'target/calls'), 'utf8').trim().split('\n');
    const state = () => readFileSync(join(root, '.preview/engine/state'), 'utf8').trim();
    const before = state();
    expect(before).toMatch(/^[0-9a-f]{64}$/);
    expect(calls()).toEqual([before, before]);
    expect(run().status).toBe(0);
    expect(calls()).toHaveLength(2);
    file('src-tauri/crates/engine/src/new.rs', 'two');
    expect(run('yes').status).toBe(1);
    expect(state()).toBe(before);
    expect(readFileSync(first.stdout.trim(), 'utf8')).toContain(before);
    const edit = run('edit');
    expect(edit.status, edit.stderr).toBe(0);
    // The first copy had the requested stamp, but the source changed while Cargo was building.
    const [requested, retried] = calls().slice(-2);
    expect(retried).not.toBe(requested);
    expect(state()).toBe(retried);
    expect(state()).not.toBe(before);
    // A plain build can win Cargo's lock as soon as the preview build returns.
    // Put that whole build between Cargo and the first copy, with no timing bets.
    file('.cargo/bin/cp', `#!/bin/sh
set -eu
if [ ! -e "$CARGO_TARGET_DIR/replaced" ]; then
  touch "$CARGO_TARGET_DIR/replaced"
  (cd src-tauri && cargo build -p codealong-engine --bin codealong-engine)
fi
exec /bin/cp "$@"
`);
    file('src-tauri/peer/src/lib.rs', 'next');
    const raced = run();
    expect(raced.status, raced.stderr).toBe(0);
    expect(state()).not.toBe(retried);
    expect(calls().slice(-3)).toEqual([state(), 'plain', state()]);
    expect(readFileSync(raced.stdout.trim(), 'utf8')).toContain(state());
    if (shared) {
      const lastFolder = () => readFileSync(join(root, 'target/folders'), 'utf8').trim().split('\n').pop();
      expect(lastFolder()).toBe(join(root, 'target/.cargo-debug/tree/src-tauri'));
      file('src-tauri/crates/engine/local.log', 'ignored');
      const ignored = run();
      expect(ignored.status, ignored.stderr).toBe(0);
      expect(ignored.stderr).toContain('Git-ignored');
      expect(lastFolder()).toBe(join(root, 'src-tauri'));
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
