// A PR a team's talk names, shown in PRs: the board's own row, or, where the board has none, in the panel though no row lists it, read from GitHub there
// (ui/NamedPr.tsx).
import { useCallback, useState } from 'react';
import type { Reveal } from './api';
import { boardPr, standIn } from './teamPrs';
import type { PrItem } from './types';
import type { PrRowItem } from './ui/PrsView';

interface Window {
  prs: readonly PrItem[] | undefined;
  prRowOf: (pr: PrItem) => PrRowItem;
  reveal: (r: Reveal) => void;
  /** Shows PRs with the row of that key selected, whether or not the list has it. */
  select: (key: string) => void;
}

export function useNamedPr() {
  const [named, setNamed] = useState<PrRowItem | null>(null);
  /** The rows a selection may be among: the list's, and the one named. */
  const among = useCallback((rows: readonly PrRowItem[]) => (named ? [...rows, named] : rows), [named]);
  const show = ({ prs, prRowOf, reveal, select }: Window) => (project: string, repo: string, number: number) => {
    const pr = boardPr(prs, repo, number);
    if (pr) return reveal({ kind: 'pr', key: pr.key });
    const row = prRowOf(standIn(project, repo, number));
    setNamed(row);
    select(row.key);
  };
  return { among, show };
}
