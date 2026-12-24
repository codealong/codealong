// scripts/land.sh, which lands a branch on main: which checks it calls for for which files (CI
// asks it), what it asks before it touches anything, and a landing itself, in a repository made
// for the test with a remote of its own and a stand-in for GitHub. It's here rather than beside
// the script so that typecheck and lint read it, as within.test.ts is.
// The project has no types for node (the tests are the only code that runs there).
// @ts-expect-error no @types/node
import { spawn } from 'node:child_process';
// @ts-expect-error no @types/node
import { fileURLToPath } from 'node:url';
import { expect, test } from 'vitest';

// Decoded, for a checkout whose path has a space in it: a URL's pathname keeps it as %20.
const script: string = fileURLToPath(new URL('../scripts/land.sh', import.meta.url));
const catchUp: string = fileURLToPath(new URL('../scripts/catch-up-main.sh', import.meta.url));

type Run = { status: number | null; out: string; err: string };

// How long a run of the script may take before it's taken for hung. These are for a script
// that never ends, not for one that's slow: at a load near 1,000 on ten cores (2026-11-19) the
// whole landing below took 103 s by itself and over 150 s with the rest of the suite beside
// it, and failed a landing of something else for it.
const WAIT = 180_000;
const LANDING_WAIT = 900_000;
// A test that runs the script several times over, each with its own wait.
const SEVERAL = LANDING_WAIT + 20_000;

// Under a deadline of its own, and its process group killed after, as within.test.ts runs its
// script: the test's timer can't reach a script that hangs.
function run(command: string, args: string[], deadline = WAIT): Promise<Run> {
  return new Promise((done, fail) => {
    const child = spawn(command, args, { detached: true });
    const killGroup = () => {
      try {
        // @ts-expect-error no @types/node
        process.kill(-child.pid, 'SIGKILL');
      } catch {
        // The group is gone already: everything in it ended.
      }
    };
    let out = '';
    let err = '';
    child.stdout.on('data', (d: unknown) => (out += String(d)));
    child.stderr.on('data', (d: unknown) => (err += String(d)));
    const timer = setTimeout(() => {
      killGroup();
      fail(new Error(`${command} ${args.join(' ').slice(0, 80)} was still running after ${deadline} ms`));
    }, deadline);
    child.on('error', (e: Error) => {
      clearTimeout(timer);
      fail(e);
    });
    child.on('close', (status: number | null) => {
      clearTimeout(timer);
      killGroup();
      done({ status, out, err });
    });
  });
}

const land = (args: string[]) => run(script, args);

/** The checks a change to these files calls for: `ui`, `engine`, `checks` (the browser checks, on main after it lands), `browser` (the same before it lands), and `code` for one that needs a review. */
const plan = async (...paths: string[]) => (await land(['--plan', ...paths])).out.trim();

test('the docs alone run no checks and need no review', { timeout: SEVERAL }, async () => {
  expect(await plan('docs/guide.md', 'README.md', 'CONTRIBUTING.md', '.github/pull_request_template.md')).toBe('');
  // A plan written in design/ is words; the tokens there are read by both sides' tests.
  expect(await plan('design/plans/ios.md')).toBe('');
});

test('the words the engine’s tests hold run them, and the notes checked in vitest run ui, without a review', { timeout: SEVERAL }, async () => {
  // .claude/rules/snapshot.md is pinned on both sides (frontmatter in src/notes.test.ts, mode
  // lines in snapshot.rs).
  expect(await plan('.claude/rules/snapshot.md'), '.claude/rules/snapshot.md').toBe('ui engine');
  // The command's reference and the plugin's copies of the skills are pinned by cargo tests.
  for (const path of ['skills/codealong/SKILL.md', 'skills/codealong/references/reference.md', 'plugin/skills/orchestrate/SKILL.md']) {
    expect(await plan(path), path).toBe('engine');
  }
  // CLAUDE.md's size and rules list, the other .claude/rules/ files' frontmatter, the bundle's
  // LICENSE/NOTICE resources and THIRD_PARTY_NOTICES.md are checked by src/notes.test.ts under `ui`.
  for (const path of ['CLAUDE.md', 'AGENTS.md', '.claude/rules/preview.md', 'LICENSE', 'NOTICE', 'THIRD_PARTY_NOTICES.md']) {
    expect(await plan(path), path).toBe('ui');
  }
});

test('what the bundle carries of the skill and the plugin runs the engine’s checks and needs a review', { timeout: SEVERAL }, async () => {
  for (const path of ['.claude-plugin/marketplace.json', 'plugin/bin/codealong', 'plugin/hooks/hooks.json', '.codealong/config.toml', '.codealong/review.md']) {
    expect(await plan(path), path).toBe('engine code');
  }
});

test('the windows’ code, the browser checks and what runs them have the browser checks before they land, and need a review', { timeout: SEVERAL }, async () => {
  for (const path of ['src/App.tsx', 'src/ui/Quick.css', 'scripts/preview/queue-check.js', 'scripts/preview/runner.mjs', 'scripts/preview.sh', 'scripts/checks.sh', 'scripts/engine.sh', 'scripts/engine-state.py', 'scripts/target-dir.sh', 'vite.config.ts', 'index.html']) {
    expect(await plan(path), path).toBe('ui checks browser code');
  }
  // A name with a space, a quote or a tab in it is still the path it is.
  expect(await plan('src-tauri/src/odd "name"\tx.rs')).toBe('ui engine checks code');
});

test('a unit test, its stand-ins and a script no page loads run the unit tests alone', { timeout: SEVERAL }, async () => {
  for (const path of ['src/ui/Quick.test.ts', 'src/land.test.ts', 'src/boards/menus.test.tsx', 'scripts/land.sh', 'scripts/relaunch.sh']) {
    expect(await plan(path), path).toBe('ui code');
  }
});

test('a change to what’s installed installs it first, as a clean checkout would', { timeout: SEVERAL }, async () => {
  // One of the two changed without the other passes on what's installed here and fails CI's
  // clean install.
  expect(await plan('package.json')).toBe('ui checks browser code install');
  expect(await plan('package-lock.json')).toBe('ui checks browser code install');
});

test('the engine’s code runs every check, the browser’s only once it has landed: the windows’ tests read it, and the browser checks’ made-up Mac is its', { timeout: SEVERAL }, async () => {
  expect(await plan('src-tauri/src/board.rs')).toBe('ui engine checks code');
  expect(await plan('src-tauri/peer/types/src/model.rs')).toBe('ui engine checks code');
  // With the windows changed beside it, before it lands too.
  expect(await plan('src-tauri/src/board.rs', 'src/lanes.ts')).toBe('ui engine checks browser code');
});

test('what the engine’s tests read of the windows’ runs both', { timeout: SEVERAL }, async () => {
  for (const path of ['src/wire/types.ts', 'src/wire/commands.ts', 'src/wire/harness.ts', 'src/styles/tokens.css', 'src/ui/settings/GeneralPanes.tsx']) {
    expect(await plan(path), path).toBe('ui engine checks browser code');
  }
  // No page loads these, so a landing doesn't wait for the browser checks over them.
  for (const path of ['src/testing/ruleCases.json', 'src/testing/boardPushes.json', 'src/testing/reviewReplies.json', 'design/tokens.json']) {
    expect(await plan(path), path).toBe('ui engine checks code');
  }
  // The unit tests' own helpers there are no engine test's to read.
  expect(await plan('src/testing/tauri.ts', 'src/testing/dom.ts')).toBe('ui code');
});

test('several files call for what any of them does', { timeout: SEVERAL }, async () => {
  expect(await plan('docs/guide.md', 'src/menus.ts', '.claude/rules/snapshot.md')).toBe('ui engine checks browser code');
  expect(await plan('docs/guide.md', 'src/menus.ts', 'CLAUDE.md')).toBe('ui checks browser code');
  // The checks themselves changed: all of them run, to see they still do.
  for (const name of ['ci.yml', 'checks.yml', 'browser-checks.yml']) {
    expect(await plan(`.github/workflows/${name}`), name).toBe('ui engine checks browser code');
  }
  expect(await plan('.github/workflows/release.yml')).toBe('ui engine checks code');
  expect(await plan('.github/dependabot.yml')).toBe('code');
});

test('it says what it doesn’t understand before doing anything', { timeout: SEVERAL }, async () => {
  const unknown = await land(['--push-anyway']);
  expect(unknown.status).toBe(2);
  expect(unknown.err).toContain('Unknown argument --push-anyway');
  expect((await land(['--reviewed-by'])).status).toBe(2);
  expect((await land(['--no-review', ''])).status).toBe(2);
});

test('an option is never taken for who reviewed it', { timeout: SEVERAL }, async () => {
  // `--reviewed-by --check` read `--check` as the reviewer, and so would have landed.
  for (const flag of ['--reviewed-by', '--no-review']) {
    const run = await land([flag, '--check']);
    expect(run.status, flag).toBe(2);
    expect(run.out, flag).toBe('');
  }
});

