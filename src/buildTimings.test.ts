// What scripts/build-timings.mjs makes of cargo's timing report: CI's engine jobs print it, and a
// change to how the workspace is split into crates is judged by it.
import { expect, test } from 'vitest';
import { buildTimings } from '../scripts/build-timings.mjs';

// A report as cargo 1.99 writes one: the units are a line of JSON in the page's script.
const report = (units: unknown[]) => `<html><script>\nconst UNIT_DATA = ${JSON.stringify(units)};\nconst CONCURRENCY_DATA = [];\n</script></html>`;

const units = [
  { name: 'syn', version: '2.0.1', target: '', start: 0, duration: 20, sections: null },
  { name: 'syn', version: '1.0.9', target: '', start: 0, duration: 10, sections: null },
  // One crate, though three of cargo's units: its build script, the script's run and its library.
  { name: 'tauri', version: '2.13.0', target: ' build-script', start: 1, duration: 4, sections: null },
  { name: 'tauri', version: '2.13.0', target: ' build-script (run)', start: 5, duration: 0.5, sections: null },
  { name: 'tauri', version: '2.13.0', target: '', start: 6, duration: 30.5, sections: null },
  { name: 'codealong-sys', target: ' build-script', start: 1, duration: 0.9, sections: null },
  { name: 'codealong-sys', target: ' build-script (run)', start: 1.9, duration: 0.1, sections: null },
  { name: 'codealong-sys', target: '', start: 2, duration: 1.9, sections: [['frontend', { start: 0, end: 1.3 }], ['codegen', { start: 1.3, end: 1.9 }]] },
  { name: 'codealong-engine', target: '', start: 12, duration: 58.48, sections: [['frontend', { start: 0, end: 42.49 }], ['codegen', { start: 42.49, end: 58.48 }]] },
  { name: 'codealong-engine', target: ' codealong_engine "lib" (test)', start: 12, duration: 98.44, sections: null },
  { name: 'codealong', target: ' codealong_lib "lib" (test)', start: 70, duration: 8.2, sections: null },
  { name: 'codealong-engine', target: ' codealong-engine "bin"', start: 110.5, duration: 2.7, sections: null },
];

test("each of the workspace's crates, the longest first, with its front end where cargo says", () => {
  expect(buildTimings(report(units)).split('\n')).toEqual([
    '| crate | target | seconds | front end | codegen |',
    '|---|---|---:|---:|---:|',
    '| codealong-engine | lib (test) | 98.4 |  |  |',
    '| codealong-engine | lib | 58.5 | 42.5 | 16.0 |',
    '| codealong | lib (test) | 8.2 |  |  |',
    '| codealong-engine | bin | 2.7 |  |  |',
    '| codealong-sys | lib | 1.9 | 1.3 | 0.6 |',
    '',
    'Other crates: 3, 65.0 s between them.',
    // With nothing timing the build, it took as long as its last unit took to end.
    'The build: 1m 53s.',
    '',
  ]);
});

test("the build's time and its largest process, as macOS's time and Linux's say them", () => {
  const macos = '       48.84 real        73.84 user         4.94 sys\n          4264558592  maximum resident set size\n';
  expect(buildTimings(report(units), macos)).toContain('The build: 48.8s; its largest process held 4.0 GB.');
  const linux = '\tElapsed (wall clock) time (h:mm:ss or m:ss): 2:17.34\n\tMaximum resident set size (kbytes): 4194304\n';
  expect(buildTimings(report(units), linux)).toContain('The build: 2m 17s; its largest process held 4.0 GB.');
  expect(buildTimings(report(units), '\tElapsed (wall clock) time (h:mm:ss or m:ss): 1:02:03\n')).toContain('The build: 62m 3s.');
});

test('a report it cannot read is said, and nothing is thrown', () => {
  expect(buildTimings('<html>no data</html>')).toBe("This cargo's timing report isn't one scripts/build-timings.mjs can read.\n");
  expect(buildTimings('const UNIT_DATA = [{"name": ];\n')).toBe("This cargo's timing report isn't one scripts/build-timings.mjs can read.\n");
  expect(buildTimings('')).toBe("This cargo's timing report isn't one scripts/build-timings.mjs can read.\n");
});
