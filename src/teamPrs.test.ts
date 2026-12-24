import { describe, expect, it } from 'vitest';
import { prItem } from './testing/fixtures';
import { boardPr, onlyNamed, standIn } from './teamPrs';

describe('a PR a team’s talk names', () => {
  it('is the board’s own, whatever the case it’s spelled in', () => {
    const pr = prItem({ repoSlug: 'Northwind/Shop', number: 4 });
    expect(boardPr([pr], 'northwind/shop', 4)).toBe(pr);
    expect(boardPr([pr], 'northwind/shop', 5)).toBeUndefined();
    expect(onlyNamed(pr)).toBe(false);
  });

  it('is the board’s own where its repo was renamed on GitHub and the checkout keeps the old name', () => {
    const pr = prItem({ key: 'oldorg/shop#3', repoSlug: 'oldorg/shop', number: 3, url: 'https://github.com/Northwind/shop/pull/3' });
    expect(boardPr([pr], 'Northwind/shop', 3)).toBe(pr);
    expect(boardPr([pr], 'oldorg/shop', 3)).toBe(pr);
  });

  it('is a stand-in for the panel to read where the board has none', () => {
    const pr = standIn('Northwind', 'northwind/shop', 9);
    expect([pr.key, pr.repo, pr.url, onlyNamed(pr)]).toEqual(['northwind/shop#9', 'shop', 'https://github.com/northwind/shop/pull/9', true]);
  });
});