// A repository with a remote, a main checkout and a worktree, as the script is run in: nothing
// of this Mac's git settings or hooks, and nothing left behind. GitHub is a stand-in for `gh`,
// written below: it keeps the one pull request the script opens, and its merge queue writes
// the branch's commits again on top of main in the test's own remote and removes the branch,
// as GitHub's rebase does, or puts the pull request out when the test says its checks fail. So
// what's tried is the landing itself: the rebase, the push of the branch, the pull request, the
// wait, and this branch and the main checkout caught up.
//
// It commits and pushes, so it must never do either anywhere but in its own folder: git's own
// variables are cleared first (under a hook or a rebase's `exec` they name the repository the
// test runs from, and every git command here would be run on that one; when git can't list
// them the test stops, since `unset` of nothing succeeds), every step of the
// setup stops the test if it fails (one that went on after a failed `cd` would commit and push
// from the checkout it started in), and `here` checks where it is before anything is written.
const LANDING = `
set -u
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
git_vars="$(git rev-parse --local-env-vars)" || exit 9
unset $git_vars
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com
tmp="$(mktemp -d)" || exit 9
[ -n "$tmp" ] && [ -d "$tmp" ] || exit 9
tmp="$(cd "$tmp" && pwd -P)" || exit 9
trap 'rm -rf "$tmp"' EXIT
step() { "$@" || { echo "setup failed: $*"; exit 9; }; }
here() { case "$(pwd -P)" in "$tmp"/*) ;; *) echo "not in the test's own folder: $(pwd -P)"; exit 9 ;; esac; }
commits() { sed 's/[0-9a-f]\\{7,\\}/<commit>/g'; }
step git init -q --bare "$tmp/origin.git"
step git clone -q "$tmp/origin.git" "$tmp/main" 2>/dev/null
step cd "$tmp/main"
here
step git checkout -q -b main
step mkdir -p scripts docs "$tmp/bin"
step cp "$1" "$2" scripts/
printf '%s\\n' one a b c d e >docs/a.md
step git add -A
step git commit -q -m first
step git push -q origin main

# GitHub, as the script asks it. What gh would have cut out of its answer with --jq is what
# this prints: where a pull request stands as "state queue merged id standing applies head",
# and a run of CI as "status conclusion id address". The files the test leaves say how it
# goes: "slow" holds how many looks the pull request's own run of CI is still going for, "no-run"
# makes it not appear (forever when empty, or for N looks before it shows), "run-err" makes gh
# run list fail, and "red" has it fail; "standing" has someone's request to merge the pull request by itself on
# it, and "conflicting" has main moved under it; "lost" loses GitHub's yes to queueing it
# ("late" holds how many looks it then takes to show as queued), and with "swapped" it has
# merged by then as another commit; "refused" has GitHub say no to queueing it, and "dropped"
# has the asking never reach it, and "muddled" has it queued with an error in the answering;
# "unseen" has it merged without origin's main having the commit yet; "fail" puts it out of
# the queue once
# it has been seen there, "gone" before anyone sees it there, and "mute" has GitHub not say
# whether it was; "lagging" holds how many looks, once it has been seen there, it's out of the
# queue, its only word of being put out "merged", before it shows as merged, as GitHub shows one
# the queue has just merged; "moved" has its branch pushed to. "behind" holds how many looks, once its
# branch has moved, the pull request still shows the commit it showed before, as GitHub shows a
# push a few seconds late; "runnerless" holds how many times the queue puts it out for want of a
# runner before one is found ("starved": how many it has so far); "pushed" has someone else push to its branch just after this landing
# has.
cat >"$tmp/bin/gh" <<'GH'
#!/bin/bash
f="$FAKE"
all="$*"
case "$1 $2" in
  "repo view") echo acme/northwind ;;
  "pr list")
    while [ $# -gt 1 ]; do
      [ "$1" != --head ] || asked_for="$2"
      shift
    done
    [ ! -f "$f/pr" ] || [ "$(cat "$f/head")" != "$asked_for" ] || cat "$f/pr"
    ;;
  "pr create")
    n=$(($(cat "$f/last" 2>/dev/null || echo 6) + 1))
    echo "$n" >"$f/last"
    echo "$n" >"$f/pr"
    rm -f "$f/evicted"
    while [ $# -gt 0 ]; do
      case "$1" in
        --title) echo "$2" >"$f/title" ;;
        --body-file) cp "$2" "$f/body" ;;
        --head) echo "$2" >"$f/head" ;;
      esac
      shift
    done
    echo "https://github.com/acme/northwind/pull/$n"
    ;;
  "run list")
    case "$all" in
      *workflow_dispatch*) echo "55 completed success https://github.com/acme/northwind/actions/runs/55" ;;
      *pull_request*)
        # The pull request's own run.
        if [ -f "$f/run-err" ]; then
          echo "gh: rate limit exceeded" >&2
          exit 1
        elif [ -f "$f/no-run" ] && [ ! -s "$f/no-run" ]; then
          :
        elif [ -f "$f/no-run" ] && [ "$(cat "$f/no-run")" -gt 0 ]; then
          echo $(($(cat "$f/no-run") - 1)) >"$f/no-run"
        elif [ -f "$f/red" ]; then
          echo "completed failure 77 https://github.com/acme/northwind/actions/runs/77"
        elif [ -f "$f/slow" ] && [ "$(cat "$f/slow")" -gt 0 ]; then
          echo $(($(cat "$f/slow") - 1)) >"$f/slow"
          echo "in_progress - 77 https://github.com/acme/northwind/actions/runs/77"
        else
          echo "completed success 77 https://github.com/acme/northwind/actions/runs/77"
        fi
        ;;
      *merge_group*)
        # The queue's runs that failed, a new one each time it found no runner.
        times="$(cat "$f/starved" 2>/dev/null || echo 1)"
        echo "$((200 + times)) $times"
        ;;
      *) echo "99 https://github.com/acme/northwind/actions/runs/99" ;;
    esac
    ;;
  "api repos/acme/northwind/actions/runs/"*"/jobs"*) [ -f "$f/starved" ] && echo true || echo false ;;
  "api graphql")
    case "$all" in
      *"mergeQueue(branch"*) [ -f "$f/no-queue" ] || echo Q_1 ;;
      *REMOVED_FROM_MERGE_QUEUE_EVENT*)
        [ ! -f "$f/mute" ] || exit 1
        # One put out for want of a runner has that as its last word until it's put out again.
        { [ ! -f "$f/evicted" ] && [ ! -f "$f/starved" ]; } || echo failed_checks
        # Merged by the queue, as GitHub notes it while the pull request still shows open.
        [ ! -f "$f/lagging" ] || echo merged
        ;;
      *dequeuePullRequest*)
        # Taken out of the queue, its branch left at the commit that was queued.
        rm -f "$f/queued"
        touch "$f/dequeued"
        ;;
      *enqueuePullRequest*)
        if [ -f "$f/refused" ]; then
          echo '{"data":{"enqueuePullRequest":null},"errors":[{"type":"UNPROCESSABLE","message":"Failed to add the pull request"}]}'
          exit 1
        fi
        [ ! -f "$f/dropped" ] || exit 1
        # A place in the queue, for the commit named.
        echo "$all" >"$f/asked"
        touch "$f/queued"
        rm -f "$f/evicted"
        echo 0 >"$f/looks"
        if [ -f "$f/swapped" ]; then
          number="$(cat "$f/pr")"
          rm -f "$f/pr" "$f/queued"
          echo "MERGED - $(git --git-dir="$f/origin.git" rev-parse main) PR_$number - MERGEABLE 0000000000000000000000000000000000000000" >"$f/merged.$number"
        fi
        if [ -f "$f/muddled" ]; then
          echo '{"data":{"enqueuePullRequest":{"mergeQueueEntry":null}},"errors":[{"type":"INTERNAL","path":["enqueuePullRequest","mergeQueueEntry","id"],"message":"Something went wrong"}]}'
          exit 1
        fi
        # Taken, with the answer lost on its way back.
        [ ! -f "$f/lost" ] || exit 1
        ;;
      *mergeQueueEntry*)
        # A pull request that merged stays merged, whoever asks after.
        number="\${all##*number=}"
        number="\${number%% *}"
        if [ -f "$f/merged.$number" ]; then
          cat "$f/merged.$number"
          exit 0
        fi
        branch="$(cat "$f/head")"
        if [ -f "$f/pushed" ] && git --git-dir="$f/origin.git" rev-parse -q --verify "refs/heads/$branch" >/dev/null; then
          rm "$f/pushed"
          theirs="$(git --git-dir="$f/origin.git" commit-tree -p "refs/heads/$branch" -m "someone else's" "refs/heads/$branch^{tree}")" &&
            git --git-dir="$f/origin.git" update-ref "refs/heads/$branch" "$theirs" || exit 1
        fi
        at="$(git --git-dir="$f/origin.git" rev-parse -q --verify "refs/heads/$branch" || cat "$f/at")"
        if [ -f "$f/behind" ] && [ "$(cat "$f/behind")" -gt 0 ] && [ -f "$f/at" ] && [ "$(cat "$f/at")" != "$at" ]; then
          echo $(($(cat "$f/behind") - 1)) >"$f/behind"
          at="$(cat "$f/at")"
        fi
        echo "$at" >"$f/at"
        if [ ! -f "$f/queued" ]; then
          standing=-
          [ ! -f "$f/standing" ] || standing=set
          applies=MERGEABLE
          [ ! -f "$f/conflicting" ] || applies=CONFLICTING
          echo "OPEN - - PR_$number $standing $applies $at"
          exit 0
        fi
        if [ -f "$f/late" ] && [ "$(cat "$f/late")" -gt 0 ]; then
          echo $(($(cat "$f/late") - 1)) >"$f/late"
          echo "OPEN - - PR_$number - MERGEABLE $at"
          exit 0
        fi
        looks=$(($(cat "$f/looks") + 1))
        echo "$looks" >"$f/looks"
        if [ -f "$f/moved" ]; then
          echo "OPEN QUEUED - PR_$number - MERGEABLE 0000000000000000000000000000000000000000"
        elif [ -f "$f/runnerless" ] && [ "$looks" -gt 1 ] && [ "$(cat "$f/runnerless")" -gt 0 ]; then
          # And the next time it's queued, it takes a look to show there.
          echo $(($(cat "$f/runnerless") - 1)) >"$f/runnerless"
          echo $(($(cat "$f/starved" 2>/dev/null || echo 0) + 1)) >"$f/starved"
          echo 1 >"$f/late"
          rm -f "$f/queued"
          echo "OPEN - - PR_$number - MERGEABLE $at"
        elif [ -f "$f/gone" ] || { [ -f "$f/fail" ] && [ "$looks" -gt 1 ]; }; then
          rm -f "$f/queued"
          touch "$f/evicted"
          echo "OPEN - - PR_$number - MERGEABLE $at"
        elif [ "$looks" = 1 ]; then
          echo "OPEN AWAITING_CHECKS - PR_$number - MERGEABLE $at"
        elif [ -f "$f/lagging" ] && [ "$(cat "$f/lagging")" -gt 0 ]; then
          echo $(($(cat "$f/lagging") - 1)) >"$f/lagging"
          echo "OPEN - - PR_$number - MERGEABLE $at"
        else
          # The queue: the branch's commits written again on top of main, by another hand,
          # and the branch removed, as the repository is set to.
          branch="$(cat "$f/head")"
          rm -rf "$f/queue"
          git clone -q "$f/origin.git" "$f/queue" 2>/dev/null && cd "$f/queue" && git checkout -q main &&
            GIT_COMMITTER_NAME=queue git cherry-pick "main..origin/$branch" >/dev/null &&
            { [ -f "$f/unseen" ] || git push -q origin main ":$branch"; } || exit 1
          rm -f "$f/pr" "$f/queued"
          echo "MERGED - $(git rev-parse HEAD) PR_$number - MERGEABLE $at" | tee "$f/merged.$number"
        fi
        ;;
    esac
    ;;
esac
GH
step chmod +x "$tmp/bin/gh"
# Stand-in for codealong: records pr link calls without touching the user's real pr-links.json.
cat >"$tmp/bin/codealong" <<'CA'
#!/bin/bash
f="$FAKE"
echo "$*" >>"$f/linked"
[ ! -f "$f/codealong-fail" ] || exit 1
CA
step chmod +x "$tmp/bin/codealong"
export FAKE="$tmp" PATH="$tmp/bin:$PATH" CODEALONG_LAND_POLL=0
onmain() { git -C "$tmp/origin.git" log --format=%s main | tr '\\n' ','; }
onorigin() { git -C "$tmp/origin.git" for-each-ref --format='%(refname:short)' refs/heads | tr '\\n' ' '; }
landed() { grep -E '^(Landed|Nothing to land|Reviewed)' | commits | paste -sd' ' -; }

step git worktree add -q "$tmp/topic" -b topic origin/main
echo x >docs/b.md
# Beside the lines the branch is about to change, though not on them: the queue's copy of its
# commit then isn't the same patch as the commit, and a rebase onto main writes it again (as
# nothing) rather than skip it.
printf '%s\\n' one a b "c, moved" d e >docs/a.md
step git add -A
step git commit -q -m "main moved"
step git push -q origin main
step cd "$tmp/topic"
here
echo two >>docs/a.md
step git commit -q -am "docs: two"
was="$(git rev-parse HEAD)"
# A tag on the commit, in a checkout set to push tags with their commits: a landing pushes the
# branch alone.
step git tag -a -m "a version" v9.9.9
step git config push.followTags true
# And a second branch at the commit, in a checkout set to move such branches along with a
# rebase: catching this one up leaves that one where it is.
step git branch keep
step git config rebase.updateRefs true
# Main has moved, and the branch lands as it is: the queue writes it on top. Its own run of CI
# takes a moment, which is waited for before it's queued.
echo 2 >"$tmp/slow"
echo "landing: $(scripts/land.sh 2>&1 | landed)"
rm "$tmp/slow"
echo "main: $(onmain)"
echo "the main checkout: $(git -C "$tmp/main" log --format=%s -1)"
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] && [ "$(git rev-parse HEAD)" != "$was" ] && echo "this branch is where main is, as the queue wrote it"
[ "$(git rev-parse keep)" = "$was" ] && echo "and a second branch at the commit it was at is still there"
echo "its pull request: $(cat "$tmp/title"), $(grep -c 'scripts/land.sh queues this' "$tmp/body") line for CI"
echo "linked to session: $(cat "$tmp/linked")"
echo "queued as the commit it pushed, and no other: $(grep -c "head=$(cat "$tmp/at") " "$tmp/asked")"
echo "origin's branches after: $(onorigin)"
here
echo 'echo hi' >scripts/new.sh
step git add -A
step git commit -q -m "a script"
echo stray >left-here.txt
scripts/land.sh --no-review "a test" >/dev/null 2>&1
echo "with a file git doesn't know of: $?"
rm left-here.txt
# A merge under way that has nothing uncommitted to show for it (what it merges changes
# nothing): the move to main at the end of a landing would be the end of it.
step git commit -q --allow-empty -m "nothing"
step git reset -q --hard HEAD~1
git merge -q --no-ff --no-commit HEAD@{1} >/dev/null 2>&1
scripts/land.sh --no-review "a test" >"$tmp/out" 2>&1
echo "with a merge under way: $? $(grep -c 'MERGE_HEAD' "$tmp/out")"
step git merge --abort
# And a run of cherry-picks with some still to go, as git leaves it between two of them: its
# list of what's left, and nothing else to say so.
step mkdir "$(git rev-parse --git-path sequencer)"
scripts/land.sh --no-review "a test" >"$tmp/out" 2>&1
echo "with picks still to go: $? $(grep -c '(sequencer)' "$tmp/out")"
step rmdir "$(git rev-parse --git-path sequencer)"
# Its checks fail in the queue: it's put out, and stays a pull request.
touch "$tmp/fail"
scripts/land.sh --reviewed-by "an account, a model" >"$tmp/out" 2>&1
echo "put out of the queue: $? $(grep -c 'put pull request #8 out: failed_checks' "$tmp/out") $(grep -c 'gh run view 99 --log-failed' "$tmp/out")"
echo "main, after: $(onmain)"
# Fixed, main having moved meanwhile, and rebased onto it by hand, as one that didn't apply
# would have to be.
step git -C "$tmp/main" pull -q origin main
echo y >"$tmp/main/docs/c.md"
step git -C "$tmp/main" add -A
step git -C "$tmp/main" commit -q -m "main moved again"
step git -C "$tmp/main" push -q origin main
rm "$tmp/fail"
echo 'echo hello' >scripts/new.sh
step git commit -q -am "a script, fixed"
step git fetch -q origin main
step git rebase -q origin/main
# Someone has its pull request set to merge by itself: nothing is pushed to one that would land
# whatever it was given.
touch "$tmp/standing"
scripts/land.sh --reviewed-by "an account, a model" >"$tmp/out" 2>&1
echo "set to merge by itself: $? $(grep -c 'disable-auto' "$tmp/out"), origin's still $(git -C "$tmp/origin.git" log --format=%s -1 topic)"
rm "$tmp/standing"
# Landed again: the same pull request, and the branch pushed over this script's own earlier
# push of it. GitHub's yes to queueing it is lost on its way back, and it takes GitHub a look
# or two to show it queued: waited for, not taken for a no.
touch "$tmp/lost"
echo 2 >"$tmp/late"
echo "landing again: $(scripts/land.sh --reviewed-by "an account, a model" 2>&1 | landed)"
rm "$tmp/lost" "$tmp/late"
echo "main: $(onmain) ($(cat "$tmp/last") pull requests)"
# A branch of this name that someone else pushed, with work of theirs on it, isn't pushed over.
step git -C "$tmp/main" pull -q origin main
step git -C "$tmp/main" checkout -q -b theirs
echo t >"$tmp/main/docs/t.md"
step git -C "$tmp/main" add -A
step git -C "$tmp/main" commit -q -m "theirs"
step git -C "$tmp/main" push -q origin theirs
step git -C "$tmp/main" checkout -q main
step git -C "$tmp/main" branch -q -D theirs
step git worktree add -q "$tmp/theirs" -b theirs origin/main
step cd "$tmp/theirs"
here
echo three >>docs/a.md
step git commit -q -am "docs: three"
scripts/land.sh >"$tmp/out" 2>&1
echo "over someone else's branch: $? $(grep -c "isn't what this" "$tmp/out"), theirs still $(git -C "$tmp/origin.git" log --format=%s -1 theirs)"
# The checks alone, on a branch of their own that's gone after.
step git branch -q -m mine
# With a version's tag on the commit: neither the push that makes the branch nor the one that
# removes it takes the tag along.
step git tag -a -m "another version" v9.9.8
echo "checked: $(scripts/land.sh --check 2>&1 | tail -1 | commits)"
echo "origin's branches after: $(onorigin), with $(git -C "$tmp/origin.git" tag | wc -l | tr -d ' ') tags"
# Queued and left: GitHub lands it with nobody waiting, and asking again says so and catches up.
echo "queued and left: $(scripts/land.sh --no-wait 2>&1 | head -1 | commits)"
echo "asked again, still queued: $(scripts/land.sh --no-wait 2>&1 | head -1 | commits)"
gh api graphql mergeQueueEntry number=9 >/dev/null
gh api graphql mergeQueueEntry number=9 >/dev/null
echo "asked again: $(scripts/land.sh 2>&1 | landed)"
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] && echo "and this branch is where main is"
# Stopped while the pull request's own run of CI was still going, before there was a place in
# the queue to ask for: asked again, it's queued then, not waited on as if it had been.
echo four >>docs/a.md
step git commit -q -am "docs: four"
echo 99 >"$tmp/slow"
CODEALONG_LAND_WAIT=-1 scripts/land.sh >"$tmp/out" 2>&1
echo "stopped before it was queued: $? ($(ls "$tmp" | grep -c '^queued$') queued)"
rm "$tmp/slow"
# Asked again while GitHub won't say whether it was put out of the queue meanwhile: no answer
# isn't "it wasn't", and nothing is asked of it.
touch "$tmp/mute"
scripts/land.sh >"$tmp/out" 2>&1
echo "with no word on whether it was put out: $? ($(ls "$tmp" | grep -c '^queued$') queued)"
rm "$tmp/mute"
# Taken up again, and queued with an error in GitHub's answering, which it takes a look to show
# as queued: an error isn't a no unless it says so.
touch "$tmp/muddled"
echo 1 >"$tmp/late"
echo "asked again: $(scripts/land.sh 2>&1 | landed)"
rm "$tmp/muddled" "$tmp/late"
# Put out before anyone saw it in the queue: still said, not waited on for ever.
echo five >>docs/a.md
step git commit -q -am "docs: five"
touch "$tmp/gone"
scripts/land.sh >"$tmp/out" 2>&1
echo "put out unseen: $? $(grep -c 'put pull request #11 out: failed_checks' "$tmp/out")"
rm "$tmp/gone"
# Its branch pushed to by someone else while it's in the queue: no longer this landing's. Said,
# and left in the queue, which whoever pushed may have asked for. (Here they take it out.)
touch "$tmp/moved"
scripts/land.sh >"$tmp/out" 2>&1
echo "its branch moved under it: $? $(grep -c "no longer this landing's" "$tmp/out") $(grep -c 'take it out on its page' "$tmp/out")"
rm "$tmp/moved" "$tmp/queued"
# Its own run of CI fails: it's said with that run, and nothing is queued.
touch "$tmp/red"
scripts/land.sh >"$tmp/out" 2>&1
echo "its own run of CI failing: $? $(grep -c "can't join the queue" "$tmp/out") $(grep -c 'gh run view 77 --log-failed' "$tmp/out") ($(ls "$tmp" | grep -c '^queued$') queued)"
rm "$tmp/red"
# Main moved under its pull request, which no longer applies: said at once, where its own run
# of CI would never come.
touch "$tmp/conflicting"
scripts/land.sh >"$tmp/out" 2>&1
echo "main moved under its pull request: $? $(grep -c 'no longer applies on main' "$tmp/out")"
rm "$tmp/conflicting"
noted() { ls "$tmp/main/.git/codealong-landing" | grep -c 'sent$'; }
# GitHub drops the pull_request event so CI's own run never shows up: stops after 15 empty
# answers rather than waiting three hours, keeps it noted, and tells how to reopen it.
touch "$tmp/no-run"
scripts/land.sh >"$tmp/out" 2>&1
echo "its own run of CI never shows up: $? $(grep -c 'never showed up' "$tmp/out") $(grep -c 'gh pr close 11 && gh pr reopen 11' "$tmp/out") ($(ls "$tmp" | grep -c '^queued$') queued, $(noted) noted)"
rm "$tmp/no-run"
# gh run list fails rather than answering empty: says it couldn't read it (never tells you to
# close and reopen the PR on the strength of no answer), prints gh's stderr, and keeps it noted.
touch "$tmp/run-err"
scripts/land.sh >"$tmp/out" 2>&1
echo "gh fails reading its own run of CI: $? $(grep -c "Couldn't read CI's own run" "$tmp/out") $(grep -c 'waiting for its own run of CI' "$tmp/out") $(grep -c 'rate limit exceeded' "$tmp/out") $(grep -c 'gh pr close' "$tmp/out") ($(ls "$tmp" | grep -c '^queued$') queued, $(noted) noted)"
rm "$tmp/run-err"
# Resuming once GitHub answers again: a few empty looks before the run appears (the usual
# post-create delay) and then a live in_progress run taking more than 15 looks are both waited
# through, then GitHub says no to queueing it, with why: said, and that landing is over.
echo 3 >"$tmp/no-run"
echo 16 >"$tmp/slow"
touch "$tmp/refused"
scripts/land.sh >"$tmp/out" 2>&1
echo "refused a place in the queue: $? $(grep -c "wouldn't queue" "$tmp/out") ($(noted) noted, no-run=$(cat "$tmp/no-run"), slow=$(cat "$tmp/slow"))"
rm "$tmp/refused" "$tmp/no-run" "$tmp/slow"
# No answer at all to the asking, and no sign of it in the queue after a few looks: not called
# a refusal, and still noted, to be taken up again (as the next step does).
touch "$tmp/dropped"
scripts/land.sh >"$tmp/out" 2>&1
echo "no answer to the asking: $? $(grep -c "wouldn't queue" "$tmp/out") ($(noted) noted)"
rm "$tmp/dropped"
# GitHub's yes lost, and the pull request merged by then as another commit than this one: not
# said to be queued, though it isn't waited for.
touch "$tmp/lost" "$tmp/swapped"
scripts/land.sh --no-wait >"$tmp/out" 2>&1
echo "merged as another commit: $? $(grep -c '^Queued' "$tmp/out") $(grep -c 'not the commit this landing pushed' "$tmp/out")"
rm "$tmp/lost" "$tmp/swapped"
# Another landing of this branch under way here: its turn is held, as the script holds it.
python3 -c 'import fcntl, os, sys, time
held = os.open(sys.argv[1], os.O_RDWR | os.O_CREAT, 0o644)
fcntl.flock(held, fcntl.LOCK_EX)
os.ftruncate(held, 0)
os.write(held, b"pid 4242")
open(sys.argv[1] + ".taken", "w").close()
time.sleep(300)' "$tmp/main/.git/codealong-landing/$(printf %s mine | git hash-object --stdin).turn" &
other=$!
until ls "$tmp/main/.git/codealong-landing"/*.turn.taken >/dev/null 2>&1; do sleep 0.1; done
scripts/land.sh >"$tmp/out" 2>&1
echo "while another landing of it runs: $? $(grep -c 'Another landing of mine is under way here (pid 4242)' "$tmp/out")"
kill "$other"
wait "$other" 2>/dev/null
# Without main's merge queue, asking GitHub to merge would merge unchecked.
touch "$tmp/no-queue"
# Started as the script from before would start it, holding that one's turn: let go.
sleep 300 &
old=$!
bash -c 'export CODEALONG_LANDING_HELD=$$ CODEALONG_LANDING_HOLDER="$1"; exec scripts/land.sh' land "$old" >"$tmp/out" 2>&1
echo "with no merge queue: $? $(grep -c 'has no merge queue' "$tmp/out")"
wait "$old" 2>/dev/null
[ $? -gt 128 ] && echo "and the turn of the script before this one is let go"
rm "$tmp/no-queue"
# Main has changed the same lines meanwhile: it's said, and the checkout is left as it was,
# with nothing pushed.
step git -C "$tmp/main" pull -q origin main
echo other >>"$tmp/main/docs/a.md"
step git -C "$tmp/main" commit -q -am "main, on the same lines"
step git -C "$tmp/main" push -q origin main
there="$(git -C "$tmp/origin.git" rev-parse mine)"
echo six >>docs/a.md
step git commit -q -am "docs: six"
was="$(git rev-parse HEAD)"
scripts/land.sh >"$tmp/out" 2>&1
echo "not applying on main: $? $(grep -c "doesn't apply on origin/main" "$tmp/out") $(grep -c '^CONFLICT' "$tmp/out")"
[ "$(git rev-parse HEAD)" = "$was" ] && [ -z "$(git status --porcelain)" ] && [ "$(git -C "$tmp/origin.git" rev-parse mine)" = "$there" ] && echo "and it's left as it was, here and on origin"
# A branch whose first commit has landed, as the queue's copy of it, with one on top that
# hasn't: rebased first, which drops the copy.
step git worktree add -q "$tmp/half" -b half origin/main
step cd "$tmp/half"
here
echo h >docs/h.md
step git add -A
step git commit -q -m "half: one"
step env GIT_COMMITTER_NAME=queue git -C "$tmp/main" cherry-pick "$(git rev-parse HEAD)" >/dev/null
step git -C "$tmp/main" push -q origin main
echo i >docs/i.md
step git add -A
step git commit -q -m "half: two"
scripts/land.sh >"$tmp/out" 2>&1
echo "half of it landed already: $? $(grep -c 'come to nothing and drop out' "$tmp/out")"
# A change that differs from one main has only by its whitespace is still a change: git takes
# the two patches for one, and a landing that went by that would call it landed and drop it.
step git worktree add -q "$tmp/spaced" -b spaced origin/main
step cd "$tmp/spaced"
here
echo 'say("a b")' >docs/s.md
step git add -A
step git commit -q -m "spaced: a b"
echo 'say("ab")' >"$tmp/main/docs/s.md"
step git -C "$tmp/main" add -A
step git -C "$tmp/main" commit -q -m "main: ab"
step git -C "$tmp/main" push -q origin main
was="$(git rev-parse HEAD)"
scripts/land.sh >"$tmp/out" 2>&1
echo "differing from main's only by a space: $? $(grep -c 'Nothing to land' "$tmp/out") $(grep -c "doesn't apply on origin/main" "$tmp/out") $([ "$(git rev-parse HEAD)" = "$was" ] && echo kept)"
# A branch that adds a file and takes it away again, where main has since been given the same
# file from elsewhere: merging it would change nothing, so there's nothing to land, and the
# branch goes to main as it is. A rebase of its commits would have skipped the adding for
# main's and written the taking away on top of main, one landing from taking main's file away.
step git worktree add -q "$tmp/undone" -b undone origin/main
step cd "$tmp/undone"
here
echo u >docs/u.md
step git add -A
step git commit -q -m "undone: add"
step git rm -q docs/u.md
step git commit -q -m "undone: take away"
echo u >"$tmp/main/docs/u.md"
step git -C "$tmp/main" add -A
step git -C "$tmp/main" commit -q -m "main: the same file"
step git -C "$tmp/main" push -q origin main
scripts/land.sh >"$tmp/out" 2>&1
echo "adding and taking away what main has since: $? $(grep -c '^Nothing to land' "$tmp/out") $([ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] && [ -f docs/u.md ] && echo at main, with its file)"
# Another session commits in this checkout just after the branch has been moved to main,
# before the script reads where the checkout stands: slipped in by a git that does that (the
# word of git's to do it before is in the test's "meanwhile", with a file and what to put in
# it; it waits for the checkout to be at origin's main) and then what it was asked. The branch
# has a commit main doesn't, and isn't said to be at origin/main.
step git worktree add -q "$tmp/shared" -b shared origin/main
step cd "$tmp/shared"
here
echo s >docs/shared.md
step git add -A
step git commit -q -m "shared: one"
echo 'say("ab")' >"$tmp/main/docs/late.md"
step git -C "$tmp/main" add -A
step git -C "$tmp/main" commit -q -m "main: late"
step git -C "$tmp/main" push -q origin main
step mkdir "$tmp/shim"
real="$(command -v git)"
cat >"$tmp/shim/git" <<GIT
#!/bin/bash
on="" file="" text=""
[ ! -f "$tmp/meanwhile" ] || read -r on file text <"$tmp/meanwhile"
for word in "\\$@"; do
  if [ -n "\\$on" ] && [ "\\$word" = "\\$on" ] && [ "\\$("$real" rev-parse HEAD)" = "\\$("$real" rev-parse -q --verify refs/remotes/origin/main)" ]; then
    rm "$tmp/meanwhile"
    echo "\\$text" >"\\$file"
    "$real" add "\\$file"
    "$real" commit -q -m "another session's, meanwhile"
  fi
done
exec "$real" "\\$@"
GIT
step chmod +x "$tmp/shim/git"
echo 'fetch docs/late.md say("a b")' >"$tmp/meanwhile"
PATH="$tmp/shim:$PATH" scripts/land.sh >"$tmp/out" 2>&1
echo "a commit made here as it's caught up: $? $(grep -c '^Landed' "$tmp/out") $(grep -c "isn't at origin/main" "$tmp/out")"
echo "and is still here: $(git log --format=%s -1), on $(git symbolic-ref -q --short HEAD)"
# GitHub says it merged before the main fetched here has the commit, main having moved since
# the branch was made: nothing here is touched (moved onto that main, the branch would be
# other commits than the ones noted), it's still noted, and asked again once main has it, it
# lands as any other.
step git worktree add -q "$tmp/early" -b early origin/main
step cd "$tmp/early"
here
echo e >docs/early.md
step git add -A
step git commit -q -m "early: one"
echo m >"$tmp/main/docs/m.md"
step git -C "$tmp/main" add -A
step git -C "$tmp/main" commit -q -m "main: meanwhile"
step git -C "$tmp/main" push -q origin main
was="$(git rev-parse HEAD)"
touch "$tmp/unseen"
scripts/land.sh >"$tmp/out" 2>&1
echo "merged, by GitHub's word, before main here has it: $? $(grep -c 'still noted' "$tmp/out") $([ "$(git rev-parse HEAD)" = "$was" ] && echo untouched)"
rm "$tmp/unseen"
step git -C "$tmp/queue" push -q origin main :early
echo "asked again: $(scripts/land.sh 2>&1 | landed)"
# Asked once more, with nothing to land and main moved on, and another session commits here
# just before the branch is moved up to it: it isn't at origin/main, and isn't said to be.
echo o >"$tmp/main/docs/o.md"
step git -C "$tmp/main" add -A
step git -C "$tmp/main" commit -q -m "main: once more"
step git -C "$tmp/main" push -q origin main
echo 'fetch docs/late.md say("a b")' >"$tmp/meanwhile"
PATH="$tmp/shim:$PATH" scripts/land.sh >"$tmp/out" 2>&1
echo "a commit made here with nothing to land: $(grep -c '^Nothing to land' "$tmp/out") $(grep -c "isn't at origin/main" "$tmp/out"), $(git log --format=%s -1)"
# Names git finds two of: a tag called what the branch is, and a local branch called
# origin/main, at this very commit. The pull request is the branch's by its own name, and what
# main has is asked of origin's, where this isn't yet.
step git worktree add -q "$tmp/twin" -b twin origin/main
step cd "$tmp/twin"
here
echo t >docs/twin.md
step git add -A
step git commit -q -m "twin: one"
step git branch origin/main
step git tag twin
echo "with names git finds two of: $(scripts/land.sh 2>&1 | landed), as $(cat "$tmp/head")"
step git branch -q -D origin/main
step git tag -d twin >/dev/null
# Queued and left, and a commit put on top before it lands (a review's fixes, say): GitHub takes
# no push to a queued pull request's branch, so it's taken out of the queue, the commit pushed,
# and the same pull request queued again as the new commit.
step git worktree add -q "$tmp/again" -b again origin/main
step cd "$tmp/again"
here
echo r >docs/r.md
step git add -A
step git commit -q -m "again: one"
scripts/land.sh --no-wait >/dev/null 2>&1
prs="$(cat "$tmp/last")"
echo r2 >>docs/r.md
step git commit -q -am "again: fixed"
echo 0 >"$tmp/looks"
scripts/land.sh >"$tmp/out" 2>&1
echo "a commit on top of what's queued: $(landed <"$tmp/out"), $(grep -c 'taking it out of the queue' "$tmp/out") taken out, $(($(cat "$tmp/last") - prs)) more pull requests"
rm -f "$tmp/dequeued"
# Queued, then written again (a rebase, an amend): what's queued isn't in what's landed, and is
# left in the queue as it is.
echo s >docs/s3.md
step git add -A
step git commit -q -m "again: two"
scripts/land.sh --no-wait >/dev/null 2>&1
step git commit -q --amend -m "again: two, reworded"
echo 0 >"$tmp/looks"
scripts/land.sh >"$tmp/out" 2>&1
echo "written again after it was queued: $? $(grep -c "which this branch doesn't have" "$tmp/out") ($(ls "$tmp" | grep -c '^dequeued$') taken out, $(ls "$tmp" | grep -c '^queued$') queued)"
rm -f "$tmp/queued"
# A file of the author's that git ignores, where main begins to keep a directory while the
# branch lands: git would take the file away to make the directory, with nothing left of it
# anywhere. Git is asked not to, the branch stays where it was, and what git said is said.
echo docs/dir >>"$tmp/main/.git/info/exclude"
step git worktree add -q "$tmp/ignoring" -b ignoring origin/main
step cd "$tmp/ignoring"
here
echo mine >docs/dir
echo n >docs/n.md
step git add -A
step git commit -q -m "ignoring: one"
step mkdir "$tmp/main/docs/dir"
echo theirs >"$tmp/main/docs/dir/settings.json"
step git -C "$tmp/main" add -f docs/dir/settings.json
step git -C "$tmp/main" commit -q -m "main: keeps a directory"
step git -C "$tmp/main" push -q origin main
was="$(git rev-parse HEAD)"
scripts/land.sh >"$tmp/out" 2>&1
echo "a file git ignores here, where main now keeps a directory: $? $(grep -c '^Landed' "$tmp/out") $(grep -c 'would be overwritten by checkout: docs/dir' "$tmp/out"), still $(cat docs/dir) $([ "$(git rev-parse HEAD)" = "$was" ] && echo and where it was)"
# A failing codealong pr link (e.g. outside a session) or missing codealong never fails the landing,
# and taking an existing open pull request links it too.
echo "taken pull request linked: $(grep -c '^pr link https://github.com/acme/northwind/pull/8 --session me$' "$tmp/linked")"
touch "$tmp/codealong-fail"
step git worktree add -q "$tmp/linkfail" -b linkfail origin/main
step cd "$tmp/linkfail"
here
echo lf >docs/lf.md
step git add -A
step git commit -q -m "linkfail: one"
echo "codealong link failing: $(scripts/land.sh 2>&1 | landed)"
rm -f "$tmp/codealong-fail"
# Merged by the queue, with GitHub still showing it open and out of the queue, put out only as
# "merged", for a few looks after it was seen there: waited for, not taken for being taken out.
step git worktree add -q "$tmp/shownlate" -b shownlate origin/main
step cd "$tmp/shownlate"
here
echo lg >docs/lg.md
step git add -A
step git commit -q -m "shown late: one"
echo 2 >"$tmp/lagging"
scripts/land.sh >"$tmp/out" 2>&1
echo "merged, shown a moment late: $? $(landed <"$tmp/out")"
rm -f "$tmp/lagging"
# Shown open past every look, merged by GitHub's word: still noted, not taken for being taken out,
# and the run after sees it landed.
step git worktree add -q "$tmp/shownlater" -b shownlater origin/main
step cd "$tmp/shownlater"
here
echo lh >docs/lh.md
step git add -A
step git commit -q -m "shown later: one"
echo 7 >"$tmp/lagging"
scripts/land.sh >"$tmp/out" 2>&1
echo "merged, shown open past the looks: $? $(grep -c 'still noted' "$tmp/out") $(grep -c 'took it out' "$tmp/out")"
scripts/land.sh >"$tmp/out" 2>&1
echo "and seen landed after: $? $(landed <"$tmp/out")"
rm -f "$tmp/lagging"
# Its pull request shows the push a look or two late, as GitHub does a few seconds after it:
# origin's branch is at the commit pushed, so it's waited for, not taken for someone else's push.
step git worktree add -q "$tmp/trailing" -b trailing origin/main
step cd "$tmp/trailing"
here
echo tr >docs/tr.md
step git add -A
step git commit -q -m "trailing: one"
echo 2 >"$tmp/behind"
echo "its pull request a push behind: $(scripts/land.sh 2>&1 | landed) ($(cat "$tmp/behind") looks left behind)"
# And for longer than it's waited for: it stops, asking nothing of the pull request, and says to
# run it again, which then lands it as the same pull request.
step git worktree add -q "$tmp/stuck" -b stuck origin/main
step cd "$tmp/stuck"
here
echo st >docs/st.md
step git add -A
step git commit -q -m "stuck: one"
echo 99 >"$tmp/behind"
scripts/land.sh >"$tmp/out" 2>&1
echo "its pull request behind for two minutes: $? $(grep -c "hasn't caught up" "$tmp/out") $(grep -c 'someone else pushed' "$tmp/out") ($(ls "$tmp" | grep -c '^queued$') queued)"
rm "$tmp/behind"
prs="$(cat "$tmp/last")"
echo "asked again: $(scripts/land.sh 2>&1 | landed), $(($(cat "$tmp/last") - prs)) more pull requests"
# Stopped while it waited for its pull request to show the push (here its note is written as a
# run stopped there leaves it), and taken up again with GitHub still behind and origin not
# answering once where the branch is: waited for as before, not taken for someone else's push.
# (A git whose ls-remote fails as many times as "unreachable" says.)
step mkdir "$tmp/flaky"
cat >"$tmp/flaky/git" <<'GIT'
#!/bin/bash
if [ "$1" = ls-remote ] && [ -f "$FAKE/unreachable" ] && [ "$(cat "$FAKE/unreachable")" -gt 0 ]; then
  echo $(($(cat "$FAKE/unreachable") - 1)) >"$FAKE/unreachable"
  echo "fatal: unable to access origin" >&2
  exit 128
fi
exec "$REAL_GIT" "$@"
GIT
step chmod +x "$tmp/flaky/git"
step git worktree add -q "$tmp/resumed" -b resumed origin/main
step cd "$tmp/resumed"
here
echo rs >docs/rs.md
step git add -A
step git commit -q -m "resumed: one"
echo 99 >"$tmp/behind"
scripts/land.sh >/dev/null 2>&1
echo "$(cat "$tmp/pr") $(git rev-parse HEAD) $(date -u +%Y-%m-%dT%H:%M:%SZ) resumed" >"$tmp/main/.git/codealong-landing/$(printf %s resumed | git hash-object --stdin).sent"
echo 2 >"$tmp/behind"
echo 1 >"$tmp/unreachable"
echo "taken up with its pull request still behind: $(PATH="$tmp/flaky:$PATH" REAL_GIT="$real" scripts/land.sh 2>&1 | landed) ($(cat "$tmp/behind") looks left behind, $(cat "$tmp/unreachable") failing)"
rm "$tmp/behind" "$tmp/unreachable"
# Someone else pushes to its branch just after this landing has: said, and nothing is asked of
# the pull request.
step git worktree add -q "$tmp/elbowed" -b elbowed origin/main
step cd "$tmp/elbowed"
here
echo eb >docs/eb.md
step git add -A
step git commit -q -m "elbowed: one"
touch "$tmp/pushed"
scripts/land.sh >"$tmp/out" 2>&1
echo "someone else's push just after this one: $? $(grep -c 'someone else pushed to it' "$tmp/out") $(grep -c "hasn't caught up" "$tmp/out") ($(ls "$tmp" | grep -c '^queued$') queued), theirs on origin: $(git -C "$tmp/origin.git" log --format=%s -1 elbowed)"
# GitHub had no runner for a job, twice: nothing in the change failed, so it's queued again as the
# same commit, and lands.
step git worktree add -q "$tmp/waiting" -b waiting origin/main
step cd "$tmp/waiting"
here
echo wt >docs/wt.md
step git add -A
step git commit -q -m "waiting: one"
echo 2 >"$tmp/runnerless"
scripts/land.sh >"$tmp/out" 2>&1
echo "put out twice for want of a runner: $? $(grep -c 'queued again' "$tmp/out") $(landed <"$tmp/out")"
rm -f "$tmp/runnerless" "$tmp/starved" "$tmp/late"
# Not waited for, it's queued again by whoever asks after it next.
echo wt2 >>docs/wt.md
step git commit -q -am "waiting: two"
echo 1 >"$tmp/runnerless"
scripts/land.sh --no-wait >/dev/null 2>&1
gh api graphql mergeQueueEntry "number=$(cat "$tmp/pr")" >/dev/null
gh api graphql mergeQueueEntry "number=$(cat "$tmp/pr")" >/dev/null
scripts/land.sh --no-wait >"$tmp/out" 2>&1
echo "asked after once it was put out: $? $(grep -c 'queued again (1 of 12)' "$tmp/out") ($(ls "$tmp" | grep -c '^queued$') queued)"
echo "and again: $(scripts/land.sh 2>&1 | landed)"
rm -f "$tmp/runnerless" "$tmp/starved" "$tmp/late"
# With no runner however often it's asked: it stops, saying that it isn't the change. By a clock
# that goes on a quarter of an hour at each look at the queue, its tries take far more in all than
# the three hours it waits for one of them. Only those waits are none here (CODEALONG_LAND_POLL):
# any other, as for the helper that holds its turn, is a real one.
echo wt3 >>docs/wt.md
step git commit -q -am "waiting: three"
echo 99 >"$tmp/runnerless"
echo 'sleep() { if [ "$1" = 0 ]; then SECONDS=$((SECONDS + 900)); else command sleep "$@"; fi; }' >"$tmp/clock"
BASH_ENV="$tmp/clock" scripts/land.sh >"$tmp/out" 2>&1
echo "never a runner: $? $(grep -c 'queued again' "$tmp/out") $(grep -c 'out 13 times' "$tmp/out") $(grep -c 'gh run view' "$tmp/out") ($(ls "$tmp" | grep -c '^queued$') queued)"
rm -f "$tmp/runnerless" "$tmp/starved" "$tmp/late"
step cd "$tmp/main"
scripts/land.sh >"$tmp/out" 2>&1
echo "from main: $(grep -c 'is on main' "$tmp/out")"
echo "main, at the end: $(onmain)"
echo "tags on origin: $(git -C "$tmp/origin.git" tag | wc -l | tr -d ' ')"
`;

