#!/usr/bin/env bash
# Deletes what the shared build directory (scripts/target-dir.sh) holds that no build has used for
# a while, and prints how much that freed. With many worktrees building it grows by gigabytes an
# hour: dependencies and test binaries of versions no checkout builds any more, and incremental
# caches for them.
#
#   scripts/prune-target.sh [days]      what nothing has read for that many days (default 2)
#   scripts/prune-target.sh --if-over   only while the folder is too big, and no more than it takes
#
# With --if-over the folder is too big when it's over its cap, or when its volume is short of free
# space and it holds more than one checkout's builds need. It then goes by 2 days, 1 day and on
# down to an hour, stopping at the first that brings it under, so the further over it is the
# shorter the age. Only a volume that's nearly out of space takes it past the hour, to 20 minutes,
# 10 and 5, and only until the volume has that much free again: what a build read ten minutes ago
# it compiles again, where a volume with nothing free fails every build on the Mac and whatever
# else is writing to it. cargo.sh, relaunch.sh, land.sh and engine.sh (when it has built) start one in the
# background. It looks at most once every ten minutes, whoever asks, which takes a couple of
# seconds of reading sizes, and a line of prune.log in the folder says what each prune did. In GB,
# from the environment:
#
#   CODEALONG_TARGET_CAP_GB    the cap
#   CODEALONG_TARGET_FREE_GB   the free space under which its volume is short
#   CODEALONG_TARGET_KEEP_GB   what it may hold however short of space its volume is
#   CODEALONG_TARGET_LAST_GB   the free space under which its volume is nearly out
#
# Their defaults, and what they were measured from, are with AGES below. A build by hand starts no
# check: over four days in December 2026 the next script that does came 4 minutes after one at the
# median and 2 hours after at the ninetieth percentile, when the folder grew by 3 GB an hour.
#
# rustc and the linker map the libraries they read into memory, and APFS records when a file was
# last read that way, so what a build still uses doesn't go unread for long. (A plain read is
# recorded only the first time after the file is written: tried on 2026-12-13.) A build that had
# already found a file fresh could still be about to read it, so files are deleted only under
# cargo's own lock on their profile's folder (debug, release, <triple>/release), as no build there
# runs, in batches that let waiting builds take their turn between them. A build that finds one
# gone later compiles it again. Object files left beside a binary (debug builds with line tables
# left hundreds each) serve only a debugger, and go once they're an hour old.
#
# rustc keeps a crate's incremental cache in incremental/<crate>-<hash>, and the hash differs for
# each checkout and kind of build (a library, its tests, a check), so every worktree that built
# the workspace's crates leaves a folder of up to a few gigabytes for each, and a busy day leaves
# tens of gigabytes that are all less than a day old. So a crate's folders other than the one
# built in last go once no build has written to them for an hour (a session still at work in its
# worktree has built again by then, or loses only the head start on its next build of that
# crate), and the last one goes as anything else does, once it's that many days old.
#
# Cargo 1.100 keeps what each step of a build made in a folder of its own, build/<package>/<hash>:
# a library or a binary is in its out/, where Cargo before it had them all in deps/, and the folder
# goes whole once nothing has used any of them, by the same ages. A folder both have built in has
# both, and what the older one left goes as it did.
#
# What a crate's build script made is in build/<crate>-<hash>, or in the out/ of its run's folder,
# which has a run/ too. Ghostty's terminal library is among it at 300 to 440 MB a copy, and each
# version of a crate or of its features leaves another. Cargo only
# plainly reads them, so nothing says which are in use, and one that goes while it is has the script
# run again and every crate over it compiled again. So they go a week after their script last ran
# (later when asked for more days), and no sooner however far over the folder is.
set -euo pipefail
cd "$(dirname "$0")/.."
target="$(scripts/target-dir.sh)"
if [ "${1:-}" = --if-over ]; then
  [ -z "$(find "$target/prune-checked" -mmin -10 2>/dev/null)" ] || exit 0
  mkdir -p "$target"
  touch "$target/prune-checked"
  exec >>"$target/prune.log" 2>&1
fi
exec python3 -I - "$target" "${1:-2}" <<'EOF'
import fcntl, os, re, shutil, sys, time

target, asked = sys.argv[1:3]
GB = 2**30
BATCH = 2000
# The days --if-over goes by, each only if the one before left the folder too big.
AGES = [2, 1, 1 / 2, 1 / 4, 1 / 12, 1 / 24]
# And the ones after them on a volume nearly out of space: 20 minutes, 10 and 5.
LAST_AGES = [1 / 72, 1 / 144, 1 / 288]


def setting(name, default):
    return float(os.environ.get(f"CODEALONG_TARGET_{name}_GB") or default)


