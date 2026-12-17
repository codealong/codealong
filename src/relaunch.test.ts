// scripts/relaunch.sh's last line names the commit the app it opened was built from, which agents
// report to the user. HEAD isn't that commit by then: the script ends by catching the main checkout
// up to origin/main (catch-up-main.sh), and in the main checkout another session's catch-up can
// move it during the build. On 2026-12-02 it said "Relaunched Codealong Dev from 7b267966 (2
// commits behind origin/main)" of an app built from 192e6dce, as two commits had landed during the
// build. Running the script builds and swaps the app, so this reads it. It's here rather than
// beside the script so that typecheck and lint read it, as land.test.ts is.
// The project has no types for node (the tests are the only code that runs there).
// @ts-expect-error no @types/node
import { spawnSync } from 'node:child_process';
// @ts-expect-error no @types/node
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, statSync, utimesSync, writeFileSync } from 'node:fs';
// @ts-expect-error no @types/node
import { tmpdir } from 'node:os';
// @ts-expect-error no @types/node
import { basename, join } from 'node:path';
// @ts-expect-error no @types/node
import { fileURLToPath } from 'node:url';
import { expect, test } from 'vitest';

const lines: string[] = readFileSync(fileURLToPath(new URL('../scripts/relaunch.sh', import.meta.url)), 'utf8').split('\n');
const folderScript: string = fileURLToPath(new URL('../scripts/relaunch-folder.sh', import.meta.url));
// @ts-expect-error no @types/node
const env: Record<string, string | undefined> = process.env;
const code = (l: string) => l.replace(/^\s*#.*$/, '');
const readsHead = (l: string) => /\bHEAD\b/.test(code(l));

test('once the build has started, the script names the commit it recorded, never HEAD', () => {
  const build = lines.findIndex((l) => /\bnpx tauri build\b/.test(code(l)));
  expect(build).toBeGreaterThan(0);
  expect(lines.slice(build).filter(readsHead)).toEqual([]);
  expect(lines.filter((l) => /echo "Relaunched Codealong Dev from /.test(l))).toEqual(['echo "Relaunched Codealong Dev from $(git rev-parse --short "$from") ($where)"']);
});

test('nothing after a catch-up of the main checkout reads HEAD before the script ends', () => {
  const catchUps = lines.flatMap((l, i) => (code(l).trim() === 'scripts/catch-up-main.sh' ? [i] : []));
  expect(catchUps.length).toBeGreaterThanOrEqual(2);
  for (const at of catchUps) {
    const rest = lines.slice(at + 1);
    const end = rest.findIndex((l) => /^\s*exit\b/.test(l));
    expect(rest.slice(0, end < 0 ? rest.length : end + 1).filter(readsHead)).toEqual([]);
  }
});

test('a held build stands in for a relaunch only when it was built clean', () => {
  // One kept aside with uncommitted changes names the commit they were made on, which it isn't.
  const already = lines.filter((l) => /^elif .*held_app/.test(code(l)));
  expect(already).toHaveLength(1);
  expect(already[0]).toContain('[ "$(held_field clean)" = true ]');
});

test("a clean checkout's commit is built in relaunch's own folder, and uncommitted changes where they are", () => {
  // The folder holds a commit, so only a build that is the commit, with nothing uncommitted, goes there.
  expect(lines.map((l) => code(l).trim())).toContain('clean && built="$from"');
  const ready = lines.filter((l) => /scripts\/relaunch-folder\.sh/.test(code(l)));
  expect(ready).toEqual(['  if [ -n "$built" ] && ! dir="$(scripts/relaunch-folder.sh "$target" "$built")"; then']);
  // Run by its path, so it's executable.
  expect(statSync(folderScript).mode & 0o111).not.toBe(0);
  // The app and its hearing are both built in that folder.
  const made = lines.filter((l) => /\bnpx tauri build\b|scripts\/ear\.sh/.test(code(l)));
  expect(made).toHaveLength(2);
  for (const l of made) expect(l).toContain('cd "$dir" && ');
});

// scripts/relaunch-folder.sh, the folder relaunch.sh builds a clean checkout's commit in, run in a
// repository made for the test, from a worktree of it as a session's is, with a stand-in for npm.
test('relaunch-folder.sh checks the commit out in one hidden folder, writing only what changed, and installs anew only for a new lockfile', () => {
  const root: string = realpathSync(mkdtempSync(join(tmpdir(), 'ca-relaunch-folder-')));
  try {
    const [main, worktree, target, bin, npmLog] = ['main', 'worktree', 'target', 'bin', 'npm.log'].map((f) => join(root, f));
    // Git as on any machine: none of this one's settings, nor a hook's variables naming the
    // repository the test runs from.
    const runEnv: Record<string, string> = { NPM_LOG: npmLog, GIT_CONFIG_GLOBAL: '/dev/null', GIT_CONFIG_SYSTEM: '/dev/null' };
    for (const [k, v] of Object.entries(env)) if (!k.startsWith('GIT_') && v !== undefined) runEnv[k] ??= v;
    Object.assign(runEnv, { PATH: `${bin}:${env.PATH}`, GIT_AUTHOR_NAME: 't', GIT_AUTHOR_EMAIL: 't@example.com', GIT_COMMITTER_NAME: 't', GIT_COMMITTER_EMAIL: 't@example.com' });
    const sh = (cwd: string, command: string, args: string[]): string => {
      const run = spawnSync(command, args, { cwd, env: runEnv, encoding: 'utf8' });
      expect(run.status, `${command} ${args.join(' ')}: ${run.stderr}`).toBe(0);
      return run.stdout;
    };
    const git = (cwd: string, ...args: string[]) => sh(cwd, 'git', args).trim();
    const commit = (files: Record<string, string>) => {
      for (const [f, text] of Object.entries(files)) writeFileSync(join(worktree, f), text);
      git(worktree, 'add', '-A');
      git(worktree, 'commit', '-q', '-m', 'a commit');
      return git(worktree, 'rev-parse', 'HEAD');
    };
    for (const d of [join(main, 'scripts'), target, bin]) mkdirSync(d, { recursive: true });
    copyFileSync(folderScript, join(main, 'scripts', 'relaunch-folder.sh'));
    writeFileSync(join(main, '.gitignore'), 'node_modules/\n');
    writeFileSync(join(bin, 'npm'), '#!/bin/sh\necho "$PWD $*" >>"$NPM_LOG"\nrm -rf node_modules && mkdir node_modules\n');
    chmodSync(join(bin, 'npm'), 0o755);
    git(main, 'init', '-q');
    git(main, 'add', '-A');
    git(main, 'commit', '-q', '-m', 'scripts');
    git(main, 'worktree', 'add', '-q', worktree, '-b', 'topic');
    const ready = (at: string) => sh(worktree, 'bash', ['scripts/relaunch-folder.sh', target, at]);
    const installs = () => (existsSync(npmLog) ? readFileSync(npmLog, 'utf8').trim().split('\n') : []);
    const dir = join(target, '.relaunch');

    const first = commit({ 'package-lock.json': '1', 'a.txt': 'a', 'b.txt': 'b' });
    expect(ready(first)).toBe(`${dir}\n`);
    expect(git(dir, 'rev-parse', 'HEAD')).toBe(first);
    expect(installs()).toEqual([`${dir} ci --no-audit --no-fund`]);
    // Hidden, so Codealong's scan for checkouts never finds it (repos.rs `passed_over`), and no
    // worktree of the repository, which it would show as a lane.
    expect(basename(dir).startsWith('.')).toBe(true);
    expect(git(main, 'worktree', 'list', '--porcelain')).not.toContain(dir);

    // The next commit writes only the file it changed: cargo goes by the others' times. A file
    // the build left that git ignores stays.
    const hourAgo = Date.now() / 1000 - 3600;
    for (const f of ['a.txt', 'b.txt']) utimesSync(join(dir, f), hourAgo, hourAgo);
    writeFileSync(join(dir, 'node_modules', 'built'), '');
    const second = commit({ 'a.txt': 'a2' });
    ready(second);
    expect(git(dir, 'rev-parse', 'HEAD')).toBe(second);
    expect(readFileSync(join(dir, 'a.txt'), 'utf8')).toBe('a2');
    expect(statSync(join(dir, 'a.txt')).mtimeMs / 1000).toBeGreaterThan(hourAgo + 60);
    expect(Math.round(statSync(join(dir, 'b.txt')).mtimeMs / 1000)).toBe(Math.round(hourAgo));
    expect(existsSync(join(dir, 'node_modules', 'built'))).toBe(true);
    expect(installs()).toHaveLength(1);

    // A new lockfile installs again; a tracked file changed in the folder is put back.
    writeFileSync(join(dir, 'b.txt'), 'changed');
    const third = commit({ 'package-lock.json': '2' });
    ready(third);
    expect(readFileSync(join(dir, 'b.txt'), 'utf8')).toBe('b');
    expect(installs()).toHaveLength(2);

    // Under a hook, git's variables name the caller's repository: the checkout is still the
    // folder's, and the caller's HEAD and index stay as they were.
    const gitDir = git(worktree, 'rev-parse', '--absolute-git-dir');
    const caller = { GIT_DIR: gitDir, GIT_WORK_TREE: worktree, GIT_INDEX_FILE: join(gitDir, 'index') };
    const hooked = spawnSync('bash', ['scripts/relaunch-folder.sh', target, second], { cwd: worktree, env: { ...runEnv, ...caller }, encoding: 'utf8' });
    expect(hooked.status, hooked.stderr).toBe(0);
    expect(git(dir, 'rev-parse', 'HEAD')).toBe(second);
    expect(git(worktree, 'rev-parse', '--abbrev-ref', 'HEAD')).toBe('topic');
    expect(git(worktree, 'status', '--porcelain')).toBe('');
    expect(installs()).toHaveLength(3);
    ready(third);
    expect(installs()).toHaveLength(4);

    // A folder reading another repository's objects is made again.
    writeFileSync(join(dir, '.git', 'objects', 'info', 'alternates'), '/nowhere/objects\n');
    expect(ready(third)).toBe(`${dir}\n`);
    expect(git(dir, 'rev-parse', 'HEAD')).toBe(third);
    expect(readFileSync(join(dir, '.git', 'objects', 'info', 'alternates'), 'utf8')).toBe(`${join(main, '.git', 'objects')}\n`);
    expect(installs()).toHaveLength(5);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
