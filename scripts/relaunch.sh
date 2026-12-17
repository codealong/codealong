#!/usr/bin/env bash
# Hands a change to the user: builds Codealong Dev, quits the running one, puts the new one in
# Applications and opens it there, so Spotlight or any launcher opens the latest build.
# Codealong Dev (src-tauri/tauri.dev.conf.json) is this repo's build: an id, name and light icon of
# its own beside the Codealong installed in Applications, the same settings and todos, and the
# last of the two opened wins (view.rs take_over). Codealong's server, which runs the agents
# Codealong runs itself, carries on through a relaunch unless the build changed its engine. One bundle build at a time on this Mac; a build
# started from another worktree waits. A clean checkout's commit is built in one folder every
# relaunch builds in, checked out at that commit (scripts/relaunch-folder.sh), where the last
# build's incremental caches are; uncommitted changes are built where they are. The running app is
# matched by its own path, anchored, so a shell whose command line mentions that path (another
# session's build, say) is never killed. The app stays up during the build. One whose commit the
# running app already has (another session's relaunch built a later origin/main while this one
# waited) builds nothing and leaves the app be.
#
# With `[updates] hold` on (Settings › General, Hold new builds) and an app open, the new build is
# kept aside instead, in the shared build folder's held/, and the app offers to switch to it
# (src-tauri/src/held.rs). Its Switch runs `relaunch.sh --switch` from the main checkout, which
# builds nothing: it quits the app and opens the build that waited, as a relaunch would have.
set -euo pipefail
cd "$(dirname "$0")/.."
switching=""
case "${1:-}" in
"") ;;
--switch) switching=1 ;;
*)
  echo "relaunch.sh takes no arguments but --switch, which opens the build Hold new builds kept aside." >&2
  exit 2
  ;;
esac
export PATH="$HOME/.cargo/bin:$PATH"
target="$(scripts/target-dir.sh)"
# From any checkout, cargo and tauri build in the shared directory, which holds the lock below
# and the app each build makes.
export CARGO_TARGET_DIR="$target"
bundles="$target/release/bundle/macos"
app="$bundles/Codealong Dev.app"
# Where the app is opened from: /Applications, or ~/Applications on a Mac where you can't write it.
apps=/Applications
[ -w "$apps" ] || apps="$HOME/Applications"
installed="$apps/Codealong Dev.app"
lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
lock="$target/relaunch.lock"
mkdir -p "$target"
# A build Hold new builds kept aside, and what the app reads of it (held.rs): one at a time, the
# newest. The file is Codealong's, beside its settings, so a Switch needs no checkout but the main one.
support="$HOME/Library/Application Support/Codealong"
held_file="$support/held-build.json"
held_dir="$target/held"
held_app="$held_dir/Codealong Dev.app"

# The lock is a folder holding its owner's pid; one whose owner is gone is taken over.
while ! mkdir "$lock" 2>/dev/null; do
  holder="$(cat "$lock/pid" 2>/dev/null || true)"
  if [ -n "$holder" ] && ! kill -0 "$holder" 2>/dev/null; then
    rm -rf "$lock"
    continue
  fi
  echo "Waiting for the build in progress (pid ${holder:-?})…"
  sleep 10
done
echo $$ >"$lock/pid"
trap 'rm -rf "$lock"' EXIT

# A field of the held build's file, or nothing.
held_field() { plutil -extract "$1" raw -o - "$held_file" 2>/dev/null || true; }
if [ -n "$switching" ]; then
  if [ ! -f "$held_file" ]; then
    echo "Not switched: no build waits (Hold new builds keeps one only while the app is open)."
    exit 1
  fi
  # Only ever the shared build folder's held/, whatever the file says.
  if [ "$(held_field bundle)" != "$held_app" ] || [ ! -d "$held_app" ]; then
    rm -f "$held_file"
    echo "Not switched: the build that waited isn't at $held_app any more; a relaunch builds another."
    exit 1
  fi
fi

