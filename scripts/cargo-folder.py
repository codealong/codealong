"""One stable source folder for the debug artifacts shared by dev and test.

The mirror lock covers the entire sync, Cargo and staging the executables. It travels to
Cargo too, so a killed parent cannot let the next sync race a surviving build. Cargo still
owns the build lock. A plain Cargo build uses the live checkout and the same target as ever.
"""
from contextlib import contextmanager
import fcntl
import hashlib
import json
import os
from pathlib import Path
import runpy
import shlex
import shutil
import stat
import subprocess
import sys
import tempfile

ROOT = Path.cwd()
INPUTS = ['src-tauri', '.cargo', 'design/tokens.json', 'src/ui/Bar.tsx', 'src/styles/tokens.css',
          '.claude/rules/snapshot.md', 'LICENSE', 'NOTICE', 'skills/codealong', 'plugin',
          '.claude-plugin/marketplace.json', 'scripts/cargo-folder.py']


def walk_error(error):
    raise error


def scan():
    paths = subprocess.check_output(['git', 'ls-files', '-z', '--cached', '--others',
                                     '--exclude-standard', '--', *INPUTS])
    names = {Path(os.fsdecode(name)) for name in paths.split(b'\0') if name}
    # dist is intentionally ignored. Tauri reads its bytes when building the desktop.
    if Path('dist').is_symlink():
        raise SystemExit('Cannot mirror a linked dist folder. Run cargo in src-tauri instead.')
    dist = os.walk('dist', onerror=walk_error) if Path('dist').exists() else ()
    for root, dirs, files in dist:
        for name in dirs + files:
            p = Path(root) / name
            if p.is_symlink() or p.is_file():
                names.add(p)
    result = {}
    for p in names:
        if any(d.is_symlink() for d in p.parents):
            raise SystemExit(f'Cannot mirror a linked folder containing {p}. Run cargo in src-tauri instead.')
        try:
            mode = p.lstat().st_mode
        except (FileNotFoundError, NotADirectoryError):
            continue  # Deleted in the working tree but still in the index.
        if stat.S_ISDIR(mode):
            continue
        if not stat.S_ISREG(mode):
            raise SystemExit(f'Cannot mirror non-regular input {p}. Run cargo in src-tauri instead.')
        result[p] = (p.read_bytes(), mode & 0o777)
    return result


def existing(tree):
    found = {}
    for root, dirs, files in os.walk(tree, onerror=walk_error):
        for name in dirs + files:
            p = Path(root) / name
            if p.is_symlink():
                raise SystemExit(f'Unexpected link in build folder {p}. Run cargo in src-tauri instead.')
            if p.is_file():
                found[p.relative_to(tree)] = (p.read_bytes(), p.stat().st_mode & 0o777)
    return found


def sync(home):
    tree = home / 'tree'
    if tree.is_symlink():
        raise SystemExit('Unexpected link at build folder. Run cargo in src-tauri instead.')
    tree.mkdir(exist_ok=True)
    stamp = home / 'finished'
    last = stamp.stat().st_mtime_ns if stamp.exists() else 0
    busy = home / 'syncing'
    interrupted = busy.exists()
    wanted = scan()
    current = existing(tree)
    if scan() != wanted:
        raise SystemExit('Source changed during sync. Run again.')
    busy.touch()
    if busy.stat().st_mtime_ns <= last:
        raise SystemExit('Build volume clock did not advance. Run again.')
    changed = {p for p in current.keys() | wanted.keys() if current.get(p) != wanted.get(p)}
    for p in current.keys() - wanted.keys():
        (tree / p).unlink()
    for root, _, _ in os.walk(tree, topdown=False):
        if Path(root) != tree and not os.listdir(root):
            os.rmdir(root)
    for p in changed & wanted.keys():
        data, mode = wanted[p]
        dest = tree / p
        dest.parent.mkdir(parents=True, exist_ok=True)
        # Replace rather than copying timestamps. A crash leaves at most an unfinished temp.
        work = home / 'writing'
        work.unlink(missing_ok=True)
        work.write_bytes(data)
        work.chmod(mode)
        if work.stat().st_mtime_ns <= last:
            raise SystemExit('New source would appear older than the preceding build. Run cargo in src-tauri instead.')
        work.replace(dest)
    # Rust dependencies name the previously read files. Tauri can discover an entirely new
    # asset when walking a directory. Invalidate its build script even for those changes.
    if interrupted or any(str(p).startswith(('dist/', 'plugin/', 'skills/', '.claude-plugin/',
                                             'src-tauri/icons/', 'src-tauri/capabilities/')) for p in changed):
        os.utime(tree / 'src-tauri/build.rs')
    if existing(tree) != wanted:
        raise SystemExit('Mirror differs from the requested tree. Run cargo in src-tauri instead.')
    busy.unlink()
    return tree


