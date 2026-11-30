import { describe, expect, it } from 'vitest';
import { treeLines } from './treeLines';

/** Each row's thread as text: how far in, the levels going on past it, and `v` when it opens. */
const drawn = (depths: number[]) => treeLines(depths).map((t) => `${t.depth}:${t.past.join(',')}${t.opens ? 'v' : ''}`);

describe('treeLines', () => {
  it('runs one level down from the head to its last row', () => {
    expect(drawn([0, 1, 1, 1])).toEqual(['0:v', '1:0', '1:0', '1:']);
    expect(drawn([0])).toEqual(['0:']);
  });

  it('nests a row under the one it’s listed under, the levels above going on past it to what follows', () => {
    // boss
    // ├ kid
    // │ └ grandkid
    // └ other
    expect(drawn([0, 1, 2, 1])).toEqual(['0:v', '1:0v', '2:0', '1:']);
    // boss
    // └ kid
    //   ├ a
    //   │ └ deep
    //   └ b
    expect(drawn([0, 1, 2, 3, 2])).toEqual(['0:v', '1:v', '2:1v', '3:1', '2:']);
  });

  it('ends a level’s thread at its last row, however deep what’s under that one goes', () => {
    // boss
    // ├ a
    // └ b
    //   └ c
    //     └ d
    expect(drawn([0, 1, 1, 2, 3])).toEqual(['0:v', '1:0', '1:v', '2:v', '3:']);
  });
});
