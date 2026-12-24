// Whether a run of CI passed is its `gate`'s to say (.github/workflows/ci.yml), not the run's own
// conclusion: GitHub calls a run a failure when a job got no runner, which `gate` lets macOS's job
// go without. What reads runs of CI is held to that here, over a stand-in for GitHub that cuts its
// answers with the jq each script hands `gh`, so only where there's a jq (GitHub's runners have it).
// The project has no types for node (the tests are the only code that runs there).
// @ts-expect-error no @types/node
import { spawnSync } from 'node:child_process';
// @ts-expect-error no @types/node
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
// @ts-expect-error no @types/node
import { tmpdir } from 'node:os';
// @ts-expect-error no @types/node
import { fileURLToPath } from 'node:url';
import { expect, test } from 'vitest';

const scripts: string = fileURLToPath(new URL('../scripts/', import.meta.url));
const jq = spawnSync('jq', ['--version']).status === 0;

type Job = { name: string; conclusion: string | null; runner_id?: number; steps?: object[] };
type Run = { id: number; conclusion: string | null; jobs?: Job[]; workflow?: string; event?: string; branch?: string; title?: string };

const ran = (name: string, conclusion: string | null): Job => ({ name, conclusion, runner_id: 7, steps: [{}] });
const noRunner = (name: string): Job => ({ name, conclusion: 'cancelled', runner_id: 0, steps: [] });

// GitHub's two ways of answering about runs: `gh run list`, by the filters it's given, and a run's
// jobs, by REST or as GraphQL has the gate's check. $DOWN is what it doesn't answer: "jobs", "list".
const GH = `#!/bin/bash
all="$*"
while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) workflow="$2" ;; --event) event="$2" ;; --status) how="$2" ;; --jq) filter="$2" ;; query=*) query="$1" ;;
  esac
  shift
done
case "$all" in
  "run list"*)
    [ "$DOWN" != list ] || exit 1
    jq -c --arg w "$workflow" --arg e "\${event:-}" --arg h "\${how:-}" '[.[] | select(.workflow == $w and ($e == "" or .event == $e) and ($h == "" or .conclusion == $h)) | del(.jobs)]' "$RUNS" | jq -cr "$filter" ;;
  "api graphql"*)
    [ "$DOWN" != jobs ] || exit 1
    case "$query" in *'checkName: "gate"'*) ;; *) exit 1 ;; esac
    ids="$(grep -oE 'actions/runs/[0-9]+' <<<"$query" | grep -oE '[0-9]+' | jq -s .)"
    jq -c --argjson ids "$ids" '{data: ([.[] | select(.databaseId as $id | $ids | index($id)) | {key: "r\\(.databaseId)", value: {databaseId, checkSuite: {checkRuns: {nodes: [.jobs[] | select(.name == "gate") | {conclusion: (.conclusion | ascii_upcase)}]}}}}] | from_entries)}' "$RUNS" | jq -cr "$filter" ;;
  "api repos/"*)
    [ "$DOWN" != jobs ] || exit 1
    id="\${all#*actions/runs/}"
    jq -c --argjson id "\${id%%/*}" '.[] | select(.databaseId == $id) | {jobs}' "$RUNS" | jq -cr "$filter" ;;
  *) exit 1 ;;
esac
`;