# Measured on 2026-12-13: a checkout that has built its engine and every test binary uses 10 GB
# here (4.8 of it incremental caches, which every other checkout adds again, 3.3 libraries and test
# binaries), and a release build is put at 2 more. KEEP comes down to those 12, so a checkout
# building by itself keeps what it's using, and CAP holds them and two or three others' caches.
CAP, FREE, KEEP = setting("CAP", 25), setting("FREE", 50), setting("KEEP", 15)
# On 2026-12-17 five sessions building at once put 7 GB into the folder in ten minutes, every file
# of it read within the hour: three prunes in 25 minutes freed 0.5 GB between them and the volume
# ran out, which failed a build and left a session unable to start a command. So under this much
# free the hour no longer holds. It was 5 at first, and twice in the next hour and a half the
# volume was down to 7 GB with nothing pruned (10 GB written in 22 minutes, and sessions that
# stop building at 8 GB stopped): 10 has the prune act before they do.
LAST = setting("LAST", 10)


def goal(size, free):
    """What a folder of `size` GB is to come down to on a volume with `free` GB free, or None when
    it's fine as it is. It may hold CAP, or on a volume short of space what it holds less what's
    missing, though always KEEP; and it comes down to a fifth under that, or the next build would
    put it over again."""
    may_hold = min(CAP, max(KEEP, size - max(0, FREE - free)))
    return None if size <= may_hold else 0.8 * may_hold


def stale(path, st, now, days):
    if path.endswith(".rcgu.o") and st.st_mtime < now - 3600:
        return True
    # Cargo lets go of its lock before it runs a cargo test's binaries, one after another, so one
    # it found fresh can be waiting its turn unread. Executables (test binaries, the engine) wait
    # a week for each day the rest wait: only a checkout no one built in for that long could trip
    # over one gone, and its test run failing once builds it again.
    if st.st_mode & 0o111:
        return st.st_atime < now - days * 7 * 86400
    return st.st_atime < now - days * 86400


def size(path):
    total, linked = 0, set()
    for root, _, files in os.walk(path):
        for f in files:
            try:
                st = os.lstat(os.path.join(root, f))
            except OSError:
                continue
            # Cargo links what it builds into a second place, and rustc a crate's unchanged caches
            # from one session to the next: one file, counted once.
            if st.st_nlink > 1:
                if st.st_ino in linked:
                    continue
                linked.add(st.st_ino)
            total += st.st_blocks * 512
    return total


def incremental_found(incremental, now, days):
    """(path, what says it still goes) for each of a profile's incremental folders that does: the one
    of each crate built in last once it's unread for days, the rest after an hour.
    Rustc writes a new session folder into it on each build, so its own time is its last build's."""
    unread = now - days * 86400
    # Gone once unwritten this long, when another of its crate's was built in after it.
    superseded = max(unread, now - 3600)
    crates = {}
    with os.scandir(incremental) as it:
        for e in it:
            try:
                if e.is_dir(follow_symlinks=False):
                    crate = e.name.rsplit("-", 1)[0]
                    crates.setdefault(crate, []).append((e.stat(follow_symlinks=False).st_mtime, e.path))
            except OSError:
                pass
    found = []
    for folders in crates.values():
        folders.sort(reverse=True)
        for i, (mtime, path) in enumerate(folders):
            before = unread if i == 0 else superseded
            if mtime < before:
                found.append((path, lambda path, before=before: last_written(path) < before))
    return found


def last_written(path):
    """When a folder, or what's directly in it, was last written."""
    with os.scandir(path) as it:
        return max([os.lstat(path).st_mtime, *(e.stat(follow_symlinks=False).st_mtime for e in it)])


def steps(package):
    """The folders of the steps that built a package, build/<package>/<hash> (Cargo 1.100): none in a
    build script's build/<crate>-<hash> from before it."""
    with os.scandir(package) as it:
        return [e.path for e in it if re.fullmatch(r"[0-9a-f]{16}(\.gone)*", e.name) and e.is_dir(follow_symlinks=False)]


def step_goes(step, now, days):
    """Whether a step's folder goes whole: a build script's run a week after it last ran, and any
    other once each library and binary it made is stale()."""
    run = os.path.join(step, "run")
    if os.path.isdir(run):
        return max(last_written(step), last_written(run)) < now - max(days, 7) * 86400
    with os.scandir(os.path.join(step, "out")) as it:
        made = [(e.path, e.stat(follow_symlinks=False)) for e in it if not e.name.endswith(".rcgu.o")]
    return all(stale(path, st, now, days) for path, st in made) if made else last_written(step) < now - days * 86400


