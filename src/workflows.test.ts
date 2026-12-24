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

// A run on main vouches for a commit only by the copy of the checks that commit has, which is both
// files' now.
test('main’s run checks its own commit when either file that says how it runs has changed since', () => {
  expect(workflow('checks.yml')).toMatch(/git diff --quiet "\$GITHUB_SHA" HEAD -- \.github\/workflows\/checks\.yml \.github\/workflows\/browser-checks\.yml;/);
});

// The script of a job's last `run: |` step, as bash is given it.
function lastScript(block: string): string {
  const lines = block.split('\n');
  let start = lines.length;
  while (start > 0 && !/^\s+(- )?run: \|$/.test(lines[start - 1])) start--;
  const indent = indentOf(lines[start]);
  return lines
    .slice(start)
    .map((line) => line.slice(indent))
    .join('\n');
}

function bash(script: string, env: Record<string, string>): { status: number | null; out: string } {
  // @ts-expect-error no @types/node
  const ran = spawnSync('bash', ['-eo', 'pipefail', '-c', script], { env: { PATH: process.env.PATH, ...env }, encoding: 'utf8' });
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
  const script = lastScript(block);
  // A change to the windows alone, whose engine jobs had nothing to do.
  const gate = (browser: string) => bash(script, { PLAN: 'success', SAID: '', UI: 'true success', BROWSER: browser, ENGINE: 'false', LINUX: 'false skipped', MACOS: 'false skipped' });
  for (const passes of ['true success', 'false skipped']) {
    const ran = gate(passes);
    expect(ran.status, `${passes}: ${ran.out}`).toBe(0);
  }
  for (const fails of ['true failure', 'true cancelled', 'true skipped', 'true ', 'false failure']) {
    const ran = gate(fails);
    expect(ran.status, `${fails}: ${ran.out}`).toBe(1);
    expect(ran.out, fails).toContain('browser checks');
  }
});

// With nothing to compare a change with the plan calls for everything, so what each way of
// starting leaves out of that is its own: main's pushes and its daily run have checks.yml.
test('the plan calls for the browser checks before a change lands, and leaves main’s to checks.yml', () => {
  const script = lastScript(jobBlock(workflow('ci.yml'), 'plan'));
  const folder: string = mkdtempSync(`${tmpdir()}/plan-`);
  try {
    const planned = (event: string) => {
      const output = `${folder}/${event}`;
      const ran = bash(script, { EVENT: event, ACTOR: 'someone', BASE: '', LANDING: 'false', GITHUB_OUTPUT: output, RUNNER_TEMP: folder });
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