# Builds take turns in no particular order, so origin/main may have moved on while this one
# waited, and a newer app been launched meanwhile. A clean checkout that origin/main has only
# moved past is brought up to it, so an older build never replaces a newer one.
fetch() { GIT_TERMINAL_PROMPT=0 git fetch -q origin main 2>/dev/null; }
clean() { [ -z "$(git status --porcelain)" ]; }
if [ -z "$switching" ] && fetch && clean && git merge-base --is-ancestor HEAD origin/main &&
  [ "$(git rev-parse HEAD)" != "$(git rev-parse origin/main)" ]; then
  echo "origin/main has moved past this checkout; fast-forwarding to it."
  git merge -q --ff-only origin/main || echo "Couldn't fast-forward; building the checkout as it is."
fi

# Codealong Dev in Applications, or any app in the shared bundle folder (where builds ran from
# before), is a build of this repo and relaunch's own to quit. Codealong itself is left alone: the
# new build asks it to quit as it opens.
re() { printf '%s' "$1" | sed 's/[][\.*^$()+?{}|]/\\&/g'; }
running="^($(re "$installed")|$(re "$bundles")/[^/]+\.app)/Contents/MacOS/codeal[o]ng$"

# The commit the running app was built from, when the build had no uncommitted changes. Agents land
# one after another, and a relaunch waiting its turn often finds the app already built from a later
# origin/main that has its commit: built and reopened again, the app would drop its windows and
# the phones and Macs linked to it for the same code, as it did several times an hour.
launched="$target/launched"
was="$(cat "$launched" 2>/dev/null || true)"
# Also check the commit embedded in the running server (when it's Codealong Dev at `$installed`):
# if an earlier relaunch was cut off after replacing the server and before writing `$launched`,
# the server itself already knows it runs the newer commit, avoiding a full second rebuild.
if [ -x "$installed/Contents/MacOS/codealong" ] && pgrep -f "$running" >/dev/null; then
  status_json="$(CODEALONG_NO_SERVER=1 "$installed/Contents/MacOS/codealong" status --json 2>/dev/null || true)"
  srv_exe="$(printf '%s' "$status_json" | plutil -extract app.exe raw -o - - 2>/dev/null || true)"
  srv_commit="$(printf '%s' "$status_json" | plutil -extract app.commit raw -o - - 2>/dev/null || true)"
  if [ -n "$srv_commit" ] && [ "$srv_exe" = "$installed/Contents/MacOS/codealong" ] &&
    { [ -z "$was" ] || git merge-base --is-ancestor "$was" "$srv_commit" 2>/dev/null; }; then
    was="$srv_commit"
  fi
fi
if [ -z "$switching" ] && [ -n "$was" ] && clean && git merge-base --is-ancestor HEAD "$was" 2>/dev/null && pgrep -f "$running" >/dev/null; then
  # Named before the catch-up, which can take the main checkout past what the app runs.
  had="$(git rev-parse --short HEAD)"
  scripts/catch-up-main.sh
  at=""
  [ "$was" != "$(git rev-parse origin/main 2>/dev/null)" ] || at=" (origin/main)"
  echo "Relaunched already: Codealong Dev runs $(git rev-parse --short "$was")$at, which has this checkout's $had, so nothing was built or reopened"
  exit 0