def built_found(build, now, days):
    """(path, what says it still goes) for each thing in a profile's build folder that does: what a
    build script made, from before Cargo 1.100, whose program, output and time of its last run are
    directly in its folder; and since, a step's folder, or the object files in it."""
    before = now - max(days, 7) * 86400
    found = []
    with os.scandir(build) as it:
        packages = [e.path for e in it if e.is_dir(follow_symlinks=False)]
    for package in packages:
        try:
            made = steps(package)
            # One left empty goes as an old script's does.
            if not made and last_written(package) < before:
                found.append((package, lambda path: last_written(path) < before))
        except OSError:
            continue
        for step in made:
            try:
                if step_goes(step, now, days):
                    found.append((step, lambda path: step_goes(path, now, days)))
                elif not os.path.isdir(os.path.join(step, "run")):
                    found += files_found(os.path.join(step, "out"), now, days, only=".rcgu.o")
            except OSError:
                pass
    return found


def files_found(folder, now, days, only=""):
    """(path, what says it still goes) for each file in a folder that's stale()."""
    found = []
    with os.scandir(folder) as it:
        for e in it:
            try:
                if e.name.endswith(only) and e.is_file(follow_symlinks=False) and stale(e.path, e.stat(follow_symlinks=False), now, days):
                    found.append((e.path, lambda path: stale(path, os.lstat(path), now, days)))
            except OSError:
                pass
    return found


def is_own(folder):
    """Whether it's a folder of the build directory's, and not a link to one somewhere else, where
    what's old isn't this script's to delete."""
    return os.path.isdir(folder) and not os.path.islink(folder)


def profiles():
    """Each profile's folder, which has cargo's lock and what it built, in build and, from before
    Cargo 1.100, deps: debug and release at the top, and a target's release a level down."""
    found, level = [], [target]
    for _ in range(2):
        below = []
        for d in level:
            try:
                names = os.listdir(d)
            except OSError:
                continue
            for n in names:
                p = os.path.join(d, n)
                if not is_own(p):
                    continue
                built = any(is_own(os.path.join(p, name)) for name in ("deps", "build"))
                if built and os.path.exists(os.path.join(p, ".cargo-lock")):
                    found.append(p)
                else:
                    below.append(p)
        level = below
    return found


def remove_folder(path):
    # Under another name first. Cargo goes by a file or two of a folder to find it fresh, so one
    # half deleted when this was stopped would pass for whole. What's left goes another time.
    gone = path + ".gone"
    os.rename(path, gone)
    shutil.rmtree(gone, ignore_errors=True)


def prune_profile(profile, days):
    """Deletes what no build has used for that many days from one profile's folder; the bytes."""
    now = time.time()
    # Found without the lock, which is taken only to check each again and delete it.
    found = []
    for name, finds in (("deps", files_found), ("incremental", incremental_found), ("build", built_found)):
        folder = os.path.join(profile, name)
        if is_own(folder):
            found += finds(folder, now, days)
    freed = 0
    lock = os.open(os.path.join(profile, ".cargo-lock"), os.O_RDWR)
    try:
        for i in range(0, len(found), BATCH):
            fcntl.flock(lock, fcntl.LOCK_EX)
            try:
                for path, goes in found[i : i + BATCH]:
                    try:
                        if not goes(path):
                            continue
                        if os.path.isdir(path):
                            bytes_in = size(path)
                            remove_folder(path)
                        else:
                            bytes_in = os.lstat(path).st_blocks * 512
                            os.unlink(path)
                        freed += bytes_in
                    except OSError:
                        pass
            finally:
                fcntl.flock(lock, fcntl.LOCK_UN)
            time.sleep(0.5)
    finally:
        os.close(lock)
    return freed


def prune(days):
    return sum(prune_profile(p, days) for p in profiles())


def stands():
    """The folder's size and its volume's free space, in GB."""
    volume = os.statvfs(target)
    return size(target) / GB, volume.f_bavail * volume.f_frsize / GB


def prune_if_over():
    held, free = stands()
    down_to = goal(held, free)
    if down_to is None:
        return
    said = f"{time.strftime('%Y-%m-%d %H:%M')} {held:.1f} GB, with {free:.0f} GB free on its volume"
    for days in AGES:
        prune(days)
        held, free = stands()
        if held <= down_to:
            break
    else:
        for last in LAST_AGES:
            if held <= down_to or free >= LAST:
                break
            days = last
            prune(days)
            held, free = stands()
    hours = round(days * 24)
    age = f"{days} days" if days > 1 else "an hour" if hours == 1 else f"{hours} hours" if hours else f"{round(days * 1440)} minutes"
    print(f"{said}: pruned what went unused for {age}, to {held:.1f} GB, with {free:.0f} GB free.")


# One prune at a time. One asked for by hand waits for the one that's running; the next check will
# do for --if-over.
turn = os.open(os.path.join(target, "prune.lock"), os.O_RDWR | os.O_CREAT, 0o644)
if asked == "--if-over":
    try:
        fcntl.flock(turn, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        sys.exit()
    prune_if_over()
else:
    fcntl.flock(turn, fcntl.LOCK_EX)
    print(f"Pruned {target}: {prune(float(asked)) / GB:.1f} GB freed.")
EOF
