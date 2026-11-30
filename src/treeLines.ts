// The thread that joins a family of rows in Sessions (SessionsView.tsx `family`): a session at
// the head, and under it, each as far in as it is deep, the rows listed under it (its helpers, the
// sessions it started, its pending starts and side conversations), each of those with its own.
// A thread runs down the middle of each level's status column from a row to the last of the rows
// right under it, and turns into each of them; LaneRow.tsx `TreeLines` draws what this says.

/** What a row draws of the thread in its status column: how far in it is (0 at the head), the
 *  levels whose thread goes on past it to a row further down, and whether the row after it is one
 *  of its own. Each row also turns in from the level above its own (`depth - 1`), when it has one. */
export interface TreeLine {
  depth: number;
  past: number[];
  opens: boolean;
}

/** The thread for rows `depths` deep, in the order they're listed. */
export function treeLines(depths: readonly number[]): TreeLine[] {
  return depths.map((depth, i) => {
    const past: number[] = [];
    for (let level = 0; level < depth; level++) {
      // A level's thread goes on past this row when, of the rows after it, the first that isn't
      // further in than a level below it is a level below it: one more row under the same session.
      const next = depths.slice(i + 1).find((d) => d <= level + 1);
      if (next === level + 1) past.push(level);
    }
    return { depth, past, opens: (depths[i + 1] ?? 0) > depth };
  });
}
