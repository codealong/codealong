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

// An action that isn't GitHub's own is named by a commit, with the release it is beside it, so every
// run has the code that was read when it was chosen; docs/development.md (*Keeping main working*)
// has how to move one. Dependabot moves the version with the commit only where the comment ends with
// it. rust-toolchain takes its toolchain from the name it's used at, which a commit doesn't say.
test('every action that isn’t GitHub’s own is at a commit, with its version beside it', () => {
  const uses = workflows.flatMap(({ name, text }) =>
    [...text.matchAll(/^\s*(?:- )?uses: (.*)$/gm)].map((m) => ({ name, uses: m[1] })),
  );
  const others = uses.filter((u) => !/^(actions\/|\.\/)/.test(u.uses));
  expect(new Set(others.map((u) => u.uses.split('@')[0]))).toEqual(new Set(['dtolnay/rust-toolchain', 'mlugg/setup-zig', 'Swatinem/rust-cache']));
  expect(others.filter((u) => !/^[\w.-]+\/[\w./-]+@[0-9a-f]{40} # v\d+(\.\d+)*$/.test(u.uses))).toEqual([]);
  // One commit of each, whichever workflow it's in.
  expect(new Set(others.map((u) => u.uses)).size).toBe(3);
  const toolchains = workflows.flatMap(({ text }) => stepsUsing(text, 'dtolnay/rust-toolchain'));
  expect(toolchains.filter((step) => !/^\s+toolchain: stable$/m.test(step))).toEqual([]);
});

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

// What a workflow's token may do is said in the workflow, and a job that needs more asks for it
// itself: in release.yml, the job that makes the draft and the one that adds the installers to it.
test('every workflow’s token may only read, but for the jobs that say otherwise', () => {
  const writes: Record<string, string[]> = {};
  for (const { name, text: written } of workflows) {
    const text = written.replace(/\s+#.*$/gm, '');
    // A scope to a line, which is what's read below: not `write-all`, nor a map on the one line.
    expect(text, name).not.toMatch(/^\s*permissions:[ \t]*\S/m);
    const lines = text.split('\n');
    const own = lines.slice(lines.indexOf('permissions:') + 1);
    const said = own.slice(0, own.findIndex((line) => !line.startsWith('  ')));
    expect(lines, name).toContain('permissions:');
    expect(said, name).toContain('  contents: read');
    expect(said.filter((line) => !line.endsWith(': read')), name).toEqual([]);
    const jobs = [...text.slice(text.indexOf('\njobs:\n')).matchAll(/^  ([\w-]+):$/gm)].map((m) => m[1]);
    writes[name] = jobs.flatMap((job) => [...jobBlock(text, job).matchAll(/^      ([\w-]+): write$/gm)].map((m) => `${job} ${m[1]}`));
  }
  expect(writes).toEqual({
    'browser-checks.yml': [],
    'checks.yml': [],
    'ci.yml': ['plan actions', 'stop actions'],
    'homebrew.yml': [],
    'release.yml': ['release contents', 'publish-installers contents'],
  });
});

// The engine's jobs start beside `ui`, which is some two minutes off every landing that has both,
// and a failed `ui` stops them, so that a change that can't land doesn't hold a macOS runner. It
// still can't land: `gate` needs `ui`, and runs in a run that was cancelled. On main a run that
// cancelled itself would go unsaid, as scripts/watch-main.sh asks after no cancelled ones.
test('ci.yml starts the engine’s jobs beside ui, and stops them when it fails', () => {
  const ci = workflow('ci.yml');
  for (const job of ['linux', 'macos']) expect(jobBlock(ci, job)).toMatch(/^    needs: plan$/m);
  const stop = jobBlock(ci, 'stop');
  expect(stop).toMatch(/^    needs: \[plan, ui\]$/m);
  expect(/^    if: (.*)$/m.exec(stop)?.[1]).toBe(
    "${{ !cancelled() && needs.ui.result == 'failure' && needs.plan.outputs.engine == 'true' && github.ref != 'refs/heads/main' }}",
  );
  expect(stop).toMatch(/^      actions: write$/m);
  expect(stop).toMatch(/actions\/runs\/\$GITHUB_RUN_ID\/cancel/);
  const gate = jobBlock(ci, 'gate');
  expect(gate).toMatch(/^    needs: \[plan, ui, /m);
  expect(gate).toMatch(/^    if: always\(\)$/m);
  const watch = readFileSync(fileURLToPath(new URL('../scripts/watch-main.sh', import.meta.url)), 'utf8') as string;
  expect(watch).toMatch(/for how in failure timed_out startup_failure;/);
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

// The shell the last of a job's steps to have any runs, as GitHub runs it: the lines of its `run: |`.
function runOf(block: string): string {
  const lines = block.split('\n');
  const at = lines.map((line) => /^\s+run: \|$/.test(line)).lastIndexOf(true);
  const indent = indentOf(lines[at]);
  const after = lines.slice(at + 1);
  const end = after.findIndex((line) => line.trim() && indentOf(line) <= indent);
  const body = end === -1 ? after : after.slice(0, end);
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

// What the plan calls for, as the lines of its output, with stand-ins for what it asks:
// scripts/macos-owed.sh prints $OWED, Rust's own site has $RUST for its stable compiler (none,
// it doesn't answer), and GitHub keeps the caches whose keys are in $CACHES.
function planOf(env: Record<string, string>): string[] {
  const ran = spawnSync(
    'bash',
    [
      '--norc',
      '-euc',
      `${OWN_FOLDER}
      mkdir scripts bin
      printf '#!/bin/sh\\necho "$OWED"\\n' > scripts/macos-owed.sh
      cat > bin/curl <<'SH'
#!/bin/sh
[ -n "$RUST" ] || exit 6
printf '[pkg.cargo]\\nversion = "0.0.1 (aaaaaaaaa 2020-01-01)"\\n\\n[pkg.rustc]\\nversion = "%s"\\n\\n[pkg.rustc.target.x]\\nversion = "no"\\n' "$RUST"
SH
      cat > bin/gh <<'SH'
#!/bin/sh
case "$*" in
  *actions/caches*) key="\${2##*&key=}"; key="\${key%%&*}"; for kept in $CACHES; do case "$kept" in "$key"*) echo 1; exit ;; esac; done; echo 0 ;;
esac
SH
      chmod +x scripts/macos-owed.sh bin/curl bin/gh
      export PATH="$PWD/bin:$PATH" GITHUB_OUTPUT="$PWD/out" RUNNER_TEMP="$PWD"
      bash --noprofile --norc -eo pipefail -c "$0" > /dev/null
      cat out`,
      runOf(jobBlock(workflow('ci.yml'), 'plan')),
    ],
    { env: { PATH: '/usr/bin:/bin', CRON: '', OWED: '', RUST: '', CACHES: '', ACTOR: '', BASE: '', LANDING: 'false', OWNER: 'acme', NAME: 'northwind', ...env }, encoding: 'utf8' },
  );
  expect([ran.status, ran.stderr]).toEqual([0, '']);
  return ran.stdout.trim().split('\n');
}
const QUEUE_PUSH = { EVENT: 'push', ACTOR: 'github-merge-queue[bot]' };

// What macOS's job runs of cargo's tests under the name the plan gives it: its last step, over a
// cargo that only says what it was asked for.
function macosTests(job: string): string[] {
  const step = runOf(jobBlock(workflow('ci.yml'), 'macos')).replaceAll('/usr/bin/time', '/no/time');
  const ran = spawnSync(
    'bash',
    [
      '--norc',
      '-euc',
      `${OWN_FOLDER}
      mkdir bin && printf '#!/bin/sh\\necho "cargo $*" >> "$ASKED"\\n' > bin/cargo && printf '#!/bin/sh\\n' > bin/node && chmod +x bin/*
      export PATH="$PWD/bin:$PATH" ASKED="$PWD/asked" RUNNER_TEMP="$PWD/temp" CARGO_TARGET_DIR="$PWD/target" GITHUB_STEP_SUMMARY="$PWD/summary"
      bash --noprofile --norc -e -c "$0" > /dev/null 2>&1
      cat asked`,
      step,
    ],
    { env: { PATH: '/usr/bin:/bin', JOB: job }, encoding: 'utf8' },
  );
  expect([ran.status, ran.stderr]).toEqual([0, '']);
  return (ran.stdout as string).trim().split('\n').filter((line) => !line.includes('--no-run'));
}

// Linux's job runs acp's tests beside the rest, in two goes of cargo: between them they have to
// run every test, and either failing has to fail the job, the one behind it too.
test('Linux runs acp’s tests beside the others, and one that fails in either fails the job', () => {
  const step = runOf(jobBlock(workflow('ci.yml'), 'linux')).replaceAll('/usr/bin/time', '/no/time');
  const run = (failing: string, warm = '') => {
    const ran = spawnSync(
      'bash',
      [
        '--norc',
        '-euc',
        `${OWN_FOLDER}
        mkdir bin temp && printf '#!/bin/sh\\ncase "$*" in *--no-run*) exit 0;; esac\\necho "cargo $*" >> "$ASKED"\\necho "said by: $*"\\n[ "$*" != "$FAILING" ]\\n' > bin/cargo && printf '#!/bin/sh\\n' > bin/node && chmod +x bin/*
        export PATH="$PWD/bin:$PATH" ASKED="$PWD/asked" RUNNER_TEMP="$PWD/temp" CARGO_TARGET_DIR="$PWD/target" GITHUB_STEP_SUMMARY="$PWD/summary"
        touch asked
        said="$(bash --noprofile --norc -e -c "$0" 2>/dev/null)" && echo passed || echo failed
        printf '%s\\n' "$said" | grep -c "said by:" || true
        sort asked`,
        step,
      ],
      { env: { PATH: '/usr/bin:/bin', FAILING: failing, ONLY_WARM: warm }, encoding: 'utf8' },
    );
    expect([ran.status, ran.stderr]).toEqual([0, '']);
    return (ran.stdout as string).trim().split('\n');
  };
  const [rest, acp] = ['test --locked --lib -- --skip acp::', 'test --locked --lib -- acp::'];
  const both = ['2', `cargo ${rest}`, `cargo ${acp}`];
  expect(run('')).toEqual(['passed', ...both]);
  expect(run(rest)).toEqual(['failed', ...both]);
  expect(run(acp)).toEqual(['failed', ...both]);
  // Only the cache is wanted: nothing's run.
  expect(run('', '1')).toEqual(['passed', '0']);
});

// The queue's macOS job leaves out the engine crate's own tests, which main has after. Were that
// ever counted as all of them, they'd run on macOS once a day and a release could go out without:
// so the job's name says which it is, the step goes by that name, and scripts/macos-owed.sh asks
// after the one name whose job leaves nothing out.
test('only a macOS job that runs every test is called what main’s debt is paid by', () => {
  expect(jobBlock(workflow('ci.yml'), 'macos')).toMatch(/^    name: \$\{\{ needs\.plan\.outputs\.macos_job \}\}$/m);
  expect(jobBlock(workflow('ci.yml'), 'macos')).toMatch(/^          JOB: \$\{\{ needs\.plan\.outputs\.macos_job \}\}$/m);
  expect(jobBlock(workflow('ci.yml'), 'plan')).toMatch(/^      macos_job: \$\{\{ steps\.plan\.outputs\.macos_job \}\}$/m);
  const paidBy = /checkName: "([^"]*)"/.exec(readFileSync(fileURLToPath(new URL('../scripts/macos-owed.sh', import.meta.url)), 'utf8') as string)?.[1];
  const all = ['cargo test --locked --lib'];
  const jobOf = (env: Record<string, string>) => planOf(env).find((line) => line.startsWith('macos_job='))?.slice('macos_job='.length) ?? '';
  const starts = {
    queue: jobOf({ EVENT: 'merge_group' }),
    'pull request': jobOf({ EVENT: 'pull_request' }),
    'by hand': jobOf({ EVENT: 'workflow_dispatch' }),
    daily: jobOf({ EVENT: 'schedule', CRON: '23 9 * * *' }),
    'past the queue': jobOf({ EVENT: 'push', ACTOR: 'someone' }),
    'after a landing': jobOf({ ...QUEUE_PUSH, OWED: 'The engine changed.' }),
    'half-hourly': jobOf({ EVENT: 'schedule', CRON: '7,37 * * * *', OWED: 'The engine changed.' }),
    'nothing owed': jobOf(QUEUE_PUSH),
  };
  for (const [start, job] of Object.entries(starts)) {
    const ran = macosTests(job);
    expect(job === paidBy, `${start}: ${job} runs ${ran}`).toBe(ran.join() === all.join());
    // The queue's alone leaves some out, and those are the engine crate's own.
    if (start === 'queue') expect(ran).toEqual(['cargo test --locked --lib --workspace --exclude codealong-engine']);
    else expect(ran, start).toEqual(start === 'nothing owed' ? [] : all);
  }
});

// Main keeps a cache of the engine's dependencies for each platform, of one Rust. A new stable one
// finds none of them: the plan was satisfied with the old version's, and Linux's job took 14
// minutes for 6 until the daily run (2026-12-24).
test('main’s Rust caches are built again once there’s a new stable Rust', () => {
  const ci = workflow('ci.yml');
  for (const job of ['linux', 'macos']) {
    expect(stepsUsing(jobBlock(ci, job), 'dtolnay/rust-toolchain').join()).toMatch(/^\s+id: rust$/m);
    expect(stepsUsing(jobBlock(ci, job), 'Swatinem/rust-cache').join()).toMatch(/^\s+key: \$\{\{ steps\.rust\.outputs\.cachekey \}\}$/m);
  }
  const warms = (env: Record<string, string>) => planOf({ ...QUEUE_PUSH, ...env }).filter((line) => /^(linux|macos)=true$/.test(line));
  const RUST = '1.101.0 (4fe83d837 2026-12-22)';
  // As the actions name them: the toolchain's `cachekey`, then the job, the system and hashes.
  const kept = (rust: string, job: string) => `v0-rust-${rust}-${job}-Any-x64-4cb35139-b7093677`;
  expect(warms({ RUST, CACHES: `${kept('202612224fe8', 'linux')} ${kept('202612224fe8', 'macos')}` })).toEqual([]);
  expect(warms({ RUST, CACHES: `${kept('202612224fe8', 'linux')} ${kept('20261110aaaa', 'macos')}` })).toEqual(['macos=true']);
  expect(warms({ RUST, CACHES: `${kept('20261110aaaa', 'linux')} ${kept('20261110aaaa', 'macos')}` })).toEqual(['linux=true', 'macos=true']);
  // Rust's site not answering is no news of a new one.
  expect(warms({ CACHES: '' })).toEqual([]);
});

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

// GitHub starts scheduled runs hours late, so the queue's push to main asks for what main is owed,
// and the half-hourly run after it: macOS's tests alone, and only when they're owed. The daily one
// asks for everything.
test('a landing’s push and the half-hourly run are of what main is owed on macOS alone', { timeout: 60_000 }, () => {
  const called = (env: Record<string, string>) => planOf(env).filter((line) => line.endsWith('=true'));
  const half = { EVENT: 'schedule', CRON: '7,37 * * * *' };
  for (const asks of [half, QUEUE_PUSH]) {
    expect(called({ ...asks, OWED: 'The engine changed.' })).toEqual(['macos_tests=true', 'macos=true']);
    expect(called(asks)).toEqual([]);
  }
  expect(called({ EVENT: 'schedule', CRON: '23 9 * * *' })).toEqual(['ui=true', 'engine=true', 'linux=true', 'macos_tests=true', 'macos=true']);
  // One at a time, the latest waiting: landings close together take one of GitHub's Macs between them.
  expect(jobBlock(workflow('ci.yml'), 'macos')).toMatch(/needs\.plan\.outputs\.engine != 'true' && 'ci-macos-owed'/);
});

// What the script makes of GitHub's answer, by the jq it hands gh, where there's a jq to run it.
const jq = spawnSync('jq', ['--version']).status === 0;
test.skipIf(!jq)('main is owed macOS’s tests by the job that runs them all, once it ends or while it goes', () => {
  const script = readFileSync(fileURLToPath(new URL('../scripts/macos-owed.sh', import.meta.url)), 'utf8') as string;
  const asks = /checkName: "([^"]*)"/.exec(script)?.[1];
  const filter = /--jq '([^']*)'/.exec(script)?.[1] ?? '';
  type Run = { name: string; status: string; conclusion: string | null };
  // The commit of main it takes them to have run on last, of the newest first.
  const tested = (...history: Run[][]) => {
    const nodes = history.map((runs, i) => ({ oid: `c${i}`, checkSuites: { nodes: [{ checkRuns: { nodes: runs.filter((run) => run.name === asks) } }] } }));
    const answer = { data: { repository: { ref: { target: { history: { nodes } } } } } };
    return (spawnSync('jq', ['-r', filter], { input: JSON.stringify(answer), encoding: 'utf8' }).stdout as string).trim();
  };
  const ended = (name: string, conclusion: string): Run => ({ name, status: 'COMPLETED', conclusion });
  const before = [ended('engine (macOS)', 'SUCCESS')];
  expect(tested([], before)).toBe('c1');
  // The queue's run of the newest commit, which left the engine's own out, whatever it came to.
  for (const conclusion of ['SUCCESS', 'FAILURE', 'CANCELLED']) expect(tested([ended('crates (macOS)', conclusion)], before)).toBe('c1');
  expect(tested([ended('cache (macOS)', 'SUCCESS')], before)).toBe('c1');
  for (const conclusion of ['SUCCESS', 'FAILURE', 'TIMED_OUT']) expect(tested([ended('engine (macOS)', conclusion)], before)).toBe('c0');
  // Made way for, or no runner.
  expect(tested([ended('engine (macOS)', 'CANCELLED')], before)).toBe('c1');
  for (const status of ['QUEUED', 'PENDING', 'IN_PROGRESS']) expect(tested([{ name: 'engine (macOS)', status, conclusion: null }], before)).toBe('c0');
  expect(tested([ended('crates (macOS)', 'SUCCESS')])).toBe('none');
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
