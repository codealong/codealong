import { describe, expect, it } from 'vitest';
import type { TranscriptItem } from './types';
import { feetOf, foldTurns, formatWorked, itemKey, rowKey, rowsOf, summarizeTools, turnFoldLabel, turnMatchesFind, type ToolCall } from './turnFolds';

let at = 0;
const step = (kind: TranscriptItem['kind'], more: Partial<TranscriptItem> = {}): TranscriptItem => ({ at: 0, kind, text: kind, failed: false, cursor: ++at, n: 0, ...more });
const call = (id: string, text = 'Bash · `ls`', more: Partial<TranscriptItem> = {}) => step('tool', { id, text, ...more });
const tc = (text: string, more: Partial<TranscriptItem> = {}, res?: Partial<TranscriptItem>): ToolCall => ({
  item: call(`c${++at}`, text, more),
  result: res ? step('result', res) : undefined,
});

describe('summarizeTools', () => {
  it('summarizes homogeneous and mixed tool runs in priority order', () => {
    expect(summarizeTools([tc('Bash · `ls`'), tc('Bash · `pwd`')])).toBe('Ran 2 commands');
    expect(summarizeTools([tc('Skill · `review`'), tc('Bash · `ls`'), tc('Bash · `git status`')])).toBe('Used a skill and ran 2 commands');
    expect(
      summarizeTools([
        tc('Read · `a.ts`', { file: '/r/a.ts' }),
        tc('Read · `a.ts`', { file: '/r/a.ts' }),
        tc('Edit · `b.ts`', { file: '/r/b.ts' }),
        tc('Edit · `c.ts`', { file: '/r/c.ts' }),
        tc('Bash · `npm test`'),
      ]),
    ).toBe('Edited 2 files, ran 1 command and 2 other actions');
  });

  it('counts as subagents only the calls that run one, not the ones that keep a task list or stop background work', () => {
    expect(summarizeTools([tc('Agent · Scope the build paths'), tc('Task · Read the docs'), tc('Subagent · Look around'), tc('Bash · `ls`')])).toBe('Ran 3 subagents and ran 1 command');
    expect(summarizeTools([tc('Bash · `ls`'), tc('Bash · `pwd`'), tc('TaskStop')])).toBe('Ran 2 commands and 1 tool call');
    expect(summarizeTools([tc('TaskCreate'), tc('TaskUpdate'), tc('ListAgents')])).toBe('3 tool calls');
  });

  it('notes failed calls at the end', () => {
    expect(summarizeTools([tc('Bash · `npm test`', {}, { failed: true }), tc('Bash · `git status`')])).toBe('Ran 2 commands · 1 failed');
  });
});

describe('rowsOf', () => {
  it('folds replies a safety filter blocked in a row into one line, with the model it was switched to', () => {
    const blocked = (more = {}) => step('note', { blocked: { by: 'Anthropic', ...more } });
    const rows = rowsOf([step('you'), blocked(), blocked({ switchedTo: 'claude-opus-4-8' }), step('agent'), blocked(), step('note')]);
    expect(rows.map((r) => (r.kind === 'item' ? [r.item.kind, r.times, r.item.blocked?.switchedTo] : r.kind))).toEqual([
      ['you', undefined, undefined],
      ['note', 2, 'claude-opus-4-8'],
      ['agent', undefined, undefined],
      ['note', undefined, undefined],
      ['note', undefined, undefined],
    ]);
  });
});

describe('formatWorked', () => {
  it('formats short and long turn durations concisely', () => {
    expect(formatWorked(500)).toBeNull();
    expect(formatWorked(12_000)).toBe('12s');
    expect(formatWorked(125_000)).toBe('2m');
    expect(formatWorked(3_900_000)).toBe('1h 5m');
    expect(formatWorked(3_600_000)).toBe('1h');
  });
});

