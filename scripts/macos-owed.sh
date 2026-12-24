#!/usr/bin/env bash
# Says whether the engine's tests are owed to main on macOS: prints why when they are, and nothing
# when they aren't. A change that calls for them lands without them when GitHub has no macOS runner
# to give in fifteen minutes (.github/workflows/ci.yml `gate`), and ci.yml asks this at each
# landing and every half hour, to run them on main as it is then once there's a runner.
#
# They're owed when the engine's code changed (scripts/land.sh --plan) since the last commit of main
# they ran on to the end, in the merge queue's run of it or on main. One they failed on counts as
# run: that run is red and somebody's (scripts/watch-main.sh), and a fix brings a run of its own, so
# the same failure isn't run and told again every half hour.
#
# Needs a checkout of main (one commit deep will do) and `gh` signed in. When GitHub doesn't
# answer, nothing is owed until it's asked again.
set -euo pipefail
cd "$(dirname "$0")/.."

repo="${GITHUB_REPOSITORY:-codealong/codealong}"
head="$(git rev-parse HEAD)"
# The check's name is the macOS job's when it runs the tests; one that only fills the cache has another.
# shellcheck disable=SC2016 # GraphQL's own variables, not the shell's.
if ! tested="$(gh api graphql -F owner="${repo%%/*}" -F name="${repo#*/}" -f query='query($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) { ref(qualifiedName: "refs/heads/main") { target { ... on Commit { history(first: 100) { nodes {
    oid checkSuites(first: 20) { nodes { checkRuns(first: 5, filterBy: {checkName: "engine (macOS)"}) { nodes { conclusion } } } }
  } } } } } }
}' --jq '[.data.repository.ref.target.history.nodes[] | select([.checkSuites.nodes[].checkRuns.nodes[].conclusion] | any(. == "SUCCESS" or . == "FAILURE" or . == "TIMED_OUT")) | .oid][0] // "none"')"; then
  echo "GitHub didn't say what macOS's tests ran on last." >&2
  exit 0
fi
[ "$tested" != "$head" ] || exit 0
if [ "$tested" = none ]; then
  echo "macOS's tests ran on none of main's last hundred commits."
  exit 0
fi
git cat-file -e "$tested^{commit}" 2>/dev/null || git fetch -q --no-tags --depth=1 origin "$tested"
words="$(git diff --no-renames --name-only -z "$tested" "$head" | xargs -0 scripts/land.sh --plan | tr '\n' ' ')"
case " $words " in
  *" engine "*) echo "The engine changed since macOS's tests last ran, on ${tested:0:9}." ;;
esac