test('a landing queues its pull request as the commit that was asked for, on a main that moved, and brings this branch and the main checkout up', { timeout: LANDING_WAIT + 20_000 }, async () => {
  const went = await run('bash', ['-c', LANDING, 'landing', script, catchUp], LANDING_WAIT);
  expect(went.status, went.out + went.err).toBe(0);
  expect(went.out.trim().split('\n')).toEqual([
    'landing: Landed: <commit> is in origin/main. Fast-forwarded the main checkout to origin/main (<commit>).',
    'main: docs: two,main moved,first,',
    'the main checkout: docs: two',
    'this branch is where main is, as the queue wrote it',
    'and a second branch at the commit it was at is still there',
    'its pull request: docs: two, 1 line for CI',
    'linked to session: pr link https://github.com/acme/northwind/pull/7 --session me',
    'queued as the commit it pushed, and no other: 1',
    "origin's branches after: main ",
    // None of these gets as far as a push or a pull request.
    "with a file git doesn't know of: 1",
    'with a merge under way: 1 1',
    'with picks still to go: 1 1',
    'put out of the queue: 1 1 1',
    'main, after: docs: two,main moved,first,',
    "set to merge by itself: 1 1, origin's still a script",
    'landing again: Landed: <commit> is in origin/main. Fast-forwarded the main checkout to origin/main (<commit>). Reviewed by: an account, a model.',
    'main: a script, fixed,a script,main moved again,docs: two,main moved,first, (8 pull requests)',
    "over someone else's branch: 1 1, theirs still theirs",
    'checked: Checked, not landed: <commit> passed CI (https://github.com/acme/northwind/actions/runs/55).',
    "origin's branches after: main theirs , with 0 tags",
    "queued and left: Queued: pull request #9 (https://github.com/acme/northwind/pull/9) lands <commit> when main's merge queue has checked it.",
    "asked again, still queued: Queued still: pull request #9 (https://github.com/acme/northwind/pull/9) lands <commit> when main's merge queue has checked it.",
    'asked again: Landed: <commit> is in origin/main. Fast-forwarded the main checkout to origin/main (<commit>).',
    'and this branch is where main is',
    'stopped before it was queued: 3 (0 queued)',
    'with no word on whether it was put out: 3 (0 queued)',
    'asked again: Landed: <commit> is in origin/main. Fast-forwarded the main checkout to origin/main (<commit>).',
    'put out unseen: 1 1',
    'its branch moved under it: 1 1 1',
    'its own run of CI failing: 1 1 1 (0 queued)',
    'main moved under its pull request: 1 1',
    'its own run of CI never shows up: 3 1 1 (0 queued, 1 noted)',
    'gh fails reading its own run of CI: 3 1 1 1 0 (0 queued, 1 noted)',
    'refused a place in the queue: 1 1 (0 noted, no-run=0, slow=0)',
    'no answer to the asking: 3 0 (1 noted)',
    'merged as another commit: 1 0 1',
    'while another landing of it runs: 1 1',
    'with no merge queue: 1 1',
    'and the turn of the script before this one is let go',
    'not applying on main: 1 1 1',
    "and it's left as it was, here and on origin",
    'half of it landed already: 1 1',
    "differing from main's only by a space: 1 0 1 kept",
    'adding and taking away what main has since: 0 1 at main, with its file',
    "a commit made here as it's caught up: 0 1 1",
    "and is still here: another session's, meanwhile, on shared",
    "merged, by GitHub's word, before main here has it: 3 1 untouched",
    'asked again: Landed: <commit> is in origin/main. Fast-forwarded the main checkout to origin/main (<commit>).',
    "a commit made here with nothing to land: 1 1, another session's, meanwhile",
    'with names git finds two of: Landed: <commit> is in origin/main. Fast-forwarded the main checkout to origin/main (<commit>)., as twin',
    "a commit on top of what's queued: Landed: <commit> is in origin/main. Fast-forwarded the main checkout to origin/main (<commit>)., 1 taken out, 0 more pull requests",
    'written again after it was queued: 1 1 (0 taken out, 1 queued)',
    'a file git ignores here, where main now keeps a directory: 0 1 1, still mine and where it was',
    'taken pull request linked: 2',
    'codealong link failing: Landed: <commit> is in origin/main. Fast-forwarded the main checkout to origin/main (<commit>).',
    'merged, shown a moment late: 0 Landed: <commit> is in origin/main. Fast-forwarded the main checkout to origin/main (<commit>).',
    'merged, shown open past the looks: 3 1 0',
    'and seen landed after: 0 Landed: <commit> is in origin/main. Fast-forwarded the main checkout to origin/main (<commit>).',
    'its pull request a push behind: Landed: <commit> is in origin/main. Fast-forwarded the main checkout to origin/main (<commit>). (0 looks left behind)',
    'its pull request behind for two minutes: 3 1 0 (0 queued)',
    'asked again: Landed: <commit> is in origin/main. Fast-forwarded the main checkout to origin/main (<commit>)., 0 more pull requests',
    'taken up with its pull request still behind: Landed: <commit> is in origin/main. Fast-forwarded the main checkout to origin/main (<commit>). (0 looks left behind, 0 failing)',
    "someone else's push just after this one: 1 1 0 (0 queued), theirs on origin: someone else's",
    'put out twice for want of a runner: 0 2 Landed: <commit> is in origin/main. Fast-forwarded the main checkout to origin/main (<commit>).',
    'asked after once it was put out: 0 1 (1 queued)',
    'and again: Landed: <commit> is in origin/main. Fast-forwarded the main checkout to origin/main (<commit>).',
    'never a runner: 1 12 1 0 (0 queued)',
    'from main: 1',
    'main, at the end: waiting: two,waiting: one,resumed: one,stuck: one,trailing: one,shown later: one,shown late: one,linkfail: one,ignoring: one,main: keeps a directory,again: fixed,again: one,twin: one,main: once more,early: one,main: meanwhile,shared: one,main: late,main: the same file,main: ab,half: one,main, on the same lines,docs: four,docs: three,a script, fixed,a script,main moved again,docs: two,main moved,first,',
    'tags on origin: 0',
  ]);
});