describe('rowsOf in compact vs detailed modes', () => {
  it('folds runs of 2+ in compact mode, with the failed calls the agent went on from', () => {
    const items = [
      call('a', 'Bash · `ls`'),
      call('b', 'Bash · `pwd`'),
      call('c', 'Bash · `bad`'),
      step('result', { id: 'c', failed: true, output: 'err' }),
      call('d', 'Read · `a.ts`'),
    ];
    const compact = rowsOf(items, 'compact');
    expect(compact.map((r) => r.kind)).toEqual(['tools']);
    expect(compact[0].kind === 'tools' && compact[0].calls.length).toBe(4);

    // Where nothing came after it, it's on a line of its own: a turn that stopped there, or one
    // under way that hasn't gone on yet. Your next prompt isn't the agent going on.
    const kinds = (its: TranscriptItem[]) => rowsOf(its, 'compact').map((r) => r.kind);
    expect(kinds(items.slice(0, 4))).toEqual(['tools', 'item']);
    expect(kinds([...items.slice(0, 4), step('you')])).toEqual(['tools', 'item', 'item']);
    expect(kinds([...items.slice(0, 4), step('agent')])).toEqual(['tools', 'item']);
    // Of two run together, the first that failed isn't gone on from by the second.
    const together = [call('a'), call('b'), step('result', { id: 'a', failed: true }), step('result', { id: 'b' })];
    expect(kinds(together)).toEqual(['item', 'item']);
    expect(kinds([...together, step('agent')])).toEqual(['tools', 'item']);
    // Zen shows no other call, so it shows each one that failed.
    expect(rowsOf(items, 'zen').map((r) => r.kind)).toEqual(['tools', 'item', 'item']);

    const detailed = rowsOf(items, 'detailed');
    expect(detailed.map((r) => r.kind)).toEqual(['tools']);
    expect(detailed[0].kind === 'tools' && detailed[0].calls.length).toBe(4);
  });
});