def digest(path):
    with path.open('rb') as f:
        h = hashlib.sha256()
        for chunk in iter(lambda: f.read(1024 * 1024), b''):
            h.update(chunk)
        return h.hexdigest()


def receipt(exe):
    return Path(os.environ['CODEALONG_RECEIPTS']) / exe.name


def linked(args):
    # RUSTC_WRAPPER runs inside Cargo's build lock. Remember only a digest, never a binary.
    result = subprocess.run(args, close_fds=False)
    if result.returncode:
        return result.returncode
    name = args[args.index('--crate-name') + 1]
    suffix = next(a.partition('=')[2] for a in args if a.startswith('extra-filename='))
    exe = Path(args[args.index('--out-dir') + 1]) / (name + suffix)
    receipt(exe).write_text(digest(exe))
    return 0


def stage(args):
    # Cargo supplies the exact test arguments, package cwd, package variables and dylib paths.
    # It has already released its own lock, so even the first copy must be verified.
    run = Path(os.environ['CODEALONG_STAGE'])
    exe = Path(args[0])
    private = run / exe.name
    shutil.copy2(exe, private)
    if not receipt(exe).is_file() or digest(private) != receipt(exe).read_text():
        raise SystemExit(f'Another build replaced {exe}. Run again.')
    folder = ROOT.relative_to(Path(os.environ['CODEALONG_CHECKOUT']))
    # Never serialize registry credentials or the caller's other private environment.
    env = {k: v for k, v in os.environ.items() if k.startswith(('CARGO_PKG_', 'CARGO_BIN_EXE_'))
           or k in ('CARGO', 'CARGO_CRATE_NAME', 'CARGO_BIN_NAME', 'DYLD_FALLBACK_LIBRARY_PATH',
                    'DYLD_LIBRARY_PATH', 'LD_LIBRARY_PATH', 'OUT_DIR')}
    with (run / 'tests').open('a') as out:
        print(json.dumps([str(folder), [str(private), *args[1:]], env]), file=out)
    return 0


def tests(run, keep_going, owner):
    failed = 0
    if (run / 'tests').exists():
        for record in (run / 'tests').read_text().splitlines():
            folder, argv, extra = json.loads(record)
            cwd = ROOT / folder
            env = dict(os.environ, **extra, PWD=str(cwd), CODEALONG_CHECKOUT=str(ROOT))
            env['CARGO_MANIFEST_DIR'] = str(cwd)
            env['CARGO_MANIFEST_PATH'] = str(cwd / 'Cargo.toml')
            print(f"Running {Path(argv[0]).name} in {cwd}", file=sys.stderr, flush=True)
            result = subprocess.run(argv, cwd=cwd, env=env, pass_fds=(owner,))
            if result.returncode:
                failed = 101
                if not keep_going:
                    break
    return failed


