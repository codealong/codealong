// A PR a team's talk names, shown in PRs: the board's own where GitHub lists it for you, and else a
// stand-in the panel reads the rest of from GitHub (ui/NamedPr.tsx). PRs are listed and discussed as
// GitHub has them: a team neither lists nor comments on them apart from it.

import { prIndex } from './prLinks';
import type { PrItem } from './types';

/** A PR's key as two spellings of one compare: GitHub's names don't go by case. */
export const pullKey = (repo: string, number: number) => `${repo}#${number}`.toLowerCase();

/** What there is to say of a PR by its name alone. It has no times, which tells it apart. */
export function standIn(project: string, repo: string, number: number): PrItem {
  return {
    key: `${repo}#${number}`, repoSlug: repo, repo: repo.split('/').pop() || repo, project, number, title: `${repo} #${number}`,
    url: `https://github.com/${repo}/pull/${number}`, state: 'open', author: null, mine: false, reviewRequested: false, head: '', base: null,
    checks: { passed: 0, failed: 0, pending: 0, skipped: 0, failing: [] }, merge: 'unknown', additions: 0, deletions: 0, changedFiles: 0,
    createdAt: 0, updatedAt: 0, mergedAt: null, closedAt: null, lanes: [], sessions: [],
  };
}

/** Whether a PR is only its name (`standIn`): every other has the time GitHub says. */
export const onlyNamed = (pr: Pick<PrItem, 'updatedAt'>) => pr.updatedAt === 0;

/** The board's own PR of that name, or whose page has it: a renamed repo's checkout can keep the old one. */
export const boardPr = (prs: readonly PrItem[] | undefined, repo: string, number: number) =>
  prIndex(prs ?? []).get(pullKey(repo, number));
