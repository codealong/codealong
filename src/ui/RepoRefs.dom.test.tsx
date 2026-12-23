// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { createRoot, type Root } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import * as fx from '../testing/fixtures';
import type { PrItem } from '../types';
import { Markdown } from './Markdown';
import { usePrLinks } from './PrLink';
import { RepoHere, type Here } from './RepoRefs';

let root: Root | null = null;
let hostEl: HTMLDivElement | null = null;
afterEach(() => {
  act(() => root?.unmount());
  hostEl?.remove();
});

const pr = (repoSlug: string, number: number, state: PrItem['state']) => ({ key: `${repoSlug}#${number}`, repoSlug, number, state, url: `https://github.com/${repoSlug}/pull/${number}` }) as PrItem;
const PRS = [pr('acme/web', 1075, 'merged'), pr('acme/web-infra', 616, 'open')];

function reply(text: string, here: Here | null, written = false): HTMLDivElement {
  function App() {
    usePrLinks(PRS, [], { showSession: () => {}, openSession: () => {}, sessionMenu: () => {}, prMenu: () => {} }, fx.board({}));
    return (
      <RepoHere.Provider value={here}>
        <Markdown text={text} written={written} />
      </RepoHere.Provider>
    );
  }
  hostEl = document.body.appendChild(document.createElement('div'));
  root = createRoot(hostEl);
  act(() => root!.render(<App />));
  return hostEl;
}
const links = (el: HTMLElement) => [...el.querySelectorAll('a')].map((a) => [a.textContent, a.getAttribute('href')]);
const HERE: Here = { slug: 'acme/web', folder: '/r/web' };

describe('what a reply names in its repo', () => {
  it('links PRs by number and commits by hash, the words as they were', () => {
    const text = 'Fixed in 732e96062 and `53695735e` (#1065, after infra #574). Option #2, not #9000.';
    const el = reply(text, HERE);
    expect(links(el)).toEqual([
      ['732e96062', 'https://github.com/acme/web/commit/732e96062'],
      ['53695735e', 'https://github.com/acme/web/commit/53695735e'],
      ['#1065', 'https://github.com/acme/web/pull/1065'],
      ['#574', 'https://github.com/acme/web-infra/pull/574'],
    ]);
    expect(el.textContent).toBe(text.replace(/`/g, ''));
  });

  it('takes the repo a number is of from the word before it, whatever marks are between', () => {
    // Both repos have a PR of that number.
    for (const text of ['**infra** #574', '`infra` #574', 'infra **#574**', '[infra](https://a.dev/x) *#574*', 'After **infra’s #574** landed']) {
      expect(links(reply(text, HERE)).pop(), text).toEqual(['#574', 'https://github.com/acme/web-infra/pull/574']);
      act(() => root?.unmount());
    }
    expect(links(reply('**Build** #574', HERE))).toEqual([['#574', 'https://github.com/acme/web/pull/574']]);
  });

  it('leaves what isn’t a PR’s number as it was typed', () => {
    const text = 'Use #000000 and #000123, not #7.';
    const el = reply(text, HERE, true);
    expect(el.textContent).toBe(text);
    expect(links(el)).toEqual([]);
  });

  it('shows the state of a PR the board lists', () => {
    expect(reply('| PR |\n|---|\n| #1075 |', HERE).querySelector('td .ca-prlink-icon')?.className).toContain('ca-pr--merged');
  });

  it('leaves them words outside a repo on GitHub, and in a link’s words and code', () => {
    const text = 'Fixed in 732e96062 (#1065).';
    expect(links(reply(text, null))).toEqual([]);
    act(() => root?.unmount());
    const el = reply('[see #1065](https://a.dev/x) and `git show 732e96062`', HERE);
    expect(links(el)).toEqual([['see #1065', 'https://a.dev/x']]);
  });

  it('opens a commit on GitHub, or says it isn’t there yet', async () => {
    engine.answer('open_url', () => null);
    engine.answer('commit_page', ({ sha }: { sha: string }) => {
      if (sha === '53695735e') throw '53695735e isn’t on GitHub yet: it’s only on this machine.';
      return `https://github.com/acme/web/commit/${sha}`;
    });
    const el = reply('Landed 732e96062, committed 53695735e.', HERE);
    const [landed, committed] = el.querySelectorAll('a');
    act(() => landed.click());
    await settle();
    expect(engine.sent('commit_page')).toEqual([{ folder: '/r/web', repo: 'acme/web', sha: '732e96062' }]);
    expect(engine.sent('open_url')).toMatchObject([{ url: 'https://github.com/acme/web/commit/732e96062' }]);
    act(() => committed.click());
    await settle();
    expect(engine.sent('open_url')).toHaveLength(1);
    expect(el.querySelector('[role="status"]')?.textContent).toContain('only on this machine');
  });
});

describe('a reply’s status line', () => {
  const chip = (el: HTMLElement) => el.querySelector('.ca-md-landing');

  it('starts with how far the work got as a chip, its words as written', () => {
    const el = reply('Landed: 732e96062 is in origin/main.\n\nIt holds.', HERE);
    expect(chip(el)?.className).toContain('is-good');
    expect(el.querySelector('p')?.textContent).toBe('Landed: 732e96062 is in origin/main.');
    act(() => root?.unmount());
    expect(chip(reply('**Not committed:** edits in `web`.', HERE))?.textContent).toBe('Not committed');
    // The rest of the line all in bold isn't a heading.
    act(() => root?.unmount());
    const bold = reply('Landed: **a1b2c3d**\n\nAll good.', HERE);
    expect(chip(bold)?.textContent).toBe('Landed');
    expect(bold.querySelector('p')?.textContent).toBe('Landed: a1b2c3d');
  });

  it('is only a reply’s first line, never a prompt’s', () => {
    expect(chip(reply('Done.\n\nLanded: 732e96062.', HERE))).toBeNull();
    act(() => root?.unmount());
    expect(chip(reply('**Landed: 732e96062 is in.** More.', HERE))).toBeNull();
    act(() => root?.unmount());
    expect(chip(reply('Landed: 732e96062.', HERE, true))).toBeNull();
  });
});
