"""Exercise the shared source folder without building or touching the real target."""
import json
import os
from pathlib import Path
import re
import runpy
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
REPO = HERE.parent
folder = runpy.run_path(str(HERE / 'cargo-folder.py'))


class Mirror(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.addCleanup(os.chdir, Path.cwd())
        os.chdir(tmp.name)
        self.home = Path('mirror')
        self.home.mkdir()
        self.package = Path('src-tauri')
        self.package.mkdir()
        (self.package / 'build.rs').write_bytes(b'build')
        Path('.gitignore').write_text('dist/\n*.log\n')
        subprocess.run(['git', 'init', '-q'], check=True)
        subprocess.run(['git', 'add', '.gitignore', 'src-tauri'], check=True)

    def test_only_changed_bytes_get_new_times(self):
        p = self.package / 'build.rs'
        p.write_bytes(b'staged')
        subprocess.run(['git', 'add', str(p)], check=True)
        p.write_bytes(b'actual')
        q = self.package / 'untracked.rs'
        q.write_bytes(b'new')
        q.chmod(0o755)
        (self.package / 'ignored.log').touch()
        Path('dist').mkdir()
        Path('dist/index.html').write_bytes(b'ui')
        tree = folder['sync'](self.home)
        self.assertEqual((tree / p).read_bytes(), b'actual')
        self.assertFalse((tree / self.package / 'ignored.log').exists())
        self.assertEqual((tree / 'dist/index.html').read_bytes(), b'ui')
        self.assertTrue((tree / q).stat().st_mode & 0o111)
        os.utime(tree / p, (1, 1))
        folder['sync'](self.home)
        self.assertEqual((tree / p).stat().st_mtime, 1)
        p.write_bytes(b'older')
        os.utime(p, (1, 1))
        q.unlink()
        folder['sync'](self.home)
        self.assertEqual((tree / p).read_bytes(), b'older')
        self.assertGreater((tree / p).stat().st_mtime, 1)
        self.assertFalse((tree / q).exists())

    def preview_package(self):
        preview = folder['preview_inputs']()
        for name in preview['INPUTS']:
            path = Path(name)
            if path.suffix:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b'config')
            else:
                path.mkdir()
                (path / 'lib.rs').write_bytes(b'code')
        return preview['engine_state']

    def test_ignored_preview_inputs_stay_in_the_checkout_and_force_plain_cargo(self):
        stamp = self.preview_package()
        root = Path.cwd()
        before = stamp(root)
        ignored = self.package / 'crates/private.log'
        ignored.write_bytes(b'local')
        self.assertNotEqual(before, stamp(root))
        self.assertNotIn(ignored, folder['scan']())
        with patch.dict(os.environ, {'CODEALONG_PREVIEW_STATE': before}, clear=True):
            self.assertIn('Git-ignored', folder['plain_reason'](root, self.home.resolve()))
        # An ignore rule doesn't exclude a tracked file. Hash its actual, unstaged bytes.
        subprocess.run(['git', 'add', '-f', str(ignored)], check=True)
        ignored.write_bytes(b'edited')
        self.assertEqual(stamp(root), stamp(folder['sync'](self.home)))

    def test_preview_stamps_the_sync_even_if_the_caller_changes_back(self):
        stamp = self.preview_package()
        root = Path.cwd()
        requested = stamp(root)
        src = self.package / 'crates/lib.rs'
        src.write_bytes(b'changed while waiting')
        expected = stamp(root)
        cargo = root / 'cargo'
        cargo.write_text('''#!/bin/sh
set -eu
printf code > "$CALLER/src-tauri/crates/lib.rs"
printf %s "$CODEALONG_PREVIEW_STATE" > "$CALLER/stamp"
''')
        cargo.chmod(0o755)
        with patch.dict(os.environ, PATH=str(root) + os.pathsep + os.environ['PATH'],
                        CALLER=str(root), CODEALONG_PREVIEW_STATE=requested):
            with (self.home / 'lock').open('a') as lock, folder['own'](self.home) as owner:
                self.assertEqual(folder['run_cargo'](['build'], self.home.resolve(), None, lock, owner), 0)
        self.assertEqual(stamp(root), requested)
        self.assertEqual(Path('stamp').read_text(), expected)
        self.assertNotEqual(expected, requested)
        self.assertEqual((self.home / 'tree' / src).read_bytes(), b'changed while waiting')

    def test_partial_sync_is_reconciled_and_links_are_rejected(self):
        tree = folder['sync'](self.home)
        (self.home / 'syncing').touch()
        (tree / 'stray').write_text('partial')
        (tree / self.package / 'build.rs').write_bytes(b'partial')
        folder['sync'](self.home)
        self.assertEqual(folder['existing'](tree), folder['scan']())
        (self.package / 'link').symlink_to('build.rs')
        with self.assertRaises(SystemExit):
            folder['sync'](self.home)

    def test_cargo_sh_starts_the_size_check_after_building_even_if_tests_fail(self):
        root = Path.cwd()
        Path('scripts').mkdir()
        Path('scripts/cargo.sh').write_bytes((HERE / 'cargo.sh').read_bytes())
        for name, code in [('uname', 'echo Darwin'), ('python3', 'echo built >&"$EVENTS"; exit "$STATUS"'),
                           ('scripts/prune-target.sh', 'echo "prune $*" >&"$EVENTS"')]:
            Path(name).write_text('#!/bin/bash\n' + code + '\n')
            Path(name).chmod(0o755)
        for args, status, preview in [(['build'], 0, False), (['test'], 101, False), (['build'], 0, True)]:
            # The background check inherits the pipe. EOF says it has finished, without a sleep.
            read, write = os.pipe()
            with os.fdopen(read) as events:
                with os.fdopen(write, 'w'):
                    env = dict(HOME=str(root), PATH=str(root) + os.pathsep + os.environ['PATH'],
                               EVENTS=str(write), STATUS=str(status))
                    if preview:
                        env['CODEALONG_PREVIEW_STATE'] = 'engine.sh prunes after copying'
                    run = subprocess.run(['bash', 'scripts/cargo.sh', *args], env=env, pass_fds=(write,))
                self.assertEqual(run.returncode, status)
                self.assertEqual(events.read().splitlines(), ['built'] if preview else ['built', 'prune --if-over'])

    def test_another_build_cannot_supply_the_copy(self):
        exe = Path('test-exe')
        exe.write_bytes(b'expected')
        (self.home / 'test-exe').write_text(folder['digest'](exe))
        exe.write_bytes(b'another checkout')
        Path('run').mkdir()
        with patch.dict(os.environ, CODEALONG_STAGE='run', CODEALONG_RECEIPTS=str(self.home)):
            with self.assertRaisesRegex(SystemExit, 'replaced'):
                folder['stage']([str(exe)])
        self.assertFalse(Path('run/tests').exists())

    def test_an_active_owner_keeps_its_copies_and_abandoned_copies_go(self):
        runs = self.home / 'runs'
        active = runs / 'run-one'
        active.mkdir(parents=True)
        (active / 'test').write_bytes(b'private')
        dead = runs / 'run-two'
        dead.mkdir()
        (dead / 'test').write_bytes(b'obsolete')
        other = runs / 'unrelated'
        other.mkdir()
        with folder['own'](active):
            folder['sweep'](runs)
            self.assertTrue((active / 'test').exists())
            self.assertFalse(dead.exists())
        folder['sweep'](runs)
        self.assertFalse(active.exists())
        self.assertTrue(other.exists())

    def test_unsupported_options_explain_the_alternative_and_test_flags_pass_through(self):
        for arg in ['--profile=dev', '--profile', '--target', '--target-dir=here', '--doc',
                    '-rv', '-j2', '--manifest-path', '--config', '-melsewhere']:
            with self.subTest(arg=arg), self.assertRaisesRegex(SystemExit, 'cd src-tauri && cargo'):
                folder['check_args'](['test', arg])
        for arg in ['--release', '-r']:
            with self.assertRaisesRegex(SystemExit, 'scripts/relaunch.sh'):
                folder['check_args'](['build', arg])
        self.assertFalse(folder['check_args'](['test', '--lib', '-p', 'codealong-sys', 'filter',
                                              '--', '--no-fail-fast', '--exact', '--doc']))
        self.assertTrue(folder['check_args'](['test', '--locked', '--no-fail-fast', '--', '--nocapture']))

    def test_only_test_may_link_the_binaries_that_need_receipts(self):
        for option in ['--tests', '--test', '--test=one', '--all-targets']:
            with self.assertRaisesRegex(SystemExit, 'test --no-run'):
                folder['check_args'](['build', option])
            self.assertFalse(folder['check_args'](['test', '--no-run', option]))

    def test_the_mirror_cannot_update_the_callers_lockfile_for_itself(self):
        for command in ['build', 'test']:
            self.assertEqual(folder['locked_args']([command, '--lib']), [command, '--locked', '--lib'])
            for lock in ['--locked', '--frozen']:
                args = [command, lock, '--lib']
                self.assertEqual(folder['locked_args'](args), args)
        self.assertEqual(folder['locked_args'](['test', '--', '--locked']), ['test', '--locked', '--', '--locked'])

    def test_configured_wrappers_and_runners_get_plain_cargo_in_the_caller(self):
        # Exercise the actual exec, including argument boundaries. No cargo or rustc needed.
        tmp = Path.cwd()
        cargo = tmp / 'cargo'
        cargo.write_text('#!/bin/sh\npwd\nprintf "%s\\n" "$@"\n')
        cargo.chmod(0o755)
        config = tmp / 'user'
        config.mkdir()
        env = dict(PATH=str(tmp) + os.pathsep + os.environ['PATH'], CARGO_HOME=str(config),
                   CARGO_TARGET_DIR=str(tmp / 'target'))
        for key, value in [('RUSTC_WRAPPER', 'sccache'), ('CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER', 'a'),
                           ('CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER', 'runner'),
                           ('user/config.toml', '[build]\nrustc-wrapper = "sccache"'),
                           ('user/config', '[target."cfg(unix)"]\nrunner = ["a", "b"]'),
                           ('src-tauri/.cargo/config.toml', 'target.x86_64-apple-darwin.runner = "a"')]:
            with self.subTest(key=key):
                run_env = env.copy()
                if '/' in key:
                    Path(key).parent.mkdir(exist_ok=True)
                    Path(key).write_text(value)
                else:
                    run_env[key] = value
                result = subprocess.run([sys.executable, '-I', str(HERE / 'cargo-folder.py'),
                                         'test', '--lib', '--', 'two words'], env=run_env,
                                        text=True, capture_output=True)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn('Using plain cargo', result.stderr)
                self.assertEqual(result.stdout.splitlines(), [str(tmp / 'src-tauri'), 'test', '--lib', '--', 'two words'])
                self.assertFalse((tmp / 'target/.cargo-debug').exists())
                if '/' in key:
                    Path(key).unlink()

    @unittest.skipIf(sys.version_info < (3, 11) or ' ' in sys.executable,
                     'the shared build needs Python 3.11 and an interpreter path without spaces')
    def test_configuring_sccache_switches_the_preview_back_to_the_caller(self):
        stamp = self.preview_package()
        root = Path.cwd()
        # Report what Cargo gets before and after configuring sccache without requiring
        # either tool. The shared path is the one install.rs must reject.
        cargo = root / 'cargo'
        cargo.write_text('#!/bin/sh\npwd\nprintf "%s\\n" "$CODEALONG_PREVIEW_STATE" "$@"\n')
        cargo.chmod(0o755)
        home = root / 'user'
        home.mkdir()
        target = root / 'target'
        env = dict(PATH=str(root) + os.pathsep + os.environ['PATH'], CARGO_HOME=str(home),
                   CARGO_TARGET_DIR=str(target), CODEALONG_PREVIEW_STATE='caller')
        args = ['build', '--quiet', '-p', 'codealong-engine', '--bin', 'codealong-engine']

        def build():
            result = subprocess.run([sys.executable, '-I', str(HERE / 'cargo-folder.py'), *args],
                                    env=env, text=True, capture_output=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            return result

        shared = build()
        self.assertEqual(shared.stdout.splitlines(), [str(target / '.cargo-debug/tree/src-tauri'),
                                                      stamp(root), 'build', '--locked', *args[1:]], shared.stderr)
        (home / 'config.toml').write_text('[build]\nrustc-wrapper = "sccache"\n')
        plain = build()
        self.assertIn('Using plain cargo', plain.stderr)
        self.assertIn(str(home / 'config.toml'), plain.stderr)
        self.assertEqual(plain.stdout.splitlines(), [str(root / self.package), 'caller', *args])

    def test_the_private_test_gets_its_caller_and_original_arguments(self):
        tree = self.home.resolve() / 'tree'
        run = self.home.resolve() / 'run'
        run.mkdir()
        package = Path('src-tauri/crates/sys')
        package.mkdir(parents=True)
        (tree / package).mkdir(parents=True)
        exe = self.home.resolve() / 'exe'
        exe.write_text('#!/bin/sh\npwd > result\nprintf "%s\\n" "$CARGO_MANIFEST_DIR" "$CARGO_MANIFEST_PATH" "$CARGO_PKG_NAME" "$@" >> result\n')
        exe.chmod(0o755)
        receipts = self.home.resolve() / 'receipts'
        receipts.mkdir()
        (receipts / exe.name).write_text(folder['digest'](exe))
        caller = Path.cwd()
        run_tests = runpy.run_path(str(HERE / 'cargo-folder.py'))['tests']
        os.chdir(tree / package)
        with patch.dict(os.environ, CODEALONG_CHECKOUT=str(tree), CODEALONG_STAGE=str(run),
                        CODEALONG_RECEIPTS=str(receipts), CARGO_PKG_NAME='codealong-sys',
                        CARGO_MANIFEST_DIR=str(Path.cwd()), CARGO_REGISTRIES_EXAMPLE_TOKEN='private-token'):
            runpy.run_path(str(HERE / 'cargo-folder.py'))['stage']([str(exe), 'two words', '--exact'])
        os.chdir(caller)
        self.assertNotIn('private-token', (run / 'tests').read_text())
        exe.write_text('#!/bin/sh\nexit 1\n')
        with folder['own'](run) as owner:
            self.assertEqual(run_tests(run, False, owner), 0)
        expected = str(caller / package)
        self.assertEqual((package / 'result').read_text().splitlines(),
                         [expected, expected, expected + '/Cargo.toml', 'codealong-sys', 'two words', '--exact'])
        self.assertFalse((tree / package / 'result').exists())

    def test_external_inputs_are_mirrored(self):
        os.chdir(REPO)
        names = set(folder['scan']())
        for p in names:
            if p.suffix == '.rs':
                for path in re.findall(r'(?:\binclude(?:_str|_bytes)?\s*!\s*\(|#\s*\[\s*path\s*=)\s*"([^"]+)"', p.read_text()):
                    self.assertIn((p.parent / path).resolve().relative_to(REPO), names, str(p))
        for config in self.package.glob('tauri*.conf.json'):
            for path in json.loads(config.read_bytes()).get('bundle', {}).get('resources', {}):
                src = (self.package / path).resolve().relative_to(REPO)
                self.assertTrue(any(p == src or src in p.parents for p in names), path)


if __name__ == '__main__':
    unittest.main()
