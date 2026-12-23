// What a reply names in its session's repo without a link (repoRefs.ts): a PR's number as the link
// to it that one written as a link is (PrLink.tsx), and a commit's hash as a link to it on GitHub,
// which says so in place of opening a page that isn't there while the commit is only on this
// machine. The words stay as they were written, and outside a session's conversation, or in a repo
// that isn't on GitHub, they're only words.

import { createContext, useContext, useMemo, useState, type ReactNode } from 'react';
import { commitPage, openUrl } from '../api';
import { showLinkMenu } from '../menus';
import { prRefOf } from '../prLinks';
import { readBefore, REPO_REF } from '../repoRefs';
import { errorText } from '../report';
import type { Lane } from '../types';
import { FileWhy } from './fileActions';
import { PrLink, usePrNamed } from './PrLink';

/** The repo a conversation is about: `owner/name` on GitHub, and the folder here that has it, none
 *  for a session on another machine or a teammate's. */
export interface Here {
  slug: string;
  folder: string | null;
}
export const RepoHere = createContext<Here | null>(null);

/** The repo of the session a panel shows, by its worktree. */
export function useRepoOf(lane: Pick<Lane, 'repoSlug' | 'repoSlugNow' | 'path' | 'device' | 'teammate'>): Here | null {
  const slug = lane.repoSlugNow ?? lane.repoSlug;
  const folder = lane.device || lane.teammate ? null : lane.path;
  return useMemo(() => (slug ? { slug, folder } : null), [slug, folder]);
}

function PrNumber({ number, before }: { number: number; before: string }) {
  const here = useContext(RepoHere);
  const slug = usePrNamed(number, before, here?.slug ?? null);
  const url = slug && `https://github.com/${slug}/pull/${number}`;
  const ref = url && prRefOf(url);
  return ref ? (
    <span className="ca-md-prnumber">
      <PrLink url={url} pr={ref}>
        #{number}
      </PrLink>
    </span>
  ) : (
    <>#{number}</>
  );
}

/** A commit by its hash; `code` for one written as code. */
export function CommitRef({ sha, code = false }: { sha: string; code?: boolean }) {
  const here = useContext(RepoHere);
  const [why, setWhy] = useState<string | null>(null);
  if (!here) return code ? <code className="ca-ic">{sha}</code> : <>{sha}</>;
  const page = () => (here.folder ? commitPage(here.folder, here.slug, sha) : Promise.resolve(`https://github.com/${here.slug}/commit/${sha}`));
  return (
    <>
      <a
        className={code ? 'ca-md-a ca-md-commit ca-ic' : 'ca-md-a ca-md-commit'}
        href={`https://github.com/${here.slug}/commit/${sha}`}
        title={`Open commit ${sha} on GitHub`}
        onClick={(e) => {
          e.preventDefault();
          e.stopPropagation();
          setWhy(null);
          page().then(openUrl).catch((err: unknown) => setWhy(errorText(err)));
        }}
        onContextMenu={(e) => {
          e.preventDefault();
          e.stopPropagation();
          setWhy(null);
          showLinkMenu(`https://github.com/${here.slug}/commit/${sha}`, { error: setWhy, info: () => {} });
        }}
      >
        {sha}
      </a>
      <FileWhy why={why} />
    </>
  );
}

/** A line's words with the PRs and commits it names (`REPO_REF`) drawn as theirs. `before`: what
 *  was written ahead of them in the line, which can say whose PR a number is. */
export function withRefs(text: string, key: string, before = ''): ReactNode[] {
  const out: ReactNode[] = [];
  let last = 0;
  for (const m of text.matchAll(REPO_REF)) {
    if (m.index > last) out.push(text.slice(last, m.index));
    out.push(m[1] ? <PrNumber key={`${key}-r${m.index}`} number={Number(m[1])} before={readBefore(before + text.slice(0, m.index))} /> : <CommitRef key={`${key}-r${m.index}`} sha={m[2]} />);
    last = m.index + m[0].length;
  }
  if (last < text.length) out.push(text.slice(last));
  return out;
}
