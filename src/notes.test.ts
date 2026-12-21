// Checks on the repo's notes and release-bundle files that used to live in Rust tests. Keeping
// them here lets edits to CLAUDE.md, AGENTS.md, LICENSE, NOTICE, THIRD_PARTY_NOTICES.md and
// .claude/rules/* run under `ui` in seconds instead of rebuilding the engine on macOS and Linux.
// @ts-expect-error no @types/node
import { execFileSync } from 'node:child_process';
// @ts-expect-error no @types/node
import { existsSync, readdirSync, readFileSync } from 'node:fs';
// @ts-expect-error no @types/node
import { dirname, matchesGlob, resolve } from 'node:path';
// @ts-expect-error no @types/node
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const repo: string = fileURLToPath(new URL('..', import.meta.url));

/** Tracked repository files (POSIX slash-separated), excluding untracked worktrees and build dirs. */
function trackedFiles(): string[] {
  const out: string = execFileSync('git', ['ls-files'], { cwd: repo, encoding: 'utf8' });
  return out.trim().split('\n').filter(Boolean);
}

/** How many commands in a note run `cargo test` or `cargo build` themselves: one that starts a
 *  line, as in a fenced block, opens a code span, follows `&&` or follows a variable set for it.
 *  Words about cargo aren't commands. */
