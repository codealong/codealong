#!/usr/bin/env bash
# Says whether macOS's tests are owed to main: prints why when they are, and nothing when they
# aren't. A change to the engine lands without the engine crate's own on macOS, and without any of
# them when GitHub has no macOS runner to give in fifteen minutes (.github/workflows/ci.yml), which
# asks this after each landing, and every half hour as GitHub gets to it, and runs them all on main
# as it is then.
#
# They're owed when the engine's code changed (scripts/land.sh --plan) since the last commit of main
# all of them ran on to the end, or are running on or waiting to: a run that's cancelled or gets no
# runner stops counting. One they failed on counts as run: that run is red and somebody's
# (scripts/watch-main.sh), and a fix brings a run of its own, so the same failure isn't run and told
# again every half hour.
#
# Needs a checkout of main (one commit deep will do) and `gh` signed in. When GitHub doesn't
# answer, nothing is owed until it's asked again.
set -euo pipefail
cd "$(dirname "$0")/.."

repo="${GITHUB_REPOSITORY:-codealong/codealong}"
head="$(git rev-parse HEAD)"
# The check's name is the macOS job's when it runs all of the tests. The merge queue's, which leaves
# out the engine crate's own, and one that only fills the cache have others (ci.yml `macos_job`).
# shellcheck disable=SC2016 # GraphQL's own variables, not the shell's.
if ! tested="$(gh api graphql -F owner="${repo%%/*}" -F name="${repo#*/}" -f query='query($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) { ref(qualifiedName: "refs/heads/main") { target { ... on Commit { history(first: 100) { nodes {
    oid checkSuites(first: 20) { nodes { checkRuns(first: 5, filterBy: {checkName: "engine (macOS)"}) { nodes { status conclusion } } } }
  } } } } } }
}' --jq '[.data.repository.ref.target.history.nodes[] | select([.checkSuites.nodes[].checkRuns.nodes[]] | any(.status != "COMPLETED" or .conclusion == "SUCCESS" or .conclusion == "FAILURE" or .conclusion == "TIMED_OUT")) | .oid][0] // "none"')"; then
  echo "GitHub didn't say what macOS's tests ran on last." >&2
  exit 0
fi
[ "$tested" != "$head" ] || exit 0
if [ "$tested" = none ]; then
  echo "macOS's tests ran on none of main's last hundred commits."
  exit 0
fi
if ! git cat-file -e "$tested^{commit}" 2>/dev/null && ! git fetch -q --no-tags --depth=1 origin "$tested"; then
  echo "GitHub didn't give ${tested:0:9}, which macOS's tests ran on last." >&2
  exit 0
fi
words="$(git diff --no-renames --name-only -z "$tested" "$head" | xargs -0 scripts/land.sh --plan | tr '\n' ' ')"
case " $words " in
  *" engine "*) echo "The engine changed since macOS's tests last ran, on ${tested:0:9}." ;;
esac
