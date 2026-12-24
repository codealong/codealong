// What GitHub's workflows (.github/workflows) must hold to. It's here rather than beside them so
// that typecheck and lint read it, as land.test.ts is.
// The project has no types for node (the tests are the only code that runs there).
// @ts-expect-error no @types/node
import { spawnSync } from 'node:child_process';
// @ts-expect-error no @types/node
import { mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs';
// @ts-expect-error no @types/node
import { tmpdir } from 'node:os';
// @ts-expect-error no @types/node
import { fileURLToPath } from 'node:url';
import { expect, test } from 'vitest';

const folder: string = fileURLToPath(new URL('../.github/workflows/', import.meta.url));
const workflows: { name: string; text: string }[] = (readdirSync(folder) as string[])
  .filter((name) => /\.ya?ml$/.test(name))
  .map((name) => ({ name, text: readFileSync(folder + name, 'utf8') as string }));

const indentOf = (line: string) => line.search(/\S/);

// Each step of a workflow that uses `action`, as its lines: from the step's `- ` (an `if:` may
// come before its `uses:`) to the next line as indented as that, or less.
function stepsUsing(text: string, action: string): string[] {
  const lines = text.split('\n');
  const steps: string[] = [];
  lines.forEach((line, i) => {
    if (!new RegExp(`^\\s*(- )?uses: ${action}@`).test(line)) return;
    let start = i;
    while (start > 0 && !/^\s*- /.test(lines[start])) start--;
    const indent = indentOf(lines[start]);
    let end = start + 1;
    while (end < lines.length && !(lines[end].trim() && indentOf(lines[end]) <= indent)) end++;
    steps.push(lines.slice(start, end).join('\n'));
  });
  return steps;
}

// setup-zig keeps its cache in .zig-cache inside the checkout, which git doesn't ignore: a rerun
// of v0.31.0's release build restored the first attempt's cache there, and release.sh, which
// builds only a clean checkout, turned it down. Its cache also takes a new entry every run
// (ci.yml says what that did to the Rust caches).
test("every workflow's setup-zig step leaves its cache off", () => {
  const steps = workflows.flatMap(({ name, text }) => stepsUsing(text, 'mlugg/setup-zig').map((step) => ({ name, step })));
  expect(new Set(steps.map((s) => s.name))).toEqual(new Set(['ci.yml', 'browser-checks.yml', 'release.yml']));
  expect(steps.filter((s) => !/^\s+use-cache: false$/m.test(s.step))).toEqual([]);
});

const workflow = (name: string) => workflows.find((w) => w.name === name)?.text ?? '';

test('the browser checks use the headless engine without GTK, WebKitGTK, or placeholder dist', () => {
  const checks = workflow('browser-checks.yml');
  expect(checks).not.toBe('');
  expect(checks).not.toMatch(/libwebkit2gtk|libgtk-3|libayatana-appindicator/);
  expect(checks).not.toMatch(/dist\/index\.html/);
});

// Extract a top-level job block (`  <id>:` under `jobs:`) from a workflow file.
function jobBlock(text: string, id: string): string {
  const lines = text.split('\n');
  const start = lines.findIndex((line) => line === `  ${id}:`);
  if (start === -1) return '';
  let end = start + 1;
  while (end < lines.length && !(lines[end].trim() && indentOf(lines[end]) <= 2)) end++;
  return lines.slice(start, end).join('\n');
}

// Engine jobs (especially macOS, whose hosted runner pool is capacity-constrained) wait for the
// ~1-minute `ui` check so failing typecheck/lint/convention runs evict from the merge queue fast
// without occupying engine runners, while still running when `ui` is skipped (e.g. cache warms).
test('ci.yml gates engine jobs on ui passing or being skipped', () => {
  const ci = workflow('ci.yml');
  for (const job of ['linux', 'macos']) {
    const block = jobBlock(ci, job);
    expect(block).toMatch(/^\s+needs: \[plan, ui\]$/m);
    expect(block).toMatch(/needs\.ui\.result == 'success' \|\| needs\.ui\.result == 'skipped'/);
    expect(block).toMatch(/!cancelled\(\)/);
  }
});

// GitHub Actions has no merge_group `destroyed` trigger, so superseded merge-queue runs would keep
// consuming macOS runners unless `plan` cancels older runs no longer in `mergeQueue`.
test('ci.yml plan cancels superseded merge-queue runs with job-scoped actions: write', () => {
  const ci = workflow('ci.yml');
  expect(ci).toMatch(/^permissions:\n  contents: read\n  actions: read$/m);
  const plan = jobBlock(ci, 'plan');
  expect(plan).toMatch(/^\s+actions: write$/m);
  expect(plan).toMatch(/Cancel superseded merge-queue runs/);
  expect(plan).toMatch(/actions\/runs\/\$id\/cancel/);
});

// The shell a job's last step runs, as GitHub runs it: the lines of its `run: |`.
function runOf(block: string): string {
  const lines = block.split('\n');
  const at = lines.map((line) => /^\s+run: \|$/.test(line)).lastIndexOf(true);
  const indent = indentOf(lines[at]);
  const body = lines.slice(at + 1).filter((line) => !line.trim() || indentOf(line) > indent);
  return body.map((line) => line.slice(indent + 2)).join('\n');
}

// GitHub gave macOS's job no runner some thirty times a day, and a landing waited up to six hours
// on it (2026-12-23). Only that lets a change land without them: `abandoned`, which 48 of those 48
// jobs came to, where one that failed or was cancelled says so.
test('ci.yml lands a change without macOS’s tests only when GitHub had no runner for them', () => {
  const gate = runOf(jobBlock(workflows.find((w) => w.name === 'ci.yml')?.text ?? '', 'gate'));
  const went = (results: Record<string, string>) => {
    const env = { EVENT: 'merge_group', PLAN: 'success', SAID: '', UI: 'true success', BROWSER: 'false skipped', ENGINE: 'true', LINUX: 'true success', MACOS: 'true success', MACOS_TESTS: 'true', ...results };
    const ran = spawnSync('bash', ['--norc', '-e', '-c', gate], { env: { PATH: '/usr/bin:/bin', ...env }, encoding: 'utf8' });
    return [ran.status, /Not tested on macOS/.test(ran.stdout)];
  };
  expect(went({})).toEqual([0, false]);
  expect(went({ MACOS: 'true abandoned' })).toEqual([0, true]);
  for (const result of ['failure', 'cancelled', 'skipped']) expect(went({ MACOS: `true ${result}` })).toEqual([1, false]);
  // Nothing else goes without a runner, and a run asked for by hand is for what it says.
  expect(went({ LINUX: 'true abandoned' })).toEqual([1, false]);
  expect(went({ MACOS: 'true abandoned', LINUX: 'true failure' })).toEqual([1, true]);
  expect(went({ MACOS: 'true abandoned', EVENT: 'workflow_dispatch' })).toEqual([1, false]);
  // What main is owed, run alone: red when it fails.
  const alone = { EVENT: 'schedule', UI: 'false skipped', ENGINE: 'false', LINUX: 'false skipped' };
  expect(went(alone)).toEqual([0, false]);
  expect(went({ ...alone, MACOS: 'true failure' })).toEqual([1, false]);
  expect(went({ ...alone, MACOS: 'true abandoned' })).toEqual([0, true]);
  // One that made way for a later one isn't red; a landing's own, cancelled, still is (above).
  expect(went({ ...alone, EVENT: 'push', MACOS: 'true cancelled' })).toEqual([0, false]);
  // Filling the cache is no check.
  expect(went({ ...alone, EVENT: 'push', MACOS: 'true abandoned', MACOS_TESTS: 'false' })).toEqual([0, false]);
});

// Each shell here is asked for `--norc`: with node's pipe for its input and no SHLVL, bash takes
// itself for one started over a network, and Ubuntu's reads /etc/bash.bashrc, which fails under `-u`.

// A folder of the test's own to run in, gone after. Git goes by it alone: under a hook or a rebase's
// `--exec` the caller's GIT_DIR names the checkout, whatever folder this is in (land.test.ts); and a
// `cd` to what a failed `mktemp` printed stays in the checkout.
const OWN_FOLDER = `export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
      git_vars="$(git rev-parse --local-env-vars)" || exit 9
      unset $git_vars
      tmp="$(mktemp -d)" || exit 9
      [ -n "$tmp" ] && [ -d "$tmp" ] || exit 9
      trap 'rm -rf "$tmp"' EXIT
      cd "$tmp" || exit 9`;

// main is owed macOS's tests when the engine changed since they last ran there. Asked in a
// repository made for it, with a stand-in for GitHub that says which commit that was.
test('main is owed macOS’s tests once the engine changes without them', { timeout: 60_000 }, () => {
  const scripts: string = fileURLToPath(new URL('../scripts/', import.meta.url));
  const asked = spawnSync(
    'bash',
    [
      '--norc',
      '-euc',
      `${OWN_FOLDER}
      git init -q -b main . && git config user.name t && git config user.email t@t
      mkdir -p bin scripts src-tauri/crates/engine/src docs
      cp "$0/macos-owed.sh" "$0/land.sh" scripts/
      printf '#!/bin/sh\\n[ "$SAYS" != down ] || exit 1\\necho "$SAYS"\\n' > bin/gh && chmod +x bin/gh
      export PATH="$PWD/bin:$PATH"
      commit() { git add -A && git commit -q -m "$1" && git rev-parse HEAD; }
      tested="$(commit tested)"
      echo note > docs/guide.md && noted="$(commit note)"
      echo "docs: $(SAYS="$tested" scripts/macos-owed.sh)"
      echo '//' > src-tauri/crates/engine/src/lib.rs && changed="$(commit engine)"
      echo "engine: $(SAYS="$noted" scripts/macos-owed.sh)" | sed "s/$(echo "$noted" | cut -c1-9)/<noted>/"
      echo "tested: $(SAYS="$changed" scripts/macos-owed.sh)"
      echo "never: $(SAYS=none scripts/macos-owed.sh)"
      echo "down: $(SAYS=down scripts/macos-owed.sh 2>/dev/null)"`,
      scripts,
    ],
    { encoding: 'utf8' },
  );
  expect([asked.status, asked.stderr, asked.stdout.trim().split('\n').map((l: string) => l.trim())]).toEqual([
    0,
    '',
    ['docs:', 'engine: The engine changed since macOS\'s tests last ran, on <noted>.', 'tested:', "never: macOS's tests ran on none of main's last hundred commits.", 'down:'],
  ]);
});

// A landing's push and the half-hourly run ask for macOS's tests alone, and only when main is owed
// them; the daily one for everything.
test('ci.yml runs what main is owed on macOS alone, at a landing and every half hour', { timeout: 60_000 }, () => {
  const plan = runOf(jobBlock(workflows.find((w) => w.name === 'ci.yml')?.text ?? '', 'plan'));
  const planned = (cron: string, owed: string, event = 'schedule', actor = '') => {
    const ran = spawnSync(
      'bash',
      [
        '--norc',
        '-euc',
        `${OWN_FOLDER}
      mkdir bin scripts
      printf '#!/bin/sh\\necho "$OWED"\\n' > scripts/macos-owed.sh
      printf '#!/bin/sh\\necho 1\\n' > bin/gh
      chmod +x scripts/macos-owed.sh bin/gh
      export PATH="$PWD/bin:$PATH"
      export GITHUB_OUTPUT="$PWD/out"
      bash --noprofile --norc -eo pipefail -c "$0" > /dev/null
      grep "=true" out || true`,
        plan,
      ],
      { env: { PATH: '/usr/bin:/bin', EVENT: event, CRON: cron, OWED: owed, ACTOR: actor, BASE: '', LANDING: 'false', OWNER: 'acme', NAME: 'northwind' }, encoding: 'utf8' },
    );
    return [ran.stderr, ...ran.stdout.trim().split('\n')];
  };
  expect(planned('7,37 * * * *', 'The engine changed.')).toEqual(['', 'macos_tests=true', 'macos=true']);
  expect(planned('7,37 * * * *', '')).toEqual(['', '']);
  // The queue's own push, too: GitHub started the daily run seven hours late (2026-12-24).
  expect(planned('', 'The engine changed.', 'push', 'github-merge-queue[bot]')).toEqual(['', 'macos_tests=true', 'macos=true']);
  expect(planned('', '', 'push', 'github-merge-queue[bot]')).toEqual(['', '']);
  expect(planned('23 9 * * *', '')).toEqual(['', 'ui=true', 'engine=true', 'linux=true', 'macos_tests=true', 'macos=true']);
});

// The queue's run and main's have the same browser checks: the jobs are browser-checks.yml's, which
// both call, so that neither can come to run them its own way. On Linux alone, as GitHub's macOS
// runners are the ones a landing waits for.
test('the browser checks have one definition, called by the queue’s run and by main’s', () => {
  const runs = workflows.filter(({ text }) => /^\s+(if )?scripts\/checks\.sh .*--fixture/m.test(text)).map(({ name }) => name);
  expect(runs).toEqual(['browser-checks.yml']);
  for (const block of [jobBlock(workflow('ci.yml'), 'browser'), jobBlock(workflow('checks.yml'), 'checks')]) {
    expect(block).toMatch(/^\s+uses: \.\/\.github\/workflows\/browser-checks\.yml$/m);
    // From the start, beside the jobs they'd otherwise add their whole length to.
    expect(block).toMatch(/^\s+needs: plan$/m);
  }
  const on = [...workflow('browser-checks.yml').matchAll(/^\s+runs-on: (.*)$/gm)].map((m) => m[1]);
  expect(on).toEqual(['ubuntu-24.04', 'ubuntu-24.04']);
});

// engine.sh builds again when the stamp of the engine it's given isn't the one it works out, and the
// linker and Zig are only there when none was kept: so what it goes by is in the kept one's key.
test('the engine kept for the browser checks is kept by the scripts engine.sh goes by', () => {
  const engine = readFileSync(fileURLToPath(new URL('../scripts/engine.sh', import.meta.url)), 'utf8') as string;
  const key = /^\s+key: checks-engine-.*$/m.exec(workflow('browser-checks.yml'))?.[0] ?? '';
  for (const script of ['scripts/engine-state.py', 'scripts/target-dir.sh']) {
    expect(engine).toContain(script);
    expect(key).toContain(`'${script}'`);
  }
  expect(key).toContain("'scripts/engine.sh'");
});

// A run on main vouches for a commit only by the copy of the checks that commit has, which is both
// files' now.
test('main’s run checks its own commit when either file that says how it runs has changed since', () => {
  expect(workflow('checks.yml')).toMatch(/git diff --quiet "\$GITHUB_SHA" HEAD -- \.github\/workflows\/checks\.yml \.github\/workflows\/browser-checks\.yml;/);
});

// As GitHub runs a step's `shell: bash`.
function bash(script: string, env: Record<string, string>): { status: number | null; out: string } {
  // @ts-expect-error no @types/node
  const ran = spawnSync('bash', ['--noprofile', '--norc', '-eo', 'pipefail', '-c', script], { env: { PATH: process.env.PATH, ...env }, encoding: 'utf8' });
  return { status: ran.status, out: `${ran.stdout}${ran.stderr}` };
}

// `gate` is the one check main's rules require, so what it lets through is what lands: run here as
// GitHub runs it, on what each job can have come to.
test('gate fails for browser checks that were called for and didn’t pass, and passes when none were', () => {
  const ci = workflow('ci.yml');
  const block = jobBlock(ci, 'gate');
  expect(block).toMatch(/^\s+needs: \[plan, ui, browser, linux, macos\]$/m);
  expect(block).toMatch(/^\s+BROWSER: \$\{\{ needs\.plan\.outputs\.browser \}\} \$\{\{ needs\.browser\.result \}\}$/m);
  expect(jobBlock(ci, 'plan')).toMatch(/^\s+browser: \$\{\{ steps\.plan\.outputs\.browser \}\}$/m);
  const script = runOf(block);
  // A change to the windows alone, whose engine jobs had nothing to do, and one to the engine
  // beside them, with a macOS runner and without: that pass is macOS's tests' alone.
  const alone = { ENGINE: 'false', LINUX: 'false skipped', MACOS: 'false skipped', MACOS_TESTS: 'false' };
  const both = { ENGINE: 'true', LINUX: 'true success', MACOS: 'true success', MACOS_TESTS: 'true' };
  for (const engine of [alone, both, { ...both, MACOS: 'true abandoned' }]) {
    const gate = (browser: string) => bash(script, { EVENT: 'merge_group', PLAN: 'success', SAID: '', UI: 'true success', BROWSER: browser, ...engine });
    for (const passes of ['true success', 'false skipped']) {
      const ran = gate(passes);
      expect(ran.status, `${passes}: ${ran.out}`).toBe(0);
    }
    // Failed, cancelled, without a runner, never run, and run unasked.
    for (const fails of ['true failure', 'true cancelled', 'true abandoned', 'true skipped', 'true ', 'false failure']) {
      const ran = gate(fails);
      expect(ran.status, `${fails}: ${ran.out}`).toBe(1);
      expect(ran.out, fails).toContain('browser checks');
    }
  }
});

// With nothing to compare a change with the plan calls for everything, so what each way of
// starting leaves out of that is its own: main's pushes and its daily run have checks.yml.
test('the plan calls for the browser checks before a change lands, and leaves main’s to checks.yml', () => {
  const script = runOf(jobBlock(workflow('ci.yml'), 'plan'));
  const folder: string = mkdtempSync(`${tmpdir()}/plan-`);
  try {
    const planned = (event: string) => {
      const output = `${folder}/${event}`;
      const ran = bash(script, { EVENT: event, CRON: '23 9 * * *', ACTOR: 'someone', BASE: '', LANDING: 'false', GITHUB_OUTPUT: output, RUNNER_TEMP: folder });
      expect(ran.status, ran.out).toBe(0);
      const lines = (readFileSync(output, 'utf8') as string).split('\n');
      return ['ui', 'browser', 'linux', 'macos'].filter((job) => lines.includes(`${job}=true`));
    };
    for (const event of ['merge_group', 'pull_request', 'workflow_dispatch']) expect(planned(event), event).toEqual(['ui', 'browser', 'linux', 'macos']);
    for (const event of ['push', 'schedule']) expect(planned(event), event).toEqual(['ui', 'linux', 'macos']);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
});