function plainCargo(text: string): number {
  return text.match(/(?:^[ \t]*(?:\$ )?|`|&& |\b[A-Z_]+=\S+ )cargo\s+(?:test|build)\b/gm)?.length ?? 0;
}

/** Frontmatter `paths:` entries declared at the top of a `.claude/rules/*.md` file. */
function ruleGlobs(text: string): string[] {
  const match = text.match(/^---\npaths:\n([\s\S]*?)\n---/);
  if (!match) return [];
  return [...match[1].matchAll(/^\s*-\s*"([^"]+)"/gm)].map((m) => m[1]);
}

describe('the notes every session reads and the files the bundle copies', () => {
  it('keeps CLAUDE.md within Codex’s 32 KiB limit and lists every .claude/rules/ file', () => {
    // CLAUDE.md is loaded into every session in this repo, and Codex reads only its first 32 KiB
    // (AGENTS.md is a link to it, cut at `project_doc_max_bytes`). What one area needs goes beside
    // its code, or in that area's file in .claude/rules/, which loads when a session reads a file
    // its `paths` name, and which CLAUDE.md lists.
    const notes: string = readFileSync(resolve(repo, 'CLAUDE.md'), 'utf8');
    const bytes = new TextEncoder().encode(notes).length;
    expect(bytes, `CLAUDE.md is ${bytes} bytes, over the 32 KiB Codex reads: move what only one area needs into its .claude/rules/ file`).toBeLessThanOrEqual(32 * 1024);
    expect(notes, "CLAUDE.md doesn't say where the snapshot modes are listed").toContain('`.claude/rules/snapshot.md`');
    const rulesDir = resolve(repo, '.claude/rules');
    const entries: string[] = readdirSync(rulesDir).filter((name: string) => name.endsWith('.md'));
    expect(entries.length, `no rules files in ${rulesDir}`).toBeGreaterThan(0);
    const tracked = trackedFiles();
    const dead: string[] = [];
    const byRule = new Map<string, string[]>();
    for (const name of entries) {
      expect(notes, `CLAUDE.md's *Where facts live* doesn't list .claude/rules/${name}`).toContain(`\`${name}\``);
      const text: string = readFileSync(resolve(rulesDir, name), 'utf8');
      expect(text.startsWith('---\npaths:\n'), `.claude/rules/${name} doesn't start with the \`paths\` it loads for`).toBe(true);
      const globs = ruleGlobs(text);
      expect(globs.length, `.claude/rules/${name} has no path globs in frontmatter`).toBeGreaterThan(0);
      byRule.set(name, globs);
      for (const glob of globs) {
        if (!tracked.some((file) => matchesGlob(file, glob))) dead.push(`.claude/rules/${name}: ${glob}`);
      }
    }
    expect(dead, `dead path globs in .claude/rules/ (update them after moving files):\n${dead.join('\n')}`).toEqual([]);
    // Verify that split-crate files match their expected rule files.
    const rulesFor = (file: string) => [...byRule.entries()].filter(([, globs]) => globs.some((g) => matchesGlob(file, g))).map(([name]) => name);
    expect(rulesFor('src-tauri/crates/engine/src/cursor/mod.rs')).toContain('cursor.md');
    expect(rulesFor('src-tauri/crates/engine/src/claude/transcript.rs')).toContain('claude-transcript.md');
    expect(rulesFor('src-tauri/crates/engine/src/claude/pending.rs')).toContain('claude-asks.md');
    expect(rulesFor('src-tauri/crates/engine/src/claude/reader.rs')).toEqual(
      expect.arrayContaining(['claude-code.md', 'claude-transcript.md']),
    );
    expect(rulesFor('src-tauri/crates/sys/src/os/pty/windows.rs')).toContain('microsoft-windows.md');
    expect(rulesFor('src-tauri/crates/sys/src/os/pty/posix.rs')).toContain('linux.md');
    expect(rulesFor('src-tauri/src/app_commands.rs')).toContain('tauri.md');
    // .claude/rules/claude-code.md: every new file under claude/ belongs to its subject's paths.
    const uncoveredClaude = tracked
      .filter((file) => file.startsWith('src-tauri/crates/engine/src/claude/') && file.endsWith('.rs'))
      .filter((file) => rulesFor(file).length === 0);
    expect(
      uncoveredClaude,
      `files under claude/ not matched by any .claude/rules/*.md paths (add each to its subject's rules file per claude-code.md):\n${uncoveredClaude.join('\n')}`,
    ).toEqual([]);
  });

  it('sends debug builds and tests through scripts/cargo.sh, not plain cargo', () => {
    // Every worktree builds into one folder, and rustc starts a crate over when it's compiled
    // from another folder than the last time. scripts/cargo.sh compiles them all from one, so a
    // build picks up where the last one left off; a plain `cargo test` from a worktree makes the
    // next build compile the workspace's crates again. A note that has a session run plain cargo
    // costs the others that, so the ones left here say what plain cargo is, not to run it: CI's
    // step, a release build not to make, what was run in the Linux VM. The list only goes down.
    const allowed: Record<string, number> = { 'CLAUDE.md': 1, 'docs/development.md': 4, '.claude/rules/linux.md': 1 };
    expect(plainCargo('`cargo test peers`, `(cd src-tauri && cargo build)`, `CODEALONG_WRITE_FIXTURES=1 cargo test`, `cargo\n  test x`')).toBe(4);
    expect(plainCargo('```bash\ncargo test --lib\n  cargo build -p codealong-sys\n$ cargo test\n```')).toBe(3);
    expect(plainCargo('`scripts/cargo.sh test --lib`, a cargo test fails, `cargo metadata`, # cargo test in it\nscripts/cargo.sh test\ncargo metadata')).toBe(0);
    const rules: string[] = readdirSync(resolve(repo, '.claude/rules')).filter((name: string) => name.endsWith('.md')).map((name: string) => `.claude/rules/${name}`);
    const found: Record<string, number> = {};
    for (const file of ['CLAUDE.md', 'docs/development.md', ...rules]) {
      const hits = plainCargo(readFileSync(resolve(repo, file), 'utf8'));
      if (hits) found[file] = hits;
    }
    expect(found, 'A note tells sessions to run plain cargo: write `scripts/cargo.sh test …` or `scripts/cargo.sh build …`, from the repo root (docs/development.md, *Sharing debug builds between Mac worktrees*). If you took one out, lower its count.').toEqual(allowed);
  });

  it('has every file tauri.conf.json lists under bundle.resources and THIRD_PARTY_NOTICES.md', () => {
    const conf = JSON.parse(readFileSync(resolve(repo, 'src-tauri/tauri.conf.json'), 'utf8')) as { bundle?: { resources?: Record<string, string> } };
    const resources = Object.keys(conf.bundle?.resources ?? {});
    expect(resources.length).toBeGreaterThan(0);
    for (const rel of resources) {
      const target = resolve(repo, 'src-tauri', rel);
      expect(existsSync(target), `tauri.conf.json resource ${rel} is missing at ${target}`).toBe(true);
    }
    expect(existsSync(resolve(repo, 'THIRD_PARTY_NOTICES.md')), 'THIRD_PARTY_NOTICES.md is missing (scripts/licenses.sh bundles it into every release)').toBe(true);
  });

  it('declares MITNC-1.0 consistently across LICENSE, npm, Cargo and plugin manifests', () => {
    const licenseText: string = readFileSync(resolve(repo, 'LICENSE'), 'utf8');
    expect(licenseText).toContain('MIT + NO CLAUDE License (MITNC-1.0)');
    expect(licenseText).toContain('SPDX-License-Identifier: LicenseRef-MITNC-1.0');

    const pkg = JSON.parse(readFileSync(resolve(repo, 'package.json'), 'utf8')) as { license?: string };
    const lock = JSON.parse(readFileSync(resolve(repo, 'package-lock.json'), 'utf8')) as { packages?: Record<string, { license?: string }> };
    expect(pkg.license).toBe('SEE LICENSE IN LICENSE');
    expect(lock.packages?.['']?.license).toBe('SEE LICENSE IN LICENSE');

    const plugin = JSON.parse(readFileSync(resolve(repo, 'plugin/.claude-plugin/plugin.json'), 'utf8')) as { license?: string };
    const market = JSON.parse(readFileSync(resolve(repo, '.claude-plugin/marketplace.json'), 'utf8')) as { plugins?: { license?: string }[] };
    const tauri = JSON.parse(readFileSync(resolve(repo, 'src-tauri/tauri.conf.json'), 'utf8')) as { bundle?: { license?: string } };
    expect(plugin.license).toBe('LicenseRef-MITNC-1.0');
    expect(market.plugins?.map((p) => p.license)).toEqual(['LicenseRef-MITNC-1.0']);
    expect(tauri.bundle?.license).toBe('LicenseRef-MITNC-1.0');

    const rootLicense = resolve(repo, 'LICENSE');
    const cargoManifests = trackedFiles().filter((file) => /^src-tauri\/(?:.*\/)?Cargo\.toml$/.test(file));
    expect(cargoManifests.length).toBeGreaterThan(0);
    for (const file of cargoManifests) {
      const text: string = readFileSync(resolve(repo, file), 'utf8');
      const section = text.match(/\[package\][\s\S]*?(?=\n\[|$)/)?.[0] ?? '';
      expect(section, `${file} should use license-file, not license`).not.toMatch(/^license\s*=/m);
      const licenseFile = section.match(/^license-file\s*=\s*"([^"]+)"/m)?.[1];
      expect(licenseFile, `${file} is missing license-file`).toBeTruthy();
      expect(resolve(repo, dirname(file), licenseFile!), `${file} license-file should resolve to root LICENSE`).toBe(rootLicense);
    }
  });
});