fi
# The commit the build is from, which the last line names. By then HEAD may have moved on: in the
# main checkout, another session's catch-up during the build, or this script's own at the end, as
# commits land meanwhile.
from="$(git rev-parse HEAD)"
built=""
clean && built="$from"
# Builds the app into the bundle folder, with its hearing, and signs it.
build() {
  # A clean checkout's commit is built in the one folder every relaunch builds in, where the last
  # build's incremental caches are (scripts/relaunch-folder.sh); uncommitted changes, here.
  local dir="$PWD"
  if [ -n "$built" ] && ! dir="$(scripts/relaunch-folder.sh "$target" "$built")"; then
    dir="$PWD"
    echo "Couldn't make ready the folder relaunches build in (above), so this builds in $dir."
  fi
  # The UI is built with vite alone, in a few seconds: checking its types is npm run typecheck's job,
  # and the tsc in npm run build took half a minute of every relaunch. The commit goes into the app,
  # which looks at origin/main for commits it hasn't (updates.rs `built_commit`).
  (cd "$dir" && CODEALONG_COMMIT="$built" npx tauri build --config src-tauri/tauri.dev.conf.json --config '{"build": {"beforeBuildCommand": "npx vite build"}}')
  # macOS remembers what the app was allowed (controlling Ghostty, reading Documents or an external
  # drive) by its signature. The linker's ad-hoc one changes with every build, so macOS takes each
  # build for a new app and asks again; one signed with an Apple Development certificate is the same
  # app as the last. CODEALONG_SIGNING_IDENTITY names the certificate, else it's the keychain's first. No
  # hardened runtime or timestamp: those are for a build other Macs open (release.sh's), and a
  # timestamp needs Apple's server. Over SSH the login keychain is out of reach, so the build stays
  # ad hoc.
  identity="${CODEALONG_SIGNING_IDENTITY:-}"
  [ -n "$identity" ] ||
    identity="$(security find-identity -v -p codesigning | sed -n 's/.*"\(Apple Development: .*\)"$/\1/p' | head -1)"
  # Its hearing goes in beside the engine before the app is signed, so the signature covers it. It's
  # signed first, as the app is: what's inside a bundle is signed before the bundle. A Mac that can't
  # build it (no Xcode 26) gets an app that says it can't hear.
  if ear="$(cd "$dir" && scripts/ear.sh)"; then
    cp "$ear" "$app/Contents/MacOS/codealong-ear"
    [ -z "$identity" ] || codesign --force --timestamp=none --sign "$identity" "$app/Contents/MacOS/codealong-ear" 2>/dev/null ||
      codesign --force --sign - "$app/Contents/MacOS/codealong-ear"
  else
    echo "codealong-ear couldn't be built (above): this build can't hear."
  fi
  if [ -z "$identity" ]; then
    # Signed ad hoc again all the same: the helper went in after Tauri sealed the bundle.
    codesign --force --sign - "$app" 2>/dev/null || true
    echo "No Apple Development certificate in the keychain: the build keeps its ad-hoc signature, and macOS asks again for what it had allowed."
  elif signed="$(codesign --force --timestamp=none --sign "$identity" "$app" 2>&1)" &&
    codesign --verify --strict "$app" 2>/dev/null; then
    echo "Signed with $identity."
  else
    printf '%s\n' "$signed"
    # Whatever a failed signing left behind, an ad-hoc signature is one the app opens with.
    codesign --force --sign - "$app" 2>/dev/null
    echo "Couldn't sign with $identity, so the build is signed ad hoc and macOS asks again for what it had allowed."
  fi
}