test('the landing test stops at a setup step that fails, where it began', { timeout: SEVERAL }, async () => {
  // With no script to copy in, the copy fails: nothing after it runs, least of all a commit.
  const went = await run('bash', ['-c', LANDING, 'landing', '/nowhere/land.sh', '/nowhere/catch-up-main.sh']);
  expect(went.status).toBe(9);
  expect(went.out).toContain('setup failed: cp /nowhere/land.sh');
  expect(went.out).not.toContain('landing:');
});

const PRE_QUEUE_REVIEW = `
set -u
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
git_vars="$(git rev-parse --local-env-vars)" || exit 9
unset $git_vars
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com
tmp="$(mktemp -d)" || exit 9
[ -n "$tmp" ] && [ -d "$tmp" ] || exit 9
tmp="$(cd "$tmp" && pwd -P)" || exit 9
trap 'rm -rf "$tmp"' EXIT
step() { "$@" || { echo "setup failed: $*"; exit 9; }; }
step git init -q --bare "$tmp/origin.git"
step git clone -q "$tmp/origin.git" "$tmp/main" 2>/dev/null
step cd "$tmp/main"
step git checkout -q -b main
step mkdir -p scripts src "$tmp/bin"
step cp "$1" "$2" scripts/
echo "export const x = 1;" >src/app.ts
step git add -A
step git commit -q -m first
step git push -q origin main

cat >"$tmp/bin/gh" <<'GH'
#!/bin/bash
f="$FAKE"
case "$1 $2" in
  "repo view") echo "acme/northwind" ;;
  "pr list")
    if [ -f "$f/pr" ] && [ "$(cat "$f/head")" = "$4" ]; then cat "$f/pr"; fi
    ;;
  "pr create")
    n=$(( $(cat "$f/n" 2>/dev/null || echo 10) + 1 ))
    echo "$n" >"$f/n"; echo "$n" >"$f/pr"; echo "$6" >"$f/head"
    echo "https://github.com/acme/northwind/pull/$n"
    ;;
  "pr ready")
    [ ! -f "$f/ready_fail" ] || { echo "ready failed" >&2; exit 1; }
    touch "$f/readied"
    ;;
  "pr view")
    if [ -f "$f/is_draft" ] && [ ! -f "$f/readied" ]; then echo true; else echo false; fi
    ;;
  "run list") echo "completed success 101 https://github.com/acme/northwind/actions/runs/101" ;;
  "api graphql")
    all="$*"
    case "$all" in
      *"mergeQueue(branch"*) echo MQ_1 ;;
      *enqueuePullRequest*)
        echo $(( $(cat "$f/enqueues" 2>/dev/null || echo 0) + 1 )) >"$f/enqueues"
        touch "$f/queued"
        ;;
      *mergeQueueEntry*)
        number="\${all##*number=}"; number="\${number%% *}"
        if [ -f "$f/merged.$number" ]; then cat "$f/merged.$number"; exit 0; fi
        at="$(git --git-dir="$f/origin.git" rev-parse -q --verify "refs/heads/$(cat "$f/head")" || cat "$f/at")"
        echo "$at" >"$f/at"
        if [ ! -f "$f/queued" ]; then
          echo "OPEN - - PR_$number - MERGEABLE $at"
        elif [ -f "$f/queue_looks" ] && [ "$(cat "$f/queue_looks")" -gt 0 ]; then
          echo $(($(cat "$f/queue_looks") - 1)) >"$f/queue_looks"
          echo "OPEN AWAITING_CHECKS - PR_$number - MERGEABLE $at"
        else
          branch="$(cat "$f/head")"
          rm -rf "$f/queue"
          git clone -q "$f/origin.git" "$f/queue" 2>/dev/null && cd "$f/queue" && git checkout -q main &&
            GIT_COMMITTER_NAME=queue git cherry-pick "main..origin/$branch" >/dev/null &&
            git push -q origin main ":$branch" || exit 1
          rm -f "$f/pr" "$f/queued"
          echo "MERGED - $(git rev-parse HEAD) PR_$number - MERGEABLE $at" | tee "$f/merged.$number"
        fi
        ;;
    esac
    ;;
esac
GH
step chmod +x "$tmp/bin/gh"

cat >"$tmp/bin/codealong" <<'CA'
#!/bin/bash
f="$FAKE"
if [ "$1" = pr ] && [ "$2" = link ]; then exit 0; fi
if [ "$1" = pr ] && [ "$2" = show ]; then
  echo "$*" >>"$f/shows"
  n=$(( $(cat "$f/show_n" 2>/dev/null || echo 0) + 1 ))
  echo "$n" >"$f/show_n"
  mode="$(cat "$f/mode")"
  head="$(cat "$f/rev_head")"
  case "$mode" in
    changes)
      if [ "$n" = 1 ]; then
        echo '{"autoReview":{"stage":"reviewing","head":"'"$head"'","rounds":1}}'
      else
        echo '{"autoReview":{"stage":"kept","head":"'"$head"'","suggests":"request-changes","rounds":1,"sent":"claude:claude:me"}}'
      fi
      ;;
    slow_changes)
      # Still at it at the second look, and done by the third.
      if [ "$n" -lt 3 ]; then
        echo '{"autoReview":{"stage":"reviewing","head":"'"$head"'","rounds":1}}'
      else
        echo '{"autoReview":{"stage":"kept","head":"'"$head"'","suggests":"request-changes","rounds":1,"sent":"claude:claude:me"}}'
      fi
      ;;
    never_done)
      echo '{"autoReview":{"stage":"reviewing","head":"'"$head"'","rounds":1}}'
      ;;
    pending_note)
      # Real project::back_note while delivery is pending: must NOT bypass the gate!
      echo '{"autoReview":{"stage":"kept","head":"'"$head"'","suggests":"request-changes","rounds":1,"note":"It goes to the PR'\''s primary session once that runs here and doesn'\''t wait on you."}}'
      ;;
    delivery_err)
      # Delivery error note must NOT bypass the gate!
      echo '{"autoReview":{"stage":"kept","head":"'"$head"'","suggests":"request-changes","rounds":1,"note":"It couldn'\''t be handed to the PR'\''s primary session: timed out."}}'
      ;;
    retry_same_head)
      # Failed attempt + automatic retry on the SAME head (rounds=2): must still stop on request-changes!
      echo '{"autoReview":{"stage":"kept","head":"'"$head"'","suggests":"request-changes","rounds":2,"sent":"claude:claude:me"}}'
      ;;
    round2_underway)
      # Round 2 already started on the fix commit: must NOT block a second time!
      echo '{"autoReview":{"stage":"kept","head":"'"$head"'","suggests":"request-changes","rounds":2,"sent":"claude:claude:me"}}'
      ;;
    draft_then_changes)
      if [ ! -f "$f/readied" ] || [ "$n" = 1 ]; then
        echo '{}'
      else
        echo '{"autoReview":{"stage":"kept","head":"'"$head"'","suggests":"request-changes","rounds":1,"sent":"claude:claude:me"}}'
      fi
      ;;
    approve)
      echo '{"autoReview":{"stage":"kept","head":"'"$head"'","suggests":"approve","rounds":1,"parts":[{"who":"Codex, gpt","state":"done"}]}}'
      ;;
    comment_after)
      # Not on the board at the first look, then reviewed with nothing but comments: done on
      # another machine at the second look, and kept here with what it says by the third.
      if [ "$n" = 1 ]; then echo "error: Codealong doesn't read acme/northwind#$(cat "$f/pr"): its repo isn't in a project." >&2; exit 1; fi
      if [ "$n" = 2 ]; then echo '{"autoReview":{"stage":"kept","head":"'"$head"'","suggests":"comment","rounds":1,"machine":"Studio"}}'; exit 0; fi
      echo '{"autoReview":{"stage":"kept","head":"'"$head"'","suggests":"comment","rounds":1,"parts":[{"who":"auto","session":"codex:codex:rev","state":"done"}],"note":"It only left comments, so it goes to nobody."},
        "agentReview":{"head":"'"$head"'","summary":"One thing to fix.\\n\\nLanded: not really.","comments":[{"path":"src/c.ts","line":1,"body":"This is off by one.\\nCount from 0."}],"verdict":"comment"}}'
      ;;
    never_kept)
      # Another machine's, of a pull request that isn't this one's: what it says never comes here.
      echo '{"autoReview":{"stage":"kept","head":"'"$head"'","suggests":"approve","rounds":1,"machine":"Studio"}}'
      ;;
    old_findings)
      # The latest review written is of an earlier commit: its findings aren't this one's.
      echo '{"autoReview":{"stage":"kept","head":"'"$head"'","suggests":"approve","rounds":2,"parts":[{"who":"Codex, gpt","state":"done"}]},"agentReview":{"head":"0000000","summary":"An older finding.","comments":[]}}'
      ;;
    unlisted)
      echo "error: Codealong doesn't read acme/northwind#$(cat "$f/pr"): its repo isn't in a project." >&2
      exit 1
      ;;
    capped)
      echo '{"autoReview":{"stage":"kept","head":"'"$head"'","suggests":"request-changes","rounds":1,"note":"Automatic handback paused"}}'
      ;;
    rereview_comment)
      # Still reviewing at the first queue look, then kept with comments on the second.
      if [ "$n" = 1 ]; then
        echo '{"autoReview":{"stage":"reviewing","head":"'"$head"'","rounds":2}}'
      else
        echo '{"autoReview":{"stage":"kept","head":"'"$head"'","suggests":"comment","rounds":2,"parts":[{"who":"Codex, gpt","state":"done"}],"note":"It only left comments (no changes requested), so it is not sent."},
          "agentReview":{"head":"'"$head"'","summary":"One narrow gap left.","comments":[{"path":"src/re.ts","line":2,"body":"Check the fallback branch."}],"verdict":"comment"}}'
      fi
      ;;
    rereview_changes)
      # First look (in wait_review) sees round 1 kept on an earlier commit (bypass without .reviewed);
      # next look (while queued) sees round 2 kept with request-changes on the new commit.
      if [ "$n" = 1 ]; then
        echo '{"autoReview":{"stage":"kept","head":"0000000","suggests":"request-changes","rounds":1}}'
      else
        echo '{"autoReview":{"stage":"kept","head":"'"$head"'","suggests":"request-changes","rounds":2,"parts":[{"who":"Codex, gpt","state":"done"}]},
          "agentReview":{"head":"'"$head"'","summary":"Still broken on empty input.","comments":[{"path":"src/rc.ts","line":1,"body":"Guard the empty case."}],"verdict":"request-changes"}}'
      fi
      ;;
    rereview_capped)
      # Capped at max_rounds: autoReview stays on an earlier commit and no review of head starts.
      echo '{"autoReview":{"stage":"kept","head":"0000000","suggests":"request-changes","rounds":3}}'
      ;;
    rereview_retry)
      # First queue look sees a failed round, second sees the automatic retry kept with comments.
      if [ "$n" = 1 ]; then
        echo '{"autoReview":{"stage":"failed","head":"'"$head"'","rounds":2,"note":"The reviewer exited early."}}'
      else
        echo '{"autoReview":{"stage":"kept","head":"'"$head"'","suggests":"comment","rounds":2,"parts":[{"who":"Codex, gpt","state":"done"}]},
          "agentReview":{"head":"'"$head"'","summary":"Retry found one issue.","comments":[{"path":"src/rt.ts","line":1,"body":"Handle timeout."}],"verdict":"comment"}}'
      fi
      ;;
  esac
fi
CA
step chmod +x "$tmp/bin/codealong"

export FAKE="$tmp" PATH="$tmp/bin:$PATH" CODEALONG_LAND_POLL=0 CODEALONG_LAND_SEND_WAIT=0

# 1. Code PR with request-changes stops BEFORE queueing (exit 4, 0 enqueues), then a follow-up fix
#    commit on the same PR queues immediately even when round 2 is already running on the new head.
step git worktree add -q "$tmp/feat" -b feat origin/main
step cd "$tmp/feat"
echo "export const x = 2;" >src/app.ts
step git add -A
step git commit -q -m "feat: one"
git rev-parse HEAD >"$tmp/rev_head"
echo changes >"$tmp/mode"
echo 0 >"$tmp/show_n"
scripts/land.sh >"$tmp/out" 2>&1
rc=$?
echo "request-changes: rc=$rc enqueues=$(cat "$tmp/enqueues" 2>/dev/null || echo 0) msg=$(grep -c 'wasn.t queued yet' "$tmp/out")"

# Commit fix on the same branch: even with round 2 already on the new head, land.sh queues directly.
echo "export const x = 3;" >src/app.ts
step git add -A
step git commit -q -m "feat: fix review"
git rev-parse HEAD >"$tmp/rev_head"
echo round2_underway >"$tmp/mode"
echo 0 >"$tmp/show_n"
scripts/land.sh >"$tmp/out" 2>&1
rc=$?
echo "after-fix: rc=$rc enqueues=$(cat "$tmp/enqueues" 2>/dev/null || echo 0) landed=$(grep -c '^Landed:' "$tmp/out")"

# 1b. Pending-delivery back_note and delivery-error note must NOT bypass the gate, nor rounds=2 on
#     the same head after a failed attempt + retry.
step git worktree add -q "$tmp/pending" -b pending origin/main
step cd "$tmp/pending"
echo "export const p = 1;" >src/p.ts
step git add -A
step git commit -q -m "pending: one"
git rev-parse HEAD >"$tmp/rev_head"
echo pending_note >"$tmp/mode"
echo 0 >"$tmp/show_n"
before_eq="$(cat "$tmp/enqueues" 2>/dev/null || echo 0)"
scripts/land.sh >"$tmp/out" 2>&1
rc=$?
after_eq="$(cat "$tmp/enqueues" 2>/dev/null || echo 0)"
echo "pending-note: rc=$rc delta_enqueues=$((after_eq - before_eq)) msg=$(grep -c 'wasn.t queued yet' "$tmp/out")"
rm -f "$tmp/pr"

step git worktree add -q "$tmp/delerr" -b delerr origin/main
step cd "$tmp/delerr"
echo "export const e = 1;" >src/e.ts
step git add -A
step git commit -q -m "delerr: one"
git rev-parse HEAD >"$tmp/rev_head"
echo delivery_err >"$tmp/mode"
echo 0 >"$tmp/show_n"
before_eq="$(cat "$tmp/enqueues" 2>/dev/null || echo 0)"
scripts/land.sh >"$tmp/out" 2>&1
rc=$?
after_eq="$(cat "$tmp/enqueues" 2>/dev/null || echo 0)"
echo "delivery-err: rc=$rc delta_enqueues=$((after_eq - before_eq)) msg=$(grep -c 'wasn.t queued yet' "$tmp/out")"
rm -f "$tmp/pr"

step git worktree add -q "$tmp/retry2" -b retry2 origin/main
step cd "$tmp/retry2"
echo "export const r2 = 1;" >src/r2.ts
step git add -A
step git commit -q -m "retry2: one"
git rev-parse HEAD >"$tmp/rev_head"
echo retry_same_head >"$tmp/mode"
echo 0 >"$tmp/show_n"
before_eq="$(cat "$tmp/enqueues" 2>/dev/null || echo 0)"
scripts/land.sh >"$tmp/out" 2>&1
rc=$?
after_eq="$(cat "$tmp/enqueues" 2>/dev/null || echo 0)"
echo "retry-same-head: rc=$rc delta_enqueues=$((after_eq - before_eq)) msg=$(grep -c 'wasn.t queued yet' "$tmp/out")"
rm -f "$tmp/pr"

# 1c. Existing draft PR is marked ready AFTER push and BEFORE wait_review; a failed ready stops.
step git worktree add -q "$tmp/draftpr" -b draftpr origin/main
step cd "$tmp/draftpr"
echo "export const d = 1;" >src/d.ts
step git add -A
step git commit -q -m "draft: one"
step git push -q origin HEAD:refs/heads/draftpr
echo 77 >"$tmp/pr"; echo draftpr >"$tmp/head"
touch "$tmp/is_draft" "$tmp/ready_fail"
rm -f "$tmp/readied"
git rev-parse HEAD >"$tmp/rev_head"
echo draft_then_changes >"$tmp/mode"
echo 0 >"$tmp/show_n"
scripts/land.sh >"$tmp/out" 2>&1
echo "draft-ready-fail: rc=$? readied=$([ -f "$tmp/readied" ] && echo 1 || echo 0)"
rm -f "$tmp/ready_fail"
before_eq="$(cat "$tmp/enqueues" 2>/dev/null || echo 0)"
scripts/land.sh >"$tmp/out" 2>&1
rc=$?
after_eq="$(cat "$tmp/enqueues" 2>/dev/null || echo 0)"
echo "draft-pr: rc=$rc readied=$([ -f "$tmp/readied" ] && echo 1 || echo 0) delta_enqueues=$((after_eq - before_eq))"
rm -f "$tmp/pr" "$tmp/is_draft" "$tmp/readied"

# 2. Code PR with approve queues and lands in one run.
step git worktree add -q "$tmp/clean" -b clean origin/main
step cd "$tmp/clean"
echo "export const y = 1;" >src/y.ts
step git add -A
step git commit -q -m "clean: one"
git rev-parse HEAD >"$tmp/rev_head"
echo approve >"$tmp/mode"
echo 0 >"$tmp/show_n"
scripts/land.sh >"$tmp/out" 2>&1
echo "approve: rc=$? landed=$(grep -c '^Landed:' "$tmp/out") said=$(grep -c 'by Codex, gpt, and approved' "$tmp/out")"

# 2b. A review that only leaves comments isn't handed to its session, so the landing says that
#     there was one, whose, and what it found: as it says there was none when none came.
step git worktree add -q "$tmp/comments" -b comments origin/main
step cd "$tmp/comments"
echo "export const c = 1;" >src/c.ts
step git add -A
step git commit -q -m "comments: one"
git rev-parse HEAD >"$tmp/rev_head"
echo comment_after >"$tmp/mode"
echo 0 >"$tmp/show_n"
scripts/land.sh >"$tmp/out" 2>&1
echo "comments: rc=$? landed=$(grep -c '^Landed:' "$tmp/out") said=$(grep -c "reviewed at $(git rev-parse --short "$(cat "$tmp/rev_head")") by an agent in codex:codex:rev, and left comments" "$tmp/out") looks=$(cat "$tmp/show_n")"
echo "findings:"; grep '^    ' "$tmp/out"
for mode in never_kept old_findings; do
  step git worktree add -q "$tmp/$mode" -b "$mode" origin/main
  step cd "$tmp/$mode"
  echo "export const m = 1;" >"src/$mode.ts"
  step git add -A
  step git commit -q -m "$mode: one"
  git rev-parse HEAD >"$tmp/rev_head"
  echo "$mode" >"$tmp/mode"
  echo 0 >"$tmp/show_n"
  scripts/land.sh >"$tmp/out" 2>&1
  echo "$mode: rc=$? landed=$(grep -c '^Landed:' "$tmp/out") said=$(grep -c 'and approved. The review is in the pull request.s Reviews tab' "$tmp/out") looks=$(cat "$tmp/show_n") findings=$(grep -c '^    ' "$tmp/out")"
done
step git worktree add -q "$tmp/unlisted" -b unlisted origin/main
step cd "$tmp/unlisted"
echo "export const u = 1;" >src/u.ts
step git add -A
step git commit -q -m "unlisted: one"
echo unlisted >"$tmp/mode"
echo 0 >"$tmp/show_n"
CODEALONG_LAND_POLL=1 CODEALONG_LAND_REVIEW_START=1 scripts/land.sh >"$tmp/out" 2>&1
echo "never listed: rc=$? landed=$(grep -c '^Landed:' "$tmp/out") said=$(grep -c 'planned no agent review' "$tmp/out")"

# 2c. On a re-run that queues without a second pre-queue wait, land.sh watches for the new
#     commit's review while waiting for the merge queue and prints it once when kept (or notes
#     when it wasn't done before landing), without blocking or delaying the landing.
step git worktree add -q "$tmp/recomment" -b recomment origin/main
step cd "$tmp/recomment"
echo "export const re = 1;" >src/re.ts
step git add -A
step git commit -q -m "recomment: one"
git rev-parse HEAD >"$tmp/rev_head"
echo changes >"$tmp/mode"
echo 0 >"$tmp/show_n"
scripts/land.sh >/dev/null 2>&1
echo "export const re = 2;" >src/re.ts
step git commit -q -am "recomment: fix"
git rev-parse HEAD >"$tmp/rev_head"
echo rereview_comment >"$tmp/mode"
echo 0 >"$tmp/show_n"
echo 3 >"$tmp/queue_looks"
scripts/land.sh >"$tmp/out" 2>&1
rc=$?
rm -f "$tmp/queue_looks"
echo "rereview-comment: rc=$rc landed=$(grep -c '^Landed:' "$tmp/out") said=$(grep -c "reviewed at $(git rev-parse --short "$(cat "$tmp/rev_head")") by Codex, gpt, and left comments, asking for no changes. It's already in the merge queue" "$tmp/out") dequeue_hint=$(grep -c 'takes it out of the queue' "$tmp/out") undone=$(grep -c "wasn't done" "$tmp/out") looks=$(cat "$tmp/show_n")"
echo "rereview-comment-findings:"; grep '^    ' "$tmp/out"

# Bypass via rhead != head && rounds >= 1 (no .reviewed note): a request-changes re-review is
# printed plainly while queued without blocking the landing.
step git worktree add -q "$tmp/rechanges" -b rechanges origin/main
step cd "$tmp/rechanges"
echo "export const rc = 1;" >src/rc.ts
step git add -A
step git commit -q -m "rechanges: fix"
git rev-parse HEAD >"$tmp/rev_head"
echo rereview_changes >"$tmp/mode"
echo 0 >"$tmp/show_n"
echo 2 >"$tmp/queue_looks"
scripts/land.sh >"$tmp/out" 2>&1
rc=$?
rm -f "$tmp/queue_looks"
echo "rereview-changes: rc=$rc landed=$(grep -c '^Landed:' "$tmp/out") said=$(grep -c "reviewed at $(git rev-parse --short "$(cat "$tmp/rev_head")") by Codex, gpt, and requested changes. It's already in the merge queue" "$tmp/out") dequeue_hint=$(grep -c 'takes it out of the queue' "$tmp/out") looks=$(cat "$tmp/show_n")"
echo "rereview-changes-findings:"; grep '^    ' "$tmp/out"

# Landing before the re-review is done says so in one line without delaying the landing.
step git worktree add -q "$tmp/relate" -b relate origin/main
step cd "$tmp/relate"
echo "export const rl = 1;" >src/rl.ts
step git add -A
step git commit -q -m "relate: one"
git rev-parse HEAD >"$tmp/rev_head"
echo changes >"$tmp/mode"
echo 0 >"$tmp/show_n"
scripts/land.sh >/dev/null 2>&1
echo "export const rl = 2;" >src/rl.ts
step git commit -q -am "relate: fix"
git rev-parse HEAD >"$tmp/rev_head"
echo never_done >"$tmp/mode"
echo 0 >"$tmp/show_n"
echo 1 >"$tmp/queue_looks"
scripts/land.sh >"$tmp/out" 2>&1
rc=$?
rm -f "$tmp/queue_looks"
echo "rereview-undone: rc=$rc landed=$(grep -c '^Landed:' "$tmp/out") said=$(grep -c "agent review of $(git rev-parse --short "$(cat "$tmp/rev_head")") wasn't done when it landed; it will be in the pull request's Reviews tab" "$tmp/out") looks=$(cat "$tmp/show_n")"

# Capped / older head when it landed: says no review of the commit had started instead of
# promising one will appear in the Reviews tab.
step git worktree add -q "$tmp/recapped" -b recapped origin/main
step cd "$tmp/recapped"
echo "export const cp = 1;" >src/cp.ts
step git add -A
step git commit -q -m "recapped: one"
git rev-parse HEAD >"$tmp/rev_head"
echo changes >"$tmp/mode"
echo 0 >"$tmp/show_n"
scripts/land.sh >/dev/null 2>&1
echo "export const cp = 2;" >src/cp.ts
step git commit -q -am "recapped: fix"
git rev-parse HEAD >"$tmp/rev_head"
echo rereview_capped >"$tmp/mode"
echo 0 >"$tmp/show_n"
echo 1 >"$tmp/queue_looks"
scripts/land.sh >"$tmp/out" 2>&1
rc=$?
rm -f "$tmp/queue_looks"
echo "rereview-capped: rc=$rc landed=$(grep -c '^Landed:' "$tmp/out") said=$(grep -c "no agent review of $(git rev-parse --short "$(cat "$tmp/rev_head")") had started when it landed." "$tmp/out") promised=$(grep -c 'Reviews tab' "$tmp/out")"

# Resumed landing (--no-wait or after a shell timeout) still watches and prints the re-review.
step git worktree add -q "$tmp/reresumed" -b reresumed origin/main
step cd "$tmp/reresumed"
echo "export const rs = 1;" >src/rs.ts
step git add -A
step git commit -q -m "reresumed: one"
git rev-parse HEAD >"$tmp/rev_head"
echo changes >"$tmp/mode"
echo 0 >"$tmp/show_n"
scripts/land.sh >/dev/null 2>&1
echo "export const rs = 2;" >src/rs.ts
step git commit -q -am "reresumed: fix"
git rev-parse HEAD >"$tmp/rev_head"
echo rereview_comment >"$tmp/mode"
echo 0 >"$tmp/show_n"
echo 3 >"$tmp/queue_looks"
scripts/land.sh --no-wait >/dev/null 2>&1
scripts/land.sh >"$tmp/out" 2>&1
rc=$?
rm -f "$tmp/queue_looks"
echo "rereview-resumed: rc=$rc landed=$(grep -c '^Landed:' "$tmp/out") said=$(grep -c "reviewed at $(git rev-parse --short "$(cat "$tmp/rev_head")") by Codex, gpt, and left comments" "$tmp/out") findings=$(grep -c '^    One narrow gap left.' "$tmp/out")"

# A failed re-review while queued is reported once and still watched in case Codealong retries it.
step git worktree add -q "$tmp/reretry" -b reretry origin/main
step cd "$tmp/reretry"
echo "export const rt = 1;" >src/rt.ts
step git add -A
step git commit -q -m "reretry: one"
git rev-parse HEAD >"$tmp/rev_head"
echo changes >"$tmp/mode"
echo 0 >"$tmp/show_n"
scripts/land.sh >/dev/null 2>&1
echo "export const rt = 2;" >src/rt.ts
step git commit -q -am "reretry: fix"
git rev-parse HEAD >"$tmp/rev_head"
echo rereview_retry >"$tmp/mode"
echo 0 >"$tmp/show_n"
echo 3 >"$tmp/queue_looks"
scripts/land.sh >"$tmp/out" 2>&1
rc=$?
rm -f "$tmp/queue_looks"
echo "rereview-retry: rc=$rc landed=$(grep -c '^Landed:' "$tmp/out") failed=$(grep -c "didn't get done: The reviewer exited early." "$tmp/out") retried=$(grep -c "reviewed at $(git rev-parse --short "$(cat "$tmp/rev_head")") by Codex, gpt, and left comments" "$tmp/out") findings=$(grep -c '^    Retry found one issue.' "$tmp/out") looks=$(cat "$tmp/show_n")"

# 3. Code PR where automatic handback was capped (note present, sent empty) does not block landing.
step git worktree add -q "$tmp/capped" -b capped origin/main
step cd "$tmp/capped"
echo "export const z = 1;" >src/z.ts
step git add -A
step git commit -q -m "capped: one"
git rev-parse HEAD >"$tmp/rev_head"
echo capped >"$tmp/mode"
echo 0 >"$tmp/show_n"
scripts/land.sh >"$tmp/out" 2>&1
echo "capped: rc=$? landed=$(grep -c '^Landed:' "$tmp/out") noted=$(grep -c 'Proceeding to queue' "$tmp/out")"

# 4. --reviewed-by skips the pre-queue review wait entirely.
rm -f "$tmp/shows"
step git worktree add -q "$tmp/byhand" -b byhand origin/main
step cd "$tmp/byhand"
echo "export const w = 1;" >src/w.ts
step git add -A
step git commit -q -m "byhand: one"
git rev-parse HEAD >"$tmp/rev_head"
echo changes >"$tmp/mode"
scripts/land.sh --reviewed-by "codex, gpt" >"$tmp/out" 2>&1
echo "reviewed-by: rc=$? landed=$(grep -c '^Landed:' "$tmp/out") shows=$([ -f "$tmp/shows" ] && wc -l <"$tmp/shows" | tr -d ' ' || echo 0)"
rm -f "$tmp/pr"

# 5. A laptop asleep through a pause hasn't waited that long: the clock goes 3 s on in a pause of
#    one, past the 2 s this waits, and the review that comes after still stops the landing.
cat >"$tmp/bin/sleep" <<'SLEEP'
#!/bin/bash
exec /bin/sleep "$(cat "$FAKE/nap")"
SLEEP
step chmod +x "$tmp/bin/sleep"
step git worktree add -q "$tmp/asleep" -b asleep origin/main
step cd "$tmp/asleep"
echo "export const s = 1;" >src/s.ts
step git add -A
step git commit -q -m "asleep: one"
git rev-parse HEAD >"$tmp/rev_head"
echo slow_changes >"$tmp/mode"
echo 0 >"$tmp/show_n"
echo 3 >"$tmp/nap"
before_eq="$(cat "$tmp/enqueues" 2>/dev/null || echo 0)"
CODEALONG_LAND_POLL=1 CODEALONG_LAND_REVIEW_WAIT=2 scripts/land.sh >"$tmp/out" 2>&1
rc=$?
after_eq="$(cat "$tmp/enqueues" 2>/dev/null || echo 0)"
echo "asleep: rc=$rc delta_enqueues=$((after_eq - before_eq)) msg=$(grep -c 'wasn.t queued yet' "$tmp/out")"
rm -f "$tmp/pr"

# 6. A review that never ends is waited for so many pauses, and then it queues without it.
step git worktree add -q "$tmp/stuck" -b stuck origin/main
step cd "$tmp/stuck"
echo "export const k = 1;" >src/k.ts
step git add -A
step git commit -q -m "stuck: one"
git rev-parse HEAD >"$tmp/rev_head"
echo never_done >"$tmp/mode"
echo 0 >"$tmp/show_n"
echo 0 >"$tmp/nap"
CODEALONG_LAND_POLL=20 CODEALONG_LAND_REVIEW_WAIT=60 scripts/land.sh >"$tmp/out" 2>&1
echo "stuck: rc=$? landed=$(grep -c '^Landed:' "$tmp/out") looks=$(cat "$tmp/show_n") msg=$(grep -c 'finish within 60s; queueing anyway' "$tmp/out") undone=$(grep -c "wasn't done when it landed" "$tmp/out")"
`;

