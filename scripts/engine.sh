#!/usr/bin/env bash
# Prints the path of this checkout's own engine binary, building it first when src-tauri has
# changed since the last one. The browser checks snapshot your data with it (preview.sh,
# style-diff.mjs), and so can you:
#
#   "$(scripts/engine.sh)" --snapshot --table
#
# It's a debug build. `cargo test` has already compiled the library it links, so after a test run
# it's a link away, and it never waits behind the release builds that relaunch.sh makes for the
# app. Dependencies are optimized in debug builds (src-tauri/Cargo.toml), which keeps a snapshot
# within about twice release's time.
#
# Every checkout builds into one directory (scripts/target-dir.sh), so the binary there is whoever
# built last. The build is copied out of it, to .preview/engine/codealong, beside a note of what it
# was built from: the headless engine crates and lockfile as committed, uncommitted changes, and
# new files. While those are the same the copy is printed and nothing is built.
#
# Builds the headless `codealong-engine` binary (`crates/engine`), never the Tauri desktop shell,
# so snapshot checks and CI runners need no GTK, WebKitGTK, or frontend `dist/`.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
own=.preview/engine
mkdir -p "$own"
# One at a time in a checkout (two previews at once, say): the second finds the first's build. The
# lock is a folder holding its owner's pid; one whose owner is gone is taken over, as is one a
# minute old that never got its pid.
lock="$own/lock"
while ! mkdir "$lock" 2>/dev/null; do
  holder="$(cat "$lock/pid" 2>/dev/null || true)"
  if { [ -n "$holder" ] && ! kill -0 "$holder" 2>/dev/null; } ||
    { [ -z "$holder" ] && [ -n "$(find "$lock" -maxdepth 0 -mmin +1 2>/dev/null)" ]; }; then
    rm -rf "$lock"
    continue
  fi
  sleep 1
done
echo $$ >"$lock/pid"
trap 'rm -rf "$lock" "$own/codealong.new"' EXIT
engine_paths=(
  src-tauri/Cargo.toml
  src-tauri/Cargo.lock
  src-tauri/tauri.conf.json
  src-tauri/crates
  src-tauri/peer
  src-tauri/vt
  design/tokens.json
)
state="$({
  for p in "${engine_paths[@]}"; do git rev-parse "HEAD:$p"; done
  git diff HEAD --binary -- "${engine_paths[@]}"
  git ls-files -o --exclude-standard -z -- "${engine_paths[@]}" | xargs -0 shasum 2>/dev/null
} | shasum | cut -d' ' -f1)"
if [ -x "$own/codealong" ] && [ "$(cat "$own/state" 2>/dev/null)" = "$state" ]; then
  echo "$PWD/$own/codealong"
  exit 0
fi

target="$(scripts/target-dir.sh)"
export CARGO_TARGET_DIR="$target"
built="$target/debug/codealong-engine"
for _ in 1 2 3; do
  (cd src-tauri && cargo build --quiet -p codealong-engine --bin codealong-engine) >&2
  rm -f "$own/codealong.new"
  cp -c "$built" "$own/codealong.new" 2>/dev/null || cp "$built" "$own/codealong.new"
  # Once cargo lets go of its lock another checkout's build can replace the binary, even with an
  # older one of its own it only links again. The copy says which checkout built it
  # (lib.rs CHECKOUT); one that isn't this one is built again.
  if [ "$("$own/codealong.new" --snapshot --checkout 2>/dev/null)" -ef . ]; then
    mv "$own/codealong.new" "$own/codealong"
    # Its hearing goes beside it, where the engine looks for it (ear.rs `binary`). A Mac that
    # can't build it (no Xcode 26, or Linux) has an engine that says it can't hear.
    if ear="$(scripts/ear.sh 2>/dev/null)"; then
      cp -c "$ear" "$own/codealong-ear" 2>/dev/null || cp "$ear" "$own/codealong-ear"
    else
      rm -f "$own/codealong-ear"
    fi
    echo "$state" >"$own/state"
    # A build is what fills the shared directory: pruned in the background when it's too big.
    nohup scripts/prune-target.sh --if-over >/dev/null 2>&1 &
    echo "$PWD/$own/codealong"
    exit 0
  fi
done
echo "Another checkout's build kept replacing $built before it could be copied; try again." >&2
exit 1
