#!/usr/bin/env node
// Says what a cargo build took, from the report `cargo build --timings` (or `cargo test
// --timings`) leaves in <target>/cargo-timings/cargo-timing.html: each of this workspace's own
// crates, how long it compiled and how much of that was the front end, which runs on one core
// however many the machine has, and what every other crate came to. With --time, also what
// /usr/bin/time said of the whole build (`-l` on macOS, `-v` on Linux): how long it took, and the
// most memory any one process held, which for a build is its largest compiler.
//
//   node scripts/build-timings.mjs <cargo-timing.html> [--time <file>]
//
// CI's engine jobs print it into their log and their summary (.github/workflows/ci.yml), so a
// change to how the workspace is split into crates can be judged against the builds before it.
// The report's numbers are a line of JSON cargo writes into the page for its own script, which
// nothing promises to keep: of a report it can't read this says so, and fails nothing.

import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

// The workspace's own crates, by their names (src-tauri/Cargo.toml and the crates under it).
const ours = (name) => name === 'codealong' || name.startsWith('codealong-');

const seconds = (n) => n.toFixed(1);

// A unit's target as cargo's report names it: nothing for a library, ` name "lib" (test)` for its
// tests, `build-script` and `build-script (run)` for a build script and its run.
function targetOf(unit) {
  const target = (unit.target ?? '').trim();
  if (!target) return 'lib';
  const kind = /"(\w+)"( \(test\))?/.exec(target);
  return kind ? `${kind[1]}${kind[2] ?? ''}` : target;
}

// How long the whole build took and the most memory one process held, from /usr/bin/time's
// words: BSD's (`48.84 real`, `4264558592  maximum resident set size`, in bytes) or GNU's
// (`Elapsed (wall clock) time (h:mm:ss or m:ss): 2:17.34`, `Maximum resident set size (kbytes):
// 4012345`).
function timeOf(text) {
  let wall;
  const bsd = /^\s*([\d.]+) real\b/m.exec(text);
  const gnu = /Elapsed \(wall clock\) time[^\n]*?: (?:(\d+):)?(\d+):([\d.]+)/.exec(text);
  if (bsd) wall = Number(bsd[1]);
  else if (gnu) wall = Number(gnu[1] ?? 0) * 3600 + Number(gnu[2]) * 60 + Number(gnu[3]);
  let bytes;
  const bsdMost = /^\s*(\d+)\s+maximum resident set size/m.exec(text);
  const gnuMost = /Maximum resident set size \(kbytes\): (\d+)/.exec(text);
  if (bsdMost) bytes = Number(bsdMost[1]);
  else if (gnuMost) bytes = Number(gnuMost[1]) * 1024;
  return { wall, bytes };
}

const minutes = (s) => (s >= 60 ? `${Math.floor(s / 60)}m ${Math.round(s % 60)}s` : `${seconds(s)}s`);

/** What a cargo timing report says of a build, as lines a log and a job's summary both read. */
export function buildTimings(report, time = '') {
  const data = /const UNIT_DATA = (\[.*?\]);\n/s.exec(report);
  let units;
  try {
    units = JSON.parse(data?.[1] ?? '');
  } catch {
    return "This cargo's timing report isn't one scripts/build-timings.mjs can read.\n";
  }
  const part = (unit, name) => {
    const found = (unit.sections ?? []).find(([n]) => n === name)?.[1];
    return found ? seconds(found.end - found.start) : '';
  };
  // A build script's compile and run take a second between them: they'd only bury the crates.
  const rows = units
    .filter((u) => ours(u.name) && !targetOf(u).startsWith('build-script'))
    .sort((a, b) => b.duration - a.duration)
    .map((u) => `| ${u.name} | ${targetOf(u)} | ${seconds(u.duration)} | ${part(u, 'frontend')} | ${part(u, 'codegen')} |`);
  // A crate with a build script is three of cargo's units (the script, its run, the library), and
  // two versions of one crate are two crates.
  const others = units.filter((u) => !ours(u.name));
  const { wall, bytes } = timeOf(time);
  const took = wall ?? Math.max(0, ...units.map((u) => u.start + u.duration));
  const lines = [
    '| crate | target | seconds | front end | codegen |',
    '|---|---|---:|---:|---:|',
    ...rows,
    '',
    `Other crates: ${new Set(others.map((u) => `${u.name} ${u.version}`)).size}, ${seconds(others.reduce((sum, u) => sum + u.duration, 0))} s between them.`,
    `The build: ${minutes(took)}${bytes ? `; its largest process held ${(bytes / 2 ** 30).toFixed(1)} GB` : ''}.`,
  ];
  return lines.join('\n') + '\n';
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  const at = args.indexOf('--time');
  const timeFile = at >= 0 ? args.splice(at, 2)[1] : undefined;
  const read = (file) => {
    try {
      return readFileSync(file, 'utf8');
    } catch {
      return '';
    }
  };
  process.stdout.write(buildTimings(read(args[0] ?? ''), timeFile ? read(timeFile) : ''));
}