def test_tools(home, tree, run, env):
    triple = next(x[6:] for x in subprocess.check_output(['rustc', '-vV'], text=True).splitlines()
                  if x.startswith('host: '))
    runner = 'CARGO_TARGET_' + triple.upper().replace('-', '_') + '_RUNNER'
    receipts = home / 'receipts'
    receipts.mkdir(exist_ok=True)
    # macOS clears Cargo's DYLD_* when starting /bin/sh or /usr/bin/env. Invoke the
    # interpreter directly. Keep the jobserver descriptors open all the way to rustc.
    tools = home / 'tools'
    tools.mkdir(exist_ok=True)
    helper = tools / 'codealong-test'
    code = f"""#!{sys.executable} -I
import os, sys
stage = sys.argv[1] == 'stage'
if not stage and '--test' not in sys.argv:
    os.execvp(sys.argv[1], sys.argv[1:])
import runpy
folder = runpy.run_path({str(tree / 'scripts/cargo-folder.py')!r})
sys.exit(folder['stage'](sys.argv[2:]) if stage else folder['linked'](sys.argv[1:]))
"""
    if not helper.exists() or helper.read_text() != code:
        helper.write_text(code)
        helper.chmod(0o700)
    env.update(RUSTC_WRAPPER=str(helper), CODEALONG_STAGE=str(run), CODEALONG_RECEIPTS=str(receipts),
               PATH=str(tools) + os.pathsep + env['PATH'])
    env[runner] = 'codealong-test stage'


def locked_args(args):
    # Cargo would update only the mirror's lockfile. Keep dependency resolution in the
    # caller's checkout, including when a test filter happens to be named --locked.
    before = args[:args.index('--')] if '--' in args else args
    if '--locked' in before or '--frozen' in before:
        return args
    return [args[0], '--locked', *args[1:]]


def run_cargo(args, home, run, lock, owner):
    tree = sync(home)
    env = dict(os.environ, CODEALONG_CHECKOUT=str(tree), PWD=str(tree / 'src-tauri'))
    # The caller may have changed while waiting for this lock, then changed back
    # by the time engine.sh checks the copy. Stamp only the bytes Cargo will see.
    if 'CODEALONG_PREVIEW_STATE' in env:
        env['CODEALONG_PREVIEW_STATE'] = preview_inputs()['engine_state'](tree)
    if args[0] == 'test':
        test_tools(home, tree, run, env)
    try:
        result = subprocess.run(['cargo', *locked_args(args)], cwd=tree / 'src-tauri', env=env,
                                pass_fds=(lock.fileno(), owner))
        if result.returncode:
            print('If Cargo.lock needs updating, run (cd src-tauri && cargo metadata --format-version 1 >/dev/null) and retry.', file=sys.stderr)
        return result.returncode
    finally:
        (home / 'finished').touch()


