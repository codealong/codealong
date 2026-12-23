import { describe, expect, it } from 'vitest';
import { isHash, prNamed, REPO_REF, reposOf, type KnownRepo } from './repoRefs';

const found = (text: string) => [...text.matchAll(REPO_REF)].map((m) => m[0]);

describe('REPO_REF', () => {
  it('finds PRs’ numbers and commits’ hashes in a line', () => {
    expect(found('Landed as 732e96062 (#1075), after #1065.')).toEqual(['732e96062', '#1075', '#1065']);
    expect(found(`At ${'a1'.repeat(20)}: done`)).toEqual(['a1'.repeat(20)]);
  });

  it('leaves what only looks like one', () => {
    // An id, a path, a version, another repo's PR, a color, a word, a number, an entity, a UUID.
    expect(found('ask-49fc75a5 jobs/0a1552e8/tmp v0.0.2-rdda853c99 web#12 #1075a deadbeef 20261223 &#8217; 714d2fb2-d191-4dfc-ab3a-0c90e0a0e63a')).toEqual([]);
    expect(found('a1b2c3d.txt x@a1b2c3d #000000 #000123')).toEqual([]);
  });
});

it('a code span is a hash when it’s nothing else', () => {
  expect(['060ddf3e', 'a1'.repeat(20)].every(isHash)).toBe(true);
  expect(['deadbeef', '1234567', 'a1b2c3', 'main', '060ddf3e ', 'a1'.repeat(10)].some(isHash)).toBe(false);
});

describe('prNamed', () => {
  const repos: KnownRepo[] = [
    { slug: 'acme/web', newest: 2009 },
    { slug: 'acme/web-infra', newest: 616 },
    { slug: 'acme/vault', newest: 466 },
  ];
  const listed = (key: string) => key === 'acme/web#7' || key === 'acme/web#2010';
  const at = (n: number, before: string, here = 'acme/web') => prNamed(n, before, here, repos, listed);

  it('is of the session’s own repo', () => {
    expect(at(1944, 'Fixed in ')).toBe('acme/web');
    expect(at(1944, '')).toBe('acme/web');
    // One the board lists needs no more, however small or new.
    expect(at(7, 'See ')).toBe('acme/web');
    expect(at(2010, 'See ')).toBe('acme/web');
  });

  it('is of the repo the word before it names', () => {
    expect(at(1944, 'claims against Web ', 'acme/web-infra')).toBe('acme/web');
    expect(at(574, 'merged after infra’s ')).toBe('acme/web-infra');
    expect(at(443, 'and vault ')).toBe('acme/vault');
  });

  it('is none where it can’t be one of its PRs', () => {
    expect(at(1944, 'application ', 'acme/web-infra')).toBeNull();
    expect(at(2, 'option ')).toBeNull();
    expect(prNamed(120, '', 'acme/new', repos, listed)).toBeNull();
  });
});

it('knows each repo by the newest of its PRs', () => {
  expect(reposOf([{ repoSlug: 'acme/web', number: 7 }, { repoSlug: 'acme/web', number: 12 }, { repoSlug: 'acme/vault', number: 3 }])).toEqual([
    { slug: 'acme/web', newest: 12 },
    { slug: 'acme/vault', newest: 3 },
  ]);
});
