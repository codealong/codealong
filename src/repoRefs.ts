// What a reply names in its session's repo without a link: a PR by its number (`#1075`), and a
// commit by its hash (`732e96062`). Agents write both that way far more often than as links (847
// replies to 96 with a PR, in 700 of one Mac's conversations), so the windows make them links
// (ui/RepoRefs.tsx).

import type { PrItem } from './types';

/** A repo on GitHub as the windows know it from the board's PRs: `owner/name`, and the newest of
 *  its PRs' numbers, past which a number isn't one of its PRs. */
export interface KnownRepo {
  slug: string;
  newest: number;
}

/** The repos of the board's PRs. */
export function reposOf(prs: readonly Pick<PrItem, 'repoSlug' | 'number'>[]): KnownRepo[] {
  const newest = new Map<string, number>();
  for (const p of prs) newest.set(p.repoSlug, Math.max(newest.get(p.repoSlug) ?? 0, p.number));
  return [...newest].map(([slug, n]) => ({ slug, newest: n }));
}

/** A PR's number, or a commit's hash, standing by itself in a line: not part of a path, a URL, an
 *  id, a color (`#000123`) or another repo's `name#12`. A hash is one Git shortens to, or whole, with a digit and a
 *  letter in it, so neither a word nor a number is one. */
export const REPO_REF = /(?<![\w/&#.@:-])(?:#([1-9]\d{0,5})(?![\w-])|((?=[0-9a-f]*\d)(?=[0-9a-f]*[a-f])(?:[0-9a-f]{40}|[0-9a-f]{7,12}))(?![\w/-]|\.\w))/g;

/** Whether a code span is a commit's hash alone. */
export const isHash = (code: string): boolean => /^(?:[0-9a-f]{40}|[0-9a-f]{7,12})$/.test(code) && /\d/.test(code) && /[a-f]/.test(code);

/** What was written before a place in a line, as it reads: its links as their words, without the
 *  marks for code and emphasis, so `**infra** #574` still says whose PR it is. */
export const readBefore = (written: string): string => written.slice(-200).replace(/\[([^\]]*)\]\([^)]*\)/g, '$1').replace(/[*_`]/g, '');

/** The word a number comes after: `Specbook #1944`, `infra's #574`. */
const NAMED = /([A-Za-z][\w.-]*?)(?:['’]s)?\s+$/;

/** The repo a PR's number is of: the one the word `before` it names, by its name or its name's last
 *  part (`infra` of `acme-infra`), when just one of the board's is called that, else the session's
 *  own (`here`). Null when it can't be one of that repo's PRs: past its newest, or of a number so
 *  small it's as likely a place in a list, unless the board lists it. */
export function prNamed(number: number, before: string, here: string, repos: readonly KnownRepo[], listed: (key: string) => boolean): string | null {
  const word = NAMED.exec(before)?.[1].toLowerCase();
  const name = (r: KnownRepo) => r.slug.slice(r.slug.indexOf('/') + 1).toLowerCase();
  const called = word ? repos.filter((r) => name(r) === word) : [];
  const partly = word && called.length === 0 ? repos.filter((r) => name(r).endsWith(`-${word}`)) : called;
  const slug = partly.length === 1 ? partly[0].slug : here;
  if (listed(`${slug}#${number}`.toLowerCase())) return slug;
  const known = repos.find((r) => r.slug.toLowerCase() === slug.toLowerCase());
  return known && number >= 100 && number <= known.newest ? slug : null;
}