@contextmanager
def own(run):
    # This lock follows the directory through the test run and cleanup. A test inherits
    # the descriptor too, so a killed wrapper doesn't strand a test that's still running.
    fd = os.open(run, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        yield fd
    finally:
        os.close(fd)


def sweep(runs):
    for run in runs.glob('run-*'):
        if run.is_symlink() or not run.is_dir():
            continue
        try:
            with own(run):
                shutil.rmtree(run)
        except (BlockingIOError, FileNotFoundError):
            continue  # In use, or the owner already cleaned up.


def check_args(args):
    before = args[:args.index('--')] if '--' in args else args
    if '--release' in before or '-r' in before:
        raise SystemExit('For a release build run scripts/relaunch.sh or scripts/release.sh.')
    # Only test links executables under our receipt-writing rustc wrapper. A later test
    # could otherwise pick up a fresh binary for which there is no digest to verify.
    if before[:1] == ['build'] and any(a.split('=')[0] in ('--tests', '--test', '--all-targets') for a in before):
        raise SystemExit('To compile tests use scripts/cargo.sh test --no-run with the same target selection.')
    flags = {'-v', '-q', '--verbose', '--quiet', '--locked', '--offline', '--frozen', '--lib',
             '--workspace', '--bins', '--tests', '--all-targets', '--all-features',
             '--no-default-features', '--no-run', '--no-fail-fast', '--timings'}
    options = {'--package', '--exclude', '--bin', '--test', '--jobs', '--features', '--color'}
    for arg in before[1:]:
        if not arg.startswith('-') or arg in flags or arg in ('-j', '-p', '-F'):
            continue
        if arg.startswith('--') and arg.split('=', 1)[0] in options:
            continue
        raise SystemExit(f'Unsupported option {arg.split("=")[0]}. Run (cd src-tauri && cargo {shlex.join(args)}) instead.')
    if not before or before[0] not in ('build', 'test'):
        raise SystemExit('Use scripts/cargo.sh build or scripts/cargo.sh test. For other commands run cargo in src-tauri.')
    return '--no-fail-fast' in before


def custom_env(env):
    for key in env:
        if key in ('RUSTC_WRAPPER', 'RUSTC_WORKSPACE_WRAPPER', 'CARGO_BUILD_RUSTC_WRAPPER',
                   'CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER', 'CARGO_BUILD_TARGET', 'CARGO_BUILD_BUILD_DIR') or (
                key.startswith('CARGO_TARGET_') and key.endswith('_RUNNER')):
            return key


def preview_inputs():
    return runpy.run_path(str(Path(__file__).with_name('engine-state.py')))


def plain_reason(root, target):
    # Cargo merges configuration from the working directory's ancestors and CARGO_HOME.
    # Never install our runner over someone's sccache or custom test runner.
    if key := custom_env(os.environ):
        return f'{key} is set'
    # The preview hashes even ignored inputs. Don't omit one from its build or copy
    # private files into the shared tree. Ordinary Cargo can read them in place.
    if 'CODEALONG_PREVIEW_STATE' in os.environ and subprocess.check_output(
            ['git', 'ls-files', '-z', '--others', '--ignored', '--exclude-standard',
             '--', *preview_inputs()['INPUTS']], cwd=root):
        return 'the preview has Git-ignored engine inputs'
    if ' ' in sys.executable:
        return 'the Python interpreter path has spaces'
    try:
        import tomllib
    except ImportError:
        return 'reading Cargo configuration needs Python 3.11 or later'
    package = root / 'src-tauri'
    cargo_home = package / os.environ.get('CARGO_HOME', str(Path.home() / '.cargo'))
    dirs = {cargo_home, *(p / '.cargo' for p in (package, *package.parents, target, *target.parents))}
    for directory in dirs:
        for name in ('config', 'config.toml'):
            path = directory / name
            if not path.is_file():
                continue
            try:
                config = tomllib.loads(path.read_text())
            except (OSError, ValueError):
                return f'could not check {path}'
            build = config.get('build', {})
            if any(k in build for k in ('rustc-wrapper', 'rustc-workspace-wrapper', 'target', 'build-dir')):
                return f'a custom compiler wrapper or target is configured in {path}'
            if any('runner' in t for t in config.get('target', {}).values()):
                return f'a custom test runner is configured in {path}'
            if 'include' in config or custom_env(config.get('env', {})):
                return f'additional Cargo configuration in {path}'


def main(args):
    keep_going = check_args(args)
    target = Path(os.environ.get('CARGO_TARGET_DIR') or subprocess.check_output(
        ['scripts/target-dir.sh'], text=True).strip()).resolve()
    if reason := plain_reason(ROOT, target):
        print(f'Using plain cargo in src-tauri because {reason}.', file=sys.stderr, flush=True)
        os.chdir(ROOT / 'src-tauri')
        os.execvp('cargo', ['cargo', *args])
    os.environ['CARGO_TARGET_DIR'] = str(target)
    home = target / '.cargo-debug'
    runs = home / 'runs'
    if home.is_symlink() or runs.is_symlink():
        raise SystemExit('Cannot use a linked build folder. Run cargo in src-tauri instead.')
    home.mkdir(parents=True, exist_ok=True, mode=0o700)
    runs.mkdir(exist_ok=True, mode=0o700)
    # Take the mirror lock before creating a run. No other wrapper can sweep it before
    # its owner lock is held. Only the private run survives into test execution.
    with (home / 'lock').open('a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        sweep(runs)
        run = Path(tempfile.mkdtemp(prefix='run-', dir=runs))
        with own(run) as owner:
            try:
                result = run_cargo(args, home, run, lock, owner)
                lock.close()
                return result or tests(run, keep_going, owner)
            finally:
                shutil.rmtree(run)


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