test('land.sh waits for code PR review before queueing and stops on request-changes', { timeout: LANDING_WAIT }, async () => {
  const went = await run('bash', ['-c', PRE_QUEUE_REVIEW, 'prequeue', script, catchUp], LANDING_WAIT);
  expect(went.status, went.out + went.err).toBe(0);
  expect(went.out.trim().split('\n')).toEqual([
    'request-changes: rc=4 enqueues=0 msg=1',
    'after-fix: rc=0 enqueues=1 landed=1',
    'pending-note: rc=4 delta_enqueues=0 msg=1',
    'delivery-err: rc=4 delta_enqueues=0 msg=1',
    'retry-same-head: rc=4 delta_enqueues=0 msg=1',
    'draft-ready-fail: rc=1 readied=0',
    'draft-pr: rc=4 readied=1 delta_enqueues=0',
    'approve: rc=0 landed=1 said=1',
    'comments: rc=0 landed=1 said=1 looks=3',
    'findings:',
    '    One thing to fix.',
    '    ',
    '    Landed: not really.',
    '    - src/c.ts line 1: This is off by one.',
    '    Count from 0.',
    'never_kept: rc=0 landed=1 said=1 looks=4 findings=0',
    'old_findings: rc=0 landed=1 said=1 looks=1 findings=0',
    'never listed: rc=0 landed=1 said=1',
    'rereview-comment: rc=0 landed=1 said=1 dequeue_hint=1 undone=0 looks=2',
    'rereview-comment-findings:',
    '    One narrow gap left.',
    '    - src/re.ts line 2: Check the fallback branch.',
    'rereview-changes: rc=0 landed=1 said=1 dequeue_hint=1 looks=2',
    'rereview-changes-findings:',
    '    Still broken on empty input.',
    '    - src/rc.ts line 1: Guard the empty case.',
    'rereview-undone: rc=0 landed=1 said=1 looks=2',
    'rereview-capped: rc=0 landed=1 said=1 promised=0',
    'rereview-resumed: rc=0 landed=1 said=1 findings=1',
    'rereview-retry: rc=0 landed=1 failed=1 retried=1 findings=1 looks=2',
    'capped: rc=0 landed=1 noted=1',
    'reviewed-by: rc=0 landed=1 shows=0',
    'asleep: rc=4 delta_enqueues=0 msg=1',
    'stuck: rc=0 landed=1 looks=5 msg=1 undone=1',
  ]);
});