# Hold new builds: an app is open (Codealong Dev, by its path, or any the server has connected) and
# the build `$1` says `[updates] hold` is on. A build then waits in held/ for the app's Switch, and
# the app is left as it is.
holding() {
  local out n
  out="$(CODEALONG_NO_SERVER=1 "$1/Contents/MacOS/codealong" status --json 2>/dev/null)" || return 1
  [ "$(printf '%s' "$out" | plutil -extract holdBuilds raw -o - - 2>/dev/null || true)" = true ] || return 1
  pgrep -f "$running" >/dev/null && return 0
  n="$(printf '%s' "$out" | plutil -extract app.views raw -o - - 2>/dev/null || echo 0)"
  case "$n" in
  '' | *[!0-9]* | 0) return 1 ;;
  esac
}
# A JSON string's inside: backslashes and quotes escaped.
json_str() { printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g'; }
# Keeps the build just made aside for the app's Switch, in place of one that waited before, and
# says so.
hold() {
  rm -rf "$held_dir"
  mkdir -p "$held_dir"
  "$lsregister" -u "$app" 2>/dev/null || true
  mv "$app" "$held_app"
  # The main checkout's script, which outlives the worktree this one may run in.
  local main_checkout
  main_checkout="$(git worktree list --porcelain | sed -n '1s/^worktree //p')"
  mkdir -p "$support"
  printf '{"bundle":"%s","commit":"%s","clean":%s,"script":"%s","heldAt":%s}\n' \
    "$(json_str "$held_app")" "$from" "$([ -n "$built" ] && echo true || echo false)" \
    "$(json_str "${main_checkout:-$PWD}/scripts/relaunch.sh")" "$(($(date +%s) * 1000))" >"$held_file.$$"
  mv "$held_file.$$" "$held_file"
  scripts/catch-up-main.sh
  echo "Held: Codealong Dev from $(git rev-parse --short "$from")$([ -n "$built" ] || echo ", with uncommitted changes,") is built and waits for the app's Switch ([updates] hold is on), so the app was left as it is."
}

if [ -n "$switching" ]; then
  # What the held build was made from, as its relaunch named it.
  from="$(held_field commit)"
  built=""
  [ "$(held_field clean)" != true ] || built="$from"
  app="$held_app"
elif [ -n "$built" ] && [ -d "$held_app" ] && [ "$(held_field clean)" = true ] && git merge-base --is-ancestor "$from" "$(held_field commit)" 2>/dev/null && holding "$held_app"; then
  # The build that waits already has this checkout's commit, and only that: one built with
  # uncommitted changes isn't the commit it names, so a clean relaunch builds again.
  scripts/catch-up-main.sh
  echo "Held already: Codealong Dev from $(git rev-parse --short "$(held_field commit)"), which has this checkout's $(git rev-parse --short "$from"), waits for the app's Switch, so nothing was built"
  exit 0
else
  build
  if holding "$app"; then
    hold
    exit 0
  fi
fi
pkill -f "$running" || true
# macOS won't open an app while its last copy is still quitting (error -600), so wait for it to
# go before opening (the binary tries once more if the first open is turned away).
for _ in $(seq 1 50); do
  pgrep -f "$running" >/dev/null || break
  sleep 0.2
done
# The build replaces the copy in Applications. It's moved, not copied, so LaunchServices knows one
# Codealong Dev to open a link with, the one in Applications.
mkdir -p "$apps"
"$lsregister" -u "$app" 2>/dev/null || true
rm -rf "$installed"
mv "$app" "$installed"
# A build that waited is behind this one, or is this one.
rm -rf "$held_dir" "$held_file"
# Builds before Codealong Dev were Codealong.app, in the bundle folder. Gone, it can't be opened
# from Spotlight or a link as if it were the app in Applications.
old="$bundles/Codealong.app"
if [ -d "$old" ]; then
  "$lsregister" -u "$old" 2>/dev/null || true
  rm -rf "$old"
fi
# The `codealong` command's link follows the app once it opens (install::follow_command_link); one
# into the bundle folder is pointed at Applications now, so it never points at nothing meanwhile.
for link in /usr/local/bin/codealong "$HOME/.local/bin/codealong"; do
  case "$(readlink "$link" 2>/dev/null)" in
  "$bundles"/*.app/Contents/MacOS/codealong) ln -sfn "$installed/Contents/MacOS/codealong" "$link" 2>/dev/null || true ;;
  esac
done
# Opened as typing `codealong` opens it: the binary hands its bundle to macOS, which opens a new
# copy with the environment the Dock gives an app, not this shell's (install::open_as_the_dock_does).
"$installed/Contents/MacOS/codealong"
# Opened, the new copy asks whichever copy is open to quit and takes its place (view.rs
# `take_over`): a copy the pkill above didn't match, too, one an earlier build started from a
# terminal, whose command line is the word `codealong` alone. It connects to Codealong's server,
# which runs on through a relaunch and is replaced only when the new copy was built with another
# engine (serve.rs), so the agents it runs keep going when only the windows changed. It's
# relaunched once the server says the new copy is the app connected to it, and not before; a
# build from before there were servers holds the socket itself instead.
sock="$HOME/Library/Application Support/Codealong/codealong.sock"
new_copy="^$(re "$installed")/Contents/MacOS/codeal[o]ng$"
# The app the server has connected last, by its pid, or what holds the socket when that's an app
# from before there were servers. Nothing here may stop the script.
viewing() {
  local out n
  out="$(CODEALONG_NO_SERVER=1 "$installed/Contents/MacOS/codealong" status --json 2>/dev/null)" || return 0
  n="$(printf '%s' "$out" | plutil -extract app.views raw -o - - 2>/dev/null || echo 0)"
  case "$n" in
  '' | *[!0-9]* | 0) lsof -t "$sock" 2>/dev/null | head -1 || true ;;
  *) printf '%s' "$out" | plutil -extract "app.views.$((n - 1)).pid" raw -o - - 2>/dev/null || true ;;
  esac
}
took=""
holder=""
for _ in $(seq 1 150); do
  holder="$(viewing)"
  case " $(pgrep -f "$new_copy" | tr '\n' ' ' || true) " in
  *" ${holder:-none} "*)
    took=1
    break
    ;;
  esac
  sleep 0.4
done
# A Dock pin made while builds ran from the bundle folder points at nothing once they're moved to
# Applications, and the Dock shows the running app under a question mark. It's pointed at
# Applications, and the Dock restarted to read it, once. Nothing here may stop the script.
repin() {
  local prefs pinned i key repinned=""
  prefs="$(mktemp)" || return 0
  if defaults export com.apple.dock "$prefs" 2>/dev/null; then
    pinned="$(plutil -extract persistent-apps raw -o - "$prefs" 2>/dev/null || echo 0)"
    for ((i = 0; i < pinned; i++)); do
      key="persistent-apps.$i.tile-data"
      [ "$(plutil -extract "$key.file-data._CFURLString" raw -o - "$prefs" 2>/dev/null || true)" = "file://${app// /%20}/" ] || continue
      plutil -replace "$key.file-data._CFURLString" -string "file://${installed// /%20}/" "$prefs" 2>/dev/null || continue
      # The bookmark beside it leads to the old place too; without one the Dock goes by the URL.
      plutil -remove "$key.book" "$prefs" 2>/dev/null || true
      repinned=1
    done
    if [ -n "$repinned" ] && defaults import com.apple.dock "$prefs" 2>/dev/null; then
      killall Dock 2>/dev/null || true
      echo "Pointed the Dock's Codealong Dev at $installed."
    fi
  fi
  rm -f "$prefs"
}
repin
# For the next relaunch to know what runs (above). A build with uncommitted changes names no commit,
# and one that didn't take over runs none of it.
if [ -n "$took" ] && [ -n "$built" ]; then echo "$built" >"$launched"; else rm -f "$launched"; fi

# Names what was launched, for the agent reporting it: the commit, where it stands against
# origin/main, and whether uncommitted changes went into the build.
if ! fetch; then
  where="couldn't fetch origin/main to compare"
elif [ "$from" = "$(git rev-parse origin/main)" ]; then
  where="origin/main"
elif git merge-base --is-ancestor "$from" origin/main; then
  n="$(git rev-list --count "$from"..origin/main)"
  where="$n commit$([ "$n" = 1 ] || echo s) behind origin/main"
else
  where="not in origin/main"
fi
[ -n "$built" ] || where="$where, with uncommitted changes"
# The shared build directory grows by gigabytes an hour on a busy day, so it's pruned, in the
# background, when it's over its cap or its volume is short of space.
nohup scripts/prune-target.sh --if-over >/dev/null 2>&1 &
# The main checkout is brought up to origin/main too (landing's step 3), and says how that went.
scripts/catch-up-main.sh
if [ -z "$took" ]; then
  running_now="nothing"
  # It may have gone since; the line is printed all the same.
  [ -z "$holder" ] || running_now="pid $holder ($(ps -o command= -p "$holder" 2>/dev/null | cut -c1-120 || true))"
  echo "Not relaunched: Codealong Dev from $(git rev-parse --short "$from") was opened, but after waiting for it $running_now answered as Codealong. lsappinfo list shows what macOS has open."
  exit 1
fi
echo "Relaunched Codealong Dev from $(git rev-parse --short "$from") ($where)"