// What a script prints over runs of GitHub's, the newest first.
function over(runs: Run[], script: string, down = ''): { status: number | null; out: string[]; err: string } {
  const folder: string = mkdtempSync(`${tmpdir()}/gate-`);
  try {
    mkdirSync(`${folder}/bin`);
    writeFileSync(`${folder}/bin/gh`, GH);
    chmodSync(`${folder}/bin/gh`, 0o755);
    const listed = runs.map(({ id, conclusion, jobs = [], workflow = 'ci.yml', event = 'push', branch = 'main', title = '' }) => ({
      databaseId: id,
      status: conclusion === null ? 'in_progress' : 'completed',
      conclusion: conclusion ?? '',
      jobs,
      workflow,
      event,
      headBranch: branch,
      headSha: 'c0ffee0123456789',
      displayTitle: title,
      createdAt: '2026-12-24T20:33:31Z',
      workflowName: workflow === 'ci.yml' ? 'CI' : 'Browser checks',
      url: `https://github.com/acme/northwind/actions/runs/${id}`,
    }));
    writeFileSync(`${folder}/runs.json`, JSON.stringify(listed));
    // @ts-expect-error no @types/node
    const env = { ...process.env, PATH: `${folder}/bin:${process.env.PATH}`, RUNS: `${folder}/runs.json`, DOWN: down, BASH_ENV: '' };
    const went = spawnSync('bash', ['--noprofile', '--norc', '-c', script, scripts], { env, encoding: 'utf8' });
    return { status: went.status, out: went.stdout.split('\n').filter(Boolean), err: went.stderr };
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

test.skipIf(!jq)('the watch on main tells of a run of CI whose gate failed, and not of one that only got no macOS runner', () => {
  const owed: Run = { id: 1, conclusion: 'failure', jobs: [ran('plan', 'success'), noRunner('engine (macOS)'), ran('gate', 'success')] };
  const red: Run[] = [
    // macOS's tests failing for real.
    { id: 2, conclusion: 'failure', jobs: [ran('engine (macOS)', 'failure'), ran('gate', 'failure')] },
    // The daily run without something it was called for.
    { id: 3, conclusion: 'failure', event: 'schedule', jobs: [ran('ui', 'success'), noRunner('engine (Linux)'), ran('gate', 'failure')] },
    // No gate to go by: a run that timed out before it, and one that couldn't start.
    { id: 4, conclusion: 'timed_out', jobs: [ran('plan', 'timed_out')] },
    { id: 5, conclusion: 'startup_failure' },
    // The browser checks have none, and go by the run.
    { id: 6, conclusion: 'failure', workflow: 'checks.yml', jobs: [ran('browser checks / set (1)', 'failure')] },
  ];
  const watch = (runs: Run[], down = '') => over(runs, 'exec "$0/watch-main.sh"', down);
  const ids = (out: string[]) => out.map((line) => JSON.parse(line).id).sort();
  const told = watch([owed, ...red, { id: 7, conclusion: 'success', jobs: [ran('gate', 'success')] }]);
  expect([told.status, told.err, ids(told.out)]).toEqual([0, '', ['2', '3', '4', '5', '6']]);
  expect(JSON.parse(told.out[0])).toEqual({
    id: '2',
    title: 'CI failed on main at c0ffee01',
    url: 'https://github.com/acme/northwind/actions/runs/2',
    text: 'Run 2 of CI (failure, push), started 2026-12-24T20:33:31Z by commit c0ffee0123456789',
  });
  // Jobs that can't be read hide nothing, and runs that can't be listed aren't taken for none.
  expect(ids(watch([owed, ...red], 'jobs').out)).toEqual(['1', '2', '3', '4', '5', '6']);
  expect(watch([owed, ...red], 'list').status).not.toBe(0);
  expect(watch([])).toEqual({ status: 0, out: [], err: '' });
});

// land.sh's own words for how a run went, each a function of it called by itself.
const lands = (runs: Run[], call: string) =>
  over(
    runs,
    `for name in gate_passed own_run failed_run no_runner; do body=$(sed -n "/^$name() {/,/^}/p" "$0/land.sh"); eval "$body"; done
     repo=acme/northwind branch=topic head=c0ffee0123456789 since=2026-12-24T00:00:00Z log=/dev/null
     ${call} || echo "(no)"`,
  ).out;
const queued = { event: 'merge_group', branch: 'gh-readonly-queue/main/pr-12-abc' };
const passed: Run = { ...queued, id: 20, conclusion: 'failure', jobs: [ran('ui', 'success'), noRunner('crates (macOS)'), ran('gate', 'success')] };
const starved: Run = { ...queued, id: 21, conclusion: 'failure', jobs: [ran('ui', 'success'), noRunner('engine (Linux)'), ran('gate', 'failure')] };
const stopped: Run = { ...queued, id: 22, conclusion: 'cancelled', jobs: [ran('ui', 'failure'), noRunner('crates (macOS)'), ran('gate', 'failure')] };
const broken: Run = { ...queued, id: 23, conclusion: 'failure', jobs: [ran('engine (Linux)', 'failure'), noRunner('crates (macOS)'), ran('gate', 'failure')] };

test.skipIf(!jq)('a landing is queued again only when its last run failed for want of a runner alone', () => {
  expect(lands([starved], 'no_runner 12')).toEqual(['21 1']);
  expect(lands([starved, { ...starved, id: 19 }], 'no_runner 12')).toEqual(['21 2']);
  expect(lands([starved], 'no_runner 13')).toEqual(['(no)']);
  for (const run of [passed, stopped, broken]) expect(lands([run], 'no_runner 12'), `${run.id}`).toEqual(['(no)']);
  // Stopped for a failed `ui`, after a run that did without macOS and was made again.
  for (const before of [passed, starved]) expect(lands([stopped, before], 'no_runner 12'), `${before.id}`).toEqual(['(no)']);
});

test.skipIf(!jq)('a landing names a run whose gate failed as the one that failed, and its own run passes by its gate', () => {
  const at = 'https://github.com/acme/northwind/actions/runs/';
  expect(lands([passed], 'failed_run 12')).toEqual([]);
  expect(lands([passed, broken], 'failed_run 12')).toEqual([`23 ${at}23`]);
  expect(lands([stopped, passed], 'failed_run 12')).toEqual([`22 ${at}22`]);
  const own = (run: Run) => lands([{ ...run, event: 'pull_request', branch: 'topic', title: '#12 A change' }], 'own_run 12');
  expect(own(passed)).toEqual([`completed success 20 ${at}20`]);
  expect(own(broken)).toEqual([`completed failure 23 ${at}23`]);
  expect(own(stopped)).toEqual([`completed cancelled 22 ${at}22`]);
  expect(own({ id: 24, conclusion: null })).toEqual([`in_progress - 24 ${at}24`]);
  expect(lands([], 'own_run 12')).toEqual([]);
});
