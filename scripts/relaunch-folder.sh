#!/usr/bin/env bash
# Prints the folder relaunch.sh builds a commit in, checked out at that commit:
#
#   scripts/relaunch-folder.sh <shared build folder> <commit>
#
# One folder for every relaunch, `.relaunch` in the shared build folder (scripts/target-dir.sh),
# so a release build's incremental caches carry over to the next. rustc throws a crate's cache away
# when it's compiled in another folder than the last time, and each session relaunches from its own
# worktree, so nearly every relaunch compiled every crate of the workspace again from nothing.
#
# It's a repository of its own that reads this one's objects (git's alternates), so a commit any
# checkout of this one has is there at once, with nothing fetched. It isn't a worktree of this
# one, which Codealong would show as a lane of the repo (repos.rs `list_worktrees`), and it's in
# a hidden folder, which Codealong's scan for checkouts never looks in (repos.rs `passed_over`).
# A checkout writes only the files the commits differ in, keeping the others' times, which cargo
# goes by, and puts back a tracked file changed here as the commit has it. Its node_modules are its
# own, installed again only when package-lock.json differs from the one they were installed from.
# Only relaunch.sh uses it, under its lock.
set -euo pipefail
cd "$(dirname "$0")/.."
target="${1:?the shared build folder}"
commit="${2:?the commit to build}"
[ -d "$target" ]
dir="$target/.relaunch"
objects="$(git rev-parse --path-format=absolute --git-common-dir)/objects"
# What's below is the folder's git. Variables of git's (set under a hook, say) name the caller's
# repository, and a checkout there would move its HEAD and write its index.
unset $(git rev-parse --local-env-vars)
fresh() {
  rm -rf "$dir"
  git init -q "$dir" >&2
  echo "$objects" >"$dir/.git/objects/info/alternates"
}
# The index is brought up to the files' times first: a file whose time changed with nothing else
# (a build rewrote it as it was) would be written again by a forced checkout.
at() {
  git -C "$dir" update-index -q --refresh >/dev/null 2>&1 || true
  git -C "$dir" checkout -q --force --detach "$commit" -- >&2
}
# A folder reading another repository's objects, or this one's from where it was before it moved,
# is made again; so is one that can't leave its last commit, gone from this repository since (its
# branch deleted, and git's gc).
[ "$(cat "$dir/.git/objects/info/alternates" 2>/dev/null)" = "$objects" ] || fresh
at 2>/dev/null || {
  fresh
  at
}
lockfile="$(git -C "$dir" rev-parse HEAD:package-lock.json)"
installed="$dir/node_modules/.relaunch-lockfile"
if [ "$(cat "$installed" 2>/dev/null)" != "$lockfile" ]; then
  (cd "$dir" && npm ci --no-audit --no-fund) >&2
  echo "$lockfile" >"$installed"
fi
echo "$dir"
