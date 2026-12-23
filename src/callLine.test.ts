import { describe, expect, it } from 'vitest';
import { callLine, commandOf, phrasesOf, whyFailed } from './callLine';
import { pageHits, shownText } from './threadFind';
import { rowsOf, turnMatchesFind, type ToolCall } from './turnFolds';
import type { TranscriptItem } from './types';

const tool = (text: string, more: Partial<TranscriptItem> = {}): TranscriptItem => ({ at: 0, kind: 'tool', text, failed: false, cursor: 0, n: 0, ...more });
const ran = (input: string, about?: string): TranscriptItem => tool(`Bash · \`${input}\``, { shell: true, input, about });
const read = (name: string) => tool(`Read · \`${name}\``, { file: `/r/src/${name}`, input: `/r/src/${name}` });
const calls = (...items: TranscriptItem[]): ToolCall[] => items.map((item) => ({ item }));

describe('a command on its line', () => {
  it('starts where it does something, past what it only sets up', () => {
    expect(commandOf('cd ~/projects/web && npm test')).toBe('npm test');
    expect(commandOf('pr="/Users/me/files/1/pr-7.diff"; sed -n 1,80p "$pr"')).toBe('sed -n 1,80p "$pr"');
    expect(commandOf('set -euo pipefail\nROOT=$HOME/web\ncd "$ROOT"\ngit status -sb')).toBe('git status -sb');
    expect(commandOf("export CI='1' && npm ci\n  --no-audit")).toBe('npm ci --no-audit');
  });

  it('keeps what does something, and what is all there is', () => {
    // A value that runs a command, a name set for one command, a folder nothing is run in.
    expect(commandOf('sha=$(git rev-parse HEAD); echo $sha')).toBe('sha=$(git rev-parse HEAD); echo $sha');
    expect(commandOf('sha="$(git rev-parse HEAD)"; echo $sha')).toBe('sha="$(git rev-parse HEAD)"; echo $sha');
    expect(commandOf('CI=1 npm test')).toBe('CI=1 npm test');
    expect(commandOf('cd ~/projects/web')).toBe('cd ~/projects/web');
    expect(commandOf('cd web || exit 1')).toBe('cd web || exit 1');
    // The words a script goes over, and a folder that isn't the next line.
    expect(commandOf('set -- a b\nfor f; do echo $f; done')).toBe('set -- a b for f; do echo $f; done');
    expect(commandOf('cd\nls; pwd')).toBe('cd ls; pwd');
  });

  it('says what it is for ahead of it, as its agent said it', () => {
    expect(callLine(ran('cd web && npm test', 'Run the tests'))).toEqual({ words: 'Run the tests', command: 'npm test', wrong: null, code: null, about: true });
    expect(callLine(ran('cd web && npm test'))).toEqual({ words: 'Bash · ', command: 'npm test', wrong: null, code: null, about: false });
    expect(callLine(tool('ToolSearch'))).toEqual({ words: 'ToolSearch', command: null, wrong: null, code: null, about: false });
    // ⌘F reads it as it shows.
    expect(shownText(ran('cd web && npm test', 'Run the tests'))).toBe('Run the tests npm test');
    expect(shownText(ran('cd web && npm test'))).toBe('Bash · npm test');
  });
});

describe('a command that failed', () => {
  const git = { ...ran('git log -n 5', 'Read the latest commits'), id: 'g' };
  const result: TranscriptItem = { ...tool(''), kind: 'result', id: 'g', failed: true, output: 'Exit code 128\nfatal: not a git repository' };

  it('says what went wrong in its command’s place, where its output does', () => {
    expect(callLine(git, result)).toEqual({ words: 'Read the latest commits', command: null, wrong: 'fatal: not a git repository', code: '128', about: true });
    // Nothing in its output says: its command stays, with the code. So does one's with no words.
    expect(callLine(git, { ...result, output: 'Exit code 1\n12 files' })).toEqual({ words: 'Read the latest commits', command: 'git log -n 5', wrong: null, code: '1', about: true });
    expect(callLine(ran('git log -n 5'), result)).toMatchObject({ command: 'git log -n 5', wrong: null, code: '128' });
    // A harness that has the output on the call itself.
    expect(callLine({ ...git, failed: true, output: 'fatal: not a git repository' })).toMatchObject({ wrong: 'fatal: not a git repository', code: null });
  });

  it('is found by ⌘F as it shows, in a fold and on a page further back', () => {
    const [said, command] = [/not a git repository/, /git log/];
    expect(shownText(git, result)).toBe('Read the latest commits fatal: not a git repository');
    expect([said, command].map((p) => pageHits(new RegExp(p, 'g'), [git, result]))).toEqual([1, 0]);
    const fold = rowsOf([git, result, ran('ls', 'List the folder')], 'folded');
    expect(fold.map((r) => r.kind)).toEqual(['tools']);
    expect([said, command].map((p) => turnMatchesFind(fold, p))).toEqual([true, false]);
  });
});

describe('what a run of calls did', () => {
  it('is what each was for, files read one after another as one', () => {
    expect(phrasesOf(calls(ran('ls', 'List the views'), read('a.ts'), read('b.ts'), read('a.ts'), tool('ToolSearch'), read('c.ts'), ran('npm test', 'Run the tests'), ran('npm test', 'Run the tests')))).toEqual(['List the views', 'Read a.ts, b.ts and 1 more', 'Run the tests']);
    expect(phrasesOf(calls(read('a.ts'), tool('Edit · `a.ts`', { file: '/r/a.ts' }), tool('Agent · Scope the build paths')))).toEqual(['Read a.ts', 'Edit a.ts', 'Scope the build paths']);
  });

  it('is nothing where most of its commands say only themselves', () => {
    expect(phrasesOf(calls(ran('ls'), ran('pwd'), read('a.ts')))).toEqual([]);
    expect(phrasesOf(calls(ran('ls', 'List the views'), ran('pwd')))).toEqual(['List the views']);
    expect(phrasesOf(calls(tool('ToolSearch'), tool('TaskStop')))).toEqual([]);
  });
});

describe('why a call failed', () => {
  it('is the line that says what went wrong, and the code', () => {
    expect(whyFailed('Exit code 1\n(eval):1: no matches found: --include=*.ts')).toEqual({ code: '1', line: '(eval):1: no matches found: --include=*.ts' });
    expect(whyFailed('Exit code 128\n\nfatal: not a git repository')).toEqual({ code: '128', line: 'fatal: not a git repository' });
    expect(whyFailed('Traceback (most recent call last):\n  File "x.py", line 1\nKeyError: \'id\'')).toEqual({ code: null, line: "KeyError: 'id'" });
  });

  it('has no line where the output says nothing went wrong', () => {
    expect(whyFailed('Exit code 1\n12 files\nTests: 40 passed, 0 failed')).toEqual({ code: '1', line: null });
    expect(whyFailed(null)).toEqual({ code: null, line: null });
  });
});