describe('foldTurns', () => {
  const MIN = 60_000;

  it('collapses a completed turn’s tools and intermediate replies into one fold above the final reply', () => {
    const items = [
      step('you', { at: 1 * MIN, text: 'Streamline my workflow' }),
      call('a', 'Skill · `codealong`', { at: 1 * MIN + 5_000 }),
      call('b', 'Bash · `python3 -c`', { at: 1 * MIN + 10_000 }),
      step('agent', { at: 2 * MIN, text: 'Reading your sessions now.' }),
      call('c', 'Bash · `sed -n`', { at: 2 * MIN + 10_000 }),
      call('d', 'Bash · `git log`', { at: 2 * MIN + 20_000 }),
      step('agent', { at: 3 * MIN, text: 'Here are the numbers.' }),
    ];
    const rows = foldTurns(rowsOf(items, 'folded'), { mode: 'folded', active: false });
    expect(rows.map((r) => r.kind)).toEqual(['item', 'turn', 'item']);
    const fold = rows[1];
    expect(fold.kind).toBe('turn');
    if (fold.kind === 'turn') {
      expect(fold.hidden).toBe(false);
      expect(fold.calls).toBe(4);
      expect(turnFoldLabel(fold)).toBe('Worked for 2m · Used a skill and ran 3 commands');
    }
    expect(rows[2].kind === 'item' && rows[2].item.text).toBe('Here are the numbers.');
  });

  it('leaves active turns unfolded, and folds one whose failed calls the agent went on from', () => {
    const activeItems = [step('you', { at: MIN }), call('a', 'Bash · `ls`'), call('b', 'Bash · `pwd`'), step('agent', { at: 2 * MIN, text: 'Checking…' })];
    const activeRows = foldTurns(rowsOf(activeItems, 'folded'), { mode: 'folded', active: true });
    expect(activeRows.some((r) => r.kind === 'turn')).toBe(false);

    const failedItems = [
      step('you', { at: MIN }),
      call('a', 'Bash · `cargo test`'),
      step('result', { id: 'a', failed: true, output: 'FAILED' }),
      step('agent', { at: 2 * MIN, text: 'Test failed.' }),
    ];
    const failedRows = foldTurns(rowsOf(failedItems, 'folded'), { mode: 'folded', active: false });
    expect(failedRows.map((r) => r.kind)).toEqual(['item', 'turn', 'item']);
    expect(failedRows[1].kind === 'turn' && turnFoldLabel(failedRows[1])).toBe('Worked for 1m · Ran 1 command · 1 failed');

    // One that ended on the failure, without a word after it, has it in view.
    const stopped = foldTurns(rowsOf(failedItems.slice(0, 3), 'folded'), { mode: 'folded', active: false });
    expect(stopped.map((r) => r.kind)).toEqual(['item', 'item']);
  });

  it('keeps an agent’s last words in view over the error that ended its turn', () => {
    const items = [step('you', { at: MIN }), call('a'), step('agent', { at: 2 * MIN, text: 'Sizing is done.' }), call('b'), step('agent', { at: 3 * MIN, text: 'API Error: 529 Overloaded.', failed: true })];
    const rows = foldTurns(rowsOf(items, 'folded'), { mode: 'folded', active: false });
    expect(rows.map((r) => (r.kind === 'item' ? r.item.text : r.kind))).toEqual(['you', 'turn', 'Sizing is done.', 'Bash · `ls`', 'API Error: 529 Overloaded.']);

    // Zen keeps it in view too, with words before it or none.
    const shown = (its: TranscriptItem[]) => foldTurns(rowsOf(its, 'zen'), { mode: 'zen', active: false }).flatMap((r) => (r.kind === 'turn' && r.hidden ? [] : r.kind === 'item' ? [r.item.text] : [r.kind]));
    const [you, tool, words, , error] = items;
    expect(shown(items)).toEqual(['you', 'Sizing is done.', 'API Error: 529 Overloaded.']);
    expect(shown([you, tool, words, error])).toEqual(['you', 'Sizing is done.', 'API Error: 529 Overloaded.']);
    expect(shown([you, tool, error])).toEqual(['you', 'API Error: 529 Overloaded.']);
    expect(shown([you, error])).toEqual(['you', 'API Error: 529 Overloaded.']);
  });

  it('says when under the calls that follow an agent’s last words, not between the two', () => {
    const items = [step('you', { at: MIN }), step('agent', { at: 2 * MIN }), call('a'), call('b'), step('you', { at: 3 * MIN }), step('agent', { at: 4 * MIN })];
    const rows = rowsOf(items, 'folded');
    const footed = new Map([items[0], items[1], items[4], items[5]].map((it) => [itemKey(it), it.at]));
    const feet = feetOf(rows, footed);
    expect(rows.map((r) => feet.get(rowKey(r)))).toEqual([MIN, undefined, 2 * MIN, 3 * MIN, 4 * MIN]);
    // A reply streaming in says when under it, not under the message it goes on from.
    expect(feetOf(rows, footed, itemKey(items[5])).has(itemKey(items[5]))).toBe(false);
  });

  it('keeps artifacts, sent files, and questions outside a turn fold', () => {
    const link = { url: 'https://claude.ai/artifact/1', title: 'Dashboard', note: 'v1' };
    const items = [
      step('you', { at: MIN }),
      call('a', 'Bash · `npm run build`'),
      call('b', 'Artifact · `dash.html`'),
      step('result', { id: 'b', link }),
      call('c', 'Bash · `git status`'),
      step('agent', { at: 2 * MIN, text: 'Published.' }),
    ];
    const rows = foldTurns(rowsOf(items, 'folded'), { mode: 'folded', active: false });
    expect(rows.map((r) => (r.kind === 'item' ? (r.item.id ?? r.item.kind) : r.kind))).toEqual(['you', 'turn', 'b', 'turn', 'agent']);
  });

  it('hides intermediate work in zen mode while keeping failures visible and ⌘F searchable', () => {
    const items = [
      step('you', { at: MIN }),
      call('a', 'Read · `src/lighthouse.ts`'),
      step('agent', { at: MIN + 10_000, text: 'Checking lighthouse.' }),
      call('b', 'Bash · `npm test`'),
      step('result', { id: 'b', failed: true, output: 'boom' }),
      step('agent', { at: 2 * MIN, text: 'Final reply.' }),
    ];
    const rows = foldTurns(rowsOf(items, 'zen'), { mode: 'zen', active: false });
    expect(rows.map((r) => (r.kind === 'item' ? (r.item.id ?? r.item.kind) : r.kind))).toEqual(['you', 'turn', 'b', 'agent']);
    const fold = rows[1];
    expect(fold.kind === 'turn' && fold.hidden).toBe(true);
    if (fold.kind === 'turn') {
      expect(turnMatchesFind(fold.rows, /lighthouse/i)).toBe(true);
      expect(turnMatchesFind(fold.rows, /unrelated/i)).toBe(false);
    }
  });
});
